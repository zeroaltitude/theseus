//! The places this binding made for a task, known for as long as they exist (build 306). A child of `runtime`.
//!
//! A task's thread or channel is its parent's: private where the conversation that started it is private and nobody else can
//! view it. While the task works there it has a lane and a mailbox and the place rule is told of it (`threads.rs`). When the
//! task moves to a channel, when it has ended, and at every start after either, that goes; the thread itself stays, with its
//! messages and their buttons. The place rule calls a channel it was not told of shared, so the owner's own press there was
//! refused as a stranger's might be.
//!
//! - **The record.** META `discord.made.<channel>` ([`MadePlace`]): written when the place is made, and at a start for the
//!   places the open list still names; gone when the place is deleted.
//! - **Asked again when something comes from there** ([`Shared::know_made_place`]): a press, a reaction, a message. The place is
//!   private only while its guild is one the bindings file trusts whole, the conversation it was made for is private, and
//!   nobody else can view it: a thread in a bound channel is as visible as that channel, whose class the place rule knows; a
//!   channel of its own, and a post in the binding's forum, are read from Discord, by the channel's own overwrites. What cannot
//!   be read is shared. A person the owner brought in himself (`/task share:`) is his own word, and changes nothing.
//! - **Opened to others while it lives**: the gateway's word of it (CHANNEL_UPDATE) makes it shared at once, and private again
//!   when it is closed again; what changed while the gateway was away is read when it is back ([`Shared::check_live_places`]).
//! - **Open questions go with the task** ([`Shared::bring_cards`]): the card stands where the task works now, and the old one
//!   says so without buttons; the same at a start, for a card a build before this one left behind.
//! - **A press that did not count** says what to do in one tap ([`Shared::not_counted`]).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_core::places::{BoundPlace, PlaceClass};
use twilight_model::id::Id;

use super::notify_channel::viewable_by_others;
use super::threads::{Made, PlaceKind};
use super::{Resolved, Shared};
use crate::courier::LaneMsg;
use crate::rpc_client::CallError;

/// The META family: `discord.made.<channel>`.
const KEY_PREFIX: &str = "discord.made.";

fn key(channel: u64) -> String {
    format!("{KEY_PREFIX}{channel}")
}

fn target_of(channel: u64) -> String {
    format!("discord:channel:{channel}")
}

/// A thread or channel made for a task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct MadePlace {
    pub channel: u64,
    pub kind: PlaceKind,
    pub guild: u64,
    /// The channel a thread is in, or the forum a post is in; 0 for a channel of its own.
    pub under: u64,
    /// The place of the conversation that started the task (`discord:dm:…`, `discord:channel:…`), and its session.
    pub parent: String,
    pub parent_session: String,
    pub task: String,
    pub session: String,
    pub name: String,
    /// Whether that conversation was private when the place was made: one made for a shared place never becomes private.
    pub private: bool,
}

/// A message from a place made for a task that no lane runs any more: whether it is taken here. An answer to a card in it is
/// judged as anywhere; other words of the owner's are told where they are heard.
pub(super) fn message(shared: &Arc<Shared>, m: &twilight_model::channel::Message) -> bool {
    let channel = m.channel_id.get();
    let Some(guild) = m.guild_id.map(Id::get).filter(|_| !m.author.bot) else {
        return false;
    };
    let routed = shared
        .routes
        .lock()
        .unwrap()
        .by_channel
        .contains_key(&channel);
    if routed || !shared.is_owner(m.author.id.get()) || shared.made_at(channel).is_none() {
        return false;
    }
    let (s, m) = (shared.clone(), m.clone());
    let back = shared.comes_back(channel, m.id.get());
    tokio::spawn(async move {
        match if back {
            s.back(channel).await
        } else {
            Back::Over
        } {
            Back::Runs => return, // its place reads it as one it missed
            Back::Silent => return s.point_from_silent(channel).await,
            Back::Over => {}
        }
        s.know_made_place(channel, guild).await;
        if !s.heard(&m, false, &mut Default::default()) {
            let close = super::task_words::asks_to_close(&m.content);
            s.point_on(channel, close).await;
        }
    });
    true
}

/// What becomes of a task's place just after a start (`Shared::back`).
#[derive(Debug, PartialEq, Eq)]
enum Back {
    Runs,
    Over,
    Silent,
}

/// How often it is asked, and how many times: for half a minute once the tasks
/// are known, and for two minutes in all.
const TRY_EVERY: std::time::Duration = std::time::Duration::from_millis(250);
const KNOWN_TRIES: u32 = 4 * 30;
const TRIES: u32 = 4 * 120;

/// `there`: where he is heard now, if anywhere.
fn silent_words(there: Option<&str>) -> String {
    const KEPT: &str = "-# This task goes on, but it does not hear you here at the moment. I have kept your message for it.";
    match there {
        Some(there) => format!("{KEPT} To be heard now, write {there}."),
        None => KEPT.to_string(),
    }
}

impl Shared {
    /// Whether a task works in `channel` whose place does not run again yet: at
    /// a start it does once the board is filled, which Discord does not wait
    /// for. Message `id` then is read by it when it does (`missed.rs`).
    fn comes_back(&self, channel: u64, id: u64) -> bool {
        let works = self.task_threads.made_in(channel);
        let back = works.is_some_and(|m| m.ended_ms.is_none());
        if back {
            self.keep_for_place(channel, id);
        }
        back
    }

    /// What becomes of the place at `channel`, whose task goes on by its last
    /// word: it runs again; or its task is over, by its own record; or neither
    /// comes, since the conversation that started it is bound no more or the
    /// tasks cannot be read.
    async fn back(&self, channel: u64) -> Back {
        let stopped = self.core.outbox.stopped();
        tokio::pin!(stopped);
        let (mut known, mut tries) = (0u32, 0u32);
        loop {
            let runs = self
                .routes
                .lock()
                .unwrap()
                .by_channel
                .contains_key(&channel);
            if runs {
                return Back::Runs;
            }
            let task = self.task_threads.made_in(channel).map(|m| m.task);
            let over = theseus_store::blocking(|| match task {
                Some(t) => match self.core.kernel.execution(&t) {
                    Ok(e) => e.is_none_or(|e| e.state.is_terminal()),
                    Err(_) => false, // not read is not over
                },
                None => true,
            });
            if over {
                return Back::Over;
            }
            tries += 1;
            known += u32::from(self.tasks_known());
            if known > KNOWN_TRIES || tries > TRIES {
                return Back::Silent;
            }
            tokio::select! {
                () = tokio::time::sleep(TRY_EVERY) => {}
                () = &mut stopped => return Back::Runs, // the next start reads it
            }
        }
    }

    /// His words in the place of a task that goes on and does not hear him there.
    async fn point_from_silent(&self, channel: u64) {
        let Some(p) = self.made_at(channel) else {
            return;
        };
        let there = {
            let r = self.routes.lock().unwrap();
            let parent = p.parent.strip_prefix("discord:channel:");
            let bound = |c: &&str| c.parse().is_ok_and(|c| r.by_channel.contains_key(&c));
            let dm = || {
                self.owner_ids()
                    .iter()
                    .any(|u| r.by_dm_user.contains_key(u))
            };
            match parent.filter(bound) {
                Some(c) => Some(format!("in <#{c}>")),
                None => dm().then(|| "in our DM".to_string()),
            }
        };
        self.tell_in(channel, &p, &silent_words(there.as_deref()))
            .await;
    }

    pub(super) fn made_at(&self, channel: u64) -> Option<MadePlace> {
        self.core.store.get_meta(&key(channel)).ok().flatten()
    }

    /// The place of the conversation the made place `channel` came from.
    pub(super) fn made_from(&self, channel: u64) -> Option<String> {
        self.made_at(channel).map(|p| p.parent)
    }

    /// The place `m` was made for a task of the conversation at `parent`, in the channel (or forum) `under`.
    pub(super) fn remember_place(&self, m: &Made, parent: &str, under: u64) {
        let Some(guild) = m.guild else { return };
        let made = MadePlace {
            channel: m.thread,
            kind: m.kind,
            guild,
            under,
            parent: parent.to_string(),
            parent_session: m.parent_session.clone(),
            task: m.task.clone(),
            session: m.session.clone(),
            name: m.name.clone(),
            private: m.private,
        };
        if let Err(e) = self.core.store.put_meta(&key(m.thread), &made) {
            self.board
                .error("task place", Some(&m.session), format!("{e:#}"));
        }
    }

    /// The index card of a task in the binding's forum, which its session answers at.
    pub(super) fn remember_post(
        &self,
        (task, session): (&str, &str),
        post: u64,
        parent: &str,
        private: bool,
    ) {
        self.remember_place(
            &Made {
                task: task.to_string(),
                session: session.to_string(),
                thread: post,
                kind: PlaceKind::Thread,
                parent: 0,
                parent_session: String::new(),
                name: super::forum::post_name(task, ""),
                guild: self.place_bits.trusted_guild(),
                private,
                ceiling: None,
                created_ms: 0,
                ended_ms: None,
            },
            parent,
            self.forum_recorded(),
        );
    }

    /// The place is deleted: nothing comes from it again.
    pub(super) fn forget_made_place(&self, channel: u64) {
        let known = self.made_at(channel).is_some();
        if let Err(e) = known
            .then(|| self.core.store.delete_meta(&key(channel)))
            .transpose()
        {
            self.board.error("task place", None, format!("{e:#}"));
        }
    }

    /// Whether the channel `c` (as Discord gives it) lets in anyone but the owners, the bot and `guests` he brought in.
    fn open_to_others(&self, c: &Value, guild: u64, guests: &[u64]) -> bool {
        let mut known = self.owner_ids();
        known.extend(guests);
        viewable_by_others(c, &guild.to_string(), &known, self.bot_id())
    }

    /// Whether `p` is private now; none when Discord did not say who sees it.
    async fn made_is_private(&self, p: &MadePlace) -> Option<bool> {
        let (rule, cfg) = (&self.core.runner.place_rule, &self.core.cfg);
        let private = |t: &str| rule.class(cfg, Some(t)) == PlaceClass::Private;
        if !p.private || !self.place_bits.trusts(&p.guild.to_string()) || !private(&p.parent) {
            return Some(false);
        }
        // A thread is as visible as the channel it is in.
        if p.kind == PlaceKind::Thread && self.place_bits.has(&format!("channel:{}", p.under)) {
            return Some(private(&target_of(p.under)));
        }
        let (holder, guests) = match p.kind {
            PlaceKind::Channel => (p.channel, self.guests_of(&p.task)),
            PlaceKind::Thread => (p.under, vec![]),
        };
        if holder == 0 {
            return Some(false);
        }
        let read = async {
            let c = self.http.channel(Id::new(holder)).await?.model().await?;
            anyhow::Ok(serde_json::to_value(&c)?)
        };
        match read.await {
            Ok(c) => Some(!self.open_to_others(&c, p.guild, &guests)),
            Err(e) => {
                self.board.error(
                    "task place",
                    Some(&p.session),
                    format!("who sees it was not read: {e:#}"),
                );
                None
            }
        }
    }

    /// The places tasks work in now, asked again: at each start of the gateway, which tells nothing of what changed while it was
    /// away, and when the bindings file is read. One that others can see is shared until it is closed again. One that cannot be
    /// read is shared too, and asked again after [`AGAIN`](super::task_home::AGAIN) while a task works there.
    pub(super) fn check_live_places(self: &Arc<Self>) {
        let s = self.clone();
        tokio::spawn(async move {
            let mut left: Vec<u64> = (s.task_threads.all().into_iter())
                .filter(|m| m.private && m.ended_ms.is_none())
                .map(|m| m.thread)
                .collect();
            while !left.is_empty() {
                let mut unread = Vec::new();
                for channel in std::mem::take(&mut left) {
                    let works =
                        (s.task_threads.made_in(channel)).is_some_and(|m| m.ended_ms.is_none());
                    let Some(p) = s.made_at(channel).filter(|_| works) else {
                        continue;
                    };
                    let read = s.made_is_private(&p).await;
                    let private = read.unwrap_or(false);
                    s.task_threads.open_to_others(channel, !private);
                    s.bind_made(&p, private);
                    if read.is_none() {
                        unread.push(channel);
                    }
                }
                left = unread;
                if left.is_empty() {
                    return;
                }
                let stopped = s.core.outbox.stopped();
                tokio::select! {
                    () = tokio::time::sleep(super::task_home::AGAIN) => {}
                    () = stopped => return,
                }
            }
        });
    }

    /// Tell the place rule what the made place `p` is.
    fn bind_made(&self, p: &MadePlace, private: bool) {
        let parent = p.parent.strip_prefix("discord:").unwrap_or(&p.parent);
        self.core.runner.place_rule.bind_more(BoundPlace {
            target: target_of(p.channel),
            name: p.name.clone(),
            private,
            guild: Some(p.guild.to_string()),
            ceiling: self.place_bits.get(parent).ceiling,
            persona: None,
        });
    }

    /// Something came from `channel`: when it is a place made for a task and no task works there, the place rule is told what it
    /// is now, also while a lane still says a last word in it. The place, if it is one.
    pub(super) async fn know_made_place(&self, channel: u64, guild: u64) -> Option<MadePlace> {
        if self.binds(&target_of(channel)) && self.task_threads.made_in(channel).is_some() {
            return None;
        }
        let p = self.made_at(channel).filter(|p| p.guild == guild)?;
        // What cannot be read is shared.
        let private = self.made_is_private(&p).await.unwrap_or(false);
        self.bind_made(&p, private);
        Some(p)
    }

    /// The route of interaction `i`: its place's, or, from a place made for a task that runs there no more, `made_place`'s.
    pub(super) async fn route_of(
        &self,
        i: &twilight_model::application::interaction::Interaction,
    ) -> Option<Resolved> {
        let (channel, user) = (i.channel.as_ref().map(|c| c.id.get()), i.author_id());
        let found =
            self.routes
                .lock()
                .unwrap()
                .resolve(channel, i.guild_id.is_some(), user.map(Id::get));
        match (found, i.guild_id) {
            (None, Some(g)) => self.made_place(channel?, g.get(), user?.get()).await,
            (found, _) => found,
        }
    }

    /// The route of a press or a command from a place made for a task that has moved on or ended: the task's own place while one
    /// runs, else the conversation's that started it, else the owner's DM. Only the owner drives it.
    pub(super) async fn made_place(&self, channel: u64, guild: u64, user: u64) -> Option<Resolved> {
        let p = self.know_made_place(channel, guild).await?;
        let place = self.task_threads.place_of(&p.session).or_else(|| {
            let r = self.routes.lock().unwrap();
            let parent = p.parent.strip_prefix("discord:channel:");
            (parent.and_then(|c| r.by_channel.get(&c.parse().ok()?)))
                .or_else(|| {
                    r.by_dm_user
                        .get(&p.parent.strip_prefix("discord:dm:")?.parse().ok()?)
                })
                .or_else(|| r.by_dm_user.get(&user))
                .cloned()
        })?;
        Some(Resolved {
            place,
            allowed: self.is_owner(user),
            mention_only: false,
        })
    }

    /// His words in a place no task works in any more: where to say them, or, to a word to `close` it, that it is.
    async fn point_on(&self, channel: u64, close: bool) {
        let Some(p) = self.made_at(channel) else {
            return;
        };
        let now = self.task_threads.place_of_task(&p.session, &p.task);
        let to = match (
            now.filter(|c| *c != channel),
            p.parent.strip_prefix("discord:channel:"),
        ) {
            (Some(c), _) => format!("-# This task works in <#{c}> now: it hears you there."),
            (None, _) if close => "-# This is closed already: no task works here any more.".into(),
            (None, Some(c)) => {
                format!("-# No task works here any more. Write in <#{c}>, where it was started.")
            }
            (None, None) => {
                "-# No task works here any more. Write in our DM, where it was started.".into()
            }
        };
        self.tell_in(channel, &p, &to).await;
    }

    async fn tell_in(&self, channel: u64, p: &MadePlace, words: &str) {
        let sent = self
            .http
            .create_message(Id::new(channel))
            .content(words)
            .await;
        if let Err(e) = sent {
            self.board.error("task place", Some(&p.session), e);
        }
    }

    /// The places the open cards of `session` stand in that are not `channel`, where its task works. A card in his DM is where
    /// he can answer it, so it is none of them.
    fn cards_left(&self, session: &str, channel: u64) -> Vec<(String, u64)> {
        (self.core.outbox.cards_of(session).into_iter())
            .filter_map(|(q, at)| {
                let c = at.strip_prefix("discord:channel:")?.parse().ok()?;
                (c != channel).then_some((q, c))
            })
            .collect()
    }

    /// The open questions of `session` whose card stands in a place that was left: each card stands in `channel` from now.
    pub(super) fn bring_cards(&self, session: &str, channel: u64) {
        for (question, _) in self.cards_left(session, channel) {
            let place = format!("<#{channel}>");
            let moved = self
                .core
                .outbox
                .move_card(&question, &target_of(channel), &place);
            if let Err(e) = moved {
                self.board
                    .error("task card", Some(session), format!("{e:#}"));
            }
        }
    }

    /// At a start: the places the open list names have their record, and a card a task left behind in a place of before goes to
    /// where the task works.
    pub(super) fn revive_made_places(self: &Arc<Self>) {
        let dm = self.owner_dm_place().unwrap_or_default();
        for m in self.task_threads.all() {
            let (parent, under) = match m.parent {
                0 => (dm.clone(), self.forum_recorded()),
                c => (target_of(c), c),
            };
            if self.made_at(m.thread).is_none() {
                let own = m.kind == PlaceKind::Channel;
                self.remember_place(&m, &parent, if own { 0 } else { under });
            }
            if m.kind != PlaceKind::Channel || m.ended_ms.is_some() {
                continue;
            }
            let left = self.cards_left(&m.session, m.thread);
            if left.is_empty() {
                continue;
            }
            // The place left was the task's thread, by a build that kept no word of it.
            for (_, channel) in &left {
                if self.made_at(*channel).is_none() {
                    let was = Made {
                        thread: *channel,
                        kind: PlaceKind::Thread,
                        ..m.clone()
                    };
                    self.remember_place(&was, &parent, under);
                }
            }
            let s = self.clone();
            tokio::spawn(async move {
                for (_, channel) in left {
                    s.lane_for_leaving(channel, &m.name).await;
                }
                s.bring_cards(&m.session, m.thread);
            });
        }
    }

    /// The binding's own forum, as it was found last; 0 for none.
    fn forum_recorded(&self) -> u64 {
        super::default_forum::recorded(&self.core.store).unwrap_or(0)
    }

    /// A lane for the last word in a place that was left, opened again so that Discord takes it, and gone after a finished
    /// task's grace.
    async fn lane_for_leaving(self: &Arc<Self>, channel: u64, name: &str) {
        let target = target_of(channel);
        if self.lane(&target).is_some() {
            return;
        }
        if let Err(e) = self.guild_thread_set(channel, Some(false), None).await {
            tracing::debug!(error = %format!("{e:#}"), channel, "a place that was left was not opened again");
        }
        self.start_lane(
            target.clone(),
            "channel",
            name.to_string(),
            Some(channel),
            None,
        );
        let s = self.clone();
        tokio::spawn(async move {
            let stopped = s.core.outbox.stopped();
            tokio::pin!(stopped);
            tokio::select! {
                () = tokio::time::sleep(super::threads::GRACE) => {}
                () = &mut stopped => return,
            }
            if let Some(lane) = s.lane(&target) {
                s.retired.lock().unwrap().insert(target);
                let _ = lane.send(LaneMsg::Wake);
            }
        });
    }

    /// A made place changed or went, by the gateway's word.
    pub(super) fn made_place_seen(self: &Arc<Self>, event: &twilight_gateway::Event) {
        use twilight_gateway::Event;
        let (channel, now) = match event {
            Event::ChannelUpdate(c) => (c.id.get(), serde_json::to_value(&c.0).ok()),
            Event::ChannelDelete(c) => return self.forget_made_place(c.id.get()),
            Event::ThreadDelete(t) => return self.forget_made_place(t.id.get()),
            Event::Ready(_) => return self.check_live_places(),
            _ => return,
        };
        let live = self.task_threads.made_in(channel).is_some();
        let Some(p) = self
            .made_at(channel)
            .filter(|p| live && p.kind == PlaceKind::Channel)
        else {
            return;
        };
        let parent = (self.core.runner.place_rule).class(&self.core.cfg, Some(&p.parent));
        let open = now.is_none_or(|c| self.open_to_others(&c, p.guild, &self.guests_of(&p.task)));
        let private = p.private && !open && parent == PlaceClass::Private;
        self.task_threads.open_to_others(channel, !private);
        self.bind_made(&p, private);
    }

    /// Whether the press `i` on question `corr` was refused (`e`): then the card keeps its buttons for an answer that counts, or
    /// goes where one does, and only the presser is told.
    pub(super) async fn press_refused(
        &self,
        i: &twilight_model::application::interaction::Interaction,
        e: Option<&CallError>,
        (corr, approve, who): (&str, bool, &str),
    ) -> bool {
        let Some(e) = e.filter(|e| e.code == theseus_protocol::error_code::REFUSED) else {
            return false;
        };
        self.core.binding_ledger(
            theseus_protocol::LedgerKind::DiscordConfirm,
            None,
            json!({"correlation_id": corr, "approve": approve, "by": who, "ok": false, "refused": true, "error": e.message}),
        );
        let words = self.not_counted(e, corr, i.author_id().map(Id::get));
        self.followup(i, &words).await;
        true
    }

    /// What the presser of a refused answer reads: why it did not count, and the one tap or command that does. The owner's own
    /// press in a place others can view takes the card to his DM, so that no card is left whose press cannot count.
    pub(super) fn not_counted(&self, e: &CallError, question: &str, user: Option<u64>) -> String {
        let why = e.data.get("why").and_then(Value::as_str);
        let why = why.unwrap_or(&e.message).trim_end_matches('.');
        let owner = user.filter(|u| self.is_owner(*u));
        let Some(user) = owner else {
            return format!(
                "🔐 Your answer did not count: {why}. It keeps waiting for an answer that does."
            );
        };
        let at = self.core.outbox.card_place(question);
        if let Some(dm) = at
            .filter(|t| !self.is_private(t))
            .and(self.owner_dm_place())
        {
            let moved = self.core.outbox.move_card(question, &dm, "your DM with me");
            if matches!(moved, Ok(true)) {
                let channel = self.routes.lock().unwrap().dm_channel.get(&user).copied();
                let link = channel
                    .map(|c| format!(": https://discord.com/channels/@me/{c}"))
                    .unwrap_or_default();
                return format!(
                    "🔐 Your answer did not count: others can see this place. Its card stands in your DM with me now, and a press \
                     there counts{link}"
                );
            }
        }
        // A card whose yes counts only as his press on it: no command is named, also where the reason names one.
        let action = self.core.kernel.action(question).ok().flatten();
        let alone = action.is_some_and(|a| {
            (a.proposal.as_ref())
                .is_some_and(|p| theseus_protocol::work::ask::press_alone(&a.tool, &p.args))
        });
        if alone {
            let why = match why.contains("`theseus answer") {
                true => "it needs the code from your authenticator app, typed into the form that Approve opens",
                false => why,
            };
            return format!(
                "🔐 Your answer did not count: {why}. It keeps waiting: press Approve on its card in your DM with me."
            );
        }
        format!(
            "🔐 Your answer did not count: {why}. It keeps waiting. From your own terminal: `theseus answer {}`.",
            theseus_core::task::short(question)
        )
    }
}

#[cfg(test)]
#[path = "tests_made_places.rs"]
mod tests;

//! The announcement channel, found or made as the task home is (issue 122):
//! `[discord] notify_channel` (a name or an id, `theseus-notify`; empty is
//! off) names one private text channel in the one trusted guild, where the
//! announcements go when no other place is chosen for them
//! (`docs/design/notify-channel.md`).
//!
//! - **Which place wins** ([`Shared::announcement_place`]): the place the
//!   owner chose with `notify here`, while this daemon binds it; else his
//!   `notify off` (the DM); else the bindings file's `notify = true` channel;
//!   else this channel; else the DM. One place gets the announcements. A place
//!   said from chat that the daemon no longer binds (a server move left it
//!   behind) is passed over, never written to.
//! - **Found or made** (`Shared::ensure_notify_channel`), at the start, at each
//!   gateway READY and when the bindings file changes, and only while no other
//!   place is chosen: the recorded channel (META `discord.notify_channel`, kept
//!   per guild and name, so the old guild's record is never used after a move),
//!   else a configured id, else the first text channel of that name, else one is
//!   made, private (`@everyone` cannot view it; the owners and the bot can).
//! - **A refusal** (403) or an id that is no text channel turns it off for the
//!   run with one quiet line to the owner; the announcements keep the DM. A
//!   failure of the network is tried again.
//! - **A found channel others can view** (its own overwrites let in someone who
//!   is not an owner or the bot, or do not hide it from `@everyone`), or one the
//!   bindings file binds as a shared place, is said once (a quiet line to the
//!   owner and health) and is not used: nothing is posted there. The gateway's
//!   CHANNEL_UPDATE is read the same way while it stands, so a channel opened
//!   to others stops taking announcements at once; one deleted is made again.
//! - **It stands down** (`drop_notify_channel`) when it is opened, deleted or
//!   refused, and when the trusted guild changes (a server move): its route to the
//!   DM place goes and its lane retires, so nothing reaches or leaves the old one.
//! - **`notify here` said in it** clears the word said from chat instead of
//!   naming it, so the made channel stays the default, validated at each start,
//!   and never a chosen place that outlives a move.
//! - **Presses and messages there** are the owner's DM place's, as the task
//!   home's are: a card's press is judged there, `notify here|off|where` work,
//!   his reply to a task's report that was moved there reaches the task's conversation (`task_moved.rs`), and
//!   anything else starts nothing and is answered with one quiet line.
//!   Everything that needs the owner keeps his DM, whatever is chosen.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_core::places::BoundPlace;
use tokio::sync::mpsc;
use twilight_http::request::Request;
use twilight_http::routing::Route as HttpRoute;
use twilight_model::channel::message::MessageFlags;

use super::default_forum::VIEW_CHANNEL;
use super::task_home::{is_id, text_in, Why, AGAIN};
use super::{Control, Inbound, Place, PlaceMsg, Shared};

/// META key of the channel found or made.
const RECORD_KEY: &str = "discord.notify_channel";

/// The quiet answer to anything said there that is not `notify …`.
const POINTER: &str = "-# This channel carries your announcements; the conversation is in the DM.";

/// The channel's state, in `TaskPosts`.
#[derive(Default)]
pub(crate) struct NotifyChannel {
    /// The channel, once it stands.
    channel: Mutex<Option<u64>>,
    /// The trusted guild and the config's `notify_channel`.
    wanted: Mutex<Option<(String, String)>>,
    /// Off for this run: a refusal, or an id that is no text channel.
    gone: AtomicBool,
    /// The owner has been told it is off.
    said: AtomicBool,
    /// A found channel others can view has been said.
    open_said: AtomicBool,
    /// One search at a time.
    gate: tokio::sync::Mutex<()>,
}

impl NotifyChannel {
    /// The channel, when it stands.
    pub(crate) fn channel(&self) -> Option<u64> {
        *self.channel.lock().unwrap()
    }

    /// Whether `channel` is the one that stands.
    pub(crate) fn is_it(&self, channel: u64) -> bool {
        self.channel() == Some(channel)
    }
}

/// The channel found or made, as META keeps it.
#[derive(Serialize, Deserialize)]
struct Record {
    guild: String,
    channel: u64,
    /// The `notify_channel` it was resolved from.
    wanted: String,
    #[serde(default)]
    name: String,
}

fn target_of(channel: u64) -> String {
    format!("discord:channel:{channel}")
}

/// Whether anyone but `owners` and `bot` can view the channel `c`, by its own
/// overwrites: nothing hides it from `@everyone` (the guild's own role), or an
/// overwrite lets in a role or a member who is neither. Categories and the
/// roles' own permissions are not read: this is the channel's own word.
pub(super) fn viewable_by_others(c: &Value, guild: &str, owners: &[u64], bot: u64) -> bool {
    let all = c["permission_overwrites"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let bits = |o: &Value, k: &str| {
        o[k].as_str()
            .and_then(|d| d.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let hidden = all
        .iter()
        .any(|o| o["id"].as_str() == Some(guild) && bits(o, "deny") & VIEW_CHANNEL != 0);
    let let_in = all.iter().any(|o| {
        let id = o["id"].as_str().unwrap_or_default();
        let user = id.parse::<u64>().unwrap_or(0);
        id != guild
            && user != bot
            && !owners.contains(&user)
            && bits(o, "allow") & VIEW_CHANNEL != 0
    });
    !hidden || let_in
}

/// Called at each gateway READY: the channel is looked at again.
pub(super) fn ready(shared: &Arc<Shared>) {
    let s = shared.clone();
    tokio::spawn(async move { s.ensure_notify_channel().await });
}

impl Shared {
    /// Where the announcements go, `None` being the owner's DM: the place
    /// said from chat while this daemon binds it, else `notify off`'s DM,
    /// else the bindings file's `notify = true`, else the channel found or
    /// made here. A place said from chat that is not bound now is passed over.
    pub(crate) fn announcement_place(&self) -> Option<(u64, String)> {
        match self.notify_said() {
            Some(c) if self.binds(&target_of(c)) => return Some((c, target_of(c))),
            None if self.notify_dm() => return None,
            _ => {}
        }
        self.place_bits.notify_place().or_else(|| {
            let c = self.task_posts.notify.channel()?;
            Some((c, target_of(c)))
        })
    }

    /// Whether a place other than the made channel is chosen: then none is
    /// looked for or made.
    fn notify_chosen(&self) -> bool {
        self.notify_said()
            .is_some_and(|c| self.binds(&target_of(c)))
            || self.notify_dm()
            || self.place_bits.notify_place().is_some()
    }

    /// At the start and when the bindings file changes: the guild and name
    /// wanted now. A change of either (a server move) stands the channel that
    /// stood down, so the old guild's is never used; then it is looked for.
    pub(super) fn want_notify_channel(self: &Arc<Self>) {
        let n = &self.task_posts.notify;
        let cfg = &self.core.cfg.discord.notify_channel;
        let guild = self.place_bits.trusted_guild().map(|g| g.to_string());
        let want = guild.filter(|_| !cfg.is_empty()).map(|g| (g, cfg.clone()));
        let changed = {
            let mut w = n.wanted.lock().unwrap();
            let changed = *w != want;
            *w = want;
            changed
        };
        if changed {
            self.drop_notify_channel();
            for f in [&n.gone, &n.said, &n.open_said] {
                f.store(false, Ordering::SeqCst);
            }
        }
        ready(self);
    }

    /// The channel stands down: no state, no route to the DM place, and its
    /// lane retires (a channel the bindings file binds keeps its own).
    fn drop_notify_channel(&self) {
        let Some(c) = self.task_posts.notify.channel.lock().unwrap().take() else {
            return;
        };
        if self.place_bits.has(&format!("channel:{c}")) {
            return;
        }
        {
            let mut r = self.routes.lock().unwrap();
            r.by_channel.remove(&c);
            r.users.remove(&c);
        }
        let target = target_of(c);
        if let Some(lane) = self.lane(&target) {
            self.retired.lock().unwrap().insert(target);
            let _ = lane.send(super::LaneMsg::Wake);
        }
    }

    /// Every gateway event: voice's first, as ever; then a CHANNEL_UPDATE of
    /// the standing channel that opens it to others stands it down and says
    /// so, one that hides the recorded channel again looks for it, and its
    /// CHANNEL_DELETE stands it down and makes another.
    pub(super) fn gateway_seen(self: &Arc<Self>, event: &twilight_gateway::Event) {
        use twilight_gateway::Event;
        self.voice.gateway(event);
        self.made_place_seen(event);
        let (id, json) = match event {
            Event::ChannelUpdate(c) => (c.id.get(), serde_json::to_value(&c.0).ok()),
            Event::ChannelDelete(c) => (c.id.get(), None),
            _ => return,
        };
        let n = &self.task_posts.notify;
        let Some((guild, _)) = n.wanted.lock().unwrap().clone() else {
            return;
        };
        let deleted = matches!(event, Event::ChannelDelete(_));
        if n.is_it(id) {
            let open = json.is_none_or(|c| !self.private_by(&c, &guild, id));
            if deleted || open {
                self.drop_notify_channel();
                if !deleted {
                    self.say_notify_open(id);
                }
                ready(self);
            }
            return;
        }
        let recorded: Option<Record> = self.core.store.get_meta(RECORD_KEY).ok().flatten();
        if !deleted && n.channel().is_none() && recorded.is_some_and(|r| r.channel == id) {
            ready(self);
        }
    }

    /// Find or make the channel, when it is wanted and nothing else is chosen.
    pub(super) async fn ensure_notify_channel(self: &Arc<Self>) {
        let n = &self.task_posts.notify;
        let _one = n.gate.lock().await;
        let Some((guild, wanted)) = n.wanted.lock().unwrap().clone() else {
            return;
        };
        if n.gone.load(Ordering::SeqCst) || self.notify_chosen() {
            return;
        }
        match self.find_notify_channel(&guild, &wanted).await {
            Ok(Some((channel, name))) => {
                if n.wanted.lock().unwrap().as_ref() != Some(&(guild.clone(), wanted)) {
                    return; // the bindings moved meanwhile: the next look decides
                }
                self.notify_lane(channel, &guild, &name);
                *n.channel.lock().unwrap() = Some(channel);
                if let Some(dm) = self.dm_place() {
                    self.route_notify_channel(&dm);
                }
            }
            Ok(None) => self.drop_notify_channel(),
            Err(Why::Refused(e)) => {
                self.board.error("notify channel", None, &e);
                self.notify_channel_off(format!(
                    "-# I can't make the announcement channel in {guild}: the bot needs Manage \
                     Channels and Manage Roles there, so the announcements stay in your DM (or \
                     set [discord] notify_channel = \"\")"
                ));
            }
            Err(Why::NoChannel(id)) => {
                self.notify_channel_off(format!(
                    "-# [discord] notify_channel {id} is not a text channel in {guild}, so the \
                     announcements stay in your DM (set it to a text channel's id or a name, or \
                     set notify_channel = \"\")"
                ));
            }
            Err(Why::Other(e)) => {
                self.board.error("notify channel", None, format!("{e:#}"));
                let s = self.clone();
                tokio::spawn(async move {
                    let stopped = s.core.outbox.stopped();
                    tokio::pin!(stopped);
                    tokio::select! {
                        () = tokio::time::sleep(AGAIN) => ready(&s),
                        () = &mut stopped => {}
                    }
                });
            }
        }
    }

    /// Off for this run, said to the owner once.
    fn notify_channel_off(&self, line: String) {
        let n = &self.task_posts.notify;
        n.gone.store(true, Ordering::SeqCst);
        self.drop_notify_channel();
        if !n.said.swap(true, Ordering::SeqCst) {
            self.quiet_to_owner(line);
        }
    }

    /// A quiet line in the owner's DM, sent as no session's.
    fn quiet_to_owner(&self, line: String) {
        let body = json!({"kind": "notice", "text": line, "quiet": true});
        let sent = self
            .owner_dm_place()
            .map(|dm| self.core.outbox.post("", "", &dm, body));
        if let Some(Err(e)) = sent {
            self.board.error("notify channel", None, format!("{e:#}"));
        }
    }

    /// A found channel that others can view, or that the bindings file binds
    /// as a shared place: said once, in health, the log and a quiet line to
    /// the owner (its id, no text), and not used.
    fn say_notify_open(&self, id: u64) {
        let n = &self.task_posts.notify;
        if n.open_said.swap(true, Ordering::SeqCst) {
            return;
        }
        tracing::warn!(
            channel = id,
            "the announcement channel can be viewed by others"
        );
        self.board.error(
            "notify channel",
            None,
            format!(
                "the announcement channel ({id}) can be viewed by others in the server, so \
                 nothing is posted there: the announcements stay in the DM until only the owners \
                 and the bot can view it"
            ),
        );
        self.quiet_to_owner(format!(
            "-# <#{id}> can be viewed by others in the server, so I post no announcement there: \
             they stay in your DM until only you and the bot can view it (or set [discord] \
             notify_channel to another channel)"
        ));
    }

    /// Whether the found channel `c` may carry the announcements: no one but
    /// the owners and the bot can view it, and the bindings file does not bind
    /// it as a shared place. Before the bot is known nothing is judged: it is
    /// looked at again.
    fn private_enough(&self, c: &Value, guild: &str, id: u64) -> Result<bool, Why> {
        if self.bot_id() == 0 {
            return Err(Why::Other(anyhow::anyhow!("the bot is not known yet")));
        }
        Ok(self.private_by(c, guild, id))
    }

    /// The same judgment, the bot known.
    fn private_by(&self, c: &Value, guild: &str, id: u64) -> bool {
        let owners = self.owner_ids();
        let shared_place = self.binds(&target_of(id)) && !self.is_private(&target_of(id));
        !shared_place && !viewable_by_others(c, guild, &owners, self.bot_id())
    }

    /// The channel: recorded, or a configured id, or one of that name, or
    /// made. `None`: found, but others can view it (said, not used).
    async fn find_notify_channel(
        &self,
        guild: &str,
        wanted: &str,
    ) -> Result<Option<(u64, String)>, Why> {
        let name_of = |c: &Value| c["name"].as_str().unwrap_or("").to_string();
        let recorded: Option<Record> = self.core.store.get_meta(RECORD_KEY).ok().flatten();
        let mut found = None;
        if let Some(r) = recorded.filter(|r| r.wanted == wanted && r.guild == guild) {
            found = self
                .get_channel_json(r.channel)
                .await?
                .filter(|c| text_in(c, guild).is_some());
        }
        if found.is_none() && is_id(wanted) {
            let c = self.get_channel_json(wanted.parse().unwrap_or(0)).await?;
            let c = c.filter(|c| text_in(c, guild).is_some());
            found = Some(c.ok_or_else(|| Why::NoChannel(wanted.to_string()))?);
        } else if found.is_none() {
            let req = Request::builder(&HttpRoute::GetChannels {
                guild_id: guild.parse().unwrap_or(0),
            })
            .build()?;
            let all: Vec<Value> = self.http.request::<Vec<Value>>(req).await?.model().await?;
            found = all.into_iter().find(|c| {
                text_in(c, guild).is_some()
                    && c["name"]
                        .as_str()
                        .is_some_and(|n| n.eq_ignore_ascii_case(wanted))
            });
        }
        let made = found.is_none();
        let c = match found {
            Some(c) => c,
            None => {
                let topic = "Theseus's announcements: the morning note, the digests, the \
                             self-improvement news, and every note that asks nothing.";
                self.make_private_text(guild, wanted, topic).await?
            }
        };
        let id = text_in(&c, guild)
            .or_else(|| c["id"].as_str()?.parse().ok())
            .ok_or_else(|| Why::Other(anyhow::anyhow!("the announcement channel has no id")))?;
        if !made && !self.private_enough(&c, guild, id)? {
            self.say_notify_open(id);
            return Ok(None);
        }
        let name = name_of(&c);
        let r = Record {
            guild: guild.to_string(),
            channel: id,
            wanted: wanted.to_string(),
            name: name.clone(),
        };
        if let Err(e) = self.core.store.put_meta(RECORD_KEY, &r) {
            tracing::warn!(error = %format!("{e:#}"), "the announcement channel was not recorded");
        }
        Ok(Some((id, name)))
    }

    /// The channel's lane and its place bound private with the DM's ceiling,
    /// as the task home's: an FYI goes only to a place this daemon binds, and
    /// a press there is judged as a private place's. A channel the bindings
    /// file binds already is its own place and keeps it.
    fn notify_lane(self: &Arc<Self>, channel: u64, guild: &str, name: &str) {
        let target = target_of(channel);
        // Stood down and found again: a lane still retiring is kept.
        self.retired.lock().unwrap().remove(&target);
        if self.lane(&target).is_some() {
            return;
        }
        let dm = self.owner_dm_place();
        if let Some(dm) = &dm {
            self.pings.set(&target, self.pings.of(dm));
        }
        let label = format!("#{name}");
        self.start_lane(
            target.clone(),
            "channel",
            label.clone(),
            Some(channel),
            None,
        );
        let key = dm.as_deref().and_then(|t| t.strip_prefix("discord:"));
        let bits = key.map(|k| self.place_bits.get(k)).unwrap_or_default();
        let rule = &self.core.runner.place_rule;
        rule.bind_more(BoundPlace {
            persona: dm.as_deref().and_then(|t| rule.persona_of(t)),
            target,
            name: label,
            private: true,
            guild: Some(guild.to_string()),
            ceiling: bits.ceiling,
        });
    }

    /// The channel's presses and messages are the owner's DM place's, as the
    /// task home's are. A channel the bindings file binds keeps its own place.
    /// Routed only now, it is read for what he answered there before (`missed.rs`): a connection reads what it knows.
    pub(super) fn route_notify_channel(self: &Arc<Self>, place: &mpsc::UnboundedSender<PlaceMsg>) {
        let Some(c) = self.task_posts.notify.channel() else {
            return;
        };
        if self.place_bits.has(&format!("channel:{c}")) {
            return;
        }
        let owners: Vec<u64> = self
            .core
            .runner
            .place_rule
            .owners(&self.core.cfg)
            .iter()
            .filter_map(|o| o.strip_prefix("discord:")?.parse().ok())
            .collect();
        let new = {
            let mut r = self.routes.lock().unwrap();
            r.users.entry(c).or_insert(owners);
            r.by_channel.insert(c, place.clone()).is_none()
        };
        if new {
            self.place_began(c, None);
        }
    }

    /// The channel the last run found or made, whether or not it stands yet.
    pub(super) fn recorded_notify_channel(&self) -> Option<u64> {
        let r: Option<Record> = self.core.store.get_meta(RECORD_KEY).ok().flatten();
        r.map(|r| r.channel)
    }
}

impl Place {
    /// A message in the announcement channel: `notify here|off|where` are
    /// said there as in any private place of the owner's; anything else starts
    /// nothing, and one quiet line says where the conversation is.
    pub(super) async fn in_notify_channel(&self, i: &Inbound) {
        if i.bot {
            return;
        }
        let channel = i.channel;
        let line = match super::guilds::notify::words(&i.text) {
            Some(Control::NotifyPlace(said)) => {
                let by = format!("discord:{}", i.author);
                self.notify_place_at(said, &by, Some(channel.get()))
            }
            _ => POINTER.to_string(),
        };
        let none = twilight_model::channel::message::AllowedMentions::default();
        let sent = self
            .shared
            .http
            .create_message(channel)
            .content(&line)
            .flags(MessageFlags::SUPPRESS_NOTIFICATIONS)
            .allowed_mentions(Some(&none))
            .await;
        if let Err(e) = sent {
            tracing::warn!(error = %e, "the announcement channel's answer was not sent");
        }
    }
}

#[cfg(test)]
impl Shared {
    /// A binding over the same store looks for the channel as a start does.
    pub(crate) async fn look_for_notify_channel(
        self: &Arc<Self>,
        guild: &str,
        wanted: &str,
    ) -> Option<u64> {
        let n = &self.task_posts.notify;
        *n.wanted.lock().unwrap() = Some((guild.to_string(), wanted.to_string()));
        self.ensure_notify_channel().await;
        n.channel()
    }
}

#[cfg(test)]
mod tests {
    use super::viewable_by_others;
    use serde_json::json;

    const G: &str = "100000000000000001";

    fn with(overwrites: serde_json::Value) -> serde_json::Value {
        json!({"id": "5", "type": 0, "permission_overwrites": overwrites})
    }

    /// Hidden from `@everyone` with only the owners and the bot let in is
    /// private; no overwrite at all, `@everyone` not denied, or a role or a
    /// member let in who is neither, is not.
    #[test]
    fn only_a_channel_hidden_from_all_but_the_owners_and_the_bot_is_private() {
        let hidden = json!({"id": G, "type": 0, "allow": "0", "deny": "1024"});
        let owner = json!({"id": "7", "type": 1, "allow": "1024", "deny": "0"});
        let bot = json!({"id": "9", "type": 1, "allow": "3072", "deny": "0"});
        let private = with(json!([hidden, owner, bot]));
        assert!(!viewable_by_others(&private, G, &[7], 9));
        assert!(viewable_by_others(&with(json!([])), G, &[7], 9));
        assert!(viewable_by_others(&json!({"id": "5"}), G, &[7], 9));
        let not_denied = json!({"id": G, "type": 0, "allow": "0", "deny": "2048"});
        assert!(viewable_by_others(
            &with(json!([not_denied, owner])),
            G,
            &[7],
            9
        ));
        let guest = json!({"id": "8", "type": 1, "allow": "1024", "deny": "0"});
        assert!(viewable_by_others(
            &with(json!([hidden, owner, guest])),
            G,
            &[7],
            9
        ));
        let role = json!({"id": "300", "type": 0, "allow": "1024", "deny": "0"});
        assert!(viewable_by_others(
            &with(json!([hidden, owner, role])),
            G,
            &[7],
            9
        ));
        // A member let in to post but not to view lets no one in.
        let writer = json!({"id": "8", "type": 1, "allow": "2048", "deny": "0"});
        assert!(!viewable_by_others(
            &with(json!([hidden, owner, writer])),
            G,
            &[7],
            9
        ));
    }
}

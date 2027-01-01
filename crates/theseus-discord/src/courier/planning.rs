//! A reply's post folds its turn's planning away (issue 153). A child of
//! `courier`.
//!
//! While a turn runs, what it writes before it calls a tool streams into the
//! place as its other words do. Which of those words were planning is the
//! core's to say, at the turn's end, in the reply's own post
//! (`body["planning"]`, the loops). In a place that folds its turns' steps, the
//! post then, in this order:
//!
//! 1. asks the place for the turn's fold with its planning
//!    (`Shared::fold_planning`), and writes it: the fold's message has its
//!    **Show planning** button before any word of the planning goes;
//! 2. writes the reply, its planning left out;
//! 3. deletes the messages the stream wrote the planning to, and settles.
//!
//! So planning is never hidden with no button to show it: a restart between
//! two of the steps sends the post again, which does each step again over
//! what is there. When the place cannot fold it (it shows its steps open, it
//! no longer speaks for this session, it does not answer) or Discord refuses
//! the fold, the reply is written as it was before: planning and all.
//!
//! A turn with no steps to show here has no fold's message yet, and a new one
//! would stand under the reply the stream has already written: the planning's
//! first message becomes the fold instead, where it is, and a row of its own
//! says so (`became`): a restart finds that message by the fold's key, as it
//! finds any other, and takes no other message of the turn for it.

use std::collections::BTreeSet;

use serde_json::{json, Value};
use theseus_kernel::Action;
use theseus_protocol::{LedgerKind, TurnSubmitResult};
use twilight_model::id::Id;

use super::{Lane, Plan, SendErr, Write};
use crate::policy;
use crate::render::fold::SUFFIX;
use crate::render::{self, Buttons, Op};

/// What a lane keeps of the planning a post folds away.
#[derive(Default)]
pub(super) struct Folding {
    /// The planning's messages, by key: they go once the reply is written.
    pub(super) gone: Vec<String>,
    /// The fold's key, whose message is never one of them.
    fold: String,
    /// The fold as the post last wrote it: its place sends the same state as
    /// live progress too, after any older one still on its way here, so that
    /// an older one never comes last. The same again is not written again.
    echo: Option<(String, String, Buttons)>,
}

impl Folding {
    /// Whether a live state is the one the post wrote already.
    pub(super) fn wrote(&mut self, key: &str, content: &str, buttons: &Buttons) -> bool {
        self.echo
            .take_if(|(k, ..)| k == key)
            .is_some_and(|(_, c, b)| c == content && b == *buttons)
    }
}

/// The loops whose words are planning, as the post says; none when leaving
/// them out would leave the reply with nothing to say.
pub(super) fn planning_of(body: &Value, texts: &[(u32, String)]) -> BTreeSet<u32> {
    let loops: BTreeSet<u32> = body["planning"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| u32::try_from(i.as_u64()?).ok())
        .collect();
    let left = |(i, t): &(u32, String)| !loops.contains(i) && !t.trim().is_empty();
    if texts.iter().any(left) {
        loops
    } else {
        BTreeSet::new()
    }
}

impl Lane {
    /// A reply's post: its planning folded away first, where the place folds.
    pub(super) async fn reply_in_place(
        &mut self,
        a: &Action,
        body: &Value,
    ) -> Result<Plan, SendErr> {
        let channel = self.place_channel().await?;
        let turn = body["turn_id"].as_str().unwrap_or("");
        let prefix = format!("{turn}:");
        let streamed = self.msgs.keys().any(|k| k.starts_with(&prefix));
        let texts = self.masked_reply_texts(body);
        let loops = planning_of(body, &texts);
        let (planning, reply): (Vec<_>, Vec<_>) =
            texts.iter().cloned().partition(|(i, _)| loops.contains(i));
        let texts = match self.fold_away(a, turn, channel, &planning).await? {
            true => reply,
            false => texts,
        };
        Ok(self.reply(body, channel, &texts, streamed))
    }

    /// The turn's fold, written with its planning: false when it was not, and
    /// the planning stays in sight. An error is Discord's absence: the post
    /// waits, with nothing hidden.
    async fn fold_away(
        &mut self,
        a: &Action,
        turn: &str,
        channel: u64,
        planning: &[(u32, String)],
    ) -> Result<bool, SendErr> {
        if planning.is_empty() {
            return Ok(false);
        }
        let words = planning.iter().map(|(_, t)| t.clone()).collect();
        let shared = self.shared.clone();
        let Some(Op::Upsert {
            key,
            content,
            buttons,
        }) = shared
            .fold_planning(&a.session_id, &self.target, turn, words)
            .await
        else {
            return Ok(false);
        };
        let mut gone = self.planning_keys(turn, planning);
        let mut became = None;
        if self.find(&key).await.is_none() {
            if let Some(first) = gone.first().cloned() {
                if let Some(at) = self.find(&first).await {
                    self.msgs.remove(&first);
                    self.sent.remove(&first);
                    self.touch(&key);
                    self.msgs.insert(key.clone(), at);
                    self.seal(&first);
                    gone.remove(0);
                    became = Some((first, at));
                }
            }
        }
        let fold = Write {
            key: key.clone(),
            channel,
            content: content.clone(),
            buttons: buttons.clone(),
            reply_to: None,
            message: None,
            mentions: vec![],
            ping: false,
        };
        match self.write(&fold).await {
            // A state of the fold that waits here is older than this one: the
            // place sent this one to the lane before it answered, and the lane
            // takes nothing in while it posts. Written after it, the older one
            // would take the button away with the planning already gone.
            Ok(Some(_)) => self.live.retain(|o| o.key() != Some(key.as_str())),
            Ok(None) => return Ok(false),
            Err(e) if e.away => return Err(e),
            Err(e) => {
                tracing::warn!(target = %self.target, turn, error = %e.message, "a turn's planning was not folded: Discord refused its fold");
                return Ok(false);
            }
        }
        // The row rides with the post's settle at the latest: until then the
        // post is sent again, and finds the message by its first key.
        if let Some((was, at)) = became {
            self.became(&key, &was, at);
        }
        self.folding.echo = Some((key, content, buttons));
        // The stream's later states of them are dropped, as a reply's are.
        for k in &gone {
            self.seal(k);
        }
        self.folding.gone = gone;
        self.folding.fold = fold.key;
        Ok(true)
    }

    /// The keys the stream wrote `planning` under, in order: as many parts as
    /// its words make, and any more it is known to have written.
    fn planning_keys(&self, turn: &str, planning: &[(u32, String)]) -> Vec<String> {
        let mut out = Vec::new();
        for (li, text) in planning {
            let parts = render::split_text(&render::fence_tables(text), render::PART_LIMIT);
            let prefix = format!("{turn}:L{li}:p");
            let written = |k: &&String| k.starts_with(&prefix) && policy::is_text_part(k);
            let more = self.msgs.keys().filter(written).count();
            out.extend((0..parts.len().max(more)).map(|i| format!("{prefix}{i}")));
        }
        out
    }

    /// Where `key`'s message is, from the lane's map or its durable rows.
    async fn find(&mut self, key: &str) -> Option<(u64, u64)> {
        match self.msgs.get(key).copied() {
            Some(m) => Some(m),
            None => self.recall(key).await,
        }
    }

    /// The reply is written: the messages its planning streamed into go. One
    /// already gone is as it should be; one Discord will not delete stays, and
    /// says again what the fold holds.
    pub(super) async fn clear_planning(&mut self) -> Result<(), SendErr> {
        for key in self.folding.gone.clone() {
            let fold = self.msgs.get(&self.folding.fold).copied();
            let at = self.find(&key).await;
            // The planning's message became the fold in an earlier try, and
            // its row still has its first name.
            if at.is_some() && at == fold {
                self.msgs.remove(&key);
                self.sent.remove(&key);
                continue;
            }
            if let Some((c, m)) = at {
                let deleted = self
                    .shared
                    .http
                    .delete_message(Id::new(c), Id::new(m))
                    .await;
                match deleted.map_err(|e| SendErr::of(&e)) {
                    Ok(_) => {}
                    Err(e) if e.gone => {}
                    Err(e) if e.away => return Err(e),
                    Err(e) => {
                        tracing::warn!(target = %self.target, key, error = %e.message, "a folded planning message was not deleted")
                    }
                }
                self.msgs.remove(&key);
                self.sent.remove(&key);
            }
        }
        self.folding.gone.clear();
        Ok(())
    }

    /// The message `at`, written as `was`, is the fold `key` now: a row under
    /// that key, as the create of a fold has.
    fn became(&self, key: &str, was: &str, (channel, message): (u64, u64)) {
        self.shared.core.binding_ledger_soon(
            LedgerKind::DiscordMessageOut,
            None,
            json!({"place": self.label, "target": self.target, "message_id": message.to_string(),
                   "channel": channel.to_string(), "part": key, "was": was, "ping": false, "held": false}),
        );
    }

    /// Whether the rows say `at` is the message of the fold `fold`, for a turn
    /// the lane has let go: rows written around when that message was made, or,
    /// for one that became a fold when its reply was delivered, at any time
    /// since the turn began.
    pub(super) async fn fold_row(&self, fold: &str, at: (u64, u64)) -> bool {
        let made = self.durable_around(at.1).await;
        if let Some(m) = made.get(fold) {
            return *m == at;
        }
        // Only a message of this turn can have become its fold.
        let turn = fold.strip_suffix(SUFFIX).unwrap_or(fold);
        let of_turn = |k: &str| k.strip_prefix(turn).is_some_and(|r| r.starts_with(":L"));
        if !made.iter().any(|(k, m)| *m == at && of_turn(k)) {
            return false;
        }
        self.durable_until(at.1, fold).await == Some(at)
    }

    /// Whether the turn's session is a task's: a task is a subagent (issue 28).
    pub(super) fn is_task(&self, result: Option<&TurnSubmitResult>) -> bool {
        result.is_some_and(|r| {
            self.shared
                .core
                .store
                .get_session::<theseus_core::session::SessionRecord>(&r.session_id)
                .ok()
                .flatten()
                .is_some_and(|s| s.task.is_some())
        })
    }

    /// Complete loop text is masked before any message boundary is chosen.
    pub(super) fn masked_reply_texts(&self, body: &Value) -> Vec<(u32, String)> {
        self.shared
            .core
            .outbox
            .reply_texts(body)
            .into_iter()
            .map(|(i, text)| (i, self.shared.core.exits.text(&text).0.into_owned()))
            .collect()
    }
}

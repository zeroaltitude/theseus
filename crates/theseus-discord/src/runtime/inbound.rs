//! A message for a turn, how it comes in, and its attachments downloading (a
//! child of `runtime`, apart from it for the shape budget's file ceiling).

use std::sync::Arc;

use serde_json::json;
use theseus_protocol::{Attachment, DiscordOrigin, LedgerKind};
use tokio::sync::mpsc;
use twilight_model::channel::Message;
use twilight_model::id::marker::{ChannelMarker, GuildMarker, MessageMarker};
use twilight_model::id::Id;

use super::missed::Receipt;
use super::{bots, made_places, strip_mentions, Place, PlaceMsg, Resolved, Shared};
use crate::files;

/// One message for a turn: who wrote it, what it says, its files (still
/// downloading, theseus-9g2), its Discord id, and where it was written.
pub(super) struct Inbound {
    pub(super) author: String,
    pub(super) author_id: u64,
    pub(super) text: String,
    pub(super) files: Option<Pending>,
    pub(super) message: Id<MessageMarker>,
    pub(super) channel: Id<ChannelMarker>,
    /// None in a DM.
    pub(super) guild: Option<Id<GuildMarker>>,
    /// The turn whose reply this message replies to (theseus-rha2): the
    /// router places the message in that turn's thread, certain.
    pub(super) reply_turn: Option<String>,
    /// A message of this bot's the message replies to whose turn this
    /// process does not hold (sent before a restart): the turn is read back
    /// from its durable row as the message is submitted (issue 44).
    pub(super) reply_unheld: Option<u64>,
    /// The task whose Follow mirror this message replies to
    /// (theseus-esxyb): the owner's word to that task.
    pub(super) task: Option<String>,
    /// The message it answers, when that may be a report that was moved to this channel (`task_moved.rs`).
    pub(super) answers: Option<u64>,
    /// A bot wrote it, one the place lists (issue 76): its words are a turn's
    /// alone. It runs no control and joins no turn already running.
    pub(super) bot: bool,
    /// Written while Theseus was away, and read afterwards (`missed.rs`).
    pub(super) missed: bool,
    /// Held until the message is dealt with (`missed.rs`).
    pub(super) receipt: Receipt,
}

impl Inbound {
    /// Who wrote it and where, as the core judges an answer (a typed
    /// `/trust`).
    pub(super) fn origin(&self) -> DiscordOrigin {
        DiscordOrigin {
            user_id: self.author_id.to_string(),
            channel_id: self.channel.to_string(),
            guild_id: self.guild.map(|g| g.to_string()),
        }
    }
}

/// A message's attachments, downloading in their own task: the gateway loop
/// awaits each message's handler, so it never waits on a download.
pub(super) struct Pending {
    pub(super) metas: Vec<files::FileMeta>,
    pub(super) task: tokio::task::JoinHandle<Vec<Attachment>>,
}

impl Pending {
    /// The entries for `turn.submit`. A task that never reported back lists
    /// its files as failed downloads; the message itself still goes.
    pub(super) async fn wait(self) -> Vec<Attachment> {
        match self.task.await {
            Ok(v) => v,
            Err(e) => files::lost(&self.metas, &e.to_string()),
        }
    }
}

/// A place's mailbox, and what goes into it.
type Heard = (mpsc::UnboundedSender<PlaceMsg>, Inbound);

impl Shared {
    /// Whether `m` is this bot's own, or a webhook's, which is never heard:
    /// the binding's own persona posts are webhooks' (issue 76).
    pub(super) fn is_our_own(&self, m: &Message) -> bool {
        m.author.id.get() == self.bot_id() || (m.author.bot && m.webhook_id.is_some())
    }

    /// A message the gateway sent. While its channel is read for what was
    /// missed there, it waits its turn (`missed.rs`).
    pub(super) fn on_message(self: Arc<Self>, m: &Message) {
        if self.is_our_own(m) || self.waits_its_turn(m) {
            return;
        }
        if let Some((to, i)) = self.hear(m, false, None) {
            let _ = to.send(PlaceMsg::Inbound(i));
        }
    }

    /// The one way in for a message, whether it has just come or was `missed`
    /// and read afterwards (for the binding `of` of its channel): the place it is for, and the message as the place
    /// takes it. None when it starts nothing: heard before, answered here (a
    /// reply that answers a card), or not for Theseus.
    pub(super) fn hear(
        self: &Arc<Self>,
        m: &Message,
        missed: bool,
        of: Option<u64>,
    ) -> Option<Heard> {
        // Dropped on the way, it is passed over.
        let mut receipt = self.claim(m.channel_id.get(), m.id.get(), of)?;
        // A bot answers no question by a reply.
        let bot = m.author.bot;
        if made_places::message(self, m) {
            return None; // from a place a task has left (build 306)
        }
        if !bot {
            // A person wrote, an answer to a card too: the bots' run starts again.
            self.bots.person_wrote(m.channel_id.get());
            if self.heard(m, missed, &mut receipt) {
                return None; // an answer to a needs-you question is no turn (theseus-suvpe)
            }
        }
        let (found, bot_roles) = {
            let r = self.routes.lock().unwrap();
            let found = r.resolve(
                Some(m.channel_id.get()),
                m.guild_id.is_some(),
                Some(m.author.id.get()),
            );
            (found, r.bot_roles.clone())
        };
        // None: not a place of ours.
        let Resolved {
            place: tx,
            allowed,
            mention_only,
        } = found?;
        // A bot must address Theseus wherever it is (issue 76).
        if (mention_only || bot) && !self.addressed_to_us(m, &bot_roles) {
            return None; // talk in a shared channel that is not for Theseus
        }
        if bot {
            if !self.bot_heard(m) {
                return None; // unlisted, an owner's id, or past the bots' limit (issue 76)
            }
        } else if !allowed {
            self.board.update(|s| s.ignored += 1);
            self.core.binding_ledger(
                LedgerKind::DiscordIgnored,
                None,
                json!({"channel": m.channel_id.to_string(), "author": m.author.name, "author_id": m.author.id.to_string(), "reason": "not in this place's users"}),
            );
            return None;
        }
        if m.guild_id.is_none() {
            let _ = tx.send(PlaceMsg::DmChannel(m.channel_id));
        }
        let text = match (bot, mention_only) {
            (true, _) => bots::words(
                &m.author.name,
                &strip_mentions(&m.content, self.bot_id(), &bot_roles),
                !m.attachments.is_empty(),
            ),
            (false, true) => strip_mentions(&m.content, self.bot_id(), &bot_roles),
            (false, false) => m.content.clone(),
        };
        if text.trim().is_empty() && m.attachments.is_empty() {
            return None;
        }
        // The downloads run beside the gateway loop; the place's submit
        // waits for them, so the message keeps its place in line.
        let files = (!m.attachments.is_empty()).then(|| {
            let metas: Vec<files::FileMeta> =
                m.attachments.iter().map(files::FileMeta::of).collect();
            let task = tokio::spawn(files::fetch_all(
                self.files_http.clone(),
                metas.clone(),
                self.caps,
            ));
            Pending { metas, task }
        });
        self.board.update(|s| s.messages_in += 1);
        let inbound = Inbound {
            author: m.author.name.clone(),
            author_id: m.author.id.get(),
            text,
            files,
            message: m.id,
            channel: m.channel_id,
            guild: m.guild_id,
            reply_turn: self.reply_turn_of(m),
            reply_unheld: self.reply_unheld_of(m),
            // A bot speaks to no task through its Follow mirror (issue 76).
            task: self.reply_task_of(m).filter(|_| !bot),
            answers: self.answers_here(m),
            bot,
            missed,
            receipt: self.accept(receipt)?,
        };
        Some((tx, inbound))
    }
}

impl Place {
    /// `m` reached the place: when, for whom the lane answers, and its row,
    /// which names the way it came (`via`) when it is for a task.
    pub(super) fn came_in(&mut self, m: &Inbound, via: Option<&str>) {
        self.last_activity_ms = theseus_protocol::now_unix_ms();
        let _ = self.lane.send(super::LaneMsg::Author(m.author_id));
        let mut row = json!({"place": self.label, "author": m.author, "chars": m.text.chars().count(), "message_id": m.message.to_string()});
        if let Some(p) = &m.files {
            row["attachments"] = json!(p.metas.len());
        }
        for flag in via.into_iter().chain(m.missed.then_some("missed")) {
            row[flag] = json!(true);
        }
        self.shared
            .core
            .binding_ledger(LedgerKind::DiscordMessageIn, Some(&self.session_id), row);
    }
}

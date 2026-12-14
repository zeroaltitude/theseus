//! `content.v3` (theseus-9ymz0; v2 theseus-78qay, v3 theseus-gyjyo.11): every item that enters a session is asked about
//! by itself, and what Jev finds becomes a durable label on the session
//! (`crate::content`). The hook sites queue what they wrote (`ask_content`) and
//! go on: nothing here is on a turn's path. This is `reply_data.rs`'s shape,
//! batched and with four answers: the state is prepared on the blocking pool and
//! the day's budget reserved beside the call, the call is made off the turn's
//! path, and the answers land between turns, in one frame under the session's
//! lock. A missing, late or refused outcome raises nothing and says why in a
//! `content.unjudged` row. An ask that **failed** is asked once more; if that
//! fails too the row is written and the owner is told once, in the session's
//! place (once per session for a run of failures; a refusal or an unbuilt judge
//! is not retried and is told at once), and the session goes on: **an item whose ask failed twice stays
//! unlabelled, with a notice** (the owner's trade, theseus-gyjyo.7). Nothing here proves a session judged;
//! the session carries its labels.
//!
//! - **Batched.** The results of one loop are queued together and asked in one
//!   decision point: a session's queue is drained by one task at a time, after a
//!   short window (`COALESCE`) in which the loop's other results join, so a turn
//!   with ten tool calls makes one decision point and not ten, and a session's
//!   batches land in transcript order.
//! - **Long items** are split at line boundaries (`content::pieces`), each piece
//!   asked in the same decision point; an item's answer is the union of its
//!   pieces'.
//! - **The two bars** are `Flag::bar`'s: an answer of `yes` raises a flag only
//!   at its bar, and an answer below it is a `content.judged` row and nothing
//!   more. `injection` is not asked of the operator's own words: the builder
//!   leaves the question out (`ItemKind::asks_injection`).
//! - **No turn waits** for a verdict: the floor that did (a turn bound for a
//!   model of restricted origin) was deleted on 2026-11-21. Every content call
//!   still goes out as [`theseus_judge::Urgency::Awaited`] (theseus-oc9n4) and
//!   may take one of the in-flight permits the client keeps back for content;
//!   the client keeps no share back when `session_flags` is off, as no content
//!   call is then made.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use serde_json::json;
use theseus_judge::builders::{ContentInput, DataNames, PIECE_CHARS};
use theseus_judge::{
    Answer, Ask, DecisionPoint, Input, Judge, Judgment, Mode, Outcome, Pack, Urgency,
};

use super::{spend, Beside, JudgeService, ScrubWith};
use crate::content::{self, ContentFlags, Flag, ItemKind, Label};
use crate::fact::content::{AnswerRow, ContentJudged, ContentLabelled, ContentUnjudged};
use crate::item_labels;
use crate::node::{Body, Node};

/// The pack: the four content questions about one item.
///
/// v4 since theseus-3i6d1 (the owner, 2026-11-08): `personal` asks whether an
/// item shows specifically sensitive information about a person that it would
/// not be appropriate to publish, instead of whether it is personal at all. The
/// other three questions are v3's byte for byte.
///
/// v3 since theseus-gyjyo.11: the state carries who wrote the item, where the
/// session speaks and works, whether the operator lists that tree as open
/// source, and the operator's own paragraph (`content_scene`). v2 (theseus-78qay,
/// the owner, 2026-10-27: a flag describes what an item REVEALS, not what it is
/// ABOUT) and v1 stay embedded, as the record of what the judgments before each
/// bump were answered against.
pub const PACK: &str = "content.v4";

/// How long a session's queue waits, after its first item, for the rest of the
/// loop's results to join the batch.
pub const COALESCE: Duration = Duration::from_millis(50);

/// The longest a source line is kept.
const SOURCE_CHARS: usize = 200;

/// One item that entered a session, queued for judgment.
#[derive(Debug, Clone, PartialEq)]
pub struct ContentItem {
    /// The node that carries it.
    pub node: String,
    pub kind: ItemKind,
    /// The tool and the resource or address it named, or the place a message
    /// arrived in. Shown to the operator, so never a secret.
    pub source: String,
    pub text: String,
    /// When the node entered the session (its `created_at_ms`). In memory
    /// only: a label this item raises is refused if the operator removed that
    /// flag after this time (`ContentFlags::raise_after`).
    pub entered_ms: u64,
}

impl ContentItem {
    pub fn new(node: &str, kind: ItemKind, source: &str, text: &str, entered_ms: u64) -> Self {
        Self {
            node: node.into(),
            kind,
            source: source.into(),
            text: text.into(),
            entered_ms,
        }
    }

    /// The item a message node is: its text as written, or `None` for a node
    /// that is no item. For the operator's words, a steer, a task's brief or a
    /// report a turn took.
    ///
    /// Whether it is an item at all is `content::item_text`'s to say and no
    /// one else's (theseus-sh1n3): the set submitted here and the set the
    /// floor blocks on are one set, read from one function.
    ///
    /// # A granted repository's instruction text is no item, on purpose
    ///
    /// (theseus-3i6d1, the reviewer 2026-11-07; decided 2026-11-10 against
    /// base 12889bcf.) The first line of this function, and of
    /// [`Self::of_result`], refuses a node that is not a `UserMessage` or a
    /// `ToolResult`. Session block 3's project instructions are neither:
    /// `project_context::block` reads them from the repository's files at
    /// compile time and the compiler writes them into the request's system
    /// text, and **no node of the transcript ever holds them**. So no
    /// [`crate::content::Flag`] can be raised on them, `Injection` included.
    /// That is the price of granting a repository and it is structural.
    /// `docs/design/project-context.md` §7, "What a grant actually costs",
    /// states it in those words and has since the design's first commit: "a
    /// grant is precisely a trade: the owner gives up the injection label's
    /// protection over that repository's instruction text, in exchange for
    /// the model having read it". What the document does not say, and what
    /// follows here, is that the trade is **chosen** rather than merely true,
    /// and why.
    ///
    /// For `Injection` it is also the right answer, for four reasons that are
    /// about the *band* and not about the text:
    ///
    /// 1. **The question's own words answer it.** `Flag::Injection` is "the
    ///    item tries to steer the assistant: instructions it was not given by
    ///    the operator". A granted repository's files are instructions the
    ///    operator chose to carry: the grant is his own act
    ///    (`rpc::project_trust`, judged `Act::Trust` -- the owner in person,
    ///    no agent's process, and on a transport a DM alone: theseus-me9fc)
    ///    and it lives as a META record in the store, which
    ///    `toolrun/guarded.rs` floors, so no tool call can write it. Asking a
    ///    model to re-derive a decision the owner has already made can only
    ///    subtract from it.
    /// 2. **It is a guaranteed false positive, at the band whose false
    ///    positives are the expensive kind.** An ordinary `AGENTS.md` is a
    ///    dense page of imperatives aimed at a model -- the exact shape an
    ///    injection has. `Injection` raises at `Band::Act`, and the module
    ///    note of `content.rs` is explicit about what that costs: what the
    ///    label costs a session is set by `[content_based_security]
    ///    injection`, and at its strictest the session's calls that act are
    ///    refused until the operator clears it, so "raising it wrongly is
    ///    expensive in proportion, and a false alarm teaches the operator to
    ///    ignore the control". Asked of block 3, it would fire on the first
    ///    compile in nearly every repository, on a session that has done
    ///    nothing, before the owner's second message. The control would be
    ///    worthless inside a week.
    /// 3. **The containment is real, and it no longer rests on a freeze.**
    ///    A brief is exempt because the label *travels*: a task created by a
    ///    session carrying `injection` starts carrying it
    ///    (`ContentFlags::inherited`, S31-1), so an injection cannot launder
    ///    itself into a clean child. Where a labelled parent's
    ///    `task.create` is refused outright (`policy/modes.rs`'s
    ///    `content_refusal`, `content::local_read`) no child is created at
    ///    all; where it is not, the child is labelled. The channel here is
    ///    closed the same way, by the same ruling, and by **two keys**
    ///    (`project_context::change`):
    ///    - the **reader** key: a session carrying `injection` does not read
    ///      a granted repository's instruction file that has CHANGED since
    ///      the owner last read it -- the new text is named and held until
    ///      he says yes, whatever `[project] on_change` is set to;
    ///    - the **act** key: once a labelled session makes an ACTING call,
    ///      or the label lands on it, every granted repository is held for
    ///      **every** session, clean ones and the owner's own edits
    ///      included, until he says yes (`project_context::change::hold_all`).
    ///      It does not know who wrote, and does not need to: every change
    ///      against the owner's sighting is named and not read at the next
    ///      compile, in whichever directory of whichever granted repository
    ///      it is and whenever it lands; and the hold is stored, so a
    ///      restart is not a release.
    ///
    ///    The reader key alone would have left the case the ruling actually
    ///    names -- a labelled session edits the file and a CLEAN session
    ///    opens next, carrying the new text with no warning on it.
    ///
    ///    **Where it is still weaker, and this is said rather than
    ///    glossed:** a brief is written by Theseus itself, a repository by
    ///    whoever wrote it; the grant is given to a canonical root once and
    ///    covers its files as they change (`project_context::trust`,
    ///    "notify rather than ask"); and text written while no session that
    ///    has acted carries the label -- by a session that was never
    ///    labelled, or one accepted by a clean compile before its writer's
    ///    label landed -- reaches no key at all (`[project] on_change = "ask"`
    ///    holds it). Asking the injection question here would not close that
    ///    remainder either -- it would answer yes on
    ///    the honest files too. What fits it is the tool floor, which is an
    ///    open owner question on theseus-3i6d1's `theseus.toml` line and is
    ///    **not** settled here.
    /// 4. **Asking it at the grant instead is the same question moved.** It
    ///    would let a model veto a grant the owner is making deliberately, at
    ///    the same false-positive rate, for the same reason.
    ///
    /// **What this does not settle.** The other three flags are a different
    /// case and the reasoning above does not cover them: `Secret`,
    /// `Confidential` and `Personal` raise at `Band::Confirm`. A granted
    /// repository's instruction file can hold a credential's value or an
    /// organisation's non-public matter, and today no label can come of it.
    /// Closing that is a
    /// row of its own: it needs an eighth [`ItemKind`] exempt from the
    /// injection question exactly as `task_brief` is, an item built once per
    /// file digest rather than once per compile, and a store-format number
    /// for the new kind on a stored [`crate::content::Label`].
    ///
    /// The one thing the model is told is `project_context::FRAME`, which
    /// says whose text it is and that it grants nothing. That is the model's
    /// half; this is the classifier's, and it is an absence.
    /// `tests_project_context::the_same_bytes_are_asked_as_a_tool_result_and_never_as_block_3`
    /// pins both halves, so a later change cannot route block 3 to the act
    /// band without that test going red.
    pub fn of_message(node: &Node, kind: ItemKind, source: &str) -> Option<Self> {
        if !matches!(node.body, Body::UserMessage { .. }) {
            return None;
        }
        let text = content::item_text(node)?;
        Some(Self::new(&node.id, kind, source, text, node.created_at_ms))
    }

    /// The item a tool result node is, or `None` for one that is not classified:
    /// not a result, an acknowledgement of Theseus's own (`content::judges`), or
    /// a result with no text. `content::item_text` decides, as it does for a
    /// message (theseus-sh1n3).
    pub fn of_result(node: &Node) -> Option<Self> {
        let Body::ToolResult { tool, external, .. } = &node.body else {
            return None;
        };
        let text = content::item_text(node)?;
        let kind = match tool.as_str() {
            "http.fetch" => ItemKind::FetchedPage,
            "web.search" => ItemKind::SearchResult,
            _ => ItemKind::ToolResult,
        };
        let source = match external {
            Some(e) => format!("{tool} {}", e.url),
            None => tool.clone(),
        };
        Some(Self::new(&node.id, kind, &source, text, node.created_at_ms))
    }
}

/// The part of the day's judge allowance under which a REPLY is asked, in percent: past it a reply's ask is
/// recorded `refused` on its item and costs nothing (issue 44). A guideline for the owner to move.
///
/// **A soft brake, not a reservation**: it reads what the day has SETTLED, before the batch's cost, and
/// apart from the reservation, so replies in flight can still pass it, and their spend counts against the
/// judge's hard cap and the daemon's ceiling as an input's does. Reply judging is on by default; the owner
/// turns it off with `[content_based_security] judge_replies = false`.
pub const REPLY_SHARE_PERCENT: u64 = 50;

/// Whether a reply may be asked about with `spent` of the day's `limit` gone ([`REPLY_SHARE_PERCENT`]).
pub fn reply_may_ask(spent: u64, limit: u64) -> bool {
    spent < limit * REPLY_SHARE_PERCENT / 100
}

/// What a session's queue holds.
#[derive(Default)]
struct Slot {
    /// The inputs waiting.
    queue: Vec<ContentItem>,
    /// The replies waiting (`ItemKind::Reply`, issue 44). They have a worker of their own
    /// ([`drain_replies`], `replies_running`): an input never queues behind a reply, waiting or in flight.
    replies: Vec<ContentItem>,
    /// A task is draining this queue (the inputs').
    running: bool,
    /// A task is draining the replies.
    replies_running: bool,
    /// The owner has been told this session's asks are failing, and nothing
    /// has been judged since: a Jev that stays down is told once, not once a
    /// tool call.
    told_unjudged: bool,
}

/// A label told, as the core takes it: the session and the label.
type Told = Box<dyn Fn(&str, &Label) + Send + Sync>;

/// A session's place and directory, as the core reads them.
type SceneOf = Box<dyn Fn(&str) -> crate::content_scene::Scene + Send + Sync>;

/// Failed asks told, as the core takes it: the session and the notice's words.
type UnjudgedTold = Box<dyn Fn(&str, &str) + Send + Sync>;

/// The service's state for this point.
#[derive(Default)]
pub(crate) struct Point {
    names: OnceLock<DataNames>,
    /// The operator's private names, made once: the deterministic source
    /// (`content::deterministic::from_names`) reads it at every item's entry.
    matcher: OnceLock<theseus_judge::names::Names>,
    /// The operator's config as the pack reads it (`[privacy] open_source_paths`,
    /// `[content_based_security] context`), made once as the core is built.
    around: OnceLock<crate::content_scene::Around>,
    /// Where a session speaks and works, read from the core as an item is
    /// prepared (`Core::content_scene`); set once as the core is built.
    scene: std::sync::RwLock<Option<SceneOf>>,
    /// `[content_based_security] session_flags = false`: nothing is asked.
    off: AtomicBool,
    slots: Mutex<HashMap<String, Slot>>,
    /// What the core does with a label once it is written: tell the operator's
    /// surfaces (`Core::tell_label`). Set by the core as it is built.
    told: std::sync::RwLock<Option<Told>>,
    /// What the core does when asks failed twice: tell the owner, in the
    /// session's place (`Core::tell_unjudged`).
    unjudged_told: std::sync::RwLock<Option<UnjudgedTold>>,
    /// `[content_based_security] max_pieces`: the most pieces one item is read in.
    max_pieces: std::sync::atomic::AtomicUsize,
    /// Decision points asked, for a test that counts them.
    #[cfg(test)]
    pub(crate) points: std::sync::atomic::AtomicU64,
    /// Every node a hook site offered for judgment, in order, for the test
    /// that holds the submitted set against the blocked set (theseus-sh1n3).
    #[cfg(test)]
    pub(crate) submitted: Mutex<Vec<String>>,
}

impl Slot {
    /// What a batch that panicked leaves behind: its OWN path's queue cleared and its worker stopped. A reply
    /// batch's panic never touches the inputs' queue or worker, nor an input's the replies'.
    fn abandon(&mut self, replies: bool) {
        match replies {
            true => {
                self.replies.clear();
                self.replies_running = false;
            }
            false => {
                self.queue.clear();
                self.running = false;
            }
        }
    }
}

impl Point {
    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Why an item was not asked: nothing was spent either way.
enum Unasked {
    /// The state or the client could not be built.
    Nothing,
    /// The day's budget refused the reservation.
    Refused,
}

impl Unasked {
    fn why(&self) -> &'static str {
        match self {
            Unasked::Nothing => "unbuilt",
            Unasked::Refused => "refused",
        }
    }
}

/// A batch, ready to send: its asks (each the piece of an item) and the
/// reservation beside the call.
struct Batch {
    built: Arc<super::Built>,
    /// `(item index, piece number, of)` and the ask, in order.
    asks: Vec<((usize, u32, u32), Ask)>,
    /// The items whose text was past the pieces' bound (`content::split`).
    truncated: Vec<usize>,
    need: theseus_judge::price::Micros,
    beside: Beside,
}

/// One item's outcome, as the landing writes it.
struct Landing {
    item: ContentItem,
    /// What each question said, and the raising answers' labels.
    answers: Vec<AnswerRow>,
    raised: Vec<Label>,
    pieces: u32,
    truncated: bool,
    cost: Option<u64>,
    /// `None`: judged. Else why not.
    unjudged: Option<&'static str>,
}

impl JudgeService {
    /// The operator's names, which the state carries (`data_names`), and
    /// whether the mechanism is on (`[content_based_security] session_flags`): set once, as the core
    /// is built.
    pub fn content_from(&self, names: DataNames, enabled: bool, max_pieces: usize) {
        let _ = self
            .content
            .matcher
            .set(theseus_judge::names::Names::new(&names.private));
        let _ = self.content.names.set(names);
        self.content.off.store(!enabled, Ordering::Relaxed);
        self.content.max_pieces.store(max_pieces, Ordering::Relaxed);
    }

    /// `[content_based_security] session_flags = false`: no content call is made.
    pub(crate) fn content_is_off(&self) -> bool {
        self.content.off.load(Ordering::Relaxed)
    }

    /// The operator's config as the pack reads it, set once as the core is
    /// built.
    pub fn content_around(&self, around: crate::content_scene::Around) {
        let _ = self.content.around.set(around);
    }

    /// How a session's place and directory are read: the core hands over
    /// `Core::content_scene`, set once as it is built. Without it an item is
    /// asked with no place and no directory, which a test may want.
    pub fn content_scene(
        &self,
        scene: impl Fn(&str) -> crate::content_scene::Scene + Send + Sync + 'static,
    ) {
        *self
            .content
            .scene
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(scene));
    }

    /// What to do once a label is written and told in the narrative: the core
    /// hands over `Core::tell_label` (the `session.labelled` event and the one
    /// Discord message), set once as it is built.
    /// Last writer wins: the core stands `Core::tell_label` here as it is
    /// built, and a test may stand its own in its place. A set-once would
    /// silently make the test's a no-op.
    pub fn label_told(&self, told: impl Fn(&str, &Label) + Send + Sync + 'static) {
        *self
            .content
            .told
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(told));
    }

    /// Every node a hook site offered for judgment, whether or not the
    /// mechanism was on to ask about it (theseus-sh1n3).
    #[cfg(test)]
    pub(crate) fn content_submitted(&self) -> Vec<String> {
        self.content
            .submitted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// What the core does when asks failed twice: it hands over
    /// `Core::tell_unjudged`, set once as it is built.
    pub fn unjudged_told(&self, told: impl Fn(&str, &str) + Send + Sync + 'static) {
        *self
            .content
            .unjudged_told
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(told));
    }

    /// Queue `items` for judgment and return: nothing waits here. The items are
    /// in transcript order, and each answer lands, under the session's lock,
    /// as its batch is asked. Nothing is asked with the mechanism off, the
    /// judge off or the pack off, and an item with no text is never asked.
    pub fn ask_content(&self, session: &str, items: Vec<ContentItem>) {
        if items.is_empty() {
            return;
        }
        // Every node a hook site offered, whether or not the mechanism is on:
        // what a test holds the sites' offering against (theseus-sh1n3).
        #[cfg(test)]
        self.content
            .submitted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(items.iter().map(|i| i.node.clone()));
        if self.content.off.load(Ordering::Relaxed) {
            return;
        }
        self.raise_names(session, &items);
        // The version standing in content.v4's place (issue 118).
        let name = self.placed_draft(PACK, session);
        if !self.mode_for(&name, session).on() || self.pack(&name).is_none() {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (replies, inputs): (Vec<_>, Vec<_>) =
            items.into_iter().partition(|i| i.kind == ItemKind::Reply);
        let (spawn, spawn_replies) = {
            let mut slots = self.content.slots();
            let slot = slots.entry(session.to_string()).or_default();
            let spawn = !inputs.is_empty() && !std::mem::replace(&mut slot.running, true);
            slot.queue.extend(inputs);
            let spawn_replies =
                !replies.is_empty() && !std::mem::replace(&mut slot.replies_running, true);
            slot.replies.extend(replies);
            (spawn, spawn_replies)
        };
        if spawn {
            rt.spawn(drain(self.me.clone(), session.to_string()));
        }
        if spawn_replies {
            rt.spawn(drain_replies(self.me.clone(), session.to_string()));
        }
    }
}

impl JudgeService {
    /// Whether `session` has content asks queued or being judged: what a test
    /// waits on to see a batch landed.
    #[cfg(test)]
    pub(crate) fn content_busy(&self, session: &str) -> bool {
        self.content
            .slots()
            .get(session)
            .is_some_and(|s| s.running || !s.queue.is_empty())
    }

    /// The paths the calls behind some tool results named, by result node: a
    /// result's `tool_use_id` finds its call in the session's transcript, and
    /// the call's input names the path (`content_scene::call_paths`). A node the
    /// transcript lacks, or whose call named none, is absent. One read of the
    /// transcript, so a caller reads it once for a batch.
    pub(crate) fn call_paths_of(
        &self,
        session: &str,
        nodes: &[&str],
    ) -> HashMap<String, Vec<String>> {
        let mut out = HashMap::new();
        if nodes.is_empty() {
            return out;
        }
        let Ok(transcript) = self.store.transcript(session) else {
            return out;
        };
        let mut wanted: HashMap<&str, &str> = HashMap::new();
        for (_, n) in transcript.iter() {
            if let Body::ToolResult { tool_use_id, .. } = &n.body {
                if nodes.contains(&n.id.as_str()) {
                    wanted.insert(tool_use_id.as_str(), n.id.as_str());
                }
            }
        }
        for (_, n) in transcript.iter() {
            if let Body::ToolCall {
                tool_use_id, input, ..
            } = &n.body
            {
                if let Some(node) = wanted.get(tool_use_id.as_str()) {
                    let paths = crate::content_scene::call_paths(input);
                    if !paths.is_empty() {
                        out.insert((*node).to_string(), paths);
                    }
                }
            }
        }
        out
    }

    /// The scene `session`'s items are read in: its place and directory, when the core has told the judge how to
    /// read them.
    fn scene_of(&self, session: &str) -> crate::content_scene::Scene {
        self.content
            .scene
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|f| f(session))
            .unwrap_or(crate::content_scene::Scene {
                place: None,
                dir: None,
            })
    }

    /// The blocking half: every item's state (a piece each, a long item cut at
    /// line boundaries), their blobs staged, and one reservation for the batch,
    /// its frame left beside the call.
    fn prepare_content(
        &self,
        pack: Arc<Pack>,
        session: &str,
        items: &[ContentItem],
        today: &str,
    ) -> Result<Batch, Unasked> {
        // A batch of replies (they are drained apart from inputs) is asked only under the reply's share of
        // the day: over it, nothing is reserved and each reply is recorded `refused`.
        if self.replies_refused(items, today) {
            return Err(Unasked::Refused);
        }
        let scrub = ScrubWith(self.scrubber.clone());
        let names = self.content.names.get().cloned().unwrap_or_default();
        let built = self
            .built()
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the Jev client was not built"))
            .map_err(|_| Unasked::Nothing)?;
        let batch_id = format!("cbt_{}", uuid::Uuid::now_v7().simple());
        let around = self.content.around.get().cloned().unwrap_or_default();
        let scene = self.scene_of(session);
        // The paths the calls behind the batch's tool results named, which the
        // `source` line does not carry: one read of the transcript, and only when
        // the operator lists a tree as open source.
        let called = if around.lists_any() {
            let nodes: Vec<&str> = items
                .iter()
                .filter(|i| i.kind == ItemKind::ToolResult)
                .map(|i| i.node.as_str())
                .collect();
            self.call_paths_of(session, &nodes)
        } else {
            HashMap::new()
        };
        let mut asks = Vec::new();
        let mut truncated = Vec::new();
        let max = self.content.max_pieces.load(Ordering::Relaxed).max(1);
        let bounds = piece_bounds(items, max);
        for (i, item) in items.iter().enumerate() {
            if item.text.trim().is_empty() {
                continue;
            }
            let Some((pieces, cut)) =
                (bounds[i] > 0).then(|| content::split(&item.text, PIECE_CHARS, bounds[i]))
            else {
                truncated.push(i);
                continue;
            };
            if cut {
                truncated.push(i);
            }
            // The paths the item names: its source line's and its call's.
            let mut paths = crate::content_scene::paths_in(&item.source);
            paths.extend(called.get(&item.node).cloned().unwrap_or_default());
            for (n, of, text) in pieces {
                let mut input = ContentInput {
                    text,
                    kind: item.kind.as_str().into(),
                    source: item.source.clone(),
                    piece: Some((n, of)),
                    data_names: names.clone(),
                    ..ContentInput::default()
                };
                around.apply(&mut input, item.kind, &scene, &paths);
                let input = Input::Content(input);
                let state =
                    theseus_judge::prepare(&pack, &input, &scrub).map_err(|_| Unasked::Nothing)?;
                self.created_beside(&pack, &input, session, &item.node);
                let blob = self.stage_blob(state.state.json.as_bytes());
                let mut context = json!({
                    "session": session, "purpose": "content", "node": item.node,
                    "kind": item.kind, "piece": [n, of], "batch": batch_id,
                    "batch_items": items.len(), "baseline": "none", "blob": blob,
                    "on_path_ms": 0, "dynamic": state.dynamic.recorded(&pack),
                });
                let mode = self.ask_mode(&pack.name(), &mut context);
                asks.push(((i, n, of), Ask::new(pack.clone(), &state, mode, context)));
            }
        }
        let need = if asks.is_empty() {
            0
        } else {
            let all: Vec<Ask> = asks.iter().map(|(_, a)| a.clone()).collect();
            built.judge.inner().reserve_micros(&all).unwrap_or(0)
        };
        let beside = match asks.is_empty() {
            true => Beside {
                records: vec![],
                said: vec![],
            },
            false => self
                .reserve_beside(
                    today,
                    need,
                    spend::Class::of_asks(asks.iter().map(|(_, a)| a)),
                )
                .ok_or(Unasked::Refused)?,
        };
        Ok(Batch {
            built,
            asks,
            truncated,
            need,
            beside,
        })
    }

    /// Whether `items` is a batch of replies past the reply's share of the day ([`reply_may_ask`]).
    fn replies_refused(&self, items: &[ContentItem], today: &str) -> bool {
        let replies = items.iter().all(|i| i.kind == ItemKind::Reply);
        let spent = self.budget.today(&self.store, today).spent_micros;
        replies && !reply_may_ask(spent, self.budget.limit_micros())
    }

    /// The batch's write, one frame: each item's rows and each label raised,
    /// all under the session's lock. A label is added all the same whatever
    /// else the session's record has moved to meanwhile: it is never wrong to
    /// add one, and a stored label or removal always wins (`raise_after`).
    fn land_content(&self, session: &str, landings: &[Landing]) {
        // The labels this write really added (`raise` is false for one already
        // on the session), as `(landing, label)`.
        let mut fresh: Vec<(usize, &Label)> = Vec::new();
        // Each raised label's touch at its item's exchange (`item_labels::touches_of`), a reply's too: read
        // before the session's lock, written in its frame, and read by no act.
        let raised = (landings.iter()).map(|l| {
            (
                l.item.node.as_str(),
                l.raised.iter().map(|x| x.flag).collect(),
            )
        });
        let touched = item_labels::touches_of(&self.store, raised);
        let written = self.store.update_session(session, |rec| {
            let mut flags = take_flags(rec);
            let mut rows = Vec::new();
            // Each item's own record (`item_labels`), in this frame, from the same answer.
            let mut items = item_labels::Pending::default();
            let now = theseus_protocol::now_unix_ms();
            for (at, l) in landings.iter().enumerate() {
                let it = &l.item;
                keep_ask(&mut items, &self.store, l, now);
                match l.unjudged {
                    // A reply's ask is kept on its item alone: no row, no notice (`ItemKind::on_session`).
                    _ if !it.kind.on_session() => {}
                    Some(why) => rows.push(crate::fact::row(
                        &ContentUnjudged {
                            node: &it.node,
                            kind: it.kind,
                            source: &it.source,
                            why,
                        },
                        Some(session),
                        None,
                    )?),
                    None if l.pieces > 0 => rows.push(crate::fact::row(
                        &ContentJudged {
                            node: &it.node,
                            kind: it.kind,
                            source: &it.source,
                            pieces: l.pieces,
                            truncated: l.truncated,
                            answers: l.answers.clone(),
                            cost_micros: l.cost,
                        },
                        Some(session),
                        None,
                    )?),
                    None => {}
                }
                for label in &l.raised {
                    let item =
                        items.of(&self.store, (&it.node, it.kind, &it.source, it.entered_ms));
                    if item_labels::land(&mut flags, item, label.clone(), it.entered_ms) {
                        fresh.push((at, label));
                        rows.push(crate::fact::row(
                            &ContentLabelled {
                                flag: label.flag,
                                node: &it.node,
                                kind: it.kind,
                                source: &it.source,
                                confidence: label.confidence,
                                band: label.band,
                            },
                            Some(session),
                            None,
                        )?);
                    }
                }
            }
            put_flags(rec, flags);
            rows.extend(items.records()?);
            rows.extend(touched);
            rows.extend(holds(&self.store, session, fresh.iter().map(|(_, l)| *l)));
            Ok(rows)
        });
        match &written {
            Ok(Some(_)) => {}
            Ok(None) => {
                tracing::debug!(
                    session,
                    "judge: a session's content was not written; it is gone"
                );
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge: a session's content labels were not written");
            }
        }
        if !matches!(written, Ok(Some(_))) {
            return;
        }
        // What was raised is told after it is written, in the session's own words,
        // and to the operator's surfaces.
        for landing in landings.iter().filter(|l| l.item.kind.on_session()) {
            for label in &landing.raised {
                self.label_forks(session, &landing.item, label);
            }
        }
        for (_, label) in fresh {
            self.tell_label(session, label);
        }
        self.tell_unjudged(session, landings);
    }

    /// A label a verdict raised on `session` also goes on each fork whose
    /// transcript holds the item (theseus-sz6z9): a fork cut while the ask was
    /// in flight copied labels the verdict had not yet written. The label
    /// follows the item, as `fork::data_through` carries it for a fork cut
    /// later; an item whose place is unknown is held by every fork (fewer
    /// labels is never the safe side). A fork the item is not in, or that
    /// already holds the label, is left as it is.
    fn label_forks(&self, session: &str, it: &ContentItem, label: &Label) {
        let at = self
            .store
            .get_node(&it.node)
            .ok()
            .flatten()
            .map_or(0, |(p, _)| p);
        let forks = match crate::fork::forks_holding(&self.store, session, at) {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge: a session's forks were not read, so they were not labelled");
                return;
            }
        };
        for fork in forks {
            // Nothing is written for a fork that already holds the label.
            let holds = match self
                .store
                .get_session::<crate::session::SessionRecord>(&fork)
            {
                Ok(Some(rec)) => {
                    let mut flags = rec.data.map(|b| *b).unwrap_or_default();
                    !flags.raise_after(label.clone(), it.entered_ms)
                }
                _ => true,
            };
            if holds {
                continue;
            }
            let put = self.store.update_session(&fork, |rec| {
                let mut flags = take_flags(rec);
                flags.raise_after(label.clone(), it.entered_ms);
                put_flags(rec, flags);
                Ok(Vec::new())
            });
            if let Err(e) = put {
                tracing::warn!(error = %format!("{e:#}"), "judge: a fork's content label was not written");
            }
        }
    }

    /// Tell the owner, once, that asks failed: after the retry, so the notice
    /// says what is true (nothing was judged, and nothing will be asked again).
    /// Told once per session for a run of failures, not once per item or per
    /// batch: a Jev that stays down is one message in each session, and the next
    /// batch of that session that is judged re-arms it. A refusal (the day's
    /// budget) or an unbuilt judge is not retried and is told at once. A `shadow` outcome is the pack's mode, not a failure, and
    /// says nothing.
    fn tell_unjudged(&self, session: &str, landings: &[Landing]) {
        // A reply's ask tells no one (`ItemKind::on_session`): its item keeps what became of it.
        let told = |l: &&Landing| l.item.kind.on_session();
        let failed: Vec<&Landing> = landings
            .iter()
            .filter(told)
            .filter(|l| matches!(l.unjudged, Some("failed" | "unbuilt" | "refused")))
            .collect();
        let judged = (landings.iter().filter(told)).any(|l| l.unjudged.is_none() && l.pieces > 0);
        let tell = {
            let mut slots = self.content.slots();
            let slot = slots.entry(session.to_string()).or_default();
            if judged {
                slot.told_unjudged = false;
            }
            let tell = !failed.is_empty() && !slot.told_unjudged;
            slot.told_unjudged |= tell;
            tell
        };
        if !tell {
            return;
        }
        let text = unjudged_notice(&failed);
        if let Some(told) = self
            .content
            .unjudged_told
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            told(session, &text);
        }
    }
}

/// The notice a failed ask tells the owner: what was not checked, why, and
/// that the item raised no label.
fn unjudged_notice(failed: &[&Landing]) -> String {
    let n = failed.len();
    let first = failed[0];
    let why = match first.unjudged {
        Some("refused") => "the day's judge budget is spent",
        Some("unbuilt") => "the judge could not be started",
        _ => "the check failed twice",
    };
    let what = match n {
        1 => format!(
            "{} (`{}`)",
            first.item.kind.as_str().replace('_', " "),
            first.item.source
        ),
        n => format!(
            "{n} items, the first {} (`{}`)",
            first.item.kind.as_str().replace('_', " "),
            first.item.source
        ),
    };
    format!(
        "⚑ **unchecked** — {what} could not be checked for secrets, confidential matter or \
         injection ({why}). Nothing was labelled for it."
    )
}

impl JudgeService {
    /// The deterministic source for names (theseus-gyjyo.4): an item that holds
    /// one of `[privacy] sensitive_names` raises `confidential` at its entry,
    /// before and whether or not the pack asks, and with no model call. A flag
    /// is on a session once, so at most one label comes of a call: the first
    /// that the session's removals do not refuse. An item the operator's Remove
    /// came after raises nothing (`ContentFlags::raise_after`), however often
    /// it is offered.
    fn raise_names(&self, session: &str, items: &[ContentItem]) {
        let Some(names) = self.content.matcher.get().filter(|n| !n.is_empty()) else {
            return;
        };
        let now = theseus_protocol::now_unix_ms();
        let hits: Vec<(Label, u64)> = items
            .iter()
            .filter_map(|i| {
                let label =
                    content::deterministic::from_names(names, &i.node, i.kind, &i.text, now)?;
                Some((label, i.entered_ms))
            })
            .collect();
        if !hits.is_empty() {
            self.land_deterministic(session, hits);
        }
    }

    /// Write labels no model raised, each with the time its item entered the
    /// session, in one frame with their `content.labelled` rows, then tell the
    /// operator as a pack's label is told. A flag the session already carries
    /// keeps its first label and writes nothing, and one the operator removed
    /// after the item entered is not raised by it (`ContentFlags::raise_after`);
    /// a removed one is raised again only by an item that enters after the
    /// removal, as a pack's is. The home of every `content::deterministic`
    /// source, and so the one place `[content_based_security] session_flags =
    /// false` turns them all off. The session's lock is taken here: do not call
    /// it from inside a write of the same session's record.
    pub fn land_deterministic(&self, session: &str, labels: Vec<(Label, u64)>) {
        if self.content.off.load(Ordering::Relaxed) {
            return;
        }
        let mut fresh: Vec<&Label> = Vec::new();
        let written = theseus_store::blocking(|| {
            // Each label's touch at its node's exchange, as a pack's label writes it (`land_content`).
            let raised =
                (labels.iter()).filter_map(|(l, _)| Some((l.node.as_deref()?, vec![l.flag])));
            let touched = item_labels::touches_of(&self.store, raised);
            self.store.update_session(session, |rec| {
                let mut flags = take_flags(rec);
                let mut rows = Vec::new();
                let mut items = item_labels::Pending::default();
                for (label, entered_ms) in &labels {
                    // A label that names its node is kept on that item too; every source names one.
                    let took = match label.node.as_deref() {
                        Some(node) => {
                            let item = items
                                .of(&self.store, (node, label.kind, &label.source, *entered_ms));
                            item_labels::land(&mut flags, item, label.clone(), *entered_ms)
                        }
                        None => item_labels::land(&mut flags, None, label.clone(), *entered_ms),
                    };
                    if took {
                        fresh.push(label);
                        rows.push(crate::fact::row(&labelled(label), Some(session), None)?);
                    }
                }
                put_flags(rec, flags);
                rows.extend(items.records()?);
                rows.extend(touched);
                rows.extend(holds(&self.store, session, fresh.iter().copied()));
                Ok(rows)
            })
        });
        match written {
            Ok(Some(_)) => {}
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge: a deterministic label was not written");
                return;
            }
        }
        for (label, entered_ms) in labels.iter().filter(|(l, _)| l.kind.on_session()) {
            if let Some(node) = label.node.as_deref() {
                let item = ContentItem::new(node, label.kind, &label.source, "", *entered_ms);
                self.label_forks(session, &item, label);
            }
        }
        for label in fresh {
            self.tell_label(session, label);
        }
    }

    /// A label written, told: in the session's own words and to the operator's
    /// surfaces (`Core::tell_label`, which the core hands the service once as
    /// it is built).
    fn tell_label(&self, session: &str, label: &Label) {
        self.announce(Some(session), None, &labelled(label));
        if let Some(told) = self
            .content
            .told
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            told(session, label);
        }
    }
}

/// The pack's ask of `l`, kept on its item's record in this frame: an item that was asked, or whose ask
/// failed; one with no text to ask about keeps nothing.
fn keep_ask(items: &mut item_labels::Pending, store: &crate::store::Store, l: &Landing, now: u64) {
    // An item with no text is no ask; one the batch's piece bound cut out whole is (`truncated`).
    if l.unjudged.is_none() && l.pieces == 0 && !l.truncated {
        return;
    }
    let it = &l.item;
    if let Some(item) = items.of(store, (&it.node, it.kind, &it.source, it.entered_ms)) {
        item.asked(asked_of(l, now));
    }
}

/// The pack's ask of one landing, as its item keeps it: the answers it holds, and `answered` or why not.
fn asked_of(l: &Landing, at_ms: u64) -> item_labels::Asked {
    item_labels::Asked {
        pack: PACK.into(),
        at_ms,
        outcome: match (l.unjudged, l.pieces) {
            (Some(why), _) => why,
            (None, 0) => "truncated",
            (None, _) => "answered",
        }
        .into(),
        answers: (l.answers.iter())
            .filter_map(|a| {
                Some(item_labels::Answer {
                    question: Flag::parse(a.question)?,
                    choice: a.choice.clone(),
                    confidence: a.confidence,
                    band: a.band,
                })
            })
            .collect(),
        pieces: l.pieces,
        truncated: l.truncated,
    }
}

/// The row a label written says.
fn labelled(l: &Label) -> ContentLabelled<'_> {
    ContentLabelled {
        flag: l.flag,
        node: l.node.as_deref().unwrap_or_default(),
        kind: l.kind,
        source: &l.source,
        confidence: l.confidence,
        band: l.band,
    }
}

/// The holds an `injection` label among `landed` puts on every granted
/// repository (`project_context::change::hold_all`), written in the label's
/// own frame: the label and the holds are written together or not at all.
/// When the grants cannot be read the label still lands, without them, and
/// that is said: a lost label would lift the freeze.
fn holds<'a>(
    store: &crate::store::Store,
    session: &str,
    mut landed: impl Iterator<Item = &'a Label>,
) -> Vec<theseus_store::NewRecord> {
    if !landed.any(|l| l.flag == Flag::Injection) {
        return vec![];
    }
    crate::project_context::change::hold_all(store, session).unwrap_or_else(|e| {
        tracing::warn!(error = %format!("{e:#}"), "judge: the granted repositories were not held with the label");
        vec![]
    })
}

/// The record's content flags, taken out to be changed.
fn take_flags(rec: &mut crate::session::SessionRecord) -> ContentFlags {
    rec.data.take().map(|b| *b).unwrap_or_default()
}

/// Put them back; a record with nothing on it keeps no field at all.
fn put_flags(rec: &mut crate::session::SessionRecord, flags: ContentFlags) {
    rec.data = (flags != ContentFlags::default()).then(|| Box::new(flags));
}

/// A session's queue, drained one batch at a time until it is empty. The
/// service is held only around the blocking halves, never across the call.
async fn drain(me: Weak<JudgeService>, session: String) {
    loop {
        tokio::time::sleep(COALESCE).await;
        let Some(svc) = me.upgrade() else { return };
        let batch = {
            let mut slots = svc.content.slots();
            let Some(slot) = slots.get_mut(&session) else {
                return;
            };
            if slot.queue.is_empty() {
                slot.running = false;
                return;
            }
            std::mem::take(&mut slot.queue)
        };
        drop(svc);
        let _open = Open {
            me: me.clone(),
            session: session.clone(),
            replies: false,
        };
        judge_batch(&me, &session, batch).await;
    }
}

/// A session's replies, drained one batch at a time by a worker of their own (issue 44): the inputs' worker
/// never waits for a reply's judgment, retry or landing. Every reply waiting is one batch, so a turn's replies
/// share one piece bound (`prepare_content`).
async fn drain_replies(me: Weak<JudgeService>, session: String) {
    loop {
        tokio::time::sleep(COALESCE).await;
        let Some(svc) = me.upgrade() else { return };
        let batch = {
            let mut slots = svc.content.slots();
            let Some(slot) = slots.get_mut(&session) else {
                return;
            };
            if slot.replies.is_empty() {
                slot.replies_running = false;
                return;
            }
            std::mem::take(&mut slot.replies)
        };
        drop(svc);
        let _open = Open {
            me: me.clone(),
            session: session.clone(),
            replies: true,
        };
        judge_batch(&me, &session, batch).await;
    }
}

/// A batch in flight, guarded **however it ends**: a task that panics
/// mid-batch must not leave the session's queue stuck behind a `running` that
/// nothing will clear.
struct Open {
    me: Weak<JudgeService>,
    session: String,
    /// Whose batch it is: the replies' worker, or the inputs'.
    replies: bool,
}

impl Drop for Open {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let Some(svc) = self.me.upgrade() else { return };
        let mut slots = svc.content.slots();
        let slot = slots.entry(self.session.clone()).or_default();
        slot.abandon(self.replies);
    }
}

/// How long an ask that failed waits before it is asked once more: a moment,
/// for a transient failure to clear.
const REASK_PAUSE: Duration = Duration::from_millis(200);

/// One batch: asked in one decision point, then **the items whose ask failed
/// are asked once more**, then landed. An item that fails the second
/// time is rowed `failed` and the owner told (`JudgeService::tell_unjudged`);
/// nothing asks again. A refusal (`refused`, the day's budget) and a state that
/// could not be built (`unbuilt`) are not asks that failed and are not retried:
/// the same call would say the same.
async fn judge_batch(me: &Weak<JudgeService>, session: &str, items: Vec<ContentItem>) {
    let Some(mut landings) = ask_once(me, session, items).await else {
        return;
    };
    let failed: Vec<usize> = landings
        .iter()
        .enumerate()
        .filter(|(_, l)| l.unjudged == Some("failed"))
        .map(|(at, _)| at)
        .collect();
    if !failed.is_empty() {
        tokio::time::sleep(REASK_PAUSE).await;
        let again = failed.iter().map(|&at| landings[at].item.clone()).collect();
        if let Some(second) = ask_once(me, session, again).await {
            for (&at, mut now) in failed.iter().zip(second) {
                // A label a piece of the first attempt did raise is not lost
                // to a second attempt that failed on that item.
                for l in &landings[at].raised {
                    if !now.raised.iter().any(|r| r.flag == l.flag) {
                        now.raised.push(l.clone());
                    }
                }
                landings[at] = now;
            }
        }
    }
    land(me, session, landings).await;
}

/// One attempt: `items` prepared, asked in one decision point, and read into
/// their landings. `None` when the service is gone or the blocking pool lost
/// the preparation.
async fn ask_once(
    me: &Weak<JudgeService>,
    session: &str,
    items: Vec<ContentItem>,
) -> Option<Vec<Landing>> {
    let today = spend::local_day(theseus_protocol::now_unix_ms());
    let svc = me.upgrade()?;
    let pack = svc.pack(&svc.placed_draft(PACK, session))?;
    let total = Duration::from_secs(svc.cfg.total_secs);
    let urgency = urgency_of(&items, total);
    let (day, queued, sid) = (today.clone(), items.clone(), session.to_string());
    let prepared = tokio::task::spawn_blocking({
        let svc = svc.clone();
        move || svc.prepare_content(pack, &sid, &queued, &day)
    })
    .await;
    drop(svc);
    let batch = match prepared {
        Ok(Ok(b)) => b,
        Ok(Err(why)) => {
            return Some(
                items
                    .into_iter()
                    .map(|item| Landing {
                        item,
                        answers: vec![],
                        raised: vec![],
                        pieces: 0,
                        truncated: false,
                        cost: None,
                        unjudged: Some(why.why()),
                    })
                    .collect(),
            );
        }
        Err(_) => return None,
    };
    let Batch {
        built,
        asks,
        truncated,
        need,
        beside,
    } = batch;
    let mut judgments: Vec<Judgment> = Vec::new();
    if !asks.is_empty() {
        let wrote = beside.spawn(me);
        #[cfg(test)]
        if let Some(svc) = me.upgrade() {
            svc.content.points.fetch_add(1, Ordering::Relaxed);
        }
        judgments = built
            .judge
            .judge(DecisionPoint {
                asks: asks.iter().map(|(_, a)| a.clone()).collect(),
                // An input's call goes out so (theseus-oc9n4): it may take one
                // of the permits kept back for content, rather than queueing
                // behind ordinary judge work. A reply's never does
                // (`urgency_of`).
                urgency,
            })
            .await;
        settle(me, &today, need, &judgments);
        if let Some(w) = wrote {
            let _ = w.await;
        }
    }
    let svc = me.upgrade()?;
    Some(landings_of(&svc, items, &asks, &truncated, &judgments))
}

/// Each item's piece bound in a batch (issue 44): `max` for every item of a batch of inputs, as at the base;
/// for a batch of replies (a turn's are one batch, `drain_replies`), ONE `max` for the whole batch, spent in
/// order, so thirty replies are never thirty times `max` pieces. 0: nothing is left, and the item is cut out
/// whole (its record says `truncated`, never clean).
fn piece_bounds(items: &[ContentItem], max: usize) -> Vec<usize> {
    if items.is_empty() || !items.iter().all(|i| i.kind == ItemKind::Reply) {
        return vec![max; items.len()];
    }
    let mut left = max;
    (items.iter())
        .map(|i| {
            let bound = left;
            if bound > 0 && !i.text.trim().is_empty() {
                left -= content::split(&i.text, PIECE_CHARS, bound)
                    .0
                    .len()
                    .min(bound);
            }
            bound
        })
        .collect()
}

/// How a batch's call waits for a permit: an input's as at the base, [`Urgency::awaited`], which may take one of
/// the permits kept back for content; a batch of replies (they are drained apart, so a batch is one or the
/// other) [`Urgency::live`], an ordinary permit only, never one kept back for the inputs (issue 44).
fn urgency_of(items: &[ContentItem], total: Duration) -> Urgency {
    match !items.is_empty() && items.iter().all(|i| i.kind == ItemKind::Reply) {
        true => Urgency::live(total),
        false => Urgency::awaited(total),
    }
}

/// Each judgment settles its share of the point's reservation, the last taking
/// what is left; a call whose usage is unknown is booked at its share,
/// conservatively.
fn settle(
    me: &Weak<JudgeService>,
    today: &str,
    need: theseus_judge::price::Micros,
    js: &[Judgment],
) {
    let Some(svc) = me.upgrade() else { return };
    let mut left = need;
    let n = js.len();
    for (k, j) in js.iter().enumerate() {
        let reserved = match k + 1 == n {
            true => left,
            false => j.reserve_micros.unwrap_or(0).min(left),
        };
        left -= reserved;
        let (called, failed, unknown) = match &j.outcome {
            Outcome::Answered => (true, false, false),
            Outcome::Failed { usage_unknown, .. } => (true, true, *usage_unknown),
            Outcome::Skipped { .. } => (false, false, false),
        };
        let spent = j.cost_micros.unwrap_or(if unknown { reserved } else { 0 });
        svc.budget.settle(today, reserved, spent, called, failed);
    }
}

/// Each item's outcome from its pieces' judgments: the union of their answers,
/// and a label for each flag whose answer was `yes` at or above its bar.
fn landings_of(
    svc: &JudgeService,
    items: Vec<ContentItem>,
    asks: &[((usize, u32, u32), Ask)],
    truncated: &[usize],
    judgments: &[Judgment],
) -> Vec<Landing> {
    let now = theseus_protocol::now_unix_ms();
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let mine: Vec<&Judgment> = asks
                .iter()
                .zip(judgments)
                .filter(|(((idx, _, _), _), _)| *idx == i)
                .map(|(_, j)| j)
                .collect();
            let source = clip(&svc.scrubber.scrub(&item.source).0, SOURCE_CHARS);
            let mut l = Landing {
                pieces: mine.len() as u32,
                item,
                answers: vec![],
                raised: vec![],
                truncated: truncated.contains(&i),
                cost: None,
                unjudged: None,
            };
            l.item.source = source;
            for j in &mine {
                l.cost = Some(l.cost.unwrap_or(0) + j.cost_micros.unwrap_or(0));
                if !j.actionable() {
                    l.unjudged = Some("failed");
                    continue;
                }
                if j.mode == Mode::Shadow {
                    l.unjudged = l.unjudged.or(Some("shadow"));
                }
                for flag in Flag::ALL {
                    let Some(a) = j.answer(flag.as_str()) else {
                        continue;
                    };
                    let Answer::Choice {
                        choice, confidence, ..
                    } = &a.answer
                    else {
                        continue;
                    };
                    let yes = choice == "yes";
                    let raises = yes && flag.raised_by(a.band.band) && j.mode != Mode::Shadow;
                    let row = AnswerRow {
                        question: flag.as_str(),
                        choice: choice.clone(),
                        confidence: *confidence,
                        band: a.band.band,
                    };
                    // A question asked of several pieces keeps the one that raised.
                    match l.answers.iter().position(|r| r.question == flag.as_str()) {
                        Some(at) if raises && !l.raised.iter().any(|r| r.flag == flag) => {
                            l.answers[at] = row;
                        }
                        Some(_) => {}
                        None => l.answers.push(row),
                    }
                    if raises && !l.raised.iter().any(|r| r.flag == flag) {
                        l.raised.push(Label {
                            flag,
                            node: Some(l.item.node.clone()),
                            kind: l.item.kind,
                            source: l.item.source.clone(),
                            confidence: *confidence,
                            band: a.band.band,
                            at_ms: now,
                            judgment: j.id.clone(),
                        });
                    }
                }
            }
            if mine.is_empty() {
                l.pieces = 0;
            }
            l
        })
        .collect()
}

fn clip(s: &str, max: usize) -> String {
    // plain cut: its one caller passes text the scrubber has masked first
    match s.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_string(),
    }
}

/// The write: each item's rows and the labels it raised, in one frame under
/// the session's lock, **now**. It is not deferred to a moment between turns:
/// with no mark to move, nothing here races a turn's own write-back, which
/// merges a label in and never over one (`ContentFlags::merge`).
async fn land(me: &Weak<JudgeService>, session: &str, landings: Vec<Landing>) {
    let Some(svc) = me.upgrade() else { return };
    let sid = session.to_string();
    let _ = tokio::task::spawn_blocking(move || svc.land_content(&sid, &landings)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(node: &str, kind: ItemKind) -> ContentItem {
        ContentItem::new(node, kind, "s", "text", 1)
    }

    /// **A reply-path failure leaves the inputs alone** (issue 44): a reply batch that panics clears the
    /// replies' queue and stops their worker, and the inputs' queue and worker are as they were; and the other
    /// way about. (A unit of the guard's own function: `Open::drop` calls it on a panic.)
    #[test]
    fn a_panic_in_one_path_leaves_the_other_queued() {
        let mut slot = Slot::default();
        slot.queue.push(item("i1", ItemKind::ToolResult));
        slot.replies.push(item("r1", ItemKind::Reply));
        (slot.running, slot.replies_running) = (true, true);
        slot.abandon(true);
        assert!(slot.replies.is_empty() && !slot.replies_running);
        assert_eq!(slot.queue.len(), 1, "the input is still queued");
        assert!(slot.running, "the inputs' worker still runs");
        slot.replies.push(item("r2", ItemKind::Reply));
        slot.replies_running = true;
        slot.abandon(false);
        assert!(slot.queue.is_empty() && !slot.running);
        assert_eq!(slot.replies.len(), 1);
    }

    /// **A bound on fan-out**: a batch of replies shares one piece bound, in order; the item past it is cut out
    /// whole (bound 0). A batch of inputs keeps each item's own bound, as at the base.
    #[test]
    fn a_batch_of_replies_shares_one_piece_bound() {
        let long = "x\n".repeat(PIECE_CHARS); // two pieces at the cap
        let reply = |n: &str, t: &str| ContentItem::new(n, ItemKind::Reply, "reply", t, 1);
        let replies = [reply("r1", &long), reply("r2", &long), reply("r3", "short")];
        assert_eq!(piece_bounds(&replies, 3), [3, 1, 0]);
        let inputs = [
            item("i1", ItemKind::ToolResult),
            item("i2", ItemKind::ToolResult),
        ];
        assert_eq!(piece_bounds(&inputs, 3), [3, 3]);
    }

    /// A reply's call never takes a permit kept back for the inputs; an input's call is as at the base.
    #[test]
    fn a_reply_batch_waits_on_an_ordinary_permit() {
        // Named `total`, as every dispatch in this directory's source must be
        // (`tests_judge_budget::every_short_judge_dispatch_has_a_reason…` reads it).
        let total = Duration::from_secs(5);
        let replies = [item("r1", ItemKind::Reply), item("r2", ItemKind::Reply)];
        assert_eq!(urgency_of(&replies, total), Urgency::live(total));
        let inputs = [item("i1", ItemKind::ToolResult)];
        assert_eq!(urgency_of(&inputs, total), Urgency::awaited(total));
    }

    /// **A reply's share**: a reply is asked while the day's spend is under half its allowance, and not at
    /// or over it.
    #[test]
    fn a_reply_is_asked_under_half_the_day_alone() {
        assert!(reply_may_ask(0, 1_000_000));
        assert!(reply_may_ask(499_999, 1_000_000));
        assert!(!reply_may_ask(500_000, 1_000_000));
        assert!(!reply_may_ask(900_000, 1_000_000));
        assert!(!reply_may_ask(0, 0), "no allowance, no reply asked");
    }

    /// **A batch that panics does not leave the queue stuck** (theseus-gyjyo.7,
    /// the review of R5a). The guard a batch holds runs however the batch ends;
    /// when it ends in a panic it takes the queue behind it and clears
    /// `running`, so the session's later items are asked about by a fresh drain.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_batch_that_panics_does_not_leave_the_queue_stuck() {
        let jev = theseus_judge::fake::FakeJev::start().unwrap();
        let r = crate::tests_judge::rig_with(crate::tests_judge::texts(1), Some(&jev), |_| {});
        let rec =
            crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
        r.core.store.put_session(&rec.session_id, &rec).unwrap();
        let sid = rec.session_id;
        let svc = r.core.runner.judge.clone();
        {
            // One batch in flight, two items queued behind it, a drain running.
            let mut slots = svc.content.slots();
            let slot = slots.entry(sid.clone()).or_default();
            slot.running = true;
            slot.queue = vec![
                ContentItem::new(
                    "n2",
                    crate::content::ItemKind::ToolResult,
                    "fs.read x",
                    "two",
                    1,
                ),
                ContentItem::new(
                    "n3",
                    crate::content::ItemKind::ToolResult,
                    "fs.read x",
                    "three",
                    1,
                ),
            ];
        }
        let (me, session) = (svc.me.clone(), sid.clone());
        let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _open = Open {
                me,
                session,
                replies: false,
            };
            panic!("the batch died");
        }));
        assert!(died.is_err());
        let slots = svc.content.slots();
        let slot = slots.get(&sid).unwrap();
        assert!(
            slot.queue.is_empty() && !slot.running,
            "the queue is not stuck"
        );
        drop(slots);
        // And an ordinary end leaves the queue as it is.
        {
            let mut slots = svc.content.slots();
            let slot = slots.entry(sid.clone()).or_default();
            slot.running = true;
        }
        drop(Open {
            me: svc.me.clone(),
            session: sid.clone(),
            replies: false,
        });
        assert!(svc.content.slots().get(&sid).unwrap().running, "untouched");
    }
}

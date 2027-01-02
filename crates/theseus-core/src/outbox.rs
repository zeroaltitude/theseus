//! Durable delivery (theseus-q4v; spec §3.16, and the Discord binding's
//! delivery): what must reach a channel is an outbox post, written by the core
//! when it becomes true, whether or not a binding is connected. A binding only
//! delivers: it sends a target's posts in order, and settles each with the
//! message ids the channel gave.
//!
//! Posts are:
//! - a turn's reply: its loops' text, by node, and its footer;
//! - a confirm card, and the settle that says how its question closed;
//! - a notice the operator must see: a refused answer from a job's process, a
//!   restart onto a changed config, a failed turn, and the binding's own notes.
//!
//! A task's report is one too (DD7). Live progress is not: typing, and the
//! edits of a reply while its turn runs, stay the binding's, best-effort and
//! never replayed.
//!
//! Every settle says its delivery receipt (theseus-vug): `posted`,
//! `transport_failed` or `never_posted`, written by whoever tried to deliver
//! the post, kept in the settle's detail and so on the post's own record and
//! its ledger row. Nothing rebuilds delivery from an outcome afterwards, and
//! there is no `seen`.
//!
//! A session's posts go to the place whose record names it (the Discord
//! binding's `discord.session.<place>` meta): `discord:<place>`. A task's go
//! where its parent's went when it started (`task.place.<task session>`),
//! even after that place moves to a new session. And `discord:operator` is
//! wherever approvals go.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::{Action, ActionState, Completion, Kernel, Outcome, Post, RetryClass, Settled};
use theseus_protocol::{outbox::Receipt, OutboxStatus};
use theseus_store::{kinds, NewRecord, Store as _};

use crate::store::Store;

/// The Discord binding's place records: `discord.session.<place>` names the
/// session a place runs on (M3c).
pub const PLACE_META_PREFIX: &str = "discord.session.";
/// A task's record of where it reports (DD7): `task.place.<task session>`
/// names its parent's target when it started.
pub const TASK_META_PREFIX: &str = "task.place.";
/// Where a thread's replies go (theseus-rha2): `thread.shown.<thread session>`
/// names the target of the place its last message came from; empty, none.
pub const SHOWN_PREFIX: &str = "thread.shown.";
/// Where the reply to a wake or a task's report goes when its session posts
/// nowhere by then (theseus-4lx): `wake.target.<session>` names the target the
/// wake was set from, or the report was sent to, in the frame that took it.
/// It outlives the turn that took it, so the retry of a turn that failed
/// before its reply answers where the first would have.
pub const WAKE_TARGET_PREFIX: &str = "wake.target.";
/// Where approvals go, whichever DM that is.
pub const OPERATOR_TARGET: &str = "discord:operator";
/// Every kind the core stages to [`OPERATOR_TARGET`] (`to_operator`,
/// `stage_to_operator`). The Discord binding's guard test drives one of each
/// through the operator lane and wants every one to plan a write, so a kind
/// added here that routes nowhere fails there (theseus-haw2b). A new kind
/// staged to the operator goes in this list.
///
/// The list is held in both directions (theseus-gm7bd). *Listed routes* is
/// the guard test above. *Staged is listed* is two guards here, because the
/// list is kept by hand and nothing used to force a new call site onto it,
/// which is how the delivery failure haw2b fixed went unseen in the first
/// place:
/// - [`Outbox::to_operator`] and [`Outbox::stage_to_operator`] hold the kind
///   in debug builds, so any test that drives such a call fails loudly. That
///   is the only guard that can read a kind the call site computes;
/// - `the_operator_call_sites_name_only_listed_kinds` reads the crate's own
///   source and holds every call whose kind is a literal, so a new call site
///   no test exercises fails too. That is **13 of the 42 call sites, 31%**:
///   the rest build the body elsewhere or compute the kind, and only the
///   assertion above can see those.
///
/// Neither reaches a call whose kind is computed *and* which no test drives.
pub const OPERATOR_KINDS: &[&str] = &[
    "notice",
    "hands_alert",
    "restarted",
    "disk",
    "mcp_changed",
    "mcp_prompt_changed",
    "needs_you",
    "jev_notice",
    "jev_paused",
    "jev_labeled",
    "spend_ceiling",
    // Finished work that is live, or is on main and is not (build 326, `landing`).
    "landed",
    "retraction",
    "seal_card",
    // No producer since the link offer went (XD3): kept so an old staged card still delivers.
    "link_card",
    "initiative",
    // No producer since build 315: kept so an old staged card still delivers.
    "standing_card",
    "digest",
    "privacy_warning",
    "onto_card",
    "home_size",
    "persona_soul",
    "card_question",
    // An act done unasked, with its Undo (issue 57, `owner_note::told`).
    "told",
    // The owner's Sign in button for an MCP server, which a turn offers (issue 59).
    "mcp_sign_in",
    // A person Jev proposes, as a card with Accept and Reject (theseus-p4k9).
    "proposal_card",
    // The owner's Connect Google button, which a turn offers (issue 59).
    "google_sign_in",
    // The owner's Confirm alerts button, which a turn offers (issue 59).
    "aws_alerts",
    // DEFCON worsened (issue 87): one alert a worsening, with its Acknowledge button.
    "defcon",
    // What Theseus proposes about his plan, asked in his direct messages with its two answers (issue 157).
    "plan_told",
];
/// The downstream key of a post that creates messages: Discord's nonce.
pub const NONCE_KEY: &str = "discord.nonce";

/// Every operator kind that is an **announcement**: a post that tells the
/// owner something happened and asks nothing of him (theseus-nuqut). His rule,
/// 2026-11-12: *"urgency = main dm"* — anything that needs him, or that can
/// stop work, is not here and keeps its DM path, whatever else it looks like.
///
/// What this is for: with an announcement place bound (a `theseus-notify`
/// thread), the Discord binding posts these there instead of the DM. With
/// none bound, nothing moves: the kind is read only to pick a channel, so a
/// daemon that binds no announcement place writes exactly what it wrote
/// before.
///
/// The list is a subset of [`OPERATOR_KINDS`], held to it by
/// `every_announcement_kind_is_an_operator_kind`. A kind whose call sites
/// disagree about this (`spend_ceiling` is the AWS month warning, the Google
/// upkeep note **and** the day ceiling's own warning, which can stop work)
/// is not listed: its announcement sites set [`ANNOUNCE_KEY`] instead.
pub const ANNOUNCEMENT_KINDS: &[&str] = &[
    // The morning FYI and the night's consolidation finding.
    "initiative",
    // The posted work digest, at each `[discord] digest_at` slot.
    "digest",
];

/// The body key a post sets when its kind alone cannot say where it goes
/// (theseus-nuqut; issue 100). The owner's rule, 2026-12-11: *"the distinction
/// should be 'async, timed, scheduled' vs conversational"*.
/// - `"announce": true`: an announcement, to the announcement place when one
///   is bound: something async, timed or scheduled that asks nothing and can
///   stop no work of his (the AWS month warning, the Google upkeep note, a
///   background sweep's rule notice, a routine's dropped call). The day
///   ceiling's stop does not set it: it can stop work, so it stays in his DM.
///   A task's report sets it when it only informs him (`task::informs`).
/// - `"announce": false`: conversational, so it stays in the owner's DM
///   whatever its kind or its head says. Used for an FYI born of a turn or a
///   press of his (a vault key used, a call held, his veto done), which an
///   informing kind with an FYI head would otherwise move.
/// - absent: the kind decides ([`ANNOUNCEMENT_KINDS`]), and for an informing
///   kind the head (the Discord binding's `notices::informs`).
pub const ANNOUNCE_KEY: &str = "announce";

/// The body key of a note that only tells him of a task, or of what was changed of his tasks. A binding may write it
/// beside his conversation (the notify channel), where he alone reads: plain, with no control on it. Its value names whom
/// his reply to it is for: the task, by its work (`exe_…`), or the conversation it is about (`ses_…`).
pub const BESIDE_KEY: &str = "beside";

/// Whom a reply to the post is for, when it may be written beside his conversation ([`BESIDE_KEY`]).
#[must_use]
pub fn beside(body: &Value) -> Option<&str> {
    body[BESIDE_KEY].as_str().filter(|s| !s.is_empty())
}

/// A notice's own closed line, one line without the FYI, where the Discord binding folds it: for a
/// note that stands in a card's place, whose fact is seen without a press.
pub const CLOSED_KEY: &str = "closed";

/// Set true on an operator post that goes to the owner's DM and nowhere else: with no DM that takes
/// approvals it is refused, saying why, and never falls back to its session's place, which others
/// may read.
pub const DM_ALONE_KEY: &str = "dm_alone";

/// Set true on a post that goes out while he holds everything: the answer to the hold itself, how the work stands, and a
/// card brought to him because he asked what waits.
pub const NOW_KEY: &str = "now";

/// Set true on a post whose words are his plans or his calendar's: its receipt says where it went and not what it said.
pub const PRIVATE_KEY: &str = "private";

/// Where a note is told in a conversation, for want of a Discord, this is all of it that stands there, and so all that any model ever
/// reads: the words of the note itself are another's, and for the owner's eyes alone.
pub const KEPT_KEY: &str = "kept";

/// Whether a post staged to [`OPERATOR_TARGET`] is an announcement rather
/// than something that needs the owner: [`ANNOUNCE_KEY`] set true on the body,
/// or a kind of [`ANNOUNCEMENT_KINDS`] whose body does not set it false.
#[must_use]
pub fn announces(body: &Value) -> bool {
    match body[ANNOUNCE_KEY].as_bool() {
        Some(said) => said,
        None => ANNOUNCEMENT_KINDS.contains(&body["kind"].as_str().unwrap_or("")),
    }
}

/// Whether a post says it is conversational (`"announce": false`): it stays in
/// the owner's DM whatever its kind or head (issue 100).
#[must_use]
pub fn conversational(body: &Value) -> bool {
    body[ANNOUNCE_KEY].as_bool() == Some(false)
}

/// On a card that is posted again ([`Outbox::bring_card`]): the post it stood in before. Its message is a new one, though its
/// question, and so its key, is the same.
pub const AGAIN_OF_KEY: &str = "again_of";

/// On a notice that takes the place of an earlier one: that one's post. Its message goes once the new one is there, so that one
/// question stands, and the newest pings.
pub const INSTEAD_KEY: &str = "instead_of";

/// How a card's question closed, as its settle says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    /// `approved`, `declined`, `superseded`, `withdrawn`, `ended`, `stopped`
    /// (W1), or `closed`.
    pub how: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Closed {
    pub fn new(how: &str, by: Option<&str>) -> Self {
        Self {
            how: how.into(),
            by: by.map(str::to_string),
            note: None,
        }
    }

    /// How a question that no longer waits closed, from its action alone:
    /// the level-triggered path, for a close no event said (the end of its
    /// execution, or one before a restart). None while it still waits.
    pub fn of(q: &Action) -> Option<Self> {
        if q.awaits_confirm() {
            return None;
        }
        let r = q.resolution.as_deref().unwrap_or("");
        if let Some(c) = &q.confirm {
            return Some(Self::new("approved", Some(&c.by)));
        }
        if let Some(rest) = r.strip_prefix("approved by ") {
            let by = rest.split_once(':').map_or(rest, |(b, _)| b);
            return Some(Self::new("approved", Some(by)));
        }
        if let Some(rest) = r
            .strip_prefix("declined by ")
            .or_else(|| r.strip_prefix("denied by "))
        {
            let (by, note) = rest.split_once(": ").unwrap_or((rest, ""));
            let how = if note.starts_with("superseded") {
                "superseded"
            } else if by == "withdrawn" {
                // A question whose asker went away before he answered.
                "withdrawn"
            } else {
                "declined"
            };
            return Some(Self {
                how: how.into(),
                by: Some(by.into()),
                note: (!note.is_empty()).then(|| note.to_string()),
            });
        }
        // `/stop` declined it (W1): it will not run, and the session goes on.
        if let Some(by) = r.strip_prefix("stopped by ") {
            return Some(Self::new("stopped", Some(by)));
        }
        let how = if r.starts_with("withdrawn") {
            "withdrawn"
        } else if r.starts_with("the execution ended") {
            "ended"
        } else {
            "closed"
        };
        Some(Self {
            how: how.into(),
            by: None,
            note: Some(if r.is_empty() {
                q.state.as_str().to_string()
            } else {
                r.to_string()
            }),
        })
    }
}

/// An unsettled post, as the index keeps it.
#[derive(Debug, Clone)]
struct Open {
    target: String,
    planned_at_ms: u64,
    /// It waits while the owner holds everything ([`Outbox::waits`]).
    waits: bool,
}

/// A card whose settle is not written yet.
#[derive(Debug, Clone)]
struct Card {
    post: String,
    target: String,
    session_id: String,
    execution_id: String,
}

/// What the outbox keeps in memory: read from the store on first use, then
/// kept by every write. The store is the truth; this is its index.
#[derive(Default)]
struct Index {
    /// Unsettled posts, oldest first: their ids are time-ordered (UUID v7,
    /// monotonic within a process).
    open: BTreeMap<String, Open>,
    /// Session id → where its posts go.
    targets: HashMap<String, String>,
    /// Task session id → where it reports (DD7). Kept apart from `targets`,
    /// which a rebound place prunes.
    tasks: HashMap<String, String>,
    /// A thread's session → the place its last message came from, so its
    /// replies and cards go back there (theseus-rha2). The thread has no
    /// place of its own (`virtual_place`); a message that came from the CLI
    /// clears it.
    shown: HashMap<String, String>,
    /// Question id → its card, until the card's settle is written.
    cards: HashMap<String, Card>,
    /// Every question that has a card post, settled or not.
    carded: std::collections::HashSet<String>,
    /// Every question that has a needs-you post, settled or not
    /// (theseus-j7cje).
    pinged: std::collections::HashSet<String>,
    /// By binding (`discord`): delivered, refused for good, the last error.
    counts: BTreeMap<String, Counts>,
}

impl Index {
    /// The settle of card `post` of question `q` is written: none waits for one, unless the question has another card since
    /// (it moved, [`Outbox::move_card`]). A settle that names no card is the question's.
    fn card_settled(&mut self, q: &str, post: &Value) {
        let another =
            (self.cards.get(q)).is_some_and(|c| post.as_str().is_some_and(|p| p != c.post));
        if !another {
            self.cards.remove(q);
        }
    }
}

/// A binding's settles, on two axes (theseus-vug). The outcome says whether
/// the delivery attempt ended in an error, which is what health has always
/// counted; the delivery receipt says whether anything reached the channel,
/// which is the honest question and the one a surface shows. Every settled
/// post is counted on both, so `sent + failed == settled()`: a post cannot
/// end in no state.
#[derive(Default, Clone)]
struct Counts {
    /// The settle did not fail (delivered, or nothing to send).
    sent: u64,
    /// The settle failed: a refusal no retry can change.
    failed: u64,
    posted: u64,
    transport_failed: u64,
    never_posted: u64,
    /// Settles from before receipts were written: the record does not say
    /// which, and nothing here guesses one.
    unsaid: u64,
    last_error: Option<(u64, String)>,
}

impl Counts {
    /// Count one settled post on both axes. `None` is a post settled before
    /// receipts: `unsaid`, never a guess.
    fn took(&mut self, failed: bool, receipt: Option<Receipt>) {
        *(match failed {
            true => &mut self.failed,
            false => &mut self.sent,
        }) += 1;
        *(match receipt {
            Some(Receipt::Posted) => &mut self.posted,
            Some(Receipt::TransportFailed) => &mut self.transport_failed,
            Some(Receipt::NeverPosted) => &mut self.never_posted,
            None => &mut self.unsaid,
        }) += 1;
    }

    /// Every settled post, by its receipt: the vocabulary's own total. Read
    /// by `tests_receipt`, which holds the two axes to each other.
    #[cfg(test)]
    fn settled(&self) -> u64 {
        self.posted + self.transport_failed + self.never_posted + self.unsaid
    }
}

/// Whether `place` is a thread's virtual place (`thread:<slug>`, theseus-nhew):
/// its record says which session it runs on, but no binding delivers to it, so
/// its session has no target and posts nowhere, as a CLI session's.
fn virtual_place(place: &str) -> bool {
    theseus_protocol::threads::slug_of_place(place).is_some()
}

/// The binding a target belongs to: `discord` for `discord:dm:1`.
fn binding_of(target: &str) -> &str {
    target.split_once(':').map_or(target, |(b, _)| b)
}

/// A post's kind: `reply`, `card`, `settle`, `notice`, …
pub fn kind_of(a: &Action) -> &str {
    a.proposal
        .as_ref()
        .and_then(|p| p.args["kind"].as_str())
        .unwrap_or("")
}

/// Whether [`OPERATOR_KINDS`] lists `kind`.
#[must_use]
pub fn is_operator_kind(kind: &str) -> bool {
    OPERATOR_KINDS.contains(&kind)
}

/// Hold an operator post's kind to [`OPERATOR_KINDS`] in debug builds
/// (theseus-gm7bd).
///
/// A `debug_assert!`, not an `assert!`: a kind missing from a hand-kept list
/// is a gap in a guard, and panicking the operator's own lane over it would
/// turn that gap into the very thing the list exists to prevent — a notice
/// that never arrives. Debug builds are the tests and the dev daemon, which
/// is where a new kind is written.
fn hold_operator_kind(body: &Value) {
    debug_assert!(
        is_operator_kind(body["kind"].as_str().unwrap_or("")),
        "a post staged to {OPERATOR_TARGET} carries the kind {:?}, which \
         outbox::OPERATOR_KINDS does not list. Add it there, so the binding's \
         guard test drives it through the operator lane (theseus-haw2b): an \
         unlisted kind is how every operator notice once settled Failed, \
         refused as \"{OPERATOR_TARGET} is no place with a channel\".",
        body["kind"]
    );
}

/// What a post says: its body.
pub fn body_of(a: &Action) -> &Value {
    static NULL: Value = Value::Null;
    a.proposal.as_ref().map_or(&NULL, |p| &p.args)
}

/// The receipt a settled post's record carries (theseus-vug), as the surface
/// that settled it wrote it. `None` for a post still open, and for one
/// settled before receipts were recorded at all: nothing here invents one.
#[must_use]
pub fn receipt_of(a: &Action) -> Option<Receipt> {
    a.detail
        .as_ref()
        .and_then(|d| d["receipt"].as_str())
        .and_then(Receipt::parse)
}

/// Where a post goes.
pub fn target_of(a: &Action) -> &str {
    a.resource.as_deref().unwrap_or("")
}

pub struct Outbox {
    store: Store,
    kernel: Arc<Kernel>,
    index: Mutex<Option<Index>>,
    /// Bumped by every change a deliverer cares about: a new post, a settle.
    changed: tokio::sync::watch::Sender<u64>,
    /// The posts in flight, and whether the daemon is stopping (theseus-pfv).
    flight: Arc<tokio::sync::watch::Sender<Flight>>,
    /// Whether this daemon serves one run, and its bound (theseus-mqxk).
    pub one_shot: crate::one_shot::OneShot,
    /// When the last unprompted post was written: the one pacing rule
    /// (`pacer.rs`, theseus-j7cje).
    pub pacer: crate::pacer::Pacer,
    /// Sessions whose next question the owner prompted (`pacer.rs`).
    pub prompted: crate::pacer::Prompted,
    /// Places whose tasks report elsewhere (theseus-xlxp4), by the place's
    /// target: the binding sets them, in memory, as it starts.
    homes: Mutex<HashMap<String, TaskHome>>,
    /// Rule notices already told (`rule_notice`): `<rule>:<scope>`, in memory.
    rule_told: Mutex<std::collections::HashSet<String>>,
    /// Held while a money line's mark is read, and written with its post.
    lines_told: Mutex<()>,
}

/// Where the tasks started from one place report, and how it is told to a
/// model: "#theseus-tasks and its forum post".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskHome {
    pub target: String,
    pub label: String,
}

/// The posts this process has sent and not yet settled, and when its stop
/// began (theseus-pfv).
#[derive(Debug, Default)]
struct Flight {
    sending: usize,
    stopping: Option<tokio::time::Instant>,
}

/// One post in flight: taken just before its dispatch, and dropped once it
/// is settled, or its delivery gives up and it waits, dispatched. A clean
/// stop waits for every one, within its grace (`Outbox::settle_in_flight`).
pub struct Sending(Arc<tokio::sync::watch::Sender<Flight>>);

impl Drop for Sending {
    fn drop(&mut self) {
        self.0.send_modify(|f| f.sending -= 1);
    }
}

/// What a stop's wait for the posts in flight found (theseus-pfv).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InFlight {
    /// In flight when the wait began.
    pub waited_for: usize,
    /// Still in flight at its end: each is left dispatched, and the next
    /// start sends it again under the same nonce.
    pub left: usize,
}

impl Outbox {
    pub fn new(store: Store, kernel: Arc<Kernel>) -> Self {
        Self {
            store,
            kernel,
            index: Mutex::new(None),
            changed: tokio::sync::watch::Sender::new(0),
            flight: Arc::new(tokio::sync::watch::Sender::new(Flight::default())),
            one_shot: crate::one_shot::OneShot::default(),
            pacer: crate::pacer::Pacer::default(),
            prompted: crate::pacer::Prompted::default(),
            homes: Mutex::new(HashMap::new()),
            rule_told: Mutex::new(Default::default()),
            lines_told: Mutex::new(()),
        }
    }

    /// True the first time a rule speaks for a scope in this run.
    pub(crate) fn rule_first(&self, rule: crate::rule_notice::Rule, scope: &str) -> bool {
        let key = format!("{}:{scope}", rule.spec().id);
        self.rule_told.lock().unwrap().insert(key)
    }

    /// A rule's staged notice was not written: it has not spoken for the scope.
    pub fn rule_unsaid(&self, rule: crate::rule_notice::Rule, scope: &str) {
        let key = format!("{}:{scope}", rule.spec().id);
        self.rule_told.lock().unwrap().remove(&key);
    }

    /// One writer at a time of what was told of the money lines (`rule_notice`).
    pub(crate) fn lines_told(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lines_told
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A META record that says what was told.
    pub(crate) fn told_record<T: serde::de::DeserializeOwned>(
        &self,
        key: &str,
    ) -> Result<Option<T>> {
        self.store.get_meta(key)
    }

    /// The frame of a staged post and its mark.
    pub(crate) fn told_frame(&self, frame: &[NewRecord]) -> Result<()> {
        self.store.append(frame)?;
        Ok(())
    }

    /// Whether a rule has spoken for a scope in this run.
    pub(crate) fn rule_told(&self, rule: crate::rule_notice::Rule, scope: &str) -> bool {
        let key = format!("{}:{scope}", rule.spec().id);
        self.rule_told.lock().unwrap().contains(&key)
    }

    /// A post about to be dispatched, in flight until the guard drops; None
    /// once the daemon is stopping, when no post is dispatched and each waits
    /// for the next start (theseus-pfv).
    pub fn sending(&self) -> Option<Sending> {
        let mut took = false;
        self.flight.send_if_modified(|f| {
            took = f.stopping.is_none();
            if took {
                f.sending += 1;
            }
            took
        });
        took.then(|| Sending(self.flight.clone()))
    }

    /// The daemon is stopping: from now on no post is dispatched. The first
    /// call marks when the stop began, the start of its grace.
    pub fn stop_sending(&self) {
        self.flight.send_if_modified(|f| {
            let first = f.stopping.is_none();
            if first {
                f.stopping = Some(tokio::time::Instant::now());
            }
            first
        });
    }

    /// Whether the daemon is stopping, so a lane takes no new post.
    pub fn stopping(&self) -> bool {
        self.flight.borrow().stopping.is_some()
    }

    /// Ready once the daemon is stopping (immediately, if it already is):
    /// what a long-lived loop selects against so it ends with the stop, with
    /// no polling (theseus-9ggu). A client's `shutdown` and a signal both
    /// raise it, through `stop_sending`.
    pub async fn stopped(&self) {
        let mut rx = self.flight.subscribe();
        let _ = rx.wait_for(|f| f.stopping.is_some()).await;
    }

    /// A clean stop's wait (theseus-pfv): no post is dispatched any more, and
    /// the posts already sent settle, until `grace` after the stop began. The
    /// rest stay dispatched, as after a crash, and the next start sends them
    /// again under the same nonce.
    pub async fn settle_in_flight(&self, grace: std::time::Duration) -> InFlight {
        self.stop_sending();
        let began = self
            .flight
            .borrow()
            .stopping
            .unwrap_or_else(tokio::time::Instant::now);
        let waited_for = self.flight.borrow().sending;
        if waited_for > 0 {
            let mut rx = self.flight.subscribe();
            let _ = tokio::time::timeout_at(began + grace, rx.wait_for(|f| f.sending == 0)).await;
        }
        InFlight {
            waited_for,
            left: self.flight.borrow().sending,
        }
    }

    /// Run `f` on the index, reading it from the store first if this is the
    /// first use: every post, and the binding's place records.
    ///
    /// The store is read outside the lock, so nothing waits on it for the
    /// read: every change comes after its own write and goes through the
    /// index that is in place, and a read that finishes second is dropped.
    fn with<R>(&self, f: impl FnOnce(&mut Index) -> R) -> Result<R> {
        if let Some(ix) = self.index.lock().unwrap().as_mut() {
            return Ok(f(ix));
        }
        let loaded = self.load()?;
        let mut g = self.index.lock().unwrap();
        Ok(f(g.get_or_insert(loaded)))
    }

    /// Run `f` on the index only when it is read already: health never pays
    /// for reading it (FAST).
    fn peek<R>(&self, f: impl FnOnce(&Index) -> R) -> Option<R> {
        self.index.lock().unwrap().as_ref().map(f)
    }

    /// Read the index now: the daemon does this once it serves, so neither a
    /// first answer nor a first turn waits for it.
    pub fn warm(&self) {
        if let Err(e) = self.with(|_| ()) {
            tracing::warn!(error = %format!("{e:#}"), "outbox unreadable");
        }
    }

    fn load(&self) -> Result<Index> {
        let t0 = std::time::Instant::now();
        let mut ix = Index::default();
        let mut settled_cards = Vec::new();
        let posts = self.kernel.outbox_actions()?;
        for a in &posts {
            let binding = binding_of(target_of(a)).to_string();
            // A settled post's receipt is the one its own record carries,
            // read back, never rebuilt from its state (theseus-vug); a post
            // settled before receipts has none and is counted `unsaid`.
            match a.state {
                ActionState::Succeeded | ActionState::Failed => ix
                    .counts
                    .entry(binding)
                    .or_default()
                    .took(a.state == ActionState::Failed, receipt_of(a)),
                _ => {
                    ix.open.insert(
                        a.correlation_id.clone(),
                        Open {
                            target: target_of(a).to_string(),
                            planned_at_ms: a.planned_at_ms,
                            waits: self.waits(a),
                        },
                    );
                }
            }
            let body = body_of(a);
            if crate::pacer::UNPROMPTED.contains(&kind_of(a)) {
                if body["silent"] != true {
                    self.pacer.took(a.planned_at_ms);
                }
                for q in body["questions"].as_array().into_iter().flatten() {
                    ix.pinged.extend(q.as_str().map(str::to_string));
                }
            }
            match kind_of(a) {
                "card" => {
                    if let Some(q) = body["question"].as_str() {
                        ix.carded.insert(q.to_string());
                        ix.cards.insert(
                            q.to_string(),
                            Card {
                                post: a.correlation_id.clone(),
                                target: target_of(a).to_string(),
                                session_id: a.session_id.clone(),
                                execution_id: a.execution_id.clone(),
                            },
                        );
                    }
                }
                // A question's ping to the owner's DM is settled as a card is
                // (theseus-j7cje).
                "needs_you" => {
                    if let Some(q) = body["question"].as_str() {
                        ix.pinged.insert(q.to_string());
                        ix.cards.insert(
                            q.to_string(),
                            Card {
                                post: a.correlation_id.clone(),
                                target: target_of(a).to_string(),
                                session_id: a.session_id.clone(),
                                execution_id: a.execution_id.clone(),
                            },
                        );
                    }
                }
                "settle" => {
                    if let Some(q) = body["question"].as_str() {
                        settled_cards.push((q.to_string(), body["card"].clone()));
                    }
                }
                _ => {}
            }
        }
        for (q, card) in settled_cards {
            ix.card_settled(&q, &card);
        }
        self.read_meta_into(&mut ix)?;
        tracing::info!(
            posts = posts.len(),
            open = ix.open.len(),
            places = ix.targets.len(),
            ms = t0.elapsed().as_millis() as u64,
            "outbox read"
        );
        Ok(ix)
    }

    /// The META records the index holds (a task's target, a thread's shown
    /// place, a place's session), read at load (split out of `load` to keep
    /// it under clippy's line ceiling). Each family by its own prefix: the
    /// store's other META families (issue 44's exchanges and touches among
    /// them) grow with history, and a start reads none of them.
    fn read_meta_into(&self, ix: &mut Index) -> Result<()> {
        let inner = self.store.inner();
        let of = |r: &theseus_store::Record| r.decode::<String>().ok().filter(|t| !t.is_empty());
        for r in inner.latest_with_prefix(kinds::META, TASK_META_PREFIX)? {
            let key = r.key.as_deref().unwrap_or("");
            if let (Some(task), Some(target)) = (key.strip_prefix(TASK_META_PREFIX), of(&r)) {
                ix.tasks.insert(task.to_string(), target);
            }
        }
        for r in inner.latest_with_prefix(kinds::META, SHOWN_PREFIX)? {
            let key = r.key.as_deref().unwrap_or("");
            if let (Some(thread_session), Some(target)) = (key.strip_prefix(SHOWN_PREFIX), of(&r)) {
                ix.shown.insert(thread_session.to_string(), target);
            }
        }
        for r in inner.latest_with_prefix(kinds::META, PLACE_META_PREFIX)? {
            let key = r.key.as_deref().unwrap_or("");
            let Some(place) = key.strip_prefix(PLACE_META_PREFIX) else {
                continue;
            };
            if virtual_place(place) {
                continue;
            }
            if let Ok(sid) = r.decode::<String>() {
                ix.targets.insert(sid, format!("discord:{place}"));
            }
        }
        Ok(())
    }

    fn bump(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Woken by every new post and settle.
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed.subscribe()
    }

    // ------------------------------------------------------------ places

    /// Where a session's posts go, if anywhere: its place's, or, for a task,
    /// where it reports (DD7).
    pub fn target(&self, session_id: &str) -> Option<String> {
        match self.try_target(session_id) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "outbox unreadable: a post has nowhere to go");
                None
            }
        }
    }

    /// The place that runs on the session now: none for a task, which only reports to one, and none for a conversation its
    /// place moved on from.
    pub fn own_place(&self, session_id: &str) -> Option<String> {
        self.with(|ix| ix.targets.get(session_id).cloned()).ok()?
    }

    /// The tasks started from the place `from` report to `home` (`None`: back
    /// to `from`). The binding sets it; a task opened after it names it as
    /// its `reports_to`, so the core's records say where a report went.
    pub fn home_tasks(&self, from: &str, home: Option<TaskHome>) {
        let mut h = self.homes.lock().unwrap();
        match home {
            Some(home) => h.insert(from.to_string(), home),
            None => h.remove(from),
        };
    }

    /// Where a task started from `from` reports, and how it is told: `from`
    /// itself, with no label, unless a home was set for it.
    pub fn report_target(&self, from: Option<String>) -> (Option<String>, Option<String>) {
        let h = self.homes.lock().unwrap();
        match from.as_deref().and_then(|f| h.get(f)) {
            Some(home) => (Some(home.target.clone()), Some(home.label.clone())),
            None => (from, None),
        }
    }

    /// `target`, with the error when the outbox cannot be read.
    pub fn try_target(&self, session_id: &str) -> Result<Option<String>> {
        self.with(|ix| {
            ix.targets
                .get(session_id)
                .or_else(|| ix.tasks.get(session_id))
                .cloned()
        })
    }

    /// A thread's session answers where its last message came from
    /// (theseus-rha2): `target` is that place's, none when the message came
    /// from somewhere that posts nothing (the CLI). Written only when it
    /// changes, so a thread that keeps hearing from one place writes nothing.
    pub fn show_at(&self, thread_session: &str, target: Option<&str>) -> Result<()> {
        let now = self.with(|ix| ix.shown.get(thread_session).cloned())?;
        if now.as_deref() == target {
            return Ok(());
        }
        self.store.put_meta(
            &format!("{SHOWN_PREFIX}{thread_session}"),
            &target.unwrap_or(""),
        )?;
        self.with(|ix| match target {
            Some(t) => ix.shown.insert(thread_session.to_string(), t.to_string()),
            None => ix.shown.remove(thread_session),
        })?;
        Ok(())
    }

    /// Where a session speaks: its place's target, else the place its wakes
    /// and reports answer in (a session no place runs on any more).
    pub fn speaks_at(&self, session_id: &str) -> Result<Option<String>> {
        match self.try_target(session_id)? {
            Some(t) => Ok(Some(t)),
            None => self.try_wake_target(session_id),
        }
    }

    /// The last place of a retired thread binding, for class and ceiling only.
    /// This must never supply a routing destination or authority.
    pub(crate) fn retired_place(&self, session_id: &str) -> Result<Option<String>> {
        self.with(|ix| ix.shown.get(session_id).cloned())
    }

    /// Retired thread bindings, retained for reading old records only.
    /// Neither routing, task association nor trust targeting consults them.
    pub fn shown(&self) -> Result<Vec<(String, String)>> {
        self.with(|ix| {
            ix.shown
                .iter()
                .map(|(s, t)| (s.clone(), t.clone()))
                .collect()
        })
    }

    /// The session a place runs on (`dm:<user>`, `channel:<id>`), from its
    /// record.
    pub fn place_session(&self, place: &str) -> Result<Option<String>> {
        self.store
            .get_meta::<String>(&format!("{PLACE_META_PREFIX}{place}"))
    }

    /// A place now runs on `session_id`: its record, and where that session's
    /// posts go. The session it ran on before posts nothing more there; the
    /// posts it already wrote still go.
    pub fn bind_place(&self, place: &str, session_id: &str) -> Result<()> {
        self.store
            .put_meta(&format!("{PLACE_META_PREFIX}{place}"), &session_id)?;
        self.place_bound(place, session_id)
    }

    /// The place's record, for a frame that moves it with more
    /// (`crate::succession`, theseus-emqx); `place_bound` once it is written.
    pub fn place_record(&self, place: &str, session_id: &str) -> Result<NewRecord> {
        NewRecord::json(
            kinds::META,
            Some(&format!("{PLACE_META_PREFIX}{place}")),
            &session_id,
        )
    }

    /// Where a place's posts go, once its record is written.
    pub fn place_bound(&self, place: &str, session_id: &str) -> Result<()> {
        if virtual_place(place) {
            return Ok(());
        }
        let target = format!("discord:{place}");
        self.with(|ix| {
            ix.targets.retain(|_, t| *t != target);
            ix.targets.insert(session_id.to_string(), target);
        })
    }

    /// `session_id` posts nowhere now: a place that ran a thread's session
    /// stopped (in memory; the place's own record is not touched).
    pub fn place_unbound(&self, session_id: &str) {
        let _ = self.with(|ix| {
            ix.targets.remove(session_id);
        });
    }

    /// A task's record of where it reports, for the frame that opens it
    /// (DD7); `task_bound` once that frame is written.
    pub fn task_record(&self, task_session: &str, target: &str) -> Result<NewRecord> {
        NewRecord::json(
            kinds::META,
            Some(&format!("{TASK_META_PREFIX}{task_session}")),
            &target,
        )
    }

    /// `task_record`, for a task moved to where it reports nowhere (`None`:
    /// the record is JSON `null`). A build before this one decodes a string
    /// there, so `null` binds nothing in a rollback, where `""` bound a place
    /// named nothing. This build's rebuild and the index tender read a null
    /// and a `""` (written before) alike: no place.
    pub fn task_place_record(&self, task_session: &str, target: Option<&str>) -> Result<NewRecord> {
        match target {
            Some(t) => self.task_record(task_session, t),
            None => NewRecord::json(
                kinds::META,
                Some(&format!("{TASK_META_PREFIX}{task_session}")),
                &Option::<&str>::None,
            ),
        }
    }

    /// A task no longer reports to a place (in memory; its record is written).
    pub fn task_unbound(&self, task_session: &str) {
        let _ = self.with(|ix| {
            ix.tasks.remove(task_session);
        });
    }

    /// The record of where the reply to what a turn took (a due wake, or a
    /// task's report) goes when `session_id` posts nowhere, for the frame
    /// that takes it (theseus-4lx). A later take replaces it.
    pub fn wake_target_record(&self, session_id: &str, target: &str) -> Result<NewRecord> {
        NewRecord::json(
            kinds::META,
            Some(&format!("{WAKE_TARGET_PREFIX}{session_id}")),
            &target,
        )
    }

    /// What `wake_target_record` last wrote for `session_id`.
    pub fn wake_target(&self, session_id: &str) -> Option<String> {
        self.try_wake_target(session_id).ok().flatten()
    }

    /// `wake_target`, with the error when the store cannot be read.
    pub fn try_wake_target(&self, session_id: &str) -> Result<Option<String>> {
        self.store
            .get_meta::<String>(&format!("{WAKE_TARGET_PREFIX}{session_id}"))
    }

    /// A task's record is written: its posts go to `target` from now on.
    pub fn task_bound(&self, task_session: &str, target: &str) {
        let r = self.with(|ix| {
            ix.tasks
                .insert(task_session.to_string(), target.to_string())
        });
        if let Err(e) = r {
            tracing::warn!(error = %format!("{e:#}"), "outbox index unreadable; the task's record is in the store");
        }
    }

    // ------------------------------------------------------------ writing

    /// A post's records, for the caller's frame; `posted` once they are written.
    pub fn stage(
        &self,
        session_id: &str,
        execution_id: &str,
        target: &str,
        body: Value,
    ) -> Result<(Action, Vec<NewRecord>)> {
        let retry_class = if body["kind"] == "settle" {
            // It only edits: the same edit twice leaves the same message.
            RetryClass::SafeToRepeat
        } else {
            RetryClass::IdempotentWithKey {
                key: NONCE_KEY.into(),
            }
        };
        self.kernel.outbox_stage(Post {
            session_id: session_id.into(),
            execution_id: execution_id.into(),
            target: target.into(),
            body,
            retry_class,
        })
    }

    /// A staged post is written: index it, and wake whoever delivers.
    pub fn posted(&self, a: &Action) {
        let waits = self.waits(a);
        let r = self.with(|ix| {
            ix.open.insert(
                a.correlation_id.clone(),
                Open {
                    target: target_of(a).to_string(),
                    planned_at_ms: a.planned_at_ms,
                    waits,
                },
            );
            let body = body_of(a);
            if crate::pacer::UNPROMPTED.contains(&kind_of(a)) {
                if body["silent"] != true {
                    self.pacer.took(a.planned_at_ms);
                }
                for q in body["questions"].as_array().into_iter().flatten() {
                    ix.pinged.extend(q.as_str().map(str::to_string));
                }
            }
            if let Some(q) = body["question"].as_str() {
                match kind_of(a) {
                    "card" => {
                        ix.carded.insert(q.to_string());
                        ix.cards.insert(
                            q.to_string(),
                            Card {
                                post: a.correlation_id.clone(),
                                target: target_of(a).to_string(),
                                session_id: a.session_id.clone(),
                                execution_id: a.execution_id.clone(),
                            },
                        );
                    }
                    "needs_you" => {
                        ix.pinged.insert(q.to_string());
                        ix.cards.insert(
                            q.to_string(),
                            Card {
                                post: a.correlation_id.clone(),
                                target: target_of(a).to_string(),
                                session_id: a.session_id.clone(),
                                execution_id: a.execution_id.clone(),
                            },
                        );
                    }
                    "settle" => ix.card_settled(q, &body["card"]),
                    _ => {}
                }
            }
        });
        if let Err(e) = r {
            tracing::warn!(error = %format!("{e:#}"), "outbox index unreadable; the post is in the store");
        }
        self.bump();
    }

    /// Write a post in a frame of its own.
    pub fn post(
        &self,
        session_id: &str,
        execution_id: &str,
        target: &str,
        body: Value,
    ) -> Result<Action> {
        let (a, frame) = self.stage(session_id, execution_id, target, body)?;
        self.store.append(&frame)?;
        self.posted(&a);
        Ok(a)
    }

    /// A session's post, to its place, when it has one.
    pub fn post_for(
        &self,
        session_id: &str,
        execution_id: &str,
        body: Value,
    ) -> Result<Option<Action>> {
        match self.target(session_id) {
            Some(t) => self.post(session_id, execution_id, &t, body).map(Some),
            None => Ok(None),
        }
    }

    /// A notice the operator must see, where approvals go; when no DM takes
    /// approvals, the binding falls back to `fallback`, a session's place.
    pub fn to_operator(&self, session_id: Option<&str>, mut body: Value) -> Result<Action> {
        hold_operator_kind(&body);
        if let Some(t) = session_id.and_then(|s| self.target(s)) {
            body["fallback"] = json!(t);
        }
        self.post(session_id.unwrap_or(""), "", OPERATOR_TARGET, body)
    }

    /// `to_operator`'s post staged for the caller's frame (Jev's notices
    /// write their row beside it); `posted` once the frame is written. The
    /// fallback rides as `to_operator`'s does: a kind that must never reach
    /// a shared place is one whose courier reads none (`jev_notice`).
    pub fn stage_to_operator(
        &self,
        session_id: Option<&str>,
        mut body: Value,
    ) -> Result<(Action, Vec<NewRecord>)> {
        hold_operator_kind(&body);
        if let Some(t) = session_id.and_then(|s| self.target(s)) {
            body["fallback"] = json!(t);
        }
        self.stage(session_id.unwrap_or(""), "", OPERATOR_TARGET, body)
    }

    /// The question a card asks closed: write the card's settle, once. Nothing
    /// when the question has no card (its session posts nowhere, or its card
    /// was posted before this outbox existed).
    pub fn closed(&self, question: &str, how: Closed) -> Result<Option<Action>> {
        let Some(card) = self.with(|ix| ix.cards.get(question).cloned())? else {
            return Ok(None);
        };
        let mut body =
            json!({"kind": "settle", "question": question, "card": card.post, "closed": how});
        // An expired question of a session that can still take a turn offers
        // "Ask again" (theseus-27p6w).
        if matches!(how.how.as_str(), "expired" | "asked_expired") {
            let asked = self.kernel.action(question)?;
            let live = match asked {
                Some(a) => self.kernel.execution(&a.execution_id)?,
                None => None,
            };
            body["again"] = json!(live.is_some_and(|e| !e.state.is_terminal()));
        }
        self.post(&card.session_id, &card.execution_id, &card.target, body)
            .map(Some)
    }

    /// The questions of `session` that wait on a card, each with the place its card stands in.
    pub fn cards_of(&self, session: &str) -> Vec<(String, String)> {
        let cards: Vec<(String, String)> = self
            .with(|ix| {
                (ix.cards.iter())
                    .filter(|(_, c)| c.session_id == session)
                    .map(|(q, c)| (q.clone(), c.target.clone()))
                    .collect()
            })
            .unwrap_or_default();
        (cards.into_iter())
            .filter(|(q, _)| {
                let asked = self.kernel.action(q).ok().flatten();
                asked.is_some_and(|a| Closed::of(&a).is_none())
            })
            .collect()
    }

    /// The card of `question` as it was posted: its place, and what Discord made of it (its messages); none before it is.
    pub fn card_posted(&self, question: &str) -> Option<(String, Value)> {
        let post = self.with(|ix| ix.cards.get(question).map(|c| c.post.clone()));
        let a = self.kernel.outbox_action(&post.ok()??).ok()??;
        Some((target_of(&a).to_string(), a.detail?))
    }

    /// The place the card of `question` stands in, while it waits.
    pub fn card_place(&self, question: &str) -> Option<String> {
        self.with(|ix| ix.cards.get(question).map(|c| c.target.clone()))
            .ok()
            .flatten()
    }

    /// The card of the open question `question` stands at `to` from now (build 306): a card there, and the one before it
    /// settled as moved, saying `place`, without buttons. In one frame, so there is never a question with no card, and never
    /// two that ask. False when it has none, or it stands there already.
    pub fn move_card(&self, question: &str, to: &str, place: &str) -> Result<bool> {
        let Some(card) = self.with(|ix| ix.cards.get(question).cloned())? else {
            return Ok(false);
        };
        let was = self.kernel.outbox_action(&card.post)?;
        let Some(body) = was
            .filter(|a| kind_of(a) == "card")
            .map(|a| body_of(&a).clone())
        else {
            return Ok(false);
        };
        if card.target == to {
            return Ok(false);
        }
        let how = Closed {
            how: "moved".into(),
            by: None,
            note: Some(place.into()),
        };
        let (session, execution) = (card.session_id.as_str(), card.execution_id.as_str());
        let settle =
            json!({"kind": "settle", "question": question, "card": card.post, "closed": how});
        let (old, mut frame) = self.stage(session, execution, &card.target, settle)?;
        let (new, more) = self.stage(session, execution, to, body)?;
        frame.extend(more);
        self.store.append(&frame)?;
        self.posted(&old);
        self.posted(&new);
        Ok(true)
    }

    /// The card of the open question `question`, posted again at the bottom of `dm`, the owner's direct messages, whatever
    /// place it stands in, and the one before it settled as moved, without buttons: he asked what waits for him, and a card of
    /// yesterday is far up. In one frame, as [`Outbox::move_card`]. One posted in the last `low_ms` is at the bottom still and
    /// stays. False when the question has no card.
    pub fn bring_card(&self, question: &str, dm: &str, low_ms: u64) -> Result<bool> {
        let Some(card) = self.with(|ix| ix.cards.get(question).cloned())? else {
            return Ok(false);
        };
        let Some(was) = self.kernel.outbox_action(&card.post)? else {
            return Ok(false);
        };
        // A needs-you post is the operator's lane's, which writes it in his DM; a place's card moves to the DM's lane.
        let to = match kind_of(&was) {
            "needs_you" => card.target.as_str(),
            "card" => dm,
            _ => return Ok(false),
        };
        // One that waits for the resume is at no bottom: it is posted now.
        let waits =
            !was.state.is_settled() && self.kernel.held_since().is_some() && self.waits(&was);
        let low = !waits && self.kernel.now_ms().saturating_sub(was.planned_at_ms) < low_ms;
        if low && (kind_of(&was) == "needs_you" || card.target == dm) {
            return Ok(true);
        }
        let mut body = body_of(&was).clone();
        (body[AGAIN_OF_KEY], body[NOW_KEY]) = (json!(card.post), json!(true));
        if kind_of(&was) == "needs_you" {
            // He just asked: no second buzz, and the pacer's window is not his question's to spend.
            body["silent"] = json!(true);
        }
        let how = Closed {
            note: Some("your direct messages with me, further down".into()),
            ..Closed::new("moved", None)
        };
        let (session, execution) = (card.session_id.as_str(), card.execution_id.as_str());
        let settle =
            json!({"kind": "settle", "question": question, "card": card.post, "closed": how});
        let (old, mut frame) = self.stage(session, execution, &card.target, settle)?;
        let (new, more) = self.stage(session, execution, to, body)?;
        frame.extend(more);
        self.store.append(&frame)?;
        self.posted(&old);
        self.posted(&new);
        Ok(true)
    }

    /// Every card whose question no longer waits gets its settle: a close no
    /// event said, like the end of its execution, or one that came while the
    /// daemon was down. The binding runs this on connecting, and the
    /// heartbeat on every beat. Returns how many settles it wrote.
    pub fn reconcile_cards(&self) -> Result<usize> {
        let cards: Vec<(String, Card)> = self.with(|ix| {
            ix.cards
                .iter()
                .map(|(q, c)| (q.clone(), c.clone()))
                .collect()
        })?;
        let mut n = 0;
        for (q, _) in cards {
            let how = match self.kernel.action(&q)? {
                Some(a) => match Closed::of(&a) {
                    Some(how) => how,
                    None => continue,
                },
                None => Closed {
                    how: "closed".into(),
                    by: None,
                    note: Some("its question is no longer in the store".into()),
                },
            };
            if self.closed(&q, how)?.is_some() {
                n += 1;
            }
        }
        Ok(n)
    }

    // ------------------------------------------------------------ while he holds everything

    /// Whether the post `a` waits while the owner holds everything (`rpc/hold.rs`): all but what answers him, which is a
    /// conversation's reply and its questions, words under his own message or about the turn it began, and a reminder he
    /// set; a serious DEFCON alert; and how a card closed, once the card is out.
    fn waits(&self, a: &Action) -> bool {
        let body = body_of(a);
        if body[NOW_KEY] == true {
            return false;
        }
        let of_task = || {
            let e = self.kernel.execution(&a.execution_id).ok().flatten();
            e.is_some_and(|e| e.kind == theseus_kernel::SessionKind::Task)
        };
        match kind_of(a) {
            "reply" | "his_words" | "mcp_sign_in" | "google_sign_in" | "aws_alerts" => false,
            "card" | "card_question" => of_task(),
            "settle" => {
                let card = body["card"].as_str().unwrap_or_default();
                let card = self.kernel.outbox_action(card).ok().flatten();
                card.is_some_and(|c| !c.state.is_settled() && self.waits(&c))
            }
            "reminder" => body["purpose"] != "remind",
            // A serious alert is told at once: a level of 2 or lower, or a hard signal.
            "defcon" => body["hard"] != true && body["level"].as_u64().is_some_and(|l| l > 2),
            // Said under his own message, in a place that may have no session yet.
            "notice" if body["reply_to"].is_string() => false,
            // Only his own turns run in a conversation meanwhile: what is said in its place since is about one of them.
            "notice" if target_of(a) != OPERATOR_TARGET && !a.session_id.is_empty() => {
                let since = self
                    .kernel
                    .held_since()
                    .is_some_and(|at| a.planned_at_ms >= at);
                !since || !body["pursuit"].is_null() || of_task()
            }
            _ => true,
        }
    }

    /// What waited and is to be one line each of the resume's summary: the posts, and the lines. A question that is still
    /// open, a report and DEFCON's alert are not among them: they are posted whole.
    pub fn waited(&self) -> Result<(Vec<String>, Vec<String>)> {
        let ids: Vec<String> = self.with(|ix| {
            let waits = ix.open.iter().filter(|(_, o)| o.waits);
            waits.map(|(id, _)| id.clone()).collect()
        })?;
        let (mut posts, mut lines, mut more) = (Vec::new(), Vec::new(), 0);
        for id in ids {
            let Some(a) = self.kernel.outbox_action(&id)? else {
                continue;
            };
            let body = body_of(&a);
            // A pursuit's question is a notice with its answers under it.
            let of = body["pursuit"].as_str().unwrap_or_default();
            let asks = match (body["question"].as_str(), body["buttons"][0] == "answer") {
                (Some(q), _) => self.kernel.action(q)?.is_some_and(|q| q.awaits_confirm()),
                (None, true) => match self.kernel.execution(of)? {
                    Some(e) => crate::pursuit::read(&self.store, &e.session_id)?
                        .is_some_and(|p| p.state == crate::pursuit::State::WaitingHuman),
                    None => false,
                },
                _ => false,
            };
            let whole = asks || matches!(kind_of(&a), "report" | "defcon");
            if whole || a.state == ActionState::Dispatched {
                continue;
            }
            posts.push(id);
            let text = body["text"].as_str().unwrap_or_default();
            let Some(line) = text.lines().map(str::trim).find(|l| !l.is_empty()) else {
                continue;
            };
            // plain cut: a summary's line, the post's own first words
            let line: String = line.chars().take(160).collect();
            match lines.contains(&line) {
                true => {}
                false if lines.len() < 12 => lines.push(line),
                false => more += 1,
            }
        }
        if more > 0 {
            lines.push(format!("and {more} more, in the ledger"));
        }
        Ok((posts, lines))
    }

    /// The posts the summary stands for, once it is written: settled, never sent.
    pub fn summed_up(&self, posts: &[String]) -> Result<()> {
        for id in posts {
            let said = json!({"summed_up": "at the resume"});
            let (how, by) = (Outcome::Succeeded, "resume");
            self.settle(id, how, Receipt::NeverPosted, None, said, by)?;
        }
        Ok(())
    }

    /// A post that is old news before it was sent: settled, never sent. False when it went, or may be going.
    pub fn take_back(&self, post: &str) -> Result<bool> {
        let open = self.kernel.outbox_action(post)?;
        let open = open.filter(|a| !a.state.is_settled() && a.state != ActionState::Dispatched);
        if open.is_none() {
            return Ok(false);
        }
        let said = json!({"taken_back": "it was over before this was sent"});
        self.settle(
            post,
            Outcome::Succeeded,
            Receipt::NeverPosted,
            None,
            said,
            "harness",
        )?;
        Ok(true)
    }

    /// Whoever delivers looks at what is open again.
    pub fn look_again(&self) {
        self.bump();
    }

    // ------------------------------------------------------------ delivering

    /// The targets with posts waiting, each once.
    pub fn open_targets(&self) -> Vec<String> {
        self.with(|ix| {
            let mut t: Vec<String> = ix.open.values().map(|o| o.target.clone()).collect();
            t.sort();
            t.dedup();
            t
        })
        .unwrap_or_default()
    }

    /// A target's unsettled posts, oldest first, as the store has them.
    pub fn open_for(&self, target: &str) -> Vec<Action> {
        let ids = self.open_for_ids(target);
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            match self.kernel.outbox_action(&id) {
                Ok(Some(a)) if !a.state.is_settled() => out.push(a),
                Ok(Some(_)) => {
                    self.with(|ix| ix.open.remove(&id)).ok();
                }
                // Staged and not written yet: the next wake has it.
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), post = %id, "outbox post unreadable");
                    break;
                }
            }
        }
        out
    }

    /// Refuse each unsettled post of `binding` for a place it does not bind
    /// (theseus-l3m): such a post would wait forever, health would count it
    /// pending, and its oldest-pending age would grow without end, hiding a
    /// real delivery problem. Each is settled as refused, "not bound here any
    /// more (<place>)", ledgered as the settle and counted in health's
    /// refused; nothing is sent. The operator's posts follow wherever
    /// approvals go, so they are never refused here. Returns how many.
    pub fn refuse_unbound(&self, binding: &str, bound: impl Fn(&str) -> bool) -> usize {
        let mut n = 0;
        for target in self.open_targets() {
            if binding_of(&target) != binding || target == OPERATOR_TARGET || bound(&target) {
                continue;
            }
            let place = target.split_once(':').map_or(target.as_str(), |(_, p)| p);
            let why = format!("not bound here any more ({place})");
            for a in self.open_for(&target) {
                let detail = json!({"error": why, "unbound": place});
                // Nothing was sent: the honest receipt is `never_posted`.
                match self.settle(
                    &a.correlation_id,
                    Outcome::Failed,
                    Receipt::NeverPosted,
                    None,
                    detail,
                    binding,
                ) {
                    Ok(_) => n += 1,
                    Err(e) => tracing::warn!(
                        error = %format!("{e:#}"),
                        post = %a.correlation_id,
                        "a post for a place no longer bound was not settled"
                    ),
                }
            }
        }
        n
    }

    /// `dispatched`, before the post's first call.
    pub fn dispatch(&self, correlation_id: &str) -> Result<Action> {
        self.kernel.outbox_dispatch(correlation_id)
    }

    /// Settle a post with what the channel answered: `detail` holds its
    /// messages. A failure is a refusal no retry can change.
    ///
    /// **The receipt is the caller's word** (theseus-vug): whoever tried to
    /// deliver the post says which of the three it was, and it is written
    /// into the settle's `detail` as `receipt`, so the post's own record and
    /// its settle's ledger row carry it, and no reader has to rebuild
    /// delivery from an outcome. The kernel refuses a settle that names no
    /// receipt, or one the outcome contradicts (`Receipt::agrees`).
    pub fn settle(
        &self,
        correlation_id: &str,
        outcome: Outcome,
        receipt: Receipt,
        external_op_id: Option<String>,
        mut detail: Value,
        producer: &str,
    ) -> Result<Action> {
        let now = theseus_protocol::now_unix_ms();
        detail["receipt"] = json!(receipt.as_str());
        let s = self.kernel.outbox_settle(&Completion {
            correlation_id: correlation_id.into(),
            outcome,
            result_ref: None,
            external_op_id,
            started_at_ms: now,
            finished_at_ms: now,
            producer: producer.into(),
            signature: None,
            cost_micros: None,
            detail: Some(detail),
        })?;
        let a = match s {
            Settled::Now(a) => {
                // The receipt leads the error line, so every surface that
                // prints it says whether anything was sent (theseus-vug).
                let error = (a.state == ActionState::Failed).then(|| {
                    let why = a
                        .detail
                        .as_ref()
                        .and_then(|d| d["error"].as_str())
                        .unwrap_or("refused");
                    format!("{}: {why}", receipt.words())
                });
                self.with(|ix| {
                    ix.open.remove(&a.correlation_id);
                    let c = ix
                        .counts
                        .entry(binding_of(target_of(&a)).to_string())
                        .or_default();
                    c.took(a.state == ActionState::Failed, Some(receipt));
                    if let Some(e) = &error {
                        c.last_error = Some((now, e.clone()));
                    }
                })?;
                a
            }
            Settled::Already(a) => {
                self.with(|ix| {
                    ix.open.remove(&a.correlation_id);
                })?;
                a
            }
        };
        self.bump();
        Ok(a)
    }

    /// A delivery went wrong and will be tried again: health says so.
    pub fn error(&self, binding: &str, what: impl Into<String>) {
        let what = what.into();
        let _ = self.with(|ix| {
            ix.counts.entry(binding.to_string()).or_default().last_error =
                Some((theseus_protocol::now_unix_ms(), what));
        });
    }

    /// A binding's outbox for health and the Observatory; zeros until the
    /// index is read (`warm`, just after serving).
    pub fn status(&self, binding: &str) -> OutboxStatus {
        self.peek(|ix| {
            let open: Vec<&Open> = ix
                .open
                .values()
                .filter(|o| binding_of(&o.target) == binding)
                .collect();
            let c = ix.counts.get(binding).cloned().unwrap_or_default();
            OutboxStatus {
                pending: open.len() as u64,
                sent: c.sent,
                failed: c.failed,
                oldest_pending_ms: open.iter().map(|o| o.planned_at_ms).min().unwrap_or(0),
                last_error: c.last_error.as_ref().map(|(_, e)| e.clone()),
                last_error_ms: c.last_error.as_ref().map_or(0, |(t, _)| *t),
            }
        })
        .unwrap_or_default()
    }

    /// Whether a question's card is an outbox post: a press on it is settled
    /// by the card's settle, not by the press. A card from before the outbox
    /// is not.
    pub fn has_card(&self, question: &str) -> bool {
        self.with(|ix| ix.carded.contains(question))
            .unwrap_or(false)
    }

    /// Whether a question has an outbox post that settles when it closes: a
    /// card, or a needs-you post (theseus-suvpe). A press on either leaves its
    /// edit to the settle.
    pub fn has_post(&self, question: &str) -> bool {
        self.with(|ix| ix.carded.contains(question) || ix.pinged.contains(question))
            .unwrap_or(false)
    }

    /// Whether a question has pinged the owner's DM already (theseus-j7cje):
    /// one needs-you post per question, a restart included.
    pub fn pinged(&self, question: &str) -> bool {
        self.with(|ix| ix.pinged.contains(question))
            .unwrap_or(false)
    }

    /// The next post a target waits on, oldest first; None when none waits,
    /// or the next is not written yet.
    pub fn next_for(&self, target: &str) -> Option<Action> {
        self.open_for_ids(target)
            .first()
            .and_then(|id| match self.kernel.outbox_action(id) {
                Ok(Some(a)) if !a.state.is_settled() => Some(a),
                Ok(Some(a)) => {
                    let _ = self.with(|ix| ix.open.remove(&a.correlation_id));
                    self.next_for(target)
                }
                Ok(None) => None,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), post = %id, "outbox post unreadable");
                    None
                }
            })
    }

    fn open_for_ids(&self, target: &str) -> Vec<String> {
        let held = self.kernel.held_since().is_some();
        self.with(|ix| {
            ix.open
                .iter()
                .filter(|(_, o)| o.target == target && !(held && o.waits))
                .map(|(id, _)| id.clone())
                .collect()
        })
        .unwrap_or_default()
    }

    /// The text of a reply's loops, by node: `[[loop, node id], …]` in the
    /// body becomes `[(loop, text)]`. A node that is gone is skipped.
    pub fn reply_texts(&self, body: &Value) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        for l in body["loops"].as_array().into_iter().flatten() {
            let (Some(i), Some(id)) = (l[0].as_u64(), l[1].as_str()) else {
                continue;
            };
            if let Some(text) = self.said(id) {
                out.push((i as u32, text));
            }
        }
        // A loop the re-ask check withdrew (issue 73, Phase 3): its words streamed into the place
        // already, so its key reads that they were withdrawn, in its place among the loops.
        for i in body["withdrawn"].as_array().into_iter().flatten() {
            if let Some(i) = i.as_u64().and_then(|i| u32::try_from(i).ok()) {
                out.push((i, crate::turn::reask_step::WITHDRAWN.to_string()));
            }
        }
        out.sort_by_key(|(i, _)| *i);
        out
    }

    /// What an assistant node said, by its id: its text, when it has any.
    /// A task's report names its last message so (DD7).
    pub fn said(&self, node_id: &str) -> Option<String> {
        let node = self
            .store
            .inner()
            .latest_by_key(kinds::NODE, node_id)
            .ok()
            .flatten()
            .and_then(|r| r.decode::<crate::node::Node>().ok())?;
        match node.body {
            crate::node::Body::AssistantMessage { blocks, .. } => {
                Some(crate::provider::text_of(&blocks)).filter(|t| !t.is_empty())
            }
            _ => None,
        }
    }
}

impl crate::Core {
    /// The end of every clean stop, once the serving loop has ended
    /// (theseus-bv5, theseus-pfv): the posts already sent settle, until
    /// `[server] stop_grace_ms` after the stop began, and then the index is
    /// checkpointed after them, so the next start replays nothing. With no
    /// post in flight there is no wait, and the checkpoint costs nothing
    /// when the stop's own is still the newest. The web UI's held rows are
    /// written first (theseus-sqpx), in one frame, only when some wait.
    #[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
    pub async fn finish_stop(&self) -> InFlight {
        // Each terminal's program ends with the daemon (theseus-n88g.4).
        self.close_terminals().await;
        self.flush_web_rows();
        let t0 = std::time::Instant::now();
        let grace = std::time::Duration::from_millis(self.cfg.server.stop_grace_ms);
        let posts = self.outbox.settle_in_flight(grace).await;
        if posts.waited_for > 0 {
            let waited_ms = t0.elapsed().as_secs_f64() * 1000.0;
            if posts.left == 0 {
                tracing::info!(
                    posts = posts.waited_for,
                    waited_ms,
                    "stopping: the posts in flight settled"
                );
            } else {
                tracing::warn!(
                    posts = posts.waited_for,
                    left = posts.left,
                    waited_ms,
                    "stopping: posts still in flight at the grace's end stay dispatched; the next start sends them again under the same nonce"
                );
            }
        }
        crate::startup::stop_phase("posts settled");
        self.flush_judgments();
        // Nothing written on its own time after serving lands after this
        // checkpoint, where the next start would replay it (theseus-81kk).
        self.close_late_rows();
        // Durable by itself: redb's close may never come if a handle
        // outlives the runtime (theseus-8ub95).
        // A frame a writer the stop never waited for appends after it is
        // checkpointed as the store closes (theseus-fts6).
        theseus_store::leak::watch(self.store.inner());
        if let Err(e) = self.store.inner().checkpoint_for_close() {
            tracing::warn!(error = %format!("{e:#}"), "stopping: the last checkpoint failed; the next start replays the tail");
        }
        crate::startup::stop_phase("last checkpoint");
        self.planted_late_write();
        // The board's thread ends now, not when the core drops: the
        // runtime's drop waits for it (theseus-hanu).
        self.push.stop();
        posts
    }

    /// A debug build's plant (theseus-fts6): with `THESEUS_TEST_LATE_WRITE`
    /// set, one record written after the stop's last checkpoint, as a writer
    /// the stop never waited for writes one (the driver's `driver.started`
    /// row, when a stop comes as the daemon begins to serve). The store's
    /// close checkpoints it, so the next start replays nothing: theseusd's
    /// `tests/config_copy.rs` and `tests/versions.rs`.
    fn planted_late_write(&self) {
        // A handle that is never dropped (theseus-8ub95): redb never closes,
        // and the next start must still replay nothing.
        #[cfg(debug_assertions)]
        if std::env::var_os("THESEUS_TEST_LEAK_STORE").is_some() {
            std::mem::forget(self.store.inner().clone());
        }
        #[cfg(debug_assertions)]
        if std::env::var_os("THESEUS_TEST_LATE_WRITE").is_some() {
            let at = theseus_protocol::now_unix_ms();
            match self.store.put_meta("test.late_write", &at) {
                Ok(()) => tracing::info!("stopping: the plant's record, after the last checkpoint"),
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "stopping: the plant's record failed")
                }
            }
        }
    }

    /// The judge's settled judgments, written before the stop's last
    /// checkpoint (theseus-ych4): the sink writes only between turns, so a
    /// busy daemon can hold a backlog, and a restart must read every one.
    /// The stop waits for no running turn (one held at its model runs on
    /// while the daemon stops), so the line counts those running beside the
    /// flush, with its frames and its blobs' syncs (theseus-ehkp).
    fn flush_judgments(&self) {
        let t0 = std::time::Instant::now();
        let judge = &self.runner.judge;
        let syncs = self.store.blobs().syncs();
        let written = theseus_store::blocking(|| judge.flush_sink());
        if written > 0 {
            tracing::info!(
                judgments = written,
                ms = t0.elapsed().as_secs_f64() * 1000.0,
                frames = judge.flushed_frames(),
                blob_syncs = self.store.blobs().syncs().saturating_sub(syncs),
                turns_running = self.runner.pass.turns().running(),
                "stopping: the judge's settled judgments are written"
            );
        }
        crate::startup::stop_phase("judgments written");
    }

    /// After a restart onto the vault's changed config note (theseus-2fo), one
    /// line where approvals go, which reaches Discord whenever the binding is
    /// back.
    pub fn post_restart_notice(&self) {
        let Some(r) = self.config_gate.restarted() else {
            return;
        };
        let body = json!({"kind": "restarted", "at_unix_ms": r.at_unix_ms, "tables": r.tables});
        if let Err(e) = self.outbox.to_operator(None, body) {
            tracing::warn!(error = %format!("{e:#}"), "the restart's notice was not written");
        }
    }
}

#[cfg(test)]
mod tests_receipt;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Which bytes of `src` are code: not inside a line or block comment, a
    /// string, a raw string, or a char literal. A literal's delimiters count
    /// as code, its body does not.
    ///
    /// The sweep needs this twice over. Without it `.to_operator(` matches
    /// inside a string literal — this module's own test fixtures were being
    /// counted as call sites — and a `)` inside a literal ends a call's span
    /// early.
    fn code_mask(src: &str) -> Vec<bool> {
        let b = src.as_bytes();
        let mut m = vec![true; b.len()];
        let mut i = 0;
        let blank = |m: &mut Vec<bool>, from: usize, to: usize| {
            for x in m.iter_mut().take(to.min(b.len())).skip(from) {
                *x = false;
            }
        };
        while i < b.len() {
            match b[i] {
                b'/' if b.get(i + 1) == Some(&b'/') => {
                    let end = src[i..].find('\n').map_or(b.len(), |n| i + n);
                    blank(&mut m, i, end);
                    i = end;
                }
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    let end = src[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                    blank(&mut m, i, end);
                    i = end;
                }
                // A raw string: r, any number of #, then the quote.
                b'r' if matches!(b.get(i + 1), Some(&b'"' | &b'#')) => {
                    let mut h = i + 1;
                    while b.get(h) == Some(&b'#') {
                        h += 1;
                    }
                    if b.get(h) != Some(&b'"') {
                        i += 1;
                        continue;
                    }
                    let close = format!("\"{}", "#".repeat(h - i - 1));
                    let end = src[h + 1..]
                        .find(&close)
                        .map_or(b.len(), |n| h + 1 + n + close.len());
                    blank(&mut m, h + 1, end.saturating_sub(close.len()));
                    i = end;
                }
                b'"' => {
                    let mut j = i + 1;
                    while j < b.len() && b[j] != b'"' {
                        j += if b[j] == b'\\' { 2 } else { 1 };
                    }
                    blank(&mut m, i + 1, j);
                    i = j + 1;
                }
                // A char literal, not a lifetime: a lifetime has no closing
                // quote two or three bytes along.
                b'\'' => {
                    let end = if b.get(i + 1) == Some(&b'\\') {
                        i + 3
                    } else {
                        i + 2
                    };
                    if b.get(end) == Some(&b'\'') {
                        blank(&mut m, i + 1, end);
                        i = end + 1;
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
        m
    }

    /// The kinds named by a literal in each `to_operator`/`stage_to_operator`
    /// call of `src`, with the line each was read from.
    ///
    /// A call's span is **its own argument list**: from the `(` that opens it
    /// to the `)` that closes it, counting nesting and stepping over literals
    /// and comments. Taking the next `;` instead — which this did until the
    /// review of theseus-gm7bd — over-runs for every call in expression
    /// position: at one it ran 149 bytes past the call, out
    /// through two closing braces and a doc comment and into the next
    /// function. Nothing failed only because no over-run happened to contain
    /// a `"kind":`, and `kind` is a common word in this crate, so the next
    /// unrelated edit would have failed this guard for a reason nobody could
    /// have found.
    ///
    /// A call whose body is a variable or a helper names no literal and
    /// yields nothing: `hold_operator_kind` is what holds those.
    fn kinds_named_in(src: &str) -> Vec<(usize, String)> {
        let code = code_mask(src);
        let b = src.as_bytes();
        let mut out = Vec::new();
        let calls = src
            .match_indices(".to_operator(")
            .chain(src.match_indices(".stage_to_operator("));
        for (at, text) in calls {
            if !code.get(at).copied().unwrap_or(false) {
                continue; // inside a literal or a comment: not a call
            }
            // From the call's own `(` to the `)` that closes it.
            let open = at + text.len() - 1;
            let mut depth = 0i32;
            let mut end = b.len();
            for (i, ch) in b.iter().enumerate().skip(open) {
                if !code[i] {
                    continue;
                }
                match ch {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let span = &src[open..end.min(b.len())];
            let base = open;
            for (k, _) in span.match_indices("\"kind\"") {
                if !code.get(base + k).copied().unwrap_or(false) {
                    continue;
                }
                let after = &span[k + "\"kind\"".len()..];
                let Some(v) = after.trim_start().strip_prefix(':') else {
                    continue;
                };
                let v = v.trim_start();
                let Some(v) = v.strip_prefix('"') else {
                    continue;
                };
                let Some(n) = v.find('"') else { continue };
                out.push((src[..at].lines().count(), v[..n].to_string()));
            }
        }
        out
    }

    /// Every `*.rs` under `dir`, deepest first, as (path, text).
    fn rust_files(dir: &std::path::Path) -> Vec<(std::path::PathBuf, String)> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).expect("read the crate's source") {
                let p = e.expect("a source entry").path();
                if p.is_dir() {
                    todo.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let text = std::fs::read_to_string(&p).expect("read a source file");
                    out.push((p, text));
                }
            }
        }
        out
    }

    /// Every `to_operator`/`stage_to_operator` call of `src`, as the line it
    /// begins on (theseus-3i6d1).
    ///
    /// `kinds_named_in` above reads only the calls whose kind is a literal,
    /// which is why nothing forced a *new call site* onto `OPERATOR_KINDS`:
    /// a call that builds its body elsewhere, or computes its kind, is
    /// invisible to it and invisible to `hold_operator_kind` too unless some
    /// test happens to drive that path. This one enumerates the call sites
    /// themselves — the thing being listed — so the census below can hold
    /// every one of them, literal or not.
    fn operator_calls_in(src: &str) -> Vec<usize> {
        let code = code_mask(src);
        let mut out: Vec<usize> = src
            .match_indices(".to_operator(")
            .chain(src.match_indices(".stage_to_operator("))
            .filter(|(at, _)| code.get(*at).copied().unwrap_or(false))
            .map(|(at, _)| src[..at].lines().count())
            .collect();
        out.sort_unstable();
        out
    }

    /// **The census of operator call sites whose kind no test can read**
    /// (theseus-3i6d1): one row per file under `src/` that holds a
    /// `to_operator`/`stage_to_operator` call naming no literal kind. A row
    /// is a file, never a count (theseus-4vsrz): a count is a per-file
    /// number that two branches can both bump to the same wrong total and
    /// merge clean, so the walk derives each file's count at test time and
    /// the list holds only the set of files.
    ///
    /// Those are the calls `the_operator_call_sites_name_only_listed_kinds`
    /// cannot see, and the ones `hold_operator_kind` only catches on a path
    /// some test drives. Between them they left a hole exactly the shape of
    /// "a new call site, with a computed kind, that nothing exercises" — and
    /// a hand-kept list with no completeness test is how the delivery
    /// failure theseus-haw2b got in.
    ///
    /// This table closes it the only way a static check can: by walking.
    /// Add such a call in a file the table lacks and
    /// `every_operator_call_site_is_accounted_for` fails naming your file.
    /// What to do when it does is in that test's message: put the kind in
    /// [`OPERATOR_KINDS`], make sure some test drives the call so
    /// `hold_operator_kind` can see it, and then add the file here. A further
    /// computed call in a file already listed is not a census event, and
    /// nothing static catches it: only the run-time hold
    /// (`hold_operator_kind`) reads it, and only on a path some test drives.
    ///
    /// It is a census, not a permission: a row here does not make a kind
    /// legal, it records that this call's kind cannot be read from the
    /// source and must be held at run time instead.
    const COMPUTED_SITES: &[&str] = &[
        "card/dm.rs",
        "day_ceiling.rs",
        "defcon/tend.rs",
        "initiative/digest.rs",
        "initiative/speak.rs",
        "judge/notice.rs",
        "judge/onto/stage.rs",
        "mcp/mod.rs",
        "needs_you.rs",
        "outbox.rs",
        "personas/note.rs",
        "project/asked.rs",
        "project/heard.rs",
        "project/look.rs",
        "retract.rs",
        "rpc/disk_watch.rs",
        "rpc/plan.rs",
        "rpc/routines_watch.rs",
        "rule_notice.rs",
        "sweep_notice.rs",
        "turn/admission.rs",
        "turn/aside_step.rs",
        "turn/ceiling_step.rs",
    ];

    /// Staged is listed, statically (theseus-gm7bd): every operator call in
    /// this crate that names its kind by a literal names one `OPERATOR_KINDS`
    /// holds.
    ///
    /// `hold_operator_kind` catches an unlisted kind only on a path some test
    /// drives, and a new call site is exactly the thing that may have none.
    /// This reads the source instead, so a call added anywhere under `src/`
    /// is held whether or not it is ever run.
    #[test]
    fn the_operator_call_sites_name_only_listed_kinds() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = rust_files(&src);
        assert!(
            files.len() > 100,
            "only {} source files found under {}: the sweep read the wrong tree",
            files.len(),
            src.display()
        );
        let mut found = 0;
        let mut unlisted = Vec::new();
        for (path, text) in &files {
            for (line, kind) in kinds_named_in(text) {
                found += 1;
                if !is_operator_kind(&kind) {
                    let p = path.strip_prefix(&src).unwrap_or(path);
                    unlisted.push(format!("{}:{line}: {kind:?}", p.display()));
                }
            }
        }
        // The bar is met by an empty set unless the sweep is held to having
        // read something. When it was written it reached 13 of this crate's
        // 42 operator call sites: the other 29 build their body elsewhere or
        // compute the kind, and `hold_operator_kind` is what holds those.
        assert!(
            found >= 10,
            "the sweep named only {found} kinds: it matched no call sites, so it holds nothing"
        );
        assert!(
            unlisted.is_empty(),
            "these operator posts name a kind outbox::OPERATOR_KINDS does not \
             list, so the binding's guard test never drives them and nothing \
             proves they reach the owner (theseus-haw2b): {unlisted:#?}"
        );
    }

    /// **Completeness** (theseus-3i6d1), in the shape of
    /// `crates/complete.rs`: the thing being listed is *enumerated* — every
    /// operator call site under `src/` — and the lists are judged against
    /// that walk, never the other way round.
    ///
    /// `the_operator_call_sites_name_only_listed_kinds` above walks the
    /// calls whose kind it can read and holds each to [`OPERATOR_KINDS`];
    /// that is 13 of 42 call sites, and it is blind to the other 29 by
    /// construction. `hold_operator_kind` holds a computed kind, but only on
    /// a path some test drives, and a new call site is exactly the thing
    /// that may have none. So neither reaches a call whose kind is computed
    /// *and* which nothing exercises, and that gap is what this closes only
    /// in part: what is compared is the set of files holding a computed-kind
    /// call, not a count per file. A call in a file nobody has listed fails
    /// here, whether or not any test ever runs it; a further computed-kind
    /// call in a file already listed passes, and nothing static catches it
    /// (the run-time hold reads it only on a path some test drives).
    ///
    /// It does not read a computed kind — nothing static can. What it
    /// guarantees is that **no file can gain its first such call in silence**.
    #[test]
    fn every_operator_call_site_is_accounted_for() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = rust_files(&src);
        assert!(
            files.len() > 100,
            "only {} source files found under {}: the sweep read the wrong tree",
            files.len(),
            src.display()
        );
        let (mut calls, mut literal) = (0usize, 0usize);
        let mut computed: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for (path, text) in &files {
            let here = operator_calls_in(text).len();
            if here == 0 {
                continue;
            }
            let named = kinds_named_in(text).len();
            calls += here;
            literal += named;
            let p = path.strip_prefix(&src).unwrap_or(path);
            let left = here.saturating_sub(named);
            if left > 0 {
                computed.insert(p.display().to_string(), left);
            }
        }
        // The positive bar: a walk that matched nothing would otherwise pass
        // every check below it, which is the very bug this test exists for.
        assert!(
            calls >= 40 && literal >= 10,
            "the walk found {calls} operator call sites, {literal} of them naming \
             a literal kind: it matched almost nothing, so it holds nothing. \
             Fix operator_calls_in before trusting this test."
        );

        let spec = crate::complete::MustBeComplete {
            item: "a file holding an operator call whose kind no sweep can read",
            list: "outbox::tests::COMPUTED_SITES, the census",
            world: "the walk of every to_operator/stage_to_operator call under \
                    crates/theseus-core/src",
            add: "a call site was added whose kind this crate's source does not \
                  name. Put that kind in outbox::OPERATOR_KINDS (an unlisted \
                  kind settles Failed, theseus-haw2b), make sure a test drives \
                  the call so hold_operator_kind can see it, and then add the \
                  file to COMPUTED_SITES",
            drop: "a file's last computed-kind call went, or its kind became a \
                   literal: delete its row from COMPUTED_SITES",
            // 25 files held 29 such calls when this was written; a bar of
            // 20 files is low enough not to need an edit for every move and
            // high enough that a walk which stopped matching fails here.
            least: 20,
            stale_fails: true,
        };
        let walked = crate::complete::check(
            &spec,
            COMPUTED_SITES
                .iter()
                .map(|p| ((*p).to_string(), String::new())),
            computed
                .iter()
                .map(|(p, n)| (p.clone(), format!("{n} computed-kind calls"))),
        );
        assert!(walked >= 20, "{walked} files walked");
    }

    /// theseus-nuqut: every announcement kind is an operator kind, and the
    /// owner's own two lists come out the way he drew them. His rule,
    /// 2026-11-12: *"urgency = main dm"*.
    #[test]
    fn the_announcement_kinds_are_the_owners_list_and_nothing_else() {
        assert!(!ANNOUNCEMENT_KINDS.is_empty());
        for k in ANNOUNCEMENT_KINDS {
            assert!(
                is_operator_kind(k),
                "{k} announces but OPERATOR_KINDS does not list it"
            );
            assert!(announces(&json!({"kind": k})), "{k}");
        }
        // To the thread, by his list: the morning FYI and the posted digest.
        for k in ["initiative", "digest"] {
            assert!(announces(&json!({"kind": k, "text": "x"})), "{k}");
        }
        // Staying in the DM: approvals and needs-you asks, the questions and
        // cards waiting on him, retractions, and what became of finished work.
        for k in [
            "needs_you",
            "jev_notice",
            "card_question",
            "standing_card",
            "seal_card",
            "link_card",
            "onto_card",
            "persona_soul",
            "retraction",
            "landed",
            "notice",
            "disk",
            "privacy_warning",
        ] {
            assert!(!announces(&json!({"kind": k, "text": "x"})), "{k}");
            assert!(is_operator_kind(k), "{k} is no operator kind at all");
        }
    }

    /// `spend_ceiling` is written by four call sites and only two of them
    /// announce, so the kind cannot say: the body's `announce` does
    /// (theseus-nuqut). These are the bodies those sites build.
    #[test]
    fn the_announce_key_settles_a_kind_its_call_sites_disagree_about() {
        let ceiling = |extra: Value| {
            let mut b = json!({"kind": "spend_ceiling", "text": "x"});
            if let Some(o) = extra.as_object() {
                for (k, v) in o {
                    b[k] = v.clone();
                }
            }
            b
        };
        // `day_ceiling.rs` and `aws/month_warn.rs`'s stop: no key, the DM.
        assert!(!announces(&ceiling(json!({}))));
        // `aws/month_warn.rs`'s warning and `google/tend.rs`'s upkeep note.
        assert!(announces(&ceiling(json!({"announce": true}))));
        // Only `true` announces: a missing, null or false key does not, and
        // neither does the string "true".
        for v in [json!(false), json!(null), json!("true"), json!(1)] {
            assert!(!announces(&ceiling(json!({"announce": v}))), "{v}");
        }
        // A body with no kind at all announces nothing.
        assert!(!announces(&json!({})));
        assert_eq!(ANNOUNCE_KEY, "announce");
        // Issue 100: `"announce": false` is conversational. It keeps even a kind that announces in
        // the owner's DM, and only `false` says so.
        for k in ANNOUNCEMENT_KINDS {
            let body = json!({"kind": k, "text": "x", ANNOUNCE_KEY: false});
            assert!(!announces(&body), "{k}");
            assert!(conversational(&body), "{k}");
        }
        for v in [json!(true), json!("false"), json!(0), Value::Null] {
            assert!(
                !conversational(&json!({"kind": "notice", ANNOUNCE_KEY: v})),
                "{v}"
            );
        }
        assert!(!conversational(&json!({"kind": "notice"})));
    }

    /// Staged is listed, at run time (theseus-gm7bd): a kind nobody listed
    /// fails loudly on any path a test drives, including one whose kind the
    /// call site computes and the sweep above cannot read.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "does not list")]
    fn an_unlisted_kind_staged_to_the_operator_fails_a_debug_build() {
        let dir = tempfile::tempdir().unwrap();
        let o = outbox(&dir);
        let computed = "a_kind_nobody_listed";
        drop(o.stage_to_operator(None, json!({"kind": computed, "text": "x"})));
    }

    /// The sweep reads a call's own kind and nothing else.
    #[test]
    fn the_sweep_reads_the_kind_of_the_call_it_is_standing_in() {
        let one = "x.stage_to_operator(None, json!({\"kind\": \"notice\"}))?;";
        assert_eq!(kinds_named_in(one), vec![(1, "notice".to_string())]);
        // Multi-line, and a kind in a later statement is not this call's.
        let two = "a.to_operator(\n    None,\n    json!({\"kind\": \"disk\"}),\n)?;\n\
                   let other = json!({\"kind\": \"reply\"});";
        assert_eq!(kinds_named_in(two), vec![(1, "disk".to_string())]);
        // A body built elsewhere names nothing: the debug assertion holds it.
        assert!(kinds_named_in("a.to_operator(None, body)?;").is_empty());

        // The span is the call's own argument list, not everything up to the
        // next `;`. A call in expression position has no `;` of its own, and
        // reading to the next one walked out of the function entirely.
        // This `expr` alone guards nothing: it passes under the old
        // `;`-ended code too. `arm` below is the fixture that guards this rule.
        let expr = "let x = match q {\n    true => a.to_operator(None, body),\n\
                    false => Err(e),\n};\nfn next() { j!({\"kind\": \"nope\"}); }";
        assert!(
            kinds_named_in(expr).is_empty(),
            "the span must not run past the call's own `)`"
        );

        // What each of the next three guarding fixtures (`arm`, `inner`,
        // `after`) catches (theseus-4vsrz, B7). Each puts its `"kind":` where
        // only the right span reaches it, so each fails under the one revert
        // it names and passes under the others. `nested` and `paren` sit among
        // them and guard nothing alone.
        //
        // Expression position: the `"kind":` sits in the next arm, before the
        // first `;`, so reading to the next `;` finds it and the call's own
        // `)` does not. Catches: ending the span at a `;` instead of a `)`.
        let arm = "let x = match q {\n    true => a.to_operator(None, body),\n\
                   false => j!({\"kind\": \"nope\"}),\n};";
        assert!(
            kinds_named_in(arm).is_empty(),
            "the arm after the call is not the call's"
        );
        // A `;` inside the call (a block in its body) does not end it, and
        // a `)` nested deeper than the call's own does not either, so the
        // kind after both is still read. Catches: ending at the first `;`,
        // and ending at the first `)`.
        let inner =
            "a.to_operator(None, json!({\"t\": { let n = f(g(1)); n }, \"kind\": \"disk\"}))?;";
        assert_eq!(kinds_named_in(inner), vec![(1, "disk".to_string())]);
        // A nested `)` inside the call does not end it early. This `nested`
        // alone guards nothing: it passes under every variant of the span
        // rule. `inner` above is the fixture that guards the nesting rule.
        let nested = "a.to_operator(None, json!({\"kind\": f(g(1), \"x\")}))?;";
        assert!(
            kinds_named_in(nested).is_empty(),
            "a computed kind names none"
        );

        // A `)` inside a string literal does not end it either. This `paren`
        // alone guards nothing: it passes under every variant. `after` below
        // is the fixture that guards the string rule.
        let paren = "a.to_operator(None, json!({\"kind\": \"notice\", \"t\": \")\"}))?;";
        assert_eq!(kinds_named_in(paren), vec![(1, "notice".to_string())]);
        // The kind after the literal `)`: only a span that steps over the
        // string reaches it. Catches: counting a `)` inside a literal.
        let after = "a.to_operator(None, json!({\"t\": \")\"}), json!({\"kind\": \"notice\"}))?;";
        assert_eq!(kinds_named_in(after), vec![(1, "notice".to_string())]);

        // A call named inside a string or a comment is not a call site. This
        // module's own fixtures are exactly that, and were being counted.
        let quoted = "let doc = \"a.to_operator(None, json!({`kind`: `x`}))\";";
        assert!(kinds_named_in(&quoted.replace('`', "\"")).is_empty());
        let commented = "// a.to_operator(None, json!({\"kind\": \"ghost\"}))?;";
        assert!(kinds_named_in(commented).is_empty());
    }

    pub(super) fn outbox(dir: &tempfile::TempDir) -> Arc<Outbox> {
        let store = Store::open(&dir.path().join("store")).unwrap();
        let kernel = Arc::new(Kernel::new(
            store.shared(),
            Arc::new(theseus_kernel::RealClock),
            Default::default(),
        ));
        Arc::new(Outbox::new(store, kernel))
    }

    /// A clean stop's wait (theseus-pfv): once the stop begins no post is
    /// dispatched; a post already sent is waited for until it settles; with
    /// none in flight there is no wait. On tokio's paused clock, so the waits
    /// are exact whatever the machine is doing.
    #[tokio::test(start_paused = true)]
    async fn a_stop_waits_for_the_posts_already_sent_and_dispatches_no_more() {
        let dir = tempfile::tempdir().unwrap();
        let o = outbox(&dir);
        let sending = o.sending().expect("not stopping yet");
        o.stop_sending();
        assert!(o.stopping());
        assert!(
            o.sending().is_none(),
            "a stopping daemon dispatches nothing"
        );
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            drop(sending);
        });
        let t0 = tokio::time::Instant::now();
        let r = o.settle_in_flight(Duration::from_secs(10)).await;
        assert_eq!(
            r,
            InFlight {
                waited_for: 1,
                left: 0
            }
        );
        let waited = t0.elapsed();
        assert!(waited >= Duration::from_millis(20), "{waited:?}");
        assert!(waited < Duration::from_secs(5), "{waited:?}");

        let other = tempfile::tempdir().unwrap();
        let idle = outbox(&other);
        let t0 = tokio::time::Instant::now();
        let r = idle.settle_in_flight(Duration::from_secs(10)).await;
        assert_eq!(
            r,
            InFlight {
                waited_for: 0,
                left: 0
            }
        );
        assert!(t0.elapsed() < Duration::from_secs(1));
        assert!(idle.sending().is_none());
    }

    /// The grace counts from the stop's start, not from the wait's: a post
    /// that never settles is left, and the stop takes no longer for it. On
    /// tokio's paused clock: the wait is exactly what is left of the grace.
    #[tokio::test(start_paused = true)]
    async fn a_post_that_never_settles_is_left_when_the_grace_since_the_stop_ends() {
        let dir = tempfile::tempdir().unwrap();
        let o = outbox(&dir);
        let _sending = o.sending().unwrap();
        o.stop_sending();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let t0 = tokio::time::Instant::now();
        let r = o.settle_in_flight(Duration::from_millis(400)).await;
        assert_eq!(
            r,
            InFlight {
                waited_for: 1,
                left: 1
            }
        );
        let waited = t0.elapsed();
        assert!(
            waited < Duration::from_millis(350),
            "the grace ran from the wait, not the stop: {waited:?}"
        );
    }

    /// Tasks started from a place report where the binding says (theseus-xlxp4),
    /// and where the place posts when it says nothing or takes it back.
    #[test]
    fn a_places_tasks_report_where_the_binding_homes_them() {
        let dir = tempfile::tempdir().unwrap();
        let o = outbox(&dir);
        let dm = "discord:dm:1".to_string();
        let home = TaskHome {
            target: "discord:channel:2".into(),
            label: "#tasks".into(),
        };
        assert_eq!(o.report_target(Some(dm.clone())), (Some(dm.clone()), None));
        o.home_tasks(&dm, Some(home));
        assert_eq!(
            o.report_target(Some(dm.clone())),
            (Some("discord:channel:2".into()), Some("#tasks".into()))
        );
        assert_eq!(
            o.report_target(Some("discord:channel:9".into())),
            (Some("discord:channel:9".into()), None),
            "another place keeps its own"
        );
        assert_eq!(o.report_target(None), (None, None));
        o.home_tasks(&dm, None);
        assert_eq!(o.report_target(Some(dm.clone())), (Some(dm), None));
    }
}

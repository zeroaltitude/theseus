//! A session's event stream as Discord messages. Pure: notifications and
//! posts in, messages out, so the whole rendering is tested without Discord.
//!
//! Two kinds of message (theseus-q4v):
//! - **Live progress**, the `Renderer`, best-effort and never replayed: while a
//!   turn runs, each loop's streamed text as messages edited in place (split
//!   under Discord's 2000-character limit, with code fences closed and
//!   reopened across a split), and one message per loop listing its tool
//!   calls, updated as each runs. Rendering is a diff: every tick re-renders
//!   the live turns and emits only the messages whose text changed, so a burst
//!   of deltas costs one edit. A turn's tool messages are bounded
//!   (theseus-8wm): its first `STEP_LOOPS - 1` loops keep one each, and every
//!   loop from there on shares the step's message, which goes out when it is
//!   due (a loop's end, a call waiting for or getting an answer, the turn's
//!   end) rather than at each call's every state. So a builder's step of
//!   fifty tool loops costs its place six messages, not fifty.
//! - **Posts**, the outbox's, delivered once: a turn's reply (its loops' text
//!   in their final form, and a footer with the turn's model, loops, tools,
//!   dollars, and time), a confirm card with Approve and Decline buttons and
//!   how it closed, and notices. Their text is `reply_parts`, `card`,
//!   `settled`, and the notice functions below. A reply's parts have the keys
//!   the stream used, so its last state edits the streamed messages.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde_json::Value;
use theseus_core::outbox::Closed;
use theseus_protocol::{ConfirmRequest, Event, TurnSubmitResult};
pub(crate) mod answer_v2;
mod approval;
mod ask;
mod beside;
mod board;
pub(crate) mod board_v2;
pub(crate) mod card_v2;
pub(crate) mod cite;
pub(crate) mod code;
mod deferred;
pub(crate) mod fold;
mod held;
mod heldquestion;
pub(crate) mod history;
pub(crate) mod horizon;
pub(crate) mod leaving;
pub(crate) mod panel_card;
pub(crate) mod post;
mod preview;
pub(crate) mod process;
mod refold;
mod reply;
pub(crate) mod sched;
pub(crate) mod settings;
pub(crate) mod snapshot;
mod step;
mod subagent;
mod tables;
pub(crate) mod task_view;
#[cfg(test)]
mod tests_pin;
pub(crate) mod v2;
mod wakes;
pub use approval::strip_ask;
pub use ask::{details as question_details, needs_you, needs_you_parts};
pub use beside::beside_parts;
pub use board::{board, tasks_here, BOARD_HEAD, BOARD_KEY};
pub use reply::{reply_parts, reply_parts_in, wake_header};
use step::{render_turn, step_loop, STEP_ROLL};
pub use subagent::{subagent_parts, subagent_parts_ended};
pub use tables::fence_tables;
pub use wakes::wakes;

/// Discord's limit is 2000 characters; parts stay under it with room for a fence repair.
pub const PART_LIMIT: usize = 1900;
pub(crate) const DISCORD_LIMIT: usize = 2000;
/// Turns kept for late updates (a confirm answered after the turn parked).
const RECENT_TURNS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Buttons {
    /// Leave the message's components as they are.
    Keep,
    /// Approve and Decline for this correlation id.
    Confirm(String),
    /// Go on, and Stop for a task (Decline for a conversation), for a budget question that a raise answers (build 306).
    GoOn(String, bool),
    /// Decline alone, for a question the daemon offers no yes to: one that
    /// takes a value, which no button carries (a secret to keep, issue 29).
    Decline(String),
    /// A decline, and the form for a secret's value, in the owner's direct messages only (issue 29).
    KeepForm(String),
    /// One button per option of an `owner_ask` question (theseus-j7cje).
    Ask(String, Vec<String>),
    /// A needs-you card (theseus-suvpe): the question's choices, else Approve
    /// and Decline, and always Details.
    Card(String, Vec<String>),
    /// Approve, the question's grant, and Decline (theseus-drjs).
    ConfirmGrant(String, theseus_protocol::grants::GrantOffer),
    /// A "Should I have asked?" select menu (theseus-sgh): an option per notified tool, `MAX_ASKED`.
    ShouldHaveAsked(Vec<Asked>),
    /// A Jev notice's right / wrong / noise, for this judgment; `true` for a
    /// notice of its labels (issue 72): the same presses, in its own words.
    JevLabel(String, bool),
    /// A reminder's Done and three snoozes, for this wake (theseus-8ux6x).
    Reminder(String),
    /// A routine's or a watch's post: this wake, and the answers `(id, label)` it offers (theseus-j90w2).
    Horizon(String, Vec<(String, String)>),
    /// An expired card's "Ask again" for this question (theseus-27p6w).
    Again(String),
    /// A mint's card (theseus-xzxqv): Undo, for this write (the judgment's id).
    OntoUndo(String),
    /// A note of an act done unasked (issue 57): Undo, for this post.
    Told(String),
    /// A failed task's report (issue 163): Try again, with these dollars (0: what it had), and Let it go, for this execution.
    FailedTask(String, u64),
    /// A pursuit's line (issue 73): its controls by name (`runtime/pursuit_press.rs`), for this execution.
    Pursuit(String, Vec<String>),
    /// A new persona's card (theseus-utfnl): Write its soul and Decline, for this persona.
    PersonaSoul(String),
    /// An MCP server's sign-in card (issue 59): Sign in and Sign out, for this server.
    McpSignIn(String),
    /// Accept and Reject for one proposed person: their key, whether it is ambiguous, and the
    /// snapshot of the proposals the card showed.
    Proposal((String, bool, String)),
    /// Google's consent card (issue 59): Connect Google and Revoke Google.
    Consent(String),
    /// A self note's Drop for each started item `(id, title)` and its Halt (theseus-o1h3f.7).
    SelfNote(Vec<(String, String)>),
    /// The self-halt note's Resume (theseus-6s7ll).
    SelfResume,
    /// What Theseus changed of his plan (issue 157): the undo's id; and what he is asked about the new ones of it (issue 167).
    Plan(String, Vec<theseus_protocol::help::PlanAsk>),
    /// A live owner-card question (theseus-6f8t0): its proposal's id.
    CardQuestion(String),
    /// A content label's one Remove button, for this `(session, flag)` (theseus-9ymz0).
    ContentRemove(String, String),
    /// DEFCON's card (issue 87): Acknowledge, for the hard signals open when the card was made (its time).
    Defcon(u64),
    /// Accept and Decline (39b's layer-1 card): Approve's and Decline's ids.
    Accept(String),
    /// A reply's cited sources, for the session whose recall gave them, and the turn whose
    /// message it offers to make a task (theseus-bh3t.5).
    Sources(String, Vec<cite::Source>, Option<String>),
    /// A turn's folded steps (issue 56): Show steps, or open at a page, Hide steps
    /// and the pages' buttons; and the turn's "Should I have asked?" choices.
    Fold(fold::FoldButtons),
    /// A folded FYI note (issue 56): Show note, or, open, Hide note, for this post.
    FoldNote(String, bool),
    /// These, and the button that shows what the card of this question hides, in these words (`render/code.rs`).
    Code(Box<Buttons>, String, &'static str),
    /// Remove every component.
    Clear,
    /// Components V2 (theseus-2j2ka): the write's `content` is the components as JSON,
    /// sent with the V2 flag and no text (`courier/v2.rs`).
    V2,
}

/// One "should have asked" choice (theseus-sgh): a notified tool, and the
/// call whose notice it was, which the press names. On a tool message it is
/// the tool's newest notified call there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub undo: bool,
    pub tool: String,
    pub correlation_id: Option<String>,
}

/// Discord allows 25 options in a select menu.
pub const MAX_ASKED: usize = 25;

/// A structured notice (a Discord embed): a call ran under a `notify` posture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeCard {
    pub title: String,
    /// 0xRRGGBB.
    pub color: u32,
    pub description: String,
    pub fields: Vec<(String, String)>,
    /// A "Make actions like this ask in the future" button for this call;
    /// None once its tool asks first (theseus-sgh).
    pub ask: Option<Asked>,
}

pub const AMBER: u32 = 0xE3A008;

/// How a confirm message opens; the runtime strips it when the card resolves.
pub const ASK: &str = "**Approve?** ";
/// How a floor confirm opens.
pub const FLOOR_ASK: &str = "🔒 **Floor: Theseus's own state or secrets. Approve?** ";
/// How a budget question opens (theseus-0sg): the session reached its limit.
pub const BUDGET_ASK: &str = "💵 **Budget:** ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// "Theseus is typing…" (Discord shows it for about ten seconds).
    Typing,
    /// Create or edit the notice message for `key`.
    Notice { key: String, card: NoticeCard },
    /// Create the message for `key`, or edit it when it already exists.
    Upsert {
        key: String,
        content: String,
        buttons: Buttons,
    },
}

impl Op {
    /// The message it writes; typing writes none.
    pub fn key(&self) -> Option<&str> {
        match self {
            Op::Typing => None,
            Op::Notice { key, .. } | Op::Upsert { key, .. } => Some(key),
        }
    }
}

/// Where a place's approval cards go (the place rule, theseus-zmgb).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Route {
    /// Here: the place is private, so the owner's answer here counts.
    #[default]
    Here,
    /// To the DM with an owner, `user`, which `dm` names (`DM @zeroaltitude`); the
    /// place (`place`, as `#general`) gets a one-line note that says so and
    /// why an answer here would not count (`why`).
    Dm {
        user: u64,
        dm: String,
        place: String,
        why: String,
    },
    /// Nowhere on Discord: the place is shared, and no DM with an owner is
    /// bound. The note says why, and where to answer.
    Elsewhere { why: String },
}

/// A card as posted: its text, the line its settle names, and whether it is a
/// budget question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardText {
    /// The card's last message, which carries its buttons.
    pub content: String,
    /// The messages before it, when its words are longer than one (a
    /// settings card, `settings.rs`): each whole, in order.
    pub more: Vec<String>,
    pub line: String,
    pub budget: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ToolState {
    Proposed,
    Running,
    Waiting,
    Background,
    Done {
        status: String,
        ms: u64,
    },
    /// A job ended at its time limit: what happened, never a failure's word (issue 37).
    Cut {
        words: String,
        ms: u64,
    },
    /// Declined, superseded, or cancelled before it ran.
    NotRun,
    Answered {
        approved: bool,
        by: String,
    },
    /// A `/stop` ended it, running or waiting (W1): what the operator asked
    /// for, so it reads as the stop's own card does, never as a failure and
    /// apart from a cancel's `not run` (theseus-4uw).
    Stopped {
        by: String,
    },
}

#[derive(Debug, Clone)]
struct ToolLine {
    tool_use_id: String,
    tool: String,
    summary: String,
    correlation_id: Option<String>,
    state: ToolState,
    /// The setting that made it a notice (`enforcement = notify`) when a
    /// notify posture ran it.
    notice: Option<String>,
    /// What the secret broker gave it, by name: `gh got GH_TOKEN`
    /// (theseus-dcy). The gate says it first, and the job's start says what
    /// it actually got.
    granted: Option<String>,
    /// It runs in L1 (M4 17b), and what it may reach (18c): `no network`, or
    /// `egress: github.com:443`; its summary gains what it wrote to scratch,
    /// and the hosts it reached.
    l1: Option<String>,
    /// Its notice's score once its judgment lands (M5 step 24): `risk 12%
    /// (canary)`.
    risk: Option<String>,
    /// Its end comes back late, in a turn of its own: it went to the
    /// background, or it waited for an answer. theseus-9zif keeps its turn
    /// alive for exactly that, so the step's shared message must not fold
    /// its line away (theseus-8wm): that line is the only place the late
    /// end has to land.
    late: bool,
    /// The result nodes whose ends it has taken (`end`): a turn read back from
    /// its nodes (`refold.rs`) takes the end that asked for the rebuild from the
    /// store, and the live event for the same node then comes, so an end is
    /// taken once per node.
    ended_by: Vec<String>,
}

/// The notice card's `Outcome` field once the call `t` has ended: `stopped` names who a `/stop` ended it for,
/// and `verified` how that stop is known.
fn card_outcome(
    t: &theseus_protocol::ToolEnded,
    stopped: &Option<String>,
    verified: &str,
) -> String {
    let ms = t.duration_ms.unwrap_or(0);
    match (t.status.as_str(), stopped) {
        (_, Some(by)) => format!("⏹️ stopped by {by}{verified} · {ms} ms"),
        ("ok", _) => format!("✅ ok · {ms} ms"),
        // Cut at its time limit: what happened, not a failure (issue 37).
        ("error", None) if t.cut_words().is_some() => {
            format!("⏱️ {} · {ms} ms", t.cut_words().unwrap_or_default())
        }
        ("background", _) => "⏳ running in the background".to_string(),
        (other, _) => format!("❌ {other} · {ms} ms"),
    }
}

impl ToolState {
    /// The state a call is in once its end says `status` (`ms` long): the one
    /// mapping the live `tool.ended` and a turn read back from its nodes
    /// (`refold.rs`) both use. `stopped_by` names who a `/stop` ended it for.
    fn ended(
        prior: &ToolState,
        status: &str,
        ms: u64,
        stopped_by: Option<String>,
        cut: Option<String>,
    ) -> ToolState {
        match (status, stopped_by) {
            // Cut at its limit, which the result carries: `error` is only how it settles the call (issue 37).
            ("error", None) if cut.is_some() => ToolState::Cut {
                words: cut.unwrap_or_default(),
                ms,
            },
            (_, Some(by)) => ToolState::Stopped { by },
            // A stop that declined it while it waited said so already
            // (`confirm.resolved`); its not-run result keeps that.
            ("cancelled", None) if matches!(prior, ToolState::Stopped { .. }) => prior.clone(),
            ("background", _) => ToolState::Background,
            // A decline keeps saying who declined. A daemon from before
            // theseus-8az says `denied`.
            ("declined" | "denied", _) => match prior {
                ToolState::Answered {
                    approved: false, ..
                } => prior.clone(),
                _ => ToolState::NotRun,
            },
            _ => ToolState::Done {
                status: status.to_string(),
                ms,
            },
        }
    }
}

impl ToolLine {
    /// The call's end, as `tool.ended` says it: its state, and what an L1 job
    /// wrote to scratch and reached, added to the summary. The one place the
    /// live event and a turn read back from its nodes (`refold.rs`) both take
    /// an end from, so a stopped call, a background one and a declined one are
    /// the same line in either.
    fn end(&mut self, t: &theseus_protocol::ToolEnded) {
        // Once per result node: a node's end is not told twice, whichever of
        // the rebuild and the event reaches it second.
        if !t.node_id.is_empty() {
            if self.ended_by.contains(&t.node_id) {
                return;
            }
            self.ended_by.push(t.node_id.clone());
        }
        let status = t.status.as_str();
        // A `/stop` ended it (theseus-4uw): the stopper, not a failure.
        let stopped = t.stopped_by.clone().filter(|_| status == "cancelled");
        let verified = theseus_protocol::cancel::note(t.verified.as_deref());
        self.summary.extend(
            t.scratch
                .iter()
                .chain(&t.reached)
                .map(|s| format!(" · {s}")),
        );
        self.state = ToolState::ended(
            &self.state,
            status,
            t.duration_ms.unwrap_or(0),
            stopped.map(|by| format!("{by}{verified}")),
            t.cut_words(),
        );
        // Its end will come back in a turn of its own, so the step's message
        // keeps its line from here on.
        self.late |= matches!(self.state, ToolState::Background);
    }

    /// The line of a call the gate has just judged (`gate`): its summary, the
    /// notice setting, what the broker gave it, and where it runs. An AWS
    /// call's line names its operation, region, and account, from its plan
    /// (row 29, C1). A turn read back from its nodes builds the same line
    /// (`refold.rs`).
    fn proposed(
        tool_use_id: &str,
        tool: &str,
        input: &Value,
        gate: &theseus_protocol::GateRecord,
    ) -> Self {
        let decision = gate.decision.as_ref();
        let aws = gate.plan.as_ref().and_then(|pl| pl.aws.as_ref());
        Self {
            tool_use_id: tool_use_id.to_string(),
            tool: tool.to_string(),
            summary: aws.map_or_else(|| summarize(tool, input), aws_summary),
            correlation_id: None,
            state: ToolState::Proposed,
            notice: decision
                .and_then(|d| d.notify.as_ref())
                .map(|n| n.setting.clone()),
            granted: decision.and_then(|d| d.granted.clone()),
            l1: (decision.and_then(|d| d.class.as_deref()) == Some("l1")).then(|| {
                theseus_protocol::sandbox::reach(&theseus_protocol::sandbox::egress_in(
                    &gate.proposal.policy_context,
                ))
            }),
            risk: None,
            late: false,
            ended_by: Vec::new(),
        }
    }
}

#[derive(Debug, Default)]
struct LoopView {
    text: String,
    complete: bool,
    tools: Vec<ToolLine>,
}

#[derive(Debug)]
struct TurnView {
    turn_id: String,
    loops: BTreeMap<u32, LoopView>,
    /// Ended or failed: its text is the reply's post now, and only its tool
    /// messages are still live.
    ended: bool,
    dirty: bool,
    /// The step's message is due (theseus-8wm): a loop ended, a call waits
    /// for an answer or got one, or the turn ended. A call's own states in
    /// between ride along at the next of those, so a long step costs the
    /// place about an edit a loop instead of one for every state it passes
    /// through. A turn whose loops all keep their own message is unaffected.
    step_due: bool,
    /// What it wrote before it called its tools (issue 153), once its reply's
    /// post told it or it was read back from its nodes: its fold shows it.
    planning: Vec<String>,
}

impl TurnView {
    /// Does the turn roll its later loops into the step's message?
    fn rolls(&self) -> bool {
        self.loops
            .keys()
            .next_back()
            .is_some_and(|li| *li > STEP_ROLL)
    }
}

#[derive(Default)]
pub struct Renderer {
    exits: Option<std::sync::Arc<theseus_core::exits::Exits>>,
    turns: VecDeque<TurnView>,
    /// key → the content Discord last received for it.
    emitted: HashMap<String, String>,
    /// key → the "should have asked" menu Discord last received on it.
    menus: HashMap<String, Vec<Asked>>,
    /// tool_use_id → the notice card posted for it (updated when the call
    /// ends) and the call it names.
    notices: HashMap<String, (NoticeCard, Asked)>,
    /// Tool → who tightened it ("should have asked", theseus-sgh), as the
    /// core announced.
    tightened: BTreeMap<String, String>,
    /// A notified call posts its own card (a test's renderer). Off, as the
    /// binding builds every renderer, its tool line alone carries the notice.
    notice_embeds: bool,
    /// The held turns were read back from the session's nodes once, as an
    /// event for a turn this renderer never saw start asked (`refold.rs`).
    rebuilt: bool,
    /// The held turns that are held only because their folds were pressed,
    /// the one read back longest ago first (`refold.rs`, `read_old`).
    read_old: Vec<String>,
}

/// Where else an approval can be answered: the owner's own surfaces, the web
/// UI on (`theseus_core::approval::elsewhere`).
pub const ELSEWHERE: &str = "in the web UI or with `theseus answer`";

impl Renderer {
    /// A place's renderer; `notice_embeds` is the `[discord]` setting.
    pub fn new(notice_embeds: bool) -> Self {
        Self {
            notice_embeds,
            ..Self::default()
        }
    }

    pub(crate) fn with_exits(mut self, exits: std::sync::Arc<theseus_core::exits::Exits>) -> Self {
        self.exits = Some(exits);
        self
    }

    fn masked(&self, text: &str) -> String {
        self.exits
            .as_ref()
            .map_or_else(|| text.to_string(), |exits| exits.text(text).0.into_owned())
    }

    /// True while a turn is running (the place keeps "typing…" alive).
    pub fn busy(&self) -> bool {
        self.turns.back().is_some_and(|t| !t.ended)
    }

    /// The turn running now, if one is (W1: the one a `/stop` stops).
    pub fn running_turn(&self) -> Option<String> {
        self.turns
            .back()
            .filter(|t| !t.ended)
            .map(|t| t.turn_id.clone())
    }

    /// A `/stop` stopped this turn (W1): its text stops streaming where
    /// Discord last saw it, as at a turn's end, and its tool messages still
    /// take their last state.
    pub fn stop(&mut self, turn_id: &str) -> Vec<Op> {
        match self.turn_mut(turn_id) {
            Some(t) if !t.ended => {
                t.ended = true;
                t.dirty = true;
                t.step_due = true;
                self.tick()
            }
            _ => vec![],
        }
    }

    /// Feed one notification for this session; returns what to do right away.
    /// Streamed text and tool lines wait for [`Renderer::tick`].
    pub fn on_notification(&mut self, method: &str, p: &Value) -> Vec<Op> {
        match Event::from_notification(method, p) {
            Ok(Some(e)) => self.on_event(&e),
            _ => vec![],
        }
    }

    /// One event for this session, typed (theseus-0g4).
    #[expect(clippy::too_many_lines, reason = "shape budget: split it")]
    pub fn on_event(&mut self, e: &Event) -> Vec<Op> {
        let turn_id = e.turn_id().unwrap_or("");
        match e {
            Event::TurnStarted(_) => {
                self.turns.push_back(TurnView {
                    turn_id: turn_id.to_string(),
                    loops: BTreeMap::new(),
                    ended: false,
                    dirty: false,
                    step_due: false,
                    planning: Vec::new(),
                });
                self.drop_past_recent();
                vec![Op::Typing]
            }
            // A loop's first text shows at once, not at the next tick
            // (theseus-ck0n): the rest of its stream waits for the tick, as
            // Discord limits a message's edits.
            Event::ModelDelta(d) => {
                let Some(t) = self.turn_mut(turn_id) else {
                    return vec![];
                };
                let lv = t.loops.entry(d.loop_index).or_default();
                let first = lv.text.trim().is_empty();
                lv.text.push_str(&d.text);
                t.dirty = true;
                if first && !lv.text.trim().is_empty() {
                    return self.tick();
                }
                vec![]
            }
            // The loop's whole answer as its stream ends (theseus-ck0n),
            // shown at once: before the settle's frame and the reply's post,
            // whose edit only seals it and adds the footer. Its text is the
            // whole text, so a dropped delta never shows.
            Event::ModelAnswered(d) => self.model_answered(turn_id, d),
            Event::ToolProposed(p) => {
                let mut input = p.input.clone();
                if let Some(exits) = &self.exits {
                    leaving::strings(exits, &mut input);
                }
                let line = ToolLine::proposed(&p.tool_use_id, &p.tool, &input, &p.gate);
                if let Some(t) = self.turn_mut(turn_id) {
                    let li = t.loops.keys().next_back().copied().unwrap_or(0);
                    t.loops.entry(li).or_default().tools.push(line);
                    t.dirty = true;
                }
                vec![]
            }
            Event::ToolStarted(s) => {
                // A job says what the broker actually gave it (theseus-dcy).
                let got = s.granted.as_ref().and_then(Option::as_deref);
                let withheld = s.withheld.as_deref().unwrap_or_default();
                let said = (got.is_some() || !withheld.is_empty()).then(|| {
                    got.into_iter()
                        .chain(withheld.iter().map(String::as_str))
                        .collect::<Vec<_>>()
                        .join("; ")
                });
                let corr = (!s.correlation_id.is_empty()).then(|| s.correlation_id.clone());
                let l1 = (s.class.as_deref() == Some("l1"))
                    .then(|| theseus_protocol::sandbox::reach(s.egress.as_deref().unwrap_or(&[])));
                self.update_tool(turn_id, &s.tool_use_id, |l| {
                    l.state = ToolState::Running;
                    l.l1 = l1.clone().or(l.l1.take());
                    if corr.is_some() {
                        l.correlation_id = corr.clone();
                    }
                    if said.is_some() {
                        l.granted = said.clone();
                    }
                });
                vec![]
            }
            Event::ToolEnded(t) => {
                let status = t.status.as_str();
                let use_id = &t.tool_use_id;
                // A `/stop` ended it (theseus-4uw): the stopper, not a failure.
                let stopped = t.stopped_by.clone().filter(|_| status == "cancelled");
                let verified = theseus_protocol::cancel::note(t.verified.as_deref());
                let (mut ops, key) = (vec![], self.notice_key(use_id));
                if let Some((card, _)) = self.notices.get_mut(use_id) {
                    let outcome = card_outcome(t, &stopped, &verified);
                    if let Some(f) = card.fields.iter_mut().find(|(n, _)| n == "Outcome") {
                        f.1 = outcome;
                    }
                    ops.push(Op::Notice {
                        key,
                        card: card.clone(),
                    });
                }
                self.update_tool(turn_id, use_id, |l| l.end(t));
                // Another profile's answer is shown when its call settles (issue 28), as it
                // happened: after the words and the call's line before it, before the words the
                // turn writes after it. The turn's post (`subagent:<call>:...`, the same keys)
                // comes at its end and finds these messages.
                if let Some(a) = &t.subagent {
                    ops.extend(self.tick());
                    for (key, content) in subagent_parts(a) {
                        ops.push(self.upsert(&key, content, Buttons::Keep));
                    }
                }
                ops
            }
            // A notified call's score (M5 step 24): its tool line gains it,
            // and its notice card, when it posted one.
            Event::JudgeScored(j) => {
                let line = j.line();
                self.update_tool(turn_id, &j.tool_use_id, |l| l.risk = Some(line.clone()));
                let key = self.notice_key(&j.tool_use_id);
                let Some((card, _)) = self.notices.get_mut(&j.tool_use_id) else {
                    return vec![];
                };
                match card.fields.iter_mut().find(|(n, _)| n == "Risk") {
                    Some(f) => f.1 = line,
                    None => card.fields.push(("Risk".into(), line)),
                }
                vec![Op::Notice {
                    key,
                    card: card.clone(),
                }]
            }
            Event::PolicyNotified(_) if !self.notice_embeds => vec![],
            Event::PolicyNotified(n) => {
                let use_id = n.tool_use_id.clone();
                let call = Asked {
                    undo: false,
                    tool: n.tool.clone(),
                    correlation_id: (!n.correlation_id.is_empty())
                        .then(|| n.correlation_id.clone()),
                };
                let mut input = n.input.clone();
                if let Some(exits) = &self.exits {
                    leaving::strings(exits, &mut input);
                }
                let mut card = NoticeCard {
                    title: "🔔 Ran with a notice".into(),
                    color: AMBER,
                    description: format!("`{}` {}", n.tool, summarize(&n.tool, &input)),
                    fields: vec![
                        ("What".into(), clip(&self.masked(&n.summary), 1000)),
                        ("Posture".into(), format!("`{}`", n.notice.setting)),
                        ("Outcome".into(), "⏳ running".into()),
                    ]
                    .into_iter()
                    .chain(
                        n.granted
                            .as_deref()
                            .map(|g| ("Secrets".to_string(), format!("🔑 {g}"))),
                    )
                    .collect(),
                    ask: None,
                };
                self.asked_on(&mut card, &call);
                self.notices.insert(use_id.clone(), (card.clone(), call));
                vec![Op::Notice {
                    key: self.notice_key(&use_id),
                    card,
                }]
            }
            // "Should have asked" (theseus-sgh). A tightening holds for every
            // session, so every place hears of it: each tool message and
            // notice card of that tool says who tightened it and stops
            // offering it; an undo offers it again.
            Event::PolicyTightened(r) | Event::PolicyUntightened(r) => {
                let tool = r.tool.clone();
                if matches!(e, Event::PolicyTightened(_)) {
                    self.tightened.insert(tool.clone(), r.by.clone());
                } else {
                    self.tightened.remove(&tool);
                }
                for t in self.turns.iter_mut() {
                    let shows = t.loops.values().any(|lv| {
                        lv.tools
                            .iter()
                            .any(|l| l.tool == tool && l.notice.is_some())
                    });
                    t.dirty |= shows;
                    t.step_due |= shows;
                }
                let mut cards: Vec<(String, NoticeCard, Asked)> = self
                    .notices
                    .iter()
                    .filter(|(_, (_, call))| call.tool == tool)
                    .map(|(id, (card, call))| (id.clone(), card.clone(), call.clone()))
                    .collect();
                cards.sort_by(|a, b| a.0.cmp(&b.0));
                let mut ops = vec![];
                for (use_id, mut card, call) in cards {
                    self.asked_on(&mut card, &call);
                    self.notices.insert(use_id.clone(), (card.clone(), call));
                    ops.push(Op::Notice {
                        key: self.notice_key(&use_id),
                        card,
                    });
                }
                ops.extend(self.tick());
                ops
            }
            // The card is a post (`card`); here only the tool line waits. It
            // is shown now, not at the next tick, and the stream before it:
            // the card waits for them, so the place reads the text, the call,
            // then its card (theseus-50p).
            Event::ConfirmRequested(req) => {
                if req.budget.is_some() {
                    // No tool line waits: the turn stopped before its call.
                    return self.tick();
                }
                // The newest proposed call of this tool is the one waiting.
                if let Some(t) = self.turns.iter_mut().rev().find(|t| !t.ended) {
                    if let Some(l) = t
                        .loops
                        .values_mut()
                        .rev()
                        .flat_map(|lv| lv.tools.iter_mut().rev())
                        .find(|l| l.tool == req.tool && l.state == ToolState::Proposed)
                    {
                        l.state = ToolState::Waiting;
                        l.correlation_id = Some(req.correlation_id.clone());
                        // Its answer can come in a later turn, so the step's
                        // message keeps its line from here on.
                        l.late = true;
                    }
                    t.dirty = true;
                    // A call waiting for an answer is shown at once, however
                    // deep in the step it is (theseus-8wm).
                    t.step_due = true;
                }
                self.tick()
            }
            // The card's settle is a post (`settled`); here the tool line says
            // who answered.
            Event::ConfirmResolved(r) => {
                let by = r.by.as_deref().unwrap_or("the operator").to_string();
                for t in self.turns.iter_mut() {
                    for lv in t.loops.values_mut() {
                        for l in lv.tools.iter_mut() {
                            if l.correlation_id.as_deref() == Some(r.correlation_id.as_str())
                                && l.state == ToolState::Waiting
                            {
                                // Its execution was cancelled before an
                                // answer: no one declined it, and it never ran
                                // (theseus-w98). A `/stop` declined it while it
                                // waited: stopped, by whom, as the stop's card
                                // says, not a decline (theseus-4uw).
                                l.state = if r.cancelled {
                                    ToolState::NotRun
                                } else if r.stopped {
                                    ToolState::Stopped { by: by.clone() }
                                } else {
                                    ToolState::Answered {
                                        approved: r.approved,
                                        by: by.clone(),
                                    }
                                };
                                t.dirty = true;
                                t.step_due = true;
                            }
                        }
                    }
                }
                vec![]
            }
            Event::LoopEnded(_) => {
                if let Some(t) = self.turn_mut(turn_id) {
                    t.dirty = true;
                    t.step_due = true;
                }
                self.tick()
            }
            // The reply and a failure are posts; the turn's tool messages take
            // their last state here, and its text stops streaming.
            Event::TurnEnded(_) | Event::TurnFailed(_) => {
                let found = self
                    .turns
                    .iter_mut()
                    .rev()
                    .find(|t| t.turn_id == turn_id || (turn_id.is_empty() && !t.ended));
                match found {
                    Some(t) => {
                        t.ended = true;
                        t.dirty = true;
                        t.step_due = true;
                        self.tick()
                    }
                    None => vec![],
                }
            }
            _ => vec![],
        }
    }

    /// Emit the messages whose rendered text or "should have asked" menu
    /// changed since Discord last saw them.
    pub fn tick(&mut self) -> Vec<Op> {
        let mut rendered = Vec::new();
        let menus = !self.notice_embeds;
        for t in self.turns.iter_mut().filter(|t| t.dirty) {
            let due = t.step_due;
            rendered.extend(
                render_turn(t, &self.tightened, menus, self.exits.as_deref())
                    .into_iter()
                    .map(|m| (due, m)),
            );
            t.dirty = false;
            t.step_due = false;
        }
        let mut ops = Vec::new();
        for (due, m) in rendered {
            // The step's message waits for its next due moment (a loop's end,
            // an answer, the turn's end); its first post never waits, so the
            // place sees the step go on (theseus-8wm).
            if m.rolled && !due && self.emitted.contains_key(&m.key) {
                continue;
            }
            let before = self.menus.get(&m.key);
            let buttons = match &m.menu {
                Some(menu) if !menu.is_empty() && before != Some(menu) => {
                    Buttons::ShouldHaveAsked(menu.clone())
                }
                Some(menu) if menu.is_empty() && before.is_some() => Buttons::Clear,
                _ => Buttons::Keep,
            };
            if self.emitted.get(&m.key) == Some(&m.content) && buttons == Buttons::Keep {
                continue;
            }
            match m.menu {
                Some(menu) if !menu.is_empty() => {
                    self.menus.insert(m.key.clone(), menu);
                }
                _ => {
                    self.menus.remove(&m.key);
                }
            }
            ops.push(self.upsert(&m.key, m.content, buttons));
        }
        ops
    }

    /// A notice card's "Make actions like this ask in the future" button, or,
    /// once its tool asks first, a line that says who tightened it.
    fn asked_on(&self, card: &mut NoticeCard, call: &Asked) {
        card.fields.retain(|(name, _)| name != TIGHTENED_FIELD);
        match self.tightened.get(&call.tool) {
            Some(by) => {
                card.ask = Some(Asked {
                    undo: true,
                    ..call.clone()
                });
                card.fields.push((
                    TIGHTENED_FIELD.into(),
                    format!(
                        "🔒 `{}` asks first from now on: tightened by {by}",
                        call.tool
                    ),
                ));
            }
            None => card.ask = Some(call.clone()),
        }
    }

    fn upsert(&mut self, key: &str, content: String, buttons: Buttons) -> Op {
        self.emitted.insert(key.to_string(), content.clone());
        Op::Upsert {
            key: key.to_string(),
            content,
            buttons,
        }
    }

    fn model_answered(&mut self, turn_id: &str, d: &theseus_protocol::ModelDelta) -> Vec<Op> {
        let Some(t) = self.turn_mut(turn_id) else {
            return vec![];
        };
        if t.ended {
            return vec![];
        }
        let lv = t.loops.entry(d.loop_index).or_default();
        if !d.text.trim().is_empty() {
            lv.text.clone_from(&d.text);
        }
        lv.complete = true;
        t.dirty = true;
        self.tick()
    }

    fn turn_mut(&mut self, turn_id: &str) -> Option<&mut TurnView> {
        self.turns.iter_mut().rev().find(|t| t.turn_id == turn_id)
    }

    /// A call's line is in the turn that proposed it. A call approved after
    /// that turn parked runs in a later turn, whose events name the later
    /// turn, and so does a background job's late result: either finds its
    /// line in the turn that holds it, so the line says how the call ended
    /// (a stop's `⏹️` included, theseus-4uw) instead of keeping `👍 approved`.
    fn update_tool(&mut self, turn_id: &str, tool_use_id: &str, f: impl Fn(&mut ToolLine)) {
        let holds = |t: &TurnView| {
            t.loops
                .values()
                .any(|lv| lv.tools.iter().any(|l| l.tool_use_id == tool_use_id))
        };
        let at = match self
            .turns
            .iter()
            .position(|t| t.turn_id == turn_id && holds(t))
        {
            Some(i) => Some(i),
            None => self.turns.iter().rposition(holds),
        };
        let Some(t) = at.map(|i| &mut self.turns[i]) else {
            return;
        };
        for lv in t.loops.values_mut() {
            if let Some(l) = lv.tools.iter_mut().find(|l| l.tool_use_id == tool_use_id) {
                f(l);
                t.dirty = true;
                // The turn is over, so no loop's end is coming to carry this
                // onto the step's message: a late result is due now
                // (theseus-8wm).
                t.step_due |= t.ended;
            }
        }
    }
}

/// The field a notice card gains once its tool asks first.
const TIGHTENED_FIELD: &str = "Asks first now";

// ---------------------------------------------------------------- posts

/// A card's text for the route it takes: `elsewhere` is where else it can be
/// answered ("" for nowhere).
pub fn card(req: &ConfirmRequest, route: &Route, elsewhere: &str) -> CardText {
    // A task's question names the task (DD7), on the card, its note, and its
    // settle, which all carry the line.
    let task = req
        .task
        .as_ref()
        .map(|t| format!("task `{}`: ", t.short))
        .unwrap_or_default();
    if let Some(b) = &req.budget {
        let also = match elsewhere {
            "" => String::new(),
            e => format!(" You can also answer {e}."),
        };
        let asked_for = match route {
            Route::Dm { place, .. } => format!("For {place}. "),
            _ => String::new(),
        };
        // A raise is the answer, and its words say what each button does (build 306).
        if let Some(to) = b.go_on_usd {
            return CardText {
                content: format!(
                    "{BUDGET_ASK}{}\n-# {asked_for}{}",
                    clip(&req.reason, 700),
                    also.trim_start()
                )
                .trim_end_matches("\n-# ")
                .to_string(),
                line: match req.input["call"]["raise"]["above"].as_str() {
                    Some(t) => format!("\"{t}\" may spend up to {}", dollars(to)),
                    None => format!("{task}it may spend up to {}", dollars(to)),
                },
                budget: true,
                more: Vec::new(),
            };
        }
        return CardText {
            content: format!(
                "{BUDGET_ASK}{}\n-# {asked_for}Approve resets its spend to $0 and the waiting \
                 call goes on; the session's lifetime cost ({}) keeps counting. Decline, or send \
                 a new message, and it keeps waiting.{also}",
                clip(&req.reason, 300),
                dollars(b.lifetime_usd)
            ),
            line: format!(
                "{task}spend reset ({} of the {} limit)",
                dollars(b.spent_usd),
                dollars(b.limit_usd)
            ),
            budget: true,
            more: Vec::new(),
        };
    }
    if settings::is_settings(req) {
        return settings::card(req, route, elsewhere);
    }
    if let Some(c) = &req.change {
        return board::change_card(req, c, &task, route, elsewhere);
    }
    if req.tool == theseus_protocol::work::ask::OWNER_ASK {
        return ask::card(req, &task, route, elsewhere);
    }
    match &req.plain {
        Some(p) => approval::card(req, p, route, elsewhere),
        None => approval::classic(req, &task, route, elsewhere),
    }
}

/// The note a place gets when its card goes elsewhere: to an owner's DM, or
/// nowhere on Discord. None when the card is here.
pub fn card_note(route: &Route, line: &str, elsewhere: &str) -> Option<String> {
    match route {
        Route::Here => None,
        Route::Dm { dm, why, .. } => {
            Some(format!("🔐 Approval for {line} was asked in {dm}: {why}."))
        }
        Route::Elsewhere { why } => {
            let answer = match elsewhere {
                "" => ", and no DM with an owner is bound here to answer it".to_string(),
                e => format!(": answer {e}"),
            };
            Some(format!("🔐 {line} waits for approval: {why}{answer}."))
        }
    }
}

/// How a card reads once its question closed: who answered, or what closed it.
pub fn settled(closed: &Closed, line: &str, budget: bool) -> String {
    // An agent's answer says so (theseus-5rvss).
    let by = closed
        .by
        .as_deref()
        .map_or_else(|| "the operator".into(), theseus_protocol::by_words);
    let note = closed.note.as_deref().unwrap_or("");
    match closed.how.as_str() {
        "superseded" if budget => format!(
            "⏭️ **Replaced**: a new message came first, and its call asks again if it still does \
             not fit. {line}"
        ),
        "superseded" => format!("⏭️ **Not run**: a new message replaced this request. {line}"),
        "declined" if budget => format!(
            "❎ **Declined** by {by} · {line}; the session keeps waiting, and a new message asks \
             again"
        ),
        "declined" => format!("❎ **Declined** by {by} · {line}"),
        // An approval that trusted the session again says so (theseus-9bp).
        "approved" if !note.is_empty() => format!("✅ **Approved** by {by}, {note} · {line}"),
        "approved" => format!("✅ **Approved** by {by} · {line}"),
        "answered" | "asked_expired" => ask::settled(closed, line),
        // The task it belongs to works elsewhere now, and its card went with it.
        "moved" => format!("↪️ **Moved**: answer it in {note} · {line}"),
        "withdrawn" => format!("↩️ **Withdrawn**: {note} · {line}"),
        "ended" => format!("⏹️ **Closed**: the session's work ended · {line}"),
        // `/stop` (W1): the question closed, and the conversation goes on.
        "stopped" => format!("⏹️ **Not run**: {by} stopped this session's work · {line}"),
        // Nobody answered by the time the card gave (theseus-830).
        "expired" => {
            format!("⌛ **Expired**: nobody answered within {note}, so it did not run · {line}")
        }
        _ if note.is_empty() => format!("⏹️ **Closed** · {line}"),
        _ => format!("⏹️ **Closed**: {} · {line}", clip(note, 200)),
    }
}

/// The note that went with a card, once the card settled: in the place, it
/// says how, and where the card was.
pub fn settled_note(content: &str, dm: Option<&str>) -> String {
    match dm {
        Some(dm) => format!("🔐 {content} (in {dm})"),
        None => format!("🔐 {content}"),
    }
}

/// A turn that failed, as its notice says it. A run of failures posts one
/// notice, at its first failure when the driver retries with backoff, and
/// one more when it parks (theseus-ljr), so the notice says which: `then`
/// is `backoff` or `park`, and `turns` the failed turns in a row. A post
/// written before theseus-ljr has neither.
pub fn failed(class: &str, error: &str, then: Option<&str>, turns: u64) -> String {
    let head = format!("⚠️ **Turn failed**: {}", clip(error, 600));
    let small = |s: &str| format!("{head}\n-# {class}\n-# {s}");
    match then {
        // Posted by no notice since theseus-36re, but a post written before.
        Some("backoff") if class == "stopping" => {
            small("Not sent as the daemon stopped: its next start retries it.")
        }
        Some("backoff") => small(
            "Retrying with backoff while it lasts. No more notices for it: the reply comes when the provider answers.",
        ),
        Some("park") if turns > 1 => small(&format!(
            "Failed {turns} times in a row, so nothing retries it now: your next message does."
        )),
        Some("park") => small("Nothing retries it now: your next message does."),
        _ => format!("{head}\n-# {class}"),
    }
}

/// This place's tasks (DD7), as `/tasks` lists them: the newest ten, each
/// with its state, what it waits on, its spend of its limit, and its age.
pub fn tasks(tasks: &[theseus_protocol::TaskInfo], now_ms: u64) -> String {
    if tasks.is_empty() {
        return "No tasks here yet. Ask for one: \"start a task that …\".".into();
    }
    let mut lines = vec![format!("**Tasks here** ({})", tasks.len())];
    for t in tasks.iter().take(10) {
        let age = now_ms.saturating_sub(t.created_at_ms) / 1000;
        let age = match age {
            0..=59 => format!("{age} s"),
            60..=3599 => format!("{} min", age / 60),
            3600..=86_399 => format!("{} h", age / 3600),
            _ => format!("{} d", age / 86_400),
        };
        let state = deferred::state_word(t);
        let asks = if t.pending_confirms > 0 {
            " · **needs you**"
        } else {
            ""
        };
        // The pieces it was started from (M5 27).
        let mut pieces = t
            .arrangement
            .as_ref()
            .map_or(String::new(), |a| format!(" · 📎 {}", a.pieces.len()));
        // A check names what it checks (M5 28a).
        if let Some(c) = &t.check {
            pieces.push_str(&format!(" · 🔍 `{}`", c.checked_short));
        }
        lines.push(format!(
            "• **{}** · {state}{asks}{pieces} · {} of {} · {age} · `…{}`",
            clip(t.title.as_deref().unwrap_or("untitled"), 80),
            dollars(t.spent_usd),
            dollars(t.limit_usd),
            t.short,
        ));
    }
    if tasks.len() > 10 {
        lines.push(format!(
            "-# and {} older; `theseus tasks` lists them all",
            tasks.len() - 10
        ));
    }
    lines.push("-# `/cancel <task>` stops one.".into());
    lines.join("\n")
}

/// A task's report (DD7), as one message: the task by its short id and
/// title, how it ended, its last message (clipped to fit), and what it spent.
pub fn report(body: &Value, said: Option<&str>, guests: usize, place: Option<u64>) -> String {
    let short = body["short"].as_str().unwrap_or("?");
    let title = clip(body["title"].as_str().unwrap_or("A task"), 80);
    let reason = body["reason"].as_str().unwrap_or("");
    let (reason, class) = match body["outcome"].as_str() {
        Some("complete" | "cancelled") => (reason, None),
        _ => theseus_core::owner_note::plain_why(reason),
    };
    let class = class.map(|c| format!("{c} · ")).unwrap_or_default();
    let head = match body["outcome"].as_str() {
        Some("complete") => format!("📋 **{title}** is done"),
        Some("cancelled") => format!(
            "⏹️ **{title}** was stopped: {}",
            clip(
                if reason.is_empty() {
                    "cancelled"
                } else {
                    reason
                },
                200
            )
        ),
        _ => format!(
            "⚠️ **{title}** did not finish: {}",
            clip(
                if reason.is_empty() {
                    "its turn failed"
                } else {
                    reason
                },
                400
            )
        ),
    };
    // The task's own post or channel, so a tap opens it.
    let head = match place {
        Some(id) => format!("{head} · <#{id}>"),
        None => head,
    };
    // A check's basis, beside its report (M5 28a).
    let head = match body["check"].as_str() {
        Some(c) => format!("{head}\n-# {}", clip(c, 300)),
        None => head,
    };
    let turns = body["turns"].as_u64().unwrap_or(0);
    let secs = body["elapsed_ms"].as_u64().unwrap_or(0) as f64 / 1000.0;
    let took = if secs < 60.0 {
        format!("{secs:.1} s")
    } else {
        format!("{} min {} s", secs as u64 / 60, secs as u64 % 60)
    };
    let guest = match guests {
        0 => String::new(),
        n => format!(" · {n} guest comment{}", if n == 1 { "" } else { "s" }),
    };
    // A task is a subagent (issue 28): its report's footer names, first, the profile and model that
    // gave it, and says it is a subagent's task report, as a subagent's answer in a chat does. A report
    // staged before the task's model was recorded keeps the footer it had.
    let ran_on = match (
        body["ran_on"]["profile"].as_str(),
        body["ran_on"]["model"].as_str(),
    ) {
        // A setup with no named profile draws no empty one, as a reply's footer does.
        (Some(""), Some(m)) => format!("{m} · subagent task report · "),
        (Some(p), Some(m)) => format!("{p} · {m} · subagent task report · "),
        _ => String::new(),
    };
    let facts = format!(
        "-# {class}{ran_on}{turns} turn{} · {} of {} · {took}{guest} · `…{short}`",
        if turns == 1 { "" } else { "s" },
        dollars(body["spent_usd"].as_f64().unwrap_or(0.0)),
        dollars(body["limit_usd"].as_f64().unwrap_or(0.0)),
    );
    // One message: what it said gets the room the rest leaves.
    let room = DISCORD_LIMIT
        .saturating_sub(head.chars().count() + facts.chars().count() + 8)
        .min(1_700);
    match said {
        Some(s) if !s.trim().is_empty() => format!("{head}\n{}\n{facts}", clip(s.trim(), room)),
        _ => format!("{head}\n{facts}"),
    }
}

/// The line after a restart onto the vault's changed config note (theseus-2fo).
pub fn restarted(at_unix_ms: u64, tables: &[String]) -> String {
    let said = theseus_core::owner_note::note(
        theseus_core::owner_note::Kind::Fyi,
        &format!(
            "Theseus restarted at <t:{}:T> to take your new settings",
            at_unix_ms / 1000
        ),
        "They had changed in your vault since it last started.",
        "",
    );
    theseus_core::owner_note::detailed(&said, &[&format!("changed: {}", tables.join(", "))])
}

/// A glide's post (38b): another session's words, in parts under Discord's
/// limit, the last ending with the line that names the session.
pub fn glide(body: &Value) -> Vec<String> {
    let text = body["text"].as_str().unwrap_or("").trim_end();
    let session = body["session"].as_str().unwrap_or("?");
    split_text(
        &format!("{text}\n-# ↪ posted from Theseus session `{session}`"),
        PART_LIMIT,
    )
}

/// A post created again after an outage longer than Discord keeps a nonce
/// (theseus-q4v): the channel may already hold it, so it says so.
pub const RESENT: &str =
    "-# ↻ Sent again after an outage: if the same message is just above, this is a copy.";

#[cfg(test)]
fn footer(r: &TurnSubmitResult) -> String {
    footer_in(r, false)
}

/// [`footer`], for a reply that may be a task's own (issue 28).
fn footer_in(r: &TurnSubmitResult, task: bool) -> String {
    let mut bits = vec![];
    if !r.profile.is_empty() {
        bits.push(r.profile.clone());
    }
    // A held turn made no model call (theseus-2rvwv).
    let held = r.stop_reason == "held";
    bits.push(["held: no model ran", &r.model][usize::from(!held)].into());
    // Beside the model, the thinking level the request that wrote the reply was sent with (issue
    // 147): `effort high`, `thinking 16,000 tokens`, `no thinking`; nothing for a model with no such
    // setting, and from a daemon before it.
    bits.extend(r.level.clone().filter(|_| !held));
    // A task is a subagent (issue 28): what it says in a channel of its own says so.
    if task {
        bits.push("subagent task reply".into());
    }
    // Why the turn ran on its model, in one phrase (issue 131, build 259): `pinned by you`, `Jev: quick reply`,
    // `held one turn to keep the cache`. A pin's phrase stands where the bare `pinned` stood; every other phrase
    // goes beside the route's bit. A daemon before it sends none, and the footer is the one it was.
    let why = r.route.as_ref().and_then(|t| t.why.clone());
    let pinned = r.route.as_ref().and_then(|t| t.pin_footer());
    // A model the operator named, not Jev's verdict (theseus-h66v4.3).
    bits.extend(pinned.map(|p| why.clone().unwrap_or_else(|| p.into())));
    // Where routing ran it: ⬆️ or ⬇️ on the reply corrects it (theseus-q31l).
    bits.extend(crate::runtime::route::routed(r));
    bits.extend(why.filter(|_| pinned.is_none()));
    // Where Jev filed the session (theseus-xzxqv): `filed: topic › a › b (new)`.
    bits.extend(r.filed.clone());
    bits.push(format!(
        "{} loop{}",
        r.loops,
        if r.loops == 1 { "" } else { "s" }
    ));
    if r.tool_calls > 0 {
        bits.push(format!(
            "{} tool call{}",
            r.tool_calls,
            if r.tool_calls == 1 { "" } else { "s" }
        ));
    }
    // This reply's cost and the conversation's last 24 hours and window (issue 75),
    // or the session's total with this reply's cost (theseus-c0bb).
    bits.extend(r.cost_words());
    bits.push(format!("{:.1} s", r.elapsed_ms as f64 / 1000.0));
    // How fast the model wrote, beside the total (issue 133): `1,900 tok/s · first token 190 ms`; the first token alone
    // when there is no rate (build 260).
    bits.extend(r.speed_words());
    if r.continuation {
        bits.push("continued".into());
    }
    // A reply recall fed (M6 30b).
    if r.recalled > 0 {
        bits.push(format!("🧠 {} recalled", r.recalled));
    }
    if r.awaiting_confirm.is_some() {
        bits.push("waiting for your approval".into());
    } else if !matches!(
        r.stop_reason.as_str(),
        "" | "no_tool_calls" | "end_turn" | "held"
    ) {
        bits.push(format!("stopped: {}", r.stop_reason));
    }
    // What the session carries, and the way off it (theseus-emqbm).
    bits.extend(labels_bit(&r.labels));
    // DEFCON at settle (issue 87): every reply says it, `DEFCON 4` included; a daemon
    // before it sends none, and the footer is the one it was.
    bits.extend(r.defcon.map(|m| m.words()));
    // The turn in the cockpit (theseus-x9swu): a masked link, its brackets
    // keeping Discord from an embed, on this line and no other.
    if let Some(u) = &r.inspect_url {
        bits.push(format!("[inspect](<{u}>)"));
    }
    let lines = r.harness_lines(); // a refusal's fallback, a nudge (theseus-7gir.18, theseus-fh0u)
    let fell: String = lines.iter().map(|l| format!("-# {l}\n")).collect();
    format!("{fell}-# {}", bits.join(" · "))
}

/// The footer's label bit (theseus-emqbm): the labels the session carries now,
/// each with a link that removes that one from that session.
///
/// The owner asked that a message always show the labels it is carrying and
/// give a way off them at any time, "without a big button": the **Remove**
/// button on the message that raises a label is reachable only at the moment
/// it goes up, so the footer carries a link instead. The flag's word is always
/// shown; the link rides beside it, and is left out when the daemon serves no
/// web UI and `[cockpit] public_url` names none, so the label is still said.
///
/// **A session with no labels gets `None`**, so the footer is byte for byte
/// the footer it was: nothing is appended, no separator and no empty bracket.
/// `render::tests::a_session_with_no_labels_has_the_footer_it_always_had`
/// holds that, and the locked DM flow's golden pins it.
fn labels_bit(labels: &[theseus_protocol::LabelLink]) -> Option<String> {
    if labels.is_empty() {
        return None;
    }
    let each: Vec<String> = labels
        .iter()
        .map(|l| match &l.remove_url {
            Some(u) => format!("{} ([remove](<{u}>))", l.flag),
            None => l.flag.clone(),
        })
        .collect();
    Some(format!("labels: {}", each.join(", ")))
}

/// One short line for a tool call: the argument a person would look for.
/// An AWS call's tool line (row 29, C1): `cloudformation:DescribeStacks ·
/// us-west-2 · account 111122223333`, with the resources its input names.
pub fn aws_summary(a: &theseus_protocol::AwsPlan) -> String {
    let mut text = format!(
        "{}:{} · {} · account {}",
        a.service, a.operation, a.region, a.account
    );
    if !a.resources.is_empty() {
        text.push_str(&format!(" · {}", a.resources.join(", ")));
    }
    clip(&text.replace('`', "'").replace('\n', " "), 120)
}

pub fn summarize(tool: &str, input: &Value) -> String {
    theseus_protocol::term::words::argument(tool, input)
}

/// Dollars as the narrative says them: `$100`, `$0.45`, `$0.0045`.
fn dollars(usd: f64) -> String {
    theseus_core::narrative::dollars((usd.max(0.0) * 1e6).round() as u64)
}

pub(crate) fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// `s` in at most `max` characters, cut in its middle: a third of them from
/// its start, the rest from its end, where a card's reason says why
/// (theseus-94a6: a shared place's clause ends a private fetch's reason, after
/// its URL). The start is on the card's line too.
pub(crate) fn clip_middle(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let head = max / 3;
    let mut out: String = s.chars().take(head).collect();
    out.push('…');
    out.extend(s.chars().skip(n - (max - head - 1)));
    out
}

/// Split streamed text into Discord-sized parts. Cuts prefer a newline, then a
/// space, in the second half of the budget; a code fence left open by a cut is
/// closed at the end of the part and reopened (with its language, in at most
/// `MAX_FENCE` bytes) at the start of the next. Stable under appends: text only
/// grows, so earlier cuts stay put. Every part moves the text on by at least a
/// character, so a budget smaller than the next character never stalls it
/// (theseus-s68).
pub fn split_text(text: &str, limit: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut rest = text;
    let mut carry: Option<String> = None;
    // Under test, a split that stops moving panics at once, where it would push
    // empty parts until memory ran out (theseus-dsmp): each turn of the loop
    // moves the text on by at least a byte, or ends it.
    #[cfg(test)]
    let mut turns = 0usize;
    while !rest.is_empty() {
        #[cfg(test)]
        {
            turns += 1;
            assert!(
                turns <= text.len(),
                "split_text stopped moving through its text"
            );
        }
        let prefix = carry.as_ref().map(|f| format!("{f}\n")).unwrap_or_default();
        let budget = limit.saturating_sub(prefix.len() + 4).max(1);
        if rest.len() <= budget {
            parts.push(prefix + rest);
            break;
        }
        let mut cut = floor_boundary(rest, budget);
        if cut == 0 {
            // The budget is smaller than the next character: it goes whole.
            cut = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        let head = &rest[..cut];
        if let Some(i) = head.rfind('\n').filter(|&i| i > budget / 2) {
            cut = i + 1;
        } else if let Some(i) = head.rfind(' ').filter(|&i| i > budget / 2) {
            cut = i + 1;
        }
        let (head, tail) = rest.split_at(cut);
        let mut part = prefix + head;
        carry = open_fence(&part);
        if carry.is_some() {
            if !part.ends_with('\n') {
                part.push('\n');
            }
            part.push_str("```");
        }
        parts.push(part);
        rest = tail;
    }
    parts
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// The longest opening line a split reopens a fence with. Longer ones (the
/// language is text anyone can write) are cut to it, so a fence line as long
/// as the limit cannot eat the next part's budget (theseus-s68).
const MAX_FENCE: usize = 32;

/// The opening line of a code fence left open at the end of `s`, if any, in
/// at most `MAX_FENCE` bytes.
fn open_fence(s: &str) -> Option<String> {
    let mut open: Option<&str> = None;
    for line in s.lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            open = match open {
                Some(_) => None,
                None => Some(t.trim_end()),
            };
        }
    }
    open.map(|f| f[..floor_boundary(f, MAX_FENCE.min(f.len()))].to_string())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_speed;

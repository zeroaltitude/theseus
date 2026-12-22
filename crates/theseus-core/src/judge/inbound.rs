//! The inbound point (M5 step 25a; design §2.4): `classify.v1` (CLASSIFY)
//! and `role.v1` (ROLE_GUESS) about every message a person sends, in
//! shadow. Both read the one `inbound` state, so they ride one request
//! (theseus-judge's batching), and the call's cost is split between their
//! two judgments by question count. Nothing acts on either in M5: routing a
//! message to a task is M7's, and the roles table and role switches are
//! 26c's. `route.v1` (25e) reads the same state, live, in a request of its
//! own beside the batch (theseus-ddbi): one question answers sooner than
//! the batch's seven, and its verdict goes back to the turn over a channel
//! ([`RouteWait`]) the moment it lands, whatever the batch still does. Its
//! call waits for an in-flight permit (`Urgency::Live`, under the client's
//! whole-call limit) instead of being shed. The turn waits for it beside its
//! first compile, never before (`turn::route_step`). The state's input is
//! billed twice, once a request.
//!
//! - **Which turns.** A turn whose input is a person's message (the CLI, the
//!   web UI, a Discord message, a spoken one), once its input node is
//!   written. Never a continuation (a wake's turn, a report's, a task's
//!   first turn, whose brief its parent wrote: none has an input) or a slash
//!   command. Two continuations ask the route pack alone, with the effort and
//!   the work beside it (`Point::Brief`): a task's first turn about its brief
//!   (`JudgeService::at_brief`), and a conversation's wake turn about the
//!   wake's line (`JudgeService::at_wake`, issue 79).
//! - **Off the turn's path.** The turn mints each judgment's id, marks its
//!   trace (a zero-length `judge` span naming the pack, the point, the mode,
//!   and the id its row will carry), spawns the point, and goes on. The
//!   state's build (the session's nodes, its live tasks), its blob, the
//!   reservation, the call, and the record are the spawned task's.
//! - **The roles.** The state carries the spec's twelve seed rows (§3.4,
//!   [`SEED_ROLES`]) and no current role. `role.v1`, their one reader, never
//!   graduated from shadow and is retired; the rows stay because the live
//!   packs share this state byte for byte, and dropping them would change
//!   every request they send.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use serde_json::json;
use theseus_judge::builders::{
    DataNames, InboundInput, PersonaInput, RoleInput, TaskInput, ThreadNow, TurnInput,
};
use theseus_judge::{Ask, DecisionPoint, Judge, Mode, Outcome, Pack, Urgency};
use theseus_kernel::Kernel;

use super::onto::ONTO_PACK;
use super::{of_root, sampled, spend, Built, JudgeService, ScrubWith};
use crate::config::PackMode;
use crate::node::{Body, Node, Origin};
use crate::places::PlaceClass;
use crate::trace::Trace;

/// CLASSIFY (§2.4), at `inbound`: `classify.v6` since issue 101 (part 2: the conversation so far is
/// `here`, this place's own exchanges); `classify.v5` since issue 46, `classify.v4`
/// without the `thread` and `scope` questions, which no turn could ask once
/// threads were narrowed to explicit addresses; v3 added the `offer_task`
/// question (theseus-bh3t.5), which finds work described for later.
/// `classify.v2` to `classify.v4` are retired (`pack::RETIRED`), their
/// judgments still read.
pub const CLASSIFY_PACK: &str = "classify.v6";
/// The classify version [`CLASSIFY_PACK`] replaced (issue 101, part 2; `classify.v4` before it, issue 46). A message judged
/// by it just before the upgrade keeps its answers: [`reads_as_classify`].
pub const CLASSIFY_BEFORE: &str = "classify.v5";

/// Whether a judgment of `pack` is the classify judgment a reader takes a
/// message's answers from: the wired version's, or the one it replaced, for a
/// message judged just before the upgrade. Never a learned version's, as
/// before.
pub fn reads_as_classify(pack: &str) -> bool {
    pack == CLASSIFY_PACK || pack == CLASSIFY_BEFORE
}

/// [`reads_as_classify`] for a judgment: also a learned or drafted version in classify's place that the ladder made
/// act (`judge::reads_as`; bundle 246).
pub fn classify_reads(j: &theseus_judge::Judgment) -> bool {
    super::reads_as(j, CLASSIFY_PACK) || j.pack == CLASSIFY_BEFORE
}
/// The question of `classify.v3` that finds work to offer as a task.
pub const OFFER_QUESTION: &str = "offer_task";
/// ROUTE (25e), at `inbound`, in a request of its own beside the batch:
/// live.
/// The acting route pack: `route.v24` (issue 149: route.v23 with the frontier models, `sonnet` and `opus` on the 5.6
/// models and a rarely picked `astra` on GPT-6.3 Astra; route.v23, issue 132: route.v22 with a third answer to `tools`, `reads`, a reply whose tools
/// only read, `tool_allow`; route.v22, issue 131, part 3: route.v21 with the trivial and quick turns given to
/// `gpt_oss` alone; route.v21, part 2: route.v20 with the reply's shape asked beside the model, `tools` and `history`,
/// `judge::quick`; route.v20, issue 131: route.v19 with `gpt_oss`, Cerebras's gpt-oss-120b,
/// offered for quick replies only; route.v19, issue 120: the stall rule reads the daemon's `next_model_up`, and a design
/// follow-up that asks for a judgement is Opus's; live on the owner's call of 2026-12-13, though it missed line 1 of the
/// rule written before measuring by one case; route.v17, issue 119: route.v16 with no rule by a model's country of origin; route.v16,
/// issue 115: the work in focus; route.v15, issue 101, part 2, the owner's 2026-12-11 10:29: the work of this
/// conversation, `here`, first, and other places, `everywhere`, as background), with route.v14's options, bars
/// and rules. route.v14 (the owner, 2026-12-02 15:43), where Jev chooses
/// the model directly (`effort.v2`, `work.v1` and `split.v1` are asked beside it), live
/// at once with its own rollback rules (the ladder's adoption row, `judge::ladder::adopt`).
/// It is `route.v13` (no default model: cheap models for trivial work, Opus and Fable for
/// the hard work their blocks name, a short reply judged by the work it continues, no
/// `deepseek_flash` option) with the hardest work on Fable before Opus at its utmost
/// effort, and a `parent` that says an unsure answer leans up to Sonnet
/// (`routing::model::unsure_up`). `route.v14` and earlier are retired (`pack::RETIRED`),
/// their judgments still read, and the ladder never runs them again.
pub const ROUTE_PACK: &str = "route.v24";
/// DIRECTIVE (theseus-slvl.5), at `inbound`, batched with `classify.v1` and
/// `role.v1` (no request of its own), live: asked only for the owner's own
/// message in a place only the owner writes in (`Inbound.capture`).
pub const DIRECTIVE_PACK: &str = crate::capture::PACK;
/// SPLIT (theseus-z9mze.5), at `inbound`, batched with `classify` and `role`
/// (no request of its own), in shadow: whether the work a message asks for
/// divides by area. It decides nothing; the static fan-out cue
/// (`turn/route_step/fan_out_cue.rs`) does, and the two are read against each
/// other by the turn their rows share.
pub const SPLIT_PACK: &str = "split.v1";
/// EFFORT (theseus-h66v4.6), at `inbound`: how much thinking the reply needs. One of the three
/// calls the owner named (model, effort, task type), asked in the same batch as the route pack
/// once that pack asks `model` (`JudgeService::route_pack`), and never before. `effort.v2`
/// (the owner, 2026-12-02): low for trivial work, high for ordinary, max for hard.
pub const EFFORT_PACK: &str = "effort.v2";
/// WORK (theseus-h66v4.6), at `inbound`: what kind of task the message asks for. Asked as
/// [`EFFORT_PACK`] is; its label is what the injection tier and the coding hint read.
pub const WORK_PACK: &str = "work.v1";
/// The packs asked beside the route pack once it asks `model`, and waited for by the turn with it:
/// the effort, the task type, and the split (promoted from shadow, its answer the fan-out cue).
/// While `ROUTE_PACK` names a pack that asks no `model`, none of them is asked in the route lane
/// (`split.v1` stays the shadow batch pack it was).
pub const FAMILY: [&str; 3] = [EFFORT_PACK, WORK_PACK, SPLIT_PACK];

/// Whether `pack` is asked in the route lane, whose answers the turn waits for: the route pack, and
/// the family beside it when `family` (the route pack asks `model` and the turn is not pinned).
pub(super) fn in_route_lane(pack: &str, family: bool) -> bool {
    of_root(pack, ROUTE_PACK) || (family && FAMILY.iter().any(|f| of_root(pack, f)))
}

/// Whether a point's asks are the route family's: the effort pack is among them.
/// Whether the point's route pack reads the focus marks (issue 115, `focus::route_reads`).
fn route_reads(packs: &[(Arc<Pack>, String, PackMode)]) -> bool {
    packs
        .iter()
        .any(|(p, _, _)| of_root(&p.name(), ROUTE_PACK) && super::focus::route_reads(p))
}

fn family_of(packs: &[(Arc<Pack>, String, PackMode)]) -> bool {
    packs
        .iter()
        .any(|(p, _, _)| of_root(&p.name(), EFFORT_PACK))
}

/// The packs asked at `inbound`, in the order they are asked.
pub const PACKS: [&str; 5] = [
    CLASSIFY_PACK,
    ROUTE_PACK,
    DIRECTIVE_PACK,
    ONTO_PACK,
    SPLIT_PACK,
];

/// Whether `pack` is `onto.v1` or a learned version standing in its place.
pub(super) fn is_onto(pack: &Pack) -> bool {
    pack.name().starts_with("onto.")
}

/// How many route judgments' `model` probabilities the service keeps for their `route.decided` rows: far
/// more than are ever between a judgment and its row (a turn's wait, a late verdict's next message, a
/// task's checkpoints).
pub const ODDS_KEPT: usize = 512;

/// One `model` answer's probabilities: each option and its number, in the question's order.
pub type Odds = Vec<(String, f64)>;

/// Every option's probability of a route judgment's `model` answer, in the question's order: what Jev
/// answered, whatever the bars did with it.
pub fn model_odds(j: &theseus_judge::Judgment) -> Option<Vec<(String, f64)>> {
    match &j.answer("model")?.answer {
        theseus_judge::Answer::Choice { probabilities, .. } if !probabilities.is_empty() => {
            Some(probabilities.clone())
        }
        _ => None,
    }
}

/// What a turn waits on for `route.v1`'s verdict: `None` when Jev gave none
/// (a failure, a skip, model drift); a dropped sender (nothing sent, the
/// day's limit among it) reads the same, at once.
pub type RouteWait = tokio::sync::oneshot::Receiver<Answered>;

/// A point's asks, begun: the marks its turn's trace takes, and what its
/// answers come back on.
pub struct Early {
    pub marks: Vec<serde_json::Value>,
    pub route: Option<RouteWait>,
    /// Where the owner's words were said, for `directive.v3` asked before
    /// the turn wrote its message (theseus-slvl.5 on thread-route's early
    /// judge): the turn's session and the message's node, sent at `adopt`.
    pub said: Option<tokio::sync::oneshot::Sender<(String, String)>>,
    /// Jev's breaker was open as the asks were begun, read before any of them
    /// went out: what the turn that adopts them reads as its own, where five
    /// failed calls of its own may open the breaker before it looks.
    pub breaker_open: bool,
}

impl Early {
    /// The turn takes the point as its own: the marks go on its trace, it
    /// names the session and node its message was written as (`said`), and
    /// it waits on the route verdict as it would have.
    pub fn adopt(self, trace: &mut Trace, said: Option<(String, String)>) -> Option<RouteWait> {
        for m in self.marks {
            trace.mark("judge", "mark", m);
        }
        if let (Some(tx), Some(at)) = (self.said, said) {
            let _ = tx.send(at);
        }
        self.route
    }
}

/// `route.v1`'s request, come back: its verdict, if any, and when it came
/// (theseus-ddbi: `route.decided`'s `answered_ms`).
#[derive(Debug)]
pub struct Answered {
    pub verdict: Option<crate::routing::Verdict>,
    /// The reply's shape route.v23 answered beside the model (issue 131, `judge::quick`): none where the route
    /// judgment asked neither question or its answers cannot act.
    pub shape: Option<super::quick::Shape>,
    pub at: tokio::time::Instant,
    /// What the call settled at, in micro-dollars (a checkpoint's is charged
    /// to its task).
    pub cost_micros: u64,
}

/// What a point asks: every inbound pack, the route pack alone for a task's brief,
/// or the route pack alone for a running task's checkpoint, which is charged to the
/// task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Point {
    All,
    Brief,
    Checkpoint,
}

/// A checkpoint's settled cost, charged to its task's execution and its
/// parent's by the kernel's carry. It is the judge's day budget's spend too
/// (that record already holds it), so the day ceiling is not told again.
fn charge(kernel: &theseus_kernel::Kernel, execution: &str, micros: u64) {
    if micros == 0 {
        return;
    }
    if let Err(e) = kernel.charge_execution(execution, micros) {
        tracing::warn!(error = %format!("{e:#}"), "judge: a checkpoint's cost was not charged to its execution");
    }
}

/// The spec's twelve seed roles (§3.4), each with its stance and hints in
/// a sentence, as `role.v1`'s options: compiled-in data until step 26c's
/// versioned roles table replaces them.
pub const SEED_ROLES: [(&str, &str); 12] = [
    ("planner", "Goal-directed: tasks and decisions first, a long horizon; asks clarifying questions before acting."),
    ("coder", "Goal-directed: code, tool results, and the repository first; terse; tests as evidence."),
    ("reviewer", "Critical: diffs, prior decisions, and conventions first; never edits; findings with evidence."),
    ("operator", "Cautious, for infrastructure: resources, events, and runbooks first; aware of destructive actions; read tools first."),
    ("researcher", "Exploratory: external sources, topics, and citations first; longer answers; flags uncertainty."),
    ("thought_partner", "Exploratory: people, preferences, and earlier conversations first; asks back; no tools by default."),
    ("expresser", "Creative: persona and voice first; the quality of the prose; few tools."),
    ("triager", "Fast and decisive: events, tasks, and people first; short answers; routes rather than solves."),
    ("secretary", "Goal-directed: calendar, people, and events first; scheduling, briefings, and follow-ups."),
    ("security_analyst", "Sceptical: provenance, trust, and policy first; treats content as evidence, not instruction."),
    ("teacher", "Patient: deep knowledge and resources first; explains the structure; checks understanding."),
    ("archivist", "Curatorial: memory, contradictions, and supersessions first; proposes merges and forgetting."),
];

/// What route.v5's persona and seal questions read (theseus-c1uz): the
/// personas the place may be answered as, the one that answered last, and
/// the thread the message arrives in. Empty (the default) asks neither.
#[derive(Debug, Clone, Default)]
pub struct PersonaCtx {
    pub personas: Vec<PersonaInput>,
    pub speaker: Option<String>,
    pub thread: Option<ThreadHead>,
    /// The names of the categories the session is filed under, for the
    /// `persona` question's state (theseus-jrf4c).
    pub categories: Vec<String>,
}

/// A thread's head for the state: its title and goal, and which persona
/// answered the session's recent turns (turn id, key).
#[derive(Debug, Clone)]
pub struct ThreadHead {
    pub title: String,
    pub goal: String,
    pub answered: Vec<(String, Option<String>)>,
}

/// What the turn hands the point once its input node is written.
#[derive(Clone)]
pub struct Inbound {
    pub session_id: String,
    pub execution_id: String,
    pub turn_id: String,
    /// The input's node, which the state reads back with the session's.
    pub node_id: String,
    /// The input's text: it tells a slash command, and is an offer's brief.
    pub text: String,
    /// Where it came in (`cli`, `web`, `discord_dm`, …) and the place
    /// rule's answer for it, as [`place_kind`] says it.
    pub place_kind: String,
    /// `operator` in a private place; a shared place's person is not named.
    pub author: String,
    /// The live tasks are the kernel's.
    pub kernel: Arc<Kernel>,
    /// `route.v1`'s mode for this turn, as the turn decides it (`[routing]`,
    /// the judge's ladder, a pin): off, shadow, or live.
    pub route: PackMode,
    /// The profile the owner chose for this turn (a pin), for the record.
    pub chosen: Option<String>,
    /// The turn is a task's.
    pub task: bool,
    /// The message is Theseus's own, written by its own pipeline (a turn
    /// whose author is `self:…`): never a person's, so never filed.
    pub own: bool,
    /// route.v5's persona and seal inputs.
    pub persona: PersonaCtx,
    /// The message is the owner's own, in a place only the owner writes in,
    /// and `[standing] capture` is on: `directive.v3` is asked about it.
    pub capture: bool,
    /// The operator's names for open and private matter (`[routing.data]`),
    /// carried to the route pack's `data` question.
    pub data_names: DataNames,
    /// The message's attachments, as the node holds them: `onto.v1` is
    /// shown the pictures (their bytes read from the blobs) and the text
    /// ones' first characters (theseus-p6zgq). Only a turn that has its
    /// node carries them.
    pub attachments: Vec<crate::node::Attachment>,
}

/// The workload class (§2.2) an inbound judgment records. The turn has not
/// run, so its tools and its reply are not known: a task's message is
/// `task`, and any other is `unknown`, written on purpose, so the metrics
/// read a decision and not a gap (theseus-fi5n).
pub fn class(task: bool) -> &'static str {
    if task {
        "task"
    } else {
        "unknown"
    }
}

/// The state's `place_kind`: the surface (the session's place, or, with
/// none, the client that asked) and the place rule's class.
pub fn place_kind(place: Option<&str>, client: &str, class: PlaceClass) -> String {
    let surface = match place {
        Some(p) if p.starts_with("discord:dm:") => "discord_dm",
        Some(p) if p.starts_with("discord:channel:") => "discord_channel",
        Some(p) if p.starts_with("discord:") => "discord",
        Some(_) => "other",
        None if client.starts_with("web#") => "web",
        None => "cli",
    };
    let class = match class {
        PlaceClass::Private => "private",
        PlaceClass::Shared => "shared",
    };
    format!("{surface} ({class})")
}

/// The state's `author`: the operator in a private place (the place rule
/// gives a private place to the owner); a shared place's person goes
/// unnamed, so no name leaves for Jev.
pub fn author_of(class: PlaceClass) -> &'static str {
    match class {
        PlaceClass::Private => "operator",
        PlaceClass::Shared => "a person in a shared place",
    }
}

/// A slash command (`/stop`, `/tasks 2`): its first word is `/` and a
/// name. A path (`/etc/hosts is empty`) is not one, nor is the retired thread
/// address `/t …` (issue 44): with threads gone it is a message like any other,
/// and is judged as one.
pub fn slash_command(text: &str) -> bool {
    let Some(word) = text.split_whitespace().next() else {
        return false;
    };
    let Some(name) = word.strip_prefix('/') else {
        return false;
    };
    !name.is_empty()
        && name != "t"
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl JudgeService {
    /// A person's message, its node written: `classify.v1` and `role.v1`
    /// judge it in shadow, and `route.v1` in the mode the turn gives it, as
    /// one decision point in a task of its own. Each judgment's id is minted
    /// here and marked on the turn's trace. Returns at once, whatever Jev
    /// does, with the channel `route.v1`'s verdict comes back on when it is
    /// asked (in any mode): the turn decides whether to wait for it.
    pub fn at_inbound(&self, trace: &mut Trace, msg: Inbound) -> Option<RouteWait> {
        self.inbound_early(msg)?.adopt(trace, None)
    }

    /// `at_inbound`, begun before its turn has a trace: the same asks, in the
    /// same requests, and the marks the turn will take (theseus-rha2: the
    /// router waits on the thread answer before it knows which session's turn
    /// this is).
    pub fn inbound_early(&self, msg: Inbound) -> Option<Early> {
        self.inbound_early_of(msg, Point::All)
    }

    /// A task's brief, whose first turn has no message of its own: the route pack
    /// (and, once it asks `model`, the effort and the work beside it) alone judges it (no `classify`,
    /// no `role`), so the verdict can pick the task's model (theseus-ypnxt.7, `turn/brief_step.rs`).
    pub fn at_brief(&self, trace: &mut Trace, msg: Inbound) -> Option<RouteWait> {
        self.inbound_early_of(msg, Point::Brief)?.adopt(trace, None)
    }

    /// A conversation's wake turn, which no person's message opened (issue 79, `turn/wake_step.rs`): the route
    /// pack (and the effort and the work beside it) alone judges the wake's line, as it judges a task's brief,
    /// so the turn is routed as a message's is. No `classify`, no split: the line is the harness's, no
    /// person's ask.
    pub fn at_wake(&self, trace: &mut Trace, msg: Inbound) -> Option<RouteWait> {
        self.inbound_early_of(msg, Point::Brief)?.adopt(trace, None)
    }

    /// A running task's checkpoint (theseus-ypnxt.9, `turn/checkpoint_step.rs`):
    /// the route pack (and its family's effort and work) alone judges `msg.text`, the task's recent state, as it
    /// judges a brief. What the call settles at is the task's, charged to its
    /// execution when it lands ([`charge`]); the verdict's cost rides
    /// `Answered`. A message with no node of its own: `msg.node_id` is empty.
    pub fn at_checkpoint(&self, trace: &mut Trace, msg: Inbound) -> Option<RouteWait> {
        self.inbound_early_of(msg, Point::Checkpoint)?
            .adopt(trace, None)
    }

    /// The packs a point asks of this message, each with its id and mode: every root (or the learned
    /// version standing in its place, 25f) the message's place and turn call for, and the route
    /// family beside the route pack once it asks `model`.
    fn inbound_packs(&self, msg: &Inbound, route_only: bool) -> Vec<(Arc<Pack>, String, PackMode)> {
        // The route family is asked with the route pack once it asks `model`; a pinned turn is the
        // operator's choice of model and effort, so Jev is asked neither (and nothing else of the family).
        let family = self.route_pack().is_some() && msg.chosen.is_none();
        // The route lane asks in the mode its turn gave it (`msg.route`, read from the version standing in the
        // route pack's place); every other pack in its own placed version's.
        // A learned or drafted version in a family root's place rides the route no higher than its own rung, so
        // one placed in shadow is asked in shadow (bundle 246, review r1).
        let mode_of = |p: &str, root: &str| match root {
            ROUTE_PACK => msg.route,
            r if family && FAMILY.contains(&r) && p == r => msg.route,
            r if family && FAMILY.contains(&r) => {
                msg.route.min(self.mode_for(p, &msg.session_id).mode)
            }
            _ => self.mode_for(p, &msg.session_id).mode,
        };
        // Each root, or the learned or drafted version standing in its place (25f; the route lane's too since
        // issue 118).
        let beside: &[&str] = match family {
            true => &[EFFORT_PACK, WORK_PACK],
            false => &[],
        };
        PACKS
            .iter()
            .chain(beside)
            // The route lane's three asked only their roots before bundle 246, so they take only a version drafted on
            // the owner's turn; the others take any placed version, as before.
            .map(|root| match *root {
                ROUTE_PACK | EFFORT_PACK | WORK_PACK => {
                    (self.placed_draft(root, &msg.session_id), *root)
                }
                _ => (self.placed(root, &msg.session_id), *root),
            })
            .map(|(p, root)| (mode_of(&p, root), p, root))
            .filter(|(m, _, _)| *m != PackMode::Off)
            .filter(|(_, _, root)| *root != DIRECTIVE_PACK || msg.capture)
            .filter(|(_, _, root)| *root != ONTO_PACK || (!route_only && self.onto_wanted(msg)))
            // A task's message is its parent's brief, never a person's ask to divide.
            .filter(|(_, _, root)| *root != SPLIT_PACK || !msg.task)
            // A task's brief and checkpoint ask the route pack, and the effort and the work beside it:
            // the work label is what gives a turn the Deep tier, the coding hint and the narrow reads,
            // so a task turn that never asked it would get none of the three, where route.v8's
            // `deep_coding` task brief got all three (theseus-h66v4.6 fix pass, F5). The split is not
            // asked: a task's message is its parent's brief (above).
            .filter(|(_, _, root)| {
                !route_only
                    || *root == ROUTE_PACK
                    || (family && matches!(*root, EFFORT_PACK | WORK_PACK))
            })
            .filter_map(|(m, p, root)| Some((self.pack(&p)?, m, root)))
            .filter(|(p, _, root)| sampled(&msg.turn_id, self.cfg.sample_of(root, p.sample)))
            .map(|(p, m, _)| (p, m))
            // The classifications created at run time (issue 118): asked in shadow beside the batch, on its
            // shared state, and recorded; nothing reads their answers. A task's brief or checkpoint asks none.
            .chain(self.created_inbound(msg, route_only))
            .map(|(p, m)| (p, theseus_judge::judge::new_id(), m))
            .collect()
    }

    /// The created classifications asked at `inbound` for this message (issue 118): each in shadow, under the
    /// config's ceiling for its name and its own sample. None for a task's route-only ask, or with the judge off.
    fn created_inbound(&self, msg: &Inbound, route_only: bool) -> Vec<(Arc<Pack>, PackMode)> {
        if route_only || !self.cfg.enabled {
            return Vec::new();
        }
        use theseus_judge::pack::Builder;
        self.created()
            .at(theseus_judge::pack::Point::Inbound)
            .into_iter()
            // The batch's shared input, in any of its slices; one created on the focus's or the families' state is
            // asked beside that ask instead (`created_beside`).
            .filter(|p| {
                matches!(
                    p.builder,
                    Builder::Inbound | Builder::Route | Builder::Effort | Builder::Work
                )
            })
            .filter(|p| self.cfg.mode_of(&p.name(), PackMode::Shadow) != PackMode::Off)
            .filter(|p| sampled(&msg.turn_id, self.cfg.sample_of(&p.name(), p.sample)))
            .map(|p| (p, PackMode::Shadow))
            .collect()
    }

    /// The mode a judgment of `pack` is asked in. route.v1 asks in the mode its turn gave it: shadow
    /// for a pin or `[routing]` in shadow, else the ladder's (live, or canary in a canary's arm); the
    /// others in the ladder's. Each records its arm (26a). The route family rides the route pack's
    /// arm: its answers are the turn's verdict, so it acts when the route pack does (a pack of its
    /// own is not on the ladder).
    fn lane_mode(
        &self,
        pack: &str,
        family: bool,
        mode: PackMode,
        context: &mut serde_json::Value,
    ) -> Mode {
        let lane = in_route_lane(pack, family);
        // The lane rides the version standing in the route pack's place (issue 118).
        // A family root rides it; a version in a family root's place rides its own ladder (bundle 246, review r1).
        let ridden = match lane {
            true if FAMILY.contains(&pack) => {
                self.placed_draft(ROUTE_PACK, context["session"].as_str().unwrap_or_default())
            }
            _ => pack.to_string(),
        };
        let laddered = self.ask_mode(&ridden, context);
        match (lane, mode) {
            (true, PackMode::Live | PackMode::Canary) => laddered,
            (true, _) => Mode::Shadow,
            (false, _) => laddered,
        }
    }

    /// [`Self::lane_mode`], save for a classification created at run time (issue 118): asked in shadow whatever
    /// any row says.
    fn inbound_mode(
        &self,
        pack: &str,
        family: bool,
        mode: PackMode,
        context: &mut serde_json::Value,
    ) -> Mode {
        if self.created().is_created(pack) {
            context["pack_arm"] = json!("all");
            return Mode::Shadow;
        }
        self.lane_mode(pack, family, mode, context)
    }

    fn inbound_early_of(&self, msg: Inbound, point: Point) -> Option<Early> {
        let route_only = point != Point::All;
        if slash_command(&msg.text) {
            return None;
        }
        let packs = self.inbound_packs(&msg, route_only);
        if packs.is_empty() {
            return None;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return None;
        };
        let marks: Vec<serde_json::Value> = packs
            .iter()
            .map(|(pack, id, mode)| {
                json!({"pack": pack.name(), "point": "inbound", "mode": mode.as_str(), "judgment": id})
            })
            .collect();
        let (tx, rx) = match packs.iter().any(|(p, _, _)| of_root(&p.name(), ROUTE_PACK)) {
            true => {
                let (tx, rx) = tokio::sync::oneshot::channel();
                (Some(tx), Some(rx))
            }
            false => (None, None),
        };
        let heard = packs
            .iter()
            .any(|(p, _, _)| p.name().starts_with("directive."))
            .then(|| crate::capture::act::Message {
                session: msg.session_id.clone(),
                node: msg.node_id.clone(),
                text: msg.text.clone(),
                place_kind: msg.place_kind.clone(),
            });
        // Asked before its turn wrote the message (the router's early judge):
        // the turn names where it was said when it adopts the point.
        let (said, said_rx) = match heard.is_some() && msg.node_id.is_empty() {
            true => {
                let (tx, rx) = tokio::sync::oneshot::channel();
                (Some(tx), Some(rx))
            }
            false => (None, None),
        };
        let breaker_open = self.breaker_open();
        rt.spawn(judge_inbound(
            self.me.clone(),
            packs,
            msg,
            tx,
            (heard, said_rx),
            point == Point::Checkpoint,
            point == Point::All,
        ));
        Some(Early {
            marks,
            route: rx,
            said,
            breaker_open,
        })
    }

    /// A verdict that came after its turn's wait: it applies from the
    /// session's next message.
    pub fn set_late(&self, session: &str, v: crate::routing::Verdict) {
        self.late
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(session.to_string(), v);
    }

    /// The session's late verdict, taken.
    pub fn take_late(&self, session: &str) -> Option<crate::routing::Verdict> {
        self.late
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(session)
    }

    /// A turn route.v1 acts on (theseus-ddbi): its wait after the first
    /// compile, and whether the verdict missed it, as
    /// `theseus.route.wait`.
    pub fn record_route_wait(&self, wait: Duration, late: bool) {
        if let Some(t) = self.telemetry.get() {
            t.record_route_wait(wait, late);
        }
    }

    /// The session holds a late verdict (a test's wait for one to land).
    #[cfg(test)]
    pub fn has_late(&self, session: &str) -> bool {
        let late = self.late.lock().unwrap_or_else(|e| e.into_inner());
        late.contains_key(session)
    }

    /// A routed turn of `session` ran on `profile` (route.v1 acting, no pin):
    /// the owner's pin of another profile within [`CHOSEN_MS`] after it
    /// counts on route.v1's ladder (26a). Older turns are dropped as each
    /// lands.
    ///
    /// [`CHOSEN_MS`]: crate::learning::system::CHOSEN_MS
    pub fn set_routed(&self, session: &str, profile: &str) {
        let now = theseus_protocol::now_unix_ms();
        let mut m = self.routed.lock().unwrap_or_else(|e| e.into_inner());
        m.retain(|_, (at, _)| now.saturating_sub(*at) <= crate::learning::system::CHOSEN_MS);
        m.insert(session.to_string(), (now, profile.to_string()));
    }

    /// A turn of `session` its hold pinned (a pin since 2026-12-02), a
    /// message's or a continuation's (`route_base` calls it for every one): no
    /// ladder event, since a hold is the owner's standing choice for the
    /// session and not a word on the message routing placed, and the routed
    /// turn before it is forgotten, so a pin after the hold is no pin after a
    /// routed turn.
    pub fn held(&self, session: &str) {
        let mut m = self.routed.lock().unwrap_or_else(|e| e.into_inner());
        m.remove(session);
    }

    /// A message of `session` the owner pinned to `profile`: after a routed
    /// turn of the session on another profile, within
    /// [`CHOSEN_MS`](crate::learning::system::CHOSEN_MS), it is route.v1's
    /// ladder event (26a: three in a local day roll it back), once per
    /// routed turn. Landed off the turn's path: `land` writes a frame.
    pub fn pinned(&self, session: &str, profile: &str) {
        let now = theseus_protocol::now_unix_ms();
        let after_routed = {
            let mut m = self.routed.lock().unwrap_or_else(|e| e.into_inner());
            match m.get(session) {
                Some((at, ran))
                    if now.saturating_sub(*at) <= crate::learning::system::CHOSEN_MS
                        && ran != profile =>
                {
                    m.remove(session);
                    true
                }
                _ => false,
            }
        };
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if after_routed {
            let me = self.me.clone();
            rt.spawn_blocking(move || {
                if let Some(svc) = me.upgrade() {
                    let day = svc.today();
                    svc.land(
                        ROUTE_PACK,
                        theseus_judge::learn::CanaryEvent::Pinned { day },
                    );
                }
            });
        }
    }

    /// Keeps the route pack's `model` probabilities of `judgments` for their `route.decided` row.
    pub(crate) fn keep_odds(&self, judgments: &[theseus_judge::Judgment]) {
        let mut kept = self.odds.lock().unwrap_or_else(|e| e.into_inner());
        for j in judgments.iter().filter(|j| of_root(&j.pack, ROUTE_PACK)) {
            let Some(odds) = model_odds(j) else { continue };
            kept.push_back((j.id.clone(), odds));
            while kept.len() > ODDS_KEPT {
                kept.pop_front();
            }
        }
    }

    /// The `model` probabilities of route judgment `judgment`, if it is among the newest kept.
    pub fn odds(&self, judgment: &str) -> Option<Vec<(String, f64)>> {
        let kept = self.odds.lock().unwrap_or_else(|e| e.into_inner());
        kept.iter()
            .rev()
            .find(|(id, _)| id == judgment)
            .map(|(_, o)| o.clone())
    }

    /// Whether Jev's breaker is open now: a live verdict would not come, so
    /// the turn does not wait for one.
    pub fn breaker_open(&self) -> bool {
        self.built.get().is_some_and(|b| {
            matches!(
                b.judge.inner().breaker_status(),
                theseus_judge::breaker::Status::Open { .. }
            )
        })
    }

    /// Whether Jev can answer now: its key settled or settling, and its
    /// breaker not open. While it cannot, a session routing moved runs on
    /// its own profile again (theseus-9yyr).
    pub fn reachable(&self) -> bool {
        let key = matches!(
            self.secrets.states().get(&self.cfg.key_secret),
            Some(crate::secrets::SecretState::Ready(_) | crate::secrets::SecretState::Resolving)
        );
        key && !self.breaker_open()
    }

    /// The blocking half before the call: the state's build and blob, one
    /// ask per pack, and the reservation. `None`: nothing to send.
    fn prepare_inbound(
        &self,
        packs: Vec<(Arc<Pack>, String, PackMode)>,
        msg: &Inbound,
        today: &str,
        met: &super::focus::Met,
    ) -> Option<Ready> {
        let mut input = self.inbound_input(msg, met.read.as_ref())?;
        let marked = input.focus.is_some();
        let built = self
            .built()
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the Jev client was not built"))
            .ok()?;
        let scrub = ScrubWith(self.scrubber.clone());
        // onto.v1's fields ride the shared state: the batch's packs read them
        // (one state, one request), `route.v6` never does, and with
        // `request = "own"` only `onto.v1` does (theseus-xzxqv).
        let core = self.core();
        let onto = packs.iter().any(|(p, _, _)| is_onto(p))
            && core
                .as_ref()
                .is_some_and(|c| super::onto::fill(c, msg, &mut input));
        let onto_context = match (&core, onto) {
            (Some(c), true) => super::onto::context(c, &msg.session_id, &input),
            _ => serde_json::Value::Null,
        };
        let own = onto && self.onto_own();
        // The route facts ride only a pack that asks `model` (route.v10's):
        // every other pack's state is the one it always was.
        let carried = super::route_facts::Carried::of(input);
        let (plain, shared) = (&carried.plain, &carried.shared);
        let family = family_of(&packs);
        let mut asks = Vec::with_capacity(packs.len());
        for (pack, id, mode) in packs {
            if is_onto(&pack) && !onto {
                continue;
            }
            let carries = match (is_onto(&pack), of_root(&pack.name(), ROUTE_PACK)) {
                (true, _) => shared,
                (false, true) => carried.for_route(&pack),
                // The effort and the task type read their own slices of the input, which carry
                // no onto fields; the task type no facts, and the effort the previous turn's alone.
                (false, false) if of_root(&pack.name(), EFFORT_PACK) => carried.for_effort(),
                (false, false) if of_root(&pack.name(), WORK_PACK) => plain,
                (false, false) => {
                    if own {
                        plain
                    } else {
                        shared
                    }
                }
            };
            let state = theseus_judge::prepare(&pack, carries, &scrub).ok()?;
            // The packs share the state, so this is one blob, which the sink
            // writes before their rows (theseus-otny).
            let blob = self.stage_blob(state.state.json.as_bytes());
            let baseline = match pack.name().as_str() {
                n if of_root(n, CLASSIFY_PACK) => "conversation",
                n if of_root(n, ROUTE_PACK) => "session_profile",
                _ if is_onto(&pack) => "no_membership",
                _ => "current_role",
            };
            let mut context = json!({
                "session": msg.session_id, "execution": msg.execution_id, "turn": msg.turn_id,
                "node": msg.node_id, "baseline": baseline, "place_kind": msg.place_kind,
                "blob": blob, "on_path_ms": 0, "class": class(msg.task),
            });
            if is_onto(&pack) {
                context["onto"] = onto_context.clone();
            }
            if of_root(&pack.name(), ROUTE_PACK) {
                if msg.persona.personas.len() >= 2 {
                    // The ids the `persona` question offered, so a label of
                    // its answer names what was on offer (theseus-c1uz).
                    context["personas"] = json!(msg
                        .persona
                        .personas
                        .iter()
                        .map(|p| p.id.as_str())
                        .collect::<Vec<_>>());
                }
                context["pinned"] = json!(msg.chosen.is_some());
                // What the route read of the focus answer (issue 115): ids and numbers only.
                if super::focus::route_reads(&pack) {
                    context["focus"] = json!({
                        "read": met.read.as_ref().map(|r| r.focus.as_str()),
                        "sure": met.read.as_ref().is_some_and(|r| r.sure),
                        "marked": marked, "waited_ms": met.waited_ms, "late": met.late,
                    });
                }
                if let Some(c) = &msg.chosen {
                    context["chosen"] = json!(c);
                }
            }
            let jmode = self.inbound_mode(&pack.name(), family, mode, &mut context);
            let pinned = of_root(&pack.name(), ROUTE_PACK) && msg.chosen.is_some();
            let mut ask = Ask::new(pack, &state, jmode, context);
            unasked_when_pinned(&mut ask, pinned);
            ask.id = Some(id);
            asks.push(ask);
        }
        // Two requests, each reserved as it goes out (theseus-ddbi), and a
        // third for onto.v1 when the owner moved it out of the batch.
        let (route, rest): (Vec<&Ask>, Vec<&Ask>) = asks
            .iter()
            .partition(|a| in_route_lane(&a.pack.name(), family));
        let (alone, rest): (Vec<&Ask>, Vec<&Ask>) =
            rest.into_iter().partition(|a| own && is_onto(&a.pack));
        let reserve = |a: Vec<&Ask>| {
            let a: Vec<Ask> = a.into_iter().cloned().collect();
            built.judge.inner().reserve_micros(&a).unwrap_or(0)
        };
        // One class over all three requests, and one summed need: a request
        // is live when ANY ask in it is (`Class::of_asks`), so a shadow ask
        // that shares a request with a live one spends as live and is not
        // stopped at `SHADOW_STOP_PERCENT`. At the wired modes (`WIRED`) that
        // is the non-route `split.v1` (shadow) riding the `rest` request with
        // `classify` and `directive` (live): `plan` batches packs of one
        // state, model and assets, and all three ask on the `inbound` state.
        // Taking a class per request would change nothing here, since `rest`
        // is live either way; only splitting a request's reservation by ask
        // would, and that changes who pays: the owner's call. With the route
        // family on, `split.v1` rides the route lane (live, with route,
        // effort and work) instead.
        let class = spend::Class::of_asks(route.iter().chain(&alone).chain(&rest).copied());
        let need = reserve(route) + reserve(alone) + reserve(rest);
        let beside = self.reserve_beside(today, need, class)?;
        Some(Ready {
            built,
            asks,
            need,
            beside,
        })
    }

    /// The `inbound` input from the session's nodes and its live tasks, with the focus marks of `read` (issue 115)
    /// when it gives any.
    fn inbound_input(
        &self,
        msg: &Inbound,
        read: Option<&super::focus::Read>,
    ) -> Option<InboundInput> {
        let nodes: Vec<Node> = self
            .store
            .session_nodes(&msg.session_id)
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the session's nodes were not read"))
            .ok()?
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        let live_tasks = self.live_tasks(&msg.kernel, &msg.execution_id);
        let mut input = input(&nodes, msg, live_tasks);
        // HERE and EVERYWHERE (issue 101, part 2): the place's own conversation and other places', and
        // the previous message, the last reply and the minutes since from HERE alone.
        let said_at = nodes
            .iter()
            .find(|n| n.id == msg.node_id)
            .map_or_else(theseus_protocol::now_unix_ms, |n| n.created_at_ms);
        let glance = self.glance_of(msg);
        focus(&mut input, glance.as_ref(), said_at);
        // The focus marks (issue 115): from the read and the topics of the very exchanges the state shows.
        if let (Some(r), Some(g), Some(core)) = (read, glance.as_ref(), self.core()) {
            input.focus = core
                .runner
                .ontology
                .snapshot(&self.store)
                .ok()
                .and_then(|o| r.marks(&self.store, &o, g, said_at))
                .map(Box::new);
        }
        // The route facts: the clock is the daemon's, the models are the
        // session's own record (theseus-9f72b).
        let before = nodes
            .iter()
            .position(|n| n.id == msg.node_id)
            .map_or(&nodes[..], |i| &nodes[..i]);
        // What the prefix is (the previous turn's own compile) and whether it is
        // still warm (`JudgeService::warm_ttl`), and the models the acting route
        // pack offers, which alone the switch's price weighs (route.v13).
        let last_model = before.iter().rev().find_map(|n| match &n.body {
            Body::AssistantMessage { model, .. } => Some(model.as_str()),
            _ => None,
        });
        let prefix = super::route_facts::Prefix {
            previous_compile: crate::routing::effort::previous::previous_compile(
                &self.store,
                &msg.session_id,
            ),
            ttl_ms: Some(self.warm_ttl(last_model, msg.task)),
        };
        let candidates = self.route_pack().map_or_else(
            || crate::routing::model::OPTIONS.to_vec(),
            |p| crate::routing::model::offered(&p),
        );
        let mut facts = super::route_facts::facts_with(
            before,
            msg.task,
            theseus_protocol::now_unix_ms(),
            prefix,
            &candidates,
        );
        // How the last turn ran (theseus-8euum): the session's own ledger rows.
        facts.previous_turn =
            crate::routing::effort::previous::previous_turn(&self.store, &msg.session_id)
                .map(|p| Box::new(crate::routing::effort::previous::told(p)));
        input.route = Some(facts);
        Some(input)
    }

    /// HERE and EVERYWHERE for the message's turn, through the turn's own permit: the place and person of
    /// the message's mark, or of the turn's exchange for a message with no node (a checkpoint's), a task's
    /// turn at the task's own place (`Verified::of_turn`). `None` when the place cannot be read, or the read
    /// fails: the state then says HERE was not read, and borrows nothing.
    pub(super) fn glance_of(&self, msg: &Inbound) -> Option<crate::view::select::glance::Glance> {
        use crate::view::select::glance::{glance, At};
        let store = &self.store;
        let marked = match msg.node_id.is_empty() {
            true => None,
            false => crate::exchange::mark(store, &msg.node_id).ok().flatten(),
        };
        let (place, person) = match marked {
            Some(m) => (Some(m.place.clone()), m.person()),
            None => match crate::exchange::exchange(store, &msg.turn_id)
                .ok()
                .flatten()
            {
                Some(e) => (Some(e.place), e.person),
                None => (None, None),
            },
        };
        // The turn's permit and a fork's cut, as the turn's own view reads them (`Fork::permit`): an unread cut
        // reads nothing, so HERE is said unread rather than shown past a fork's point.
        let (gate, sessions, anchor) = match self.core() {
            Some(core) => {
                let v = crate::view_gate::Verified::of_turn(
                    &core.runner,
                    &msg.session_id,
                    place.as_deref(),
                );
                // A task's turn is at the task's own place (`Verified::of_turn`).
                let anchor = Some(v.pov().anchor.clone());
                let (fork, gate) =
                    crate::fork::window::Fork::permit(store, &msg.session_id, &msg.turn_id, v)
                        .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: a fork's cut was not read"))
                        .ok()?;
                (gate, fork.sessions(), anchor)
            }
            None => (
                crate::view::permit::Permit::unscoped(),
                crate::view::select::glance::Sessions::default(),
                place,
            ),
        };
        let anchor = anchor.filter(|p| p != "unknown")?;
        let at = At {
            place: &anchor,
            person: person.as_deref(),
            turn: Some(&msg.turn_id),
            before: None,
            now_ms: theseus_protocol::now_unix_ms(),
            here: theseus_judge::builders::HERE_EXCHANGES,
            everywhere: theseus_judge::builders::EVERYWHERE_LINES,
        };
        glance(store, &gate, &sessions, &at)
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: HERE and EVERYWHERE were not read"))
            .ok()
    }

    /// The session's live tasks, oldest first: each one's id, its brief's
    /// first line, and its state. A task whose brief cannot be read shows
    /// its title.
    fn live_tasks(&self, kernel: &Kernel, execution_id: &str) -> Vec<TaskInput> {
        let tasks = match kernel.tasks(Some(execution_id)) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge: the session's tasks were not read");
                return Vec::new();
            }
        };
        tasks
            .into_iter()
            .filter(|e| !e.state.is_terminal())
            .take(theseus_judge::builders::LIVE_TASKS)
            .map(|e| {
                let brief = self
                    .store
                    .session_nodes(&e.session_id)
                    .ok()
                    .and_then(|ns| ns.into_iter().find_map(|(_, n)| brief_of(&n)))
                    .unwrap_or_default();
                TaskInput {
                    id: crate::task::short(&e.session_id),
                    brief,
                    state: e.state.as_str().into(),
                }
            })
            .collect()
    }
}

/// A task's brief, from its first message: the text after the harness's
/// bracketed preamble.
fn brief_of(n: &Node) -> Option<String> {
    let Body::UserMessage { text, .. } = &n.body else {
        return None;
    };
    let brief = text.split_once("]\n\n").map_or(text.as_str(), |(_, b)| b);
    Some(brief.trim().to_string())
}

/// The input, from the session's nodes, oldest first: the message (its own
/// node), the previous message a person wrote and the last reply before it,
/// and the minutes since the message before it.
pub fn input(nodes: &[Node], msg: &Inbound, live_tasks: Vec<TaskInput>) -> InboundInput {
    let at = nodes.iter().position(|n| n.id == msg.node_id);
    let (before, message) = match at {
        Some(i) => (&nodes[..i], Some(&nodes[i])),
        None => (nodes, None),
    };
    // A task's brief is judged by its own words, not the preamble around it.
    let text = match message.map(|n| (n, &n.body)) {
        Some((n, Body::UserMessage { .. })) if msg.task && crate::task::is_brief(n) => {
            brief_of(n).unwrap_or_default()
        }
        Some((_, Body::UserMessage { text, .. })) => text.clone(),
        _ => msg.text.clone(),
    };
    let previous_human_message = before.iter().rev().find_map(|n| match &n.body {
        Body::UserMessage { text, .. } if n.origin == Origin::Operator => Some(text.clone()),
        _ => None,
    });
    let last_reply = crate::task::last_message(before.iter()).map(|(_, t)| t);
    let minutes_since_last_message = message.and_then(|m| {
        before
            .iter()
            .rev()
            .find(|n| {
                matches!(
                    n.body,
                    Body::UserMessage { .. } | Body::AssistantMessage { .. }
                )
            })
            .map(|p| m.created_at_ms.saturating_sub(p.created_at_ms) / 60_000)
    });
    InboundInput {
        message: text,
        author: msg.author.clone(),
        place_kind: msg.place_kind.clone(),
        previous_human_message,
        last_reply,
        minutes_since_last_message,
        // HERE and EVERYWHERE are `focus`'s, from the view (issue 101, part 2): none here, so a caller that
        // reads only the transcript (onto's history and replay) builds the state it always did.
        here: None,
        everywhere: Vec::new(),
        focus: None,
        live_tasks,
        // No turn offers live threads any more (XD3); the field stays, so an
        // old state still reads.
        live_threads: Vec::new(),
        in_thread: false,
        personas: msg.persona.personas.clone(),
        speaker: msg.persona.speaker.clone(),
        categories: msg.persona.categories.clone(),
        thread_now: msg.persona.thread.as_ref().map(|h| {
            Box::new(ThreadNow {
                title: h.title.clone(),
                goal: h.goal.clone(),
                turns: before
                    .iter()
                    .filter(|n| n.origin == Origin::Operator)
                    .filter_map(|n| match &n.body {
                        Body::UserMessage { text, .. } => Some(TurnInput {
                            said: text.clone(),
                            answered_by: n
                                .turn_id
                                .as_deref()
                                .and_then(|t| h.answered.iter().find(|(id, _)| id == t))
                                .and_then(|(_, k)| k.clone()),
                        }),
                        _ => None,
                    })
                    .collect(),
            })
        }),
        current_role: None,
        data_names: msg.data_names.clone(),
        onto: None,
        route: None,
        roles: SEED_ROLES
            .iter()
            .map(|(id, stance)| RoleInput {
                id: (*id).into(),
                stance: (*stance).into(),
            })
            .collect(),
    }
}

/// Who opened an exchange, as the state names them: the owner as `operator` (as `author` does), anyone else
/// unnamed, as a shared place's person always is.
fn who(person: Option<&str>) -> &'static str {
    match person {
        Some(crate::exchange::OWNER) => "operator",
        Some(_) => "another person",
        None => "no person (a wake, a report or a task)",
    }
}

/// HERE and EVERYWHERE into the input (issue 101, part 2), and `previous_human_message`, `last_reply` and
/// `minutes_since_last_message` from HERE alone: its newest exchange's words, the newest reply it holds,
/// and the minutes from that exchange's end (or start) to `said_at`. With no glance the state says HERE
/// was not read; with no exchange, that the message is the place's first; either way none of the three is
/// borrowed from the session's transcript, whose nodes may be another subject's or weeks old.
pub fn focus(
    input: &mut InboundInput,
    glance: Option<&crate::view::select::glance::Glance>,
    said_at: u64,
) {
    use theseus_judge::builders::{ElsewhereLine, HereInput, HereLine};
    let ago = |ms: u64| said_at.saturating_sub(ms) / 60_000;
    let Some(g) = glance else {
        input.here = Some(Box::new(HereInput {
            lines: Vec::new(),
            unread: true,
        }));
        input.everywhere = Vec::new();
        input.previous_human_message = None;
        input.last_reply = None;
        input.minutes_since_last_message = None;
        return;
    };
    let newest = g.here.last();
    input.previous_human_message = newest.map(|s| s.said.clone()).filter(|w| !w.is_empty());
    input.last_reply = g.here.iter().rev().find_map(|s| s.reply.clone());
    input.minutes_since_last_message = newest.map(|s| ago(s.end_ms.unwrap_or(s.start_ms)));
    input.here = Some(Box::new(HereInput {
        lines: g
            .here
            .iter()
            .map(|s| HereLine {
                minutes_ago: ago(s.start_ms),
                who: who(s.person.as_deref()).into(),
                said: s.said.clone(),
                reply: s.reply.clone(),
            })
            .collect(),
        unread: false,
    }));
    input.everywhere = g
        .everywhere
        .iter()
        .map(|s| ElsewhereLine {
            place: s.place.clone(),
            minutes_ago: ago(s.start_ms),
            who: who(s.person.as_deref()).into(),
            said: s.said.clone(),
            did: s.did.clone(),
        })
        .collect();
}

/// The point's asks, ready to send, and the budget's frame to write beside
/// the call.
struct Ready {
    built: Arc<Built>,
    asks: Vec<Ask>,
    need: theseus_judge::price::Micros,
    beside: super::Beside,
}

/// The operator named the model, and with it the effort, so route.v10 does not
/// ask Jev either (theseus-h66v4, design §1.4 step 1); `persona` still asks.
/// A pinned turn with fewer than two personas asks the route pack nothing, and its
/// judgment is skipped for want of a question. A pack that asks no `model` is
/// untouched.
fn unasked_when_pinned(ask: &mut Ask, pinned: bool) {
    if pinned && super::route_facts::asks_model(&ask.pack) {
        // The reply's shape (route.v23, `judge::quick`) acts on no pinned turn either: it is not asked.
        let shape = [super::quick::TOOLS, super::quick::HISTORY];
        ask.asked.retain(|a| {
            !matches!(a.def.as_str(), "model" | "effort") && !shape.contains(&a.def.as_str())
        });
    }
}

/// The route pack's verdict from its judgment: its `mode` answer, when it
/// was answered by the model the pack pins, and route.v3's `reply_effort`
/// answer beside it, sure when its band reached the question's confirm bar
/// (theseus-qe3v). route.v10 answers `model` and `effort` instead of `mode`
/// and `reply_effort` (theseus-h66v4): the verdict then carries those answers,
/// the pick standing as its `mode` word. A pinned turn (not asked the model or
/// the effort) still has one, when it answered persona: the verdict then
/// carries it alone, with no `mode` word and no `model` (theseus-7l8lr.2).
///
/// The pack's `data` question is not read.
pub fn verdict(j: &theseus_judge::Judgment, turn: &str) -> Option<crate::routing::Verdict> {
    use crate::routing::effort::{EffortAnswer, QUESTION};
    if !j.actionable() {
        return None;
    }
    // Jev's raw option, its confidence, its band, and the `no_match` its own
    // question declared, which the answer record carries from the pack that
    // was asked (theseus-ig13o): what runs under the bar is never a constant
    // in this crate.
    let choice = |q: &str| {
        let a = j.answer(q)?;
        match &a.answer {
            theseus_judge::Answer::Choice {
                choice, confidence, ..
            } => Some((choice.clone(), *confidence, a.band.band, a.no_match.clone())),
            _ => None,
        }
    };
    let sure = |band| band != theseus_judge::band::Band::Escalate;
    let pick = |q: &str| {
        choice(q).map(|(choice, confidence, band, no_match)| {
            Box::new(crate::routing::Pick {
                choice,
                confidence,
                sure: sure(band),
                no_match,
            })
        })
    };
    let model = pick("model");
    let (mode, confidence) = match (choice("mode"), &model) {
        (Some((mode, confidence, ..)), _) => (mode, confidence),
        (None, Some(m)) => (m.choice.clone(), m.confidence),
        // A pinned turn asks no `model` and no `mode`; its persona answer is still its own,
        // and `model::decide` answers `NoVerdict` for a verdict with no model.
        (None, None) => (String::new(), 0.0),
    };
    // route.v10's route pack asks no effort: `effort.v1` answers it in a judgment of its own,
    // laid over by `verdict_of`. route.v8's `reply_effort` is read here, as it always was.
    let effort = match model.is_some() {
        true => None,
        false => choice(QUESTION).map(|(level, confidence, band, no_match)| EffortAnswer {
            level,
            confidence,
            sure: sure(band),
            no_match,
        }),
    };
    Some(crate::routing::Verdict {
        mode,
        confidence,
        effort,
        judgment: j.id.clone(),
        turn: turn.to_string(),
        persona: crate::engage::persona_answer(j).map(Box::new),
        model,
        // The task type and the split are laid over by `verdict_of`, from their own judgments.
        work: None,
        split: None,
    })
}

/// The turn's verdict from its route lane's judgments (theseus-h66v4.6): the route pack's own
/// ([`verdict`]: the model, and the persona), with the effort that `effort.v1`
/// answered, the task type `work.v1` answered and the split `split.v1` answered laid over it. Each
/// is its own judgment with its own state, asked in the same batch; a judgment that did not answer
/// (a failure, a skip, a shadow ask) leaves its field out, and nothing here post-processes an
/// answer. With no route verdict there is none, whatever the others said.
pub fn verdict_of(
    judgments: &[theseus_judge::Judgment],
    turn: &str,
) -> Option<crate::routing::Verdict> {
    let named = |name: &str| {
        judgments
            .iter()
            .find(|j| super::reads_as(j, name))
            .filter(|j| j.actionable())
    };
    let mut v = judgments
        .iter()
        .find(|j| {
            ![EFFORT_PACK, WORK_PACK, SPLIT_PACK]
                .iter()
                .any(|f| of_root(&j.pack, f))
        })
        .and_then(|j| verdict(j, turn))?;
    let sure = |band| band != theseus_judge::band::Band::Escalate;
    let choice = |j: &theseus_judge::Judgment, q: &str| {
        let a = j.answer(q)?;
        match &a.answer {
            theseus_judge::Answer::Choice {
                choice, confidence, ..
            } => Some((choice.clone(), *confidence, a.band.band, a.no_match.clone())),
            _ => None,
        }
    };
    if let Some((level, confidence, band, no_match)) =
        named(EFFORT_PACK).and_then(|j| choice(j, crate::routing::effort::OPEN_QUESTION))
    {
        v.effort = Some(crate::routing::effort::EffortAnswer {
            level,
            confidence,
            sure: sure(band),
            no_match,
        });
    }
    let pick = |pack: &str, q: &str| {
        named(pack)
            .and_then(|j| choice(j, q))
            .map(|(choice, confidence, band, no_match)| {
                Box::new(crate::routing::Pick {
                    choice,
                    confidence,
                    sure: sure(band),
                    no_match,
                })
            })
    };
    v.work = pick(WORK_PACK, "work");
    v.split = pick(SPLIT_PACK, "split");
    Some(v)
}

/// The reply's shape the route judgment answered (issue 131, `judge::quick::shape_of`): the route pack's own
/// judgment, found as [`verdict_of`] finds it.
fn shape_in(judgments: &[theseus_judge::Judgment]) -> Option<super::quick::Shape> {
    judgments
        .iter()
        .find(|j| {
            ![EFFORT_PACK, WORK_PACK, SPLIT_PACK]
                .iter()
                .any(|f| of_root(&j.pack, f))
        })
        .and_then(super::quick::shape_of)
}

/// The message names one of the operator's sensitive names
/// (`[privacy] sensitive_names`, the private names of Jev's state).
pub fn names_hit(names: &DataNames, text: &str) -> bool {
    !names.private.is_empty()
        && !theseus_judge::names::Names::new(&names.private)
            .hits(text)
            .is_empty()
}

/// Whether `classify.v3` found the message to be work for later, at the act
/// bar, in a judgment that acts (a shadow one offers nothing).
pub fn offer_answer(j: &theseus_judge::Judgment) -> bool {
    classify_reads(j)
        && j.actionable()
        && j.mode != theseus_judge::Mode::Shadow
        && j.answer(OFFER_QUESTION).is_some_and(|a| a.band.acts_true())
}

/// The urgency of a request whose asks run in `modes`: live when one acts
/// (canary or live), so it waits for a permit rather than being shed.
fn urgency_of(modes: impl Iterator<Item = PackMode>, total_secs: u64) -> Urgency {
    let mut modes = modes;
    match modes.any(|m| m >= PackMode::Canary) {
        true => Urgency::live(Duration::from_secs(total_secs)),
        false => Urgency::Shadow,
    }
}

/// One request of the point's asks: none when it has none.
async fn lane(built: &Built, asks: Vec<Ask>, urgency: Urgency) -> Vec<theseus_judge::Judgment> {
    if asks.is_empty() {
        return Vec::new();
    }
    built.judge.judge(DecisionPoint { asks, urgency }).await
}

/// An offer is noted for the reply as the batch lands.
async fn hand_answers(
    batch: impl std::future::Future<Output = Vec<theseus_judge::Judgment>>,
    offer: (&Weak<JudgeService>, &str, &str),
) -> Vec<theseus_judge::Judgment> {
    let judgments = batch.await;
    if let (true, Some(svc)) = (judgments.iter().any(offer_answer), offer.0.upgrade()) {
        svc.note_offer(offer.1, offer.2);
    }
    if let Some(svc) = offer.0.upgrade() {
        for j in judgments.iter().filter(|j| j.pack.starts_with("onto.")) {
            svc.onto_landed(j, offer.1, offer.2);
        }
    }
    judgments
}

/// The urgency of `route.v1`'s ask and of the batch beside it.
fn urgencies(packs: &[(Arc<Pack>, String, PackMode)], total: u64) -> (Urgency, Urgency) {
    let family = family_of(packs);
    let of = |route: bool| {
        let modes = packs
            .iter()
            .filter(|(p, _, _)| in_route_lane(&p.name(), family) == route)
            .map(|(_, _, m)| *m);
        urgency_of(modes, total)
    };
    (of(true), of(false))
}

/// A route verdict has gone to its turn: a test waits for it (theseus-1b2zm).
fn route_sent(me: &Weak<JudgeService>) {
    #[cfg(test)]
    if let Some(svc) = me.upgrade() {
        svc.route_answers
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    #[cfg(not(test))]
    let _ = me;
}

/// The shadow ask's gate, and the receiver of the ask the route reads ([`focus_asks`]).
type FocusAsks = (
    Option<tokio::sync::oneshot::Sender<()>>,
    Option<tokio::sync::oneshot::Receiver<Option<super::focus::Read>>>,
);

/// The point's focus.v1 ask (issue 107): in shadow, asked once this point's route lane has answered (the gate
/// returned first); read by a route pack that reads the marks (issue 115), asked FIRST, its read coming back on the
/// receiver returned second, which the route lane waits for at most `FOCUS_WAIT`. Neither for a point that does not
/// ask every inbound pack.
fn focus_asks(
    svc: &JudgeService,
    me: &Weak<JudgeService>,
    msg: &Inbound,
    packs: &[(Arc<Pack>, String, PackMode)],
    all: bool,
) -> FocusAsks {
    match all && msg.chosen.is_none() && route_reads(packs) && svc.focus_feeds_route(msg) {
        true => (None, super::focus::start_first(svc, me, msg)),
        false => (
            all.then(|| super::focus::start(svc, me, msg)).flatten(),
            None,
        ),
    }
}

/// One inbound decision point, in its own task: `route.v1`'s ask in a
/// request of its own, and the other packs' asks batched into one, the two
/// at once (theseus-ddbi). The verdict goes to the turn as its request
/// answers, never after the batch's. The service is held only around the
/// blocking half, never across the calls. A live `route.v1` waits for a
/// permit rather than being shed, under the whole-call limit.
async fn judge_inbound(
    me: Weak<JudgeService>,
    packs: Vec<(Arc<Pack>, String, PackMode)>,
    msg: Inbound,
    route: Option<tokio::sync::oneshot::Sender<Answered>>,
    (heard, said): (
        Option<crate::capture::act::Message>,
        Option<tokio::sync::oneshot::Receiver<(String, String)>>,
    ),
    charged: bool,
    all: bool,
) {
    let today = spend::local_day(theseus_protocol::now_unix_ms());
    let Some(svc) = me.upgrade() else { return };
    let (mut gate, first) = focus_asks(&svc, &me, &msg, &packs, all);
    let own = svc.onto_own();
    let total = svc.cfg.total_secs;
    let (route_urgency, rest_urgency) = urgencies(&packs, total);
    let family = family_of(&packs);
    let (turn, brief) = (msg.turn_id.clone(), msg.text.clone());
    let to_task = charged.then(|| (msg.kernel.clone(), msg.execution_id.clone()));
    let day = today.clone();
    drop(svc);
    let met = super::focus::meet(first).await;
    let Some(svc) = me.upgrade() else { return };
    let ready = tokio::task::spawn_blocking(move || svc.prepare_inbound(packs, &msg, &day, &met))
        .await
        .ok()
        .flatten();
    let Some(Ready {
        built,
        asks,
        need,
        beside,
    }) = ready
    else {
        return;
    };
    // The budget's frame goes beside the call, never before it
    // (theseus-otny).
    let wrote = beside.spawn(&me);
    let t0 = Instant::now();
    let (route_asks, rest_asks): (Vec<Ask>, Vec<Ask>) = asks
        .into_iter()
        .partition(|a| in_route_lane(&a.pack.name(), family));
    let (own_asks, rest_asks): (Vec<Ask>, Vec<Ask>) =
        rest_asks.into_iter().partition(|a| own && is_onto(&a.pack));
    let routed = async {
        if route_asks.is_empty() {
            super::focus::open(&mut gate);
            return Vec::new();
        }
        let point = DecisionPoint {
            asks: route_asks,
            urgency: route_urgency,
        };
        let judgments = built.judge.judge(point).await;
        tracing::debug!(
            ms = t0.elapsed().as_millis() as u64,
            "judge: route.v1 judged"
        );
        let cost_micros: u64 = judgments.iter().filter_map(|j| j.cost_micros).sum();
        if let Some(svc) = me.upgrade() {
            svc.keep_odds(&judgments);
        }
        if let Some((kernel, execution)) = &to_task {
            charge(kernel, execution, cost_micros);
        }
        if let Some(tx) = route {
            let _ = tx.send(Answered {
                verdict: verdict_of(&judgments, &turn),
                shape: shape_in(&judgments),
                at: tokio::time::Instant::now(),
                cost_micros,
            });
            route_sent(&me);
        }
        super::focus::open(&mut gate);
        judgments
    };
    let rest = hand_answers(lane(&built, rest_asks, rest_urgency), (&me, &turn, &brief));
    // onto.v1 in a request of its own: no turn waits on it, and it is
    // reserved and recorded as the batch's judgments are.
    let alone = hand_answers(lane(&built, own_asks, rest_urgency), (&me, &turn, &brief));
    let (mut judgments, rest, alone) = futures_util::future::join3(routed, rest, alone).await;
    judgments.extend(rest);
    judgments.extend(alone);
    tracing::debug!(
        ms = t0.elapsed().as_millis() as u64,
        "judge: the inbound packs judged"
    );
    if let Some(w) = wrote {
        let _ = w.await;
    }
    let Some(svc) = me.upgrade() else { return };
    // The point settles as one: its reservation, what its judgments cost
    // together (a call whose usage is unknown at its reservation), and one
    // call, or one skip, whatever the packs that rode it.
    let (mut called, mut failed, mut unknown) = (false, false, false);
    let mut spent = 0;
    for j in &judgments {
        match &j.outcome {
            Outcome::Answered => called = true,
            Outcome::Failed { usage_unknown, .. } => {
                (called, failed) = (true, true);
                unknown |= *usage_unknown;
            }
            Outcome::Skipped { .. } => {}
        }
        spent += j.cost_micros.unwrap_or(0);
    }
    if unknown {
        spent = need;
    }
    svc.budget.settle(&today, need, spent, called, failed);
    // The owner's words, acted on once the batch has settled (theseus-slvl.5):
    // `directive.v3` rode this request, so no call was added for it.
    capture_after(&svc, (heard, said), &judgments).await;
}

/// How long an early `directive.v3` waits for its turn to write the message.
const SAID_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The owner's words, acted on (theseus-slvl.5): the batch's `directive.v3`
/// judgment, when there is one, goes to the core.
/// Asked early, it waits for the turn to say where the words were written,
/// and a turn that never does (it did not run) captures nothing.
async fn capture_after(
    svc: &JudgeService,
    (heard, said): (
        Option<crate::capture::act::Message>,
        Option<tokio::sync::oneshot::Receiver<(String, String)>>,
    ),
    judgments: &[theseus_judge::Judgment],
) {
    let heard = match (heard, said) {
        (Some(mut m), Some(rx)) => match tokio::time::timeout(SAID_WAIT, rx).await {
            Ok(Ok((session, node))) => {
                (m.session, m.node) = (session, node);
                Some(m)
            }
            _ => None,
        },
        (heard, _) => heard,
    };
    let found = judgments.iter().find(|j| j.pack.starts_with("directive."));
    if let (Some(m), Some(j), Some(core)) = (heard, found, svc.core()) {
        core.capture_directive(&m, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(
        turn: &str,
        place: &str,
        start_ms: u64,
        said: &str,
        reply: Option<&str>,
    ) -> crate::view::select::glance::Seen {
        crate::view::select::glance::Seen {
            turn_id: turn.into(),
            place: place.into(),
            person: Some(crate::exchange::OWNER.into()),
            start_ms,
            end_ms: Some(start_ms + 60_000),
            said: said.into(),
            reply: reply.map(Into::into),
            did: None,
        }
    }

    /// Issue 101, part 2: the three fields come from HERE alone; other places never lend them, and a session's
    /// transcript is never read for them.
    #[test]
    fn focus_takes_the_previous_message_and_the_last_reply_from_here_alone() {
        use crate::view::select::glance::Glance;
        let mut input = InboundInput {
            message: "and the hedge".into(),
            previous_human_message: Some("an old message from the transcript".into()),
            last_reply: Some("a reply from weeks ago".into()),
            minutes_since_last_message: Some(56_000),
            ..InboundInput::default()
        };
        let g = Glance {
            here: vec![
                seen(
                    "t1",
                    "discord:channel:1",
                    1_000_000,
                    "Trim the roses.",
                    Some("Trimmed."),
                ),
                seen(
                    "t2",
                    "discord:channel:1",
                    2_000_000,
                    "Now the lavender.",
                    None,
                ),
            ],
            everywhere: vec![seen(
                "t9",
                "local:/srv/orchard",
                2_500_000,
                "Count the pears.",
                Some("Done."),
            )],
        };
        focus(&mut input, Some(&g), 2_000_000 + 60_000 + 5 * 60_000);
        assert_eq!(
            input.previous_human_message.as_deref(),
            Some("Now the lavender.")
        );
        // The newest exchange is unanswered: the newest reply HERE holds.
        assert_eq!(input.last_reply.as_deref(), Some("Trimmed."));
        assert_eq!(input.minutes_since_last_message, Some(5));
        let here = input.here.as_ref().unwrap();
        assert_eq!(here.lines.len(), 2);
        assert_eq!(here.lines[0].who, "operator");
        assert_eq!(input.everywhere[0].place, "local:/srv/orchard");
        // A place's first message: none of the three, and HERE says so.
        focus(&mut input, Some(&Glance::default()), 3_000_000);
        assert!(input.previous_human_message.is_none() && input.last_reply.is_none());
        assert!(input.minutes_since_last_message.is_none());
        let here = input.here.as_ref().unwrap();
        assert!(here.lines.is_empty() && !here.unread);
        // HERE not read: said so, and nothing borrowed.
        input.previous_human_message = Some("transcript".into());
        focus(&mut input, None, 3_000_000);
        assert!(input.here.as_ref().unwrap().unread);
        assert!(input.previous_human_message.is_none() && input.everywhere.is_empty());
    }

    /// Another person is never named in the state; a wake's exchange says no person opened it.
    #[test]
    fn who_names_the_owner_as_the_operator_and_no_one_else() {
        assert_eq!(who(Some(crate::exchange::OWNER)), "operator");
        assert_eq!(who(Some("Mirela Vantongeren")), "another person");
        assert!(who(None).starts_with("no person"));
    }

    #[test]
    fn a_slash_command_is_a_slash_and_a_name_and_a_path_is_not() {
        for s in ["/stop", " /tasks 2", "/new", "/prompt-review now", "/x_y"] {
            assert!(slash_command(s), "{s}");
        }
        for s in [
            "stop",
            "/etc/hosts is empty",
            "/",
            "/ stop",
            "",
            "please /stop",
            "/t harbour-log remember the north-wall measurement",
        ] {
            assert!(!slash_command(s), "{s}");
        }
    }

    #[test]
    fn a_message_is_a_tasks_or_its_class_is_unknown_on_purpose() {
        assert_eq!(class(true), "task");
        assert_eq!(class(false), "unknown");
    }

    #[test]
    fn the_place_kind_names_the_surface_and_the_class() {
        let k = |p: Option<&str>, c: &str, class| place_kind(p, c, class);
        assert_eq!(k(None, "sock#3", PlaceClass::Private), "cli (private)");
        assert_eq!(k(None, "web#1", PlaceClass::Private), "web (private)");
        assert_eq!(
            k(Some("discord:dm:42"), "Robin", PlaceClass::Private),
            "discord_dm (private)"
        );
        assert_eq!(
            k(Some("discord:channel:7"), "Robin", PlaceClass::Shared),
            "discord_channel (shared)"
        );
        assert_eq!(author_of(PlaceClass::Shared), "a person in a shared place");
    }

    #[test]
    fn the_seed_roles_are_the_specs_twelve_with_distinct_ids() {
        let ids: std::collections::BTreeSet<_> = SEED_ROLES.iter().map(|(id, _)| id).collect();
        assert_eq!(ids.len(), 12);
        assert!(
            !ids.contains(&"other"),
            "a role is never the no-match option's id"
        );
    }
}

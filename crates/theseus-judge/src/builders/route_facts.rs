//! route.v10's state facts (theseus-9f72b, design §1.4 step 3): what the daemon
//! knows and Jev is not asked to work out. The four of them ride the shared
//! `inbound` state beside the message, and a state without them is byte for byte
//! the one before.
//!
//! - **price_period**: `peak` or `off_peak`, read from the clock by the daemon
//!   (`catalog::price_period_at`). Jev is weak at times and arithmetic, so it
//!   never works the hour out.
//! - **restricted_models**: no longer written (issue 46). It said whether a model of
//!   restricted origin might be picked; since no model is kept off a session for its
//!   origin it was always `allowed`, and route.v12 asks nothing about it. The field
//!   stays on [`RouteFacts`], so a stored input and a case file that set it still read.
//! - **last_reply_model**: the model that answered the previous turn.
//! - **task_models**: every model that has written in the task (a checkpoint's).
//! - **current_model**, **switch_cost** and **cheaper_model** (theseus-h66v4.1,
//!   theseus-h66v4.8): the session's warm model, whether a cheaper model is
//!   cheaper *for this message*, and which one that is, all worked out by the
//!   daemon from the resident prefix and the catalog's prices at the hour. They
//!   replace route.v10's `context` question: Jev reads the fact, it never works
//!   the arithmetic out. The name is there because the word alone does not say
//!   what to switch *to*, and the cheapest model is not the right model for
//!   every message: `cheaper_model` names every model cheaper than staying
//!   (theseus-g0phw), cheapest first, and lets the instructions ask whether this
//!   message is work that model should do.
//! - **next_model_up** (issue 120, route.v19 on): the model one class above the one the task ran its loops on
//!   (the newest of `task_models`), worked out here and not by Jev, which misreads such a lookup: a light model
//!   (haiku, deepseek_flash, gpt_oss) steps up to sonnet, sonnet to opus; opus, fable and a model of no class here
//!   step up to none. Written only for a pack that reads it ([`reads_next_model_up`]), so every older version's
//!   state is byte for byte the one before.

use serde::{Deserialize, Serialize};

use serde_json::json;

use super::{Clipper, InboundInput};
use crate::state::StateBuilder;

/// The most models `task_models` names. A task has five option models and
/// whatever the operator pinned; the cut keeps the state's size fixed.
pub const TASK_MODELS: usize = 8;

/// A model id in the state.
const MODEL_CHARS: usize = 48;

/// `cheaper_model`'s longest value: the option ids of every model cheaper than
/// staying, joined by `, `, each with its ` (off-peak)` mark where it has one
/// (theseus-g0phw). 40 holds three names with Flash's mark, `haiku, sonnet,
/// deepseek_flash (off-peak)`; the catalog prices two models under any warm one
/// today, and a longer list is clipped, with the state's cut flag set.
const CHEAPER_CHARS: usize = 40;

/// Whether the model's provider charges its peak or its off-peak price now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PricePeriod {
    Peak,
    OffPeak,
}

impl PricePeriod {
    pub fn as_str(self) -> &'static str {
        match self {
            PricePeriod::Peak => "peak",
            PricePeriod::OffPeak => "off_peak",
        }
    }
}

/// What switching to a cheaper model would cost this message, against staying
/// on the warm one: the resident prefix at the cheapest other model's input
/// price, against the same prefix at the current model's cache-read price
/// (`catalog::switch_cost`). `AboutTheSame` is within 20 percent either way,
/// and where no model is warm (a fresh session has nothing to keep).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchCost {
    CheaperToStay,
    CheaperToSwitch,
    AboutTheSame,
}

impl SwitchCost {
    pub fn as_str(self) -> &'static str {
        match self {
            SwitchCost::CheaperToStay => "cheaper_to_stay",
            SwitchCost::CheaperToSwitch => "cheaper_to_switch",
            SwitchCost::AboutTheSame => "about_the_same",
        }
    }

    /// The word's value, or none for a word outside the set.
    pub fn parse(word: &str) -> Option<Self> {
        [
            SwitchCost::CheaperToStay,
            SwitchCost::CheaperToSwitch,
            SwitchCost::AboutTheSame,
        ]
        .into_iter()
        .find(|s| s.as_str() == word)
    }
}

/// Whether a model of restricted (China or unknown) origin may be picked: read from a stored
/// input or a case file, and written into no state since issue 46.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestrictedModels {
    Allowed,
    /// The default: where the daemon has not read the labels, it fails closed.
    #[default]
    NotAllowed,
}

impl RestrictedModels {
    pub fn as_str(self) -> &'static str {
        match self {
            RestrictedModels::Allowed => "allowed",
            RestrictedModels::NotAllowed => "not_allowed",
        }
    }

    /// `Allowed` only when `allowed`: the fail-closed constructor.
    pub fn allowed_if(allowed: bool) -> Self {
        if allowed {
            RestrictedModels::Allowed
        } else {
            RestrictedModels::NotAllowed
        }
    }
}

/// The facts, as the daemon computes them for one ask.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteFacts {
    pub price_period: PricePeriod,
    pub restricted_models: RestrictedModels,
    /// The model that answered the previous turn; left out when none did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reply_model: Option<Box<str>>,
    /// Every model that has written in this task, oldest first; left out
    /// outside a task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task_models: Vec<String>,
    /// How many tokens the conversation holds, as far as the daemon knows at
    /// the ask (its last request's prompt, else its text): the number the
    /// table's "a long context" and "above 100K" are read against. Left out
    /// where there is none (a job).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub est_tokens: Option<u64>,
    /// The session's warm model: the one that answered last, whose prompt
    /// cache holds the prefix. Left out when none has answered (and for a job).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_model: Option<Box<str>>,
    /// What a switch would cost this message; left out for a job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_cost: Option<SwitchCost>,
    /// Every other model cheaper than staying at this message's cost, cheapest
    /// first and joined by `, `, as the `model` question names each, with
    /// `(off-peak)` where that is the price used (`catalog::switch_cost`;
    /// theseus-h66v4.8, every one and not the cheapest alone: theseus-g0phw). Present only with
    /// `cheaper_to_switch`, so a name in the state always means money saved;
    /// left out otherwise, and for a job.
    ///
    /// `Box<str>` and not `String` on purpose: `Input::Inbound` is the largest
    /// variant of `Input`, and these facts ride inside it. A `String` here (24
    /// bytes) puts the enum 208 bytes past its second-largest variant and
    /// clippy's `large_enum_variant` refuses the build at `-D warnings`; 8
    /// bytes leaves it 192. The next field this struct grows by more than a
    /// pointer has to box `Input::Inbound` (36 call sites) or shrink something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cheaper_model: Option<Box<str>>,
    /// How the session's previous turn ran: the effort it ran at and whether it
    /// failed (it ended in an error). Left out when the session has no earlier
    /// turn the daemon can read, so every state without it is byte for byte the
    /// one before. Boxed, as `Input::Inbound` carries these facts (see above); it
    /// took the room two of the model names gave up by becoming `Box<str>` too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_turn: Option<Box<PreviousTurn>>,
    /// What the session is working on, when the daemon can say it without a model (route.v13, effort.v2;
    /// the routing review's "objective"): the first line of a task's brief, for a later message in that task's
    /// own session. Left out otherwise (the brief's own message carries it, and a thread's goal is read from
    /// the thread), so every state without it is byte for byte the one before. A thin box, as the facts ride
    /// in `Input::Inbound` (see `cheaper_model`): it grows them by a pointer, which leaves `Input` exactly at
    /// clippy's `large_enum_variant` limit; the next field has to box `Input::Inbound` or shrink another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective: Option<Box<Objective>>,
    /// The model one class above the one the task ran its loops on (issue 120): set by
    /// [`RouteFacts::step_up`] for a pack that reads it, and left out otherwise. One byte, so `Input::Inbound`
    /// does not grow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_model_up: Option<StepUp>,
}

/// The `model` question's option one class above a task's own model (issue 120).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepUp {
    Sonnet,
    Opus,
    Fable,
}

impl StepUp {
    pub fn as_str(self) -> &'static str {
        match self {
            StepUp::Sonnet => "sonnet",
            StepUp::Opus => "opus",
            StepUp::Fable => "fable",
        }
    }
}

/// The option one class above `model` (a model id, `deepseek-flash`, `claude-sonnet-5-5`): a light model steps
/// up to sonnet, sonnet to opus. None for opus (build 324: a stalled Opus steps up to nothing; Fable takes what Opus
/// failed at, which Jev reads in the work), for fable, and for a model of no class here (GLM, Gemini,
/// a GPT model; GPT-6.3 Astra, which the router names since issue 149 as `astra`, is a second lab's view beside the
/// top, and a task stalled on it takes no step). gpt-oss-120b, the router's `gpt_oss` (issue 131), is a light one.
pub fn next_model_up(model: &str) -> Option<StepUp> {
    let m = model.to_ascii_lowercase();
    if m.contains("fable") {
        None
    } else if m.contains("opus") {
        // A stall is no sign that Opus failed at the work, and Fable is for that alone (build 324).
        None
    } else if m.contains("sonnet") {
        Some(StepUp::Opus)
    } else if m.contains("haiku") || m.contains("flash") || m.starts_with("gpt-oss") {
        Some(StepUp::Sonnet)
    } else {
        None
    }
}

/// Whether `pack` reads `next_model_up` (issue 120): the route pack from route.v19 on.
pub fn reads_next_model_up(pack: &crate::pack::Pack) -> bool {
    pack.id == "route" && pack.version >= 19
}

impl RouteFacts {
    /// These facts with `next_model_up` set from the task's own model, the newest of `task_models` (none outside
    /// a task).
    pub fn step_up(&mut self) {
        self.next_model_up = self.task_models.last().and_then(|m| next_model_up(m));
    }
}

/// What the session is working on, as the facts carry it ([`RouteFacts::objective`]): one line of text,
/// written as a plain string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Objective(pub String);

/// The previous turn of the session, as the route is told it (theseus-8euum):
/// the level it ran at (`low` to `max`) and whether it failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviousTurn {
    pub effort: String,
    pub failed: bool,
}

/// The keys of the `route` slice's state (`route.v10`, the model) for a plain message in a
/// conversation that has had a reply and is no task: the one list the daemon's state and a replay
/// case's state are both held to (`tests_route_state`). The slice has no live tasks and no current
/// role; the previous human message and the last reply are dynamic and left out. `task_models` and
/// `cheaper_model` are the two conditional keys, each added only where there is one to name.
pub const ROUTE_STATE_KEYS: [&str; 8] = [
    "author",
    "current_model",
    "est_tokens",
    "last_reply_model",
    "message",
    "place_kind",
    "price_period",
    "switch_cost",
];

/// A replay case's input: the message and the facts, as the daemon would send
/// them for a plain message in `place_kind`, and nothing else. A replay builds
/// its state with [`super::inbound`] over this, never beside it, so what Jev is
/// shown in a replay is what the daemon shows it.
pub fn route_input(message: &str, place_kind: &str, facts: RouteFacts) -> InboundInput {
    InboundInput {
        message: message.into(),
        author: "operator".into(),
        place_kind: place_kind.into(),
        route: Some(facts),
        ..InboundInput::default()
    }
}

/// How the session's previous turn ran, in a state that tells it (`effort.v1`'s, by the owner's word of
/// 2026-11-14 13:54: "tell the small model that the last turn failed and what effort it ran at", and
/// those two facts only): `{"effort": "low", "failed": true}`. Left out when the input has none, so a
/// state without a previous turn is byte for byte the one before.
pub(super) fn previous_turn(b: &mut StateBuilder, i: &InboundInput) {
    if let Some(p) = i.route.as_ref().and_then(|f| f.previous_turn.as_deref()) {
        b.scalar(
            "previous_turn",
            json!({"effort": p.effort, "failed": p.failed}),
        );
    }
}

/// `objective`'s longest value in a state: a brief's first line or a thread's goal, cut.
const OBJECTIVE_CHARS: usize = 200;

/// What the session is working on, in a state that tells it (route.v13's and effort.v2's): the facts'
/// `objective` (a task's brief, for a later message in the task's own session), else the goal of the thread the
/// message is in. A short reply such as "yes please" asks for more of that work, and the two packs judge it by
/// it. Left out when there is neither, so a state without one is byte for byte the one before.
pub(super) fn objective(b: &mut StateBuilder, c: &Clipper, i: &InboundInput) {
    let from_facts = i
        .route
        .as_ref()
        .and_then(|f| f.objective.as_deref())
        .map(|o| o.0.as_str());
    let from_thread = i
        .thread_now
        .as_ref()
        .map(|t| super::first_line(&t.goal))
        .filter(|g| !g.trim().is_empty());
    if let Some(o) = from_facts.or(from_thread) {
        b.scalar("objective", c.clip(o, OBJECTIVE_CHARS))
            .cut_if("objective", c.cut());
    }
}

/// The facts in the inbound state, when the input carries them. Every one is
/// a scalar, which the state keeps until everything else is gone, and each is
/// bounded here: three enum words, two model ids and at most [`TASK_MODELS`] more.
pub(super) fn state(b: &mut StateBuilder, c: &Clipper, i: &InboundInput) {
    let Some(f) = &i.route else {
        return;
    };
    b.scalar("price_period", f.price_period.as_str());
    if let Some(n) = f.est_tokens {
        b.scalar("est_tokens", n);
    }
    if let Some(m) = &f.current_model {
        b.scalar("current_model", c.clip(m, MODEL_CHARS))
            .cut_if("current_model", c.cut());
    }
    if let Some(w) = f.switch_cost {
        b.scalar("switch_cost", w.as_str());
    }
    if let Some(m) = &f.cheaper_model {
        b.scalar("cheaper_model", c.clip(m, CHEAPER_CHARS))
            .cut_if("cheaper_model", c.cut());
    }
    if let Some(m) = &f.last_reply_model {
        b.scalar("last_reply_model", c.clip(m, MODEL_CHARS))
            .cut_if("last_reply_model", c.cut());
    }
    if !f.task_models.is_empty() {
        let models: Vec<String> = f
            .task_models
            .iter()
            .take(TASK_MODELS)
            .map(|m| c.clip(m, MODEL_CHARS))
            .collect();
        b.scalar("task_models", json!(models))
            .cut_if("task_models", c.cut());
    }
    if let Some(up) = f.next_model_up {
        b.scalar("next_model_up", up.as_str());
    }
}

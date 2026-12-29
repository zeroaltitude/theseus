//! The owner's acts from his own private conversation: what was his terminal's alone, asked for in his words and done
//! by his own press of a card. Each act is one row of [`ACTS`]; everything they share is here, once.
//!
//! - **The model only raises the card.** A call names one exact item. One that names none is told what there is, and one
//!   that cannot be done is refused with the reason; neither makes a card.
//! - **The card is frozen when it is made** ([`Card`]): its words, and the facts they were drawn from, are kept under
//!   the call's id before it is shown. Where the approved call runs, the facts are read again; if any has moved, nothing
//!   is done and the refusal says so. A reopen's figures are checked once more under the kernel's lock.
//! - **The press is his** ([`crate::rpc::Core::judge_owner_act_card`]): Approve counts only from the owner in person, as
//!   DEFCON's card does (`places::owner_in_person_of`): never an agent's or a job's process, a channel, or a yes in
//!   words ([`BY_PRESS`]). It asks at every posture ([`asks`]).
//! - **Only his own turn may ask** ([`refusal`]): the settings' wall (`config_change::wall`), and no agent's input. Both
//!   are asked again where the approved call runs.
//! - **One way to do it.** An act calls the core function its terminal command calls, which judges the presser again and
//!   writes its row; `by` there says who pressed, on which card, and from where ([`Pressed::by`]).
//!
//! - **Three take his second proof as well** ([`again`], `OwnerAct::code`): what sets work going again (build 307).
//!
//! Registered only on a daemon started from a settings file, and deferred everywhere (the `owner-acts` family).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_kernel::Micros;
use theseus_protocol::ConfirmPreview;
use theseus_tools::{Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::approval::Answerer;
use crate::config_change::wall;
use crate::policy::{Decision, Posture};
use crate::rpc::Core;
use crate::toolrun::TurnCtx;

pub mod again;
pub mod grant;
pub mod reopen;
pub mod settle;

/// What a call answers the model: words and their data, or why nothing was done.
pub type Answer = Result<(String, Value), String>;

/// One of the owner's acts.
pub struct OwnerAct {
    pub tool: &'static str,
    /// Its wire name, as the model and a row's `by` say it.
    pub wire: &'static str,
    /// What it does, for the refusals: "`tool` can ...".
    pub what: &'static str,
    /// His press takes his second proof as well (`owner_proof`): it lets work and spending go on. A code given in that place
    /// earlier covers it.
    pub code: bool,
    pub description: &'static str,
    pub schema: fn() -> Value,
    /// The call in one line, or why its input is not one.
    pub summary: fn(&Value) -> Result<String, String>,
    /// The item as it is now, with nothing changed; or why the act cannot be done.
    pub look: fn(&Core, &Value) -> Result<Card, String>,
    /// The act itself, through the function the terminal's command uses.
    pub act: fn(&Core, &Value, &Pressed) -> Answer,
}

/// Every act.
pub static ACTS: &[OwnerAct] = &[
    grant::END,
    reopen::REOPEN,
    settle::SETTLE,
    again::SELF_RESUME,
    again::SELF_RETRY,
    again::TASK_RESUME,
];

/// The tools' names, for the config's check of `[policy.tools]`.
pub const NAMES: [&str; 6] = [
    grant::TOOL,
    reopen::TOOL,
    settle::TOOL,
    again::RESUME,
    again::RETRY,
    again::TASK,
];

/// The act `tool` names.
pub fn of(tool: &str) -> Option<&'static OwnerAct> {
    ACTS.iter().find(|a| a.tool == tool)
}

/// The mark that has the card `question` of `tool` ask for his second proof; none for an act that takes his press alone.
pub fn mark(tool: &str, question: &str) -> anyhow::Result<Option<theseus_store::NewRecord>> {
    (of(tool).filter(|a| a.code))
        .map(|_| crate::owner_proof::mark(question, false))
        .transpose()
}

/// What a yes from words is told.
pub const BY_PRESS: &str =
    "this is the owner's own act: it takes his own press of Approve on its card, or his own \
     terminal or the web UI: a yes in words does not count";

/// Why the gate asks, at every posture.
const ASKS: &str = "the owner's own act, his own press";

/// Where a call's card is kept in META: this, then the call's id.
pub const CARD_KEY: &str = "owner_act.card.";

/// What a card shows, and the facts it was drawn from: every one that would change what his press means.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub facts: Value,
    pub body: String,
}

/// The owner's press, on an act's card.
pub struct Pressed {
    pub who: Answerer,
    /// The facts of the card he pressed ([`Card::facts`]), for an act that checks them again under its own lock.
    pub facts: Value,
    wire: &'static str,
}

impl Pressed {
    /// Who pressed, on which card, and from where: a row's `by`.
    pub fn by(&self) -> String {
        format!(
            "{} by the card of {} ({})",
            self.who.who(),
            self.wire,
            self.who.via()
        )
    }
}

struct ActTool(&'static OwnerAct);

impl Tool for ActTool {
    fn name(&self) -> &'static str {
        self.0.tool
    }

    fn description(&self) -> &'static str {
        self.0.description
    }

    fn input_schema(&self) -> Value {
        (self.0.schema)()
    }

    fn class(&self) -> ToolClass {
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        Ok(Plan {
            summary: (self.0.summary)(input)?,
            authority: Some(ASKS.into()),
            ..Default::default()
        })
    }
}

/// Registered on a daemon started from a settings file, as the owner's other tools are.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.config_file.is_some() || cfg.config_copy.is_some() {
        for a in ACTS {
            r.register(Arc::new(ActTool(a)));
        }
    }
}

/// The decision for a call of `tool`: for an owner's act, `approve` whatever came before; any other call's, as it was.
pub fn asks(tool: &str, d: Decision, summary: &str) -> Decision {
    if of(tool).is_none() {
        return d;
    }
    Decision {
        posture: Posture::Approve,
        reason: format!("{summary}: {tool} — approve ({ASKS})"),
        notify: None,
        floor: false,
        granted: None,
        outside: d.outside,
        own_text: d.own_text,
    }
}

/// Why this turn may not make this call, or none: always none for any other tool. The settings' wall, an agent's
/// input, then the act's own look: a call that could do nothing makes no card.
pub fn refusal(core: Option<&Core>, tc: &TurnCtx<'_>, tool: &str, input: &Value) -> Option<String> {
    let a = of(tool)?;
    if let Some(why) = wall::refusal(tc) {
        return Some(wall::words(why, a.tool, a.what));
    }
    agents_input(tc, a).or_else(|| match core {
        Some(core) => (a.look)(core, input).err(),
        None => Some(UNREACHABLE.into()),
    })
}

const UNREACHABLE: &str =
    "Refused: Theseus's core is not reachable from this runtime. Nothing changed";

/// The refusal of a turn whose input came through an agent's process, or none.
fn agents_input(tc: &TurnCtx<'_>, a: &OwnerAct) -> Option<String> {
    let kept = tc
        .store
        .get_meta::<String>(&crate::rpc::agent_input_key(tc.session_id))
        .ok()
        .flatten();
    tc.sink.agent.clone().or(kept).map(|agent| {
        format!(
            "{} is the owner's own act, and this message came through a process that is not his own hand ({agent}): \
             it is not offered. The owner asks in his own words, from a DM, his own terminal or the web UI",
            a.tool
        )
    })
}

/// The card kept for the call `call`, if one was.
fn card_of(core: &Core, call: &str) -> Option<Card> {
    core.store
        .get_meta(&format!("{CARD_KEY}{call}"))
        .ok()
        .flatten()
}

/// One card frozen at a time: the push's drawing, `confirm.list`'s and the courier's can each be the first.
static FREEZING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The card of the call `call`: the kept one, else the item as it is now, kept before it is shown. A `post` preview,
/// so no surface cuts it. None when it cannot be kept, so no press acts on a card nobody kept.
pub fn preview(
    core: Option<&Core>,
    tool: &str,
    input: &Value,
    call: &str,
) -> Option<ConfirmPreview> {
    let (core, a) = (core?, of(tool)?);
    let _one = FREEZING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let card = match card_of(core, call) {
        Some(c) => c,
        None => {
            // It moved between the call and its card: a card with no facts, which the run refuses.
            let card = (a.look)(core, input).unwrap_or_else(|why| Card {
                facts: Value::Null,
                body: format!("{why}. Approve does nothing."),
            });
            core.store
                .put_meta(&format!("{CARD_KEY}{call}"), &card)
                .ok()?;
            card
        }
    };
    Some(ConfirmPreview {
        kind: ConfirmPreview::POST.into(),
        body: card.body,
    })
}

/// The card's plain words.
pub fn plain(tool: &str, input: &Value) -> String {
    of(tool)
        .and_then(|a| (a.summary)(input).ok())
        .unwrap_or_else(|| tool.to_string())
}

/// The approved call `call_id`, where it runs: the owner's kept press taken back, the wall asked again over the input
/// since the call, the item read again and held to the card's facts, then the act. `approved` is false unless it ran
/// on an Approve.
pub fn run(
    core: Option<Arc<Core>>,
    tc: &TurnCtx<'_>,
    pressed: Option<Answerer>,
    tool: &str,
    input: &Value,
    (call_id, tool_use_id): (&str, &str),
    approved: bool,
) -> Answer {
    let a = of(tool).ok_or_else(|| format!("{tool} is not an owner's act"))?;
    let not_pressed = || {
        format!(
            "Refused: {} acts only on the owner's own press of Approve on its card, and none was found for this call. \
             Nothing changed; call it again for a fresh card",
            a.wire
        )
    };
    if !approved {
        return Err(not_pressed());
    }
    if let Some(why) = wall::refusal_since(tc, Some(tool_use_id)) {
        return Err(format!("Refused: {}", wall::words(why, a.tool, a.what)));
    }
    if let Some(why) = agents_input(tc, a) {
        return Err(format!("Refused: {why}"));
    }
    // The confirm refused an agent's process; this is the second look, at the act.
    let who = pressed
        .filter(|w| w.agent.is_none())
        .ok_or_else(not_pressed)?;
    let core = core.ok_or(UNREACHABLE)?;
    let card = card_of(&core, call_id).ok_or(
        "Refused: what this call's card showed was not kept, so nothing changed; call it again for a fresh card",
    )?;
    let now = (a.look)(&core, input).map_err(|why| {
        format!(
            "Refused: this changed since the card was made. {why}. Nothing was done on the press"
        )
    })?;
    if now.facts != card.facts {
        return Err(format!(
            "Refused: this changed since the card was made, so nothing was done on the press. As it is now:\n{}\nCall \
             {} again for a fresh card",
            now.body, a.wire
        ));
    }
    let pressed = Pressed {
        who,
        facts: card.facts,
        wire: a.wire,
    };
    (a.act)(&core, input, &pressed)
}

impl Core {
    /// `Err` when `who` may not approve `a`, the card of an owner's act: the owner in person, as DEFCON's
    /// acknowledgement is. The refusal is ledgered and the card keeps waiting; a no is anyone's that the place rule
    /// lets answer at all. A yes in words is refused by `judge_typed_settings` ([`BY_PRESS`]).
    pub(crate) fn judge_owner_act_card(
        &self,
        who: &Answerer,
        a: &theseus_kernel::Action,
        approve: bool,
    ) -> anyhow::Result<()> {
        if !approve || of(&a.tool).is_none() {
            return Ok(());
        }
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "this is the owner's own act",
            "it is done",
        );
        let Err(why) = verdict else {
            return Ok(());
        };
        let r = crate::approval::Refusal {
            who: who.who(),
            via: who.via(),
            why,
        };
        self.refused(crate::rpc::Act::Answer { action: a, approve }, who, &r)?;
        Err(r.into())
    }
}

/// A time in local words, with its date.
pub(crate) fn when(at_ms: u64) -> String {
    let l = crate::wake::local(at_ms);
    format!("{}-{:02}-{:02} {}", l.year, l.month, l.day, l.hm())
}

/// An exact amount: cents, and as many more digits as it has.
pub(crate) fn dollars(m: Micros) -> String {
    let (whole, part) = (m / 1_000_000, format!("{:06}", m % 1_000_000));
    let kept = part.trim_end_matches('0').len().max(2);
    // plain cut: six ASCII digits
    format!("${whole}.{}", &part[..kept])
}

/// The largest amount an act takes, over a billion dollars: up to it dollars and micro-dollars turn into each other
/// exactly, so the card, the books and the row all say one figure.
const MOST: Micros = 1 << 50;

/// Whether `usd` is an amount an act takes: at least a micro-dollar, and no more than [`MOST`].
pub(crate) fn amount_ok(usd: f64) -> bool {
    usd.is_finite() && (1..=MOST).contains(&theseus_kernel::usd_to_micros(usd))
}

/// The most items a call that named none is told of.
const LISTED: usize = 20;

/// What a call that named no item is told: what there is, newest first, and how many more.
pub(crate) fn choose(what: &str, none: &str, lines: &[String]) -> String {
    if lines.is_empty() {
        return none.to_string();
    }
    let mut out = format!("Name one. {what}:");
    for l in lines.iter().take(LISTED) {
        out.push_str(&format!("\n- {l}"));
    }
    if lines.len() > LISTED {
        out.push_str(&format!("\nand {} more", lines.len() - LISTED));
    }
    out
}

/// An item's id as an act takes one.
pub(crate) fn id_ok(field: &str, id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= 120
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b));
    ok.then_some(())
        .ok_or_else(|| format!("invalid input: `{field}` is not an id"))
}

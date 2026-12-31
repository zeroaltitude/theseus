//! `judge.backfill` (issue 125): judging recorded history is something the owner does, each time, by his own press;
//! it was a standing setting (`[judge] backfill_consent`, retired). His words of 2026-12-13: "we can do that any
//! time, but it wouldn't be through a setting -- ... we could make it a tool we could execute".
//!
//! - **Prepared in his own conversation** ([`refusal`]): the settings' wall (`config_change::wall`: a private place,
//!   not a task, the operator's own execution, not another participant's turn), and no agent's input; asked again
//!   where the approved call runs. A shared place is never offered it.
//! - **The card says what goes to the judge** ([`preview`]): which classification, from which day to the card's own
//!   moment, how many recorded turns from how many sessions, how much text in all, and the estimated cost against
//!   `[judge] replay_limit_usd`, with what is skipped. It is made once and kept under the call's id ([`CARD_KEY`]),
//!   with the keys of exactly the events it counted, so what the owner reads cannot move under him.
//! - **The press is his** ([`crate::rpc::Core::judge_history_card`]): Approve counts only from the owner in person
//!   (his DM, his own terminal or the web UI; never an agent's process or a channel), and a yes in words is refused
//!   ([`BY_PRESS`]). The call asks at every posture ([`asks`]).
//! - **Exactly what the card listed, once** ([`run`]): the kept keys and no other event, none after the card's
//!   moment, and a call whose card already ran never runs again ([`RAN_KEY`]). The run is the backfill's own
//!   (`Core::backfill_run`, on a low thread), acting on nothing, inside the replay limit; its `judge.backfill` row records
//!   the call it ran on and who pressed.
//!
//! `theseus judge backfill` and `theseus judge replay --onto` take the same press, from his own terminal
//! (`Core::history_press`). Registered only on a daemon started from a settings file, and deferred everywhere (the
//! `owner-runs` family): it adds nothing to a first request.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::Action;
use theseus_protocol::ConfirmPreview;
use theseus_tools::{Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use super::backfill::{backfillable, day_start, Pressed};
use crate::approval::Answerer;
use crate::policy::{Decision, Posture};
use crate::toolrun::TurnCtx;

/// The tool's name; the model calls it `judge_backfill`.
pub const TOOL: &str = "judge.backfill";
/// Its wire name.
pub const WIRE: &str = "judge_backfill";
/// The names it adds, for the config's check of `[policy.tools]`.
pub const NAMES: [&str; 1] = [TOOL];

/// What a yes from words is told: the run is the owner's own press.
pub const BY_PRESS: &str =
    "judging recorded history is the owner's own press of Approve on its card, or from his own terminal or the \
     web UI: a yes in words does not count";

/// What it does, for the wall's words.
const WHAT: &str = "judge recorded history";

/// Why the approved call does not act: no press of the owner's was kept for it.
pub const NOT_PRESSED: &str =
    "Refused: judge_backfill runs only on the owner's own press of Approve on its card, and \
     none was found for this call. Nothing was sent; call judge_backfill again for a fresh card";

/// Why the approved call does not act: its card was not kept, so what the owner saw is not known.
pub const NO_CARD: &str =
    "Refused: what this call's card showed was not kept, so nothing was sent; call \
     judge_backfill again for a fresh card";

/// Why a second press of one card sends nothing.
pub const RAN_ONCE: &str =
    "Refused: this card's run has already started once; nothing more was sent. Call judge_backfill again for a \
     fresh card";

/// Where a call's card is kept in META: this, then the call's id.
pub const CARD_KEY: &str = "judge.backfill_card.";
/// Where a call's run is marked as started in META: this, then the call's id.
pub const RAN_KEY: &str = "judge.backfill_ran.";

/// Why the gate asks, at every posture.
const ASKS: &str = "a run that sends recorded history to Jev, the owner's own press";

/// A card as it was first drawn: what it counted and its words. Kept in the store, so a restart between the card
/// and the press leaves the press acting on exactly this.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub pack: String,
    pub since_ms: u64,
    pub until_ms: u64,
    pub keys: Vec<String>,
    pub body: String,
}

/// The card kept for the call `call`, if one was.
pub fn card_of(store: &crate::store::Store, call: &str) -> Option<Card> {
    store.get_meta(&format!("{CARD_KEY}{call}")).ok().flatten()
}

/// One card frozen, or one run marked, at a time in the daemon.
static ONCE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The call `call`'s card, frozen once: the kept card if there is one, else `make`'s, kept, then returned. None
/// when it cannot be kept.
pub fn freeze(
    store: &crate::store::Store,
    call: &str,
    make: impl FnOnce() -> Card,
) -> Option<Card> {
    let _one = ONCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(c) = card_of(store, call) {
        return Some(c);
    }
    let card = make();
    store.put_meta(&format!("{CARD_KEY}{call}"), &card).ok()?;
    Some(card)
}

/// Mark the call `call`'s run as started: true the first time only (and false when the mark cannot be kept, so a
/// run never starts without it).
pub fn first_run(store: &crate::store::Store, call: &str) -> bool {
    let _one = ONCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let key = format!("{RAN_KEY}{call}");
    match store.get_meta::<u64>(&key) {
        Ok(None) => store
            .put_meta(&key, &theseus_protocol::now_unix_ms())
            .is_ok(),
        _ => false,
    }
}

/// Registered on a daemon started from a settings file, as the owner's other tools are.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.config_file.is_some() || cfg.config_copy.is_some() {
        r.register(Arc::new(Backfill));
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    classification: String,
    since: String,
}

fn parse(input: &Value) -> Result<Input, String> {
    let i: Input =
        serde_json::from_value(input.clone()).map_err(|e| format!("invalid input: {e}"))?;
    let ok = !i.classification.is_empty()
        && i.classification.len() <= 60
        && i.classification
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-');
    if !ok {
        return Err(
            "invalid input: `classification` is a pack's name, such as loop.v1 or loop (look_classifications lists them)"
                .into(),
        );
    }
    day_start(&i.since).map_err(|e| format!("invalid input: {e}"))?;
    Ok(i)
}

/// `judge.backfill`, the toollet: its schema and its plan. The harness runs it ([`run`]).
pub struct Backfill;

impl Tool for Backfill {
    fn name(&self) -> &'static str {
        TOOL
    }

    fn description(&self) -> &'static str {
        "Judge the owner's recorded history with one of Jev's classifications since a day, acting on nothing, so its first \
         holdout exists: in his own private conversation, on his own press. He gets a card that says what goes to \
         the judge (how many recorded turns from how many sessions, how much text) and the estimated cost; his \
         press of Approve runs exactly that, once, and Decline sends nothing. Nothing acts on the answers. Not in \
         a task or a shared place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "classification": {"type": "string", "description": "The classification's pack, such as loop.v1 (or loop, the wired version)."},
                "since": {"type": "string", "description": "The first local day of the history to judge, such as 2026-10-01."}
            },
            "required": ["classification", "since"],
            "additionalProperties": false
        })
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
        let i = parse(input)?;
        Ok(Plan {
            summary: summary(&i),
            authority: Some(ASKS.into()),
            ..Default::default()
        })
    }
}

fn summary(i: &Input) -> String {
    format!(
        "judge recorded history with {} since {}",
        i.classification,
        i.since.trim()
    )
}

/// The decision for a call of `tool`: for `judge.backfill`, `approve` whatever came before, with its own reason;
/// any other call's, as it was.
pub fn asks(tool: &str, d: Decision, summary: &str) -> Decision {
    if tool != TOOL {
        return d;
    }
    Decision {
        posture: Posture::Approve,
        reason: format!("{summary}: {TOOL} — approve ({ASKS})"),
        notify: None,
        floor: false,
        granted: None,
        outside: d.outside,
        own_text: d.own_text,
    }
}

/// Why this turn may not call `tool`, or none: always none for any other tool. For `judge.backfill`, the settings'
/// wall, then an agent's input.
pub fn refusal(tc: &TurnCtx<'_>, tool: &str) -> Option<String> {
    if tool != TOOL {
        return None;
    }
    match crate::config_change::wall::refusal(tc) {
        Some(why) => Some(crate::config_change::wall::words(why, TOOL, WHAT)),
        None => agents_input(tc),
    }
}

/// The refusal of a turn whose input came through an agent's process, or none.
fn agents_input(tc: &TurnCtx<'_>) -> Option<String> {
    let kept = tc
        .store
        .get_meta::<String>(&crate::rpc::agent_input_key(tc.session_id))
        .ok()
        .flatten();
    tc.sink.agent.clone().or(kept).map(|agent| {
        format!(
            "{TOOL} is the owner's own act, and this message came through a process that is not his own hand \
             ({agent}): it is not offered. The owner asks in his own words, from a DM, his own terminal or the web UI"
        )
    })
}

/// A local day and time, for the card.
fn when(at_ms: u64) -> String {
    let l = crate::wake::local(at_ms);
    format!("{}-{:02}-{:02} {}", l.year, l.month, l.day, l.hm())
}

/// The card's text for `plan` of `pack` since the day `since`. Never cut.
pub fn card_text(pack: &str, since: &str, plan: &super::backfill::Planned) -> String {
    let n = plan.keys.len();
    let mut out = format!(
        "Judge your recorded history with {pack} since {since} (up to {}): nothing acts on the answers.",
        when(plan.until_ms)
    );
    if n == 0 {
        out.push_str(&format!(
            "\nNothing would be sent: of {} recorded turns, {} are judged already and {} cannot be rebuilt. \
             Approve sends nothing.",
            plan.events, plan.already, plan.left_out
        ));
        return out;
    }
    out.push_str(&format!(
        "\n- Sent to Jev, the judge's model: {n} recorded turn{} from {} session{}, each as {pack} reads its moment \
         (your messages, the assistant's replies and its tool calls, scrubbed of kept secrets), {} of text in all.",
        if n == 1 { "" } else { "s" },
        plan.sessions,
        if plan.sessions == 1 { "" } else { "s" },
        kb(plan.bytes)
    ));
    out.push_str(&format!(
        "\n- Estimated cost: {}, against a line of {} a run ([judge] replay_limit_usd).",
        crate::narrative::dollars(plan.estimate_micros),
        crate::narrative::dollars(plan.limit_micros)
    ));
    out.push_str(&format!(
        "\n- Skipped: {} already judged by this version, {} that cannot be rebuilt.",
        plan.already, plan.left_out
    ));
    out.push_str(&format!(
        "\nApprove runs exactly these {n}, once; Decline sends nothing."
    ));
    out
}

fn kb(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} bytes"),
        b if b < 1024 * 1024 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

/// The card's preview for the call `call`, made at `requested_at_ms`: the kept card when there is one, else what
/// the run would send now, as [`card_text`] says it (or why it cannot run), kept as the call's card before it is
/// shown. A `post` preview, so no surface cuts it.
pub fn preview(
    core: Option<&crate::rpc::Core>,
    input: &Value,
    call: &str,
    requested_at_ms: u64,
) -> Option<ConfirmPreview> {
    let core = core?;
    let i = parse(input).ok()?;
    let card = freeze(&core.store, call, || {
        let planned = (|| {
            let pack = super::audit::pack_named(&i.classification)?;
            backfillable(&pack)?;
            let since_ms = day_start(&i.since)?;
            let plan = core.backfill_plan(&pack, since_ms, requested_at_ms)?;
            Ok::<_, anyhow::Error>((pack, since_ms, plan))
        })();
        match planned {
            Ok((pack, since_ms, plan)) => Card {
                pack: pack.name(),
                since_ms,
                until_ms: plan.until_ms,
                body: card_text(&pack.name(), i.since.trim(), &plan),
                keys: plan.keys,
            },
            Err(e) => Card {
                body: format!("{e:#}. Approve sends nothing."),
                ..Card::default()
            },
        }
    })?;
    Some(ConfirmPreview {
        kind: ConfirmPreview::POST.into(),
        body: card.body,
    })
}

/// The card's plain words.
pub fn plain(input: &Value) -> String {
    parse(input).map_or_else(|_| "judge recorded history".into(), |i| summary(&i))
}

/// The approved call `call_id`, where it runs: the owner's press taken back, the wall asked again over the input
/// since the call, the card's run marked once, and the backfill started on a low thread over exactly the card's
/// keys, none after its moment. `approved` is false unless it ran on an Approve.
pub fn run(
    core: Option<Arc<crate::rpc::Core>>,
    tc: &TurnCtx<'_>,
    pressed: Option<Answerer>,
    input: &Value,
    (call_id, tool_use_id): (&str, &str),
    approved: bool,
) -> Result<(String, Value), String> {
    parse(input)?;
    if !approved {
        return Err(NOT_PRESSED.into());
    }
    if let Some(why) = crate::config_change::wall::refusal_since(tc, Some(tool_use_id)) {
        return Err(format!(
            "Refused: {}",
            crate::config_change::wall::words(why, TOOL, WHAT)
        ));
    }
    if let Some(why) = agents_input(tc) {
        return Err(format!("Refused: {why}"));
    }
    // The confirm refused an agent's process; this is the second look, at the act.
    let who = pressed.filter(|w| w.agent.is_none()).ok_or(NOT_PRESSED)?;
    let _action: Action = tc
        .kernel
        .action(call_id)
        .ok()
        .flatten()
        .filter(|a| a.tool == TOOL && a.session_id == tc.session_id)
        .ok_or(NOT_PRESSED)?;
    let core =
        core.ok_or("Refused: the judge is not reachable from this runtime; nothing was sent")?;
    let card = card_of(&core.store, call_id).ok_or(NO_CARD)?;
    if card.keys.is_empty() {
        return Ok((
            "Nothing was sent: the card listed no recorded turn to judge.".into(),
            json!({"sent": 0}),
        ));
    }
    if !core.cfg.judge.enabled {
        return Err("Refused: the judge is off ([judge] enabled = false); nothing was sent".into());
    }
    let pack = super::audit::pack_named(&card.pack)
        .map_err(|e| format!("Refused: {e:#}; nothing was sent"))?;
    if !first_run(&core.store, call_id) {
        return Err(RAN_ONCE.into());
    }
    let keys: BTreeSet<String> = card.keys.iter().cloned().collect();
    let (n, since_ms, until_ms) = (keys.len(), card.since_ms, card.until_ms);
    let (who_s, via) = (who.who(), format!("tool {WIRE} ({})", who.via()));
    let consent = format!("press:{call_id}");
    let weak = Arc::downgrade(&core);
    let rt = tokio::runtime::Handle::current();
    let started = super::tender::on_low_thread(move || {
        let Some(c) = weak.upgrade() else { return };
        let pressed = Pressed {
            consent,
            who: &who_s,
            via: &via,
            only: Some(&keys),
            until_ms: Some(until_ms),
        };
        match c.backfill_run(&rt, &pack, since_ms, &pressed) {
            Ok(r) => {
                tracing::info!(run = %r.id, judged = r.judged, failed = r.failed, cost_usd = r.cost_usd,
                "judge_backfill: the owner's run ended")
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge_backfill: the owner's run failed")
            }
        }
    });
    if let Err(e) = started {
        return Err(format!(
            "Refused: the run could not start ({e}); nothing was sent"
        ));
    }
    Ok((
        format!(
            "Started on the owner's press: {n} recorded turn{} go to Jev with {}; nothing acts on the answers. The run's \
             `judge.backfill` row says how it ended.",
            if n == 1 { "" } else { "s" },
            card.pack
        ),
        json!({"sent": n, "pack": card.pack}),
    ))
}

impl crate::rpc::Core {
    /// `Err` when `who` may not approve `a`, a `judge.backfill` call's card (issue 125): the owner in person, as
    /// DEFCON's acknowledgement is. An agent's or a job's process, and a channel, are refused, and the card keeps
    /// waiting; a no is anyone's that the place rule lets answer at all. A yes in words is refused by
    /// `judge_typed_settings` ([`BY_PRESS`]).
    pub(crate) fn judge_history_card(
        &self,
        who: &Answerer,
        a: &Action,
        approve: bool,
    ) -> anyhow::Result<()> {
        if !approve || a.tool != TOOL {
            return Ok(());
        }
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "a run that sends recorded history to Jev is the owner's own press",
            "a run over recorded history is started",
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

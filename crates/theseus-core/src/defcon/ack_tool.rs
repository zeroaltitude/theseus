//! `defcon.ack` (issue 102, line 3): the owner's acknowledgement of DEFCON's open hard signals, prepared by the
//! model in his own conversation and given by his own press. His words of 2026-12-11 08:43: "This needs a tool --
//! the current situation is too weird and complicated": acknowledging was a command he had to run in his own
//! terminal (`theseus defcon ack`, which an agent's shell is refused), or a button on an alert card that may be
//! hours up the DM.
//!
//! - **The card names what it acknowledges** ([`preview`]): every open hard signal it covers, each with its id,
//!   its kind, what it means and when it was raised, and the total. The list is whole, never cut: a card must show
//!   enough to judge (the owner's rule of that week).
//! - **The press is his** ([`judge_card`]): Approve is answered only by the owner in person (his DM, his own
//!   terminal or the web UI; never an agent's process or a channel), and a yes in words is refused
//!   ([`BY_PRESS`]). The call asks at every posture (`Plan::authority`, and [`asks`] after the order).
//! - **Exactly what the card listed** ([`run`]): the call's own planned time bounds the card's list and the
//!   acknowledgement alike (`defcon_acknowledge`'s `before_ms`), so a signal raised after the card stays open. The
//!   row is the existing `defcon.acked`, its `via` naming the tool and the surface pressed.
//! - **Only the owner's own turn** ([`refusal`]): the settings' wall (`config_change::wall`: a private place, not a
//!   task, the operator's own execution, not another participant's turn), and no agent's input; asked again where
//!   the approved call runs. A shared place is never offered it (`places::offered`).
//! - **It acknowledges only.** It locks nothing (`defcon lock` stays the owner's own press) and touches no soft
//!   signal: soft ones decay by the floor's clock. `theseus defcon ack` and the alert card's button are unchanged.
//!
//! Registered only on a daemon started from a settings file, as every owner-only tool is, and deferred everywhere
//! (its own family, `defcon`): it adds nothing to a first request.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_kernel::Action;
use theseus_protocol::defcon::DefconSignalView;
use theseus_protocol::ConfirmPreview;
use theseus_tools::{Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::approval::Answerer;
use crate::policy::{Decision, Posture};
use crate::toolrun::TurnCtx;

/// The tool's name; the model calls it `defcon_ack`.
pub const TOOL: &str = "defcon.ack";
/// Its wire name, as the model and the row's `via` say it.
pub const WIRE: &str = "defcon_ack";
/// The names it adds, for the config's check of `[policy.tools]`.
pub const NAMES: [&str; 1] = [TOOL];

/// What a yes from words is told: the acknowledgement is the owner's own press.
pub const BY_PRESS: &str =
    "a DEFCON acknowledgement is the owner's own press of Approve on its card, or from his \
     own terminal or the web UI: a yes in words does not count";

/// What it does, for the wall's words.
const WHAT: &str = "acknowledge DEFCON's hard signals";

/// Why the approved call does not act: no press of the owner's was kept for it.
pub const NOT_PRESSED: &str = "Refused: defcon_ack acknowledges only on the owner's own press of Approve on its \
     card, and none was found for this call. Nothing was acknowledged; call defcon_ack again for a fresh card";

/// Why the gate asks, at every posture.
const ASKS: &str = "the owner's acknowledgement of DEFCON, his own press";

/// Registered on a daemon started from a settings file, as the owner's other tools are.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.config_file.is_some() || cfg.config_copy.is_some() {
        r.register(Arc::new(Ack));
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    signal: Option<String>,
}

fn parse(input: &Value) -> Result<Input, String> {
    let i: Input = match input {
        Value::Null => Input::default(),
        v => serde_json::from_value(v.clone()).map_err(|e| format!("invalid input: {e}"))?,
    };
    if let Some(s) = &i.signal {
        let ok = !s.is_empty()
            && s.len() <= 80
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'@');
        if !ok {
            return Err(format!(
                "invalid input: `signal` is a signal's id, kind@position (such as signing_refused@1208469), not {:?}",
                // plain cut: what the model gave, in the refusal's words alone
                s.chars().take(80).collect::<String>()
            ));
        }
    }
    Ok(i)
}

/// `defcon.ack`, the toollet: its schema and its plan. The harness runs it ([`run`]).
pub struct Ack;

impl Tool for Ack {
    fn name(&self) -> &'static str {
        TOOL
    }

    fn description(&self) -> &'static str {
        "Acknowledge DEFCON's open hard signals for the owner, in his own private conversation. He gets a card \
         that names every signal it covers (its kind, what it means, when it was raised) and the total; his own \
         press of Approve is the acknowledgement, and Decline leaves them open. With no `signal`, every open hard \
         signal raised before the card; with `signal`, that one. It acknowledges only: it locks nothing, and soft \
         signals decay on their own. Not in a task or a shared place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "signal": {"type": "string", "description": "One open hard signal's id, kind@position (such as signing_refused@1208469), as `theseus defcon` or a card lists it. Default: every open hard signal."}
            },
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
            summary: summary(i.signal.as_deref()),
            authority: Some(ASKS.into()),
            ..Default::default()
        })
    }
}

fn summary(signal: Option<&str>) -> String {
    match signal {
        Some(id) => format!("acknowledge DEFCON signal {id}"),
        None => "acknowledge DEFCON's open hard signals".into(),
    }
}

/// The decision for a call of `tool`: for `defcon.ack`, `approve` whatever came before, with its own reason; any
/// other call's, as it was (the gate applies it after the order and `undo.v1`, as `sudo::asks`).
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
    }
}

/// Why this turn may not call `tool`, or none: always none for any other tool. For `defcon.ack`, the settings'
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

/// The open hard signals a card made at `before_ms` covers: every one raised by then, or the one `signal` names.
pub(crate) fn listed(
    core: &crate::rpc::Core,
    signal: Option<&str>,
    before_ms: u64,
) -> Result<(u8, Vec<DefconSignalView>), String> {
    let st = core.runner.defcon.status();
    let mut open: Vec<DefconSignalView> = st
        .open
        .into_iter()
        .filter(|s| s.hard && s.at_ms <= before_ms)
        .collect();
    if let Some(id) = signal {
        open.retain(|s| s.id == id);
        if open.is_empty() {
            return Err(format!(
                "{id} is not an open hard signal raised before this call: nothing to acknowledge. \
                 `theseus defcon` lists the open ones, or call defcon_ack with no signal for all of them"
            ));
        }
    } else if open.is_empty() {
        return Err("No hard signal of DEFCON is open: nothing to acknowledge".into());
    }
    Ok((st.level, open))
}

/// When a signal was raised, in local time with its date: a hard signal can be days old.
fn when(at_ms: u64) -> String {
    let l = crate::wake::local(at_ms);
    format!("{}-{:02}-{:02} {}", l.year, l.month, l.day, l.hm())
}

/// The card's text: the level, every signal it acknowledges on its own line (id, kind, meaning, when), and the
/// total. Never cut.
pub(crate) fn card_text(level: u8, signals: &[DefconSignalView]) -> String {
    let n = signals.len();
    let mut out = format!(
        "Acknowledge {n} open hard signal{} of DEFCON {level} ({}):",
        if n == 1 { "" } else { "s" },
        theseus_protocol::defcon::name(level)
    );
    for s in signals {
        out.push_str(&format!(
            "\n- {} ({}): {}; raised {} by a `{}` row",
            s.kind,
            s.id,
            super::words::risk(&s.kind),
            when(s.at_ms),
            s.row
        ));
    }
    out.push_str(&format!(
        "\nTotal: {n}. Approve acknowledges exactly these; a signal raised after this card stays open. \
         It locks nothing and changes no soft signal."
    ));
    out
}

/// The card's preview for a call made at `requested_at_ms`: the signals it covers, as [`card_text`] says them,
/// or why there are none.
pub fn preview(
    core: Option<&crate::rpc::Core>,
    input: &Value,
    requested_at_ms: u64,
) -> Option<ConfirmPreview> {
    let core = core?;
    let i = parse(input).ok()?;
    let body = match listed(core, i.signal.as_deref(), requested_at_ms) {
        Ok((level, signals)) => card_text(level, &signals),
        Err(why) => format!("{why}. Approve acknowledges nothing."),
    };
    Some(ConfirmPreview {
        kind: ConfirmPreview::TEXT.into(),
        body,
    })
}

/// The card's plain words.
pub fn plain(input: &Value) -> String {
    let i = parse(input).unwrap_or_default();
    summary(i.signal.as_deref())
}

/// The approved call `call_id`, where it runs: the owner's press taken back (`profile_tool::Board`'s kept yes,
/// as the hold's), the wall asked again over the input since the call, and the signals the card listed
/// acknowledged, bounded by the call's own planned time. `approved` is false unless it ran on an Approve.
pub fn run(
    core: Option<Arc<crate::rpc::Core>>,
    tc: &TurnCtx<'_>,
    pressed: Option<Answerer>,
    input: &Value,
    call_id: &str,
    approved: bool,
) -> Result<(String, Value), String> {
    let i = parse(input)?;
    if !approved {
        return Err(NOT_PRESSED.into());
    }
    if let Some(why) = crate::config_change::wall::refusal_since(tc, Some(call_id)) {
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
    let action: Action = tc
        .kernel
        .action(call_id)
        .ok()
        .flatten()
        .filter(|a| a.tool == TOOL && a.session_id == tc.session_id)
        .ok_or(NOT_PRESSED)?;
    let core =
        core.ok_or("Refused: DEFCON is not reachable from this runtime; nothing was acknowledged")?;
    let before = action.planned_at_ms;
    let ids = i.signal.clone().map(|s| vec![s]);
    let via = format!("tool {WIRE} ({})", who.via());
    let acked = core
        .defcon_acknowledge(
            ids,
            Some(before),
            &who.who(),
            &via,
            theseus_protocol::now_unix_ms(),
        )
        .map_err(|e| format!("Refused: {e:#}; nothing was acknowledged"))?;
    let level = core.runner.defcon.snapshot().mark.level;
    let text = format!(
        "Acknowledged {} hard signal{} on the owner's press: {}. DEFCON is now {level} ({}).",
        acked.len(),
        if acked.len() == 1 { "" } else { "s" },
        if acked.is_empty() {
            "none was still open".to_string()
        } else {
            acked.join(", ")
        },
        theseus_protocol::defcon::name(level)
    );
    Ok((text, json!({"acked": acked, "level": level})))
}

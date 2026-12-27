//! `spend.settle`: a call whose cost is unknown, whose reservation is held against its work, settled at what it cost or
//! forgiven, as `theseus budgets settle` and `forgive` do (`Core::action_settle_by`). The card names the call, what is
//! held, and what it will count as.

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_kernel::{held_unknown, terms, usd_to_micros, Action, ActionState, PROVIDER_TOOL};
use theseus_protocol::money::ActionSettleParams;

use super::{amount_ok, choose, dollars, id_ok, when, Answer, Card, OwnerAct, Pressed};
use crate::rpc::Core;

pub const TOOL: &str = "spend.settle";

pub const SETTLE: OwnerAct = OwnerAct {
    tool: TOOL,
    wire: "spend_settle",
    what: "settle or forgive a call whose spend is unknown",
    code: false,
    description:
        "Settle a call whose spend is held as unknown, at what the owner says it cost (`usd`), or `forgive` it, so it \
         counts as nothing, in his own private conversation. He gets a card with the call, the amount held and what it \
         will count as; his own press of Approve does it, and Decline leaves it held. With no `call`, it lists the calls \
         held. Never guess the cost. Not in a task or a shared place.",
    schema,
    summary,
    look,
    act,
};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    call: Option<String>,
    #[serde(default)]
    usd: Option<f64>,
    #[serde(default)]
    forgive: bool,
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "call": {"type": "string", "description": "The call's id (act_…). Leave it out to list the calls held as unknown."},
            "usd": {"type": "number", "description": "What it cost in dollars, as the owner said it. Not with `forgive`."},
            "forgive": {"type": "boolean", "description": "Count it as nothing."}
        },
        "additionalProperties": false
    })
}

fn parse(input: &Value) -> Result<Input, String> {
    let i: Input = match input {
        Value::Null => Input::default(),
        v => serde_json::from_value(v.clone()).map_err(|e| format!("invalid input: {e}"))?,
    };
    i.call.as_deref().map_or(Ok(()), |id| id_ok("call", id))?;
    if i.usd.is_some() && i.forgive {
        return Err("invalid input: give `usd` or `forgive`, not both".into());
    }
    if i.usd.is_some_and(|u| !amount_ok(u)) {
        return Err(
            "invalid input: `usd` is a dollar amount above zero, and one the books can hold; `forgive` counts the call as nothing"
                .into(),
        );
    }
    Ok(i)
}

fn summary(input: &Value) -> Result<String, String> {
    let i = parse(input)?;
    Ok(match (i.call, i.usd, i.forgive) {
        (Some(c), Some(u), _) => format!(
            "settle the unknown spend of {c} at {}",
            dollars(usd_to_micros(u))
        ),
        (Some(c), None, true) => format!("forgive the unknown spend of {c}"),
        _ => "settle a call whose spend is unknown".into(),
    })
}

/// What the call was, in words.
fn named(a: &Action) -> String {
    let what = match a.tool == PROVIDER_TOOL {
        true => "a model's answer".to_string(),
        false => format!("a call of {}", a.tool),
    };
    format!(
        "{} ({what} of {}, in {})",
        a.correlation_id,
        when(a.planned_at_ms),
        a.session_id
    )
}

fn listed(core: &Core) -> Result<String, String> {
    let mut all = core
        .kernel
        .actions_by(&[terms::one(&terms::action_state(
            ActionState::OutcomeUnknown,
        ))])
        .map_err(|e| format!("Refused: {e:#}"))?;
    all.sort_by_key(|a| std::cmp::Reverse(a.planned_at_ms));
    let lines: Vec<String> = all
        .iter()
        .filter_map(|a| Some(format!("{}: {} held", named(a), dollars(held_unknown(a)?))))
        .collect();
    Ok(choose(
        "The calls whose spend is held as unknown",
        "No call's spend is held as unknown: there is nothing to settle",
        &lines,
    ))
}

fn look(core: &Core, input: &Value) -> Result<Card, String> {
    let i = parse(input)?;
    let Some(id) = i.call else {
        return Err(listed(core)?);
    };
    let a = core
        .kernel
        .action(&id)
        .map_err(|e| format!("Refused: {e:#}"))?
        .ok_or_else(|| format!("There is no call {id}"))?;
    let held = held_unknown(&a).ok_or_else(|| {
        format!("{id}'s spend is not held as unknown (the call is {}): it is counted already, or was settled", a.state.as_str())
    })?;
    if i.usd.is_none() && !i.forgive {
        return Err(format!(
            "{id} holds {} as unknown spend. Ask the owner what it cost, and give it as `usd`, or `forgive` it if he \
             says so",
            dollars(held)
        ));
    }
    let cost = i.usd.map_or(0, usd_to_micros);
    let head = match i.forgive {
        true => "Forgive a call whose cost is unknown.",
        false => "Settle a call whose cost is unknown.",
    };
    let counts = match (i.forgive, cost.checked_sub(held)) {
        (true, _) => "$0.00: nothing".to_string(),
        (_, Some(over)) if over > 0 => {
            format!(
                "{}, which is {} more than is held",
                dollars(cost),
                dollars(over)
            )
        }
        _ => dollars(cost),
    };
    let check = match i.forgive {
        true => "",
        false => "\nThe amount is the one asked for here: check it against the provider's bill.",
    };
    let day = match a.tool == PROVIDER_TOOL {
        true => " The day's total keeps the larger of the two amounts.",
        false => "",
    };
    Ok(Card {
        body: format!(
            "{head}\n- call: {}\n- held now, as unknown spend: {}\n- it will count as: {counts}{check}\nAfter Approve: \
             the {} held against {} is released, and its spend goes up by {}. Whether the call worked stays unknown, and \
             it is not run again. No limit changes.{day}",
            named(&a),
            dollars(held),
            dollars(held),
            a.execution_id,
            dollars(cost)
        ),
        facts: json!({"call": id, "work": a.execution_id, "held": held, "cost": cost, "forgive": i.forgive}),
    })
}

fn act(core: &Core, input: &Value, pressed: &Pressed) -> Answer {
    let i = parse(input)?;
    let (Some(correlation_id), true) = (i.call, i.usd.is_some() || i.forgive) else {
        return Err("Refused: the call names nothing to settle; nothing changed".into());
    };
    let p = ActionSettleParams {
        correlation_id,
        usd: i.usd,
    };
    let r = core
        .action_settle_by(&p, &pressed.who, &pressed.by())
        .map_err(|e| format!("Refused: {e:#}; nothing changed"))?;
    let m = |usd: f64| dollars(usd_to_micros(usd));
    let said = match r.forgiven {
        true => format!(
            "Forgave {} on the owner's press: the {} held as unknown spend is released and counts as nothing.",
            r.correlation_id,
            m(r.held_usd)
        ),
        false => format!(
            "Settled {} on the owner's press: {} was held as unknown spend, and it now counts as {}.",
            r.correlation_id,
            m(r.held_usd),
            m(r.usd)
        ),
    };
    Ok((said, serde_json::to_value(&r).unwrap_or_default()))
}

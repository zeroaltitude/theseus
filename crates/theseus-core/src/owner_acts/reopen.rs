//! `budget.reopen`: work that ended at its dollar limit reopened with a new one, as `theseus budgets reopen` does
//! (`Core::execution_reopen_by`). The new limit is the call's own argument, never a default, and the card shows it beside
//! the old one and what was spent. No other limit moves.

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_kernel::{terms, usd_to_micros, ExecState, Execution, Micros, SeenBudget};
use theseus_protocol::money::ExecutionReopenParams;

use super::{amount_ok, choose, dollars, id_ok, Answer, Card, OwnerAct, Pressed};
use crate::rpc::Core;

pub const TOOL: &str = "budget.reopen";

pub const REOPEN: OwnerAct = OwnerAct {
    tool: TOOL,
    wire: "budget_reopen",
    what: "reopen work that ended at its dollar limit",
    code: false,
    description:
        "Reopen work that ended at its dollar limit, with the new limit the owner names, in his own private \
         conversation. He gets a card with the work, what it spent, its old limit and the new one; his own press of \
         Approve reopens it, and Decline leaves it ended. With no `work`, it lists what ended at a limit. Never pick \
         the amount yourself. Not in a task or a shared place.",
    schema,
    summary,
    look,
    act,
};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    work: Option<String>,
    #[serde(default)]
    limit_usd: Option<f64>,
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "work": {"type": "string", "description": "The execution's id (exe_…). Leave it out to list what ended at its limit."},
            "limit_usd": {"type": "number", "description": "Its new whole limit in dollars, as the owner said it: above what it has spent."}
        },
        "additionalProperties": false
    })
}

fn parse(input: &Value) -> Result<Input, String> {
    let i: Input = match input {
        Value::Null => Input::default(),
        v => serde_json::from_value(v.clone()).map_err(|e| format!("invalid input: {e}"))?,
    };
    i.work.as_deref().map_or(Ok(()), |id| id_ok("work", id))?;
    if i.limit_usd.is_some_and(|u| !amount_ok(u)) {
        return Err(
            "invalid input: `limit_usd` is a dollar amount above zero, and one the books can hold"
                .into(),
        );
    }
    Ok(i)
}

fn summary(input: &Value) -> Result<String, String> {
    let i = parse(input)?;
    Ok(match (i.work, i.limit_usd) {
        (Some(w), Some(u)) => format!("reopen {w} with a limit of {}", dollars(usd_to_micros(u))),
        (Some(w), None) => format!("reopen {w}"),
        _ => "reopen work that ended at its dollar limit".into(),
    })
}

/// What the work is, in words: a task or a conversation, and its title.
fn named(core: &Core, e: &Execution) -> String {
    let title = core
        .store
        .get_session::<crate::session::SessionRecord>(&e.session_id)
        .ok()
        .flatten()
        .and_then(|s| s.title.or(s.label))
        .map_or(String::new(), |t| format!(" \"{t}\""));
    format!("{}{title} ({}, {})", e.kind.as_str(), e.id, e.session_id)
}

fn listed(core: &Core) -> Result<String, String> {
    let mut all = core
        .kernel
        .executions_by(&[terms::one(&terms::state(ExecState::BudgetExhausted))])
        .map_err(|e| format!("Refused: {e:#}"))?;
    all.sort_by_key(|e| std::cmp::Reverse(e.updated_at_ms));
    let lines: Vec<String> = all
        .iter()
        .map(|e| {
            format!(
                "{}: spent {} against its limit of {}",
                named(core, e),
                dollars(e.budget.spent_micros),
                dollars(e.budget.limit_micros)
            )
        })
        .collect();
    Ok(choose(
        "The work that ended at its dollar limit",
        "No work has ended at its dollar limit: there is nothing to reopen",
        &lines,
    ))
}

fn change(was: Micros, to: Micros) -> String {
    match to.checked_sub(was) {
        Some(0) => "the same".into(),
        Some(more) => format!("{} more", dollars(more)),
        None => format!("{} less", dollars(was - to)),
    }
}

fn look(core: &Core, input: &Value) -> Result<Card, String> {
    let i = parse(input)?;
    let Some(id) = i.work else {
        return Err(listed(core)?);
    };
    let e = core
        .kernel
        .execution(&id)
        .map_err(|e| format!("Refused: {e:#}"))?
        .ok_or_else(|| format!("There is no work {id}"))?;
    if e.state != ExecState::BudgetExhausted {
        return Err(format!(
            "{id} is {}: only work that ended at its dollar limit can be reopened",
            e.state.as_str()
        ));
    }
    let (spent, was) = (e.budget.spent_micros, e.budget.limit_micros);
    let Some(to) = i.limit_usd.map(usd_to_micros) else {
        return Err(format!(
            "{id} spent {} against its limit of {}. Ask the owner for its new limit, above what it spent, and give it \
             as `limit_usd`",
            dollars(spent),
            dollars(was)
        ));
    };
    if to <= spent {
        return Err(format!(
            "The new limit, {}, must be above what {id} has spent, {}",
            dollars(to),
            dollars(spent)
        ));
    }
    let ended = e.ended_reason.as_deref().unwrap_or("its dollar limit");
    let parent = match &e.parent {
        Some(p) => format!(" What it spends still counts against {p}, which started it."),
        None => String::new(),
    };
    Ok(Card {
        body: format!(
            "Reopen work that ended at its dollar limit.\n- work: {}\n- why it ended: {ended}\n- spent so far: {}\n- its \
             limit: {} now, {} after Approve ({}); that is {} above what it has spent\nAfter Approve: it waits for your \
             next message, and the press starts nothing by itself. The new limit is its own: no default and no other \
             work's limit changes.{parent}",
            named(core, &e),
            dollars(spent),
            dollars(was),
            dollars(to),
            change(was, to),
            dollars(to - spent)
        ),
        facts: json!({"work": id, "session": e.session_id, "spent": spent, "was": was, "to": to,
                      "ended": e.ended_reason, "parent": e.parent}),
    })
}

fn act(core: &Core, input: &Value, pressed: &Pressed) -> Answer {
    let i = parse(input)?;
    let (Some(execution_id), Some(limit_usd)) = (i.work, i.limit_usd) else {
        return Err("Refused: the call names no work or no limit; nothing changed".into());
    };
    let p = ExecutionReopenParams {
        execution_id,
        limit_usd,
    };
    let read = |k: &str| {
        pressed.facts[k]
            .as_u64()
            .ok_or("Refused: the card's figures cannot be read; nothing changed")
    };
    let seen = SeenBudget {
        spent: read("spent")?,
        limit: read("was")?,
    };
    let r = core
        .execution_reopen_by(&p, &pressed.who, &pressed.by(), Some(seen))
        .map_err(|e| format!("Refused: {e:#}; nothing changed"))?;
    let m = |usd: f64| dollars(usd_to_micros(usd));
    Ok((
        format!(
            "Reopened {} on the owner's press: it has spent {}, its limit was {} and is now {}, and it waits for his next \
             message.",
            r.execution_id,
            m(r.spent_usd),
            m(r.was_limit_usd),
            m(r.limit_usd)
        ),
        serde_json::to_value(&r).unwrap_or_default(),
    ))
}

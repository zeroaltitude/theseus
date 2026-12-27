//! A running task's budget, changed by `task.update { patch: { budget_usd } }`
//! (issue 90): the owner's act, so it always takes his yes on the card, as every
//! owner-only act does (`Plan::authority`). His words are not read for a yes
//! (issue 174). The card is the question, so the message the turn began with is
//! not also offered as "Keep as a standing order" (`Core::asked_on_a_card`).
//!
//! **The change** is the kernel's (`Kernel::change_task_limit`): the task's
//! limit, its parent's carve and one `budget.limit_changed` row with the old
//! and new figures, in one frame. An open pursuit of the task keeps its own
//! budget (`pursuit.budget_micros`, what it is told and bounded by), which follows in
//! the same frame. The task's notice thresholds follow the new limit
//! (`SpendMarks`, which re-arms when a limit moves).

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_kernel::{micros_to_usd, usd, usd_to_micros, Micros};
use theseus_store::{kinds, Store as _};
use theseus_tools::parse;

use super::tools::{cas, locked, Done};
use super::TaskRecord;
use crate::toolrun::TurnCtx;

/// Whether a `task.update` call changes a task's budget.
pub fn is_budget(input: &Value) -> bool {
    input.pointer("/patch/budget_usd").is_some()
}

/// A call's card has been raised: for a budget change, the owner's words that asked for it are set aside
/// ([`crate::rpc::Core::asked_on_a_card`]).
pub fn card_raised(
    core: Option<std::sync::Arc<crate::rpc::Core>>,
    tc: &TurnCtx<'_>,
    tool: &str,
    input: &Value,
) {
    if let Some(core) = core.filter(|_| tool == super::tools::UPDATE && is_budget(input)) {
        core.asked_on_a_card(tc);
    }
}

/// The card's words for a budget change: before it, in the owner's terms.
pub fn authority_of(input: &Value) -> Option<String> {
    let id = input.get("id")?.as_str()?;
    let to = input.pointer("/patch/budget_usd")?.as_f64()?;
    Some(format!(
        "changing task {id}'s budget to {} is the owner's to accept",
        usd(usd_to_micros(to))
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct In {
    id: String,
    version: u64,
    patch: Patch,
    /// Taken with any edit; a budget's card does not read them.
    #[serde(default, rename = "said")]
    _said: Option<Value>,
    #[serde(default, rename = "kind")]
    _kind: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    budget_usd: f64,
}

pub(super) fn read_in(input: &Value) -> Result<(In, Micros), String> {
    let i: In = parse(input).map_err(|_| {
        "a budget changes alone: `patch` holds only `budget_usd`; send the other edits as another call"
    })?;
    let to = usd_to_micros(i.patch.budget_usd);
    if !i.patch.budget_usd.is_finite() || to == 0 {
        return Err(format!(
            "budget_usd must be more than $0, not {}",
            i.patch.budget_usd
        ));
    }
    Ok((i, to))
}

/// What a card shows of the change: the task, its title, the budget now and
/// after. None for a call that is no budget change, or whose task cannot be
/// read (its run refuses it).
pub fn change_of(
    store: &crate::store::Store,
    input: &Value,
) -> Option<theseus_protocol::tasks::TaskChange> {
    let (i, to) = read_in(input).ok()?;
    let all = super::all(store).ok()?;
    let rec = super::resolve(&all, &i.id).ok()?;
    // A budget is a run's: a task with none is not named on a card.
    rec.session.as_ref()?;
    let now = super::execution_of(rec)
        .and_then(|e| {
            store
                .inner()
                .latest_by_key(kinds::EXECUTION, &e)
                .ok()
                .flatten()
        })
        .and_then(|r| r.decode::<theseus_kernel::Execution>().ok())
        .map_or_else(
            || "its budget now".to_string(),
            |e| usd(e.budget.limit_micros),
        );
    Some(theseus_protocol::tasks::TaskChange {
        task: rec.id.clone(),
        title: rec.title.clone(),
        field: "budget".into(),
        before: now,
        after: usd(to),
    })
}

/// Whether `his` says that a piece of work may cost `to`: one figure and no other, no refusal, and right beside it a word
/// that makes it a bound ("for $40 at most", "up to $40", "a budget of $40"). "The $40 charge" is a thing he talks about.
pub fn caps(his: &str, to: Micros) -> bool {
    let [f] = figures(his)[..] else { return false };
    usd_to_micros(f) == to && !negated(his) && bound_in(his, &[]).is_some()
}

/// The first sum in `his` that he makes a bound, in dollars, refusals included ("don't spend more than $40"): a limit he
/// set is one however he said it.
pub fn bounded(his: &str) -> Option<f64> {
    bound_in(his, &["than", "over", "past", "exceed", "above"])
}

/// The first figure in `his` with a word right beside it that makes it a bound, or one of `also` before it.
fn bound_in(his: &str, also: &[&str]) -> Option<f64> {
    let low = his.to_lowercase();
    let w: Vec<&str> = (low.split_whitespace())
        .map(|x| x.trim_matches(|c: char| !(c.is_alphanumeric() || c == '$')))
        .collect();
    let bounds = |x: &&str| {
        matches!(
            *x,
            "most" | "max" | "maximum" | "budget" | "limit" | "cap" | "spend" | "tops" | "under"
        )
    };
    w.iter().enumerate().find_map(|(at, x)| {
        let digits = x.trim_start_matches('$');
        let bare = digits.len() == x.len();
        let unit = |u: &&str| matches!(*u, "dollars" | "dollar" | "usd" | "bucks");
        let end = at + 1 + usize::from(bare);
        if !digits.starts_with(|c: char| c.is_ascii_digit())
            || (bare && !w.get(at + 1).is_some_and(unit))
        {
            return None;
        }
        let before = &w[at.saturating_sub(2)..at];
        let bound = before == ["up", "to"]
            || before.iter().any(bounds)
            || before.last().is_some_and(|b| also.contains(b))
            || w.iter().skip(end).take(2).any(bounds);
        bound.then(|| amount(digits)).flatten()
    })
}

/// The amount `s` starts with: `1,000.50`.
fn amount(s: &str) -> Option<f64> {
    let digits: String = s
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    let n: f64 = digits.trim_end_matches('.').parse().ok()?;
    (n.is_finite() && n > 0.0).then_some(n)
}

/// Whether a message refuses anything: a negation, a stop, a swap.
fn negated(text: &str) -> bool {
    text.to_lowercase()
        .replace(['\u{2019}', '\u{2018}', '`', '\u{b4}'], "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .any(|w| {
            w.ends_with("n't")
                || matches!(
                    w,
                    "no" | "not"
                        | "never"
                        | "nor"
                        | "without"
                        | "stop"
                        | "instead"
                        | "cancel"
                        | "dont"
                        | "wont"
                        | "cant"
                        | "cannot"
                        | "hold"
                        | "wait"
                        | "except"
                        | "but"
                        | "unless"
                        | "rather"
                )
        })
}

/// The dollar figures a message names: `$18`, `$1,000.50`, `18 dollars`,
/// `18 usd`.
pub fn figures(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    for part in text.split('$').skip(1) {
        out.extend(amount(part));
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    for w in words.windows(2) {
        let unit = w[1]
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        if matches!(unit.as_str(), "dollars" | "dollar" | "usd" | "bucks") {
            out.extend(amount(w[0].trim_start_matches('~')));
        }
    }
    out
}

/// The task's open pursuit with the budget `to`, for the frame that moves the task's limit: the figure he accepted on the
/// card is a limit he set (build 304). None for a task that is no pursuit.
fn pursuit_set(
    tc: &TurnCtx<'_>,
    rec: &TaskRecord,
    to: Micros,
) -> anyhow::Result<Option<theseus_store::NewRecord>> {
    let Some(sess) = rec.session.as_deref() else {
        return Ok(None);
    };
    let open = crate::pursuit::read(tc.store, sess)?.filter(|p| p.is_open());
    open.map(|mut p| {
        p.set(to);
        p.record()
    })
    .transpose()
}

/// Run the change (the harness's side), under the task's lock: the kernel's
/// frame, with the open pursuit's budget in it.
pub fn run<'a>(
    tc: &TurnCtx<'a>,
    input: &Value,
    correlation_id: &str,
    approved: bool,
) -> Result<Done<'a>, String> {
    let (i, to) = read_in(input)?;
    let mut done = Done::default();
    let (lock, rec) = locked(tc, &i.id)?;
    done.locks.push(lock);
    cas(tc, &rec, i.version)?;
    if rec.state.is_closed() {
        return Err(format!(
            "Refused: task {} is {}; a closed task has no budget to change",
            rec.id,
            rec.state.as_str()
        ));
    }
    let Some(exec) = super::execution_of(&rec) else {
        return Err(format!(
            "Refused: task {} is a plan item, with no session working on it, so it has no budget; \
             start a task session for it with `brief`",
            rec.id
        ));
    };
    if !approved {
        return Err(
            "Refused: changing a task's budget is the owner's act, on his yes at the card. Ask \
             him, or say what budget you need and why."
                .into(),
        );
    }
    let pursuit = pursuit_set(tc, &rec, to).map_err(|e| format!("Not changed: {e:#}"))?;
    let asks = pursuit.is_some();
    let changed = tc
        .kernel
        .change_task_limit_with(&exec, to, correlation_id, pursuit.into_iter().collect())
        .map_err(|e| format!("Not changed: {e:#}"))?;
    let past = past_note(tc, &exec, &changed);
    done.text = match (changed.unchanged, changed.to < changed.from) {
        (true, _) => format!(
            "Task {}'s budget is {} already; nothing was changed.",
            crate::task::short(&rec.session.clone().unwrap_or_default()),
            usd(changed.to)
        ),
        (_, lowered) => change_text(&rec, &changed, (lowered, asks), &past),
    };
    done.meta = json!({"task": rec.id, "execution": exec, "from_usd": micros_to_usd(changed.from),
        "to_usd": micros_to_usd(changed.to), "spent_usd": micros_to_usd(changed.spent),
        "past_parent_limit": changed.past_parent});
    Ok(done)
}

/// The result of a raise or a cut, in the words the model passes on.
fn change_text(
    rec: &TaskRecord,
    c: &theseus_kernel::LimitChanged,
    (lowered, asks): (bool, bool),
    past: &str,
) -> String {
    let short = crate::task::short(rec.session.as_deref().unwrap_or_default());
    match lowered {
        true => format!(
            "Lowered task {short}'s budget from {} to {}.{}",
            usd(c.from),
            usd(c.to),
            match c.spent > c.to {
                true if asks => format!(
                    " It has spent {} already, past the new budget: it stops at its next step and asks him.",
                    usd(c.spent)
                ),
                true => format!(
                    " It has spent {} already, past the new budget: it notifies at its next check \
                     and goes on, and the hard multiple of the new budget still stops it.",
                    usd(c.spent)
                ),
                false => String::new(),
            }
        ),
        false => format!(
            "Raised task {short}'s budget from {} to {} ({} spent so far).{past}",
            usd(c.from),
            usd(c.to),
            usd(c.spent)
        ),
    }
}

/// What a raise past the parent's limit says of it.
fn past_note(tc: &TurnCtx<'_>, exec: &str, c: &theseus_kernel::LimitChanged) -> String {
    if !c.past_parent {
        return String::new();
    }
    let parent = tc
        .kernel
        .execution(exec)
        .ok()
        .flatten()
        .and_then(|t| t.parent)
        .and_then(|p| tc.kernel.execution(&p).ok().flatten());
    let (limit, hard) = (
        parent.map_or(0, |p| p.budget.limit_micros),
        tc.kernel.config().spend_hard_multiple,
    );
    format!(
        " That is past the limit of the session above it, {}: that limit only notifies, the \
         task's spend counts in that session's as it is spent, and{} the hard multiple still \
         ends a runaway.",
        usd(limit),
        match hard {
            0 => " (no hard multiple is set,)".to_string(),
            h => format!(" {h} times that limit,"),
        }
    )
}

#[cfg(test)]
#[path = "tests_budget.rs"]
mod tests;

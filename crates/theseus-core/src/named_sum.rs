//! A sum the owner named, and what it stops (build 306).
//!
//! A task's budget is a figure somebody chose: the model that made the task, or its parent's share. Such a one
//! notifies when it is spent, at every depth (`theseus_kernel::overdraw`). A sum the owner named is a limit he set: the work stops there and
//! asks him, **the task itself and every task below it**, before the call that could pass it is made. What is there:
//!
//! Any other task stops at [`ASKS_AT`] times its budget, by what was really spent, with one question about it: the task and
//! all below it are held until he answers, and his no ends them (issue 325). What is his:
//!
//! - a pursuit's budget, where it is his ([`Pursuit::is_his`]: named in his yes, typed on the budget page, or accepted on a
//!   card). The pursuit's own calls ask through its own line (`turn/pursuit_step.rs`), its tasks' calls here;
//! - any other task's budget, where he set it on the budget page or accepted it on a card: META `task.sum.<session>`.
//!
//! **What counts against it** is what the task and all below it have spent, and what their calls under way could cost. A
//! budget a task below it holds and has not spent is no spend: it stops nothing.
//!
//! **The question** is the kernel's budget question with `args.call.raise` ([`Raise`]): what goes up, from what, to what. His
//! yes raises exactly that figure (`Kernel::raise_for`), and his no stops the task that asked. The same question stands where a
//! limit asks and a reset to $0 could not make the call fit: a button that cannot help is not offered.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_kernel::{Action, Execution, Kernel, Micros, SessionKind};
use theseus_store::{kinds, NewRecord};

use crate::pursuit::{self, Pursuit};
use crate::store::Store;

/// At how many times its own budget a task stops and asks, where he named no sum.
pub const ASKS_AT: u64 = 2;

/// The META family: `task.sum.<session>`.
const KEY_PREFIX: &str = "task.sum.";

/// The key every call under one conversation takes its turn by while a named sum is judged and the call reserved, so that two
/// tasks cannot each find the same room.
pub(crate) fn turn_key(top: &str) -> String {
    format!("sum:{top}")
}

/// The sum the owner named for the task in `session`, if he did.
pub fn of(store: &Store, session: &str) -> anyhow::Result<Option<Micros>> {
    if let Some(p) = pursuit::read(store, session)?.filter(Pursuit::is_open) {
        return Ok(p.is_his().then_some(p.budget_micros));
    }
    store.get_meta(&format!("{KEY_PREFIX}{session}"))
}

/// The records that make `to` the sum he named for the task in `session`, for the frame that moves its limit: its open
/// pursuit's budget, else its own record.
pub fn set(store: &Store, session: &str, to: Micros) -> anyhow::Result<Vec<NewRecord>> {
    if let Some(mut p) = pursuit::read(store, session)?.filter(Pursuit::is_open) {
        p.set(to);
        return Ok(vec![p.record()?]);
    }
    let key = format!("{KEY_PREFIX}{session}");
    Ok(vec![NewRecord::json(kinds::META, Some(&key), &to)?])
}

/// The task whose sum it is, the sum, and whether it is [`ASKS_AT`] times its budget.
pub(crate) type Sum = (Execution, Micros, bool);

/// A sum that the next call could pass.
#[derive(Debug, Clone)]
pub struct Passed {
    /// The task whose sum it is: the one that calls, or one above it.
    pub of: Execution,
    pub at: Micros,
    pub spent: Micros,
    /// What calls under way hold of it, and what calls cut short may have cost.
    pub owed: theseus_kernel::Owed,
    /// No sum of his: [`ASKS_AT`] times the task's budget.
    pub twice: bool,
}

impl Passed {
    /// What is gone of the sum, or may be.
    pub fn used(&self) -> Micros {
        self.spent.saturating_add(self.owed.total())
    }
}

/// `e` and every execution above it, nearest first.
pub(crate) fn chain(kernel: &Kernel, e: &Execution) -> Vec<Execution> {
    let mut out = vec![e.clone()];
    let mut at = e.parent.clone();
    while let Some(id) = at.take() {
        if out.iter().any(|x| x.id == id) {
            break;
        }
        let Ok(Some(x)) = kernel.execution(&id) else {
            break;
        };
        at.clone_from(&x.parent);
        out.push(x);
    }
    out
}

/// The sums over `e`'s calls, nearest first, each with whether it is [`ASKS_AT`] times a budget and none of his, with the id
/// of the execution at the top.
pub(crate) fn over(
    store: &Store,
    kernel: &Kernel,
    e: &Execution,
) -> anyhow::Result<(String, Vec<Sum>)> {
    let chain = chain(kernel, e);
    let top = chain.last().map_or_else(String::new, |x| x.id.clone());
    let mut out = Vec::new();
    // What a day of his work on himself may cost is its own hard end, and asks nobody (`improve`).
    if crate::improve::is_its(store, kernel, e)? {
        return Ok((top, out));
    }
    for x in chain.into_iter().filter(|x| x.kind == SessionKind::Task) {
        let (his, limit) = (of(store, &x.session_id)?, x.budget.limit_micros);
        let own = kernel.overdraws(&x);
        if let Some(at) = his {
            out.push((x, at, false));
        } else if own && limit > 0 {
            out.push((x, limit.saturating_mul(ASKS_AT), true));
        }
    }
    Ok((top, out))
}

/// The nearest of `sums` that `need` more could pass. A call settles under no lock of ours, so what is owed is read before what
/// is spent: a settle between the two is counted twice and never missed, and a sum that seems passed is read once more.
pub(crate) fn passed(
    kernel: &Kernel,
    sums: Vec<Sum>,
    need: Micros,
) -> anyhow::Result<Option<Passed>> {
    let judged = |of: &Execution, at: Micros, twice: bool| -> anyhow::Result<Option<Passed>> {
        let owed = kernel.owed(of);
        let of = kernel.execution(&of.id)?.unwrap_or_else(|| of.clone());
        let p = Passed {
            at,
            spent: of.budget.spent_micros,
            owed,
            of,
            twice,
        };
        let over = match twice {
            true => p.spent >= at,
            false => p.used().saturating_add(need) > at,
        };
        Ok(over.then_some(p))
    };
    for (of, at, twice) in sums {
        if judged(&of, at, twice)?.is_some() {
            if let Some(p) = judged(&of, at, twice)? {
                return Ok(Some(p));
            }
        }
    }
    Ok(None)
}

/// A budget question whose yes is a raise: what the question's action keeps (`args.call.raise`), so that what he reads is
/// what his yes does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Raise {
    /// The execution whose limit goes up, and to what.
    pub of: String,
    pub to_micros: Micros,
    /// What it may spend now, what it has spent, and what calls under way hold.
    pub at_micros: Micros,
    pub spent_micros: Micros,
    #[serde(default)]
    pub held_micros: Micros,
    /// What calls that were cut short may have cost, which nobody knows.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unknown_micros: Micros,
    /// It is a sum the owner named.
    #[serde(default)]
    pub his: bool,
    /// It is [`ASKS_AT`] times the budget of the task `of`, which is held with all below it until he answers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub twice: bool,
    /// The title of the task above, when the sum is not the asking task's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<String>,
    /// A task asks: his no stops it. A conversation keeps waiting.
    #[serde(default)]
    pub task: bool,
}

fn is_zero(m: &Micros) -> bool {
    *m == 0
}

impl Raise {
    /// The raise a budget question's `call` names, if it does.
    pub fn of_call(call: &Value) -> Option<Self> {
        serde_json::from_value(call.get("raise")?.clone()).ok()
    }

    /// The raise the question `q` asks for.
    pub fn of_question(q: &Action) -> Option<Self> {
        Self::of_call(&q.proposal.as_ref()?.args["call"])
    }
}

/// The sum he says with his yes ("20", "$20"), if he says one; what is no sum, or none that is more than was spent, is no yes
/// to another.
pub(crate) fn said(note: Option<&str>, spent: Micros) -> anyhow::Result<Option<Micros>> {
    let Some(note) = note
        .map(str::trim)
        .filter(|n| n.contains(|c: char| c.is_ascii_digit()))
    else {
        return Ok(None);
    };
    let usd: Option<f64> = note.trim_start_matches('$').parse().ok();
    let to = usd
        .filter(|u| crate::owner_acts::amount_ok(*u))
        .map(theseus_kernel::usd_to_micros);
    let more = to.filter(|to| *to > spent);
    let was = crate::owner_note::money(theseus_kernel::micros_to_usd(spent));
    more.map(Some).ok_or_else(|| {
        anyhow::anyhow!("\"{note}\" is no sum it can go on with: it has spent {was}. Say the whole sum alone, as `20`")
    })
}

/// What a yes lets it spend: [`pursuit::MORE_MICROS`] past what it may spend or has, and always enough for the call that waits,
/// to the next whole dollar.
pub(crate) fn up_to(at: Micros, used: Micros, need: Micros) -> Micros {
    let more = at.max(used).saturating_add(pursuit::MORE_MICROS);
    more.max(used.saturating_add(need)).div_ceil(1_000_000) * 1_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: u64 = 1_000_000;

    #[test]
    fn a_yes_always_gives_room_for_the_call_that_waits() {
        assert_eq!(up_to(3 * D, 0, 5_610_340), 13 * D);
        assert_eq!(up_to(9 * D, 8_900_000, 12 * D), 21 * D);
        assert_eq!(up_to(9 * D, 9_400_000, D), 20 * D);
    }

    #[test]
    fn a_sum_said_with_a_yes_counts_or_is_refused() {
        assert_eq!(said(None, D).unwrap(), None);
        assert_eq!(said(Some("go ahead"), D).unwrap(), None);
        assert_eq!(said(Some(" $20 "), 9 * D).unwrap(), Some(20 * D));
        for no in ["9", "20 dollars", "€20", "0"] {
            assert!(said(Some(no), 9 * D).is_err(), "{no}");
        }
    }

    #[test]
    fn a_named_sum_is_read_back_and_a_pursuits_is_its_budget() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store")).unwrap();
        assert_eq!(of(&store, "ses_reef").unwrap(), None);
        store
            .append(&set(&store, "ses_reef", 5 * D).unwrap())
            .unwrap();
        assert_eq!(of(&store, "ses_reef").unwrap(), Some(5 * D));
        let mut p = Pursuit {
            session: "ses_tide".into(),
            budget_micros: 9 * D,
            his: Some(false),
            ..Default::default()
        };
        store.append(&[p.record().unwrap()]).unwrap();
        assert_eq!(of(&store, "ses_tide").unwrap(), None, "nobody named it");
        store
            .append(&set(&store, "ses_tide", 12 * D).unwrap())
            .unwrap();
        assert_eq!(of(&store, "ses_tide").unwrap(), Some(12 * D));
        p.state = pursuit::State::Ended;
        store.append(&[p.record().unwrap()]).unwrap();
        assert_eq!(of(&store, "ses_tide").unwrap(), None);
    }

    /// The question's own keys are what the protocol's readers of a budget question look for.
    #[test]
    fn a_raise_reads_back_from_its_question_and_in_the_protocol() {
        let r = Raise {
            of: "exe_reef".into(),
            to_micros: 13 * D,
            task: true,
            ..Default::default()
        };
        let call = serde_json::json!({"model": "m", "raise": r});
        assert_eq!(Raise::of_call(&call), Some(r));
        assert_eq!(Raise::of_call(&serde_json::json!({"model": "m"})), None);
        let input = serde_json::json!({"call": call});
        assert_eq!(theseus_protocol::work::raise_in(&input), Some((13.0, true)));
    }
}

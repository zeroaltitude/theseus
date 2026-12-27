//! A sum the owner named, held before a call is made (build 306; `named_sum.rs`), and the one notice of a task whose first
//! call alone could cost more than its budget.

use super::*;
use crate::fact::limits::SpendReached;
use crate::named_sum::{self, Passed, Raise};

impl TurnRunner {
    /// The turn a task's call takes while the sums over it are judged and the call reserved: every task's of one conversation,
    /// whether or not he has named a sum yet, so that two calls cannot both pass one he names in that moment.
    pub(super) fn sum_turn<'a>(t: &Turn<'a>) -> Result<Option<crate::store::SessionLock<'a>>> {
        if t.tc.task.is_none() {
            return Ok(None);
        }
        let Some(e) = t.tc.kernel.execution(t.tc.execution_id)? else {
            return Ok(None);
        };
        let (top, _) = named_sum::over(t.tc.store, t.tc.kernel, &e)?;
        Ok(Some(t.tc.store.lock_task(&named_sum::turn_key(&top))))
    }

    /// The sum the owner named, for this task or one above it, that a call reserving `reserve` could pass. A pursuit's own is
    /// its own line's to ask about ([`Self::pursuit_would_pass`]). A sum that cannot be read lets no call go.
    pub(super) fn sum_passed(t: &Turn<'_>, reserve: Micros) -> Result<Option<Passed>> {
        if t.tc.task.is_none() {
            return Ok(None);
        }
        let Some(e) = t.tc.kernel.execution(t.tc.execution_id)? else {
            return Ok(None);
        };
        let (_, mut sums) = named_sum::over(t.tc.store, t.tc.kernel, &e)?;
        let own = crate::pursuit::read(t.tc.store, t.tc.session_id)?.is_some_and(|p| p.is_open());
        sums.retain(|(x, _)| !(own && x.id == e.id));
        named_sum::passed(t.tc.kernel, sums, reserve)
    }

    /// The raise a question asks for where a reset could not help: his sum (`passed`), or the asking execution's own limit.
    pub(super) fn raise_asked(
        t: &Turn<'_>,
        passed: Option<&Passed>,
        (needed, spent, limit): (Micros, Micros, Micros),
        kept: Kept,
    ) -> Option<Raise> {
        let task = t.tc.task.is_some();
        let Some(p) = passed else {
            let r = Raise {
                of: t.tc.execution_id.into(),
                to_micros: named_sum::up_to(limit, spent.saturating_add(kept.total()), needed),
                at_micros: limit,
                spent_micros: spent,
                held_micros: kept.reserved,
                unknown_micros: kept.unknown,
                task,
                ..Default::default()
            };
            // A reset makes the call fit: that is what is asked, as before.
            return (needed > limit.saturating_sub(kept.total())).then_some(r);
        };
        let above = (p.of.id != t.tc.execution_id).then(|| Self::called(t, &p.of.session_id));
        Some(Raise {
            of: p.of.id.clone(),
            to_micros: named_sum::up_to(p.at, p.used(), needed),
            at_micros: p.at,
            spent_micros: p.spent,
            held_micros: p.owed.in_flight,
            unknown_micros: p.owed.unknown,
            his: true,
            above,
            task,
        })
    }

    /// The task in `session` by its title.
    pub(super) fn called(t: &Turn<'_>, session: &str) -> String {
        (t.tc.store.get_session::<SessionRecord>(session).ok())
            .flatten()
            .and_then(|r| r.title.or(r.label))
            .unwrap_or_else(|| format!("task {}", crate::task::short(session)))
    }

    /// Whether a task's notice about its budget has somewhere to go that is the owner's: a headless daemon has none.
    pub(super) fn tells_him(&self, t: &Turn<'_>) -> bool {
        t.tc.task.is_some()
            && (self.place_rule.owner_dm_bound() || t.tc.outbox.target(t.tc.session_id).is_some())
    }

    /// A task's own notice about its budget, which only notifies: in the owner's notify place (his DM when he has none), with
    /// Stop under it. Whether it was posted there.
    pub(super) fn task_told(t: &Turn<'_>, text: &str) -> Result<bool> {
        let (post, records) = t.tc.outbox.stage_to_operator(
            Some(t.tc.session_id),
            json!({"kind": "notice", "text": text, "pursuit": t.tc.execution_id, "buttons": ["stop"], crate::outbox::ANNOUNCE_KEY: true}),
        )?;
        for r in records {
            t.tc.store.defer(r)?;
        }
        t.tc.posts.lock().unwrap().push(post);
        Ok(true)
    }

    /// Once a task: its first call, planned with `reserve`, could alone cost more than its budget, and it was made. He is told
    /// what the figure is, the most the call can cost, before anything is spent.
    pub(super) fn first_call_told(
        &self,
        t: &mut Turn<'_>,
        session: &SessionRecord,
        reserve: Micros,
    ) -> Result<()> {
        if !self.tells_him(t) {
            return Ok(());
        }
        let Some(e) = t.tc.kernel.execution(t.tc.execution_id)? else {
            return Ok(());
        };
        let limit = e.budget.limit_micros;
        if e.budget.spent_micros > 0 || reserve <= limit || !t.tc.kernel.overdraws(&e) {
            return Ok(());
        }
        // One that asked him about its money before this call has told him already.
        // A pursuit he named no sum for is the same case, at its own budget; one he did is asked about before the call.
        let key = small_key(t.tc.session_id);
        if t.tc.store.get_meta::<bool>(&key)?.unwrap_or(false) {
            return Ok(());
        }
        let hard = t.tc.kernel.config().spend_hard_multiple;
        let pursued =
            crate::pursuit::read(t.tc.store, t.tc.session_id)?.is_some_and(|p| p.is_open());
        let name = Self::called(t, t.tc.session_id);
        let short = crate::task::short(t.tc.session_id);
        let text = small_budget_words(&name, &short, (limit, reserve), (hard, pursued));
        t.tc.store.defer(theseus_store::NewRecord::json(
            theseus_store::kinds::META,
            Some(&key),
            &true,
        )?)?;
        let posted = Self::task_told(t, &text)?;
        t.record(&SpendReached {
            spent: 0,
            limit,
            multiple: 0,
            window_hours: 0,
            lifetime_usd: session.cost_usd,
            posted,
            text: &text,
        });
        Ok(())
    }
}

/// The META key that says he was told, or asked, about the money of the task in `session` before its first call.
pub(super) fn small_key(session: &str) -> String {
    format!("task.small.{session}")
}

/// The notice of a budget one call could pass: what the call could cost, that this is the most and not the price, where the
/// task stops by itself, and how he stops it now.
pub(crate) fn small_budget_words(
    name: &str,
    short: &str,
    (limit, reserve): (Micros, Micros),
    (hard, asks): (u64, bool),
) -> String {
    use crate::owner_note::{detailed, money, note, Kind};
    let d = |m: Micros| money(micros_to_usd(m));
    let how = match asks {
        true => "stops and asks you",
        false => "stops by itself",
    };
    let stop = match hard {
        0 => "Stop ends it now.".to_string(),
        h => format!(
            "It {how} at {}. Stop ends it now.",
            d(limit.saturating_mul(h))
        ),
    };
    detailed(
        &note(
            Kind::Fyi,
            &format!("\"{name}\" began with a small budget of {}", d(limit)),
            &format!(
                "Its first call could cost up to {}. That is the most it can cost, and only what it really costs counts. It goes on.",
                d(reserve)
            ),
            &stop,
        ),
        &[&format!("task {short}"), &format!("`theseus cancel {short}`")],
    )
}

/// The notice that a task has spent its budget, or a multiple of it, and goes on: as a pursuit's
/// (`pursuit_lines::past_budget_words`), but at the most it may spend a task ends, and does not ask.
pub(crate) fn task_spent_words(name: &str, short: &str, r: super::budget_step::Crossing) -> String {
    use crate::owner_note::{detailed, money, note, Kind};
    let d = |m: Micros| money(micros_to_usd(m));
    let title = match r.multiple {
        1 => format!("\"{name}\" has spent its budget of {}", d(r.limit)),
        n => format!(
            "\"{name}\" has spent {n} times its budget of {}",
            d(r.limit)
        ),
    };
    let next = r.limit.saturating_mul(r.multiple + 1);
    let end = r.limit.saturating_mul(r.hard);
    let then = match r.hard {
        0 => format!("You are told again at {}.", d(next)),
        _ if next >= end => format!("It stops by itself at {}.", d(end)),
        _ => format!(
            "You are told again at {}, and it stops by itself at {}.",
            d(next),
            d(end)
        ),
    };
    detailed(
        &note(
            Kind::Fyi,
            &title,
            &format!("It has spent {} and goes on.", d(r.spent)),
            &format!("{then} Stop ends it now."),
        ),
        &[
            &format!("task {short}"),
            &format!("`theseus cancel {short}`"),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::super::budget_step::Crossing;
    use super::*;

    const D: u64 = 1_000_000;

    #[test]
    fn a_small_budget_is_told_as_the_most_and_not_as_a_price() {
        let t = small_budget_words("Tide review", "0a1b2c", (3 * D, 5_610_340), (10, false));
        assert_eq!(
            t,
            "ℹ️ FYI · \"Tide review\" began with a small budget of $3.00\n\
             Its first call could cost up to $5.61. That is the most it can cost, and only what it really costs counts. It goes on.\n\
             It stops by itself at $30.00. Stop ends it now.\n\
             -# Details: task 0a1b2c · `theseus cancel 0a1b2c`"
        );
        assert_eq!(crate::owner_note::jargon(&t), None);
        let asks = small_budget_words("Tide card", "0a1b2c", (3 * D, 5_610_340), (10, true));
        assert!(
            asks.contains("\nIt stops and asks you at $30.00. Stop"),
            "{asks}"
        );
        assert!(!t.contains('?') && crate::owner_note::is_headed(&t));
    }

    #[test]
    fn a_spent_budget_says_it_goes_on_and_where_it_ends() {
        let at = |multiple, spent, hard| {
            let r = Crossing {
                spent,
                limit: 3 * D,
                multiple,
                window_ms: 0,
                hard,
            };
            task_spent_words("Tide review", "0a1b2c", r)
        };
        let first = at(1, 3_200_000, 10);
        assert!(
            first.contains("\"Tide review\" has spent its budget of $3.00\nIt has spent $3.20 and goes on.\nYou are told again at $6.00, and it stops by itself at $30.00. Stop ends it now."),
            "{first}"
        );
        assert!(at(9, 28 * D, 10).contains("has spent 9 times its budget of $3.00"));
        assert!(at(9, 28 * D, 10).contains("goes on.\nIt stops by itself at $30.00. Stop"));
        assert!(at(12, 37 * D, 0).contains("You are told again at $39.00. Stop"));
        assert_eq!(crate::owner_note::jargon(&first), None);
    }
}

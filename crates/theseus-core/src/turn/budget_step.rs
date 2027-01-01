//! A task's limits that notify (theseus-usei; the owner, 2026-10-07: "for
//! tasks and tokens, we need to notify, not restrict"). With `[kernel]
//! spend_limit_mode = "notify"`, the default, a call past the session's
//! spend limit goes out (`Kernel::overdraws`), and the loop whose call took
//! the spend to the limit, or past a multiple of it, posts one notice to the
//! session's place; with `[profiles.*] on_max_loops = "notify"`, the loop
//! that reaches `max_loops`, or a multiple of it, does, and the turn goes on.
//! Each notice says what was reached, the spend or loops so far, and how to
//! stop the work, and is a ledger row and a narrative line. Its post and its
//! row ride in the turn's next frame, so a notice adds no frame, and a loop
//! that reaches nothing reads the execution twice and writes nothing more.
//!
//! What bounds a stuck loop under notify is the owner (each multiple's
//! notice, `/stop` or `theseus stop`, and the cockpit's Stop), and the hard
//! multiple (`[kernel] spend_limit_hard_multiple`, 10: the kernel refuses a
//! call whose reservation would pass it, theseus-jse4), which ends the turn.
//! A multiple is noticed at the check after the settle that crossed it: each
//! loop's start and its call's settle, whatever the call's outcome, against
//! the spend the last check saw (`SpendMarks`).
//!
//! A pursuit's budget has a notice of its own (`pursuit_step.rs`,
//! `pursuit_told`), in the owner's notify place.

use super::*;
use crate::config::MaxLoopsMode;
use crate::fact::limits::{LoopsReached, SpendReached};

/// The failure's class when the hard multiple refused a call (theseus-jse4).
pub const HARD_STOP_CLASS: &str = "spend_hard_stop";

/// Each execution's spend, and the limit it was judged against, at its last
/// check, in memory (theseus-jse4): a multiple crossed by a settle outside a
/// loop's own call (a task's carry, a call between two checks) is noticed at
/// the next check, never skipped to the next multiple. A start begins with
/// none: an execution's first check marks it. A limit that moved since the
/// mark (a task's budget raised or lowered, issue 90) re-arms the notices:
/// the next check judges the whole spend against the new limit, so a spend
/// already past a lowered limit is noticed once, and a raised one is noticed
/// at its new multiples.
#[derive(Debug, Default)]
pub struct SpendMarks(std::sync::Mutex<std::collections::HashMap<String, (Micros, Micros)>>);

impl SpendMarks {
    /// Mark `id` at `spent` against `limit`: the spend it was marked at
    /// before, if it was, and none when that was under another limit.
    fn swap(&self, id: &str, spent: Micros, limit: Micros) -> Option<Micros> {
        let mut m = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        m.insert(id.to_string(), (spent, limit))
            .map(|(was, under)| if under == limit { was } else { 0 })
    }
}

impl TurnRunner {
    /// Before a loop's call and at each settle, when the execution's limit
    /// notifies: when the spend passed the limit, or a multiple of it, since
    /// the last check, one notice for the highest multiple reached. Never
    /// one per call: a check that crosses no multiple says nothing, and one
    /// comparison is all it adds.
    pub(super) fn spend_checked(&self, t: &mut Turn<'_>, session: &SessionRecord) -> Result<()> {
        self.day_warned(t)?;
        let Some(e) = t.tc.kernel.execution(t.tc.execution_id)? else {
            return Ok(());
        };
        if e.parent.is_some() {
            crate::routine::month_checked((t.tc.kernel, t.tc.store, &self.outbox), &e)?;
        }
        if !t.tc.kernel.overdraws(&e) {
            return Ok(());
        }
        // A pursuit's budget is told in words of its own, once a multiple whatever restarts (build 304).
        if t.tc.task.is_some() && Self::pursuit_told(t, &e, session) {
            return Ok(());
        }
        // A conversation's limit counts its spend in the window (issue 75),
        // which falls as spend ages out: the least it held since the last
        // check re-arms each multiple it fell below. A window not read yet
        // (the start's rebuild) is judged at no check, and marks none.
        let k = t.tc.kernel;
        let Some(seen) = k.notice_spend(&e) else {
            return Ok(());
        };
        let (spent, limit) = (seen.spent, e.budget.limit_micros);
        let Some(before) = self.spend_marks.swap(&e.id, spent, limit) else {
            return Ok(());
        };
        let from = seen.low.map_or(before, |low| low.min(before));
        let Some(multiple) = crossed(from, spent, limit) else {
            return Ok(());
        };
        let window_ms = k.limit_window_ms(&e);
        let crossing = Crossing {
            spent,
            limit,
            multiple,
            window_ms,
            hard: k.config().spend_hard_multiple,
        };
        // A task's budget is told where a pursuit's is, his notify place, with Stop under it (build 306).
        let to_him = self.tells_him(t);
        let (text, posted) = match to_him {
            true => {
                let short = crate::task::short(t.tc.session_id);
                let text =
                    sum_step::task_spent_words(&Self::called(t, t.tc.session_id), &short, crossing);
                let posted = Self::task_told(t, &text)?;
                (text, posted)
            }
            false => {
                let text = spend_notice(&Self::who(t), crossing, t.tc.session_id);
                let posted = self.notice(t, &text)?;
                (text, posted)
            }
        };
        t.record(&SpendReached {
            spent,
            limit,
            multiple,
            window_hours: window_ms / 3_600_000,
            lifetime_usd: session.cost_usd + t.cost.unwrap_or(0.0),
            posted,
            text: &text,
        });
        Ok(())
    }

    /// What a budget question keeps of the call that asked it (`args.call`):
    /// its profile, model and output cap; and, for a burn-rate pause
    /// (theseus-9e02), the `brake` that makes it one: the window's spend, the
    /// line, and the window's length.
    pub(super) fn budget_call(t: &mut Turn<'_>) -> Value {
        let mut call = json!({"profile": t.target.profile, "model": t.target.model, "max_output_tokens": t.target.max_tokens, "turn_id": t.tc.turn_id});
        if let Some(b) = t.braked.take() {
            call["brake"] = json!({
                "spent_usd": micros_to_usd(b.spent),
                "line_usd": micros_to_usd(b.line),
                "window_minutes": theseus_kernel::day_ceiling::BURN_WINDOW_MS / 60_000,
            });
        }
        call
    }

    /// A loop's call the hard multiple refused (theseus-jse4): nothing was
    /// planned or sent, and the turn ends failed, class `spend_hard_stop`,
    /// which is lasting, so the driver retries nothing; its failure's notice
    /// carries the words to the session's place.
    ///
    /// The owner is told once (issue 163): a task's report, or the failed turn's own notice where he reads it, says it; where
    /// neither does, rule A4's notice is his (theseus-3i6d1).
    pub(super) fn hard_stopped(t: &mut Turn<'_>, h: &theseus_kernel::HardStop) -> Failure {
        t.record(&fact::turn::LoopCut {
            decision: HARD_STOP_CLASS,
        });
        let e = t.tc.kernel.execution(t.tc.execution_id).ok().flatten();
        // The stop may be of what started this task, whose figures those are then (issue 90).
        let own = h.of == t.tc.execution_id;
        let small = own && h.window_ms == 0 && h.spent == 0 && h.held == 0;
        let on = match t.target.profile.as_str() {
            "" => t.target.model.clone(),
            p => p.to_string(),
        };
        let (what, then) = match (small, own) {
            (true, _) => (
                format!(
                    "its budget of {} is too small for one call on {on}, which {}",
                    crate::owner_note::money(micros_to_usd(h.limit)),
                    crate::owner_note::could_cost(micros_to_usd(h.needed))
                ),
                "Nothing was spent.",
            ),
            (false, true) => (h.to_string(), ""),
            (false, false) => (
                format!("what started it is at the most it may spend: {h}"),
                "",
            ),
        };
        let words = format!("{what}. {then}").trim_end().to_string();
        let task = t.tc.task.is_some();
        let told = match task {
            true => {
                e.as_ref().is_some_and(|e| e.reports_to.is_some())
                    || crate::task::is_board_only(t.tc.store, t.tc.session_id)
            }
            // A shared place is told in its own words, which are not his alone to read.
            false => {
                t.tc.class == crate::places::PlaceClass::Private
                    && t.tc.outbox.target(t.tc.session_id).is_some()
            }
        };
        if !told {
            Self::tell_hard_stop(t, h, small, &words);
        }
        Failure {
            class: HARD_STOP_CLASS.into(),
            transient: false,
            usage_unknown: false,
            reason: HARD_STOP_CLASS.into(),
            source: anyhow::anyhow!("{words}"),
        }
    }

    /// Rule A4's notice, once a session.
    fn tell_hard_stop(t: &Turn<'_>, h: &theseus_kernel::HardStop, small: bool, words: &str) {
        let sid = t.tc.session_id;
        let title = (t
            .tc
            .store
            .get_session::<crate::session::SessionRecord>(sid)
            .ok())
        .flatten()
        .and_then(|r| {
            if t.tc.task.is_some() {
                r.title.or(r.label)
            } else {
                r.label.or(r.title)
            }
        });
        let (kind, short) = match t.tc.task {
            Some(_) => ("task", crate::task::short(sid)),
            None => ("conversation", crate::narrative::short(sid)),
        };
        let name = title.unwrap_or_else(|| format!("A {kind}"));
        let title = match small {
            true => format!("{name} stopped before it started"),
            false => format!("{name} stopped at the most it may spend"),
        };
        let then = match t.tc.task {
            Some(_) => "Give it more to go on, or let it go.",
            None => "",
        };
        let mut what = words.to_string();
        if let Some(first) = what.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        t.tc.outbox.notify_rule(
            Some(sid),
            crate::rule_notice::Notice {
                rule: crate::rule_notice::Rule::A4,
                limit_usd: micros_to_usd(h.cap()),
                spent_usd: micros_to_usd(h.spent),
                next_usd: micros_to_usd(h.needed),
                scope: sid,
                said: Some((&title, &what, then)),
                ids: &format!("{kind} {short}"),
                ..crate::rule_notice::Notice::default()
            },
        );
    }

    /// After loop `i` ended and its turn goes on: at `max_loops` loops, and
    /// at each multiple of it, one notice, when the profile's cap notifies.
    pub(super) fn loops_noticed(&self, t: &mut Turn<'_>, i: u32, going_on: bool) -> Result<()> {
        let max = t.target.max_loops.max(1);
        let loops = i + 1;
        if !going_on || t.target.on_max_loops != MaxLoopsMode::Notify || !loops.is_multiple_of(max)
        {
            return Ok(());
        }
        let multiple = loops / max;
        let who = Self::who(t);
        let task = t.tc.task.map(|_| t.tc.execution_id);
        let text = loops_notice(
            &who,
            (loops, max),
            &t.target.profile,
            (t.tc.session_id, task.is_some()),
        );
        let mut body = json!({"kind": "notice", "text": text});
        if let Some(work) = task {
            body[crate::outbox::BESIDE_KEY] = json!(work);
        }
        let posted = self.staged(t, body)?;
        t.record(&LoopsReached {
            loops,
            max_loops: max,
            multiple,
            posted,
            text: &text,
        });
        Ok(())
    }

    /// The task by its name, or the conversation, as a notice's first words.
    pub(super) fn who(t: &Turn<'_>) -> String {
        match t.tc.task {
            Some(_) => (t.tc.store)
                .get_session::<crate::session::SessionRecord>(t.tc.session_id)
                .ok()
                .flatten()
                .and_then(|r| r.title.or(r.label))
                .map_or_else(|| "This task".to_string(), |n| format!("*{n}*")),
            None => "This conversation".to_string(),
        }
    }

    /// The notice's post to the session's place, staged for the turn's next
    /// frame, as a budget question's card is; whether it has a place.
    pub(super) fn notice(&self, t: &mut Turn<'_>, text: &str) -> Result<bool> {
        self.staged(t, json!({"kind": "notice", "text": text}))
    }

    fn staged(&self, t: &mut Turn<'_>, body: serde_json::Value) -> Result<bool> {
        let Some(target) = self.outbox.target(t.tc.session_id) else {
            return Ok(false);
        };
        let (post, records) =
            self.outbox
                .stage(t.tc.session_id, t.tc.execution_id, &target, body)?;
        for r in records {
            t.tc.store.defer(r)?;
        }
        t.tc.posts.lock().unwrap().push(post);
        Ok(true)
    }
}

/// The highest multiple of `limit` that a spend going from `before` to
/// `after` reached, when it reached one it had not: `Some(1)` as it reaches
/// the limit, `Some(2)` at twice it.
pub(crate) fn crossed(before: Micros, after: Micros, limit: Micros) -> Option<u64> {
    if limit == 0 {
        return None;
    }
    let (was, now) = (before / limit, after / limit);
    (now > was && now >= 1).then_some(now)
}

/// What a notice of the spend limit reports.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Crossing {
    /// The spend the limit counts: in the window, or the whole spend.
    pub spent: Micros,
    pub limit: Micros,
    pub multiple: u64,
    /// The limit's window (issue 75); 0 counts the whole spend.
    pub window_ms: u64,
    /// `[kernel] spend_limit_hard_multiple`; 0 never stops.
    pub hard: u64,
}

/// A notice's words (issue 163): what was spent, that the work goes on, when it would stop, and how he stops it now; the
/// settings last.
pub(crate) fn spend_notice(who: &str, r: Crossing, session_id: &str) -> String {
    let d = |m: Micros| crate::owner_note::money(micros_to_usd(m));
    let over = match r.window_ms {
        0 => String::new(),
        86_400_000 => " in the last day".to_string(),
        w => format!(" in the last {}", theseus_kernel::window_words(w)),
    };
    let who = match r.window_ms {
        0 => who,
        _ => "This conversation",
    };
    let past = match r.multiple {
        1 => format!("past its {} limit", d(r.limit)),
        n => format!("{n} times its {} limit", d(r.limit)),
    };
    let next = format!(
        "You are told again at {}",
        d(r.limit.saturating_mul(r.multiple + 1))
    );
    let stop = match r.hard {
        0 => String::new(),
        h => format!("; it stops by itself at {}", d(r.limit.saturating_mul(h))),
    };
    let said = format!(
        "💵 {who} has spent {}{over}, {past}, and goes on. {next}{stop}. To stop it now: `/stop`, or Stop in the web UI.",
        d(r.spent),
    );
    crate::owner_note::detailed(
        &said,
        &[
            &format!("`theseus stop {session_id}`"),
            "`[kernel] session_limit_usd`, `spend_limit_mode`, `spend_limit_hard_multiple`, `spend_window_hours`",
        ],
    )
}

/// A long turn's words, as [`spend_notice`]'s: what happened, and how he stops it.
pub(crate) fn loops_notice(
    who: &str,
    (loops, max): (u32, u32),
    profile: &str,
    (session_id, task): (&str, bool),
) -> String {
    // `/stop` ends the conversation's own turn, and no task.
    let (stop, command) = match task {
        true => (
            "its Stop in `/tasks`",
            format!("`theseus cancel {}`", crate::task::short(session_id)),
        ),
        false => ("`/stop`", format!("`theseus stop {session_id}`")),
    };
    let said = format!(
        "⏳ {who} is still working on one message: {loops} steps so far, where {max} is usual. It goes on, and you are told \
         again at {}. To stop it now: {stop}, or Stop in the web UI.",
        loops + max,
    );
    crate::owner_note::detailed(
        &said,
        &[&command, &format!("`[profiles.{profile}] on_max_loops`")],
    )
}

/// How the owner stops the work: the CLI, Discord, or the cockpit.
pub(super) fn stop_how(session_id: &str) -> String {
    format!("`theseus stop {session_id}`, `/stop` in its place, or Stop in the cockpit")
}

#[cfg(test)]
mod tests {
    use super::crossed;

    #[test]
    fn a_notice_comes_at_each_multiple_and_never_between() {
        let l = 1_000_000;
        assert_eq!(crossed(0, 999_999, l), None);
        assert_eq!(crossed(999_999, 1_000_000, l), Some(1));
        assert_eq!(crossed(1_000_000, 1_900_000, l), None);
        assert_eq!(crossed(1_900_000, 2_100_000, l), Some(2));
        // One call that passes two multiples says the higher, once.
        assert_eq!(crossed(900_000, 3_100_000, l), Some(3));
        assert_eq!(crossed(5, 10, 0), None);
    }
}

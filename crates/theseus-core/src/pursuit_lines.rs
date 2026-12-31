//! A pursuit's lines to the conversation that opened it (issue 73, Phase 2;
//! `pursuit.rs`): one per change of state, at most one per
//! [`LINE_PACE_MS`](crate::pursuit::LINE_PACE_MS) of the paced kind (an item
//! done); a line that waits on the owner, or ends the pursuit, always goes.
//! Each is a `notice` to the conversation's place that names the task, so the
//! owner's reactions on it act on the task as they do on its other posts, and
//! that names the controls it carries (`buttons`), which the Discord binding
//! draws as buttons that hold the task's id, so they work after a restart.
//!
//! **The budget's notice** ([`past_budget_words`], build 304) is no line of the
//! conversation: an FYI in his notify place, at the budget and at each further
//! multiple of it, the work going on. **What it waits for** when it stopped at
//! the most it may spend is [`spent_words`].

use serde_json::json;
use theseus_kernel::{micros_to_usd, Micros};

use crate::outbox::Outbox;
use crate::owner_note::money;
use crate::pursuit::{line, Bound, BoundOf, Line, Pursuit, LINE_PACE_MS};
use crate::store::Store;

/// Whether line `l` of `p` may go at `now_ms`: a paced one only once the pace
/// has passed since the last.
pub fn may_say(p: &Pursuit, l: &Line<'_>, now_ms: u64) -> bool {
    !l.paced() || now_ms.saturating_sub(p.line_ms) >= LINE_PACE_MS
}

/// The post of line `l` of `p`: a `notice` that names its task's work
/// (`exe_…`), which a reaction on it acts on, and is `quiet` unless it waits on
/// the owner or ends the pursuit.
pub fn body(p: &Pursuit, l: &Line<'_>) -> serde_json::Value {
    let mut body = json!({
        "kind": "notice",
        "text": line(p, l),
        "pursuit": p.execution,
        "quiet": l.quiet(),
        "buttons": l.controls(),
    });
    // What waits on him, and an end that is no success, stays in the conversation.
    let only_tells = match l {
        Line::Waits(_) => false,
        Line::Ended(how) => *how == crate::pursuit::ended_words("done"),
        _ => true,
    };
    if only_tells {
        body[crate::outbox::BESIDE_KEY] = json!(p.execution);
    }
    body
}

fn usd(m: Micros) -> String {
    money(micros_to_usd(m))
}

/// What a restart left unknown of `guessed`, said apart from what was spent: never as if it were a known cost.
fn guess_words(guessed: Micros) -> String {
    match guessed {
        0 => String::new(),
        g => format!(
            " Up to {} of that is a guess: a restart cut a call short, and that is the most it can have cost.",
            usd(g)
        ),
    }
}

/// The notice that `p` has spent `multiple` times its budget and goes on: how much, when he hears of it again, where it
/// stops by itself (`bound`), and how to stop it now.
pub fn past_budget_words(
    p: &Pursuit,
    (spent, guessed): (Micros, Micros),
    multiple: u64,
    bound: Option<Bound>,
) -> String {
    let budget = usd(p.budget_micros);
    let title = match multiple {
        1 => format!("\"{}\" has spent its budget of {budget}", p.title),
        n => format!("\"{}\" has spent {n} times its budget of {budget}", p.title),
    };
    let next = p.budget_micros.saturating_mul(multiple + 1);
    let then = match bound {
        Some(b) if next >= b.at => format!("It stops and asks you at {}.", usd(b.at)),
        Some(b) => format!(
            "You are told again at {}, and it stops and asks you at {}.",
            usd(next),
            usd(b.at)
        ),
        None => format!("You are told again at {}.", usd(next)),
    };
    let short = p.short();
    crate::owner_note::detailed(
        &crate::owner_note::note(
            crate::owner_note::Kind::Fyi,
            &title,
            &format!(
                "It has spent {} and goes on.{}",
                usd(spent),
                guess_words(guessed)
            ),
            &format!("{then} Stop ends it now."),
        ),
        &[
            &format!("task {short}"),
            &format!("`theseus cancel {short}`"),
        ],
    )
}

/// What was spent, what of it is a guess, and what is owed besides (`Kernel::owed`).
pub type Spend = (Micros, Micros, theseus_kernel::Owed);

/// What `p` waits for when it stopped at `b`, the most it may spend: the figures, what is spent apart from what is only held,
/// and what each answer does.
pub fn spent_words(p: &Pursuit, b: &Bound, (spent, guessed, owed): Spend) -> String {
    let (s, at) = (usd(spent), usd(b.at));
    let mut more_owed = Vec::new();
    if owed.in_flight > 0 {
        more_owed.push(format!(
            "calls under way in its tasks could cost up to {} more",
            usd(owed.in_flight)
        ));
    }
    if owed.unknown > 0 {
        more_owed.push(format!(
            "a call that was cut short may have cost up to {}, which nobody knows",
            usd(owed.unknown)
        ));
    }
    let close = match (spent < b.at, more_owed.is_empty()) {
        (true, true) => ", and its next step could pass that".to_string(),
        (true, false) => format!(
            "; {}, and with its next step that could pass it",
            more_owed.join(", and ")
        ),
        (false, _) => String::new(),
    };
    let has = match b.of {
        BoundOf::His => format!("it has spent {s} of the {at} you allowed it{close}."),
        BoundOf::Budget => format!("it has spent {s} of its budget of {at}{close}."),
        BoundOf::Times(n) => {
            format!("it has spent {s} of the {at} it may spend, {n} times its budget{close}.")
        }
    };
    let more = p.more(b, spent);
    let to = match b.of {
        BoundOf::His | BoundOf::Budget => more,
        BoundOf::Times(n) => more.saturating_mul(n),
    };
    format!(
        "{has}{} Go on lets it spend up to {}; Stop ends it.",
        guess_words(guessed),
        usd(to)
    )
}

/// Post line `l` of `p` to its conversation's place, when it has one. A post
/// that fails is logged: the pursuit's record and rows hold what happened.
pub fn stage(outbox: &Outbox, _store: &Store, p: &Pursuit, l: &Line<'_>) {
    if let Err(e) = outbox.post_for(&p.conversation, "", body(p, l)) {
        tracing::warn!(error = %format!("{e:#}"), session = %p.session,
            "a pursuit's line was not posted");
    }
}

/// The line of a pursuit a cancel ended (`pursuit::abandoned`): done when its
/// conversation closed it so, else stopped. Nothing for any other task.
pub fn stopped(outbox: &Outbox, store: &Store, p: Option<&Pursuit>) {
    if let Some(p) = p {
        let how = p.ended.as_deref().unwrap_or("abandoned");
        stage(
            outbox,
            store,
            p,
            &Line::Ended(crate::pursuit::ended_words(how)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line that only tells him goes beside his conversation. One that waits on him, and one of an end that is no
    /// success, stays in it.
    #[test]
    fn only_a_line_that_asks_nothing_goes_beside_the_conversation() {
        let p = Pursuit {
            execution: "exe_tide".into(),
            ..Default::default()
        };
        let ended = |how| Line::Ended(crate::pursuit::ended_words(how));
        for (l, beside) in [
            (Line::Opened { asks: false }, true),
            (Line::Opened { asks: true }, true),
            (Line::Item, true),
            (Line::Resumed, true),
            (ended("done"), true),
            (Line::Waits("Keep going, or stop?"), false),
            (ended("failed"), false),
            (ended("abandoned"), false),
        ] {
            let b = body(&p, &l);
            assert_eq!(b["beside"] == "exe_tide", beside, "{l:?}");
        }
    }

    #[test]
    fn an_item_line_waits_for_the_pace_and_the_others_do_not() {
        let p = Pursuit {
            line_ms: 1_000_000,
            ..Default::default()
        };
        let soon = 1_000_000 + LINE_PACE_MS - 1;
        assert!(!may_say(&p, &Line::Item, soon));
        assert!(may_say(&p, &Line::Item, soon + 1));
        assert!(may_say(&p, &Line::Waits("Keep going, or stop?"), soon));
        assert!(may_say(&p, &Line::Ended("is done"), soon));
    }

    /// The post's flags, for each kind of line: only waiting and ending ping.
    #[test]
    fn only_a_line_that_waits_or_ends_pings() {
        let p = Pursuit {
            execution: "exe_tide".into(),
            ..Default::default()
        };
        for (l, quiet) in [
            (Line::Opened { asks: false }, true),
            (Line::Item, true),
            (Line::Resumed, true),
            (Line::Waits("Keep going, or stop?"), false),
            (Line::Ended("is done"), false),
        ] {
            let b = body(&p, &l);
            assert_eq!(
                (b["kind"].as_str(), b["quiet"].as_bool()),
                (Some("notice"), Some(quiet)),
                "{l:?}"
            );
            assert_eq!(b["pursuit"], "exe_tide");
            assert_eq!(b["buttons"], json!(l.controls()), "{l:?}");
        }
    }

    fn tide(budget: u64) -> Pursuit {
        Pursuit {
            session: "ses_01a2b654be9476ae8c02563e47tide01".into(),
            title: "Tide card".into(),
            budget_micros: budget,
            ..Default::default()
        }
    }

    const D: u64 = 1_000_000;

    /// When it goes on: what was spent, when he hears again, where it stops by itself, and how to stop it. No
    /// question, nothing to look up before the details.
    #[test]
    fn a_budget_that_only_notifies_says_so_and_asks_nothing() {
        let ten = Some(Bound {
            at: 100 * D,
            of: BoundOf::Times(10),
        });
        let p = tide(10 * D);
        let first = past_budget_words(&p, (10_420_000, 0), 1, ten);
        assert_eq!(
            first,
            format!(
                "ℹ️ FYI · \"Tide card\" has spent its budget of $10.00\n\
                 It has spent $10.42 and goes on.\n\
                 You are told again at $20.00, and it stops and asks you at $100. Stop ends it now.\n\
                 -# Details: task {0} · `theseus cancel {0}`",
                p.short()
            )
        );
        let ninth = past_budget_words(&p, (93 * D, 4_411_912), 9, ten);
        assert!(
            ninth.contains("has spent 9 times its budget of $10.00"),
            "{ninth}"
        );
        assert!(
            ninth.contains("goes on. Up to $4.41 of that is a guess: a restart cut a call short"),
            "{ninth}"
        );
        assert!(
            ninth.contains("\nIt stops and asks you at $100. Stop"),
            "{ninth}"
        );
        let endless = past_budget_words(&p, (21 * D, 0), 2, None);
        assert!(
            endless.contains("You are told again at $30.00. Stop ends"),
            "{endless}"
        );
        for t in [first, ninth, endless] {
            assert!(crate::owner_note::is_headed(&t), "{t}");
            assert_eq!(crate::owner_note::jargon(&t), None, "{t}");
            assert!(
                !t.contains('?') && t.matches("Stop ends").count() == 1,
                "{t}"
            );
        }
    }

    /// When it waits: what for, and each answer once, with what it does.
    #[test]
    fn a_limit_that_asks_says_each_answer_once() {
        let words = |b: Bound, budget, spent, guessed| {
            let p = tide(budget);
            line(
                &p,
                &Line::Waits(&spent_words(&p, &b, (spent, guessed, Default::default()))),
            )
        };
        let his = Bound {
            at: 40 * D,
            of: BoundOf::His,
        };
        let short = tide(D).short();
        assert_eq!(
            words(his, 40 * D, 39_100_000, 0),
            format!(
                "✋ {short} \"Tide card\" waits on you: it has spent $39.10 of the $40.00 you allowed it, and its next \
                 step could pass that. Go on lets it spend up to $50.00; Stop ends it."
            )
        );
        let past = words(his, 40 * D, 41 * D, 4_411_912);
        assert!(
            past.contains(
                "it has spent $41.00 of the $40.00 you allowed it. Up to $4.41 of that is a guess"
            ),
            "{past}"
        );
        let p = tide(9 * D);
        let nine = Bound {
            at: 9 * D,
            of: BoundOf::His,
        };
        assert_eq!(
            spent_words(
                &p,
                &nine,
                (
                    3_040_000,
                    0,
                    theseus_kernel::Owed {
                        in_flight: 5_610_340,
                        unknown: 0
                    }
                )
            ),
            "it has spent $3.04 of the $9.00 you allowed it; calls under way in its tasks could cost up to $5.61 more, and \
             with its next step that could pass it. Go on lets it spend up to $19.00; Stop ends it."
        );
        let ten = Bound {
            at: 100 * D,
            of: BoundOf::Times(10),
        };
        let hard = words(ten, 10 * D, 98 * D, 0);
        assert!(
            hard.contains("it has spent $98.00 of the $100 it may spend, 10 times its budget, and its next step")
                && hard.contains("up to $200; Stop"),
            "{hard}"
        );
        for t in [past, hard] {
            assert_eq!(
                (t.matches("Go on").count(), t.matches("Stop").count()),
                (1, 1),
                "{t}"
            );
        }
    }
}

//! Every notice Theseus sends the owner unasked, read through once with one question in mind: does it say what happened and what
//! he can do, in words a person uses, before anything he would have to look up (issue 163)? `THESEUS_NOTICE_BOOK=<file>` writes
//! them all out, for him to read. The Discord binding's own are in its `tests_owner_note.rs`.

use crate::owner_note::{is_headed, jargon};

/// A rule's notice each, for a routine day.
fn rules() -> Vec<(String, String)> {
    use crate::rule_notice::{text, Notice, RULES};
    (RULES.iter())
        .filter(|r| !crate::rule_notice::EXEMPT.iter().any(|(e, _)| *e == r.rule))
        .map(|r| {
            let t = text(&Notice {
                rule: r.rule,
                limit_usd: 2.0,
                spent_usd: 1.9,
                next_usd: 0.41,
                name: "Tide check",
                ..Notice::default()
            });
            (format!("rule {}", r.id), t)
        })
        .collect()
}

fn past_budget() -> String {
    let p = crate::pursuit::Pursuit {
        session: "ses_reef".into(),
        title: "Chart the reef".into(),
        budget_micros: 10_000_000,
        ..Default::default()
    };
    let bound = crate::pursuit::Bound {
        at: 100_000_000,
        of: crate::pursuit::BoundOf::Times(10),
    };
    crate::pursuit_lines::past_budget_words(&p, (31_200_000, 4_411_912), 3, Some(bound))
}

fn turns() -> Vec<(&'static str, String)> {
    use crate::turn::budget_step::{loops_notice, spend_notice, Crossing};
    let crossing = |window_ms| Crossing {
        spent: 2_100_000,
        limit: 1_000_000,
        multiple: 2,
        window_ms,
        hard: 10,
    };
    let failing = crate::session::Failing {
        class: "overloaded".into(),
        turns: 1,
        lasting: 0,
        noticed: true,
        parked: false,
        since_ms: 0,
    };
    vec![
        (
            "a conversation past its limit",
            spend_notice("This conversation", crossing(86_400_000), "ses_reef"),
        ),
        (
            "a task past its budget",
            spend_notice("*Chart the reef*", crossing(0), "ses_reef"),
        ),
        ("a pursuit past its budget", past_budget()),
        (
            "a long turn",
            loops_notice("*Chart the reef*", (50, 50), "sonnet", ("ses_reef", true)),
        ),
        (
            "a long turn of a conversation",
            loops_notice("This conversation", (50, 50), "sonnet", ("ses_reef", false)),
        ),
        (
            "a turn that repeats itself",
            crate::turn::repeat_step::words(
                "*Chart the reef*",
                6,
                "fs.write",
                "`theseus stop ses_reef`",
            ),
        ),
        (
            "nothing to try again",
            crate::turn::noop_step::nothing_to_retry("end_turn", &failing),
        ),
        (
            "persona too long",
            crate::turn::persona_step::over_cap_text("Wren", "/p/SOUL.md", 5_000, 2_000),
        ),
        (
            "a key used by a task",
            crate::toolrun::key_told::words("ses_reef", "the GitHub token"),
        ),
        (
            "the index missed a write",
            crate::ledger_gap::notice_text(&theseus_protocol::LedgerGap {
                since_ms: 1_790_000_000_000,
                batches_since: 2,
                reason: "no space left on device".into(),
            }),
        ),
        (
            "no more labels today",
            crate::judge::notice::paused_text("31 label notices today", true),
        ),
    ]
}

fn own_work() -> Vec<(&'static str, String)> {
    use crate::rsi::backlog::attempts::{notice, Try};
    use crate::rsi::join::{install, moved, root_install, stopped_planted, unreviewable, verify};
    let tried = [Try {
        at_ms: 1,
        why: "its test failed".into(),
    }];
    let not = install::NotInstalled {
        why: "the service's file is the administrator's".into(),
        target: "/srv/target".into(),
        step: "sudo install".into(),
    };
    let b = "self/2026-10-20-lsp-timeouts";
    vec![
        (
            "gave up after its tries",
            notice("tsk_1", "Turns fail with timeout", &tried, 3),
        ),
        (
            "reworking a change",
            moved::moved_card(b, "tsk_1", "it conflicts with main in same.txt"),
        ),
        (
            "could not be reviewed",
            unreviewable::card(b, "tsk_1", "invalid_request", 3, "bad request"),
        ),
        (
            "could not be proved",
            stopped_planted::card(b, "tsk_1", 3, "the runner did not start", "no such file"),
        ),
        (
            "done, not installed",
            verify::not_installed_notice(
                (b, "tsk_1", crate::fact::rsi_install::Way::Main),
                "4a1c9e0b77aa55",
                &not,
            ),
        ),
        (
            "came back on another build",
            verify::mismatch_notice(
                b,
                crate::fact::rsi_install::Way::Main,
                "4a1c9e0b77aa55",
                Some("99aa00bb11"),
            ),
        ),
        (
            "done, not installed: the helper",
            root_install::not_in(
                "code questions time out less",
                "It could not be built for the install.",
                &["commit 4a1c"],
            ),
        ),
        (
            "waits for the machine",
            crate::rsi::tree::wait_notice_for_test(b, "2 other trees compile"),
        ),
        ("the near end of a sweep", {
            use crate::sweep_notice::{words, Stage, SweepId};
            words(
                SweepId::People.sweep(),
                Stage::Near,
                5_000_000,
                4_100_000,
                200_000,
                "",
            )
        }),
        ("the end of a sweep", {
            use crate::sweep_notice::{words, Stage, SweepId};
            words(
                SweepId::Card.sweep(),
                Stage::Stopped,
                5_000_000,
                4_900_000,
                200_000,
                "",
            )
        }),
        ("a line passed in one step, several times over", {
            let o = crate::rule_notice::Over {
                what: "Today's self-improvement",
                scope: "2026-11-03",
                key: "[self.budget] day_usd",
                line: 30_000_000,
                spent: 95_000_000,
                stop: 150_000_000,
            };
            crate::rule_notice::over_text(&o, 0, 3)
        }),
    ]
}

/// The lists, whose lines each name their item by its id, for the word that changes it.
/// And the owner's own words, to the letter (`tests_onto_notice.rs`): only their head is read here.
const LISTS: [&str; 7] = [
    "ontology mint card",
    "ontology ask card",
    "self backlog night",
    "weekly self digest",
    "self notice",
    "posted digest",
    "narrowed policy card",
];

#[test]
fn every_notice_says_first_what_happened_in_plain_words() {
    let mut book: Vec<(String, String)> = (crate::tests_owner_note::families().into_iter())
        .chain(turns())
        .chain(own_work())
        .map(|(n, t)| (n.to_string(), t))
        .collect();
    book.extend(rules());
    assert!(book.len() > 65, "{}", book.len());
    let mut bad = Vec::new();
    for (name, text) in &book {
        let head: String = text.lines().take(2).collect::<Vec<_>>().join("\n");
        let read = match LISTS.contains(&name.as_str()) {
            true => &head,
            false => text,
        };
        if let Some(w) = jargon(read) {
            bad.push(format!("{name}: {w:?} in {text:?}"));
        }
        // One that has a head has a whole one.
        if text.contains(" · ") && text.starts_with(['ℹ', '✋', '❓', '⚠']) && !is_headed(text)
        {
            bad.push(format!("{name}: no head: {text:?}"));
        }
        if !name.starts_with("rule D") && text.lines().count() > 14 {
            bad.push(format!("{name}: too long: {text:?}"));
        }
    }
    if let Ok(p) = std::env::var("THESEUS_NOTICE_BOOK") {
        std::fs::write(p, serde_json::to_string_pretty(&book).unwrap()).unwrap();
    }
    assert!(bad.is_empty(), "{}", bad.join("\n\n"));
}

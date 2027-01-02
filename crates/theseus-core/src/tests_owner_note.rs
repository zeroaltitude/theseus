//! Every message Theseus sends the owner unasked starts with a kind and a
//! title, then a hint at what triggered it (theseus-x8b9k): one fixture per
//! family, through its producer's text function. The Discord binding's own
//! families are its `tests_owner_note.rs`.

use crate::owner_note::is_headed;

/// Turn warnings, spend and AWS, Google, and personas.
fn spend_families() -> Vec<(&'static str, String)> {
    let reached = theseus_kernel::Reached {
        pending: false,
        day: "2026-10-22".into(),
        limit: 5_000_000,
        spent: 5_000_000,
        held: 0,
        needed: 1,
        turns_at_ms: 0,
        turns_at: "2026-10-23 00:00".into(),
        since: None,
        runaway: false,
    };
    let ceiling = crate::day_ceiling::notice_text(&reached, "turn");
    let runaway_day = crate::day_ceiling::runaway_text(&reached, "turn");
    let warning = crate::day_ceiling::warning_text(
        &theseus_kernel::Warning {
            day: "2026-10-22".into(),
            level: 1,
            limit: 5_000_000,
            step: 1,
            spent: 6_000_000,
            runaway: 0,
            turns_at: "2026-10-23 00:00".into(),
        },
        "`theseus stop`",
    );
    let aws_month = crate::aws::month_warn::warning_text("111122223333", 9_000, 8_000, 10_000);
    let hands_hour = crate::aws::hands::watch::words(&crate::aws::hands::watch::HourAlert {
        account: "111122223333",
        hour_start_ms: 0,
        micros: 3_000_000,
        line_micros: 2_000_000,
        groups: 1,
    });
    let hands_runaway = crate::aws::hands::runaway::entered(&crate::aws::hands::runaway::Runaway {
        account: "111122223333".into(),
        line: crate::aws::hands::runaway::Line::Hour,
        micros: 30_000_000,
        asked_micros: 0,
        line_micros: 2_000_000,
        factor: 10.0,
        since_ms: 0,
        until_ms: 3_600_000,
        at_ms: 0,
    });
    let google = crate::google::tend::lapse_text("wren@example.com");
    let settings = crate::aws::durable::told::stay_text(
        "theseus.toml (it does not parse: line 3, column 5: invalid key; the copy before it stands)",
    );
    let persona = crate::turn::persona_step::missing_text("wren", "/p/SOUL.md", "denied");
    vec![
        ("day ceiling", ceiling),
        ("settings not in the backup", settings),
        (
            "backup behind",
            crate::aws::durable::told::behind_text(
                0,
                "failing",
                "s3 PutObject: AccessDenied (HTTP 403)",
            ),
        ),
        (
            "backup runs again",
            crate::aws::durable::told::again_text(0),
        ),
        ("day runaway line", runaway_day),
        ("day warning", warning),
        ("AWS month warning", aws_month),
        ("AWS hands hour alert", hands_hour),
        ("AWS hands runaway", hands_runaway),
        ("Google lapse", google),
        ("persona file missing", persona),
    ]
}

/// Initiative, the ontology, Jev, routines and watches, and the DM's cards.
fn card_families() -> Vec<(&'static str, String)> {
    let morning = crate::initiative::speak::headed("morning", "Good morning: 2 tasks ended.");
    let digest = crate::initiative::digest::posted_text("◆ 2 reported\n📋 task a: done");
    let minted = crate::judge::onto::words::minted_text(
        Some("harbour notes"),
        "topic",
        &["harbour".into(), "tides".into()],
        0.9,
        "jdg_1",
    );
    let onto_ask = crate::judge::onto::words::ask_text(&crate::judge::onto::words::Asked {
        title: Some("harbour notes"),
        kind: "topic",
        name: Some("harbour"),
        known: true,
        how: Some("theseus ontology member ses_1 +c"),
        confidence: 0.6,
    });
    let paused = crate::judge::notice::paused_text("more than 30 notices today", false);
    let routine = crate::rpc::routines_watch::routine_note("✗ Tide check failed: a timeout");
    let routine_month =
        crate::routine::month_spent_text("Tide check", (1.0, 10.0), 0.2, 0.5, "ab12cd");
    let watch = crate::watch::run::notice_text(
        &theseus_kernel::ProbeVerdict::Met { turn: false },
        "the deploy landed",
        "👁 the deploy landed → MERGED",
    );
    let retraction = crate::retract::card_text(
        "the tide is at 5",
        "wrong date",
        &[],
        &crate::scrub::Cuts::none(),
    );
    let new_persona = crate::personas::note::text("pilot", "Pilot", "the CLI", 2000);
    let moved =
        crate::personas::migrate::note_text(&["alder", "brook"], &["cinder: /p/runbook.md".into()]);
    vec![
        ("new persona card", new_persona),
        ("personas moved note", moved),
        ("morning note", morning),
        ("posted digest", digest),
        ("ontology mint card", minted),
        ("ontology ask card", onto_ask),
        ("Jev notices paused", paused),
        ("routine failed", routine),
        ("routine month spent", routine_month),
        ("watch notice", watch),
        ("retraction card", retraction),
    ]
}

pub(crate) fn families() -> Vec<(&'static str, String)> {
    let mut all = spend_families();
    all.extend(card_families());
    all
}

/// The key test: each in-scope family's first line is a kind tag and a
/// title, and its second a trigger hint; a family that lost its head is named.
#[test]
fn every_unasked_message_starts_with_a_kind_and_a_title() {
    let bad: Vec<String> = families()
        .into_iter()
        .filter(|(_, text)| !is_headed(text))
        .map(|(name, text)| format!("{name}: {text:?}"))
        .collect();
    assert!(
        bad.is_empty(),
        "families without a head:\n{}",
        bad.join("\n")
    );
}

/// Theseus is the one who acts, in every message to the owner: none names the
/// small model that judges (theseus-nzwa5). The Discord binding's own
/// families check theirs in its `tests_owner_note.rs`.
#[test]
fn no_unasked_message_names_the_small_model() {
    let mut all = families();
    all.push((
        "a rule's name",
        crate::rule_notice::RULES
            .iter()
            .map(|r| r.stopped)
            .collect::<Vec<_>>()
            .join("\n"),
    ));
    let bad: Vec<String> = all
        .into_iter()
        .filter(|(_, text)| text.contains("Jev"))
        .map(|(name, text)| format!("{name}: {text:?}"))
        .collect();
    assert!(bad.is_empty(), "name the small model:\n{}", bad.join("\n"));
}

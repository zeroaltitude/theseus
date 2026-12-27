//! The binding's own unasked messages start with a kind and a title, then a
//! trigger hint (theseus-x8b9k), as the core's do (its `tests_owner_note.rs`).
//! The voice notices are held in `runtime/voice/deaf.rs`'s tests.

use serde_json::json;
use theseus_core::owner_note::is_headed;

#[test]
fn every_unasked_discord_message_starts_with_a_kind_and_a_title() {
    let disk = |state: &str, left: &str| {
        crate::diskwords::disk_note(&json!({"kind": "disk", "state": state, "left": left,
            "free_mb": 4000, "total_mb": 100000, "warn_mb": 5120, "floor_mb": 1024}))
    };
    let families = [
        (
            "restarted",
            crate::render::restarted(1_790_000_000_000, &["model".into()]),
        ),
        ("disk low", disk("low", "ok")),
        ("disk below the floor", disk("below_floor", "low")),
        ("disk back over the floor", disk("low", "below_floor")),
        ("disk back to normal", disk("ok", "low")),
        (
            "mcp tools",
            crate::courier::mcp_note(&json!({"server": "tide", "summary": "+1 tool"})),
        ),
        (
            "mcp prompt",
            crate::courier::mcp_note(&json!({"server": "tide", "prompt": "p", "summary": "s"})),
        ),
        (
            "mcp tool set aside",
            crate::courier::mcp_note(&json!({"server": "tide", "aside": "mcp__tide__pick",
                "summary": "the provider refused it (input_schema: nope)"})),
        ),
        (
            "jev notice",
            crate::runtime::jev_notice_text(&json!({"tool": "proc.run", "line": "Jev: 95% risky",
                "summary": "rm -r build", "judgment": "jdg_1"})),
        ),
        (
            "reminder",
            crate::runtime::remind_text(&json!({"text": "stretch"})),
        ),
        (
            "new persona card",
            theseus_core::personas::note::text("pilot", "Pilot", "the cockpit", 2000),
        ),
    ];
    let bad: Vec<String> = families
        .iter()
        .filter(|(_, t)| !is_headed(t))
        .map(|(n, t)| format!("{n}: {t:?}"))
        .collect();
    assert!(
        bad.is_empty(),
        "families without a head:\n{}",
        bad.join("\n")
    );
}

/// A tool a provider refused, or whose schema the providers cannot take, is told by its name and why (issue 71);
/// a note with no `aside` reads as it did.
#[test]
fn a_tool_set_aside_is_told_by_its_name_and_why() {
    let said = crate::courier::mcp_note(&json!({"kind": "mcp_changed", "server": "tide",
        "aside": "mcp__tide__pick", "summary": "the provider refused it (input_schema: nope)"}));
    assert_eq!(
        said,
        "ℹ️ FYI · Theseus cannot use mcp__tide__pick for now\n\
         It is a tool of a server you connected, described in a way the model's provider does not take.\n\
         It is left out, and comes back by itself when the server describes it differently.\n\
         -# Details: the provider refused it (input_schema: nope) · `theseus mcp`"
    );
    assert!(is_headed(&said));
    let changed = crate::courier::mcp_note(&json!({"server": "tide", "summary": "+1 tool"}));
    assert!(changed.contains("tide offers other tools now"), "{changed}");
    assert!(!changed.contains("cannot use"), "{changed}");
}

/// Theseus is the one who flags a call (theseus-nzwa5): the notice's heading
/// never names the small model. The detail line is the one known exception
/// (`Jev: 95% risky`, `JudgeNoticed::line`, shared with the cockpit and the
/// CLI), which the owner chose to leave as a technical detail: the test says
/// so, so it changes the day that choice does.
#[test]
fn the_notice_of_a_flagged_call_says_theseus_in_its_heading() {
    let text =
        crate::runtime::jev_notice_text(&json!({"tool": "proc.run", "line": "Jev: 95% risky",
        "summary": "rm -r build", "judgment": "jdg_1"}));
    assert!(
        text.starts_with("ℹ️ FYI · Theseus did something it was unsure of\n> rm -r build\n"),
        "{text}"
    );
    let heading = text.lines().next().unwrap_or_default();
    assert!(!heading.contains("Jev"), "{heading}");
    assert!(
        text.contains("\nIt may have been risky.\n")
            && text.ends_with("-# Details: Jev: 95% risky · `proc.run` · `jdg_1`"),
        "the small line is the one place left that names it: {text}"
    );
}

/// Build 304: a notice for a call's labels says in plain words what the labels mean, asks nothing, and keeps the
/// scores for the small line.
#[test]
fn a_label_notice_says_what_it_may_do_and_asks_nothing() {
    let of = |labels: serde_json::Value, task: serde_json::Value| {
        crate::runtime::jev_notice_text(&json!({"tool": "proc.run", "for_labels": true,
            "line": "Jev: labels self 91% (risky 72%)", "summary": "cp reef.toml /etc/reef", "judgment": "jdg_1",
            "labels": labels, "task": task}))
    };
    assert_eq!(
        of(json!(["self 91%"]), json!(null)),
        "ℹ️ FYI · Theseus did something it was unsure of\n> cp reef.toml /etc/reef\n\
         It may touch Theseus's own files or settings.\n\
         -# Details: Jev: labels self 91% (risky 72%) · `proc.run` · `jdg_1`"
    );
    let two = of(json!(["persistence 97%", "concealed 70%"]), json!("a1b2c3"));
    assert!(
        two.starts_with("ℹ️ FYI · A task did something Theseus was unsure of\n"),
        "{two}"
    );
    assert!(
        two.contains("It may leave something that runs again by itself, and hide what it runs."),
        "{two}"
    );
    for l in theseus_core::judge::labels::LABELS {
        let t = of(json!([format!("{l} 91%")]), json!(null));
        assert!(
            !t.contains('?') && !t.contains("may have been"),
            "{l} has its words: {t}"
        );
        assert_eq!(theseus_core::owner_note::jargon(&t), None, "{t}");
    }
}

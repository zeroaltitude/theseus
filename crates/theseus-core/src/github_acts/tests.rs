//! The acts' own parts, alone: their inputs, schemas and plans, the verdict code gives them, and
//! the grant board. The acts through the whole core, against a fake GitHub, are `tests_core.rs`
//! and `tests_grant.rs`.

use serde_json::json;
use theseus_tools::ToolCtx;

use super::grant::{Board, Grant};
use super::tool::{Input, Kind, MAX_BODY};
use super::*;

/// Each act takes exactly its own fields, each checked, and every refusal of its input is the
/// model's to fix (`invalid input`).
#[test]
fn each_act_takes_its_own_fields_and_checks_them() {
    let ok = |k: Kind, v: serde_json::Value| Input::of(k, &v).unwrap();
    let bad = |k: Kind, v: serde_json::Value| Input::of(k, &v).unwrap_err();
    ok(
        Kind::Reply,
        json!({"repo": "example/repo", "pr": 1, "thread": "PRRT_a", "body": "ok"}),
    );
    ok(
        Kind::Resolve,
        json!({"repo": "example/repo", "pr": 1, "thread": "PRRT_a"}),
    );
    ok(
        Kind::Comment,
        json!({"repo": "example/repo", "pr": 1, "body": "@bot review"}),
    );
    ok(
        Kind::Delete,
        json!({"repo": "example/repo", "pr": 1, "comment": "IC_a"}),
    );
    ok(
        Kind::Delete,
        json!({"repo": "example/repo", "pr": 1, "comment": "PRRC_a", "thread": "PRRT_a"}),
    );
    for (k, v) in [
        (
            Kind::Reply,
            json!({"repo": "example/repo", "pr": 1, "thread": "PRRT_a"}),
        ),
        (
            Kind::Reply,
            json!({"repo": "example/repo", "pr": 1, "thread": "PRRT_a", "body": " "}),
        ),
        (Kind::Resolve, json!({"repo": "example/repo", "pr": 1})),
        (
            Kind::Resolve,
            json!({"repo": "example/repo", "pr": 1, "thread": "PRRT_a", "body": "x"}),
        ),
        (
            Kind::Comment,
            json!({"repo": "example", "pr": 1, "body": "x"}),
        ),
        (
            Kind::Comment,
            json!({"repo": "example/repo", "pr": 0, "body": "x"}),
        ),
        (
            Kind::Comment,
            json!({"repo": "example/repo", "pr": 1, "body": "x", "comment": "IC_a"}),
        ),
        (Kind::Delete, json!({"repo": "example/repo", "pr": 1})),
        (
            Kind::Delete,
            json!({"repo": "example/repo", "pr": 1, "comment": "IC a"}),
        ),
        (
            Kind::Unresolve,
            json!({"repo": "example/repo", "pr": 1, "thread": "x", "merge": true}),
        ),
    ] {
        assert!(bad(k, v.clone()).starts_with("invalid input"), "{v}");
    }
    let long = "x".repeat(MAX_BODY + 1);
    assert!(bad(
        Kind::Comment,
        json!({"repo": "example/repo", "pr": 1, "body": long})
    )
    .contains("over"));
}

/// Each schema is one plain object (issue 71), with exactly the act's fields and no other; the
/// plan says what it does, where, and that it writes; it runs in the daemon and is not repeated.
#[test]
fn the_schemas_are_plain_and_the_plans_say_what_and_where() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ToolCtx::for_tests(dir.path());
    let cfg = {
        let mut c = crate::Config::example();
        c.github.acts.repos = vec!["example/repo".into()];
        c
    };
    let board = crate::secrets::SecretBoard::empty();
    let scrub = std::sync::Arc::new(crate::scrub::Scrubber::default());
    let acts = build(&cfg, &board, &scrub, true).unwrap();
    let mut tools = acts.tools();
    let read = tools.remove(0);
    assert_eq!(
        (read.name(), read.class()),
        (READ, theseus_tools::ToolClass::Read)
    );
    let names: Vec<&str> = tools.iter().map(|t| t.name()).collect();
    assert_eq!(names, NAMES);
    for t in &tools {
        let s = t.input_schema();
        assert_eq!(
            (s["type"].as_str(), &s["additionalProperties"]),
            (Some("object"), &json!(false))
        );
        for root in ["oneOf", "anyOf", "allOf"] {
            assert!(s.get(root).is_none(), "{}", t.name());
        }
        assert_eq!(t.backend(), theseus_tools::Backend::Async);
        assert_eq!(t.retry(), theseus_tools::Retry::NonRepeatable);
        assert!(
            !t.description().contains("github."),
            "wire names only: {}",
            t.name()
        );
    }
    let p = tools[0]
        .plan(
            &json!({"repo": "example/repo", "pr": 7, "thread": "PRRT_a", "body": "Fixed."}),
            &ctx,
        )
        .unwrap();
    assert_eq!(
        p.summary,
        "reply in review thread PRRT_a on example/repo#7 (6 characters)"
    );
    assert_eq!(p.class, Some(theseus_tools::ToolClass::Write));
    assert!(p.argv.is_none() && p.url.is_none() && p.resources.is_empty());
    // Nothing is built with no repository named, or with tools off.
    assert!(build(&crate::Config::example(), &board, &scrub, true).is_none());
    assert!(build(&cfg, &board, &scrub, false).is_none());
}

/// Code says every act is reversible, so the undo pack is never asked about one and never raises or
/// holds it; any other tool is the pack's.
#[test]
fn code_says_each_act_is_reversible_and_no_other_tool() {
    for n in NAMES {
        let v = undo_verdict(n).unwrap();
        assert_eq!((v.says, v.judgment.as_str()), (Says::Reversible, JUDGMENT));
        assert!(!v.holds() && !v.raises());
    }
    for n in [
        "proc.run",
        "proc.sudo",
        "fs.write",
        "http.request",
        "github.merge",
    ] {
        assert!(undo_verdict(n).is_none(), "{n}");
    }
}

/// A grant covers one session, one repository and one author, until it ends; a press for the
/// same pair replaces it, and one taken back is gone.
#[test]
fn a_grant_covers_one_session_repository_and_author_until_it_ends() {
    let b = Board::default();
    let g = |until_ms| Grant::new("example/repo", "octo-bot", until_ms);
    b.add("s1", g(1_000));
    assert!(b.cover("s1", "Example/Repo", "OCTO-BOT", 999).is_some());
    assert!(
        b.cover("s2", "example/repo", "octo-bot", 999).is_none(),
        "another session"
    );
    assert!(
        b.cover("s1", "example/other", "octo-bot", 999).is_none(),
        "another repository"
    );
    assert!(
        b.cover("s1", "example/repo", "someone", 999).is_none(),
        "another author"
    );
    assert!(
        b.cover("s1", "example/repo", "octo-bot", 1_000).is_none(),
        "ended"
    );
    b.add("s1", g(5_000));
    assert!(b.cover("s1", "example/repo", "octo-bot", 4_999).is_some());
    b.remove("s1", "example/repo", "octo-bot");
    assert!(b.cover("s1", "example/repo", "octo-bot", 1).is_none());
    assert_eq!(
        grant::of_pattern(&grant::offer("Example/Repo", "octo-bot").pattern),
        Some(("example/repo".into(), "octo-bot".into()))
    );
}

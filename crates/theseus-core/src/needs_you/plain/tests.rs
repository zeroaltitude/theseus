use serde_json::json;
use theseus_protocol::ConfirmRequest;

use super::*;

fn gloss(state: &Path, why: Option<&str>) -> Gloss {
    Gloss {
        state: state.to_path_buf(),
        who: "Theseus's self-repair: calls from harness fail".into(),
        own_task: Some("tsk-01a1593f".into()),
        model_why: why.map(str::to_string),
    }
}

fn read(path: &Path) -> ConfirmRequest {
    ConfirmRequest {
        correlation_id: "act_0000feed".into(),
        session_id: "ses_01a1593f784974cf92a4a4666c968b67".into(),
        tool: "fs.read".into(),
        input: json!({"path": path}),
        reason:
            "fs.read — approve (enforcement = approve; its file is under /var/lib/theseus/state, fa"
                .into(),
        ..Default::default()
    }
}

/// An approval says who, what, why, the risk and what Yes and No do, in
/// words: an earlier run's report is "its own report from the 05:12 run",
/// never an elided path or a raw id.
#[test]
fn an_approval_says_who_what_why_risk_and_yes_no() {
    let state = tempfile::tempdir().unwrap();
    let state = state.path().canonicalize().unwrap();
    std::fs::create_dir_all(state.join("self/reports")).unwrap();
    let report = state.join("self/reports/self-20261020-tsk-01a1593f784974cf92a4a4666c968b67.md");
    std::fs::write(&report, "r\n").unwrap();
    let p = plain(
        &read(&report),
        &gloss(&state, Some("I want to see what the last run concluded.")),
    );
    assert_eq!(p.who, "Theseus's self-repair: calls from harness fail");
    assert!(
        p.what.starts_with("read its own report from the "),
        "{}",
        p.what
    );
    assert!(p.what.ends_with(" run"), "{}", p.what);
    assert_eq!(p.why, "I want to see what the last run concluded.");
    assert_eq!(p.risk, "read-only");
    assert_eq!(p.yes, "runs this one call.");
    assert!(p.no.starts_with("refuses it"), "{}", p.no);
    let all = format!("{p:?}");
    for raw in ["tsk-", "ses_", "…", "enforcement", "act_0000feed"] {
        assert!(!all.contains(raw), "{raw} in {all}");
    }
    // Another run's report is told apart from its own.
    let other = state.join("self/reports/self-20261020-tsk-0f00ba5e.md");
    std::fs::write(&other, "r\n").unwrap();
    let said = what_of(&read(&other), &gloss(&state, None));
    assert!(
        said.starts_with("read another self-repair run's report"),
        "{said}"
    );
}

/// The places a model looks at in a guess are named for what they hold.
#[test]
fn a_path_is_named_for_what_it_holds() {
    let state = Path::new("/home/x/.theseus");
    let g = gloss(state, None);
    for (path, has) in [
        (
            "/home/x/.theseus/store/blobs",
            "own store (conversation content)",
        ),
        ("/home/x/.theseus", "whole state folder"),
        ("/home/x/.theseus/self/gates/g.sh", "gate script or log"),
        (
            "/home/x/.theseus/self/trees/sails/src/a.rs",
            "`src/a.rs` in its working tree",
        ),
        ("/home/x/.ssh/id_ed25519", "your SSH keys"),
        (
            "/home/x/projects/app/src/main.rs",
            "`/home/x/projects/app/src/main.rs`",
        ),
    ] {
        let said = object_of(path, &g);
        assert!(said.contains(has), "{path}: {said}");
    }
    // A long path keeps its end.
    let long = format!("/home/x/{}/effort.rs", "deep/".repeat(40));
    let said = object_of(&long, &g);
    assert!(
        said.ends_with("/effort.rs`") && said.contains('…'),
        "{said}"
    );
}

/// The badge is the worst the call can do: a read is read-only, an edit
/// writes, a command runs a program, a fetch is the network, a secret's path
/// touches secrets, and any other floor hold touches Theseus's own state
/// (issue 116: the words say which it is).
#[test]
fn the_risk_badge_follows_the_call() {
    let mk = |tool: &str, input| ConfirmRequest {
        tool: tool.into(),
        input,
        ..Default::default()
    };
    for (tool, input, want) in [
        ("fs.read", json!({"path": "a"}), "read-only"),
        ("fs.grep", json!({"path": "a", "pattern": "b"}), "read-only"),
        ("fs.edit", json!({"path": "a"}), "writes"),
        ("proc.run", json!({"argv": ["ls"]}), "runs a program"),
        ("http.fetch", json!({"url": "https://x"}), "network"),
        (
            "fs.read",
            json!({"path": "/home/x/.aws/credentials"}),
            "touches secrets",
        ),
    ] {
        assert_eq!(risk_of(&mk(tool, input)), want, "{tool}");
    }
    let mut floor = mk("fs.read", json!({"path": "a"}));
    floor.floor = true;
    assert_eq!(risk_of(&floor), "touches Theseus's own state");
}

/// A command's text never sets the badge (the owner, 2026-12-05): a program
/// or a terminal naming the vault's program, Theseus's own, or a secret's path
/// in its line runs a program, as any other does. What a call is GIVEN still
/// does: a file tool's path, a command's working directory, and a floor hold.
#[test]
fn a_commands_text_never_sets_the_badge_and_what_a_call_is_given_does() {
    let mk = |tool: &str, input| ConfirmRequest {
        tool: tool.into(),
        input,
        ..Default::default()
    };
    for (tool, input) in [
        (
            "proc.run",
            json!({"argv": ["op", "item", "get", "x", "--reveal"]}),
        ),
        (
            "proc.run",
            json!({"argv": ["theseusd", "--config", "/tmp/x.toml", "check"]}),
        ),
        ("proc.run", json!({"command": "cat ~/.aws/credentials"})),
        (
            "proc.run",
            json!({"steps": [{"argv": ["cat", "/home/x/.ssh/id_ed25519"]}]}),
        ),
        (
            "term.send",
            json!({"terminal": "t1", "text": "op whoami\n"}),
        ),
        (
            "term.open",
            json!({"argv": ["bash", "-c", "cat ~/.config/op/config"]}),
        ),
    ] {
        assert_eq!(
            risk_of(&mk(tool, input.clone())),
            "runs a program",
            "{tool} {input}"
        );
    }
    for (tool, input) in [
        ("fs.read", json!({"path": "/home/x/.aws/credentials"})),
        ("proc.run", json!({"argv": ["ls"], "cwd": "/home/x/.ssh"})),
        (
            "term.open",
            json!({"argv": ["bash"], "cwd": "/home/x/.gnupg"}),
        ),
    ] {
        assert_eq!(
            risk_of(&mk(tool, input.clone())),
            "touches secrets",
            "{tool} {input}"
        );
    }
    let mut held = mk("proc.run", json!({"argv": ["ls"], "cwd": "/s/store"}));
    held.floor = true;
    assert_eq!(risk_of(&held), "touches Theseus's own state");
}

/// The model's reason is the last line it wrote before the call, one line.
#[test]
fn the_models_reason_is_its_last_line_before_the_call() {
    assert_eq!(
        reason_line("Let me look.\n\nI need the 05:12 report to see why it failed.\n").as_deref(),
        Some("I need the 05:12 report to see why it failed.")
    );
    assert_eq!(reason_line("  \n"), None);
}

/// A hold by a rule with a clause of its own (an approve-list match) says it
/// in `why` when the model said nothing, in the words Discord's card shows;
/// the owner's own posture has no clause and leaves `why` as it was.
#[test]
fn an_approve_list_card_says_why() {
    let state = Path::new("/home/x/.theseus");
    let req = |reason: &str| ConfirmRequest {
        tool: "proc.run".into(),
        input: json!({"argv": ["gh", "pr", "view"]}),
        reason: reason.into(),
        ..Default::default()
    };
    let listed = req("run gh: proc.run — approve (gh is on the approve list (§3.9))");
    assert_eq!(
        rule_clause(&listed.reason).as_deref(),
        Some("gh is on the approve list")
    );
    let p = plain(&listed, &gloss(state, None));
    assert_eq!(p.why, "gh is on the approve list");
    assert_eq!(p.held, "gh is on the approve list");
    // The model's own line wins the `why`; the rule stays in `held`.
    let p = plain(&listed, &gloss(state, Some("I want the PR's status.")));
    assert_eq!(
        (p.why.as_str(), p.held.as_str()),
        ("I want the PR's status.", "gh is on the approve list")
    );
    // The owner's posture is not a clause.
    let own = req("run gh: proc.run — approve (enforcement = approve)");
    assert_eq!(rule_clause(&own.reason), None);
    let p = plain(&own, &gloss(state, None));
    assert_eq!(p.why, "");
    assert_eq!(p.held, "`proc.run` is set to ask before it runs");
}

/// A hold on a look, a profile tool, a settings read or a vault call prints its
/// cause whole, with no "layer 1:" (the gate's name for it, not the owner's), in
/// `why` and `held`; a task's own layer 1 keeps the policy's words.
#[test]
fn a_holds_words_are_printed_whole_without_layer_one() {
    use crate::config_change::{hold_words, tests_hold::ways};
    let state = Path::new("/var/lib/theseus/state");
    let what = "hand another model profile a piece of work";
    for way in ways() {
        for (o, s) in [(true, false), (false, true)] {
            let said = hold_words(what, o, s, &way).unwrap();
            let req = ConfirmRequest {
                tool: "profile.run".into(),
                input: json!({"profile": "glm", "work": "say hello"}),
                reason: format!("hand over: profile.run — approve (layer 1: {said})"),
                ..Default::default()
            };
            let p = plain(&req, &gloss(state, None));
            assert_eq!(
                (p.why.as_str(), p.held.as_str()),
                (said.as_str(), said.as_str())
            );
        }
    }
    let task = "change task: task.update — approve (layer 1: the task's objective is yours)";
    assert_eq!(
        rule_clause(task).as_deref(),
        Some("layer 1: the task's objective is yours")
    );
}

/// A call that only reads is not said to write: the looks and the settings read
/// are read-only, and `profile.ask`, one priced model call, spends; the calls
/// that change something keep "writes" (a profile hold, a task started, a
/// setting that uses a secret, a secret kept).
#[test]
fn a_reading_look_is_not_said_to_write() {
    let risk = |tool: &str| {
        risk_of(&ConfirmRequest {
            tool: tool.into(),
            input: json!({}),
            ..Default::default()
        })
    };
    for tool in ["config.show", "look.theseus", "look.vault", "look.work"] {
        assert_eq!(risk(tool), "read-only", "{tool}");
    }
    assert_eq!(risk("profile.ask"), "spends");
    for tool in ["profile.hold", "profile.run", "vault.use", "vault.keep"] {
        assert_eq!(risk(tool), "writes", "{tool}");
    }
}

//! `proc.sudo`'s own parts, alone (lane D): its input and plan, the decision
//! it forces, the sudo it trusts, its config, and what it keeps out of a
//! result. The whole tool through the core is `tests_sudo.rs`; its job
//! through the real wrapper is theseusd's `tests/sudo.rs` and `tests/job_input.rs`.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;
use theseus_tools::{Access, Backend, Retry, Tool, ToolClass, ToolCtx};

use super::*;
use crate::policy::{Decision, Notice, Posture};
use crate::secrets::{Secret, SecretBoard};

fn ctx() -> (tempfile::TempDir, ToolCtx) {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir(d.path().join("sub")).unwrap();
    let c = ToolCtx::for_tests(d.path());
    (d, c)
}

/// Its input is proc.run's, less what does not belong under sudo: exactly
/// one of argv and command, and nothing proc.run's env, steps or sandbox add.
#[test]
fn a_call_gives_exactly_one_of_argv_and_command_and_nothing_else() {
    let (_d, c) = ctx();
    let err = |i: serde_json::Value| Sudo.plan(&i, &c).unwrap_err();
    assert!(err(json!({})).contains("exactly one of argv"));
    assert!(err(json!({"argv": ["ls"], "command": "ls"})).contains("exactly one of argv"));
    assert!(err(json!({"argv": []})).contains("argv must name a program"));
    assert!(err(json!({"argv": [" "]})).contains("argv must name a program"));
    assert!(err(json!({"command": "  "})).contains("must not be empty"));
    for extra in [
        json!({"argv": ["ls"], "env": {"A": "1"}}),
        json!({"argv": ["ls"], "steps": [{"argv": ["ls"]}]}),
        json!({"argv": ["ls"], "sandbox": true}),
        json!({"argv": ["ls"], "password": "x"}),
    ] {
        assert!(err(extra.clone()).contains("unknown field"), "{extra}");
    }
    assert_eq!(
        (Sudo.class(), Sudo.backend(), Sudo.retry()),
        (ToolClass::Run, Backend::Job, Retry::NonRepeatable)
    );
}

/// The plan names the command as root, its directory and its time limit; a
/// line runs in `/bin/bash -c`, an argv as it is; the job is the command's,
/// which the runtime makes sudo's.
#[test]
fn the_plan_says_what_runs_as_root_where_and_for_how_long() {
    let (_d, c) = ctx();
    let p = Sudo
        .plan(
            &json!({"command": "apt-get update | tail -1", "cwd": "sub", "timeout_secs": 90}),
            &c,
        )
        .unwrap();
    assert_eq!(
        p.argv.as_deref().unwrap(),
        [BASH, "-c", "apt-get update | tail -1"]
    );
    assert!(
        p.summary
            .starts_with("run `apt-get update | tail -1` as root in ")
            && p.summary.contains("/sub")
            && p.summary.ends_with("with a time limit of 90 s"),
        "{}",
        p.summary
    );
    assert_eq!(p.resources[0].access, Access::Exec);
    let p = Sudo
        .plan(&json!({"argv": ["systemctl", "restart", "it's"]}), &c)
        .unwrap();
    assert!(
        p.summary.contains("`systemctl restart 'it'\\''s'`"),
        "{}",
        p.summary
    );
    let j = Sudo
        .job(&json!({"argv": ["true"], "timeout_secs": 999999}), &c)
        .unwrap();
    assert_eq!((j.argv, j.timeout_secs), (vec!["true".to_string()], 3600));
    assert!(j.env.is_empty());
    assert!(Sudo
        .job(&json!({"argv": ["true"], "cwd": "nowhere"}), &c)
        .is_err());
}

/// Its schema is one object with no combinator at its root (issue 71), and
/// offers no env, steps or sandbox; its description says every call asks.
#[test]
fn the_schema_is_a_plain_object_and_the_description_says_every_call_asks() {
    let s = Sudo.input_schema();
    assert_eq!(s["type"], "object");
    for root in ["oneOf", "anyOf", "allOf"] {
        assert!(s.get(root).is_none(), "{root}");
    }
    let keys: Vec<&str> = s["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        ["argv", "background", "command", "cwd", "timeout_secs"]
    );
    assert_eq!(s["additionalProperties"], false);
    let d = Sudo.description();
    assert!(
        d.contains("Every call waits for the owner's own press of Approve"),
        "{d}"
    );
    assert!(d.contains("no setting lowers that"), "{d}");
}

fn decision(posture: Posture) -> Decision {
    let mut d = Decision::new(posture, "a reason".into());
    d.notify = Some(Notice {
        kind: "notify".into(),
        setting: "s".into(),
        rule: "r".into(),
    });
    d.granted = Some("sudo got X".into());
    d.outside = vec!["outside the roots".into()];
    d
}

/// Whatever came before, a sudo call asks, with its own reason, no notice and
/// no grant; any other call's decision is as it was.
#[test]
fn a_sudo_call_asks_whatever_came_before_and_no_other_call_is_touched() {
    for p in Posture::ALL {
        let d = asks(TOOL, decision(p), "run `x` as root");
        assert_eq!(d.posture, Posture::Approve, "{p:?}");
        assert_eq!(
            d.reason,
            format!("run `x` as root: proc.sudo — approve ({ASKS})")
        );
        assert!(d.notify.is_none() && d.granted.is_none() && !d.floor);
        assert_eq!(d.outside, vec!["outside the roots".to_string()]);
        let other = asks("proc.run", decision(p), "s");
        assert_eq!(other.posture, p);
        assert_eq!(other.reason, "a reason");
    }
    // The card's "why it asks" is the clause, which no posture setting claims.
    let d = asks(TOOL, decision(Posture::Open), "run `x` as root");
    assert_eq!(
        crate::needs_you::rule_clause(&d.reason).as_deref(),
        Some(ASKS)
    );
}

fn exe(path: &std::path::Path, mode: u32) {
    std::fs::write(path, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A sudo the owner's own account could have put there is passed over: one
/// that is not root's, or one in a directory others may write in. A missing
/// one is no sudo. Nothing here runs a sudo: the checks read metadata alone.
#[test]
fn only_a_sudo_root_owns_in_directories_root_owns_is_trusted() {
    let d = tempfile::tempdir().unwrap();
    let planted = d.path().join("sudo");
    exe(&planted, 0o4755);
    let mine = program::trusted_file(&planted).unwrap_err();
    assert!(mine.contains("not root"), "{mine}");
    // A root-owned program that is not setuid is no sudo either.
    if let Some(true_) = ["/usr/bin/true", "/bin/true"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
    {
        let real = true_.canonicalize().unwrap();
        let why = program::trusted_file(&real).unwrap_err();
        assert!(why.contains("not setuid"), "{why}");
    }
    assert!(program::trusted_file(&d.path().join("nothing")).is_err());
    // A PATH with the planted one first never returns it: the next one root
    // owns, or the error naming what was passed over.
    let path = format!("{}:{}", d.path().display(), program::SYSTEM_PATH);
    match program::trusted(Some(&path)) {
        Ok(found) => {
            assert_ne!(found, planted.canonicalize().unwrap());
            assert!(program::trusted_file(&found).is_ok());
        }
        Err(why) => assert!(
            why.contains("passed over") || why.contains("no sudo"),
            "{why}"
        ),
    }
    let only = program::trusted(Some(&d.path().display().to_string())).unwrap_err();
    assert!(
        only.contains("passed over") && only.contains("not root"),
        "{only}"
    );
    // A relative entry is the job's own choosing, and is never looked in.
    assert!(program::trusted(Some("bin:.")).is_err());
}

/// A debug build runs no real sudo: only a test's stand-in. A test's own
/// stand-in comes first in any build, so no test here reaches a real one.
#[test]
fn a_debug_build_runs_only_a_stand_in() {
    let b = Board::default();
    if cfg!(debug_assertions) && std::env::var_os(TEST_SUDO).is_none() {
        let why = b.program(Some(program::SYSTEM_PATH)).unwrap_err();
        assert!(why.contains("runs no real sudo"), "{why}");
    }
    b.stand_in(PathBuf::from("/stand-in/sudo"));
    assert_eq!(
        b.program(Some(program::SYSTEM_PATH)).unwrap(),
        PathBuf::from("/stand-in/sudo")
    );
}

fn board(pairs: &[(&str, &str)]) -> Arc<SecretBoard> {
    let board = SecretBoard::new(pairs.iter().map(|(n, _)| n.to_string()), Instant::now());
    board.publish(
        pairs
            .iter()
            .map(|(n, v)| (n.to_string(), Ok(Secret::new(v.to_string()))))
            .collect(),
        "test",
    );
    board
}

fn with_password(name: Option<&str>, pairs: &[(&str, &str)]) -> Board {
    let mut cfg = crate::Config::example();
    cfg.sudo.password = name.map(str::to_string);
    let b = Board::new(&cfg, board(pairs));
    b.stand_in(PathBuf::from("/stand-in/sudo"));
    b
}

/// With a password: sudo reads it on its input, with no prompt and no
/// cached ticket. Without: `-n`, and no input. The command follows `--`.
#[tokio::test]
async fn the_argv_is_sudos_and_the_password_goes_to_its_input_alone() {
    const PW: &str = "pw-7f3a9c-planted";
    let b = with_password(Some("sudo_password"), &[("sudo_password", PW)]);
    let p = b.prepare(&["id".into(), "-u".into()], None).await.unwrap();
    assert_eq!(
        p.argv,
        ["/stand-in/sudo", "-S", "-k", "-p", "", "--", "id", "-u"]
    );
    assert_eq!(p.stdin.as_deref().unwrap(), format!("{PW}\n").as_bytes());
    assert!(!p.argv.iter().any(|a| a.contains(PW)));
    let none = with_password(None, &[]);
    let p = none.prepare(&["id".into()], None).await.unwrap();
    assert_eq!(p.argv, ["/stand-in/sudo", "-n", "-k", "--", "id"]);
    assert!(p.stdin.is_none());
}

/// A password that cannot be used is refused before anything runs: one that
/// failed or is too short for the scrubber, or that holds a line break.
#[tokio::test]
async fn a_password_that_cannot_be_kept_out_of_view_is_refused() {
    for (value, says) in [
        ("q7z", "shorter than 8"),
        ("long-enough\nsecond line", "line break"),
    ] {
        let b = with_password(Some("sudo_password"), &[("sudo_password", value)]);
        let why = b.prepare(&["id".into()], None).await.err().unwrap();
        assert!(why.contains(says) && why.contains("nothing ran"), "{why}");
        assert!(!why.contains(value), "{why}");
    }
    let board = SecretBoard::new(["sudo_password".to_string()], Instant::now());
    board.publish(
        [(
            "sudo_password".to_string(),
            Err("vault says no".to_string()),
        )]
        .into_iter()
        .collect(),
        "test",
    );
    let mut cfg = crate::Config::example();
    cfg.sudo.password = Some("sudo_password".into());
    let b = Board::new(&cfg, board);
    b.stand_in(PathBuf::from("/stand-in/sudo"));
    let why = b.prepare(&["id".into()], None).await.err().unwrap();
    assert!(why.contains("did not resolve (vault says no)"), "{why}");
}

/// A sudo job's output is scrubbed of its password, by the action's tool;
/// another tool's is not touched here. The line that says how to name a
/// password ends a refusal only when none is configured.
#[test]
fn a_result_is_scrubbed_of_the_password_and_a_refusal_says_how_to_name_one() {
    const PW: &str = "pw-7f3a9c-planted";
    let b = with_password(Some("sudo_password"), &[("sudo_password", PW)]);
    let out = b.scrubbed(TOOL, format!("echoed {PW} back"));
    assert_eq!(out, "echoed [redacted:sudo_password] back");
    assert_eq!(
        b.scrubbed("proc.run", format!("{PW}")),
        PW,
        "the exits keep another tool's output from leaving"
    );
    let refused = "sudo: a password is required\n";
    assert!(b.hint(TOOL, refused).is_none(), "a password is configured");
    let none = with_password(None, &[]);
    let hint = none.hint(TOOL, refused).unwrap();
    assert!(
        hint.contains("[secrets]") && hint.contains("[sudo] password"),
        "{hint}"
    );
    assert!(none.hint(TOOL, "done\n").is_none());
    assert!(none.hint("proc.run", refused).is_none());
}

/// `[sudo]` and `proc.sudo`'s `[policy.tools]` line, as the config loads
/// them: absent is the default (the owner's config has neither); a password
/// names a `[secrets]` entry no `[broker]` entry hands out; and the line may
/// only say `approve`.
#[test]
fn the_config_names_a_secret_and_never_loosens_the_tool() {
    let base = crate::Config::example();
    base.validate().unwrap();
    assert!(base.sudo.is_default());
    let check = |tweak: &dyn Fn(&mut crate::Config)| {
        let mut c = crate::Config::example();
        tweak(&mut c);
        c.validate().map_err(|e| format!("{e:#}"))
    };
    let named = |c: &mut crate::Config| {
        c.sudo.password = Some("sudo_password".into());
        c.secrets
            .insert("sudo_password".into(), "op://Test/sudo/password".into());
    };
    check(&named).unwrap();
    let missing = check(&|c| c.sudo.password = Some("sudo_password".into())).unwrap_err();
    assert!(missing.contains("names no [secrets] entry"), "{missing}");
    let empty = check(&|c| c.sudo.password = Some(" ".into())).unwrap_err();
    assert!(empty.contains("sudo.password is empty"), "{empty}");
    let handed = check(&|c| {
        named(c);
        c.broker = toml::from_str(
            r#"
            [programs.true]
            env = { PASSWORD = "sudo_password" }
            "#,
        )
        .unwrap();
    })
    .unwrap_err();
    assert!(handed.contains("goes to sudo alone"), "{handed}");
    for p in [Posture::Open, Posture::Notify] {
        let loosened = check(&|c| {
            c.policy.tools.insert(TOOL.into(), p);
        })
        .unwrap_err();
        assert!(loosened.contains("no setting lowers that"), "{loosened}");
    }
    check(&|c| {
        c.policy.tools.insert(TOOL.into(), Posture::Approve);
    })
    .unwrap();
    // As TOML, the table loads, and one it does not know is refused.
    let t: crate::config::sudo::SudoConfig =
        toml::from_str("password = \"sudo_password\"").unwrap();
    assert_eq!(t.password.as_deref(), Some("sudo_password"));
    assert!(toml::from_str::<crate::config::sudo::SudoConfig>("passwd = \"x\"").is_err());
}

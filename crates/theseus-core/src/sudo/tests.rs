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
/// offers no env, steps or sandbox; its description says the owner is told.
#[test]
fn the_schema_is_a_plain_object_and_the_description_says_the_owner_is_told() {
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
        d.contains("the owner is told the exact command, its directory and its time limit"),
        "{d}"
    );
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

/// Where his settings say `approve`, a sudo call asks whatever came before, with its own reason, no notice and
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

/// With a password: the root-owned shell runs sudo's three calls (check the
/// password from the input, run the command with none, forget it), the sudo
/// and the command after the script, and the password alone on its input.
/// Without: `-n -k`, the command after `--`, and no input.
#[tokio::test]
async fn the_argv_is_sudos_and_the_password_goes_to_its_input_alone() {
    const PW: &str = "pw-7f3a9c-planted";
    let b = with_password(Some("sudo_password"), &[("sudo_password", PW)]);
    let p = b.prepare(&["id".into(), "-u".into()], None).await.unwrap();
    assert_eq!(
        p.argv,
        [SH, "-c", CHECK_THEN_RUN, TOOL, "/stand-in/sudo", "id", "-u"]
    );
    assert_eq!(p.stdin.as_deref().unwrap(), format!("{PW}\n").as_bytes());
    assert!(!p.argv.iter().any(|a| a.contains(PW)));
    assert!(program::root_owned(std::path::Path::new(SH)).is_ok());
    let none = with_password(None, &[]);
    let p = none.prepare(&["id".into()], None).await.unwrap();
    assert_eq!(p.argv, ["/stand-in/sudo", "-n", "-k", "--", "id"]);
    assert!(p.stdin.is_none());
}

/// A stand-in for sudo as [`CHECK_THEN_RUN`] calls it, keeping its state in
/// `dir`; it never prints or keeps what it reads. Each run is a line of
/// `calls`. `-S … -v` reads one line and, when it is the password in `pw`,
/// remembers it for its parent (`ts.<ppid>`, as sudo's default timestamp does
/// with no terminal) unless `no-timestamp` says sudo keeps nothing; with
/// `nopasswd` (every rule NOPASSWD) it reads nothing. `-n -- <argv>` runs the
/// command when `nopasswd` or its parent's `ts` says so, else refuses as sudo
/// does. `-k` forgets its parent's.
fn stand_in(dir: &std::path::Path) -> String {
    format!(
        r#"#!/bin/sh
d='{d}'
printf '%s\n' "$*" >> "$d/calls"
case "$1" in
-S)
  [ -e "$d/nopasswd" ] && exit 0
  IFS= read -r got
  if [ "$got" != "$(cat "$d/pw")" ]; then
    unset got; echo 'Sorry, try again.' >&2; echo 'sudo: 1 incorrect password attempt' >&2; exit 1
  fi
  unset got
  [ -e "$d/no-timestamp" ] || : > "$d/ts.$PPID"
  exit 0 ;;
-n)
  shift; [ "$1" = -- ] && shift
  if [ ! -e "$d/nopasswd" ] && [ ! -e "$d/ts.$PPID" ]; then
    echo 'sudo: a password is required' >&2; exit 1
  fi
  exec "$@" ;;
-k) rm -f "$d/ts.$PPID"; exit 0 ;;
esac
exit 64
"#,
        d = dir.display()
    )
}

/// [`CHECK_THEN_RUN`] run as the job runs it, `/bin/sh` with the stand-in for
/// sudo and `cmd` after it and `fed` on its input: its status, and what it
/// printed (stdout and stderr).
fn checked_then_run(script: &str, dir: &std::path::Path, fed: &str, cmd: &[&str]) -> (i32, String) {
    use std::io::Write;
    let sudo = dir.join("sudo");
    let mut child = std::process::Command::new(SH)
        .args(["-c", script, TOOL])
        .arg(&sudo)
        .args(cmd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    // A stand-in that reads nothing may have ended already.
    let _ = input.write_all(fed.as_bytes());
    drop(input);
    let out = child.wait_with_output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap_or(-1), text)
}

/// Ruling (a) on review r1's first finding, with a stand-in sudo: the command
/// never reads the password, whatever sudoers asks for. A command that
/// echoes its input prints nothing of it when `-v` read it, and nothing when
/// sudoers asked `-v` for none and the line stayed unread; and a copy of the
/// script without its two `/dev/null`s prints it, so the test can see a leak.
/// A wrong password runs nothing; a sudo that remembers nothing between two
/// calls refuses the command (fails closed); the job's status is the
/// command's; and `sudo -k` always runs last, leaving nothing remembered.
#[test]
fn the_command_never_reads_the_password_and_sudo_forgets_it() {
    const PW: &str = "pw-7f3a9c-planted";
    let fed = format!("{PW}\n");
    let echo = ["sh", "-c", "cat; echo :end; readlink /proc/self/fd/0"];
    let rig = || {
        let d = tempfile::tempdir().unwrap();
        exe(&d.path().join("sudo"), 0o755);
        std::fs::write(d.path().join("sudo"), stand_in(d.path())).unwrap();
        std::fs::write(d.path().join("pw"), PW).unwrap();
        d
    };
    let calls = |d: &tempfile::TempDir| std::fs::read_to_string(d.path().join("calls")).unwrap();
    let remembered = |d: &tempfile::TempDir| {
        std::fs::read_dir(d.path())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("ts."))
    };
    // The password checked, the command run with /dev/null for its input.
    let d = rig();
    let (code, out) = checked_then_run(CHECK_THEN_RUN, d.path(), &fed, &echo);
    assert_eq!((code, out.as_str()), (0, ":end\n/dev/null\n"));
    assert_eq!(
        calls(&d),
        "-S -p  -v\n-n -- sh -c cat; echo :end; readlink /proc/self/fd/0\n-k\n"
    );
    assert!(!remembered(&d), "sudo -k forgot it");
    // Every rule NOPASSWD: `-v` reads nothing, and the line it left is in
    // the command's input no more than it would have been read.
    let d = rig();
    std::fs::write(d.path().join("nopasswd"), "").unwrap();
    let (code, out) = checked_then_run(CHECK_THEN_RUN, d.path(), &fed, &echo);
    assert_eq!((code, out.as_str()), (0, ":end\n/dev/null\n"));
    assert!(!out.contains(PW));
    // The planted revert: the same script with the command reading the
    // shell's input echoes the password. This is the leak the two
    // `/dev/null`s close.
    let leaky = CHECK_THEN_RUN
        .replace("exec </dev/null; ", "")
        .replace(" </dev/null", "");
    assert_ne!(leaky, CHECK_THEN_RUN);
    let (_, out) = checked_then_run(&leaky, d.path(), &fed, &echo);
    assert!(out.contains(PW), "the control sees a leak: {out:?}");
    // A wrong password: nothing runs, and sudo's status is the job's.
    let d = rig();
    let (code, out) = checked_then_run(CHECK_THEN_RUN, d.path(), "not-it-7f3a9c\n", &echo);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("incorrect password") && !out.contains(":end"),
        "{out}"
    );
    assert_eq!(calls(&d), "-S -p  -v\n");
    // A sudo that remembers nothing (timestamp_timeout = 0): the password is
    // checked and the command refused, and still forgotten.
    let d = rig();
    std::fs::write(d.path().join("no-timestamp"), "").unwrap();
    let (code, out) = checked_then_run(CHECK_THEN_RUN, d.path(), &fed, &echo);
    assert_eq!(code, 1, "{out}");
    assert_eq!(out, "sudo: a password is required\n");
    assert!(calls(&d).ends_with("\n-k\n"), "{}", calls(&d));
    // The command's own status is the job's, and `-k` ran after it.
    let d = rig();
    let (code, _) = checked_then_run(CHECK_THEN_RUN, d.path(), &fed, &["sh", "-c", "exit 3"]);
    assert_eq!(code, 3);
    assert!(calls(&d).ends_with("\n-k\n"), "{}", calls(&d));
    assert!(!remembered(&d));
}

/// The shell that is handed the password is a file root owns that no one
/// else may write: one the owner's own account made is refused; it need not
/// be setuid. Its directories are the system's (it is named by its path, as
/// sudo's own are), so a host whose `/` others may write does not refuse it.
#[test]
fn the_shell_given_the_password_is_a_file_root_owns() {
    let d = tempfile::tempdir().unwrap();
    let mine = d.path().join("sh");
    exe(&mine, 0o755);
    let why = program::root_owned(&mine).unwrap_err();
    assert!(why.contains("not root"), "{why}");
    assert!(program::root_owned(std::path::Path::new(SH)).is_ok());
    assert!(program::root_owned(&d.path().join("nothing")).is_err());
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
        b.scrubbed("proc.run", PW.to_string()),
        PW,
        "the exits keep another tool's output from leaving"
    );
    let refused = "sudo: a password is required\n";
    // With a password configured, the refusal says why the command did not
    // get what sudo took.
    let kept_none = b.hint(TOOL, refused).unwrap();
    assert!(kept_none.contains("timestamp_timeout = 0"), "{kept_none}");
    assert!(!kept_none.contains(PW));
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
/// say `notify` or `approve`, never `open`.
#[test]
fn the_config_names_a_secret_and_never_silences_the_tool() {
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
    let silenced = check(&|c| {
        c.policy.tools.insert(TOOL.into(), Posture::Open);
    })
    .unwrap_err();
    assert!(silenced.contains("always told to the owner"), "{silenced}");
    for p in [Posture::Notify, Posture::Approve] {
        check(&|c| {
            c.policy.tools.insert(TOOL.into(), p);
        })
        .unwrap();
    }
    // As TOML, the table loads, and one it does not know is refused.
    let t: crate::config::sudo::SudoConfig =
        toml::from_str("password = \"sudo_password\"").unwrap();
    assert_eq!(t.password.as_deref(), Some("sudo_password"));
    assert!(toml::from_str::<crate::config::sudo::SudoConfig>("passwd = \"x\"").is_err());
}

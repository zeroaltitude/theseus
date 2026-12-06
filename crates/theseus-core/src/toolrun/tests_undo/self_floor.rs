//! A self builder's test run of the daemon crate, through a whole core (issue 20). On 2026-11-17 an
//! unattended build ran `cargo test -p theseusd` in its own working copy with no `sandbox` key; the
//! floor read the package name after `-p` as the program `theseusd`, held the call for the owner, and
//! the build parked. The call was then moved to the builder's sandbox. Since 2026-12-05 the floor reads
//! no command line (the owner: no security decision reads a command line), so nothing about such a
//! call is the floor's: it runs in the class it asks for, at the posture any command of its session
//! would, and no session is asked about it by the floor.
//!
//! The commands here end in `true`, which is harmless wherever it runs: what a test reads is whether
//! the owner was asked by the floor (a `tool.confirm_requested` row names the floor) and which class
//! the job was started in (`jobs_of`: a sandboxed job carries its view).

use super::self_own::{base, drive_says, jobs_of, nothing, tree};
use super::*;

/// The call that parked the build, with `extra` at its end: a shell line in its own tree that names
/// the daemon's package after `-p`.
fn line(extra: &'static str) -> impl FnOnce(&Path) -> Value {
    move |t| {
        let own = tree(t, "sails");
        json!({
            "command": format!("cd {}; true -p theseusd {extra}", own.display()),
            "cwd": own.to_string_lossy(),
        })
    }
}

impl Rig {
    /// The owner's questions the one call made.
    fn asked(&self) -> Vec<Value> {
        self.rows("tool.confirm_requested")
    }
}

/// A self builder's test run of the daemon crate is judged as any of its commands: the owner is not
/// asked, and it runs in the class it asked for (no `sandbox` key: L0), not moved by its text.
#[tokio::test(flavor = "multi_thread")]
async fn a_self_builders_test_run_of_the_daemon_crate_is_judged_as_any_of_its_commands() {
    let (r, sid) = drive_says(REVERSIBLE, "self", "proc_run", line(""), nothing);
    r.turn(&sid).await;
    assert!(r.asked().is_empty(), "{:?}", r.asked());
    assert!(jobs_of(&sid)[0].sandbox.is_none());
}

/// The same call from any principal is never the floor's: a question it gets, if its posture asks,
/// is the posture's and is not marked as the floor.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_call_from_any_principal_is_not_the_floors() {
    for principal in ["operator", "task", "job", "self"] {
        let (r, sid) = drive_says(
            REVERSIBLE,
            principal,
            "proc_run",
            line("; op whoami"),
            nothing,
        );
        r.turn(&sid).await;
        let asked = r.asked();
        for a in &asked {
            assert_ne!(a["floor"], true, "{principal}: {a}");
        }
        assert!(
            !asked.is_empty() || !jobs_of(&sid).is_empty(),
            "{principal}: the call neither ran nor asked: {:?}",
            r.results(&sid)
        );
    }
}

/// The working directory of a call is its own working copy, which was closed: the call fails at
/// launch with words the session can act on, and its ledger row says `tree_gone` (the nightly read
/// files nothing for it). A missing folder inside a working copy that is still open, a directory
/// that was never its own, and the same call from a person's session fail as before and carry no
/// mark, and are never told the working copy was closed.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_in_a_closed_working_copy_fails_marked_and_any_other_missing_directory_does_not() {
    let gone = |t: &Path| json!({"argv": ["true"], "cwd": tree(t, "sails").to_string_lossy()});
    let inside = |t: &Path| json!({"argv": ["true"], "cwd": tree(t, "sails").join("no-such-sub").to_string_lossy()});
    let elsewhere =
        |t: &Path| json!({"argv": ["true"], "cwd": base(t).join("no-such-dir").to_string_lossy()});
    type Case = (&'static str, &'static str, fn(&Path) -> Value, bool, bool);
    // (what, principal, call, whether the tree is removed first, whether it is marked)
    let cases: [Case; 4] = [
        ("its own tree, closed", "self", gone, true, true),
        (
            "a missing folder in a tree still open",
            "self",
            inside,
            false,
            false,
        ),
        (
            "a directory that was never its own",
            "self",
            elsewhere,
            true,
            false,
        ),
        (
            "a person's session, the same path",
            "operator",
            gone,
            true,
            false,
        ),
    ];
    for (what, principal, input, close, marked) in cases {
        let (r, sid) = drive_says(REVERSIBLE, principal, "proc_run", input, nothing);
        if close {
            std::fs::remove_dir_all(tree(&r.target, "sails")).unwrap();
        }
        r.turn(&sid).await;
        let results = r.results(&sid);
        assert_eq!(results.len(), 1, "{what}: {results:?}");
        assert_eq!(results[0].0, "Error", "{what}: {results:?}");
        assert!(
            results[0].1.contains("does not exist"),
            "{what}: {results:?}"
        );
        let said = results[0].1.contains("working copy was closed");
        assert_eq!(said, marked, "{what}: {results:?}");
        let failed = r.rows("action.failed");
        assert_eq!(failed.len(), 1, "{what}: {failed:?}");
        let word = failed[0].get("failure").and_then(Value::as_str);
        assert_eq!(word == Some("tree_gone"), marked, "{what}: {failed:?}");
    }
}

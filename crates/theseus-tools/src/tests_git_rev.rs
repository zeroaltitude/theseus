//! A revision that names nothing, or a file outside the root's part of the
//! repository, is the call's own mistake: `git.diff` and `git.log` answer it
//! with a refusal (as `git.show` does), which the model answers with another
//! argument, and for which the nightly reads no cause.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use crate::git::{Diff, Log};
use crate::{Tool, ToolCtx, ToolFailure};

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .status()
        .unwrap();
    assert!(st.success(), "git {args:?}");
}

fn has_git() -> bool {
    Command::new("git").arg("--version").output().is_ok()
}

fn refused(tool: &dyn Tool, input: &Value, ctx: &ToolCtx) -> ToolFailure {
    match tool.run(input, ctx) {
        Ok(out) => panic!("{} answered {input}: {}", tool.name(), out.text),
        Err(f) => {
            assert_eq!(
                f.meta["refusal"],
                json!(true),
                "{} {input}: {f:?}",
                tool.name()
            );
            f
        }
    }
}

#[test]
fn an_unknown_revision_is_a_refusal_for_diff_and_log() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    fs::write(d.path().join("a.txt"), "one\n").unwrap();
    git(d.path(), &["add", "a.txt"]);
    git(d.path(), &["commit", "-q", "-m", "first"]);
    let ctx = ToolCtx::for_tests(d.path());
    for (tool, input) in [
        (&Log as &dyn Tool, json!({"rev": "self/no-such-branch"})),
        (&Diff, json!({"rev": "self/no-such-branch"})),
        (&Diff, json!({"rev": "HEAD..self/no-such-branch"})),
    ] {
        let f = refused(tool, &input, &ctx);
        assert!(f.message.contains("unknown revision"), "{}", f.message);
    }
}

#[test]
fn a_log_file_outside_the_roots_part_is_a_refusal() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    fs::create_dir_all(d.path().join("svc")).unwrap();
    fs::write(d.path().join("svc/a.txt"), "one\n").unwrap();
    fs::write(d.path().join("top.txt"), "one\n").unwrap();
    git(d.path(), &["add", "."]);
    git(d.path(), &["commit", "-q", "-m", "first"]);
    let ctx = ToolCtx::for_tests(&d.path().join("svc"));
    let f = refused(&Log, &json!({"file": "top.txt"}), &ctx);
    assert!(f.message.contains("is outside"), "{}", f.message);
}

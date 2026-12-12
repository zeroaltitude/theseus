//! A git tool pointed at a place that holds no repository answers with a
//! refusal: a directory in no repository, one that is not there (a guessed
//! path, or a working copy removed since), or a file. The model answers it
//! with another `path`, and the nightly read files no cause for it. A bare
//! repository, or one whose working tree is outside the roots, is refused
//! too. A repository that is found and does not open stays a failure of the
//! tool.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use crate::git::{Diff, Log};
use crate::git_show::Show;
use crate::git_status::Status;
use crate::{Tool, ToolCtx, ToolFailure};

fn refusal(f: &ToolFailure) -> bool {
    f.meta["refusal"] == json!(true)
}

/// What each of the four git tools answers `input` with in `ctx`: each must fail.
fn failures(ctx: &ToolCtx, input: &Value) -> Vec<(&'static str, ToolFailure)> {
    let tools: [&dyn Tool; 4] = [&Show, &Status, &Diff, &Log];
    tools
        .iter()
        .map(|t| match t.run(input, ctx) {
            Ok(out) => panic!("{} answered {input}: {}", t.name(), out.text),
            Err(f) => (t.name(), f),
        })
        .collect()
}

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(st.success(), "git {args:?}");
}

fn has_git() -> bool {
    Command::new("git").arg("--version").output().is_ok()
}

/// The session's own directory, in no repository, read with no `path`: what a
/// look at a workspace root that is not a repository was.
#[test]
fn a_directory_in_no_repository_is_a_refusal_for_every_git_tool() {
    let d = tempfile::tempdir().unwrap();
    let ctx = ToolCtx::for_tests(d.path());
    for (tool, f) in failures(&ctx, &json!({})) {
        assert!(refusal(&f), "{tool}: {f:?}");
        assert!(
            f.message.contains("is not inside a git repository"),
            "{tool}: {}",
            f.message
        );
    }
}

/// A `path` that names nothing or names a file, and a session's directory that
/// is gone: the call's own mistake, every time.
#[test]
fn a_directory_that_is_not_there_or_a_file_is_a_refusal() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.txt"), "x").unwrap();
    let ctx = ToolCtx::for_tests(d.path());
    for input in [
        json!({"path": "trees/tsk-gone"}),
        json!({"path": "a.txt"}),
        json!({"path": "a.txt/b"}),
    ] {
        for (tool, f) in failures(&ctx, &input) {
            assert!(refusal(&f), "{tool} {input}: {f:?}");
            assert!(
                f.message.contains("is not inside a git repository"),
                "{tool}: {}",
                f.message
            );
        }
    }
    let gone = ToolCtx {
        cwd: ctx.cwd.join("removed"),
        ..ToolCtx::for_tests(d.path())
    };
    for (tool, f) in failures(&gone, &json!({})) {
        assert!(refusal(&f), "{tool}: {f:?}");
    }
}

/// A repository that is found and does not open (its config is not config) is
/// no mistake of the call's: it stays a failure of the tool, and says it was
/// found.
#[test]
fn a_repository_that_is_found_and_does_not_open_stays_a_failure_of_the_tool() {
    let d = tempfile::tempdir().unwrap();
    let dot = d.path().join(".git");
    fs::create_dir_all(dot.join("objects")).unwrap();
    fs::create_dir_all(dot.join("refs/heads")).unwrap();
    fs::write(dot.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(dot.join("config"), "[core\n\tnot = = config\n").unwrap();
    assert!(gix::discover::upwards(d.path()).is_ok(), "it is found");
    let ctx = ToolCtx::for_tests(d.path());
    for (tool, f) in failures(&ctx, &json!({})) {
        assert!(!refusal(&f), "{tool}: {f:?}");
        assert!(f.message.contains("does not open"), "{tool}: {}", f.message);
    }
}

#[test]
fn a_bare_repository_is_a_refusal() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let bare = d.path().join("remote.git");
    fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let ctx = ToolCtx::for_tests(&bare);
    for (tool, f) in failures(&ctx, &json!({})) {
        assert!(refusal(&f), "{tool}: {f:?}");
        assert!(
            f.message.contains("no working tree"),
            "{tool}: {}",
            f.message
        );
    }
}

#[test]
fn a_working_tree_set_outside_the_roots_is_a_refusal() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("repo");
    let outside = d.path().join("outside");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(
        &root,
        &["config", "core.worktree", outside.to_str().unwrap()],
    );
    let ctx = ToolCtx::for_tests(&root);
    for (tool, f) in failures(&ctx, &json!({})) {
        assert!(refusal(&f), "{tool}: {f:?}");
        assert!(
            f.message.contains("has its working tree at"),
            "{tool}: {}",
            f.message
        );
    }
}

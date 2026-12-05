//! `git.status`'s tests (the owner's amendment to #230, 2026-12-05) on real repositories: a clean tree, each group,
//! a conflict, an upstream ahead and behind, a detached and an unborn head, the cap, the floor, a root inside a larger
//! repository, and the plan the gate reads. The fixtures build repositories with the git CLI, as `git.rs`'s do, with
//! no global config.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use crate::git_status::{status as run_status, Limits, Status};
use crate::{default_registry, Access, Retry, Tool, ToolClass, ToolCtx};

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Tester")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "Tester")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .status()
        .unwrap();
    assert!(st.success(), "git {args:?}");
}

fn has_git() -> bool {
    Command::new("git").arg("--version").output().is_ok()
}

fn put(root: &Path, name: &str, text: &str) {
    let p = root.join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// A repository on `main` with `a.txt` and `b.txt` committed.
fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(r, "a.txt", "one\ntwo\n");
    put(r, "b.txt", "keep\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "first"]);
    d
}

fn status(root: &Path, input: Value) -> crate::ToolOutput {
    Status.run(&input, &ToolCtx::for_tests(root)).unwrap()
}

fn lines(out: &crate::ToolOutput) -> Vec<&str> {
    out.text.lines().collect()
}

#[test]
fn a_clean_tree_says_so_with_its_branch_and_no_upstream() {
    if !has_git() {
        return;
    }
    let d = repo();
    let out = status(d.path(), json!({}));
    assert_eq!(
        lines(&out),
        [
            "On branch main",
            "Upstream: none set",
            "Working tree clean."
        ]
    );
    assert_eq!(out.meta["staged"], 0);
    assert_eq!(out.meta["head"]["branch"], "main");
}

/// Each group, with its letters, in path order; an ignored file is not there, a hidden one is; a directory with
/// nothing tracked in it is one `dir/`; a file in a tracked directory is itself.
#[test]
fn each_group_is_listed_with_its_letters_in_path_order() {
    if !has_git() {
        return;
    }
    let d = repo();
    let r = d.path();
    put(r, ".gitignore", "ignored.log\n");
    put(r, "keep.txt", "k\n");
    put(r, "gone.txt", "g\n");
    put(r, "keepdir/tracked.txt", "t\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "base"]);
    // staged: an add, a modify (and modified again after), a delete
    put(r, "added.txt", "new\n");
    git(r, &["add", "added.txt"]);
    put(r, "a.txt", "one\nTWO\n");
    git(r, &["add", "a.txt"]);
    put(r, "a.txt", "one\nTWO\nthree\n");
    git(r, &["rm", "-q", "b.txt"]);
    // unstaged: a modify and a delete
    put(r, "keep.txt", "changed\n");
    fs::remove_file(r.join("gone.txt")).unwrap();
    // untracked
    put(r, "ignored.log", "x\n");
    put(r, ".hidden", "h\n");
    put(r, "newdir/one.txt", "1\n");
    put(r, "newdir/deeper/two.txt", "2\n");
    put(r, "keepdir/loose.txt", "l\n");
    let out = status(r, json!({}));
    let t = &out.text;
    assert!(
        t.contains("Staged (3):\n  M a.txt\n  A added.txt\n  D b.txt\n"),
        "{t}"
    );
    assert!(
        t.contains("Unstaged (3):\n  M a.txt\n  D gone.txt\n  M keep.txt\n"),
        "{t}"
    );
    assert!(
        t.contains("Untracked (3):\n  .hidden\n  keepdir/loose.txt\n  newdir/"),
        "{t}"
    );
    assert!(!t.contains("ignored.log"), "{t}");
    assert!(
        !t.contains("newdir/one.txt"),
        "a directory with nothing tracked in it is one dir/: {t}"
    );
    assert!(
        !t.contains("Working tree clean") && !t.contains("Conflicted"),
        "{t}"
    );
    assert_eq!(
        (
            out.meta["staged"].as_u64(),
            out.meta["unstaged"].as_u64(),
            out.meta["untracked"].as_u64()
        ),
        (Some(3), Some(3), Some(3))
    );
}

/// A touch that changes no bytes is not a change; a changed byte is.
#[test]
fn a_touch_is_not_a_change() {
    if !has_git() {
        return;
    }
    let d = repo();
    let r = d.path();
    put(r, "a.txt", "one\ntwo\n");
    assert_eq!(lines(&status(r, json!({})))[2], "Working tree clean.");
    put(r, "a.txt", "one\nTWO\n");
    let out = status(r, json!({}));
    assert!(
        out.text.contains("Unstaged (1):\n  M a.txt"),
        "{}",
        out.text
    );
}

#[test]
fn a_merge_conflict_is_listed_and_the_state_is_said() {
    if !has_git() {
        return;
    }
    let d = repo();
    let r = d.path();
    git(r, &["checkout", "-q", "-b", "other"]);
    put(r, "a.txt", "one\nother\n");
    git(r, &["commit", "-q", "-am", "other side"]);
    git(r, &["checkout", "-q", "main"]);
    put(r, "a.txt", "one\nmain\n");
    git(r, &["commit", "-q", "-am", "main side"]);
    let st = Command::new("git")
        .args(["merge", "other"])
        .current_dir(r)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "T")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "T")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(!st.status.success(), "the merge must conflict");
    let out = status(r, json!({}));
    assert!(
        out.text.contains("State: a merge is in progress"),
        "{}",
        out.text
    );
    assert!(
        out.text.contains("Conflicted (1):\n  a.txt"),
        "{}",
        out.text
    );
    assert_eq!(out.meta["conflicted"], 1);
    assert!(!out.text.contains("Working tree clean"));
    assert!(
        !out.text.contains("Untracked"),
        "a conflicted file is not also untracked: {}",
        out.text
    );
}

/// Run `git merge BRANCH` where it must conflict.
fn merge_that_conflicts(r: &Path, branch: &str) {
    let st = Command::new("git")
        .args(["merge", branch])
        .current_dir(r)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "T")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "T")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(!st.status.success(), "the merge must conflict");
}

/// A path both sides added, in a directory with nothing else tracked, is conflicted and nothing else: its file is
/// not untracked, and neither is its directory.
#[test]
fn a_conflicted_path_is_not_untracked_not_even_as_its_directory() {
    if !has_git() {
        return;
    }
    let d = repo();
    let r = d.path();
    git(r, &["checkout", "-q", "-b", "other"]);
    put(r, "only/c.txt", "from other\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "other adds it"]);
    git(r, &["checkout", "-q", "main"]);
    put(r, "only/c.txt", "from main\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "main adds it"]);
    merge_that_conflicts(r, "other");
    let out = status(r, json!({}));
    assert!(
        out.text.contains("Conflicted (1):\n  only/c.txt"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("Untracked"), "{}", out.text);
    assert_eq!(out.meta["untracked"], 0, "{}", out.meta);
}

fn set_mtime(path: &Path, at: std::time::SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

/// A file replaced by one of the same size, its modified time put back, is not clean: git's own shortcut also reads
/// the changed time and the inode, and anything that differs is compared by its bytes.
#[test]
fn a_file_replaced_by_one_of_the_same_size_and_its_old_mtime_is_not_called_clean() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(r, "a.txt", "aaaa\n");
    // An old modified time before it is added: the entry is older than the index that holds it.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
    set_mtime(&r.join("a.txt"), old);
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "first"]);
    assert!(
        status(r, json!({})).text.contains("Working tree clean"),
        "{}",
        status(r, json!({})).text
    );
    // The same size, other bytes, the old modified time back.
    fs::write(r.join("a.txt"), "bbbb\n").unwrap();
    set_mtime(&r.join("a.txt"), old);
    let out = status(r, json!({}));
    assert!(
        out.text.contains("Unstaged (1):\n  M a.txt"),
        "{}",
        out.text
    );
    assert_eq!(out.meta["unstaged"], 1, "{}", out.meta);
}

#[test]
fn an_upstream_is_ahead_and_behind_and_a_missing_one_is_said() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let bare = d.path().join("remote.git");
    let one = d.path().join("one");
    let two = d.path().join("two");
    fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    git(d.path(), &["clone", "-q", bare.to_str().unwrap(), "one"]);
    put(&one, "f.txt", "1\n");
    git(&one, &["add", "."]);
    git(&one, &["commit", "-q", "-m", "c1"]);
    git(&one, &["push", "-q", "origin", "main"]);
    git(
        &one,
        &["branch", "-q", "--set-upstream-to=origin/main", "main"],
    );
    assert_eq!(
        lines(&status(&one, json!({})))[1],
        "Upstream: origin/main (up to date)"
    );
    // One commit ahead.
    put(&one, "f.txt", "1\n2\n");
    git(&one, &["commit", "-q", "-am", "ahead"]);
    // And the remote moves on two commits.
    git(d.path(), &["clone", "-q", bare.to_str().unwrap(), "two"]);
    for n in ["x", "y"] {
        put(&two, &format!("{n}.txt"), n);
        git(&two, &["add", "."]);
        git(&two, &["commit", "-q", "-m", n]);
    }
    git(&two, &["push", "-q", "origin", "main"]);
    git(&one, &["fetch", "-q"]);
    let out = status(&one, json!({}));
    assert_eq!(
        lines(&out)[1],
        "Upstream: origin/main: ahead 1, behind 2",
        "{}",
        out.text
    );
    assert_eq!(out.meta["upstream"]["ahead"], 1);
    assert_eq!(out.meta["upstream"]["behind"], 2);
    // A branch whose upstream is configured and was never fetched.
    git(&one, &["checkout", "-q", "-b", "topic"]);
    git(&one, &["config", "branch.topic.remote", "origin"]);
    git(&one, &["config", "branch.topic.merge", "refs/heads/topic"]);
    let out = status(&one, json!({}));
    assert!(
        lines(&out)[1].starts_with("Upstream: origin/topic (its tracking ref is not here"),
        "{}",
        out.text
    );
}

#[test]
fn a_detached_head_and_an_unborn_branch_are_said() {
    if !has_git() {
        return;
    }
    let d = repo();
    git(d.path(), &["checkout", "-q", "--detach"]);
    let out = status(d.path(), json!({}));
    assert!(
        lines(&out)[0].starts_with("HEAD detached at "),
        "{}",
        out.text
    );
    assert_eq!(lines(&out)[1], "Upstream: none set");
    let e = tempfile::tempdir().unwrap();
    git(e.path(), &["init", "-q", "-b", "fresh"]);
    put(e.path(), "x.txt", "x\n");
    let out = status(e.path(), json!({}));
    assert_eq!(lines(&out)[0], "On branch fresh, with no commits yet");
    assert!(out.text.contains("Untracked (1):\n  x.txt"), "{}", out.text);
    git(e.path(), &["add", "x.txt"]);
    let out = status(e.path(), json!({}));
    assert!(out.text.contains("Staged (1):\n  A x.txt"), "{}", out.text);
}

#[test]
fn a_group_lists_max_and_says_how_many_more() {
    if !has_git() {
        return;
    }
    let d = repo();
    for i in 0..120 {
        put(d.path(), &format!("u/f{i:03}.txt"), "x");
    }
    // One directory collapses; ask for the files themselves by tracking the directory first.
    put(d.path(), "u/tracked.txt", "t");
    git(d.path(), &["add", "u/tracked.txt"]);
    git(d.path(), &["commit", "-q", "-m", "u"]);
    let out = status(d.path(), json!({"max": 5}));
    assert!(out.text.contains("Untracked (120):"), "{}", out.text);
    assert_eq!(
        out.text.lines().filter(|l| l.starts_with("  u/f")).count(),
        5
    );
    assert!(
        out.text.contains(
            "  … and 115 more, in path order: git_status with a higher max (to 500) lists them"
        ),
        "{}",
        out.text
    );
    assert!(Status
        .run(&json!({"max": 0}), &ToolCtx::for_tests(d.path()))
        .is_err());
    assert!(Status
        .run(&json!({"max": 501}), &ToolCtx::for_tests(d.path()))
        .is_err());
}

#[test]
fn the_floor_is_never_read_and_is_counted() {
    if !has_git() {
        return;
    }
    let d = repo();
    let root = d.path().canonicalize().unwrap();
    put(&root, "state/key", "ssh\n");
    put(&root, "state/more/key2", "ssh\n");
    put(&root, "visible.txt", "v\n");
    let mut c = ToolCtx::for_tests(&root);
    c.floor = vec![root.join("state")];
    let out = Status.run(&json!({}), &c).unwrap();
    assert!(
        out.text.contains("Untracked (1):\n  visible.txt"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("key"), "{}", out.text);
    assert!(
        out.text
            .contains("[1 path on the floor (Theseus's own state) not shown]"),
        "{}",
        out.text
    );
    assert_eq!(out.meta["not_shown"]["floor"], 1);
}

#[test]
fn a_root_inside_a_larger_repository_sees_only_its_part() {
    if !has_git() {
        return;
    }
    let d = repo();
    let root = d.path().canonicalize().unwrap();
    put(&root, "sub/in.txt", "in\n");
    put(&root, "outside.txt", "out\n");
    let mut c = ToolCtx::for_tests(&root.join("sub"));
    c.roots = vec![root.join("sub")];
    let out = Status.run(&json!({}), &c).unwrap();
    assert!(out.text.starts_with("limited to "), "{}", out.text);
    assert!(
        out.text.contains("Untracked (1):\n  sub/in.txt"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("outside.txt"), "{}", out.text);
    assert_eq!(
        out.meta["limited_to"],
        root.join("sub").to_string_lossy().as_ref()
    );
}

/// A name with a newline and an escape in it is one line.
#[test]
fn an_odd_file_name_is_one_line() {
    if !has_git() {
        return;
    }
    let d = repo();
    put(d.path(), "odd\nname\u{1b}[31m.txt", "x\n");
    let out = status(d.path(), json!({}));
    let untracked: Vec<&str> = out
        .text
        .lines()
        .skip_while(|l| !l.starts_with("Untracked"))
        .skip(1)
        .collect();
    assert_eq!(untracked.len(), 1, "{}", out.text);
    assert_eq!(untracked[0], "  odd name [31m.txt");
}

/// A nested repository is one `dir/`, never entered.
#[test]
fn a_nested_repository_is_one_directory() {
    if !has_git() {
        return;
    }
    let d = repo();
    let inner = d.path().join("vendor/inner");
    fs::create_dir_all(&inner).unwrap();
    git(&inner, &["init", "-q", "-b", "main"]);
    put(&inner, "z.txt", "z\n");
    let out = status(d.path(), json!({}));
    assert!(
        out.text.contains("Untracked (1):\n  vendor/inner/"),
        "{}",
        out.text
    );
}

/// A tracked file that changed and is over the compare limit is `?`, said so.
#[test]
fn a_changed_stat_on_a_large_file_is_not_compared_and_says_so() {
    if !has_git() {
        return;
    }
    let d = repo();
    let big = vec![b'x'; 5 * 1024 * 1024];
    fs::write(d.path().join("big.bin"), &big).unwrap();
    git(d.path(), &["add", "big.bin"]);
    git(d.path(), &["commit", "-q", "-m", "big"]);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    fs::write(d.path().join("big.bin"), &big).unwrap();
    let out = status(d.path(), json!({}));
    assert!(
        out.text.contains("Unstaged (1):\n  ? big.bin"),
        "{}",
        out.text
    );
    assert!(
        out.text.contains(
            "[? is a tracked file whose stat moved and which is too large to compare (4.0 MB)"
        ),
        "{}",
        out.text
    );
}

/// The scans' limits are said when they are met.
#[test]
fn a_limit_met_is_said() {
    if !has_git() {
        return;
    }
    let d = repo();
    for i in 0..30 {
        put(d.path(), &format!("many/f{i}.txt"), "x");
    }
    put(d.path(), "many/tracked.txt", "t");
    git(d.path(), &["add", "many/tracked.txt"]);
    git(d.path(), &["commit", "-q", "-m", "m"]);
    let c = ToolCtx::for_tests(d.path());
    let r = crate::git::open(&c, None).unwrap();
    let lim = Limits {
        walk: 10,
        ..Limits::DEFAULT
    };
    let out = run_status(&c, &r, 50, true, lim).unwrap();
    assert!(
        out.text
            .contains("the walk for untracked files stopped at its limit of 10 entries"),
        "{}",
        out.text
    );
}

#[test]
fn not_a_repository_is_a_failure_in_words_and_the_plan_is_a_read_of_the_directory() {
    let d = tempfile::tempdir().unwrap();
    std::env::set_var("GIT_CEILING_DIRECTORIES", d.path().parent().unwrap());
    let c = ToolCtx::for_tests(d.path());
    let e = Status.run(&json!({}), &c).unwrap_err();
    assert!(
        e.message.contains("is not inside a git repository"),
        "{}",
        e.message
    );
    let p = Status.plan(&json!({"path": "sub"}), &c).unwrap();
    assert_eq!(p.resources.len(), 1);
    assert_eq!(p.resources[0].access, Access::Read);
    assert_eq!(p.resources[0].path, c.resolve("sub"));
    assert_eq!(Status.class(), ToolClass::Read);
    assert_eq!(Status.retry(), Retry::SafeToRepeat);
    assert_eq!(Status.wire_name(), "git_status");
    assert_eq!(Status.family(), "git");
    let reg = default_registry();
    assert!(reg.get("git.status").is_some());
    let s = Status.input_schema();
    assert_eq!(s["additionalProperties"], false);
    assert!(Status.plan(&json!({"max": 0}), &c).is_err());
    assert!(Status.plan(&json!({"depth": 1}), &c).is_err());
}

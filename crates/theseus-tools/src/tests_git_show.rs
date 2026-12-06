//! `git.show`'s tests (the owner's amendment to #230, 2026-12-05) on real repositories: a commit's header and stat,
//! the diff and its caps, a merge and a root commit, a file at a revision as a numbered window, the cases a file
//! is not text, the floor and the roots checked before a blob is read, and the plan the gate reads. The fixtures
//! build repositories with the git CLI and no global config, as `git.rs`'s do, at fixed dates.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use crate::git_show::Show;
use crate::{default_registry, Access, Retry, Tool, ToolClass, ToolCtx};

const AT: &str = "2026-12-05T16:12:01+0000";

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
        .env("GIT_AUTHOR_DATE", AT)
        .env("GIT_COMMITTER_DATE", AT)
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

/// A repository on `main` with two commits: `a.txt` and `b.txt`, then `a.txt` changed and `new.txt` added.
fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(r, "a.txt", "one\ntwo\nthree\n");
    put(r, "b.txt", "keep\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "first"]);
    put(r, "a.txt", "one\nTWO\nthree\n");
    put(r, "new.txt", "fresh\n");
    git(r, &["add", "."]);
    git(
        r,
        &[
            "commit",
            "-q",
            "-m",
            "second: change a\n\nA body line.\nAnd another.",
        ],
    );
    d
}

fn show(root: &Path, input: Value) -> crate::ToolOutput {
    Show.run(&input, &ToolCtx::for_tests(root)).unwrap()
}

#[test]
fn a_commit_is_its_header_and_its_stat_with_no_diff_unless_asked() {
    if !has_git() {
        return;
    }
    let d = repo();
    let out = show(d.path(), json!({}));
    let t = &out.text;
    let lines: Vec<&str> = t.lines().collect();
    assert!(
        lines[0].starts_with("commit ") && lines[0].len() == "commit ".len() + 40,
        "{t}"
    );
    assert!(
        lines[1].starts_with("Parents: ") && lines[1].len() == "Parents: ".len() + 8,
        "{t}"
    );
    assert_eq!(lines[2], "Author: Tester, 2026-12-05 16:12Z");
    assert_eq!(
        lines[3], "",
        "the committer line is left out when it is the author: {t}"
    );
    assert_eq!(lines[4], "    second: change a");
    assert_eq!(lines[6], "    A body line.");
    assert_eq!(lines[7], "    And another.");
    assert!(t.contains("\n2 files changed, +2 -1\n"), "{t}");
    assert!(
        t.contains("\na.txt | +1 -1\n") && t.contains("\nnew.txt | +1 -0 (new)"),
        "{t}"
    );
    assert!(!t.contains("@@"), "no diff unless asked: {t}");
    assert_eq!(out.meta["files"], 2);
    assert_eq!(out.meta["insertions"], 2);
    assert_eq!(out.meta["deletions"], 1);
    assert_eq!(out.meta["parents"], 1);
    // The diff is added when asked.
    let out = show(d.path(), json!({"diff": true}));
    assert!(
        out.text.contains("@@") && out.text.contains("-two") && out.text.contains("+TWO"),
        "{}",
        out.text
    );
    assert!(
        out.text.contains("diff --git a/new.txt b/new.txt") && out.text.contains("+fresh"),
        "{}",
        out.text
    );
}

/// A revision other than HEAD, a tag, and a different committer.
#[test]
fn a_revision_is_read_by_any_name_and_a_different_committer_is_said() {
    if !has_git() {
        return;
    }
    let d = repo();
    let r = d.path();
    let first = show(r, json!({"rev": "HEAD~1"}));
    assert!(
        first.text.contains("    first")
            && first
                .text
                .contains("2 files changed (a root commit: against the empty tree), +4 -0"),
        "{}",
        first.text
    );
    assert!(
        !first.text.contains("Parents:"),
        "a root commit has none: {}",
        first.text
    );
    assert!(
        first
            .text
            .contains("(a root commit: against the empty tree)"),
        "{}",
        first.text
    );
    git(r, &["tag", "-a", "v1", "-m", "release one"]);
    let tag = show(r, json!({"rev": "v1"}));
    assert!(tag.text.contains("second: change a"), "{}", tag.text);
    let hash = tag.meta["commit"].as_str().unwrap().to_string();
    let by_hash = show(r, json!({"rev": &hash[..10]}));
    assert!(
        by_hash.text.starts_with(&format!("commit {hash}")),
        "{}",
        by_hash.text
    );
    // Someone else committed it.
    Command::new("git")
        .args(["commit", "-q", "--amend", "--no-edit", "--reset-author"])
        .current_dir(r)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Author")
        .env("GIT_AUTHOR_EMAIL", "a@example.com")
        .env("GIT_COMMITTER_NAME", "Committer")
        .env("GIT_COMMITTER_EMAIL", "c@example.com")
        .env("GIT_AUTHOR_DATE", AT)
        .env("GIT_COMMITTER_DATE", "2026-12-06T01:00:00+0000")
        .status()
        .unwrap();
    let out = show(r, json!({}));
    assert!(
        out.text
            .contains("Author: Author, 2026-12-05 16:12Z\nCommitter: Committer, 2026-12-06 01:00Z"),
        "{}",
        out.text
    );
}

#[test]
fn a_merge_is_shown_against_its_first_parent() {
    if !has_git() {
        return;
    }
    let d = repo();
    let r = d.path();
    git(r, &["checkout", "-q", "-b", "side"]);
    put(r, "side.txt", "s\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "side"]);
    git(r, &["checkout", "-q", "main"]);
    git(r, &["merge", "-q", "--no-ff", "-m", "merge side", "side"]);
    let out = show(r, json!({}));
    assert!(
        out.text.contains("Parents: ")
            && out.text.lines().nth(1).unwrap().len() == "Parents: ".len() + 17,
        "{}",
        out.text
    );
    assert!(
        out.text
            .contains("1 file changed (a merge: against its first parent), +1 -0"),
        "{}",
        out.text
    );
    assert!(out.text.contains("side.txt | +1 -0 (new)"), "{}", out.text);
    assert_eq!(out.meta["parents"], 2);
}

/// A file's diff is cut at its cap, the call's at its own, and each says how to read on.
#[test]
fn the_diff_is_capped_per_file_and_per_call_and_says_how_to_read_on() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(r, "base.txt", "x\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "base"]);
    put(r, "huge.txt", &"0123456789\n".repeat(2_000));
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "huge"]);
    let out = show(r, json!({"diff": true}));
    assert!(
        out.text
            .contains("[this file's diff is cut at 8000 characters"),
        "{}",
        out.text
    );
    assert!(out.text.len() < 12_000, "{}", out.text.len());
    // Ten files whose diffs are each about 7,000 characters are over the call's 40,000.
    for i in 0..10 {
        put(
            r,
            &format!("f{i}.txt"),
            &format!("{}\n", "abcdefghi ".repeat(700)),
        );
    }
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "ten"]);
    let out = show(r, json!({"diff": true}));
    assert!(
        out.text
            .contains("[the diff shows 5 of 10 files; git_diff with rev "),
        "{}",
        out.text
    );
    assert!(
        out.text.contains(" and paths reads the rest]"),
        "{}",
        out.text
    );
    assert!(out.text.len() < 45_000, "{}", out.text.len());
    assert!(out.meta["diffed"].as_u64().unwrap() < 10);
}

/// The stat covers 300 files and says how many more there are.
#[test]
fn the_stat_covers_300_files_and_says_how_many_more() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    for i in 0..320 {
        put(r, &format!("d/f{i:03}.txt"), "x\n");
    }
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "many"]);
    let out = show(r, json!({}));
    assert!(
        out.text
            .contains("320 files changed (a root commit: against the empty tree), +300 -0"),
        "{}",
        out.text
    );
    assert_eq!(
        out.text.lines().filter(|l| l.starts_with("d/f")).count(),
        300
    );
    assert!(
        out.text
            .contains("[the stat covers the first 300 of 320 files, in path order"),
        "{}",
        out.text
    );
}

/// A file at a revision is a numbered window, as `fs.read` gives one; `offset` and `limit` read on.
#[test]
fn a_file_at_a_revision_is_a_numbered_window() {
    if !has_git() {
        return;
    }
    let d = repo();
    let r = d.path();
    let now = show(r, json!({"file": "a.txt"}));
    assert_eq!(
        now.text.lines().collect::<Vec<_>>()[1..],
        ["     1\tone", "     2\tTWO", "     3\tthree"]
    );
    assert!(now.text.starts_with("a.txt at HEAD ("), "{}", now.text);
    let before = show(r, json!({"file": "a.txt", "rev": "HEAD~1"}));
    assert!(
        before.text.contains("     2\ttwo") && !before.text.contains("TWO"),
        "{}",
        before.text
    );
    assert_eq!(before.meta["lines_total"], 3);
    // A window, and the footer that reads on.
    let win = show(r, json!({"file": "a.txt", "offset": 2, "limit": 1}));
    assert!(
        win.text.contains("     2\tTWO") && !win.text.contains("     3\t"),
        "{}",
        win.text
    );
    assert!(
        win.text
            .contains("[showing lines 2-2 of 3; pass offset=3 to read on]"),
        "{}",
        win.text
    );
    let past = show(r, json!({"file": "a.txt", "offset": 9}));
    assert!(
        past.text
            .contains("(offset 9 is past the end: the file has 3 lines)"),
        "{}",
        past.text
    );
    // The working tree is not consulted: a file changed since is read as it was.
    put(r, "a.txt", "worktree only\n");
    assert!(show(r, json!({"file": "a.txt"}))
        .text
        .contains("     2\tTWO"));
    put(r, "empty.txt", "");
    git(r, &["add", "empty.txt"]);
    git(r, &["commit", "-q", "-m", "empty"]);
    assert!(show(r, json!({"file": "empty.txt"}))
        .text
        .contains("(empty file)"));
}

/// A long line is cut as `fs.read` cuts one, and the window stops at the last whole line that fits.
#[test]
fn a_long_line_is_cut_and_the_window_stops_at_a_whole_line() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    let long = "y".repeat(3_000);
    put(r, "w.txt", &format!("{long}\nshort\n"));
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "w"]);
    let out = show(r, json!({"file": "w.txt"}));
    assert!(
        out.text.contains("… [line truncated]") && out.text.contains("     2\tshort"),
        "{}",
        out.text
    );
    // A window narrower than the bytes the call may read ends before its rows would be cut part-way.
    put(r, "many.txt", &"line of text\n".repeat(30_000));
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "many"]);
    let out = Show
        .run(&json!({"file": "many.txt"}), &{
            let mut c = ToolCtx::for_tests(r);
            c.max_read_bytes = 1_000;
            c
        })
        .unwrap();
    let rows = out
        .text
        .lines()
        .filter(|l| l.contains("\tline of text"))
        .count();
    assert!(rows > 0 && rows < 80, "{rows}");
    assert!(
        out.text.contains(&format!(
            "[showing lines 1-{rows} of 30000; pass offset={} to read on]",
            rows + 1
        )),
        "{}",
        out.text
    );
}

/// A file that is not text, a link, a directory, a submodule and a missing path are each said in words.
#[test]
fn a_binary_a_link_a_directory_and_a_missing_path_are_said() {
    if !has_git() {
        return;
    }
    let d = repo();
    let r = d.path();
    fs::write(
        r.join("img.bin"),
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x10\0\0\0\x10\x08\x02\0\0\0",
    )
    .unwrap();
    std::os::unix::fs::symlink("a.txt", r.join("lnk")).unwrap();
    put(r, "sub/x.txt", "x\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "more"]);
    let bin = show(r, json!({"file": "img.bin"}));
    assert!(
        bin.text.contains("is a PNG image") || bin.text.contains("is a binary file"),
        "{}",
        bin.text
    );
    assert!(
        bin.text.contains("git_show returns text only"),
        "{}",
        bin.text
    );
    assert_eq!(bin.meta["binary"], true);
    let link = show(r, json!({"file": "lnk"}));
    assert!(
        link.text.contains("a symbolic link to a.txt"),
        "{}",
        link.text
    );
    let e = Show
        .run(&json!({"file": "sub"}), &ToolCtx::for_tests(r))
        .unwrap_err();
    assert!(
        e.message
            .contains("sub is a directory at HEAD: name a file in it"),
        "{}",
        e.message
    );
    assert_eq!(e.meta["refusal"], true);
    let e = Show
        .run(&json!({"file": "nope.txt"}), &ToolCtx::for_tests(r))
        .unwrap_err();
    assert!(
        e.message.contains("nope.txt is not in HEAD ("),
        "{}",
        e.message
    );
    let e = Show
        .run(&json!({"rev": "nope"}), &ToolCtx::for_tests(r))
        .unwrap_err();
    assert!(
        e.message.contains("unknown revision \"nope\""),
        "{}",
        e.message
    );
    let e = Show
        .run(&json!({"rev": "HEAD^{tree}"}), &ToolCtx::for_tests(r))
        .unwrap_err();
    assert!(e.message.contains("is not a commit"), "{}", e.message);
}

/// A blob past what `fs.read` reads whole is not read: its size is, and the way to see what changed in it.
#[test]
fn a_file_past_the_read_cap_is_refused_before_it_is_loaded() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(r, "big.txt", &"b\n".repeat(9 * 1024 * 1024));
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "big"]);
    let e = Show
        .run(&json!({"file": "big.txt"}), &ToolCtx::for_tests(r))
        .unwrap_err();
    assert!(
        e.message
            .contains("is 18.0 MB at HEAD, over the 16.0 MB git_show reads of a file"),
        "{}",
        e.message
    );
}

/// The floor: a file on it is refused by name, never read, and a commit that touched it says how many paths it
/// left out and shows nothing of them, with the diff asked for too.
#[test]
fn the_floor_is_checked_before_a_blob_is_read() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    put(&root, "ok.txt", "visible\n");
    put(&root, "state/key", "FLOOR-SECRET-9c1e\n");
    put(&root, "state/deep/key2", "FLOOR-SECRET-2b8d\n");
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "with state"]);
    let mut c = ToolCtx::for_tests(&root);
    c.floor = vec![root.join("state")];
    let e = Show.run(&json!({"file": "state/key"}), &c).unwrap_err();
    assert!(
        e.message
            .contains("state/key is on the floor (Theseus's own state): git_show does not read it"),
        "{}",
        e.message
    );
    assert!(!e.message.contains("FLOOR-SECRET"));
    let out = Show.run(&json!({"diff": true}), &c).unwrap();
    assert!(
        out.text.contains("ok.txt | +1 -0 (new)") && out.text.contains("+visible"),
        "{}",
        out.text
    );
    assert!(
        !out.text.contains("FLOOR-SECRET") && !out.text.contains("state/key"),
        "{}",
        out.text
    );
    assert!(
        out.text
            .contains("[2 paths on the floor (Theseus's own state) not shown]"),
        "{}",
        out.text
    );
    assert_eq!(out.meta["not_shown"]["floor"], 2);
}

/// A root inside a larger repository sees only its part, says so, and refuses a file outside it.
#[test]
fn a_root_inside_a_larger_repository_sees_only_its_part() {
    if !has_git() {
        return;
    }
    let d = repo();
    let root = d.path().canonicalize().unwrap();
    put(&root, "sub/in.txt", "in\n");
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "sub"]);
    let mut c = ToolCtx::for_tests(&root.join("sub"));
    c.roots = vec![root.join("sub")];
    let out = Show.run(&json!({}), &c).unwrap();
    assert!(out.text.starts_with("limited to "), "{}", out.text);
    assert!(
        out.text.contains("1 file changed, +1 -0") && out.text.contains("sub/in.txt | +1 -0 (new)"),
        "{}",
        out.text
    );
    assert!(!out.text.contains("a.txt"), "{}", out.text);
    let e = Show.run(&json!({"file": "a.txt"}), &c).unwrap_err();
    assert!(e.message.contains("is outside "), "{}", e.message);
    assert!(Show
        .run(&json!({"file": "sub/in.txt"}), &c)
        .unwrap()
        .text
        .contains("     1\tin"));
}

/// Names and messages from the repository are one line each.
#[test]
fn an_odd_path_and_an_odd_message_are_one_line() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(r, "odd\nname\u{1b}[31m.txt", "x\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "msg with \u{7}bell\ttab"]);
    let out = show(r, json!({"diff": true}));
    assert!(out.text.contains("    msg with  bell tab"), "{}", out.text);
    assert!(
        out.text.contains("odd name [31m.txt | +1 -0 (new)"),
        "{}",
        out.text
    );
    assert!(
        !out.text.contains('\u{1b}') && !out.text.contains('\u{7}'),
        "{:?}",
        out.text
    );
}

#[test]
fn the_input_is_checked_and_the_plan_is_a_read_of_the_directory() {
    let d = tempfile::tempdir().unwrap();
    let c = ToolCtx::for_tests(d.path());
    for bad in [
        json!({"offset": 2}),
        json!({"limit": 5}),
        json!({"file": "a", "diff": true}),
        json!({"file": "a", "offset": 0}),
        json!({"file": "a", "limit": 0}),
        json!({"file": "a", "limit": 2001}),
        json!({"file": "  "}),
        json!({"depth": 1}),
    ] {
        assert!(Show.plan(&bad, &c).is_err(), "{bad}");
    }
    let p = Show
        .plan(&json!({"rev": "main~2", "file": "src/x.rs"}), &c)
        .unwrap();
    assert_eq!(
        p.summary,
        format!("git show main~2:src/x.rs in {}", c.cwd.display())
    );
    assert_eq!(p.resources.len(), 1);
    assert_eq!(p.resources[0].access, Access::Read);
    assert_eq!(p.resources[0].path, c.cwd);
    assert_eq!(Show.class(), ToolClass::Read);
    assert_eq!(Show.retry(), Retry::SafeToRepeat);
    assert_eq!(Show.wire_name(), "git_show");
    assert_eq!(Show.family(), "git");
    assert_eq!(
        Show.result_max_chars(),
        Some(crate::fs_read_cap::FS_READ_MAX_CHARS)
    );
    assert!(default_registry().get("git.show").is_some());
    let s = Show.input_schema();
    assert_eq!(s["additionalProperties"], false);
    assert_eq!(s["properties"]["limit"]["maximum"], 2000);
    // A refusal, not a fault.
    std::env::set_var("GIT_CEILING_DIRECTORIES", d.path().parent().unwrap());
    let e = Show.run(&json!({"offset": 2}), &c).unwrap_err();
    assert_eq!(e.meta["refusal"], true);
    let e = Show.run(&json!({}), &c).unwrap_err();
    assert!(
        e.message.contains("is not inside a git repository"),
        "{}",
        e.message
    );
}

// ---------------------------------------------------------------- what a commit's stat reads, and how a long line is cut

/// A commit that changes a blob over 256 KiB counts the small files, says the large one was not read, and its diff
/// says so too: the stat never loads a side it cannot afford.
#[test]
fn a_large_blob_is_not_read_into_the_stat_and_the_stat_says_so() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(r, "big.txt", "x\n");
    put(r, "small.txt", "one\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "first"]);
    put(r, "big.txt", &"row of text\n".repeat(30_000));
    put(r, "small.txt", "one\ntwo\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "second"]);
    let out = show(r, json!({"diff": true}));
    let t = &out.text;
    assert!(
        t.contains("\n2 files changed, +1 -0\n")
            && t.contains("\nbig.txt | not counted: a side is over 256 KiB\n")
            && t.contains("\nsmall.txt | +1 -0\n"),
        "{t}"
    );
    assert!(
        t.contains(
            "[1 file was not counted: a side over 256 KiB, or the call's 16 MiB read spent;"
        ),
        "{t}"
    );
    assert!(
        t.contains("diff --git a/big.txt b/big.txt\n[not shown: a side is over 256 KiB]\n")
            && t.contains("+two"),
        "{t}"
    );
    assert!(
        !t.contains("row of text"),
        "the large blob was not read into the answer"
    );
    assert_eq!(out.meta["not_counted"], 1);
    assert_eq!(out.meta["files"], 2);
}

/// The files of one call are read to a limit in all: a commit of 80 files of 230,000 bytes counts the first 72
/// (16 MiB) and says the other 8 were not counted, in the default stat-only form.
#[test]
fn the_files_of_one_commit_are_read_to_a_limit_in_all() {
    if !has_git() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(r, "a.txt", "one\n");
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "first"]);
    for i in 0..80 {
        put(r, &format!("f{i:02}.txt"), &"row\n".repeat(57_500));
    }
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "second: a tree is added"]);
    let out = show(r, json!({}));
    let t = &out.text;
    assert!(
        t.contains("\n80 files changed, +4140000 -0\n"),
        "{}",
        &t[..t.len().min(600)]
    );
    assert!(
        t.contains("\nf00.txt | +57500 -0 (new)\n"),
        "{}",
        &t[..t.len().min(600)]
    );
    assert!(
        t.contains("\nf79.txt | not counted: the call's 16 MiB read limit is spent (new)\n"),
        "{}",
        &t[..t.len().min(600)]
    );
    assert_eq!(out.meta["not_counted"], 8);
    // A commit past the stat's 300 files reads only those 300.
    for i in 0..320 {
        put(r, &format!("g{i:03}.txt"), "tiny\n");
    }
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "third: many files"]);
    let out = show(r, json!({}));
    assert_eq!(out.meta["files"], 320);
    assert_eq!(out.meta["not_counted"], 0);
    assert!(
        out.text
            .contains("[the stat covers the first 300 of 320 files"),
        "{}",
        out.text
    );
}

/// A value the runtime knows is never cut in two by a long line's cut: the cut ends before it, and no part of it is
/// in the answer.
struct Avoid(&'static str);

impl crate::Cut for Avoid {
    fn head<'t>(&self, text: &'t str, max: usize) -> (&'t str, bool) {
        let Some((at, _)) = text.char_indices().nth(max) else {
            return (text, false);
        };
        match text.find(self.0) {
            Some(i) if i < at && i + self.0.len() > at => (&text[..i], true),
            _ => (&text[..at], true),
        }
    }
    fn first_line<'t>(&self, text: &'t str, max: usize, keep: usize) -> (&'t str, bool) {
        crate::cut::Plain.first_line(text, max, keep)
    }
    // A cut that only places cuts: it masks nothing, so the rows are as they were.
    fn mask<'t>(&self, text: &'t str) -> crate::Masked<'t> {
        crate::Masked::plain(text)
    }
    fn reach(&self) -> usize {
        0
    }
}

#[test]
fn a_long_line_at_a_revision_is_cut_before_a_known_value_and_never_through_it() {
    if !has_git() {
        return;
    }
    const SECRET: &str = "kqzv-0417-wjxp-9932-hmfb";
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    git(r, &["init", "-q", "-b", "main"]);
    put(
        r,
        "key.txt",
        &format!("{}{SECRET} and more\nshort\n", "a".repeat(1_990)),
    );
    git(r, &["add", "."]);
    git(r, &["commit", "-q", "-m", "a key in a long line"]);
    let mut ctx = ToolCtx::for_tests(r);
    ctx.cut = crate::Cutter::new(std::sync::Arc::new(Avoid(SECRET)));
    let out = Show.run(&json!({"file": "key.txt"}), &ctx).unwrap();
    assert!(
        out.text.contains("… [line truncated]"),
        "{}",
        out.text.len()
    );
    for part in [SECRET, &SECRET[..8], "kqzv"] {
        assert!(!out.text.contains(part), "{part} in the answer");
    }
    assert!(out.text.contains("     2\tshort"), "{}", out.text.len());
}

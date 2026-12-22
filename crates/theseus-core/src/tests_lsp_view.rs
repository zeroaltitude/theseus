//! Python and TypeScript as well served as Rust (issue 154), over theseus-lsp's fake as a broker with a view: a lane's
//! changed, added and removed files are what its question sees; its project settings are laid over and its lock file
//! named; a broker with no view keeps the byte-identical rule; an error for want of a package is told apart, in a line,
//! once; and a TypeScript question about uses opens the files that may hold them.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use theseus_lsp::broker::{Found, Packages};
use theseus_lsp::fake::{Config as FakeConfig, Diagnostics};

use crate::provider::Scripted;
use crate::tests_lsp_edits::{edit, result_of, rig, session, turn, Rig};
use crate::tests_lsp_overlay::{call_as, git, have_git, places};

/// `served/`: `total` defined in `a`, used in `b` and `gone`. `lane/`, a worktree: `b` uses it twice, `c` is new, `gone`
/// is removed, and `more` files are as it says.
fn repos(w: &Path, ext: &str, more: &[(&str, &str)]) {
    let served = w.join("served");
    std::fs::create_dir_all(&served).unwrap();
    for (f, t) in [
        ("a", "def total\nlet x = total\n"),
        ("b", "use total here\n"),
        ("gone", "total\n"),
    ] {
        std::fs::write(served.join(format!("{f}.{ext}")), t).unwrap();
    }
    for f in ["uv.lock", "pyproject.toml", "tsconfig.json"] {
        std::fs::write(served.join(f), "1\n").unwrap();
    }
    git(&served, &["init", "-q"]);
    git(&served, &["add", "."]);
    git(&served, &["commit", "-q", "-m", "first"]);
    let lane = w.join("lane");
    git(
        &served,
        &[
            "worktree",
            "add",
            "-q",
            lane.to_str().unwrap(),
            "-b",
            "lane",
        ],
    );
    std::fs::write(
        lane.join(format!("b.{ext}")),
        "use total here, and total there\n",
    )
    .unwrap();
    std::fs::write(lane.join(format!("c.{ext}")), "total again\n").unwrap();
    std::fs::remove_file(lane.join(format!("gone.{ext}"))).unwrap();
    for (f, t) in more {
        std::fs::write(lane.join(f), t).unwrap();
    }
}

fn viewed(script: Vec<Scripted>, fake: FakeConfig, ext: &str, more: &[(&str, &str)]) -> Rig {
    let (ext, more) = (ext.to_string(), more.to_vec());
    rig(script, fake, |cfg, w| {
        repos(w, &ext, &more);
        cfg.lsp = toml::from_str(&format!(
            "enabled = true\n[servers.fake]\nextensions = [{ext:?}]\nroot = \"{w}/served\"\nconnect = \"{run}\"\n",
            run = crate::tests_lsp::address(w, "a").display(),
            w = w.display()
        ))
        .unwrap();
    })
}

fn fake() -> FakeConfig {
    FakeConfig {
        view: true,
        diagnostics: Diagnostics::Pull,
        ..Default::default()
    }
}

async fn refs(r: &Rig, file: PathBuf) -> Result<(String, Value), String> {
    let input = json!({"path": file, "line": 1, "symbol": "total"});
    call_as(r, &r.core.tools.ctx, "lsp.references", input).await
}

/// The files an answer names, the server's `n` references among them in as many files: its text search names files too,
/// so the count is what says the server knew them.
fn files(text: &str, dir: &Path, n: usize) -> Vec<String> {
    let mut out: Vec<String> = places(text, dir)
        .into_iter()
        .map(|p| p.split(':').next().unwrap().to_string())
        .collect();
    out.dedup();
    let head = format!("{n} references to `total` in {} files:", out.len());
    assert!(text.starts_with(&head), "{head} {text}");
    out
}

/// A Python lane's question sees its changed, added and removed files; the served checkout's sees main again.
#[tokio::test]
async fn a_python_lanes_question_sees_its_changed_added_and_removed_files() {
    if !have_git() {
        return;
    }
    let more = [
        ("uv.lock", "2\n"),
        ("pyproject.toml", "2\n"),
        ("tsconfig.json", "2\n"),
    ];
    let r = viewed(vec![], fake(), "py", &more);
    let (lane, served) = (r.work.join("lane"), r.work.join("served"));
    let (text, meta) = refs(&r, lane.join("a.py")).await.unwrap();
    assert_eq!(files(&text, &lane, 5), ["a.py", "b.py", "c.py"], "{text}");
    assert!(!text.contains("gone.py"), "{text}");
    assert_eq!(meta["mirror"]["apart"], 0, "{meta}");
    // The project's settings are laid over with the rest; its lock file is named, and another language's settings are
    // none of its business.
    assert!(text.contains("uv.lock (a lock file)"), "{text}");
    for not in ["pyproject.toml", "tsconfig.json"] {
        assert!(!text.contains(not), "{not}: {text}");
    }
    assert_eq!(meta["mirror"]["overlay"]["laid"], 4, "{meta}");

    let (text, _) = refs(&r, served.join("a.py")).await.unwrap();
    assert_eq!(
        files(&text, &served, 4),
        ["a.py", "b.py", "gone.py"],
        "{text}"
    );
    let (text, _) = refs(&r, lane.join("a.py")).await.unwrap();
    assert_eq!(
        files(&text, &lane, 5),
        ["a.py", "b.py", "c.py"],
        "again: {text}"
    );
}

/// A broker with no view (one of before 1.3.0) is never given a changed file: a file that is the same is answered as
/// before, and one that is not says what is missing.
#[tokio::test]
async fn a_broker_with_no_view_keeps_the_rule_of_the_same_file() {
    if !have_git() {
        return;
    }
    let old = FakeConfig {
        view: false,
        ..fake()
    };
    let r = viewed(vec![], old, "py", &[]);
    let lane = r.work.join("lane");
    let (text, _) = refs(&r, lane.join("a.py")).await.unwrap();
    assert!(text.contains("where this file is the same"), "{text}");
    assert!(
        text.starts_with("2 references to `total` in 1 file:"),
        "{text}"
    );
    let why = refs(&r, lane.join("b.py")).await.unwrap_err();
    assert!(
        why.contains("is not the same file as in")
            && why.contains("theseus-lspd 1.3.0 with view = true"),
        "{why}"
    );
}

/// An edit in a lane: its own error is told, an import of a package it lacks is named apart and once, and an import of
/// the project's own module that is not there is an error.
#[tokio::test]
async fn an_edit_is_not_blamed_for_a_package_that_is_not_installed() {
    if !have_git() {
        return;
    }
    let with = FakeConfig {
        packages: Some(Packages {
            found: Found::Own,
            at: Some("/srv/.venv".into()),
            ..Default::default()
        }),
        ..fake()
    };
    let path = "lane/a.py";
    let mut script = edit(
        "e1",
        path,
        "let x = total",
        "IMPORT numpy\nIMPORT b.gone\nERROR now",
    );
    script.extend(edit("e2", path, "ERROR now", "ERROR now\nERROR again"));
    let r = viewed(script, with, "py", &[]);
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "edit it").await;
    let (text, meta) = result_of(&r.core, &sid, "e1");
    assert!(text.contains("planted error"), "{text}");
    assert!(
        text.contains("Cannot resolve imported module `b.gone`"),
        "{text}"
    );
    assert!(!text.contains("module `numpy`"), "{text}");
    let said = "[1 more not counted as errors, for want of a package here (not found: numpy); the packages are the \
                served checkout's, /srv/.venv]";
    assert!(text.contains(said), "{text}");
    assert_eq!(meta["lsp"]["errors"], 2, "{meta}");
    turn(&r.core, &sid, "edit it again").await;
    let (text, _) = result_of(&r.core, &sid, "e2");
    assert!(
        text.contains("1 new") && !text.contains("not found: numpy"),
        "said once: {text}"
    );
}

/// TypeScript's server knows the uses in what it has open: the files that hold the name are opened first.
#[tokio::test]
async fn a_typescript_question_about_uses_opens_the_files_that_may_hold_them() {
    if !have_git() {
        return;
    }
    let only = FakeConfig {
        only_open: true,
        ..fake()
    };
    let r = viewed(vec![], only, "ts", &[("package-lock.json", "2\n")]);
    let (lane, served) = (r.work.join("lane"), r.work.join("served"));
    let (text, _) = refs(&r, lane.join("a.ts")).await.unwrap();
    assert_eq!(files(&text, &lane, 5), ["a.ts", "b.ts", "c.ts"], "{text}");
    let (text, _) = refs(&r, served.join("a.ts")).await.unwrap();
    assert_eq!(
        files(&text, &served, 4),
        ["a.ts", "b.ts", "gone.ts"],
        "{text}"
    );
}

/// A TypeScript file in no `tsconfig.json`'s project: what it is told for want of one is said apart.
#[tokio::test]
async fn a_file_in_no_project_is_told_so() {
    if !have_git() {
        return;
    }
    for (project, apart) in [("", true), ("/w/tsconfig.json", false)] {
        let loose = FakeConfig {
            project: Some(project.into()),
            packages: Some(Packages::default()),
            ..fake()
        };
        let r = viewed(vec![], loose, "ts", &[]);
        let f = r.work.join("served/b.ts");
        std::fs::write(&f, "GLOBAL cy\nERROR\n").unwrap();
        let input = json!({"path": f});
        let (text, _) = call_as(&r, &r.core.tools.ctx, "lsp.diagnostics", input)
            .await
            .unwrap();
        assert!(text.contains("planted error"), "{text}");
        assert_eq!(!text.contains("Cannot find name 'cy'"), apart, "{text}");
        let said =
            "[1 more not counted as errors, since this file is in no tsconfig.json's project";
        assert_eq!(text.contains(said), apart, "{text}");
    }
}

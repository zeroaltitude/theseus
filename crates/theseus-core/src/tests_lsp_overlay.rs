//! Every checkout of a served repository, edited files included (issue 144, `lsp::overlay`), over theseus-lsp's fake in
//! this process: a lane is known by git with no `mirrors`; its changed and added files are laid over the server for its
//! question and answered at its own paths; two lanes' questions never see each other's files, and a question about the
//! served checkout itself sees main again; an edit in a lane gets its errors from its own text; a build script or a
//! manifest is never laid over, and the answer names it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::fake::{Config as FakeConfig, Diagnostics};
use theseus_tools::ToolCtx;

use crate::provider::Scripted;
use crate::tests_lsp_edits::{edit, result_of, rig, session, turn, Rig};

pub(crate) fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.test",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

pub(crate) fn have_git() -> bool {
    Command::new("git").arg("--version").output().is_ok()
}

/// `served/`, a git repository: `total` defined in `a`, used in `a` and `b`; a build script; a manifest. `lane/` and
/// `other/` are worktrees of it (no config names them). `lane`: `b` uses `total` twice, `c` is new and uses it, the build
/// script and the manifest changed. `other`: `d` is new and uses it.
fn repos(w: &Path) {
    let served = w.join("served");
    std::fs::create_dir_all(&served).unwrap();
    for (f, text) in [
        ("a.fake", "def total\nlet x = total\n"),
        ("b.fake", "use total here\n"),
        ("build.rs", "fn main() {}\n"),
        ("Cargo.toml", "[package]\nname = \"x\"\n"),
    ] {
        std::fs::write(served.join(f), text).unwrap();
    }
    git(&served, &["init", "-q"]);
    git(&served, &["add", "."]);
    git(&served, &["commit", "-q", "-m", "first"]);
    for name in ["lane", "other"] {
        let to = w.join(name);
        git(
            &served,
            &["worktree", "add", "-q", to.to_str().unwrap(), "-b", name],
        );
    }
    let lane = w.join("lane");
    std::fs::write(lane.join("b.fake"), "use total here, and total there\n").unwrap();
    std::fs::write(lane.join("c.fake"), "total again\n").unwrap();
    std::fs::write(lane.join("build.rs"), "fn main() { println!(\"x\"); }\n").unwrap();
    std::fs::write(lane.join("Cargo.toml"), "[package]\nname = \"y\"\n").unwrap();
    std::fs::write(w.join("other/d.fake"), "total in other\n").unwrap();
}

fn laid(script: Vec<Scripted>, fake: FakeConfig) -> Rig {
    laid_with(script, fake, |_| {})
}

fn laid_with(
    script: Vec<Scripted>,
    fake: FakeConfig,
    tweak: impl FnOnce(&mut crate::Config),
) -> Rig {
    rig(script, fake, |cfg, w| {
        repos(w);
        cfg.lsp = toml::from_str(&format!(
            "enabled = true\n[servers.fake]\nextensions = [\"fake\", \"rs\"]\nroot = \"{w}/served\"\n\
             connect = \"{run}\"\n",
            run = crate::tests_lsp::address(w, "a").display(),
            w = w.display()
        ))
        .unwrap();
        tweak(cfg);
    })
}

pub(crate) async fn call_as(
    r: &Rig,
    ctx: &ToolCtx,
    name: &str,
    input: Value,
) -> Result<(String, Value), String> {
    let t = r.core.tools.registry.get(name).unwrap().clone();
    t.plan(&input, ctx)?;
    t.run_async(&input, ctx)
        .await
        .map(|(o, _)| (o.text, o.meta))
        .map_err(|f| f.message)
}

async fn refs(r: &Rig, file: PathBuf) -> (String, Value) {
    let input = json!({"path": file, "line": 1, "symbol": "total"});
    call_as(r, &r.core.tools.ctx, "lsp.references", input)
        .await
        .unwrap()
}

/// The places an answer names, as `name:line`, for the files of `dir`.
pub(crate) fn places(text: &str, dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut file = None;
    for line in text.lines() {
        let l = line.trim_start();
        if let Some(rest) = l.strip_prefix(&format!("{}/", dir.display())) {
            file = rest.split_whitespace().next().map(String::from);
            continue;
        }
        if let (Some(f), Some((n, _))) = (&file, l.split_once(':')) {
            if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() {
                out.push(format!("{f}:{n}"));
            }
        }
    }
    out.sort();
    out
}

/// A lane no config names is known by git; its changed and added files are laid over, and the answer is at its paths.
/// A second lane's question sees its own file and none of the first's; the served checkout's sees main again.
#[tokio::test]
async fn a_lane_is_known_by_git_and_its_questions_see_its_own_files_alone() {
    if !have_git() {
        return;
    }
    let r = laid(vec![], FakeConfig::default());
    let (lane, other, served) = (
        r.work.join("lane"),
        r.work.join("other"),
        r.work.join("served"),
    );
    let (text, meta) = refs(&r, lane.join("a.fake")).await;
    let got = places(&text, &lane);
    for want in ["b.fake", "c.fake"] {
        assert!(got.iter().any(|p| p.starts_with(want)), "{want}: {text}");
    }
    assert!(!text.contains("other/d.fake"), "{text}");
    assert!(text.contains("laid over it"), "{text}");
    // The build script and the manifest changed too: never given to the server, and named.
    assert!(
        text.contains("build.rs (a build script)") && text.contains("Cargo.toml (a manifest)"),
        "{text}"
    );
    assert_eq!(meta["mirror"]["overlay"]["laid"], 2, "{meta}");
    let b_in_lane = got.iter().filter(|p| p.starts_with("b.fake")).count();

    // The other lane: its own new file, and the first lane's `b` as main has it.
    let (text2, _) = refs(&r, other.join("a.fake")).await;
    let got2 = places(&text2, &other);
    assert!(got2.iter().any(|p| p.starts_with("d.fake")), "{text2}");
    assert!(!got2.iter().any(|p| p.starts_with("c.fake")), "{text2}");
    assert!(!text2.contains("/lane/"), "{text2}");

    // The served checkout: main, with nothing of either lane.
    let (text3, _) = refs(&r, served.join("a.fake")).await;
    for not in ["c.fake", "d.fake", "/lane/", "/other/"] {
        assert!(!text3.contains(not), "{not}: {text3}");
    }
    // And the first lane again: the same answer as before.
    let (text4, _) = refs(&r, lane.join("a.fake")).await;
    let again = places(&text4, &lane);
    assert_eq!(
        again.iter().filter(|p| p.starts_with("b.fake")).count(),
        b_in_lane
    );
    assert_eq!(again, got, "{text4}");
}

/// A question about a file that cannot be laid over is refused in one line that says why.
#[tokio::test]
async fn a_build_script_is_never_given_to_the_server() {
    if !have_git() {
        return;
    }
    let r = laid(vec![], FakeConfig::default());
    let input = json!({"path": r.work.join("lane/build.rs"), "line": 1, "symbol": "main"});
    let err = call_as(&r, &r.core.tools.ctx, "lsp.references", input)
        .await
        .unwrap_err();
    assert!(
        err.contains("is changed in this checkout and is a build script")
            && err.contains("never given such a file"),
        "{err}"
    );
}

/// An edit in a lane gets its errors from the lane's own text, at the lane's path: no line about no reports.
#[tokio::test]
async fn an_edit_in_a_lane_gets_its_errors_from_its_own_text() {
    if !have_git() {
        return;
    }
    let path = "lane/a.fake";
    let fake = FakeConfig {
        diagnostics: Diagnostics::Pull,
        ..Default::default()
    };
    let r = laid(
        edit("e1", path, "let x = total", "let x = total\nERROR now"),
        fake,
    );
    let file = r.work.join(path);
    std::fs::write(&file, "def total\nlet x = total\n").unwrap();
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "edit it").await;
    let (text, meta) = result_of(&r.core, &sid, "e1");
    assert!(text.contains("Errors after this edit:"), "{text}");
    assert!(text.contains("planted error"), "{text}");
    assert!(
        text.contains(&format!("{}", file.display())) || text.contains("a.fake"),
        "{text}"
    );
    assert!(!text.contains("no error reports"), "{text}");
    assert!(meta.get("lsp").is_some(), "{meta}");
}

/// The first edit in a lane on a server still loading its project (issue 140's last line, in a checkout): its errors are
/// pending past the edit's wait, and ride on the next result, from the lane's own text.
#[tokio::test]
async fn an_edit_in_a_lane_on_a_loading_server_gets_its_errors_late() {
    if !have_git() {
        return;
    }
    // The fake reports its load (rust-analyzer's status) only in this mode.
    let fake = FakeConfig {
        diagnostics: Diagnostics::PullAndCheck,
        load_ms: 1_500,
        ..Default::default()
    };
    let mut script = edit(
        "e1",
        "lane/a.fake",
        "let x = total",
        "let x = total\nERROR now",
    );
    script.extend(vec![
        Scripted::tools(
            "Next.",
            &[("w1", "proc_run", json!({"argv": ["sleep", "6"]}))],
        ),
        Scripted::text("Done."),
        Scripted::tools(
            "Next.",
            &[("r1", "fs_read", json!({"path": "lane/b.fake"}))],
        ),
        Scripted::text("Done."),
    ]);
    let r = laid_with(script, fake, |cfg| {
        cfg.lsp.edit_wait_ms = 100;
        cfg.tools.defer.enabled = false;
        cfg.policy.enforcement = crate::policy::Posture::Open;
    });
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "edit it").await;
    let (text, _) = result_of(&r.core, &sid, "e1");
    assert!(text.contains("pending"), "{text}");
    turn(&r.core, &sid, "wait").await;
    turn(&r.core, &sid, "read").await;
    let (slept, _) = result_of(&r.core, &sid, "w1");
    let (read, _) = result_of(&r.core, &sid, "r1");
    let late = "Diagnostics that arrived since an earlier edit:";
    let with: Vec<&String> = [&slept, &read]
        .into_iter()
        .filter(|t| t.contains(late))
        .collect();
    let pending = r.core.tools.lsp.as_ref().unwrap().pending_count(&sid);
    assert_eq!(
        with.len(),
        1,
        "said once: {slept}\n{read}\nthe edit's: {text}\npending now: {pending}"
    );
    assert!(
        with[0].contains("planted error") && with[0].contains("a.fake"),
        "{}",
        with[0]
    );
}

/// A lane outside the session's roots (issue 145: builders' lanes in `~/lanes-local`), recognised by its object store: its
/// results are shown, read-only, and the call's own roots are as they were. Where every result is in a place this session
/// may not read, the references answer says it found them and shows none, never "no references".
#[tokio::test]
async fn a_lane_outside_the_roots_is_readable_for_results_alone() {
    if !have_git() {
        return;
    }
    let r = laid(vec![], FakeConfig::default());
    let away = r.work.parent().unwrap().join("lanes/away");
    git(
        &r.work.join("served"),
        &[
            "worktree",
            "add",
            "-q",
            away.to_str().unwrap(),
            "-b",
            "away",
        ],
    );
    std::fs::write(away.join("b.fake"), "use total here, and total there\n").unwrap();
    let ctx = r.core.tools.ctx.clone();
    assert!(
        !ctx.roots.iter().any(|x| away.starts_with(x)),
        "{:?}",
        ctx.roots
    );
    let input = json!({"path": away.join("a.fake"), "line": 1, "symbol": "total"});
    let (text, _) = call_as(&r, &ctx, "lsp.references", input.clone())
        .await
        .unwrap();
    let got = places(&text, &away);
    assert!(got.iter().any(|p| p.starts_with("b.fake")), "{text}");
    assert!(got.iter().any(|p| p.starts_with("a.fake")), "{text}");
    assert!(!text.contains("may not read"), "{text}");
    // The file tools' roots did not grow with it.
    assert_eq!(r.core.tools.ctx.roots, ctx.roots);
    // A repository of another history outside the roots is no checkout of the served one: not readable, once asked.
    let elsewhere = r.work.parent().unwrap().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("a.fake"), "def total\n").unwrap();
    git(&elsewhere, &["init", "-q"]);
    git(&elsewhere, &["add", "."]);
    git(&elsewhere, &["commit", "-q", "-m", "another history"]);
    let board = r.core.tools.lsp.as_ref().unwrap();
    assert!(board.serves(&elsewhere.join("a.fake")).is_err());
    let reader = board.readable(&ctx);
    assert!(!reader.may_name(&elsewhere.join("a.fake")));
    assert!(reader.may_name(&away.join("a.fake")));
    // Every result where this session may not read (the floor over the lane): found, and none shown.
    let mut floored = ctx.clone();
    floored.floor.push(away.clone());
    let (text, _) = call_as(&r, &floored, "lsp.references", input)
        .await
        .unwrap();
    assert!(
        text.contains("fake finds ")
            && text.contains(
                "references to `total`, all in places this session may not read, so none is shown."
            ),
        "{text}"
    );
    assert!(!text.contains("No references found"), "{text}");
}

/// The first request after a connection, and the first after what is laid over the server changed, may wait as long as
/// a loading server is waited for; the next one is bounded by the request timeout (issue 145: first answers came at 29
/// and 31 s against 30).
#[tokio::test]
async fn a_first_answer_after_a_connection_or_a_change_of_set_gets_the_longer_bound() {
    if !have_git() {
        return;
    }
    let slow = FakeConfig {
        slow_ms: 3_000, // past the 1 s bound and its 1 s grace
        ..FakeConfig::default()
    };
    let r = laid_with(vec![], slow, |cfg| cfg.lsp.request_timeout_secs = 1);
    r.core
        .tools
        .lsp
        .as_ref()
        .unwrap()
        .set_first_within(Duration::from_secs(20));
    let ctx = r.core.tools.ctx.clone();
    let hover = |f: PathBuf| json!({"path": f, "line": 1, "symbol": "total"});
    let (served, lane) = (r.work.join("served/a.fake"), r.work.join("lane/a.fake"));
    for (file, when) in [
        (served, "after the connection"),
        (lane, "after a change of set"),
    ] {
        let first = call_as(&r, &ctx, "lsp.hover", hover(file.clone())).await;
        assert!(first.is_ok(), "the first {when} waits: {first:?}");
        let next = call_as(&r, &ctx, "lsp.hover", hover(file))
            .await
            .unwrap_err();
        assert!(
            next.contains("got no answer within 1 s"),
            "the next {when}: {next}"
        );
    }
}

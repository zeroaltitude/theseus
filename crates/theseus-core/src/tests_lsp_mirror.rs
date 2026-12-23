//! Mirrors (issue 143, `lsp::mirror`), over theseus-lsp's fake in this process: a question about a file that is the
//! same in the served checkout is answered from it, each place mapped back only where that file is the same too, the
//! others told apart; a file that differs is refused; nothing of a mirror reaches the server; what writes, or needs the
//! server to know this very text, is refused; and the read rule holds for every mapped file.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use theseus_lsp::fake::Config as FakeConfig;
use theseus_tools::ToolCtx;

use crate::provider::Scripted;
use crate::tests_lsp_edits::{edit, result_of, rig, session, turn, Rig};

/// `served/`: `total` defined and used in `a`, used in `b`, `c` and `d`, and implemented in `d`. `mine/` is another
/// checkout of it: `a` and `c` are the same, `b` was edited, `d` is gone, and `e` is its own. `trees/one` too, all the
/// same. `loose/` is no checkout.
fn checkouts(w: &Path) {
    let served: [(&str, &str); 4] = [
        ("a.fake", "def total\nlet x = total\n"),
        ("b.fake", "use total here\n"),
        ("c.fake", "def caller\n    total\nend\n"),
        ("d.fake", "impl total\nuse total\n"),
    ];
    for dir in ["served", "mine", "trees/one", "loose"] {
        let dir = w.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (f, text) in served {
            std::fs::write(dir.join(f), text).unwrap();
        }
    }
    std::fs::write(w.join("mine/b.fake"), "use total here, and total there\n").unwrap();
    std::fs::remove_file(w.join("mine/d.fake")).unwrap();
    std::fs::write(w.join("mine/e.fake"), "# total, only here\n").unwrap();
}

fn mirrored(script: Vec<Scripted>) -> Rig {
    rig(script, FakeConfig::default(), |cfg, w| {
        checkouts(w);
        cfg.lsp = toml::from_str(&format!(
            "enabled = true\n[servers.fake]\nextensions = [\"fake\"]\nroot = \"{w}/served\"\n\
             connect = \"{run}\"\nmirrors = [\"{w}/mine\", \"{w}/trees/*\"]\n",
            run = crate::tests_lsp::address(w, "a").display(),
            w = w.display()
        ))
        .unwrap();
    })
}

async fn call_as(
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

async fn call(r: &Rig, name: &str, input: Value) -> Result<(String, Value), String> {
    call_as(r, &r.core.tools.ctx, name, input).await
}

fn at(path: PathBuf, line: u32, symbol: &str) -> Value {
    json!({"path": path, "line": line, "symbol": symbol})
}

async fn seen(r: &Rig) -> Value {
    let live = r.core.tools.lsp.as_ref().unwrap().up().pop().unwrap();
    live.client.request("fake/seen", Value::Null).await.unwrap()
}

/// The same file: the served checkout's answer, at this checkout's paths. An answer in a file that is not the same here
/// is counted and named apart, and the text search runs over this checkout, so its own uses are seen there.
#[tokio::test]
async fn the_same_file_is_answered_at_this_checkouts_paths_and_changed_ones_are_told_apart() {
    let r = mirrored(vec![]);
    let (mine, served) = (r.work.join("mine"), r.work.join("served"));
    let (text, meta) = call(&r, "lsp.references", at(mine.join("a.fake"), 1, "total"))
        .await
        .unwrap();
    assert!(
        text.starts_with("3 references to `total` in 2 files:"),
        "{text}"
    );
    let a = mine.join("a.fake").display().to_string();
    assert!(
        text.contains(&format!("{a} (2)\n      1: def total")),
        "{text}"
    );
    assert!(
        text.contains(&mine.join("c.fake").display().to_string()),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "[changed in this checkout, so not from the server: 3 results in 2 files: {} (1), {} (2). fs_grep these]",
            mine.join("b.fake").display(),
            mine.join("d.fake").display()
        )),
        "{text}"
    );
    assert!(
        text.contains("text mentions: 2 in 2 files") && text.contains("# total, only here"),
        "{text}"
    );
    // The served checkout is named once, as where the answer came from, and never as a place.
    let root = served.display().to_string();
    assert_eq!(text.matches(&root).count(), 1, "{text}");
    assert!(text.contains(&format!(
        "[from fake on {root}, where this file is the same"
    )));
    assert_eq!(
        meta["mirror"],
        json!({"of": served, "apart": 3, "unread": 0})
    );
    assert_eq!(meta["count"], 3);

    let (def, _) = call(&r, "lsp.definition", at(mine.join("c.fake"), 2, "total"))
        .await
        .unwrap();
    assert!(
        def.starts_with(&format!("{a}:1:5 — function total")) && def.contains("     1\tdef total"),
        "{def}"
    );
    let (imp, _) = call(
        &r,
        "lsp.implementations",
        at(mine.join("a.fake"), 1, "total"),
    )
    .await
    .unwrap();
    assert!(
        imp.contains("finds no implementation of `total`") && imp.contains("1 result in 1 file"),
        "{imp}"
    );
    let (calls, _) = call(&r, "lsp.calls", at(mine.join("a.fake"), 1, "total"))
        .await
        .unwrap();
    assert!(
        calls.contains(&format!(
            "← caller (function) {}:2:",
            mine.join("c.fake").display()
        )),
        "{calls}"
    );
    let (found, _) = call(
        &r,
        "lsp.symbols",
        json!({"path": mine.join("a.fake"), "query": "tot"}),
    )
    .await
    .unwrap();
    assert!(
        found.contains(&format!("function total — {a}:1")),
        "{found}"
    );
    // A pattern's checkout, all of it the same: nothing apart.
    let one = r.work.join("trees/one");
    let (text, meta) = call(&r, "lsp.references", at(one.join("a.fake"), 1, "total"))
        .await
        .unwrap();
    assert!(
        text.contains("6 references to `total` in 4 files"),
        "{text}"
    );
    assert_eq!(meta["mirror"]["apart"], 0);
    assert!(!text.contains("changed in this checkout"), "{text}");
    // One connection, and every document it was sent is the served checkout's.
    assert_eq!(r.spawner.count(), 1);
    let s = seen(&r).await;
    for (uri, _) in s["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (&v[0], ()))
    {
        assert!(uri.as_str().unwrap().contains("/served/"), "{s}");
    }
}

/// A file that differs, or is not in the served checkout, is refused in one line, before any server is reached; so is
/// one in no checkout, and a path that only seems to be in a mirror.
#[tokio::test]
async fn a_file_that_differs_is_refused_and_a_path_that_leaves_the_mirror_is_not_in_it() {
    let r = mirrored(vec![]);
    let w = &r.work;
    std::os::unix::fs::symlink(w.join("loose/a.fake"), w.join("mine/link.fake")).unwrap();
    std::fs::create_dir_all(w.join("served/up")).unwrap();
    for f in ["b.fake", "e.fake"] {
        for (tool, input) in [
            ("lsp.hover", at(w.join("mine").join(f), 1, "total")),
            (
                "code.read",
                json!({"path": w.join("mine").join(f), "line": 1}),
            ),
        ] {
            let e = call(&r, tool, input).await.unwrap_err();
            assert!(e.contains("is not the same file as in"), "{f}: {e}");
            assert_eq!(e.lines().count(), 1, "{e}");
        }
    }
    for p in [
        w.join("loose/a.fake"),
        w.join("mine/link.fake"),
        w.join("mine/../loose/a.fake"),
        w.join("trees/a.fake"),
    ] {
        let e = call(&r, "lsp.hover", at(p.clone(), 1, "total"))
            .await
            .unwrap_err();
        assert!(
            e.starts_with("no language server is configured for this folder") || !p.exists(),
            "{}: {e}",
            p.display()
        );
    }
    assert_eq!(r.spawner.count(), 0, "no server was reached for any");
}

/// The read rule on the mapped path, before the file is opened: a file of this checkout on the floor is counted, and
/// neither compared nor named, the same or changed, in references and in symbols; and with `fs.read` held at approve,
/// which this session may not do unasked, no other file is named at all.
#[tokio::test]
async fn the_read_rule_holds_for_every_mapped_file() {
    let r = mirrored(vec![]);
    let mine = r.work.join("mine");
    let mut ctx = r.core.tools.ctx.clone();
    ctx.floor.extend([mine.join("c.fake"), mine.join("b.fake")]);
    // Comparing it would hang on this: a file that may not be read is not opened.
    std::fs::remove_file(mine.join("b.fake")).unwrap();
    std::fs::write(
        r.work.join("served/c.fake"),
        "def caller\n    total\nend\ndef total_c\n",
    )
    .unwrap();
    std::fs::copy(r.work.join("served/c.fake"), mine.join("c.fake")).unwrap();
    let at_total = at(mine.join("a.fake"), 1, "total");
    let (text, meta) = call_as(&r, &ctx, "lsp.references", at_total.clone())
        .await
        .unwrap();
    assert_eq!(meta["mirror"]["unread"], 2, "{text}");
    assert!(
        text.contains("2 results in places this session may not read are left out."),
        "{text}"
    );
    assert!(
        !text.contains("c.fake") && !text.contains("b.fake"),
        "{text}"
    );
    assert!(
        text.contains(&mine.join("d.fake").display().to_string()),
        "{text}"
    );
    let query = json!({"path": mine.join("a.fake"), "query": "tot"});
    let (text, _) = call_as(&r, &ctx, "lsp.symbols", query).await.unwrap();
    assert!(text.contains("function total — "), "{text}");
    assert!(
        !text.contains("total_c") && !text.contains("c.fake"),
        "{text}"
    );
    // The served checkout's own, and the query with no path.
    ctx.floor.push(r.work.join("served/c.fake"));
    let (text, meta) = call_as(&r, &ctx, "lsp.symbols", json!({"query": "tot"}))
        .await
        .unwrap();
    assert!(
        text.contains("served/a.fake:1") && !text.contains("total_c"),
        "{text}"
    );
    assert_eq!(meta["left_out"], 1, "{meta}");
}

/// The served checkout moves to another commit between the look at the file and the server's answer: a replace in the
/// mirror would use the new text's lines on the old, so it writes nothing.
#[tokio::test]
async fn a_replace_writes_nothing_when_the_served_file_moved_under_the_answer() {
    let r = mirrored(vec![]);
    // Its next connection answers slowly enough to move the file meanwhile.
    *r.spawner.cfg.lock().unwrap() = Some(FakeConfig {
        slow_ms: 600,
        ..FakeConfig::default()
    });
    let (mine, served) = (r.work.join("mine/c.fake"), r.work.join("served/c.fake"));
    let before = std::fs::read_to_string(&mine).unwrap();
    let mut ctx = r.core.tools.ctx.clone();
    ctx.reads = Some(r.core.tools.reads.bind("s1"));
    theseus_tools::fs_stale::noted(&ctx, &mine, theseus_tools::reads::Whole::Yes);
    let input = json!({"path": mine, "symbol": "caller", "new_text": "def caller\nend"});
    let moved = async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        std::fs::write(&served, "# one\n# two\ndef caller\n    total\nend\n").unwrap();
    };
    let (got, ()) = tokio::join!(call_as(&r, &ctx, "code.replace", input), moved);
    let e = got.unwrap_err();
    assert!(
        e.contains("changed in one of its two checkouts") && e.contains("Nothing was written"),
        "{e}"
    );
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), before);
}

/// A mirror that is no git checkout (issue 144: nothing is laid over it): a rename is refused; its diagnostics are
/// main's where the file is the same. A replace by symbol finds its span while the file is the same, writes here alone,
/// and is refused the next time. An edit that leaves a file not the same says once, for that file, that it gets no
/// error reports; nothing of the mirror reaches the server.
#[tokio::test]
async fn a_mirror_that_is_no_checkout_has_main_s_diagnostics_and_no_renames() {
    let mut script = edit("e1", "mine/a.fake", "let x", "let y");
    script.extend(edit("e2", "mine/a.fake", "let y", "let z"));
    script.extend(edit("e3", "trees/one/b.fake", "here", "there"));
    let r = mirrored(script);
    let mine = r.work.join("mine");
    let e = call(
        &r,
        "lsp.rename.plan",
        json!({"path": mine.join("a.fake"), "line": 1, "symbol": "total", "new_name": "sum"}),
    )
    .await
    .unwrap_err();
    assert!(
        e.contains("is in another checkout of what fake serves") && e.lines().count() == 1,
        "{e}"
    );
    let (d, _) = call(&r, "lsp.diagnostics", json!({"path": mine.join("a.fake")}))
        .await
        .unwrap();
    assert!(
        d.contains(&format!(
            "{}: no errors in this file",
            mine.join("a.fake").display()
        )) && d.contains("where this file is the same"),
        "{d}"
    );
    let c = mine.join("c.fake");
    let (_, m) = call(&r, "code.read", json!({"path": c, "symbol": "caller"}))
        .await
        .unwrap();
    let replace = json!({"path": c, "symbol": "caller", "new_text": "def caller\nend", "expect_hash": m["hash"]});
    let (said, _) = call(&r, "code.replace", replace.clone()).await.unwrap();
    assert!(
        said.starts_with(&format!("Replaced in {}", c.display())),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&c).unwrap(), "def caller\nend\n");
    assert_eq!(
        std::fs::read_to_string(r.work.join("served/c.fake")).unwrap(),
        "def caller\n    total\nend\n",
        "the served checkout is untouched"
    );
    let e = call(&r, "code.replace", replace).await.unwrap_err();
    assert!(e.contains("is not the same file as in"), "{e}");

    let sid = session(&r.core, None);
    for (id, told) in [("e1", true), ("e2", false), ("e3", true)] {
        turn(&r.core, &sid, "edit").await;
        let (text, meta) = result_of(&r.core, &sid, id);
        assert_eq!(
            text.contains("[no error reports for this file:")
                && text.contains("is not the same file as in"),
            told,
            "{id}: {text}"
        );
        assert_eq!(meta["lsp"].is_object(), told, "{id}: {meta}");
    }
    let s = seen(&r).await;
    assert_eq!(s["saves"], json!([]), "{s}");
    assert!(!s.to_string().contains("/mine/"), "{s}");
}

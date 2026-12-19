//! Symbol-sized reading and searching (issue 136), against theseus-lsp's fake served in this
//! process: `code.read` by a name path, a bare name (its candidates), a line, with its docs and
//! attributes; the outline's spans; `lsp.definition`'s capped body; `lsp.references` grouped as
//! code, tests and text mentions, with exact counts and pages; and `fs.grep`'s rows with their
//! symbols where a server is ready, and none (and no start) where none is.

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::fake::Config as FakeConfig;

use crate::policy::Posture;
use crate::provider::Scripted;
use crate::tests_lsp_edits::{result_of, rig, session, turn, Rig};
use crate::{Config, Core};

/// A Rust-like file the fake serves (`end` closes a symbol; a symbol inside another's lines is
/// its child): a struct with its doc, an impl block whose `total` has a doc and an attribute, a
/// free `total`, and a `big` of 100 lines.
pub(crate) const LEDGER: &str = "//! The ledger module.\n/// A ledger.\nstruct Ledger\nend\n\nimpl Ledger\n    /// The sum.\n    #[inline]\n    fn total\n        let s = 1\n        s\n    end\n    fn count\n    end\nend\n\nfn total\nend\n";

/// The fake serves `.rs` files too, so the Rust rules apply to them; every tool is offered
/// (no deferral), so a scripted turn reaches the code tools.
pub(crate) fn rust_too(cfg: &mut Config, _: &Path) {
    cfg.lsp.servers.get_mut("fake").unwrap().extensions = Some(vec!["fake".into(), "rs".into()]);
    cfg.tools.defer.enabled = false;
}

pub(crate) async fn call(core: &Core, name: &str, input: Value) -> Result<(String, Value), String> {
    let t = core.tools.registry.get(name).unwrap().clone();
    t.plan(&input, &core.tools.ctx)?;
    t.run_async(&input, &core.tools.ctx)
        .await
        .map(|(o, _)| (o.text, o.meta))
        .map_err(|f| f.message)
}

fn ledger_rig(script: Vec<Scripted>) -> Rig {
    let r = rig(script, FakeConfig::default(), rust_too);
    std::fs::write(r.work.join("ledger.rs"), LEDGER).unwrap();
    r
}

/// `code.read` by a name path returns the method's body widened over its doc and attribute,
/// numbered as `fs.read` numbers it, with its kind, span and hash; a bare name that fits two
/// symbols lists both and reads neither; a line reads the symbol holding it; a struct's name is
/// the struct, not the impl block, and `//!` stays out of its span.
#[tokio::test]
async fn code_read_reads_a_symbol_by_its_name_path_or_a_line() {
    let r = ledger_rig(vec![]);
    let path = r.work.join("ledger.rs");
    let (text, meta) = call(
        &r.core,
        "code.read",
        json!({"path": path, "symbol": "Ledger::total"}),
    )
    .await
    .unwrap();
    let hash = meta["hash"].as_str().unwrap().to_string();
    assert_eq!(
        text,
        format!(
            "{}: function Ledger::total, lines 7-12 (hash {hash})\n     7\t    /// The sum.\n     8\t    #[inline]\n     9\t    fn total\n    10\t        let s = 1\n    11\t        s\n    12\t    end\n",
            path.display()
        )
    );
    assert_eq!(
        (meta["from"].as_u64(), meta["to"].as_u64()),
        (Some(7), Some(12))
    );
    assert_eq!(hash.len(), 12);
    let e = call(
        &r.core,
        "code.read",
        json!({"path": path, "symbol": "total"}),
    )
    .await
    .unwrap_err();
    assert!(
        e.starts_with("total names 2 symbols in ")
            && e.contains(
                "\n  function Ledger::total — lines 9-12\n  function total — lines 17-18"
            ),
        "{e}"
    );
    let (by_line, m) = call(&r.core, "code.read", json!({"path": path, "line": 10}))
        .await
        .unwrap();
    assert!(
        by_line.contains("function Ledger::total, lines 7-12"),
        "{by_line}"
    );
    assert_eq!(m["hash"], hash.as_str(), "the same span, the same hash");
    let (s, _) = call(
        &r.core,
        "code.read",
        json!({"path": path, "symbol": "Ledger"}),
    )
    .await
    .unwrap();
    assert!(
        s.contains("struct Ledger, lines 2-4") && !s.contains("//!"),
        "{s}"
    );
    let (k, _) = call(
        &r.core,
        "code.read",
        json!({"path": path, "symbol": "total", "line": 17}),
    )
    .await
    .unwrap();
    assert!(k.contains("function total, lines 17-18"), "{k}");
    let e = call(
        &r.core,
        "code.read",
        json!({"path": path, "symbol": "nope"}),
    )
    .await
    .unwrap_err();
    assert!(
        e.contains("no symbol `nope` in") && e.contains("struct Ledger"),
        "{e}"
    );
    let e = call(&r.core, "code.read", json!({"path": path}))
        .await
        .unwrap_err();
    assert!(e.contains("give symbol"), "{e}");
}

/// The outline gives each symbol's whole span, nested as it is.
#[tokio::test]
async fn the_outline_says_each_symbols_lines() {
    let r = ledger_rig(vec![]);
    let (out, _) = call(
        &r.core,
        "lsp.symbols",
        json!({"path": r.work.join("ledger.rs")}),
    )
    .await
    .unwrap();
    assert!(out.contains("\nstruct Ledger — lines 3-4\n"), "{out}");
    assert!(out.contains("\nobject impl Ledger — lines 6-15\n  function total — lines 9-12\n  function count — lines 13-14\n"), "{out}");
}

/// A definition comes with the body of the symbol it is in, widened over its docs; a long one
/// is cut at 80 lines with where to read on.
#[tokio::test]
async fn a_definition_comes_with_its_body_capped() {
    let r = ledger_rig(vec![]);
    let big: String = (0..100).map(|i| format!("  line {i}\n")).collect();
    std::fs::write(
        r.work.join("big.fake"),
        format!("/// docs\nfn big\n{big}end\nuse big\n"),
    )
    .unwrap();
    let a = r.work.join("big.fake");
    let (text, _) = call(
        &r.core,
        "lsp.definition",
        json!({"path": a, "line": 104, "symbol": "big"}),
    )
    .await
    .unwrap();
    assert!(
        text.starts_with(&format!(
            "{}:2:4 — function big, lines 2-103\n     2\tfn big\n",
            a.display()
        )),
        "{text}"
    );
    assert!(text.contains("    81\t  line 78\n"), "{text}");
    assert!(!text.contains("  line 79\n"), "{text}");
    assert!(
        text.ends_with(
            "… 22 more lines: code_read {path, line: 2} or fs_read offset=82 limit=22 shows them"
        ),
        "{text}"
    );
    let (one, _) = call(
        &r.core,
        "lsp.definition",
        json!({"path": r.work.join("ledger.rs"), "line": 9, "symbol": "total"}),
    )
    .await
    .unwrap();
    assert!(
        one.contains("— function Ledger::total, lines 7-12\n     7\t    /// The sum.\n"),
        "{one}"
    );
}

/// References: each line, grouped as code, tests (a `*_test` file) and text mentions (a
/// Markdown file the server does not read, labelled lexical), with exact counts; a long line is
/// capped; past a page, the next page's call is named.
#[tokio::test]
async fn references_are_grouped_with_exact_counts_and_pages() {
    let r = rig(vec![], FakeConfig::default(), |_, _| {});
    std::fs::write(r.work.join("t_test.fake"), "check total\n").unwrap();
    std::fs::write(
        r.work.join("long.fake"),
        format!("total {}\n", "y".repeat(400)),
    )
    .unwrap();
    std::fs::create_dir_all(r.work.join("docs")).unwrap();
    std::fs::write(
        r.work.join("docs/notes.md"),
        "The total is kept.\nsubtotal is not it.\n",
    )
    .unwrap();
    let a = r.work.join("a.fake");
    let (text, meta) = call(
        &r.core,
        "lsp.references",
        json!({"path": a, "line": 1, "symbol": "total"}),
    )
    .await
    .unwrap();
    assert!(text.starts_with("5 references to `total` in 4 files:\ncode: 4 in 3 files · tests: 1 in 1 file · text mentions: 1 in 1 file (lexical"), "{text}");
    assert!(
        text.contains(&format!(
            "\ntests (1):\n{} (1)\n      1: check total\n",
            r.work.join("t_test.fake").display()
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "\ntext mentions, lexical (1):\n{} (1)\n      1: The total is kept.",
            r.work.join("docs/notes.md").display()
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!("      1: total {}… [line cut]", "y".repeat(194))),
        "{text}"
    );
    assert_eq!(meta["groups"], json!({"code": 4, "tests": 1, "text": 1}));
    assert_eq!(meta["count"], 5);
    // Seventy more uses: two pages, the first naming the second.
    let many: String = (0..70).map(|_| "use total\n").collect();
    std::fs::write(r.work.join("many.fake"), many).unwrap();
    let (p1, m) = call(
        &r.core,
        "lsp.references",
        json!({"path": a, "line": 1, "symbol": "total"}),
    )
    .await
    .unwrap();
    assert_eq!(m["pages"], 2);
    assert!(
        p1.ends_with("[page 1 of 2, 60 rows each: lsp_references with page=2 shows the next]"),
        "{p1}"
    );
    let (p2, _) = call(
        &r.core,
        "lsp.references",
        json!({"path": a, "line": 1, "symbol": "total", "page": 2}),
    )
    .await
    .unwrap();
    assert!(
        p2.contains("text mentions, lexical (1):") && !p2.contains("[page"),
        "{p2}"
    );
    let e = r
        .core
        .tools
        .registry
        .get("lsp.hover")
        .unwrap()
        .plan(
            &json!({"path": a, "line": 1, "symbol": "total", "page": 2}),
            &r.core.tools.ctx,
        )
        .unwrap_err();
    assert!(e.contains("page is lsp.references' alone"), "{e}");
}

/// `fs.grep`'s rows say their symbol where the file's server is ready (once a symbol), and
/// nothing, with no server started, where none is.
#[tokio::test]
async fn a_greps_rows_carry_their_symbols_only_where_a_server_is_ready() {
    let grep = |id: &str| {
        vec![
            Scripted::tools(
                "Searching.",
                &[(id, "fs_grep", json!({"pattern": "s$|let s"}))],
            ),
            Scripted::text("Done."),
        ]
    };
    let mut script = grep("g1");
    script.extend(grep("g2"));
    let r = ledger_rig(script);
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "find it").await;
    let (text, meta) = result_of(&r.core, &sid, "g1");
    assert!(!text.contains('←'), "{text}");
    assert!(meta.get("symbols").is_none(), "{meta}");
    assert_eq!(r.spawner.count(), 0, "a grep starts no server");
    // A server up and ready for the root.
    call(
        &r.core,
        "lsp.symbols",
        json!({"path": r.work.join("ledger.rs")}),
    )
    .await
    .unwrap();
    let board = r.core.tools.lsp.clone().unwrap();
    for _ in 0..200 {
        if board.health().iter().all(|s| s.state == "ready") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    turn(&r.core, &sid, "find it again").await;
    let (text, meta) = result_of(&r.core, &sid, "g2");
    let p = r.work.join("ledger.rs").display().to_string();
    assert!(
        text.contains(&format!("{p}:10:        let s = 1  ← in function Ledger::total (lines 9-12)\n{p}:11:        s\n")),
        "{text}"
    );
    assert_eq!(meta["symbols"]["rows"], 1, "{meta}");
    assert_eq!(r.spawner.count(), 1);
}

/// Edit by symbol (issue 136, item 5), in a turn: `code.read`, then `code.replace` with no hash,
/// which the read lets through; the span it replaced held the doc and the attribute, so they go
/// with it; the result carries the diff, the new span and hash, and the edit block's diagnostics
/// as `fs.edit`'s does. Then the file changes behind the session's back, and the next replace is
/// refused, nothing written.
#[tokio::test]
async fn a_read_then_a_replace_writes_the_symbol_and_a_change_since_is_refused() {
    let replace = |id: &str, new: &str| {
        Scripted::tools(
            "Replacing.",
            &[(
                id,
                "code_replace",
                json!({"path": "ledger.rs", "symbol": "Ledger::total", "new_text": new}),
            )],
        )
    };
    let script = vec![
        Scripted::tools(
            "Reading.",
            &[(
                "r1",
                "code_read",
                json!({"path": "ledger.rs", "symbol": "Ledger::total"}),
            )],
        ),
        replace("w1", "    fn total\n        ERROR here\n    end\n"),
        Scripted::text("Done."),
        replace("w2", "    fn total\n    end\n"),
        Scripted::text("Refused."),
    ];
    let r = ledger_rig(script);
    let path = r.work.join("ledger.rs");
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "replace it").await;
    let (read, _) = result_of(&r.core, &sid, "r1");
    assert!(
        read.contains("function Ledger::total, lines 7-12"),
        "{read}"
    );
    let (text, meta) = result_of(&r.core, &sid, "w1");
    let now = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        now,
        LEDGER.replace(
            "    /// The sum.\n    #[inline]\n    fn total\n        let s = 1\n        s\n    end\n",
            "    fn total\n        ERROR here\n    end\n"
        ),
        "the doc and the attribute were the span's, and went with it"
    );
    assert!(
        text.starts_with(&format!(
            "Replaced in {}: function Ledger::total (lines 7-12 before), now lines 7-9 (hash ",
            path.display()
        )),
        "{text}"
    );
    assert!(
        text.contains("-    /// The sum.\n") && text.contains("+        ERROR here\n"),
        "{text}"
    );
    assert!(
        text.contains("\nErrors after this edit:\n"),
        "the edit block: {text}"
    );
    assert_eq!(meta["lsp"]["server"], "fake", "{meta}");
    assert_eq!(meta["replaced"][0]["from"], 7);
    assert_eq!(meta["replaced"][0]["to"], 9);
    assert!(meta["diff"].is_object(), "{meta}");
    // Behind the session's back.
    std::fs::write(&path, format!("{now}// someone else\n")).unwrap();
    turn(&r.core, &sid, "again").await;
    let (refused, _) = result_of(&r.core, &sid, "w2");
    assert!(
        refused.contains("changed since you read it") && refused.contains("Nothing was written"),
        "{refused}"
    );
    assert!(std::fs::read_to_string(&path)
        .unwrap()
        .ends_with("// someone else\n"));
}

/// `code.replace`'s block is the edit delta (build 263, items 3 and 5): its first replace is a
/// labelled first block, the next lists only the new error and counts the one still present.
#[tokio::test]
async fn a_replaces_block_is_the_edit_delta() {
    let replace = |id: &str, new: &str| {
        Scripted::tools(
            "Replacing.",
            &[(
                id,
                "code_replace",
                json!({"path": "ledger.rs", "symbol": "Ledger::total", "new_text": new}),
            )],
        )
    };
    let script = vec![
        Scripted::tools(
            "Reading.",
            &[(
                "r1",
                "code_read",
                json!({"path": "ledger.rs", "symbol": "Ledger::total"}),
            )],
        ),
        replace("w1", "    fn total\n        ERROR one\n    end\n"),
        replace(
            "w2",
            "    fn total\n        ERROR one\n        ERROR two\n    end\n",
        ),
        Scripted::text("Done."),
    ];
    let r = ledger_rig(script);
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "replace it twice").await;
    let (first, _) = result_of(&r.core, &sid, "w1");
    assert!(first.contains("(fake): 1 error"), "{first}");
    assert!(first.contains("(a first block"), "{first}");
    let (second, meta) = result_of(&r.core, &sid, "w2");
    assert!(
        second.contains("(fake): 2 errors; 1 new, 1 still present"),
        "{second}"
    );
    assert!(!second.contains("first block"), "{second}");
    assert_eq!(meta["lsp"]["files"][0]["new"], 1, "{meta}");
}

/// A `code.replace` is an edit the session's rewind sees (build 263): its file is kept before it
/// writes, as `fs.edit`'s is, and a restore puts the symbol back.
#[tokio::test]
async fn a_rewind_restores_a_replace() {
    let script = vec![
        Scripted::tools(
            "Reading.",
            &[(
                "r1",
                "code_read",
                json!({"path": "ledger.rs", "symbol": "Ledger::total"}),
            )],
        ),
        Scripted::tools(
            "Replacing.",
            &[(
                "w1",
                "code_replace",
                json!({"path": "ledger.rs", "symbol": "Ledger::total",
                       "new_text": "    fn total\n        let s = 2\n    end\n"}),
            )],
        ),
        Scripted::text("Done."),
    ];
    let r = ledger_rig(script);
    let path = r.work.join("ledger.rs");
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "replace it").await;
    assert_ne!(std::fs::read_to_string(&path).unwrap(), LEDGER, "replaced");
    let now = theseus_protocol::now_unix_ms();
    let done = crate::rewind::restore(&r.core.store, &sid, 0, false, now).unwrap();
    assert_eq!(done.files.len(), 1, "the replace's file");
    assert_eq!(done.files[0].outcome, "restored", "{:?}", done.files[0].why);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), LEDGER);
}

/// The hash `code.read` returns lets a replace through with no read note (a change elsewhere in
/// the file is no matter), and refuses one whose symbol changed since; with neither a hash nor a
/// read, a replace is refused with how to read it; an ambiguous name lists its candidates; two
/// sites replace together, bottom up, with their new spans.
#[tokio::test]
async fn the_hash_the_candidates_and_several_sites() {
    let r = ledger_rig(vec![]);
    let path = r.work.join("ledger.rs");
    let e = call(
        &r.core,
        "code.replace",
        json!({"path": path, "symbol": "count", "new_text": "fn count\nend"}),
    )
    .await
    .unwrap_err();
    assert!(
        e.contains("was not read in this session") && e.contains("expect_hash"),
        "{e}"
    );
    let e = call(
        &r.core,
        "code.replace",
        json!({"path": path, "symbol": "total", "new_text": "x"}),
    )
    .await
    .unwrap_err();
    assert!(
        e.contains("total names 2 symbols") && e.contains("function Ledger::total — lines 9-12"),
        "{e}"
    );
    let (_, m) = call(
        &r.core,
        "code.read",
        json!({"path": path, "symbol": "count"}),
    )
    .await
    .unwrap();
    let count_hash = m["hash"].as_str().unwrap().to_string();
    let (_, m) = call(
        &r.core,
        "code.read",
        json!({"path": path, "symbol": "total", "line": 17}),
    )
    .await
    .unwrap();
    let total_hash = m["hash"].as_str().unwrap().to_string();
    // A change elsewhere: the hashes still hold.
    let before = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, before.replace("/// A ledger.", "/// The ledger.")).unwrap();
    let (text, meta) = call(
        &r.core,
        "code.replace",
        json!({"path": path, "edits": [
            {"symbol": "count", "new_text": "    fn count\n        1\n    end\n", "expect_hash": count_hash},
            {"symbol": "total", "line": 17, "new_text": "fn total\n    2\nend\n", "expect_hash": total_hash}
        ]}),
    )
    .await
    .unwrap();
    assert!(
        text.contains("function Ledger::count (lines 13-14 before), now lines 13-15")
            && text.contains("function total (lines 17-18 before), now lines 18-20"),
        "{text}"
    );
    assert_eq!(meta["replaced"].as_array().unwrap().len(), 2);
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(
        after.contains("    fn count\n        1\n    end\nend\n\nfn total\n    2\nend\n"),
        "{after}"
    );
    // The symbol changed since its hash: refused, nothing written.
    let e = call(
        &r.core,
        "code.replace",
        json!({"path": path, "symbol": "count", "new_text": "fn count\nend", "expect_hash": count_hash}),
    )
    .await
    .unwrap_err();
    assert!(
        e.contains("`Ledger::count`") && e.contains("changed since code_read gave hash"),
        "{e}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
    // Overlapping sites: refused.
    let e = call(
        &r.core,
        "code.replace",
        json!({"path": path, "edits": [
            {"symbol": "Ledger", "kind": "object", "new_text": "x"},
            {"symbol": "count", "new_text": "y"}
        ]}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("overlap"), "{e}");
}

/// A symbol that shares a line with other code (two functions on one line, an inline method) is
/// read with its whole lines and a line saying so, and a replace of it is refused, nothing
/// written, even with its fresh hash: a replace replaces whole lines, and took the neighbour
/// with it (review r1, finding 2). A symbol alone on its lines below still replaces.
#[tokio::test]
async fn a_symbol_sharing_a_line_with_other_code_is_not_replaced() {
    let r = ledger_rig(vec![]);
    let path = r.work.join("shared.rs");
    // The fake runs a row's last symbol to the next `end` at its indentation: `c` comes first.
    let before = "/// Its doc.\nfn c\nend\nfn a() {} fn b() {}\nimpl A { fn m() {} }\n";
    std::fs::write(&path, before).unwrap();
    for (symbol, line) in [("a", 4), ("b", 4), ("m", 5)] {
        let (text, m) = call(
            &r.core,
            "code.read",
            json!({"path": path, "symbol": symbol}),
        )
        .await
        .unwrap();
        assert_eq!(m["shared_line"], json!(line), "{symbol}: {m}");
        assert!(
            text.contains(&format!(
                "[line {line} holds other code too: code_replace refuses"
            )),
            "{text}"
        );
        let e = call(
            &r.core,
            "code.replace",
            json!({"path": path, "symbol": symbol, "new_text": "fn z() {}", "expect_hash": m["hash"]}),
        )
        .await
        .unwrap_err();
        assert!(
            e.contains(&format!("`{symbol}` shares line {line} of"))
                && e.contains("Nothing was written"),
            "{e}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "{symbol}");
    }
    let (_, m) = call(&r.core, "code.read", json!({"path": path, "symbol": "c"}))
        .await
        .unwrap();
    assert_eq!(m["shared_line"], Value::Null);
    assert_eq!(
        (m["from"].as_u64(), m["to"].as_u64()),
        (Some(1), Some(3)),
        "its doc widened"
    );
    call(
        &r.core,
        "code.replace",
        json!({"path": path, "symbol": "c", "new_text": "fn c\n    1\nend", "expect_hash": m["hash"]}),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "fn c\n    1\nend\nfn a() {} fn b() {}\nimpl A { fn m() {} }\n"
    );
}

/// The gate sees one write of the file, and a call that would start the file's server is
/// judged as `proc.run` too, as the `lsp.*` tools are.
#[tokio::test]
async fn the_gate_sees_one_write_and_judges_the_start() {
    let r = rig(vec![], FakeConfig::default(), |cfg, work| {
        rust_too(cfg, work);
        cfg.policy
            .tools
            .insert("code.replace".into(), Posture::Open);
        cfg.policy.tools.insert("proc.run".into(), Posture::Approve);
    });
    std::fs::write(r.work.join("ledger.rs"), LEDGER).unwrap();
    let rt = &r.core.tools;
    let tool = rt.registry.get("code.replace").unwrap().clone();
    let input = json!({"path": r.work.join("ledger.rs"), "symbol": "count", "new_text": "x"});
    let plan = tool.plan(&input, &rt.ctx).unwrap();
    assert_eq!(plan.resources.len(), 1);
    assert_eq!(plan.resources[0].access, theseus_tools::Access::Write);
    assert_eq!(plan.resources[0].path, r.work.join("ledger.rs"));
    let own = rt.policy.decide_with(tool.as_ref(), &plan, None);
    assert_eq!(own.posture, Posture::Open);
    let d = crate::lsp::gate(rt, tool.as_ref(), &plan, own);
    assert_eq!(d.posture, Posture::Approve, "{}", d.reason);
    assert!(d.reason.contains("starts fake on"), "{}", d.reason);
    let read = rt.registry.get("code.read").unwrap().clone();
    assert_eq!(read.class(), theseus_tools::ToolClass::Read);
    assert_eq!(tool.class(), theseus_tools::ToolClass::Write);
    let e = tool
        .plan(
            &json!({"path": "notes.md", "symbol": "x", "new_text": "y"}),
            &rt.ctx,
        )
        .unwrap_err();
    assert!(e.contains("no language server serves .md files"), "{e}");
}

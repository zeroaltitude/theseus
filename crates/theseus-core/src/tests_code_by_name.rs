//! The code tools by a name alone (issue 162, `lsp::names`), over theseus-lsp's fake in this process: several symbols read
//! at once with no file given, in a checkout and in a lane with files of its own; a name several symbols have; who uses
//! one, by its name; and where one is, with no search of the server's whole project.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use theseus_lsp::fake::Config as FakeConfig;
use theseus_tools::ToolCtx;

use crate::tests_code::{rust_too, LEDGER};
use crate::tests_lsp_edits::{rig, Rig};
use crate::tests_lsp_overlay::{call_as, git, have_git};

const MANY: usize = 5;

/// A git checkout of the fake's words: `ledger.rs` ([`LEDGER`]: `Ledger`, its `total` and `count`, and a free `total`),
/// `deck.rs` and `ship/sail.rs` (`swab` and `hoist`, which use `count`), and `same` defined in [`MANY`] files.
fn project(w: &Path) {
    std::fs::create_dir_all(w.join("ship")).unwrap();
    std::fs::write(w.join("ledger.rs"), LEDGER).unwrap();
    std::fs::write(
        w.join("ship/sail.rs"),
        "/// Up it goes.\nfn hoist\n    count\nend\nfn furl\nend\n// hoist, said in a comment\n",
    )
    .unwrap();
    std::fs::write(w.join("deck.rs"), "fn swab\n    count\nend\n").unwrap();
    for i in 0..MANY {
        std::fs::write(w.join(format!("same{i}.rs")), "fn same\nend\n").unwrap();
    }
    git(w, &["init", "-q"]);
    git(w, &["add", "."]);
    git(w, &["commit", "-q", "-m", "first"]);
}

fn checkout() -> Rig {
    rig(vec![], FakeConfig::default(), |cfg, w| {
        rust_too(cfg, w);
        project(w);
    })
}

async fn call(r: &Rig, name: &str, input: Value) -> Result<(String, Value), String> {
    call_as(r, &r.core.tools.ctx, name, input).await
}

/// The requests the fake has had, by method.
async fn asked(r: &Rig) -> Vec<String> {
    let live = r.core.tools.lsp.as_ref().unwrap().up().remove(0);
    let seen = live.client.request("fake/seen", Value::Null).await.unwrap();
    let all = seen["requests"].as_array().unwrap().iter();
    all.map(|m| m.as_str().unwrap().to_string()).collect()
}

/// Several names in one call, no file: each whole, at its file and lines, a method by its type and a function by its file;
/// one that is nowhere is said beside them.
#[tokio::test]
async fn several_symbols_are_read_by_their_names_alone() {
    if !have_git() {
        return;
    }
    let r = checkout();
    let names = json!(["Ledger::total", "sail::hoist", "nowhere", "Ledger::total"]);
    let (text, meta) = call(&r, "code.read", json!({ "symbols": names }))
        .await
        .unwrap();
    let at = |f: &str| r.work.join(f).display().to_string();
    for want in [
        format!("{}: function Ledger::total, lines 7-12 (hash ", at("ledger.rs")),
        "     9\t    fn total\n".to_string(),
        format!("{}: function hoist, lines 1-4 (hash ", at("ship/sail.rs")),
        "     1\t/// Up it goes.\n".to_string(),
        "holds the word `nowhere`".to_string(),
        "[`hoist` is on 2 lines in 1 file, its definition among them; lsp_references {\"symbol\":\"sail::hoist\"} has its true uses]".to_string(),
    ] {
        assert!(text.contains(&want), "{want}: {text}");
    }
    assert_eq!(meta["symbols"].as_array().unwrap().len(), 2, "{meta}");
    assert_eq!(text.matches("function Ledger::total").count(), 1, "{text}");
    // One name: `symbol` alone does too, and the answer's facts are as a read by its file has them.
    let (one, m) = call(&r, "code.read", json!({"symbol": "furl"}))
        .await
        .unwrap();
    assert!(one.contains("function furl, lines 5-6"), "{one}");
    assert_eq!(
        (&m["symbol"], &m["from"]),
        (&json!("furl"), &json!(5)),
        "{m}"
    );
}

/// A name that a few symbols have: they are read, all of them; one that many have: they are listed, and a folder or a
/// file says which.
#[tokio::test]
async fn a_name_several_symbols_have_gives_them_all_or_lists_them() {
    if !have_git() {
        return;
    }
    let r = checkout();
    let (two, _) = call(&r, "code.read", json!({"symbols": ["total"]}))
        .await
        .unwrap();
    assert!(
        two.contains("function Ledger::total, lines 7-12")
            && two.contains("function total, lines 17-18"),
        "{two}"
    );
    let (many, _) = call(&r, "code.read", json!({"symbols": ["same"]}))
        .await
        .unwrap();
    assert!(
        many.starts_with("`same` names 5 symbols; name one by its path"),
        "{many}"
    );
    let row = format!("  function same — {}:1", r.work.join("same3.rs").display());
    assert!(
        many.contains(&row) && !many.contains("     1\tfn same"),
        "{many}"
    );
    let e = call(&r, "lsp.references", json!({"symbol": "same"}))
        .await
        .unwrap_err();
    assert!(e.contains(&row), "{e}");
    let one = json!({"symbol": "same", "path": "same3.rs"});
    let (text, _) = call(&r, "lsp.references", one).await.unwrap();
    assert!(
        text.starts_with(&format!(
            "`same` is at {}:1\n",
            r.work.join("same3.rs").display()
        )),
        "{text}"
    );
    // A folder: only what is in it.
    let e = call(
        &r,
        "code.read",
        json!({"symbols": ["same"], "path": "ship"}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("holds the word `same`"), "{e}");
}

/// What a read in a file says of who uses the symbol is a call that works: the name alone would be five symbols'.
#[tokio::test]
async fn a_read_in_a_file_names_a_call_for_the_uses_that_works() {
    if !have_git() {
        return;
    }
    let r = checkout();
    // Its name is on its own line twice.
    let text = "fn same(same: u8)\nend\nfn other\n    same\nend\n";
    std::fs::write(r.work.join("same3.rs"), text).unwrap();
    let one = json!({"symbols": ["same"], "path": "same3.rs"});
    let (text, _) = call(&r, "code.read", one).await.unwrap();
    let (_, said) = text.split_once("lsp_references ").unwrap();
    let (input, _) = said.split_once(" has its true uses").unwrap();
    let input: Value = serde_json::from_str(input).unwrap();
    let (uses, _) = call(&r, "lsp.references", input).await.unwrap();
    assert!(uses.contains("references to `same`"), "{uses}");
    assert!(uses.contains("same3.rs"), "{uses}");
    let by_name = json!({"symbol": "same", "path": "same3.rs"});
    let (again, _) = call(&r, "lsp.references", by_name).await.unwrap();
    assert!(again.ends_with(&uses), "{again}");
}

/// Who uses a symbol, by its name: the uses as a call with its file and line gives them. A line without a file is
/// refused, as is a name no symbol has, with where its word is.
#[tokio::test]
async fn who_uses_a_symbol_is_asked_by_its_name() {
    if !have_git() {
        return;
    }
    let r = checkout();
    let (by_name, _) = call(&r, "lsp.references", json!({"symbol": "Ledger::count"}))
        .await
        .unwrap();
    let at = json!({"symbol": "count", "path": r.work.join("ledger.rs"), "line": 13});
    let (by_line, _) = call(&r, "lsp.references", at).await.unwrap();
    let (head, rest) = by_name.split_once('\n').unwrap();
    assert_eq!(
        head,
        format!(
            "`Ledger::count` is at {}:13",
            r.work.join("ledger.rs").display()
        )
    );
    assert_eq!(rest, by_line);
    assert!(rest.contains("sail.rs"), "{rest}");
    let (calls, _) = call(&r, "lsp.calls", json!({"symbol": "Ledger::count"}))
        .await
        .unwrap();
    assert!(calls.contains("swab"), "{calls}");
    let e = call(&r, "lsp.references", json!({"symbol": "count", "line": 3}))
        .await
        .unwrap_err();
    assert!(e.contains("give its path too"), "{e}");
    let e = call(&r, "lsp.references", json!({"symbol": "goes"}))
        .await
        .unwrap_err();
    assert!(
        e.contains("no symbol `goes` was found") && e.contains("1 line in 1 file hold it"),
        "{e}"
    );
}

/// Where a symbol is, by its whole name: no search of the server's whole project, which got no answer in 90 s on a server
/// just rested (issue 162); nor for a part of a name.
#[tokio::test]
async fn where_a_symbol_is_asks_no_server_for_its_whole_project() {
    if !have_git() {
        return;
    }
    let r = checkout();
    let (text, _) = call(&r, "lsp.symbols", json!({"query": "hoist"}))
        .await
        .unwrap();
    assert!(
        text.contains(&format!(
            "function hoist — {}:2",
            r.work.join("ship/sail.rs").display()
        )),
        "{text}"
    );
    let seen = asked(&r).await;
    assert!(
        seen.iter().any(|m| m == "textDocument/documentSymbol"),
        "{seen:?}"
    );
    assert!(!seen.iter().any(|m| m == "workspace/symbol"), "{seen:?}");
    let (part, _) = call(
        &r,
        "lsp.symbols",
        json!({"query": "hois", "path": "ledger.rs"}),
    )
    .await
    .unwrap();
    assert!(
        part.starts_with("1 symbol matching `hois`") && part.contains("function hoist — "),
        "{part}"
    );
    let (case, _) = call(&r, "lsp.symbols", json!({"query": "ledg"}))
        .await
        .unwrap();
    assert!(case.contains("struct Ledger — "), "{case}");
    let e = call(&r, "lsp.symbols", json!({"query": "Hoister"}))
        .await
        .unwrap_err();
    assert!(e.contains("holds the word `Hoister`"), "{e}");
    let seen = asked(&r).await;
    assert!(!seen.iter().any(|m| m == "workspace/symbol"), "{seen:?}");
}

/// A lane's own files: a function only it has, and one it changed, are found and read as the lane has them.
#[tokio::test]
async fn a_lanes_own_symbols_are_found_in_the_lane() {
    if !have_git() {
        return;
    }
    let r = rig(vec![], FakeConfig::default(), |cfg, w| {
        rust_too(cfg, w);
        let served = w.join("served");
        std::fs::create_dir_all(&served).unwrap();
        project(&served);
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
        std::fs::write(lane.join("new.rs"), "fn only_here\n    hoist\nend\n").unwrap();
        std::fs::write(
            lane.join("ship/sail.rs"),
            "// moved down\n\nfn hoist\n    changed\nend\n",
        )
        .unwrap();
        cfg.lsp = toml::from_str(&format!(
            "enabled = true\n[servers.fake]\nextensions = [\"rs\"]\nroot = \"{}\"\nconnect = \"{}\"\n",
            served.display(),
            crate::tests_lsp::address(w, "a").display()
        ))
        .unwrap();
    });
    let lane: PathBuf = r.work.join("lane");
    let mut ctx: ToolCtx = r.core.tools.ctx.clone();
    ctx.cwd = lane.clone();
    let names = json!({"symbols": ["only_here", "hoist"]});
    let (text, _) = call_as(&r, &ctx, "code.read", names).await.unwrap();
    for want in [
        format!(
            "{}: function only_here, lines 1-3",
            lane.join("new.rs").display()
        ),
        format!(
            "{}: function hoist, lines 3-5",
            lane.join("ship/sail.rs").display()
        ),
        "     4\t    changed\n".into(),
        "with this checkout's 2 changed files laid over it]".into(),
    ] {
        assert!(text.contains(&want), "{want}: {text}");
    }
    assert!(!text.contains("/served/ship"), "{text}");
}

/// A name in more files than are asked what they define: the answer says that there may be others.
#[tokio::test]
async fn an_answer_that_did_not_look_everywhere_says_so() {
    if !have_git() {
        return;
    }
    let r = checkout();
    for i in 0..60 {
        std::fs::write(r.work.join(format!("u{i}.rs")), "fn other\n    furl\nend\n").unwrap();
    }
    let (text, _) = call(&r, "code.read", json!({"symbols": ["furl"]}))
        .await
        .unwrap();
    assert!(text.contains("function furl, lines 5-6"), "{text}");
    assert!(
        text.contains("[`furl`: 40 of the 61 files that hold the name were looked in"),
        "{text}"
    );
    let (text, _) = call(&r, "lsp.references", json!({"symbol": "furl"}))
        .await
        .unwrap();
    assert!(text.contains("there may be others"), "{text}");
    // Narrowed to where every file can be asked, nothing is left to say.
    let (text, _) = call(
        &r,
        "code.read",
        json!({"symbols": ["furl"], "path": "ship"}),
    )
    .await
    .unwrap();
    assert!(!text.contains("there may be others"), "{text}");
}

/// A lane outside the session's roots, asked about by its folder before any file of it was: known by its repository first,
/// so its files are read.
#[tokio::test]
async fn a_lane_outside_the_roots_is_known_before_it_is_searched() {
    if !have_git() {
        return;
    }
    let out = tempfile::tempdir().unwrap();
    let lane = out.path().canonicalize().unwrap().join("lane");
    let to = lane.clone();
    let r = rig(vec![], FakeConfig::default(), move |cfg, w| {
        rust_too(cfg, w);
        project(w);
        git(
            w,
            &["worktree", "add", "-q", to.to_str().unwrap(), "-b", "lane"],
        );
    });
    let input = json!({"symbols": ["furl"], "path": lane});
    let (text, _) = call(&r, "code.read", input).await.unwrap();
    let at = lane.join("ship/sail.rs").display().to_string();
    assert!(text.contains(&format!("{at}: function furl")), "{text}");
}

/// A server that was not there when the session began is asked for again by the first question.
#[tokio::test]
async fn a_server_that_came_late_answers_the_first_question() {
    if !have_git() {
        return;
    }
    let r = checkout();
    let board = r.core.tools.lsp.clone().unwrap();
    r.spawner
        .down
        .store(true, std::sync::atomic::Ordering::SeqCst);
    board.connected(r.work.clone()).await;
    assert!(r.spawner.count() > 0 && board.up().is_empty());
    r.spawner
        .down
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let (text, _) = call(&r, "code.read", json!({"symbols": ["furl"]}))
        .await
        .unwrap();
    assert!(text.contains("function furl"), "{text}");
}

/// A type with methods in files of their own is one symbol: its declaration, not the impl blocks that hold its name.
#[tokio::test]
async fn a_type_is_its_declaration_and_not_its_impl_blocks_elsewhere() {
    if !have_git() {
        return;
    }
    let r = checkout();
    for i in 0..5 {
        let text = format!("impl Ledger\n    fn part{i}\n    end\nend\n");
        std::fs::write(r.work.join(format!("part{i}.rs")), text).unwrap();
    }
    let (text, meta) = call(&r, "code.read", json!({"symbols": ["Ledger"]}))
        .await
        .unwrap();
    assert!(text.contains("struct Ledger, lines 2-4"), "{text}");
    assert_eq!(meta["symbol"], "Ledger", "{meta}");
    let (text, _) = call(&r, "code.read", json!({"symbols": ["Ledger::part3"]}))
        .await
        .unwrap();
    assert!(text.contains("part3.rs: function Ledger::part3"), "{text}");
    // Read where only an impl block has it, its uses are the type's, by the call that is named and by its name.
    let text = "impl Ledger\nend\n// a Ledger of its own\n";
    std::fs::write(r.work.join("alone.rs"), text).unwrap();
    let uses = json!({"path": "ledger.rs", "line": 3, "symbol": "Ledger"});
    let (uses, _) = call(&r, "lsp.references", uses).await.unwrap();
    let input = json!({"symbols": ["Ledger"], "path": "alone.rs"});
    let (text, _) = call(&r, "code.read", input).await.unwrap();
    let (_, said) = text.split_once("lsp_references ").unwrap();
    let (input, _) = said.split_once(" has its true uses").unwrap();
    for input in [
        serde_json::from_str(input).unwrap(),
        json!({"symbol": "Ledger", "path": "alone.rs"}),
    ] {
        let (got, _) = call(&r, "lsp.references", input).await.unwrap();
        assert!(got.ends_with(&uses), "{got}\nnot\n{uses}");
    }
    // A function whose name begins as an impl block does.
    std::fs::write(r.work.join("nav.rs"), "fn implementations\nend\n").unwrap();
    for input in [
        json!({"symbols": ["implementations"]}),
        json!({"path": "nav.rs", "symbol": "implementations"}),
    ] {
        let (text, _) = call(&r, "code.read", input).await.unwrap();
        assert!(
            text.contains("function implementations, lines 1-2"),
            "{text}"
        );
    }
}

/// A server that must not be used in this daemon's life stays so when a session begins to work on code.
#[tokio::test]
async fn a_server_that_was_put_off_for_good_is_not_asked_for() {
    let r = checkout();
    let board = r.core.tools.lsp.clone().unwrap();
    board.put_off("fake", "its directory could not be made");
    board.connected(r.work.clone()).await;
    let e = call(
        &r,
        "code.read",
        json!({"symbol": "furl", "path": "ship/sail.rs"}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("could not be made"), "{e}");
    assert!(!board.up().iter().any(|l| l.server() == "fake"));
}

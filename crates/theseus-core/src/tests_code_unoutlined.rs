//! `code.read` of a name declared in a file its server cannot be given (another checkout's, changed, with no way to lay
//! it over the served one) reads the file's own text and says why, where it used to find no symbol.

use std::path::PathBuf;

use serde_json::{json, Value};
use theseus_lsp::fake::Config as FakeConfig;

use crate::tests_lsp_edits::{rig, Rig};
use crate::tests_lsp_overlay::call_as;

/// `served/` and `mine/`, another checkout of it: `a` is the same in both and only uses `Winch`; `b`, which declares
/// it, was changed in `mine/`.
fn checkouts() -> Rig {
    rig(vec![], FakeConfig::default(), |cfg, w| {
        for dir in ["served", "mine"] {
            std::fs::create_dir_all(w.join(dir)).unwrap();
            std::fs::write(w.join(dir).join("a.fake"), "def hoist\n    Winch\nend\n").unwrap();
        }
        std::fs::write(w.join("served/b.fake"), "struct Winch\n    drum\n}\n").unwrap();
        std::fs::write(
            w.join("mine/b.fake"),
            "// struct Ghost is only talked of\n\nstruct Winch\n    drum\n    pawl\n}\n\nstruct Oar\n}\n",
        )
        .unwrap();
        cfg.lsp = toml::from_str(&format!(
            "enabled = true\n[servers.fake]\nextensions = [\"fake\"]\nroot = \"{w}/served\"\n\
             connect = \"{run}\"\nmirrors = [\"{w}/mine\"]\n",
            run = crate::tests_lsp::address(w, "a").display(),
            w = w.display()
        ))
        .unwrap();
    })
}

async fn read(r: &Rig, input: Value) -> Result<(String, Value), String> {
    call_as(r, &r.core.tools.ctx, "code.read", input).await
}

fn mine(r: &Rig, f: &str) -> PathBuf {
    r.work.join("mine").join(f)
}

/// By a list of names, by a file and a name, and by a folder in which another file can be asked about.
#[tokio::test]
async fn a_declaration_the_server_cannot_outline_is_read_from_the_file() {
    let r = checkouts();
    let b = mine(&r, "b.fake");
    for input in [
        json!({"symbols": ["Winch"], "path": b}),
        json!({"symbol": "Winch", "path": b}),
        json!({"symbols": ["Winch"], "path": r.work.join("mine")}),
    ] {
        let got = read(&r, input.clone()).await;
        let (text, meta) = got.unwrap_or_else(|e| panic!("{input}: {e}"));
        let head = format!("{}:3: `Winch` is declared here; lines 3-6", b.display());
        assert!(text.contains(&head), "{input}: {text}");
        assert!(text.contains("     5\t    pawl\n"), "{text}");
        assert!(!text.contains("struct Oar"), "{text}");
        assert!(text.contains("is not the same file as in"), "{text}");
        assert_eq!(meta["from"], 3, "{meta}");
        assert!(meta["hash"].is_null(), "no span to replace by: {meta}");
    }
}

/// A word a comment only says is no declaration, and a name nothing declares is still not found.
#[tokio::test]
async fn a_word_that_is_only_talked_of_is_still_not_found() {
    let r = checkouts();
    let input = json!({"symbols": ["Ghost"], "path": mine(&r, "b.fake")});
    let e = read(&r, input).await.unwrap_err();
    assert!(e.contains("no symbol `Ghost` was found"), "{e}");
}

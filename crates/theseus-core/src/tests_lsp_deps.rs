//! A question about a dependency's source (`lsp::deps`): `lsp.references` on a file in cargo's store is asked of the
//! server of the project whose `Cargo.lock` lists that crate, where it used to fail as a folder nothing serves.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_tools::{Tool, ToolCtx};

use crate::config::LspServerConfig;
use crate::lsp::Board;
use crate::tests_lsp::{address, InProcess};
use crate::Config;

/// A crate in cargo's store under `dir`, with one function.
fn downloaded(dir: &Path, name_version: &str) -> PathBuf {
    let src = dir
        .join("cargo/registry/src/index.crates.io-0a1b")
        .join(name_version)
        .join("src");
    std::fs::create_dir_all(&src).unwrap();
    let file = src.join("lib.rs");
    std::fs::write(&file, "fn total() {}\n").unwrap();
    file.canonicalize().unwrap()
}

/// `lsp.references` on `total` at `file`'s first line, planned and run as the runtime runs it.
async fn references(board: &Arc<Board>, work: &Path, file: &Path) -> Result<String, String> {
    let tool: Arc<dyn Tool> = board
        .tools()
        .into_iter()
        .find(|t| t.name() == "lsp.references")
        .unwrap();
    let ctx = ToolCtx::for_tests(work);
    let input: Value = json!({"path": file, "line": 1, "symbol": "total"});
    tool.plan(&input, &ctx)?;
    tool.run_async(&input, &ctx)
        .await
        .map(|(o, _)| o.text)
        .map_err(|f| f.message)
}

#[tokio::test]
async fn references_in_a_dependency_are_asked_of_the_project_that_depends_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("Cargo.lock"),
        "[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    std::fs::write(work.join("a.rs"), "use dep::total;\n").unwrap();
    let work = work.canonicalize().unwrap();
    let listed = downloaded(dir.path(), "dep-1.0.0");
    let unlisted = downloaded(dir.path(), "dep-2.0.0");

    let mut cfg = Config::example();
    cfg.lsp.enabled = true;
    cfg.lsp.hub = None;
    cfg.lsp.servers = [(
        "fake".to_string(),
        LspServerConfig {
            extensions: vec!["rs".into()],
            root: Some(work.display().to_string()),
            connect: Some(address(&work, "rs").display().to_string()),
            ..Default::default()
        },
    )]
    .into();
    let board = Board::new(&cfg.lsp, vec![]);
    let dials = Arc::new(InProcess::default());
    board.set_dial(dials.clone());

    let got = references(&board, &work, &listed).await;
    assert!(
        got.as_ref()
            .is_ok_and(|t| t.starts_with("2 references to `total` in 2 files:")),
        "{got:?}"
    );
    assert_eq!(dials.count(), 1, "the project's own server is asked");

    // A version the project does not depend on: said so, and nothing asked.
    let got = references(&board, &work, &unlisted).await;
    assert!(
        got.as_ref()
            .is_err_and(|e| e.contains("is a dependency's source")),
        "{got:?}"
    );
    assert_eq!(dials.count(), 1);
}

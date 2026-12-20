//! `code.read` by a bare line that no symbol holds (a comment, a blank between items) answers
//! with the lines around it and the nearest symbols, instead of failing the call.

use serde_json::json;
use theseus_lsp::fake::Config as FakeConfig;

use crate::tests_code::{call, rust_too, LEDGER};
use crate::tests_lsp_edits::rig;

#[tokio::test]
async fn a_line_inside_no_symbol_shows_the_lines_around_it() {
    let r = rig(vec![], FakeConfig::default(), rust_too);
    std::fs::write(r.work.join("ledger.rs"), LEDGER).unwrap();
    let path = r.work.join("ledger.rs");

    // Line 5 is the blank between the struct and the impl.
    let (text, meta) = call(&r.core, "code.read", json!({"path": path, "line": 5}))
        .await
        .unwrap();
    assert!(
        text.contains("line 5 is inside no symbol; lines 3-9 around it"),
        "{text}"
    );
    assert!(text.contains("     6\timpl Ledger\n"), "{text}");
    assert!(text.contains("[nearest symbols: "), "{text}");
    assert!(text.contains("struct Ledger"), "{text}");
    assert!(meta["symbol"].is_null(), "{meta}");
    assert_eq!(
        (meta["from"].as_u64(), meta["to"].as_u64()),
        (Some(3), Some(9))
    );

    // The module doc on line 1 is outside every symbol too.
    let (text, _) = call(&r.core, "code.read", json!({"path": path, "line": 1}))
        .await
        .unwrap();
    assert!(
        text.contains("line 1 is inside no symbol; lines 1-5 around it"),
        "{text}"
    );

    // A line inside a symbol still reads the symbol.
    let (text, _) = call(&r.core, "code.read", json!({"path": path, "line": 10}))
        .await
        .unwrap();
    assert!(
        text.contains("function Ledger::total, lines 7-12"),
        "{text}"
    );

    // A line past the end of the file is still an error.
    let e = call(&r.core, "code.read", json!({"path": path, "line": 500}))
        .await
        .unwrap_err();
    assert!(e.contains("past the end"), "{e}");

    // A named symbol that does not hold the line still fails.
    let e = call(
        &r.core,
        "code.read",
        json!({"path": path, "symbol": "nope", "line": 5}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("no symbol `nope`"), "{e}");
}

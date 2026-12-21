//! `fs.grep`'s hits with their enclosing symbols (issue 136; outside research: symbol spans put
//! INTO grep output cut cost where a separate tool went unused). After `fs.grep` runs, in the
//! core's tool path (theseus-tools knows no language server), each matching row of a file whose
//! server is ALREADY connected to and ready says the symbol it is in, once per symbol:
//! `path:42:text  ← in method Ledger::total (lines 40-88)`.
//!
//! - **Never a connection, never a wait**: only [`Board::ready_for`]'s servers; none ready, nothing is added and
//!   nothing is said.
//! - **Bounded**: one `documentSymbol` per file, at most [`MAX_FILES`] files, all within
//!   [`WITHIN`]; what the bound cuts is left as it was.
//! - **In a private place**, as the edit block is; content rows only.
//! - **Seen**: its requests are the grep call's `lsp.request` spans; `meta.symbols` says how many
//!   files were asked and annotated, and how long it took.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::symbol::{self, Sym};
use super::Board;

/// The most files whose symbols one grep asks for.
pub const MAX_FILES: usize = 20;
/// The time all of them may take.
pub const WITHIN: Duration = Duration::from_millis(300);

/// A matching row's file and line (1-based): `path:N:text`.
pub(super) fn row_at(row: &str) -> Option<(&str, usize)> {
    let mut from = 0;
    while let Some(i) = row[from..].find(':').map(|i| from + i) {
        let rest = &row[i + 1..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 && rest[digits..].starts_with(':') {
            return Some((&row[..i], rest[..digits].parse().ok()?));
        }
        from = i + 1;
    }
    None
}

impl crate::toolrun::ToolRuntime {
    /// `fs.grep`'s rows with their symbols, for a successful content search in a private place.
    pub(crate) async fn grep_symbols(
        &self,
        tc: &crate::toolrun::TurnCtx<'_>,
        call: &crate::provider::ToolUse,
        tool: &str,
        status: Option<crate::node::ResultStatus>,
        text: &mut String,
        meta: &mut Value,
    ) {
        let Some(board) = &self.lsp else { return };
        let content = call
            .input
            .get("output_mode")
            .and_then(Value::as_str)
            .is_none_or(|m| m == "content");
        if tool != "fs.grep"
            || status != Some(crate::node::ResultStatus::Ok)
            || tc.class != crate::places::PlaceClass::Private
            || !content
        {
            return;
        }
        // Only files this session may read are opened in a server (`readable`).
        let reader = board.readable(&self.ctx_in(tc));
        if let Some(said) = board.annotate(text, &reader).await {
            *text = said.0;
            meta["symbols"] = said.1;
            if let Some(task) = tokio::task::try_id() {
                board.bind(task, &call.id);
            }
        }
    }
}

impl Board {
    /// `text` (an `fs.grep` result) with each row's symbol, and what was done, when any file
    /// had a ready server.
    pub(crate) async fn annotate(
        self: &std::sync::Arc<Self>,
        text: &str,
        reader: &super::readable::Readable,
    ) -> Option<(String, Value)> {
        let t0 = Instant::now();
        let mut files: Vec<PathBuf> = Vec::new();
        for row in text.lines() {
            if let Some((p, _)) = row_at(row) {
                let p = PathBuf::from(p);
                if !files.contains(&p) {
                    files.push(p);
                }
            }
        }
        let (mut asked, mut unread) = (0usize, 0usize);
        let mut syms: BTreeMap<PathBuf, Vec<Sym>> = BTreeMap::new();
        let ask = async {
            for f in files {
                if asked >= MAX_FILES {
                    break;
                }
                let Some(at) = self.ready_for(&f).await else {
                    continue;
                };
                let (r, p) = (reader.clone(), f.clone());
                if !matches!(
                    tokio::task::spawn_blocking(move || r.may(&p).is_some()).await,
                    Ok(true)
                ) {
                    unread += 1;
                    continue;
                }
                asked += 1;
                if let Ok(s) = self.symbols_in(&at.live, &at.ask).await {
                    syms.insert(f, s);
                }
            }
        };
        let cut = tokio::time::timeout(WITHIN, ask).await.is_err();
        if asked == 0 {
            return None;
        }
        let mut last: BTreeMap<&Path, (usize, usize, String)> = BTreeMap::new();
        let mut out = String::with_capacity(text.len() + 1024);
        let mut annotated = 0usize;
        for row in text.lines() {
            out.push_str(row);
            if let Some((p, n)) = row_at(row) {
                let path = Path::new(p);
                if let Some(s) = syms.get(path).and_then(|s| symbol::enclosing(s, n - 1)) {
                    let key = (s.start, s.end, s.name.clone());
                    if last.get(path) != Some(&key) {
                        out.push_str(&format!(
                            "  ← in {} {} ({})",
                            s.kind.name(),
                            symbol::path_of(s, symbol::sep_for(path)),
                            symbol::span(s.start, s.end)
                        ));
                        annotated += 1;
                        last.insert(path, key);
                    }
                }
            }
            out.push('\n');
        }
        if !text.ends_with('\n') {
            out.pop();
        }
        let meta = json!({
            "asked": asked, "files": syms.len(), "rows": annotated,
            "ms": t0.elapsed().as_millis() as u64, "cut": cut, "unread": unread,
        });
        Some((out, meta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matching_row_gives_its_file_and_line() {
        assert_eq!(row_at("/w/a.rs:42:let x = a::b;"), Some(("/w/a.rs", 42)));
        assert_eq!(row_at("/w/c:d.rs:7:x"), Some(("/w/c:d.rs", 7)));
        assert_eq!(row_at("/w/a.rs-41-context"), None);
        assert_eq!(row_at("--"), None);
        assert_eq!(row_at("[15 matching lines in 5 files]"), None);
    }
}

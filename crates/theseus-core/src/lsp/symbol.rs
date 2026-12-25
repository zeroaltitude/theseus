//! Symbols by name and by line (issue 136): a file's `documentSymbol` answer as a flat list with
//! each symbol's whole span and its ancestors, found by a name path (`Ledger::total`,
//! `Ledger.total`, or a bare `total`) or by a line inside it, widened up to its leading doc
//! comments and attributes by a rule per language, and hashed for `code.replace`'s stale check.
//!
//! - **Never a guess.** A name that fits several symbols is answered with every candidate (its
//!   kind, its name path, its lines), and the caller names one by a longer path, a kind, or a line.
//! - **Spans are `fs.read`'s lines**: 1-based where they are shown, inclusive, and the rows are
//!   numbered as `fs.read` numbers them, so a later `fs.read {offset, limit}` or `fs.edit` composes.
//! - **A server that is ready, never one connected to or waited for** ([`Board::ready_for`]): `fs.grep`'s symbols
//!   (`grep_symbols`) ask only a server already connected to that has loaded its project.

use std::path::Path;
use std::sync::Arc;

use sha2::{Digest, Sha256};
use theseus_lsp::types::{DocumentSymbol, DocumentSymbols, Range, SymbolKind};

use super::{Asked, Board, Live};

/// One symbol of a file: its name as the server gives it, its kind, its ancestors' names
/// (outermost first) and kinds, and its lines (0-based, inclusive) as the server spans it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sym {
    pub name: String,
    pub kind: SymbolKind,
    pub chain: Vec<(String, SymbolKind)>,
    pub start: usize,
    pub end: usize,
    /// The line its name is on, and where on it the name begins (a UTF-16 column).
    pub at: usize,
    pub col: u32,
    /// Where its range begins on its first line, and ends on its last (UTF-16 columns, as the
    /// server gives them); none: at the line's end.
    pub from: u32,
    pub to: Option<u32>,
}

/// The last line a range covers: one that ends at a line's first character ends on the line
/// before.
fn last_line(r: &Range) -> usize {
    match r.end.character == 0 && r.end.line > r.start.line {
        true => r.end.line as usize - 1,
        false => r.end.line as usize,
    }
}

/// Where a range ends on its last line ([`last_line`]): none for one that ends at the next
/// line's first character, which takes its last line whole.
fn last_column(r: &Range) -> Option<u32> {
    (last_line(r) == r.end.line as usize).then_some(r.end.character)
}

/// Every symbol of an answer, depth first, in the server's order.
pub(super) fn flatten(s: &DocumentSymbols) -> Vec<Sym> {
    fn walk(s: &[DocumentSymbol], chain: &[(String, SymbolKind)], out: &mut Vec<Sym>) {
        for d in s {
            out.push(Sym {
                name: d.name.clone(),
                kind: d.kind,
                chain: chain.to_vec(),
                start: d.range.start.line as usize,
                end: last_line(&d.range).max(d.range.start.line as usize),
                at: d.selection_range.start.line as usize,
                col: d.selection_range.start.character,
                from: d.range.start.character,
                to: last_column(&d.range),
            });
            let mut inner = chain.to_vec();
            inner.push((d.name.clone(), d.kind));
            walk(&d.children, &inner, out);
        }
    }
    let mut out = Vec::new();
    match s {
        DocumentSymbols::Nested(s) => walk(s, &[], &mut out),
        DocumentSymbols::Flat(s) => out.extend(s.iter().filter_map(|i| {
            let r = i.location.range?;
            Some(Sym {
                name: i.name.clone(),
                kind: i.kind,
                chain: i
                    .container_name
                    .iter()
                    .map(|c| (c.clone(), SymbolKind(0)))
                    .collect(),
                start: r.start.line as usize,
                end: last_line(&r).max(r.start.line as usize),
                at: r.start.line as usize,
                col: r.start.character,
                from: r.start.character,
                to: last_column(&r),
            })
        })),
    }
    out
}

/// The type and trait an impl block's name holds (`impl<T> Display for Ledger<T>` holds
/// `Display` and `Ledger`); a plain name holds itself.
fn names_in(name: &str) -> Vec<&str> {
    // A function may be called `implementations`: an impl block's name goes on with a space or its generics.
    let block = |r: &&str| r.starts_with(|c: char| c == '<' || c.is_whitespace());
    let Some(rest) = name.strip_prefix("impl").filter(block) else {
        return vec![name];
    };
    let rest = rest.trim_start();
    // Skip the impl's own generics.
    let rest = match rest.strip_prefix('<') {
        Some(r) => {
            let mut depth = 1;
            let at = r
                .char_indices()
                .find(|(_, c)| {
                    match c {
                        '<' => depth += 1,
                        '>' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .map_or(r.len(), |(i, _)| i + 1);
            r[at..].trim_start()
        }
        None => rest,
    };
    rest.split(" for ")
        .map(|t| {
            let t = t.split('<').next().unwrap_or(t).trim();
            t.rsplit("::")
                .next()
                .unwrap_or(t)
                .trim_start_matches(['&', '*'])
        })
        .filter(|t| !t.is_empty())
        .collect()
}

/// A symbol's name path as a person writes it: its ancestors (an impl block by its type) and
/// its own name, joined by `sep`.
pub(super) fn path_of(s: &Sym, sep: &str) -> String {
    let mut parts: Vec<&str> = s
        .chain
        .iter()
        .map(|(n, _)| *names_in(n).last().unwrap_or(&n.as_str()))
        .collect();
    parts.push(&s.name);
    parts.join(sep)
}

/// The separator a file's language writes a path with.
pub(super) fn sep_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("rs" | "cpp" | "hpp" | "cc" | "h" | "php") => "::",
        _ => ".",
    }
}

/// Whether `kind`, as a call names it, is `k`: the spec's name (`function`, `struct`), or `fn`,
/// `def`, `func` for a function or a method.
fn kind_fits(kind: &str, k: SymbolKind) -> bool {
    let want = kind.trim().to_ascii_lowercase();
    match want.as_str() {
        "fn" | "def" | "func" => matches!(k.name(), "function" | "method"),
        w => k.name().eq_ignore_ascii_case(w) || k.name().replace(' ', "") == w,
    }
}

/// What a name path found.
pub(super) enum Found<'a> {
    One(&'a Sym),
    Many(Vec<&'a Sym>),
    None,
}

/// The symbols `query` names (segments split at `::`, else at `.`): its last segment is the
/// symbol's name, the others its ancestors in order (an impl block stands for its type and its
/// trait). A symbol named exactly beats an impl block that only holds the name; `kind` keeps
/// only that kind; `line` keeps only those whose lines hold it.
pub(super) fn find<'a>(
    syms: &'a [Sym],
    query: &str,
    kind: Option<&str>,
    line: Option<usize>,
) -> Found<'a> {
    let segs: Vec<&str> = match query.contains("::") {
        true => query.split("::"),
        false => query.split("."),
    }
    .map(str::trim)
    .filter(|s| !s.is_empty())
    .collect();
    let Some((last, outer)) = segs.split_last() else {
        return Found::None;
    };
    let fits = |s: &&Sym| {
        if !names_in(&s.name).contains(last) {
            return false;
        }
        // The outer segments, in order, among its ancestors.
        let mut chain = s.chain.iter();
        outer
            .iter()
            .all(|seg| chain.any(|(n, _)| names_in(n).contains(seg)))
    };
    let mut hits: Vec<&Sym> = syms
        .iter()
        .filter(fits)
        .filter(|s| kind.is_none_or(|k| kind_fits(k, s.kind)))
        .filter(|s| line.is_none_or(|l| s.start <= l && l <= s.end))
        .collect();
    if hits.iter().any(|s| s.name == *last) {
        hits.retain(|s| s.name == *last);
    }
    // A line given: the innermost of those that hold it.
    if line.is_some() && hits.len() > 1 {
        let inner = hits.iter().map(|s| s.end - s.start).min().unwrap_or(0);
        hits.retain(|s| s.end - s.start == inner);
    }
    match hits.len() {
        0 => Found::None,
        1 => Found::One(hits[0]),
        _ => Found::Many(hits),
    }
}

/// The innermost symbol whose lines hold `line` (0-based).
pub(super) fn enclosing(syms: &[Sym], line: usize) -> Option<&Sym> {
    syms.iter()
        .filter(|s| s.start <= line && line <= s.end)
        .min_by_key(|s| (s.end - s.start, std::cmp::Reverse(s.chain.len())))
}

/// How a language marks what leads a symbol: its doc comments, attributes, and decorators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lead {
    /// `///` and `/** */` docs, `#[...]` attributes (one line or several); never `//!`.
    Rust,
    /// `@decorator` lines (one line or a call over several).
    Python,
    /// `/** */` docs (JSDoc, Javadoc), `@` decorators and annotations, `///` (C#).
    Braces,
    /// `//` comments directly above (Go's and C's doc convention) and `/** */`.
    Slashes,
}

fn lead_of(path: &Path) -> Option<Lead> {
    Some(match path.extension().and_then(|e| e.to_str())? {
        "rs" => Lead::Rust,
        "py" | "pyi" => Lead::Python,
        "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" | "java" | "kt" | "kts"
        | "scala" | "cs" | "php" | "swift" | "dart" => Lead::Braces,
        "go" | "c" | "h" | "cc" | "cpp" | "hpp" | "cxx" | "zig" => Lead::Slashes,
        _ => return None,
    })
}

/// The first line of a block that ends on `end` (0-based) and opens on a line `opens` accepts,
/// at most 40 lines up, with its brackets balanced across it.
fn block_up(lines: &[String], end: usize, opens: impl Fn(&str) -> bool) -> Option<usize> {
    let mut depth = 0i32;
    for i in (end.saturating_sub(40)..=end).rev() {
        for c in lines[i].chars() {
            match c {
                '(' | '[' | '{' => depth -= 1,
                ')' | ']' | '}' => depth += 1,
                _ => {}
            }
        }
        let t = lines[i].trim_start();
        if opens(t) {
            return (depth == 0).then_some(i);
        }
        if t.is_empty() {
            return None;
        }
    }
    None
}

/// A `/** ... */` block ending on `end`: its first line.
fn doc_block_up(lines: &[String], end: usize) -> Option<usize> {
    for i in (end.saturating_sub(400)..=end).rev() {
        let t = lines[i].trim_start();
        if t.starts_with("/**") {
            return Some(i);
        }
        if !(t.starts_with('*') || i == end) {
            return None;
        }
    }
    None
}

/// The first line of a symbol that starts on `start` (0-based), widened up over the doc
/// comments, attributes and decorators directly above it, by `path`'s language's rule. A blank
/// line ends the widening; a file of no known language is not widened.
pub(super) fn widen(lines: &[String], start: usize, path: &Path) -> usize {
    let Some(lead) = lead_of(path) else {
        return start;
    };
    let mut first = start.min(lines.len());
    while first > 0 {
        let i = first - 1;
        let t = lines[i].trim();
        let one = match lead {
            Lead::Rust => (t.starts_with("///") && !t.starts_with("////")) || t.starts_with("#["),
            Lead::Python => t.starts_with('@'),
            Lead::Braces => t.starts_with('@') || t.starts_with("///"),
            Lead::Slashes => t.starts_with("//"),
        };
        if one {
            first = i;
            continue;
        }
        let block = match lead {
            Lead::Rust if t.ends_with(']') => block_up(lines, i, |l| l.starts_with("#[")),
            Lead::Python if t.ends_with(')') => block_up(lines, i, |l| l.starts_with('@')),
            Lead::Braces if t.ends_with(')') => block_up(lines, i, |l| l.starts_with('@')),
            _ => None,
        }
        .or_else(|| match t.ends_with("*/") && lead != Lead::Python {
            true => doc_block_up(lines, i),
            false => None,
        });
        match block {
            Some(b) => first = b,
            None => break,
        }
    }
    first
}

/// The line of `s`'s span that holds code outside `s`'s own range, or none: on its first line
/// anything but whitespace before its range; on its last, anything after it but whitespace, a
/// lone `,` or `;` (a field's, a statement's) and a line comment. A span is whole lines
/// (`code.read` shows them, `code.replace` replaces them), so a symbol that shares a line with
/// other code (`fn a() {} fn b() {}`, an inline method, a field of a one-line struct) cannot be
/// replaced by its span without deleting that code (review r1, finding 2).
pub(super) fn shared_line(lines: &[String], s: &Sym, path: &Path) -> Option<usize> {
    let col = |row: &str, c: u32| theseus_lsp::position::byte_column(row, c).min(row.len());
    let first = lines.get(s.start)?;
    if !first[..col(first, s.from)].trim().is_empty() {
        return Some(s.start);
    }
    let last = lines.get(s.end)?;
    let after = s.to.map_or("", |c| last[col(last, c)..].trim());
    let after = after.strip_prefix([',', ';']).unwrap_or(after).trim_start();
    let comment =
        after.starts_with("//") || (lead_of(path) == Some(Lead::Python) && after.starts_with('#'));
    (!after.is_empty() && !comment).then_some(s.end)
}

/// A span's short content hash: its lines joined by `\n`, SHA-256, the first 12 hex characters.
/// `code.read` returns it; `code.replace` compares it (`expect_hash`).
pub(super) fn hash(lines: &[String], start: usize, end: usize) -> String {
    let end = end.min(lines.len().saturating_sub(1));
    let text = lines
        .get(start..=end)
        .map(|l| l.join("\n"))
        .unwrap_or_default();
    hex::encode(&Sha256::digest(text.as_bytes())[..6])
}

/// A span as `fs.read` would show it: `lines 40-88`, or `line 40`.
pub(super) fn span(start: usize, end: usize) -> String {
    match end > start {
        true => format!("lines {}-{}", start + 1, end + 1),
        false => format!("line {}", start + 1),
    }
}

/// The candidates of an ambiguous name, one a line: kind, name path, lines.
pub(super) fn candidates(path: &Path, hits: &[&Sym]) -> String {
    let sep = sep_for(path);
    hits.iter()
        .map(|s| {
            format!(
                "  {} {} — {}",
                s.kind.name(),
                path_of(s, sep),
                span(s.start, s.end)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A file's lines, as `str::lines` splits them (an `\r\n` ending is one), read now.
pub(super) async fn lines_now(path: &Path) -> Result<Vec<String>, String> {
    tokio::fs::read_to_string(path)
        .await
        .map(|t| t.lines().map(String::from).collect())
        .map_err(|e| format!("{}: {e}", path.display()))
}

impl Board {
    /// The file `path` for what `fs.grep`'s and `fs.read`'s results add (issues 136, 142): a server that is connected to
    /// already and ready, and, for a mirror's file, the same file there. Nothing
    /// is said when there is none.
    pub(super) async fn ready_for(self: &Arc<Self>, path: &Path) -> Option<Asked> {
        let entry = self.serves(path).ok()?.entry;
        let up = self.up().into_iter().find(|l| l.server() == entry.name)?;
        if !up.is_ready() {
            return None;
        }
        // A pointer never waits for another question's set, nor changes what is laid over (issue 144).
        let k = self.known_as(path, false).await.ok()?;
        Self::reached_now(k, up)
    }

    /// The symbols of `path`, a file the answer about `asked` named, from the same server: none for one outside what
    /// it serves, or not the same in the two checkouts.
    pub(super) async fn symbols_beside(&self, asked: &Asked, path: &Path) -> Option<Vec<Sym>> {
        let theirs = asked.view.theirs(path).await?;
        if !theirs.starts_with(asked.live.root()) {
            return None;
        }
        self.symbols_in(&asked.live, &theirs).await.ok()
    }

    /// `path`'s symbols, from `live`, the file opened in it.
    pub(super) async fn symbols_in(
        &self,
        live: &Arc<Live>,
        path: &Path,
    ) -> Result<Vec<Sym>, String> {
        live.opened(path);
        self.outline_of(live, path).await
    }

    /// [`Board::symbols_in`] of a file that nobody asked about: it is not one of the files whose errors
    /// `lsp.diagnostics` with no path tells.
    pub(super) async fn outline_of(
        &self,
        live: &Arc<Live>,
        path: &Path,
    ) -> Result<Vec<Sym>, String> {
        let s = self
            .call(
                live,
                "textDocument/documentSymbol",
                live.client.document_symbols(path),
            )
            .await?;
        Ok(flatten(&s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn lines(t: &str) -> Vec<String> {
        t.lines().map(String::from).collect()
    }

    fn syms() -> Vec<Sym> {
        let r = |a: u32, b: u32| json!({"start": {"line": a, "character": 0}, "end": {"line": b, "character": 1}});
        let s = DocumentSymbols::from_value(json!([
            {"name": "Ledger", "kind": 23, "range": r(0, 3), "selectionRange": r(0, 0)},
            {"name": "impl Ledger", "kind": 19, "range": r(5, 20), "selectionRange": r(5, 5), "children": [
                {"name": "total", "kind": 6, "range": r(6, 10), "selectionRange": r(8, 8)},
                {"name": "new", "kind": 6, "range": r(11, 19), "selectionRange": r(11, 11)}
            ]},
            {"name": "impl<T> Display for Ledger<T>", "kind": 19, "range": r(22, 30), "selectionRange": r(22, 22), "children": [
                {"name": "fmt", "kind": 6, "range": r(23, 29), "selectionRange": r(23, 23)}
            ]},
            {"name": "total", "kind": 12, "range": r(32, 34), "selectionRange": r(32, 32)}
        ]))
        .unwrap();
        flatten(&s)
    }

    #[test]
    fn a_name_path_finds_one_symbol_and_a_bare_name_lists_its_candidates() {
        let s = syms();
        let one = |q: &str, k: Option<&str>, l: Option<usize>| match find(&s, q, k, l) {
            Found::One(x) => (x.name.clone(), x.start, x.end),
            Found::Many(m) => panic!("{q}: {} candidates", m.len()),
            Found::None => panic!("{q}: none"),
        };
        assert_eq!(one("Ledger::total", None, None), ("total".into(), 6, 10));
        assert_eq!(one("Ledger.total", None, None), ("total".into(), 6, 10));
        assert_eq!(one("Display::fmt", None, None), ("fmt".into(), 23, 29));
        assert_eq!(one("Ledger::fmt", None, None), ("fmt".into(), 23, 29));
        assert_eq!(
            one("total", Some("function"), None),
            ("total".into(), 32, 34)
        );
        assert_eq!(one("total", Some("method"), None), ("total".into(), 6, 10));
        assert_eq!(one("total", None, Some(33)), ("total".into(), 32, 34));
        // The struct, not the impl blocks that hold its name.
        assert_eq!(one("Ledger", None, None), ("Ledger".into(), 0, 3));
        let Found::Many(m) = find(&s, "total", None, None) else {
            panic!("two totals")
        };
        let said = candidates(Path::new("/w/a.rs"), &m);
        assert_eq!(
            said,
            "  method Ledger::total — lines 7-11\n  function total — lines 33-35"
        );
        assert!(matches!(find(&s, "nope", None, None), Found::None));
        assert_eq!(enclosing(&s, 9).map(|x| x.name.as_str()), Some("total"));
        assert_eq!(enclosing(&s, 15).map(|x| x.name.as_str()), Some("new"));
        assert_eq!(enclosing(&s, 4), None);
    }

    #[test]
    fn a_span_widens_over_its_docs_and_attributes_by_its_language() {
        let rust = lines(
            "fn before() {}\n\n//! inner docs stay with the module\n/// Its doc.\n/// More.\n#[expect(\n    clippy::too_many_lines,\n    reason = \"x\"\n)]\n#[inline]\npub fn total() {}\n",
        );
        assert_eq!(
            widen(&rust, 10, Path::new("a.rs")),
            3,
            "docs and attributes, not //!"
        );
        let inner = lines("//! module docs\nfn first() {}\n");
        assert_eq!(
            widen(&inner, 1, Path::new("a.rs")),
            1,
            "//! is not this fn's"
        );
        let py = lines("x = 1\n\n@cached\n@route(\n    \"/a\",\n)\ndef total():\n    pass\n");
        assert_eq!(widen(&py, 6, Path::new("a.py")), 2);
        let ts = lines("const a = 1;\n/**\n * The total.\n * @returns a number\n */\n@Memo()\nexport function total() {}\n");
        assert_eq!(widen(&ts, 6, Path::new("a.ts")), 1);
        let plain = lines("/* not a doc */\nfunction total() {}\n");
        assert_eq!(
            widen(&plain, 1, Path::new("a.js")),
            1,
            "only /** opens a doc"
        );
        let go = lines("package a\n\n// Total sums.\n// It is exact.\nfunc Total() {}\n");
        assert_eq!(widen(&go, 4, Path::new("a.go")), 2);
        let blank = lines("/// far\n\nfn total() {}\n");
        assert_eq!(
            widen(&blank, 2, Path::new("a.rs")),
            2,
            "a blank line ends it"
        );
        assert_eq!(
            widen(&rust, 10, Path::new("a.txt")),
            10,
            "no rule, no widening"
        );
    }

    /// A symbol sharing its first or last line with other code is found; one alone on its
    /// lines (its docs widened above, a field's comma, a trailing comment) is not.
    #[test]
    fn a_symbol_that_shares_a_line_with_other_code_is_found() {
        let at = |text: &str, r: Value| {
            let s = DocumentSymbols::from_value(json!([
                {"name": "x", "kind": 12, "range": r, "selectionRange": r}
            ]))
            .unwrap();
            shared_line(&lines(text), &flatten(&s)[0], Path::new("a.rs"))
        };
        let r = |l0: u32, c0: u32, l1: u32, c1: u32| json!({"start": {"line": l0, "character": c0}, "end": {"line": l1, "character": c1}});
        let two = "fn a() {} fn b() {}";
        assert_eq!(at(two, r(0, 0, 0, 9)), Some(0), "a, before b");
        assert_eq!(at(two, r(0, 10, 0, 19)), Some(0), "b, after a");
        assert_eq!(
            at("impl A { fn m(&self) {} }", r(0, 9, 0, 23)),
            Some(0),
            "an inline method"
        );
        assert_eq!(
            at("struct P { x: u32, y: u32 }", r(0, 11, 0, 17)),
            Some(0),
            "a field"
        );
        assert_eq!(
            at("struct P {\n    pub x: u32,\n}", r(1, 4, 1, 14)),
            None,
            "a field's comma"
        );
        assert_eq!(
            at("fn a() {} // a note", r(0, 0, 0, 9)),
            None,
            "a trailing comment"
        );
        assert_eq!(
            at("/// Its doc.\npub fn t() {\n}\nfn u() {}", r(1, 0, 2, 1)),
            None
        );
        assert_eq!(
            at("fn t() {\n}\r\nfn u() {}", r(0, 0, 2, 0)),
            None,
            "to the next line"
        );
        assert_eq!(
            at("fn t() {\n} fn u() {}", r(0, 0, 1, 1)),
            Some(1),
            "its last line"
        );
        // Columns are UTF-16, not bytes.
        assert_eq!(at("fn a() { \"é\" }", r(0, 0, 0, 14)), None);
        assert_eq!(at("let é = 1; fn a() {}", r(0, 11, 0, 20)), Some(0));
    }

    #[test]
    fn a_hash_is_of_the_spans_lines_alone() {
        let a = lines("x\nfn a() {\n  1\n}\ny\n");
        let b = lines("changed\nfn a() {\n  1\n}\nalso\n");
        assert_eq!(hash(&a, 1, 3), hash(&b, 1, 3));
        assert_ne!(hash(&a, 1, 3), hash(&a, 1, 2));
        assert_eq!(hash(&a, 1, 3).len(), 12);
        assert_eq!(span(39, 87), "lines 40-88");
        assert_eq!(span(4, 4), "line 5");
    }
}

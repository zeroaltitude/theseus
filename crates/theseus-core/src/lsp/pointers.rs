//! Pointers at the point of use (issue 142). A model reaches for `fs.grep` and `fs.read` because
//! they work everywhere; where a language server is ALREADY ready, the result of one of them
//! says, in one line and with the numbers of that very call, what the code tool would have given:
//!
//! - **`fs.grep` of one identifier** (`Foo`, `\bfoo_bar\b`): the identifier's definition is found
//!   among the hits (a hit file's symbol of that name, else `textDocument/definition` from a
//!   hit) and its references asked (`includeDeclaration` false), and when they are fewer than the
//!   grep's lines (a third fewer, or in fewer files) the result ends with
//!   `[grep matched 212 lines in 40 files; lsp_references has the 14 true uses of `Foo` in 6
//!   files (...): lsp_references {"path": ..., "line": 12, "symbol": "Foo"}]`.
//! - **`fs.read` of a large code file with no range** (over [`READ_MIN_LINES`] lines): the
//!   result starts with `[this file is 2,400 lines with 85 symbols; code_read reads one by name
//!   (Ledger::total is 48 lines): code_read {"path": ..., "symbol": "Ledger::total"}]`.
//!
//! The rules, each the reason the line can be trusted and does not nag:
//! - **Never a connection, never a wait**: only [`Board::ready_for`]'s servers, as `grep_symbols`.
//! - **Bounded**: a grep's within [`GREP_WITHIN`], a read's within [`READ_WITHIN`]; past it,
//!   nothing is said.
//! - **A mirror's file too** (`mirror`), when it is the same as the served one: the counts are of the files that are.
//! - **Only when the code tool is better**: a grep of [`GREP_MIN_LINES`] lines or more whose
//!   references are fewer ([`pays`]); a read of a file over [`READ_MIN_LINES`] lines.
//! - **Once** per pattern or file in a conversation: what a session was pointed at is kept
//!   ([`Pointed`]), and a pattern or file asked about once is not asked again.
//! - **In a private place**, on a successful call, as the edit block is.
//! - **Inside the result's budget**: at most [`MAX_CHARS`] characters, and only when the result
//!   with it still fits its cap (a shorter form first), so no budgeted row is ever pushed out.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::readable::Readable;
use super::symbol::{self, Found, Sym};
use super::{lock, Asked, Board};
use crate::narrative::{count, thousands};

/// The time a grep's pointer may take: the hit files' symbols, a definition, the references.
pub const GREP_WITHIN: Duration = Duration::from_millis(1_500);
/// A read's: one `documentSymbol`, as a grep's symbols take.
pub const READ_WITHIN: Duration = super::grep_symbols::WITHIN;
/// The fewest matching lines a grep is pointed for.
pub const GREP_MIN_LINES: u64 = 10;
/// A code file over this many lines is a large one.
pub const READ_MIN_LINES: u64 = 400;
/// A pointer's most characters.
pub const MAX_CHARS: usize = 250;
/// The hit files whose symbols a grep's pointer asks for the definition.
const MAX_FILES: usize = 4;
/// The distinct hit files looked at for a ready server.
const MAX_LOOKED: usize = 50;
/// The sessions whose pointers are kept (past it, the session first noted goes first).
const MAX_SESSIONS: usize = 512;

/// What each session was pointed at, or asked about: `grep:IDENT`, `read:PATH`.
#[derive(Default)]
pub(super) struct Pointed(Mutex<Keys>);

/// Each session's keys, and the sessions in the order they were first noted (review r1, note 4:
/// a session's id says nothing of its age, so the smallest is not the oldest).
#[derive(Default)]
struct Keys {
    by: BTreeMap<String, BTreeSet<String>>,
    order: VecDeque<String>,
}

impl Pointed {
    fn seen(&self, session: &str, key: &str) -> bool {
        lock(&self.0)
            .by
            .get(session)
            .is_some_and(|s| s.contains(key))
    }

    fn note(&self, session: &str, key: String) {
        let mut m = lock(&self.0);
        if !m.by.contains_key(session) {
            while m.by.len() >= MAX_SESSIONS {
                let Some(oldest) = m.order.pop_front() else {
                    break;
                };
                m.by.remove(&oldest);
            }
            m.order.push_back(session.to_string());
        }
        m.by.entry(session.to_string()).or_default().insert(key);
    }
}

/// The identifier a pattern is, bare or between `\b`s: none for any other pattern.
pub(super) fn ident(pattern: &str) -> Option<&str> {
    let p = pattern.strip_prefix("\\b").unwrap_or(pattern);
    let p = p.strip_suffix("\\b").unwrap_or(p);
    let mut c = p.chars();
    let first = c.next()?;
    let word =
        (first.is_alphabetic() || first == '_') && c.all(|c| c.is_alphanumeric() || c == '_');
    (word && p.chars().count() >= 2 && p.chars().any(char::is_alphabetic)).then_some(p)
}

/// A grep's true total from its meta: its matching lines, its files, and whether there are
/// more (a count that stopped, or a cap with no count).
pub(super) fn grep_total(meta: &Value) -> Option<(u64, u64, bool)> {
    let n = |k: &str| meta.get(k).and_then(Value::as_u64);
    match n("matching_lines_total") {
        Some(lines) => Some((
            lines,
            n("files_with_matches_total")?,
            meta.get("total_complete").and_then(Value::as_bool) == Some(false),
        )),
        None => Some((
            n("matching_lines")?,
            n("files_with_matches")?,
            meta.get("capped").and_then(Value::as_bool) == Some(true),
        )),
    }
}

/// Whether the references are the better answer to a grep: enough lines that reading them costs,
/// and references fewer than them, by a third or by their files.
pub(super) fn pays(lines: u64, files: u64, refs: u64, ref_files: u64) -> bool {
    lines >= GREP_MIN_LINES
        && refs > 0
        && refs < lines
        && (lines * 2 >= refs * 3 || ref_files < files)
}

/// The grep's pointer, in its full and its short form.
pub(super) fn grep_line(
    (lines, files, more): (u64, u64, bool),
    ident: &str,
    (refs, ref_files): (u64, u64),
    (path, line): (&Path, usize),
) -> [String; 2] {
    let at_least = if more { "at least " } else { "" };
    let call = format!(
        "lsp_references {{\"path\": {}, \"line\": {line}, \"symbol\": \"{ident}\"}}",
        Value::String(path.display().to_string())
    );
    let head = format!(
        "[grep matched {at_least}{} in {}; lsp_references has the {} of `{ident}` in {}",
        count(lines, "line", "lines"),
        count(files, "file", "files"),
        count(refs, "true use", "true uses"),
        count(ref_files, "file", "files"),
    );
    [
        format!("{head} (no comments, strings or look-alikes): {call}]"),
        format!("{head}: {call}]"),
    ]
}

/// The read's pointer for a file of `total` lines and its symbols: the largest function or
/// method a name reads alone, in its full and its short form. None when there is none.
pub(super) fn read_line(path: &Path, total: u64, syms: &[Sym]) -> Option<[String; 2]> {
    let sep = symbol::sep_for(path);
    let mut fns: Vec<&Sym> = syms
        .iter()
        .filter(|s| matches!(s.kind.name(), "function" | "method" | "constructor"))
        .collect();
    fns.sort_by_key(|s| (std::cmp::Reverse(s.end - s.start), s.start));
    let (s, name) = fns.into_iter().find_map(|s| {
        let name = symbol::path_of(s, sep);
        matches!(symbol::find(syms, &name, None, None), Found::One(_)).then_some((s, name))
    })?;
    let call = format!(
        "code_read {{\"path\": {}, \"symbol\": {}}}",
        Value::String(path.display().to_string()),
        Value::String(name.clone())
    );
    let size = count((s.end - s.start + 1) as u64, "line", "lines");
    Some([
        format!(
            "[this file is {} lines with {}; code_read reads one by name ({name} is {size}): {call}]",
            thousands(total),
            count(syms.len() as u64, "symbol", "symbols"),
        ),
        format!(
            "[this file is {} lines; code_read reads one by name ({name} is {size}): {call}]",
            thousands(total)
        ),
    ])
}

/// `forms`' first that is at most [`MAX_CHARS`] and leaves `text` (of `chars` characters) under
/// `cap` with it and its line break.
fn fitting(forms: &[String; 2], chars: usize, cap: usize) -> Option<&String> {
    forms.iter().find(|f| {
        let n = f.chars().count();
        n <= MAX_CHARS && chars + n < cap
    })
}

/// The references in files this session may read, and their files; none when the definition's
/// own file is not one of them (the line would name it).
async fn counted(
    reader: &Readable,
    path: &Path,
    locs: &[theseus_lsp::types::Location],
) -> Option<(u64, u64)> {
    let at: Vec<PathBuf> = locs
        .iter()
        .filter_map(|l| theseus_lsp::uri::to_path(&l.uri))
        .collect();
    let mut paths = at.clone();
    paths.push(path.to_path_buf());
    paths.sort();
    paths.dedup();
    let may = readable_of(reader, paths).await;
    if !may.contains(path) {
        return None;
    }
    let kept: Vec<&PathBuf> = at.iter().filter(|p| may.contains(*p)).collect();
    let files = kept.iter().collect::<BTreeSet<_>>().len();
    Some((kept.len() as u64, files as u64))
}

/// `path`'s text when this session may read it ([`Readable::text`]: the read rule first, then at
/// most its bound, a regular file, from its resolved path), off the runtime's workers.
async fn readable_text(reader: &Readable, path: &Path) -> Option<String> {
    let (r, p) = (reader.clone(), path.to_path_buf());
    tokio::task::spawn_blocking(move || r.text(&p))
        .await
        .ok()
        .flatten()
}

/// The paths among `paths` this session may read, off the runtime's workers.
async fn readable_of(reader: &Readable, paths: Vec<PathBuf>) -> BTreeSet<PathBuf> {
    let r = reader.clone();
    tokio::task::spawn_blocking(move || paths.into_iter().filter(|p| r.may(p).is_some()).collect())
        .await
        .unwrap_or_default()
}

impl crate::toolrun::ToolRuntime {
    /// The code tool's payoff onto an `fs.grep` or `fs.read` result, where a server is ready
    /// (issue 142): after `grep_symbols`, in a private place, on a successful call.
    pub(crate) async fn code_pointer(
        &self,
        tc: &crate::toolrun::TurnCtx<'_>,
        call: &crate::provider::ToolUse,
        tool: &str,
        status: Option<crate::node::ResultStatus>,
        text: &mut String,
        meta: &mut Value,
    ) {
        let Some(board) = &self.lsp else { return };
        if status != Some(crate::node::ResultStatus::Ok)
            || tc.class != crate::places::PlaceClass::Private
            || !matches!(tool, "fs.grep" | "fs.read")
        {
            return;
        }
        let t0 = Instant::now();
        let reader = board.readable(&self.ctx_in(tc));
        let (session, input) = (tc.session_id, &call.input);
        let (forms, to) = match tool {
            "fs.grep" => (
                board
                    .grep_pointer(session, input, text, meta, &reader)
                    .await,
                "lsp.references",
            ),
            _ => (
                board.read_pointer(session, input, meta, &reader).await,
                "code.read",
            ),
        };
        if let Some(task) = tokio::task::try_id() {
            board.bind(task, &call.id);
        }
        let Some(forms) = forms else { return };
        let cap = self
            .tool(tool)
            .and_then(|t| t.result_max_chars())
            .unwrap_or(self.result_max_chars);
        let Some(line) = fitting(&forms, text.chars().count(), cap) else {
            return;
        };
        match tool {
            "fs.grep" => {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str(line);
            }
            _ => *text = format!("{line}\n{text}"),
        }
        if !meta.is_object() {
            *meta = json!({});
        }
        meta["pointer"] = json!({"to": to, "ms": t0.elapsed().as_millis() as u64});
    }
}

impl Board {
    /// An `fs.grep` of one identifier: its references' count and where to ask them, when a
    /// server is ready for a hit file and they pay.
    async fn grep_pointer(
        self: &Arc<Self>,
        session: &str,
        input: &Value,
        text: &str,
        meta: &Value,
        reader: &Readable,
    ) -> Option<[String; 2]> {
        let ident = ident(input.get("pattern")?.as_str()?)?;
        let mode = input.get("output_mode").and_then(Value::as_str);
        if mode.is_some_and(|m| m != "content") {
            return None;
        }
        let key = format!("grep:{ident}");
        if self.pointed.seen(session, &key) {
            return None;
        }
        let total = grep_total(meta)?;
        if total.0 < GREP_MIN_LINES {
            return None;
        }
        let within = tokio::time::Instant::now() + GREP_WITHIN;
        let hits = tokio::time::timeout_at(within, self.ready_hits(text, reader))
            .await
            .ok()?;
        if hits.is_empty() {
            return None;
        }
        // Asked once: a pattern whose references did not pay is not asked again.
        self.pointed.note(session, key);
        let (path, line, locs) =
            tokio::time::timeout_at(within, self.references_of(ident, &hits, reader))
                .await
                .ok()??;
        let (refs, ref_files) = counted(reader, &path, &locs).await?;
        pays(total.0, total.1, refs, ref_files)
            .then(|| grep_line(total, ident, (refs, ref_files), (&path, line)))
    }

    /// `ident`'s definition among `hits` (a file and a 1-based line) and its references there,
    /// the declaration left out. The definition's file may be one a server named: it goes through
    /// the session's read rule before a byte of it is read or it is opened in a server (review
    /// r1, finding 1), and a file the session may not read ends the pointer there.
    async fn references_of(
        self: &Arc<Self>,
        ident: &str,
        hits: &[(usize, Asked)],
        reader: &Readable,
    ) -> Option<(PathBuf, usize, Vec<theseus_lsp::types::Location>)> {
        let (line, at) = self.definition_of(ident, hits, reader).await?;
        let src = readable_text(reader, &at.path).await?;
        let pos = theseus_lsp::locate(&src, u32::try_from(line).ok()?, ident, Some(1)).ok()?;
        at.live.opened(&at.ask);
        let locs = self
            .call(
                &at.live,
                "textDocument/references",
                at.live.client.references(&at.ask, pos, false),
            )
            .await
            .ok()?;
        let locs = at.view.locations(locs, reader).await;
        Some((at.path, line, locs))
    }

    /// The first hit row of each file a grep's `text` shows whose server is ready and which the
    /// session may read, at most [`MAX_FILES`].
    async fn ready_hits(self: &Arc<Self>, text: &str, reader: &Readable) -> Vec<(usize, Asked)> {
        let mut looked: BTreeSet<PathBuf> = BTreeSet::new();
        let mut ready = Vec::new();
        for row in text.lines() {
            let Some((p, n)) = super::grep_symbols::row_at(row) else {
                continue;
            };
            let p = PathBuf::from(p);
            if looked.len() >= MAX_LOOKED || ready.len() >= MAX_FILES {
                break;
            }
            if !looked.insert(p.clone()) {
                continue;
            }
            if let Some(at) = self.ready_for(&p).await {
                ready.push((n, at));
            }
        }
        let named = ready.iter().map(|(_, at)| at.path.clone()).collect();
        let may = readable_of(reader, named).await;
        ready.retain(|(_, at)| may.contains(&at.path));
        ready
    }

    /// Where `ident` is defined, as a 1-based line and its file, as its server knows it: a hit file's symbol of that
    /// name, else the definition a hit's server gives, when the server for the file it names is ready (never the
    /// hit's, whose root need not hold it).
    async fn definition_of(
        self: &Arc<Self>,
        ident: &str,
        hits: &[(usize, Asked)],
        reader: &Readable,
    ) -> Option<(usize, Asked)> {
        for (_, at) in hits {
            let Ok(syms) = self.symbols_in(&at.live, &at.ask).await else {
                continue;
            };
            if let Some(s) = syms.iter().find(|s| s.name == ident) {
                return Some((s.at + 1, self.ready_for(&at.path).await?));
            }
        }
        let (n, at) = hits.first()?;
        let src = readable_text(reader, &at.path).await?;
        let pos = theseus_lsp::locate(&src, u32::try_from(*n).ok()?, ident, Some(1)).ok()?;
        at.live.opened(&at.ask);
        let locs = self
            .call(
                &at.live,
                "textDocument/definition",
                at.live.client.definition(&at.ask, pos),
            )
            .await
            .ok()?;
        let locs = at.view.locations(locs, reader).await;
        let loc = locs.first()?;
        let path = theseus_lsp::uri::to_path(&loc.uri)?;
        Some((
            loc.range.start.line as usize + 1,
            self.ready_for(&path).await?,
        ))
    }

    /// An `fs.read` of a large code file with no range: its size, its symbols, and one a name
    /// reads alone, when its server is ready.
    async fn read_pointer(
        self: &Arc<Self>,
        session: &str,
        input: &Value,
        meta: &Value,
        reader: &Readable,
    ) -> Option<[String; 2]> {
        let ranged = ["offset", "limit", "pages"]
            .iter()
            .any(|k| input.get(*k).is_some_and(|v| !v.is_null()));
        let total = meta.get("lines_total").and_then(Value::as_u64)?;
        if ranged || total <= READ_MIN_LINES {
            return None;
        }
        let path = PathBuf::from(meta.get("path")?.as_str()?);
        if !super::coding::code_file(&path) {
            return None;
        }
        let within = tokio::time::Instant::now() + READ_WITHIN;
        let at = tokio::time::timeout_at(within, self.ready_for(&path))
            .await
            .ok()??;
        let key = format!("read:{}", path.display());
        if self.pointed.seen(session, &key)
            || !readable_of(reader, vec![path.clone()])
                .await
                .contains(&path)
        {
            return None;
        }
        self.pointed.note(session, key);
        let syms = tokio::time::timeout_at(within, self.symbols_in(&at.live, &at.ask))
            .await
            .ok()?
            .ok()?;
        read_line(&path, total, &syms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_is_an_identifier_bare_or_between_word_boundaries() {
        assert_eq!(ident("Foo"), Some("Foo"));
        assert_eq!(ident("\\bfoo_bar\\b"), Some("foo_bar"));
        assert_eq!(ident("_private"), Some("_private"));
        for no in [
            "fn foo",
            "foo.*",
            "a",
            "__",
            "9lives",
            "foo|bar",
            "\\bfoo bar\\b",
            "",
        ] {
            assert_eq!(ident(no), None, "{no}");
        }
    }

    #[test]
    fn the_grep_total_is_its_true_one_when_it_was_counted() {
        let cut = json!({"matching_lines": 200, "files_with_matches": 30, "capped": true,
            "matching_lines_total": 212, "files_with_matches_total": 40, "total_complete": true});
        assert_eq!(grep_total(&cut), Some((212, 40, false)));
        let whole = json!({"matching_lines": 14, "files_with_matches": 3, "capped": false});
        assert_eq!(grep_total(&whole), Some((14, 3, false)));
        let capped = json!({"matching_lines": 5, "files_with_matches": 2, "capped": true});
        assert_eq!(grep_total(&capped), Some((5, 2, true)));
    }

    #[test]
    fn the_references_pay_only_when_they_are_fewer_by_a_third_or_by_files() {
        assert!(pays(212, 40, 14, 6));
        assert!(pays(15, 5, 10, 5));
        assert!(pays(12, 6, 11, 3), "fewer files");
        assert!(!pays(12, 6, 11, 6), "neither");
        assert!(!pays(9, 9, 1, 1), "few lines");
        assert!(!pays(50, 10, 0, 0), "no references");
        assert!(!pays(20, 2, 40, 1), "more references than lines");
    }

    #[test]
    fn the_grep_line_shows_the_numbers_and_the_call_in_its_budget() {
        let [full, short] = grep_line(
            (212, 40, false),
            "Foo",
            (14, 6),
            (Path::new("/w/src/foo.rs"), 12),
        );
        assert_eq!(
            full,
            "[grep matched 212 lines in 40 files; lsp_references has the 14 true uses of `Foo` in \
             6 files (no comments, strings or look-alikes): lsp_references {\"path\": \
             \"/w/src/foo.rs\", \"line\": 12, \"symbol\": \"Foo\"}]"
        );
        assert!(full.chars().count() <= MAX_CHARS, "{full}");
        assert!(!short.contains("look-alikes") && short.ends_with("\"symbol\": \"Foo\"}]"));
        let [more, _] = grep_line((200, 1, true), "x_y", (1, 1), (Path::new("/a.rs"), 1));
        assert!(
            more.starts_with("[grep matched at least 200 lines in 1 file; lsp_references has the 1 true use of `x_y` in 1 file"),
            "{more}"
        );
        // The longer form that does not fit gives way to the shorter, and none to a result at its cap.
        let forms = [format!("[{}]", "x".repeat(300)), "[short]".to_string()];
        assert_eq!(fitting(&forms, 10, 1_000), Some(&forms[1]));
        assert_eq!(fitting(&forms, 995, 1_000), None);
    }

    /// Past its bound, the session noted first goes, whatever its id (review r1, note 4: the
    /// smallest id went, so a session still at work could be pointed again).
    #[test]
    fn past_its_bound_the_session_noted_first_goes_first() {
        let p = Pointed::default();
        p.note("z-first", "grep:a".into());
        for i in 0..MAX_SESSIONS - 1 {
            p.note(&format!("a{i:04}"), "grep:a".into());
        }
        p.note("z-first", "grep:b".into());
        assert!(
            p.seen("z-first", "grep:b"),
            "a session already kept is not new"
        );
        p.note("m-last", "grep:a".into());
        assert!(!p.seen("z-first", "grep:a"), "the first noted went");
        assert!(p.seen("a0000", "grep:a"), "the smallest id stays");
        assert!(p.seen("m-last", "grep:a"));
    }
}

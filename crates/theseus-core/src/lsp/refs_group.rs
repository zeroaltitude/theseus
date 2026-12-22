//! `lsp.references`, grouped (issue 136, history #3): each reference's line, trimmed and capped,
//! in three groups with EXACT counts: code, tests (a path under `tests/`, `*_test.*`,
//! `test_*.py`, `tests_*.rs`, `*.test.*`/`*.spec.*`, or a line inside a `tests` module the
//! file's symbols show), and text mentions: the whole-word LEXICAL hits the server does not
//! count (comments, strings, docs, other symbols of the same name), searched in the root's files
//! of the server's languages and its Markdown, and labelled as lexical. Rows go in pages of
//! [`PAGE_ROWS`], the references first and of the mentions only the first few until a page of them is asked for; the
//! result names the next page's call.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_lsp::types::Location;

use super::readable::{all_left_out, left_out, Readable};
use super::{Asked, Board};

/// The rows one page shows.
pub(super) const PAGE_ROWS: usize = 60;
/// The text mentions shown after the references; the rest are pages of their own, asked for.
const FEW_MENTIONS: usize = 5;
/// The most characters of one reference's line.
pub(super) const LINE_CHARS: usize = 200;
/// The most files whose symbols are asked for their `tests` modules, and the time they may take.
const MODULE_FILES: usize = 20;
const MODULES_WITHIN: Duration = Duration::from_secs(2);
/// The text search's bounds: its files, its time, its hits, one file's bytes.
const TEXT_FILES: usize = 20_000;
const TEXT_WITHIN: Duration = Duration::from_secs(2);
const TEXT_HITS: usize = 10_000;
const TEXT_FILE_BYTES: u64 = 4 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Code,
    Tests,
    Text,
}

impl Group {
    fn label(self) -> &'static str {
        match self {
            Group::Code => "code",
            Group::Tests => "tests",
            Group::Text => "text mentions, lexical",
        }
    }
}

/// The page a call asks for, taken out of its input (the shared addressing has no such field):
/// the input without it, and the page, from 1. Only `lsp.references` takes one.
pub(super) fn take_page(input: &Value, references: bool) -> Result<(Value, usize), String> {
    let mut rest = input.clone();
    let page = rest.as_object_mut().and_then(|o| o.remove("page"));
    match (page, references) {
        (None, _) => Ok((rest, 1)),
        (Some(_), false) => Err("invalid input: page is lsp.references' alone".into()),
        (Some(p), true) => match p.as_u64() {
            Some(n) if n >= 1 => Ok((rest, n as usize)),
            _ => Err("invalid input: page is a whole number from 1".into()),
        },
    }
}

/// Whether a path is a test's by its name: under `tests/`, `test/` or `__tests__/`, or named
/// `*_test.*`, `test_*.py`, `conftest.py`, `tests_*.rs`, `*_tests.rs`, `*.test.*`, `*.spec.*`, `*.cy.*`, `*.e2e.*`.
pub(super) fn test_path(path: &Path) -> bool {
    let dir = path
        .parent()
        .into_iter()
        .flat_map(Path::components)
        .any(|c| matches!(c.as_os_str().to_str(), Some("tests" | "test" | "__tests__")));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let stem = name.split('.').next().unwrap_or("");
    dir || name == "conftest.py"
        || stem.ends_with("_test")
        || stem.ends_with("_tests")
        || (stem.starts_with("test_") && name.ends_with(".py"))
        || (stem.starts_with("tests_") && name.ends_with(".rs"))
        || [".test.", ".spec.", ".cy.", ".e2e."]
            .iter()
            .any(|t| name.contains(t))
}

/// A line as a row shows it: trimmed, at most [`LINE_CHARS`] characters.
pub(super) fn shown_line(line: &str) -> String {
    let t = line.trim();
    // Through `scrub::safe`: a source line can hold a known value, which a cut must never split.
    match crate::scrub::safe::head(t, LINE_CHARS) {
        (kept, true) => format!("{kept}… [line cut]"),
        (_, false) => t.to_string(),
    }
}

/// Whether `name` is a word (letters, digits, `_`), which the text search looks for whole.
fn word(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Whether `line` holds `name` as a whole word.
fn holds_word(line: &str, name: &str) -> bool {
    let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    line.match_indices(name).any(|(i, _)| {
        !ident(line[..i].chars().next_back()) && !ident(line[i + name.len()..].chars().next())
    })
}

/// The text search's hits: (file, 0-based line, the line), whether it reached its end, and how
/// many files it left unread because this session may not read them (`readable`).
pub(super) fn lexical(
    root: &Path,
    exts: &[String],
    r: &Readable,
    name: &str,
) -> (Vec<(PathBuf, usize, String)>, bool, usize) {
    let t0 = Instant::now();
    let mut walk = ignore::WalkBuilder::new(root);
    walk.hidden(true)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git");
    let (mut out, mut files, mut left) = (Vec::new(), 0usize, 0usize);
    for e in walk.build().flatten() {
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let p = e.path();
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
        if !(ext == "md" || exts.iter().any(|x| x == ext)) {
            continue;
        }
        files += 1;
        if files > TEXT_FILES || out.len() >= TEXT_HITS || t0.elapsed() > TEXT_WITHIN {
            return (out, false, left);
        }
        if e.metadata().map_or(true, |m| m.len() > TEXT_FILE_BYTES) {
            continue;
        }
        let Some(text) = r.text(p) else {
            left += 1;
            continue;
        };
        for (n, line) in text.lines().enumerate() {
            if holds_word(line, name) {
                out.push((p.to_path_buf(), n, line.to_string()));
            }
        }
    }
    (out, true, left)
}

struct Row {
    group: Group,
    path: PathBuf,
    line: usize,
    col: u32,
    text: String,
}

impl Board {
    /// The spans of the `tests` modules (`mod tests`, `mod tests_x`, `mod test`) in each of
    /// `files` (at most [`MODULE_FILES`], within [`MODULES_WITHIN`]) that `at`'s server serves.
    async fn test_modules(
        &self,
        at: &Asked,
        files: &[PathBuf],
    ) -> BTreeMap<PathBuf, Vec<(usize, usize)>> {
        let mut out = BTreeMap::new();
        let ask = async {
            for f in files.iter().take(MODULE_FILES) {
                let Some(syms) = self.symbols_beside(at, f).await else {
                    continue;
                };
                let spans: Vec<(usize, usize)> = syms
                    .iter()
                    .filter(|s| s.kind.name() == "module")
                    .filter(|s| {
                        s.name == "tests" || s.name == "test" || s.name.starts_with("tests_")
                    })
                    .map(|s| (s.start, s.end))
                    .collect();
                if !spans.is_empty() {
                    out.insert(f.clone(), spans);
                }
            }
        };
        let _ = tokio::time::timeout(MODULES_WITHIN, ask).await;
        out
    }

    /// `lsp.references`' answer for `locs` (what the server found for `name`), page `page`:
    /// the text, and what it adds to the call's meta.
    pub(super) async fn references_grouped(
        &self,
        at: &Asked,
        reader: &Readable,
        name: &str,
        locs: &[Location],
        page: usize,
    ) -> Result<(String, Value), String> {
        if locs.is_empty() {
            let text = match at.view.unread() {
                0 => format!("No references found to `{name}`."),
                n => withheld(at, name, n),
            };
            return Ok((text, json!({"page": 1, "pages": 1})));
        }
        let mut by_file: BTreeMap<PathBuf, Vec<(usize, u32)>> = BTreeMap::new();
        for l in locs {
            let p = theseus_lsp::uri::to_path(&l.uri).unwrap_or_else(|| PathBuf::from(&l.uri));
            by_file
                .entry(p)
                .or_default()
                .push((l.range.start.line as usize, l.range.start.character));
        }
        // Inline test modules are Rust's way (`#[cfg(test)] mod tests`); elsewhere a test is
        // known by its file's name.
        let (texts, left) = readable_texts(&by_file, reader).await;
        let unnamed: Vec<PathBuf> = texts
            .keys()
            .filter(|p| !test_path(p) && p.extension().is_some_and(|e| e == "rs"))
            .cloned()
            .collect();
        let modules = self.test_modules(at, &unnamed).await;
        let mut rows = Vec::new();
        let mut seen: BTreeSet<(PathBuf, usize)> = BTreeSet::new();
        for (path, mut found) in by_file.clone() {
            found.sort_unstable();
            let Some(lines) = texts.get(&path) else {
                continue;
            };
            let named_test = test_path(&path);
            for (line, col) in found {
                let in_module = modules
                    .get(&path)
                    .is_some_and(|m| m.iter().any(|(a, b)| *a <= line && line <= *b));
                seen.insert((path.clone(), line));
                rows.push(Row {
                    group: match named_test || in_module {
                        true => Group::Tests,
                        false => Group::Code,
                    },
                    path: path.clone(),
                    line,
                    col,
                    text: shown_line(lines.get(line).map_or("", String::as_str)),
                });
            }
        }
        let (mentions, complete, unread) = match word(name) {
            true => {
                let (root, exts, r, n) = (
                    at.view.root(&at.live).to_path_buf(),
                    at.live.entry.extensions.clone(),
                    reader.clone(),
                    name.to_string(),
                );
                tokio::task::spawn_blocking(move || lexical(&root, &exts, &r, &n))
                    .await
                    .map_err(|e| format!("the text search failed: {e}"))?
            }
            false => (Vec::new(), true, 0),
        };
        for (path, line, text) in mentions {
            if seen.insert((path.clone(), line)) {
                rows.push(Row {
                    group: Group::Text,
                    path,
                    line,
                    col: 0,
                    text: shown_line(&text),
                });
            }
        }
        if rows.is_empty() && left > 0 {
            let meta = json!({"page": 1, "pages": 1, "left_out": left, "text_unread": unread});
            return Ok((withheld(at, name, left + at.view.unread()), meta));
        }
        rows.sort_by(|a, b| {
            (a.group, &a.path, a.line, a.col).cmp(&(b.group, &b.path, b.line, b.col))
        });
        let (mut text, mut meta) = render(
            name,
            locs.len(),
            by_file.len(),
            &rows,
            page,
            complete,
            word(name),
        );
        said_unread(&mut text, &mut meta, left, unread);
        Ok((text, meta))
    }
}

/// References found, `n` of them, every one in a place this session may not read: said so, never "no references"
/// (issue 145, as implementations and calls say it since 144).
fn withheld(at: &Asked, name: &str, n: usize) -> String {
    all_left_out(
        at.live.server(),
        n,
        ("reference", "references"),
        &format!("to `{name}`"),
    )
}

/// Each file's lines, when this session may read it (`readable`): one it may not is neither read
/// nor opened in the server, and its references are left out; how many.
async fn readable_texts(
    by_file: &BTreeMap<PathBuf, Vec<(usize, u32)>>,
    reader: &Readable,
) -> (BTreeMap<PathBuf, Vec<String>>, usize) {
    let mut texts = BTreeMap::new();
    let mut left = 0usize;
    for (path, at) in by_file {
        match reader.lines(path).await {
            Some(lines) => {
                texts.insert(path.clone(), lines);
            }
            None => left += at.len(),
        }
    }
    (texts, left)
}

/// What the answer says of the references it left out and the files the text search did not
/// read, each this session's to read no more.
fn said_unread(text: &mut String, meta: &mut Value, left: usize, unread: usize) {
    if left > 0 {
        text.push('\n');
        text.push_str(&left_out(left));
    }
    if unread > 0 {
        text.push_str(&format!(
            "\nThe text search left out {} this session may not read.",
            crate::narrative::count(unread as u64, "file", "files")
        ));
    }
    meta["left_out"] = json!(left);
    meta["text_unread"] = json!(unread);
}

/// The groups' counts line, the page's rows, and where the next page is.
fn render(
    name: &str,
    refs: usize,
    ref_files: usize,
    rows: &[Row],
    page: usize,
    complete: bool,
    searched: bool,
) -> (String, Value) {
    use crate::narrative::count;
    let mut counts: BTreeMap<Group, (usize, BTreeSet<&Path>)> = BTreeMap::new();
    for r in rows {
        let c = counts.entry(r.group).or_default();
        c.0 += 1;
        c.1.insert(&r.path);
    }
    let of = |g: Group| counts.get(&g).map_or((0, 0), |(n, f)| (*n, f.len()));
    let (code, tests, text) = (of(Group::Code), of(Group::Tests), of(Group::Text));
    let at_least = if complete { "" } else { "at least " };
    let text_said = match searched {
        true => format!(
            "text mentions: {at_least}{} in {} (lexical: comments, strings, docs, or other \
             symbols of the same name, which the server does not count)",
            text.0,
            count(text.1 as u64, "file", "files")
        ),
        false => format!("text mentions: not searched (`{name}` is not a word)"),
    };
    let mut out = vec![
        format!(
            "{} to `{name}` in {}:",
            count(refs as u64, "reference", "references"),
            count(ref_files as u64, "file", "files"),
        ),
        format!(
            "code: {} in {} · tests: {} in {} · {text_said}",
            code.0,
            count(code.1 as u64, "file", "files"),
            tests.0,
            count(tests.1 as u64, "file", "files"),
        ),
    ];
    // The references first, page by page; then, on their last page, the first few text mentions. A name that is also a
    // common word has hundreds, and they were three quarters of an answer's bytes (issue 143's test): the count above
    // and these say enough, and the pages after hold them all.
    let refs_end = rows.partition_point(|r| r.group != Group::Text);
    let (true_ones, mentions) = rows.split_at(refs_end);
    let ref_pages = true_ones.len().div_ceil(PAGE_ROWS).max(1);
    let more_mentions = mentions.len() > FEW_MENTIONS;
    let pages = ref_pages
        + match more_mentions {
            true => mentions.len().div_ceil(PAGE_ROWS),
            false => 0,
        };
    let meta = json!({
        "groups": {"code": code.0, "tests": tests.0, "text": text.0},
        "text_complete": complete, "page": page, "pages": pages,
    });
    if page > pages {
        out.push(format!(
            "[page {page} is past the last, {pages}: page=1 starts again]"
        ));
        return (out.join("\n"), meta);
    }
    let cut = |rows: &[Row], n: usize| (n * PAGE_ROWS).min(rows.len());
    if page > ref_pages {
        let n = page - ref_pages;
        let (from, to) = (cut(mentions, n - 1), cut(mentions, n));
        listed(&mut out, mentions, (from, to), false);
    } else {
        let (from, to) = (cut(true_ones, page - 1), cut(true_ones, page));
        listed(&mut out, true_ones, (from, to), false);
    }
    if page == ref_pages && !mentions.is_empty() {
        listed(
            &mut out,
            mentions,
            (0, mentions.len().min(FEW_MENTIONS)),
            more_mentions,
        );
    }
    if page == ref_pages && more_mentions {
        out.push(format!(
            "[the first {FEW_MENTIONS} of {at_least}{} text mentions: lsp_references with page={} \
             shows them all, {PAGE_ROWS} a page]",
            mentions.len(),
            page + 1
        ));
    } else if page < pages {
        out.push(format!(
            "[page {page} of {pages}, {PAGE_ROWS} rows each: lsp_references with page={} shows the next]",
            page + 1
        ));
    }
    (out.join("\n"), meta)
}

/// `rows[from..to]` under their groups' and files' heads, each with its count in all of `rows`; `sample`, when only
/// the first few are shown.
fn listed(out: &mut Vec<String>, rows: &[Row], (from, to): (usize, usize), sample: bool) {
    let (mut group, mut file): (Option<Group>, Option<&Path>) = (None, None);
    for r in &rows[from..to] {
        if group != Some(r.group) {
            let n = rows.iter().filter(|x| x.group == r.group).count();
            let more = match group.is_none() && from > 0 && rows[from - 1].group == r.group {
                true => ", continued",
                false if sample => ", the first few",
                false => "",
            };
            out.push(format!("{} ({n}{more}):", r.group.label()));
            group = Some(r.group);
            file = None;
        }
        if file != Some(r.path.as_path()) {
            let n = rows
                .iter()
                .filter(|x| x.group == r.group && x.path == r.path)
                .count();
            out.push(format!("{} ({n})", r.path.display()));
            file = Some(&r.path);
        }
        out.push(format!("{:>7}: {}", r.line + 1, r.text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tests_path_is_known_by_its_name() {
        for p in [
            "/w/tests/a.rs",
            "/w/src/a_test.go",
            "/w/test_a.py",
            "/w/src/tests_lsp.rs",
            "/w/src/a.test.ts",
            "/w/src/a.spec.js",
            "/w/e2e/a.cy.ts",
            "/w/pkg/conftest.py",
            "/w/src/__tests__/a.js",
        ] {
            assert!(test_path(Path::new(p)), "{p}");
        }
        for p in [
            "/w/src/a.rs",
            "/w/src/testing.rs",
            "/w/test_a.rs",
            "/w/src/contest.py",
        ] {
            assert!(!test_path(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn a_line_is_trimmed_and_capped_and_a_word_is_whole() {
        assert_eq!(shown_line("   let x = 1;  "), "let x = 1;");
        let long = "x".repeat(500);
        let s = shown_line(&long);
        assert!(
            s.starts_with(&"x".repeat(200)) && s.ends_with("… [line cut]"),
            "{s}"
        );
        assert!(holds_word("a total here", "total"));
        assert!(!holds_word("subtotal and totals", "total"));
        assert!(holds_word("(total)", "total"));
    }

    #[test]
    fn the_rows_go_by_group_then_file_in_pages_with_exact_counts() {
        let row = |g, p: &str, l| Row {
            group: g,
            path: PathBuf::from(p),
            line: l,
            col: 0,
            text: format!("t{l}"),
        };
        let mut rows: Vec<Row> = (0..70).map(|l| row(Group::Code, "/w/a.rs", l)).collect();
        rows.push(row(Group::Tests, "/w/tests/t.rs", 3));
        rows.push(row(Group::Text, "/w/README.md", 9));
        let (p1, m) = render("total", 71, 2, &rows, 1, true, true);
        assert!(p1.starts_with("71 references to `total` in 2 files:\ncode: 70 in 1 file · tests: 1 in 1 file · text mentions: 1 in 1 file (lexical"), "{p1}");
        assert!(
            p1.contains("\ncode (70):\n/w/a.rs (70)\n      1: t0\n"),
            "{p1}"
        );
        assert!(
            p1.ends_with("[page 1 of 2, 60 rows each: lsp_references with page=2 shows the next]"),
            "{p1}"
        );
        assert_eq!(m["groups"], json!({"code": 70, "tests": 1, "text": 1}));
        let (p2, _) = render("total", 71, 2, &rows, 2, true, true);
        assert!(
            p2.contains("code (70, continued):\n/w/a.rs (70)\n     61: t60"),
            "{p2}"
        );
        assert!(
            p2.contains("tests (1):\n/w/tests/t.rs (1)\n      4: t3"),
            "{p2}"
        );
        assert!(
            p2.contains("text mentions, lexical (1):\n/w/README.md (1)\n     10: t9"),
            "{p2}"
        );
        assert!(!p2.contains("[page"), "the last page names no next: {p2}");
        let (p3, _) = render("total", 71, 2, &rows, 3, false, true);
        assert!(
            p3.contains("text mentions: at least 1") && p3.contains("[page 3 is past the last, 2"),
            "{p3}"
        );
        let (op, _) = render("->", 71, 2, &rows, 1, true, false);
        assert!(
            op.contains("text mentions: not searched (`->` is not a word)"),
            "{op}"
        );
    }

    /// The true references come first and whole; the text mentions are a count and the first five, and the pages after
    /// hold them all (issue 143).
    #[test]
    fn the_mentions_are_a_count_and_the_first_few_until_they_are_asked_for() {
        let row = |g, p: &str, l| Row {
            group: g,
            path: PathBuf::from(p),
            line: l,
            col: 0,
            text: format!("t{l}"),
        };
        let mut rows = vec![
            row(Group::Code, "/w/a.rs", 0),
            row(Group::Code, "/w/a.rs", 1),
        ];
        rows.extend((0..70).map(|l| row(Group::Text, "/w/README.md", l)));
        let (p1, m) = render("new", 2, 1, &rows, 1, true, true);
        assert_eq!(
            (m["pages"].as_u64(), m["groups"]["text"].as_u64()),
            (Some(3), Some(70))
        );
        assert!(p1.contains("text mentions: 70 in 1 file (lexical"), "{p1}");
        assert!(
            p1.contains("code (2):\n/w/a.rs (2)\n      1: t0\n      2: t1\ntext mentions, lexical (70, the first few):"),
            "{p1}"
        );
        assert_eq!(p1.matches(": t").count(), 2 + FEW_MENTIONS, "{p1}");
        assert!(
            p1.ends_with("[the first 5 of 70 text mentions: lsp_references with page=2 shows them all, 60 a page]"),
            "{p1}"
        );
        let (p2, _) = render("new", 2, 1, &rows, 2, true, true);
        assert!(
            !p2.contains("code (2):") && p2.contains("lexical (70):\n"),
            "{p2}"
        );
        assert_eq!(p2.matches(": t").count(), 60, "{p2}");
        assert!(
            p2.contains("lsp_references with page=3 shows the next"),
            "{p2}"
        );
        let (p3, _) = render("new", 2, 1, &rows, 3, true, true);
        assert!(
            p3.contains("lexical (70, continued):") && p3.ends_with("     70: t69"),
            "{p3}"
        );
    }
}

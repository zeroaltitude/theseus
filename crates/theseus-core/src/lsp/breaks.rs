//! What an edit broke in other files (issue 162). A language server is asked about the edited file, and answers for that file
//! alone: a trait that gained a required function reads as clean, and so did the edit, while each of its implementers no
//! longer built. So where an edit changed what a name *is* (a function's signature, a type, a trait, a constant; never a
//! function's body), the files that say that name are asked about too, and a later result says which of them have errors.
//!
//! - **Which names** ([`names`]): of the symbols whose declaration holds a changed line, and those a removed line declared
//!   that are gone. A function in a trait is the trait's too, since an implementer names the trait and not the function.
//! - **Which files**: those of the same checkout whose text holds one of the names as a whole word, at most [`LOOKED`],
//!   the likeliest first; the answer says how many it left.
//! - **When**: after the edit's own report, in the background, the checkout laid over as for any question; what it finds
//!   rides on the session's next result, as a late report does (`edits`). A newer edit of the file ends an older look.
//! - **What it claims**: that these files have errors now, by the language server's word, and never that the edit made
//!   them: an error may have stood there before.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use theseus_protocol::diff::{rows, Kind};

use super::readable::Readable;
use super::symbol::Sym;
use super::{refs_group, Board, LATE_WITHIN};

/// The most files one edit's look asks about.
pub(super) const LOOKED: usize = 16;
/// The most names it follows.
const NAMES: usize = 6;
/// The longest a look takes in milliseconds, its server's first answers after a change included; what it has by then it says.
pub(super) const WITHIN_MS: u64 = 60_000;
/// The most files with errors it names.
const NAMED: usize = 6;

/// What a look found.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Broke {
    pub names: Vec<String>,
    /// How many files were asked about, and how many more say one of the names.
    pub looked: usize,
    pub more: usize,
    /// The search for them reached a bound of its own: there may be more that nobody counted.
    pub cut: bool,
    /// The files with errors: each with its count, and its first one as a line.
    pub files: Vec<(PathBuf, usize, String)>,
}

impl Broke {
    pub fn errors(&self) -> usize {
        self.files.iter().map(|(_, n, _)| n).sum()
    }

    /// The report, a line and one for each file with errors.
    pub fn lines(&self) -> Vec<String> {
        let names: Vec<String> = self.names.iter().map(|n| format!("`{n}`")).collect();
        let of = match self.looked {
            1 => "1 other file that names it".to_string(),
            n => format!("{n} other files that name it"),
        };
        let left = match (self.more, self.cut) {
            (0, false) => String::new(),
            (0, true) => " (the search for them was cut short: build to know)".into(),
            (n, cut) => {
                let least = if cut { "at least " } else { "" };
                format!(" ({least}{n} more not looked at: build to know)")
            }
        };
        let mut out = vec![match self.files.len() {
            0 => format!(
                "This edit changed {}: no error found in {of} by the language server{left}",
                names.join(", ")
            ),
            1 => format!(
                "This edit changed {}, and 1 of {of} has errors now{left}:",
                names.join(", ")
            ),
            n => format!(
                "This edit changed {}, and {n} of {of} have errors now{left}:",
                names.join(", ")
            ),
        }];
        for (_, n, first) in self.files.iter().take(NAMED) {
            out.push(match n {
                1 => format!("  {first}"),
                n => format!("  {first} (the first of {n} there)"),
            });
        }
        if self.files.len() > NAMED {
            out.push(format!("  …and {} more files", self.files.len() - NAMED));
        }
        out
    }
}

/// A line that declares something, by the languages served: the word it declares.
fn declared(line: &str) -> Option<&str> {
    const WORDS: [&str; 14] = [
        "fn",
        "struct",
        "enum",
        "trait",
        "type",
        "const",
        "static",
        "union",
        "def",
        "class",
        "function",
        "interface",
        "macro_rules!",
        "let",
    ];
    let mut words = line
        .split(|c: char| c.is_whitespace() || c == '(')
        .filter(|w| !w.is_empty());
    let word = words.find(|w| WORDS.contains(w))?;
    if word == "let" {
        return None;
    }
    let rest = words.next()?;
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// Whether a line says nothing another file could break on: a comment, or an attribute that changes no meaning.
fn idle(line: &str) -> bool {
    const ATTRS: [&str; 6] = ["inline", "allow", "expect", "doc", "must_use", "cold"];
    let l = line.trim();
    let attr = l.strip_prefix("#[").map(|a| {
        let end = a.find(|c: char| !(c.is_alphanumeric() || c == '_'));
        &a[..end.unwrap_or(a.len())]
    });
    l.is_empty()
        || ["//", "/*", "* ", "*/", "# "]
            .iter()
            .any(|c| l.starts_with(c))
        || attr.is_some_and(|a| ATTRS.contains(&a))
}

/// Whether a symbol is a function of some kind: its declaration is its signature, and its body breaks no other file.
fn is_function(s: &Sym) -> bool {
    matches!(s.kind.name(), "function" | "method" | "constructor")
}

/// The last line of a symbol's declaration: all of it, but for a function, whose own ends where its body begins.
fn declaration_end(s: &Sym, lines: &[String]) -> usize {
    if !is_function(s) {
        return s.end;
    }
    (s.at..=s.end)
        .find(|n| {
            let l = lines.get(*n).map_or("", |l| l.trim_end());
            l.contains('{') || l.ends_with(';') || l.ends_with(':')
        })
        .unwrap_or(s.at)
}

/// The names a diff changed the meaning of, in the new text `lines` with the symbols `syms`.
pub(super) fn names(unified: &str, lines: &[String], syms: &[Sym]) -> Vec<String> {
    let rows = rows(unified);
    let mut at: Vec<usize> = Vec::new();
    let mut gone: Vec<&str> = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        match r.kind {
            _ if idle(&r.text) => {}
            Kind::Added => at.extend(r.new.map(|n| n.saturating_sub(1) as usize)),
            Kind::Removed => {
                gone.extend(declared(&r.text));
                // Where it stood: the next line the new text has.
                let next = rows[i..].iter().find_map(|x| x.new);
                at.extend(next.map(|n| n.saturating_sub(1) as usize));
            }
            _ => {}
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut put = |n: &str| {
        let known = out.iter().any(|x| x == n);
        if !known && n.chars().count() > 2 && n.chars().all(|c| c.is_alphanumeric() || c == '_') {
            out.push(n.to_string());
        }
    };
    let inside = |s: &Sym| {
        // Nothing outside a function sees what is declared in it, nor a tests module's.
        s.chain.iter().any(|(n, k)| {
            matches!(k.name(), "function" | "method") || n == "tests" || n.starts_with("tests_")
        })
    };
    for line in at {
        let Some(s) = super::symbol::enclosing(syms, line) else {
            continue;
        };
        if inside(s) || line > declaration_end(s, lines) || s.kind.name() == "module" {
            continue;
        }
        let parent = s.chain.last();
        let part = matches!(s.kind.name(), "field" | "enum member" | "property");
        // An implementer names the trait, and who makes a value names its type.
        if let Some((n, k)) = parent {
            if part || matches!(k.name(), "interface" | "enum" | "struct") {
                put(n);
            }
        }
        if !part && s.kind.name() != "object" {
            put(&s.name);
        }
    }
    for n in gone {
        if !syms.iter().any(|s| s.name == n) {
            put(n);
        }
    }
    out.truncate(NAMES);
    out
}

/// The files that say one of `names`, the likeliest to break first: those that say most of them, then those nearest to
/// `path`, by the folders they share.
fn holders(hits: BTreeMap<PathBuf, usize>, path: &Path) -> Vec<PathBuf> {
    let shared = |p: &Path| {
        let same = p.components().zip(path.components());
        same.take_while(|(a, b)| a == b).count()
    };
    let mut all: Vec<(PathBuf, usize)> = hits.into_iter().filter(|(p, _)| p != path).collect();
    all.sort_by_key(|(p, n)| (std::cmp::Reverse((*n, shared(p))), p.clone()));
    all.into_iter().map(|(p, _)| p).collect()
}

/// The part of an edit's diff that is `path`'s (`meta.diff`, one file's or a patch's several in a row).
pub(super) fn diff_of(meta: &serde_json::Value, path: &Path) -> Option<String> {
    let whole = meta.pointer("/diff/unified")?.as_str()?;
    let lines: Vec<&str> = whole.lines().collect();
    let begins = |i: usize| {
        lines[i].starts_with("--- ") && lines.get(i + 1).is_some_and(|l| l.starts_with("+++ "))
    };
    let heads: Vec<usize> = (0..lines.len()).filter(|i| begins(*i)).collect();
    if heads.len() < 2 {
        return Some(whole.to_string());
    }
    let mine = heads.iter().position(|i| {
        let name = lines[i + 1][4..]
            .split('\t')
            .next()
            .unwrap_or_default()
            .trim();
        let name = name.strip_prefix("b/").unwrap_or(name);
        path.ends_with(name.trim_start_matches("./"))
    })?;
    let end = heads.get(mine + 1).copied().unwrap_or(lines.len());
    Some(lines[heads[mine]..end].join("\n"))
}

impl Board {
    /// The look for one edited file: none where the edit changed no declaration, where nothing else says its name, or where
    /// its server is not there.
    pub(super) async fn broke(
        self: Arc<Self>,
        path: PathBuf,
        unified: String,
        r: Readable,
    ) -> Option<Broke> {
        let within = self.look_ms.load(std::sync::atomic::Ordering::SeqCst);
        let until = tokio::time::Instant::now() + Duration::from_millis(within);
        let (at, mut out, all) =
            tokio::time::timeout_at(until, self.broke_where(&path, &unified, &r))
                .await
                .ok()??;
        let last = all.len().min(LOOKED);
        for (n, p) in all.into_iter().take(LOOKED).enumerate() {
            match tokio::time::timeout_at(until, self.errors_there(&at, &p, &r)).await {
                Ok(Some(found)) => {
                    out.looked += 1;
                    out.files.extend(found);
                }
                Ok(None) => out.more += 1,
                // What was found stays found; the rest is said to be unread.
                Err(_) => {
                    out.more += last - n;
                    break;
                }
            }
        }
        (out.looked > 0).then_some(out)
    }

    /// The errors of one file that says a changed name: none where the server could not be asked or did not answer for it as it
    /// is, and an empty answer where it has none.
    async fn errors_there(
        self: &Arc<Self>,
        at: &super::mirror::Asked,
        p: &Path,
        r: &Readable,
    ) -> Option<Option<(PathBuf, usize, String)>> {
        let theirs = at.view.theirs(p).await?;
        let bound = self.request_timeout();
        let asked = at.live.client.diagnostics(&theirs, bound);
        let mut d = self
            .call_within(&at.live, "textDocument/diagnostic", bound, asked)
            .await
            .ok()?;
        self.parted(&at.live, &at.view, &theirs, &mut d).await;
        if d.freshness == theseus_lsp::Freshness::Stale {
            return None;
        }
        let Some(e) = d.errors().next().cloned() else {
            return Some(None);
        };
        let text = r.lines(p).await.unwrap_or_default();
        let code = e.code_text().map(|c| format!(" [{c}]")).unwrap_or_default();
        let line = format!(
            "{}{code} {}",
            super::tools::place(p, &e.range, &text),
            e.message
        );
        Some(Some((p.to_path_buf(), d.errors().count(), line)))
    }

    /// Which names the edit changed, and the files that say one, the likeliest to break first.
    async fn broke_where(
        self: &Arc<Self>,
        path: &Path,
        unified: &str,
        r: &Readable,
    ) -> Option<(super::mirror::Asked, Broke, Vec<PathBuf>)> {
        let entry = self.serves(path).ok()?.entry;
        // The edit's own report connects, or decides not to: a look never does.
        let live = loop {
            match self.up_for(&entry) {
                Some(l) => break l,
                None => tokio::time::sleep(Duration::from_millis(250)).await,
            }
        };
        if !live.is_ready() {
            let _ = live.client.wait_ready(LATE_WITHIN).await;
        }
        let at = self.asked(path).await.ok()?;
        let lines = r.lines(path).await?;
        let syms = self.symbols_beside(&at, path).await?;
        let names = names(unified, &lines, &syms);
        if names.is_empty() {
            return None;
        }
        let root = at.view.root(&at.live).to_path_buf();
        let (exts, reader, say) = (entry.extensions.clone(), r.clone(), names.clone());
        let (hits, cut) = tokio::task::spawn_blocking(move || {
            let mut by: BTreeMap<PathBuf, usize> = BTreeMap::new();
            let mut cut = false;
            for n in &say {
                let (found, whole, _) = refs_group::lexical(&root, &exts, &reader, n);
                let files: std::collections::BTreeSet<PathBuf> = (found.into_iter())
                    .map(|(p, _, _)| p)
                    .filter(|p| p.extension().is_none_or(|e| e != "md"))
                    .collect();
                cut |= !whole;
                for p in files {
                    *by.entry(p).or_default() += 1;
                }
            }
            (by, cut)
        })
        .await
        .ok()?;
        let all = holders(hits, path);
        let out = Broke {
            names,
            more: all.len().saturating_sub(LOOKED),
            cut,
            ..Broke::default()
        };
        Some((at, out, all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_lsp::types::SymbolKind;

    fn sym(name: &str, kind: u8, chain: &[(&str, u8)], start: usize, end: usize) -> Sym {
        Sym {
            name: name.into(),
            kind: SymbolKind(kind),
            chain: chain
                .iter()
                .map(|(n, k)| (n.to_string(), SymbolKind(*k)))
                .collect(),
            start,
            end,
            at: start,
            col: 0,
            from: 0,
            to: None,
        }
    }

    const FUNCTION: u8 = 12;
    const METHOD: u8 = 6;
    const TRAIT: u8 = 11;
    const STRUCT: u8 = 23;
    const FIELD: u8 = 8;

    fn lines(t: &str) -> Vec<String> {
        t.lines().map(String::from).collect()
    }

    /// A trait's new function is its implementers' business, a signature its callers', a field its type's; a body is
    /// nobody's but its own, and what a function or a tests module declares is seen by none.
    #[test]
    fn a_declaration_is_followed_and_a_body_is_not() {
        let text = lines("trait Tide {\n    fn high(&self) -> u32;\n    fn low(&self) -> u32;\n}\npub fn count(n: u32) -> u32 {\n    n + 1\n}\nstruct Buoy {\n    colour: String,\n}\n");
        let syms = [
            sym("Tide", TRAIT, &[], 0, 3),
            sym("high", METHOD, &[("Tide", TRAIT)], 1, 1),
            sym("low", METHOD, &[("Tide", TRAIT)], 2, 2),
            sym("count", FUNCTION, &[], 4, 6),
            sym("Buoy", STRUCT, &[], 7, 9),
            sym("colour", FIELD, &[("Buoy", STRUCT)], 8, 8),
        ];
        let is = |diff: &str, want: &[&str]| assert_eq!(names(diff, &text, &syms), want, "{diff}");
        is(
            "@@ -1,3 +1,4 @@\n trait Tide {\n     fn high(&self) -> u32;\n+    fn low(&self) -> u32;\n }\n",
            &["Tide", "low"],
        );
        is(
            "@@ -5,3 +5,3 @@\n-pub fn count() -> u32 {\n+pub fn count(n: u32) -> u32 {\n     n + 1\n }\n",
            &["count"],
        );
        is(
            "@@ -5,3 +5,3 @@\n pub fn count(n: u32) -> u32 {\n-    n\n+    n + 1\n }\n",
            &[],
        );
        is(
            "@@ -8,2 +8,3 @@\n struct Buoy {\n+    colour: String,\n }\n",
            &["Buoy"],
        );
        is(
            "@@ -5,3 +5,3 @@\n-/// Counts them.\n-#[inline]\n pub fn count(n: u32) -> u32 {\n     n + 1\n }\n",
            &[],
        );
        // What is gone is followed by its old name.
        is(
            "@@ -5,3 +5,3 @@\n-pub fn tally(n: u32) -> u32 {\n+pub fn count(n: u32) -> u32 {\n     n + 1\n }\n",
            &["count", "tally"],
        );
        let hidden = [sym("helper", FUNCTION, &[("tests", 2)], 4, 6)];
        assert!(names("@@ -5,1 +5,1 @@\n-x\n+pub fn helper() {\n", &text, &hidden).is_empty());
    }

    #[test]
    fn the_report_names_the_files_and_claims_no_more_than_was_looked_at() {
        let mut b = Broke {
            names: vec!["Tide".into()],
            looked: 3,
            more: 4,
            cut: false,
            files: vec![],
        };
        assert_eq!(
            b.lines(),
            ["This edit changed `Tide`: no error found in 3 other files that name it by the language server (4 more not looked at: build to know)"]
        );
        b.files = vec![(
            "/w/a.rs".into(),
            2,
            "/w/a.rs:4:1 [E0046] missing: `low`".into(),
        )];
        b.more = 0;
        assert_eq!(
            b.lines(),
            [
                "This edit changed `Tide`, and 1 of 3 other files that name it has errors now:",
                "  /w/a.rs:4:1 [E0046] missing: `low` (the first of 2 there)"
            ]
        );
        assert_eq!(b.errors(), 2);
    }

    #[test]
    fn a_patchs_diff_is_read_file_by_file() {
        let one = "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n-x\n+y\n";
        let two = "--- a/src/b.rs\n+++ b/src/b.rs\n@@ -1 +1 @@\n-p\n+q\n";
        let meta = serde_json::json!({"diff": {"unified": format!("{one}{two}")}});
        let of = |p: &str| diff_of(&meta, Path::new(p));
        assert_eq!(of("/w/src/b.rs").as_deref(), Some(two.trim_end()));
        assert_eq!(of("/w/src/a.rs").as_deref(), Some(one.trim_end()));
        assert_eq!(of("/w/src/c.rs"), None);
        assert_eq!(diff_of(&serde_json::json!({}), Path::new("/w/a.rs")), None);
    }

    #[test]
    fn a_declared_name_is_read_from_its_line() {
        for (line, want) in [
            ("pub(crate) async fn count_all(n: u32) {", Some("count_all")),
            ("    pub struct Buoy<T> {", Some("Buoy")),
            ("class Tide(Base):", Some("Tide")),
            ("export function tides() {", Some("tides")),
            ("let fn_count = 3;", None),
            ("n + 1", None),
        ] {
            assert_eq!(declared(line), want, "{line}");
        }
    }
}

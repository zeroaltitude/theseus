//! Where a symbol is, from its name alone (issue 162). Theseus's own builds asked "where is it, who uses it" of
//! `fs_grep`, several names at once and over the whole tree, because a code tool wanted the file and the line first,
//! which is what was being asked. Here the name is enough:
//!
//! 1. **The checkout's own text says which files hold the word** ([`scan`]: its code files, as git sees them, under the
//!    session's read rule).
//! 2. **The server's outline of those files says which of them define it** (`documentSymbol`, which needs no analysis of
//!    the project: 5 to 50 ms a file, on a server just started too): the likeliest [`ASKED`] of them, those with a line that
//!    declares the word first. An answer that did not look at all of them says so.
//!
//! Never `workspace/symbol`: on a server that has answered nothing yet it reads the whole project, and it got no answer in
//! 90 s when a build asked it for one name.
//!
//! A name may be a path: `Ledger::total` by its type, `ledger::total` by its file or folder. One that several symbols have
//! is answered with all of them, but for a field, a variant or a variable beside a function or a type ([`MEMBERS`]), which
//! are only counted.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use theseus_tools::paths::canonical_best_effort;
use theseus_tools::{Access, Plan, Resource, ToolCtx};

use super::readable::Readable;
use super::symbol::{self, Found, Sym};
use super::tools::{plan_read, At, By};
use super::{lock, Asked, Board};

/// The most names one call looks for.
pub(super) const MAX_NAMES: usize = 8;
/// The most files asked for their outline for one name.
const ASKED: usize = 40;
/// The most files the walk looks at, and the time it takes: a home folder is no project.
const FILES: usize = 200_000;
const WITHIN: Duration = Duration::from_secs(10);
/// The threads that look through them.
const THREADS: usize = 8;
/// The most places listed for a name that several symbols have.
const LISTED: usize = 20;

/// The words that declare what follows them, in the languages the servers read. They order the files to ask and decide
/// nothing: what a file defines is its server's to say.
const DECLARE: &[&str] = &[
    "fn",
    "struct",
    "enum",
    "trait",
    "union",
    "type",
    "const",
    "static",
    "mod",
    "macro_rules!",
    "def",
    "class",
    "function",
    "interface",
    "namespace",
    "func",
    "var",
];

/// The kinds that are parts of another symbol: left out, and counted, where a name is a function's, a type's or a
/// module's too.
const MEMBERS: &[&str] = &["field", "property", "enum member", "variable"];

/// How a file's best line has the word: declared there, after another word, or anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Declared,
    AfterWord,
    Used,
}

/// A file that holds a name.
#[derive(Debug, Clone)]
struct Hit {
    path: PathBuf,
    rank: Rank,
    lines: usize,
}

/// A symbol found: its file, and it as the file's server outlines it.
#[derive(Debug, Clone)]
pub(super) struct Def {
    pub path: PathBuf,
    pub sym: Sym,
    /// The word a question about it is put on: its name; for an impl block, whose name in an outline is its whole head, the
    /// type or trait that was asked for.
    pub word: String,
    /// The file's lines as they were when it was outlined, read under the session's rule.
    pub lines: Arc<Vec<String>>,
    /// The server that said so, and the root it serves.
    pub server: String,
    pub root: PathBuf,
}

impl Def {
    pub fn name(&self) -> String {
        symbol::path_of(&self.sym, symbol::sep_for(&self.path))
    }

    /// Which of its name's matches on its line is the name defined there, where the line has it more than once.
    pub fn occurrence(&self) -> Option<u32> {
        let row = self.lines.get(self.sym.at)?;
        theseus_lsp::position::occurrence_at(row, &self.word, self.sym.col)
    }

    /// `function Ledger::total — /w/ledger.rs:9`.
    pub fn said(&self) -> String {
        format!(
            "{} {} — {}:{}",
            self.sym.kind.name(),
            self.name(),
            self.path.display(),
            self.sym.at + 1
        )
    }
}

/// What was found of one name.
#[derive(Debug, Default)]
pub(super) struct Named {
    pub name: String,
    pub defs: Vec<Def>,
    /// The fields, variants and variables of that name, where `defs` are functions or types ([`MEMBERS`]).
    pub members: usize,
    /// The lines and the files that hold its word.
    pub lines: usize,
    pub files: usize,
    /// How many of those files were asked what they define.
    pub asked: usize,
    /// The walk stopped at a bound before it had looked at every file.
    pub cut: bool,
    /// The files that textually declare it, the likeliest first ([`super::unoutlined`]).
    pub declared: Vec<PathBuf>,
}

impl Named {
    /// `name`, as a walk that found `hits` begins to know it.
    fn of(name: &str, hits: &[Hit], cut: bool) -> Self {
        Self {
            name: name.to_string(),
            lines: hits.iter().map(|h| h.lines).sum(),
            files: hits.len(),
            cut,
            declared: hits
                .iter()
                .filter(|h| h.rank == Rank::Declared)
                .map(|h| h.path.clone())
                .collect(),
            ..Default::default()
        }
    }

    /// What an answer says of what it left out: nothing when every file that holds the name was asked.
    pub fn left(&self) -> Option<String> {
        use crate::narrative::count;
        let mut out = Vec::new();
        if self.members > 0 {
            let n = count(
                self.members as u64,
                "field, variant or variable",
                "fields, variants or variables",
            );
            out.push(format!("{n} of that name not shown"));
        }
        if self.asked < self.files {
            out.push(format!(
                "{} of the {} files that hold the name were looked in, the likeliest first: there may be others; path \
                 narrows it",
                self.asked, self.files
            ));
        }
        if self.cut {
            out.push("the search stopped before it had looked at every file: there may be others; path narrows it".into());
        }
        (!out.is_empty()).then(|| format!("[`{}`: {}]", self.name, out.join("; ")))
    }
}

/// What a search came to.
pub(super) struct Hunt {
    pub root: PathBuf,
    pub names: Vec<Named>,
    /// Where the answers came from, as an answer about one file says it (`mirror`).
    pub from: Vec<String>,
    /// Why a server that serves some of the files did not answer.
    pub failed: Option<String>,
}

/// A name's segments, split at `::`, else at `.`.
fn segments(name: &str) -> Vec<&str> {
    match name.contains("::") {
        true => name.split("::"),
        false => name.split("."),
    }
    .map(str::trim)
    .filter(|s| !s.is_empty())
    .collect()
}

/// The part of `path` a name's leading segment may stand for: its folders, and its file's name without the extension; a
/// crate's folder with its dashes as `_`.
fn stands_for(path: &Path, segment: &str) -> bool {
    matches!(segment, "crate" | "self" | "super")
        || path.with_extension("").components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|c| c == segment || c.replace('-', "_") == segment)
        })
}

/// `syms`' symbols that `name` names: by the whole name path, else with the leading segments that `path` stands for left
/// out (`ledger::total` in `ledger.rs`).
/// With `part`, those whose name has it as a part, whatever its case.
fn defined<'a>(syms: &'a [Sym], path: &Path, name: &str, part: bool) -> Vec<&'a Sym> {
    if part {
        let want = name.to_lowercase();
        return syms
            .iter()
            .filter(|s| s.name.to_lowercase().contains(&want))
            .collect();
    }
    let segs = segments(name);
    for from in 0..segs.len() {
        if from > 0 && !stands_for(path, segs[from - 1]) {
            break;
        }
        match symbol::find(syms, &segs[from..].join("::"), None, None) {
            Found::One(s) => return vec![s],
            Found::Many(m) => return m,
            Found::None => {}
        }
    }
    Vec::new()
}

/// Whether `c` may be in a word.
fn wordy(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// How `line` has `word` whole (or, with `part`, inside a word), at its best; none when it does not.
fn rank_of(line: &str, word: &str, part: bool) -> Option<Rank> {
    // A part of a name is looked for whatever its case.
    let low = part.then(|| line.to_lowercase());
    let line = low.as_deref().unwrap_or(line);
    line.match_indices(word)
        .filter(|(i, _)| {
            part || !line[..*i].chars().next_back().is_some_and(wordy)
                && !line[i + word.len()..].chars().next().is_some_and(wordy)
        })
        .map(|(i, _)| {
            let before = line[..i].trim_end_matches(wordy);
            let last = before.split_whitespace().next_back().unwrap_or("");
            match before.ends_with(char::is_whitespace) {
                true if DECLARE.contains(&last) => Rank::Declared,
                true if !last.is_empty() && last.chars().all(wordy) => Rank::AfterWord,
                _ => Rank::Used,
            }
        })
        .min()
}

/// Whether `line` declares `word`, as its words alone tell it: a comment's line declares nothing.
pub(super) fn declares(line: &str, word: &str) -> bool {
    let t = line.trim_start();
    !["//", "/*", "* ", "# "].iter().any(|c| t.starts_with(c))
        && rank_of(line, word, false) == Some(Rank::Declared)
}

/// What a walk looks for, and what ends it early: its bounds, or its call's end.
struct Look {
    root: PathBuf,
    reader: Readable,
    /// The extensions of the servers that are configured, beside the code files known.
    exts: Vec<String>,
    names: Vec<String>,
    /// The names are parts of names.
    part: bool,
    /// The most files looked at ([`FILES`]).
    most: usize,
    over: Arc<AtomicBool>,
}

/// Sets its flag when it is dropped: the walk of a call that was cancelled ends with it.
struct Over(Arc<AtomicBool>);

impl Drop for Over {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// The code files that hold each name of `look`, best first, and whether a bound cut the walk. Only files the session may
/// read are read. Blocking.
fn scan(look: &Look) -> (Vec<Vec<Hit>>, bool) {
    // A part of a name is looked for whatever its case.
    let names: Vec<String> = match look.part {
        true => look.names.iter().map(|n| n.to_lowercase()).collect(),
        false => look.names.clone(),
    };
    let want: Vec<Vec<&str>> = names.iter().map(|n| segments(n)).collect();
    let found: Mutex<Vec<Vec<Hit>>> = Mutex::new(vec![Vec::new(); want.len()]);
    let (seen, cut, start) = (AtomicUsize::new(0), AtomicBool::new(false), Instant::now());
    let walk = ignore::WalkBuilder::new(&look.root)
        .hidden(true)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .ignore(true)
        .parents(true)
        .require_git(false)
        .threads(THREADS)
        .filter_entry(|e| e.file_name() != ".git")
        .build_parallel();
    walk.run(|| {
        Box::new(|e| {
            use ignore::WalkState::{Continue, Quit};
            if seen.fetch_add(1, Ordering::Relaxed) >= look.most || start.elapsed() > WITHIN {
                cut.store(true, Ordering::Relaxed);
                return Quit;
            }
            if look.over.load(Ordering::Relaxed) {
                return Quit;
            }
            let Ok(e) = e else { return Continue };
            let p = e.path();
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
            let code = super::coding::code_file(p) || look.exts.iter().any(|x| x == ext);
            if !code || !e.file_type().is_some_and(|t| t.is_file()) {
                return Continue;
            }
            let Some(text) = look.reader.text(p) else {
                return Continue;
            };
            for (n, segs) in want.iter().enumerate() {
                let Some((word, outer)) = segs.split_last() else {
                    continue;
                };
                // A name path's file holds each of its segments, or its path stands for them.
                if (!look.part && !text.contains(word))
                    || !outer.iter().all(|o| text.contains(o) || stands_for(p, o))
                {
                    continue;
                }
                let ranks: Vec<Rank> = text
                    .lines()
                    .filter_map(|l| rank_of(l, word, look.part))
                    .collect();
                if let Some(rank) = ranks.iter().min() {
                    lock(&found)[n].push(Hit {
                        path: p.to_path_buf(),
                        rank: *rank,
                        lines: ranks.len(),
                    });
                }
            }
            Continue
        })
    });
    let mut found = found.into_inner().unwrap_or_default();
    for hits in &mut found {
        hits.sort_by(|a, b| (a.rank, &a.path).cmp(&(b.rank, &b.path)));
    }
    (found, cut.into_inner())
}

/// A file to ask: which name it holds, and the file.
type ToAsk = (usize, PathBuf);

/// The project a file is in: its checkout, or its folder.
pub(super) fn project_of(file: &Path) -> PathBuf {
    let p = canonical_best_effort(file);
    theseus_tools::worktree::checkout_of(&p)
        .unwrap_or_else(|| p.parent().map_or_else(|| p.clone(), Path::to_path_buf))
}

/// Where a call that names no file looks: `path` (a folder), else the checkout the session works in, or the project a server
/// is configured for that holds it.
pub(super) fn place(board: &Board, ctx: &ToolCtx, path: Option<&str>) -> Result<PathBuf, String> {
    if let Some(p) = path {
        return Ok(canonical_best_effort(&ctx.resolve(p)));
    }
    let cwd = canonical_best_effort(&ctx.cwd);
    let served = || {
        let roots = board
            .servers
            .iter()
            .map(|s| canonical_best_effort(&s.entry.root));
        roots
            .filter(|r| cwd.starts_with(r))
            .max_by_key(|r| r.components().count())
    };
    theseus_tools::worktree::checkout_of(&cwd)
        .or_else(served)
        .ok_or_else(|| {
            format!(
                "invalid input: {} is in no git checkout, so there is no project to look in: give path, a file or a folder \
                 of it",
                cwd.display()
            )
        })
}

/// Whether `path`, as a call gives it, is a folder to look in.
pub(super) fn folder(ctx: &ToolCtx, path: Option<&str>) -> bool {
    path.is_none_or(|p| ctx.resolve(p).is_dir())
}

/// The plan of a call that finds `what` by name: a read of the place it looks in, or of the one file it gives.
pub(super) fn plan(
    board: &Board,
    ctx: &ToolCtx,
    path: Option<&str>,
    what: String,
) -> Result<Plan, String> {
    if let Some(p) = path.filter(|_| !folder(ctx, path)) {
        let path = ctx.resolve(p);
        let summary = format!("{what} in {}", path.display());
        return plan_read(board, path, summary);
    }
    let root = place(board, ctx, path)?;
    Ok(Plan {
        summary: format!("{what} under {}", root.display()),
        resources: vec![Resource {
            path: root,
            access: Access::Read,
        }],
        ..Default::default()
    })
}

impl Board {
    /// Each of `names` under `root` (a folder or one file): the symbols that have it, or, with `part`, that have it in their
    /// names.
    pub(super) async fn hunt(
        self: &Arc<Self>,
        ctx: &ToolCtx,
        root: PathBuf,
        names: &[String],
        part: bool,
    ) -> Result<Hunt, String> {
        let over = Arc::new(AtomicBool::new(false));
        let _ends = Over(over.clone());
        let look = Look {
            root: root.clone(),
            reader: self.readable(ctx),
            exts: self
                .servers
                .iter()
                .flat_map(|s| s.entry.extensions.clone())
                .collect(),
            names: names.to_vec(),
            part,
            most: FILES,
            over,
        };
        let me = self.clone();
        let (hits, cut) = tokio::task::spawn_blocking(move || {
            // A checkout of a served repository is one the session may read results in once it is known (`readable`).
            me.serving(&look.root);
            scan(&look)
        })
        .await
        .map_err(|e| format!("the text search failed: {e}"))?;
        let named = |(n, h): (&String, &Vec<Hit>)| Named::of(n, h, cut);
        let mut hunt = Hunt {
            root,
            names: names.iter().zip(&hits).map(named).collect(),
            from: Vec::new(),
            failed: None,
        };
        // By server and checkout, one after another: one server's gate is held at a time, so that two calls never wait for
        // each other's.
        let mut by: BTreeMap<(String, Option<PathBuf>), Vec<ToAsk>> = BTreeMap::new();
        for (n, hits) in hits.iter().enumerate() {
            for h in hits.iter().take(ASKED) {
                if let Ok(s) = self.serves(&h.path) {
                    let of = (s.entry.name.clone(), s.mirror);
                    by.entry(of).or_default().push((n, h.path.clone()));
                }
            }
        }
        let reader = self.readable(ctx);
        for files in by.into_values() {
            self.outlined(&files, part, &reader, &mut hunt).await;
        }
        for n in &mut hunt.names {
            // A type's own declaration, and not the impl blocks that hold its name, in whatever file each is.
            let last = segments(&n.name)
                .last()
                .map(|s| s.to_string())
                .unwrap_or_default();
            if !part && n.defs.iter().any(|d| d.sym.name == last) {
                n.defs.retain(|d| d.sym.name == last);
            }
            let member = |d: &Def| MEMBERS.contains(&d.sym.kind.name());
            if !part && n.defs.iter().any(|d| !member(d)) {
                let all = n.defs.len();
                n.defs.retain(|d| !member(d));
                n.members = all - n.defs.len();
            }
            n.defs
                .sort_by(|a, b| (&a.path, a.sym.start).cmp(&(&b.path, b.sym.start)));
        }
        Ok(hunt)
    }

    /// `files`, all of one server's and one checkout: each asked for its outline, and what it defines of its name put in
    /// `hunt`.
    async fn outlined(
        self: &Arc<Self>,
        files: &[ToAsk],
        part: bool,
        reader: &Readable,
        hunt: &mut Hunt,
    ) {
        let mut first: Option<Asked> = None;
        let mut outlines: HashMap<&Path, (Arc<Vec<String>>, Vec<Sym>)> = HashMap::new();
        for (n, path) in files {
            let asked = match &first {
                Some(a) => a,
                // The first file it can be asked about says how the others are asked.
                None => match self.asked(path).await {
                    Ok(a) => first.insert(a),
                    Err(e) => {
                        hunt.failed.get_or_insert(e);
                        continue;
                    }
                },
            };
            if !outlines.contains_key(path.as_path()) {
                let Some(lines) = reader.lines(path).await else {
                    continue;
                };
                let syms = match asked.view.theirs(path).await {
                    Some(p) => self.outline_of(&asked.live, &p).await.ok(),
                    None => None,
                };
                let Some(syms) = syms else {
                    hunt.failed.get_or_insert_with(|| {
                        format!(
                            "{} gave no outline of {}",
                            asked.live.server(),
                            path.display()
                        )
                    });
                    continue;
                };
                outlines.insert(path, (Arc::new(lines), syms));
            }
            let (lines, syms) = &outlines[path.as_path()];
            let named = &mut hunt.names[*n];
            named.asked += 1;
            let last = segments(&named.name).last().map(|s| s.to_string());
            for s in defined(syms, path, &named.name, part) {
                let word = last.clone().filter(|_| !part);
                named.defs.push(Def {
                    path: path.clone(),
                    sym: s.clone(),
                    word: word.unwrap_or_else(|| s.name.clone()),
                    lines: lines.clone(),
                    server: asked.live.server().to_string(),
                    root: asked.live.root().to_path_buf(),
                });
            }
        }
        if let Some(a) = first {
            // What it was asked for, or that its file changed under the answer.
            let said = a.answer(String::new()).await.unwrap_or_else(|e| e);
            let said = said.trim().to_string();
            if !said.is_empty() && !hunt.from.contains(&said) {
                hunt.from.push(said);
            }
        }
    }

    /// Where the symbol `by` names is: as it says when it gives the line, else found by its name, in the file it gives or
    /// wherever it is. One that several symbols have is refused with all of them.
    pub(super) async fn located(self: &Arc<Self>, ctx: &ToolCtx, by: &By) -> Result<At, String> {
        let at = |path: String, line: u32, symbol: String| At {
            path,
            line,
            symbol,
            occurrence: by.occurrence,
            include_declaration: by.include_declaration,
            found: None,
            lines: None,
        };
        let path = by.path.as_deref();
        if let (Some(p), Some(line)) = (path, by.line) {
            return Ok(at(p.to_string(), line, by.symbol.clone()));
        }
        let one = |d: &Def| {
            let line = u32::try_from(d.sym.at + 1).unwrap_or(u32::MAX);
            at(d.path.display().to_string(), line, d.word.clone())
        };
        let head = |n: &Named, a: &At| {
            let mut said = format!("`{}` is at {}:{}", by.symbol, a.path, a.line);
            if let Some(left) = n.left() {
                said.push_str(&format!("\n{left}"));
            }
            said
        };
        let hunt = self
            .hunt(
                ctx,
                place(self, ctx, path)?,
                std::slice::from_ref(&by.symbol),
                false,
            )
            .await?;
        let named = &hunt.names[0];
        match &named.defs[..] {
            [d] => {
                let a = one(d);
                Ok(At {
                    occurrence: by.occurrence.or(d.occurrence()),
                    found: Some(head(named, &a)),
                    lines: Some(d.lines.clone()),
                    ..a
                })
            }
            [] => Err(hunt.none(named)),
            _ => Err(several(named)),
        }
    }
}

/// The list of the symbols a name has, and how to name one of them.
pub(super) fn several(n: &Named) -> String {
    let mut out = vec![format!(
        "`{}` names {} symbols; name one by its path (Ledger::total), or with its file:",
        n.name,
        n.defs.len()
    )];
    out.extend(
        n.defs
            .iter()
            .take(LISTED)
            .map(|d| format!("  {}", d.said())),
    );
    if n.defs.len() > LISTED {
        out.push(format!("  … {} more", n.defs.len() - LISTED));
    }
    out.extend(n.left());
    out.join("\n")
}

impl Hunt {
    /// What is said of a name with no symbol: where its word is, and why no server answered, when none did.
    pub fn none(&self, n: &Named) -> String {
        use crate::narrative::count;
        let root = self.root.display();
        let bound = match n.cut {
            true => " (the search stopped before it had looked at every file: give path, a folder of the project)",
            false => "",
        };
        if n.files == 0 {
            return format!(
                "no code file under {root} holds the word `{}`{bound}",
                n.name
            );
        }
        let held = format!(
            "{} in {} hold it",
            count(n.lines as u64, "line", "lines"),
            count(n.files as u64, "file", "files")
        );
        let looked = match n.asked < n.files {
            true => format!(
                ", and {} of those files were asked what they define",
                n.asked
            ),
            false => String::new(),
        };
        let why = match &self.failed {
            Some(why) => format!(" ({why})"),
            None => String::new(),
        };
        format!(
            "no symbol `{}` was found under {root}{why}; {held}{looked}{bound}: fs_grep shows them",
            n.name
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_whether_it_declares_the_word_or_only_has_it() {
        for (line, want) in [
            ("pub fn total(&self) -> u64 {", Some(Rank::Declared)),
            ("def total(self):", Some(Rank::Declared)),
            ("    let total = 1;", Some(Rank::AfterWord)),
            ("    total: u64,", Some(Rank::Used)),
            ("self.total() + fn_total()", Some(Rank::Used)),
            ("x.total(); fn total() {}", Some(Rank::Declared)),
            ("subtotal + totals", None),
        ] {
            assert_eq!(rank_of(line, "total", false), want, "{line}");
        }
        for line in [
            "fn subtotal()",
            "struct SubTotals",
            "/* ℝ */ struct SubTotals",
        ] {
            assert_eq!(rank_of(line, "total", true), Some(Rank::Declared));
        }
        // An upper case letter that has no lower case.
        assert_eq!(rank_of("# f: ℝ → ℝ", "total", true), None);
    }

    #[test]
    fn a_leading_segment_may_be_a_file_or_a_folder() {
        let p = Path::new("/w/crates/big-ship/src/ledger.rs");
        for s in ["ledger", "big_ship", "crate", "src"] {
            assert!(stands_for(p, s), "{s}");
        }
        for s in ["ledge", "Ledger", "rs"] {
            assert!(!stands_for(p, s), "{s}");
        }
        assert_eq!(segments("a::B::c"), ["a", "B", "c"]);
        assert_eq!(segments("B.c"), ["B", "c"]);
    }

    /// A walk that stops at its bound says so, in the answer about a name it did find too.
    #[test]
    fn a_walk_that_stopped_at_its_bound_says_so() {
        let d = tempfile::tempdir().unwrap();
        for f in ["a.rs", "b.rs", "c.rs"] {
            std::fs::write(d.path().join(f), "fn total() {}\n").unwrap();
        }
        let board = Board::new(&crate::Config::example().lsp, vec![]);
        let look = |most| Look {
            root: d.path().canonicalize().unwrap(),
            reader: board.readable(&ToolCtx::for_tests(d.path())),
            exts: vec![],
            names: vec!["total".into()],
            part: false,
            most,
            over: Arc::default(),
        };
        let (all, cut) = scan(&look(100));
        assert!(!cut && all[0].len() == 3, "{all:?}");
        let (some, cut) = scan(&look(1));
        assert!(cut && some[0].len() < 3, "{some:?}");
        let mut named = Named::of("total", &some[0], cut);
        named.asked = named.files;
        assert!(named.left().unwrap().contains("there may be others"));
    }
}

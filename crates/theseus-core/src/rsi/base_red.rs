//! A red that is main's, not the branch's (issue 80).
//!
//! The owner's 2026-12-03 and 2026-11-27 builds ended on tests that fail on plain main: a test main had
//! gained that day, and eighteen that already existed. The fixer was right to refuse (it never edits a test it
//! did not write) and wrong to end the build there, because nothing in the loop told "this branch broke it"
//! from "main was already red". This is that telling.
//!
//! **When a gate is red in its suite and in nothing else**, and the suite's log reads whole
//! ([`rerun::failed_in_suite`]), and the second look ([`rerun::second_look`]) did not clear it, the failed
//! tests are run alone on the UNMODIFIED BASE ([`look`]): a detached tree of the commit the branch was cut from
//! (the main the join's merge was made on), in the L1 view by the code a second look runs (`tree::rerun_tests_named`),
//! with the item's build folder. That is not the gate's own test environment: the gate's suite runs under
//! `routine_test` (its own `HOME`, `TMPDIR`, `XDG_*`, git and socket settings) and the base run does not, so a
//! failure whose words carry the environment (a temporary path, a home) reads differently on the two and is left
//! counted against the branch (a lost rescue); and a base can fail for a cause the gate never had, which is the
//! direction that could match a branch's words falsely. A failed test is a **base
//! red** when ALL of this holds, and anything less leaves it counted against the branch, as before:
//!
//! - the base run ended as a failed suite ends (nextest's exit 100) and its log reads whole (one summary, no
//!   timeout, signal or leak, every `FAIL` line counted), so a base that did not build, or a run that was cut or
//!   killed, proves nothing;
//! - the test fails on the base **in the same words**: exactly one panic line in its standard error, and its place
//!   and whole message equal on both runs, with only a random temporary directory name, a port and a hash left
//!   out ([`signature`]). A test that fails on the base for one reason and on the branch for another is not a
//!   base red: the branch's own cause must not hide behind main's. What a test prints is data, not a verdict: a
//!   test that fails without panicking and writes a whole panic block of its choosing to its standard error signs as
//!   it chose, which no reading of the text can refuse, so this is one comparison of several, never the proof alone;
//! - the test **is one the branch's change cannot reach** ([`reach::apart`]): a test the change can reach is
//!   never run on the base and never a base red, since a change to the code a test is built from could add a
//!   second cause under the same words. A gate whose failures are all reached makes no base run at all.
//!
//! A branch whose every failure is a base red ([`Split::green_over_known`]) is green over a known base red, as
//! the human gate already is for a known flake; a branch with any other failure is red as before, and its red
//! names the base reds beside, so a fixer does not take them for the branch's.
//!
//! **The join's gate** is the final judge, so one more thing is held there: a gate that stopped at the suite
//! never ran what follows it (`deny`, the own-copy check of the gate), so a merge that changes a manifest, a
//! lock, `deny.toml`, `.cargo` or `scripts/gate.sh` is NOT let through on a base red ([`unreached_inputs`]):
//! those are the inputs of the checks that did not run. It is held, naming them, until the base red is
//! repaired.
//!
//! **It only reads and runs**: this module edits nothing. A base red is filed as an item of its own
//! (`backlog::base_red`), an open problem a builder works on its own branch with the whole tree, and closed by the
//! next night once a green gate runs the test (issue 96).

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};

use super::reach;
use super::rerun::{self, Failed};
use super::tree::{self, GateRun, Place, Tree};

/// What the unmodified base said of a red gate's failed tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    /// The commit the failed tests were run on: the branch's base.
    pub base: String,
    /// The failures that fail on the base in the same words.
    pub reds: Vec<Failed>,
    /// The failures that are not: the change reaches them, or they pass on the base, fail there in other words, or
    /// are not on it.
    pub own: Vec<Failed>,
    /// The first path the change brings that a gate stopped at the suite never ran the checks of, if any.
    pub unreached: Option<String>,
}

impl Split {
    /// Every failure is main's: the branch is green over a known base red.
    pub fn green_over_known(&self) -> bool {
        !self.reds.is_empty() && self.own.is_empty()
    }

    /// The names of the base reds, in order.
    pub fn names(&self) -> Vec<String> {
        self.reds.iter().map(Failed::name).collect()
    }

    /// The `self.base.red` rows of these base reds: one a test, for the item the branch is of, at `point` (`gate`
    /// for a build's, `join` for the merge's).
    pub fn rows(
        &self,
        item: &str,
        branch: &str,
        point: &str,
    ) -> Vec<crate::fact::rsi_base_red::BaseRed> {
        let short = &self.base[..self.base.len().min(12)];
        self.reds
            .iter()
            .map(|r| {
                crate::fact::rsi_base_red::BaseRed(
                    crate::fact::rsi_fix::Moved::new(
                        item,
                        format!(
                            "{} fails the same way on the unmodified base {short}",
                            r.name()
                        ),
                    )
                    .with("branch", branch)
                    .with("base", self.base.clone())
                    .with("binary", r.binary.clone())
                    .with("test", r.test.clone())
                    .with("point", point)
                    .why("outside the name-based reach check of the change, and failing the same way on the unmodified base: main's red, not this branch's cause"),
                )
            })
            .collect()
    }

    /// What a gate's tail says of the base reds, first.
    pub fn said(&self) -> String {
        let n = self.reds.len();
        let short = &self.base[..self.base.len().min(12)];
        let each = self.names().join(", ");
        if self.green_over_known() {
            format!(
                "gate: the suite failed only on {n} test{} that fail{} the same way on the unmodified base {short}, so \
                 the branch is green over a known base red: {each}",
                if n == 1 { "" } else { "s" },
                if n == 1 { "s" } else { "" },
            )
        } else {
            format!(
                "gate: {n} of the failed test{} fail{} the same way on the unmodified base {short} (base red, not \
                 this branch's cause{}): {each}",
                if n == 1 { "" } else { "s" },
                if n == 1 { "s" } else { "" },
                if self.own.is_empty() { "" } else { "; the others count" },
            )
        }
    }
}

/// The paths of a merge that are inputs of the checks a gate that stopped at the suite never ran: the
/// manifests and locks `deny` reads, its own config, cargo's, and the gate itself (its own-copy check).
pub fn unreached_inputs(changed: &[String]) -> Option<String> {
    changed
        .iter()
        .find(|p| {
            let name = p.rsplit('/').next().unwrap_or(p);
            matches!(name, "Cargo.toml" | "Cargo.lock" | "deny.toml" | "gate.sh")
                || p.starts_with(".cargo/")
                || p.contains("/.cargo/")
        })
        .cloned()
}

/// Whether a line ends one test's block of output: the next test's status line, or the summary.
fn status(line: &str) -> bool {
    let w = line.split_whitespace().next().unwrap_or_default();
    matches!(
        w,
        "PASS"
            | "FAIL"
            | "SLOW"
            | "TRY"
            | "RETRY"
            | "Summary"
            | "Starting"
            | "Cancelling"
            | "TIMEOUT"
            | "LEAK"
    ) || w.starts_with("SIG")
}

/// Whether `run` is a volatile identifier: a hash or an id, which has digits and letters both (a plain number of any
/// length, a word, and a path that is the same every run are all kept as they are).
fn volatile(run: &str) -> bool {
    run.len() >= 8
        && run.bytes().any(|c| c.is_ascii_digit())
        && run.bytes().any(|c| c.is_ascii_alphabetic())
}

/// The directory names a temporary directory is given: `tempfile`'s own and this repo's test scratch.
fn scratch_name(name: &str) -> bool {
    name.starts_with(".tmp") || name.starts_with("theseus-test-")
}

/// `text` with what changes from one run to the next left out, and only that: the random name of a temporary
/// directory under `/tmp`, a loopback port, a hash or id. A number, a path or a word that is the same every run is
/// kept, so two causes with different values or different files are never the same words.
fn normalise(text: &str) -> String {
    let (b, mut out, mut i) = (text.as_bytes(), String::new(), 0);
    let stop = |c: u8| matches!(c, b'/' | b' ' | b'"' | b'\'' | b'\n' | b')' | b',');
    while i < b.len() {
        let rest = &text[i..];
        if rest.starts_with("/tmp/") {
            out.push_str("/tmp/");
            i += 5;
            let start = i;
            while i < b.len() && !stop(b[i]) {
                i += 1;
            }
            match scratch_name(&text[start..i]) {
                true => out.push('*'),
                false => out.push_str(&text[start..i]),
            }
        } else if rest.starts_with("127.0.0.1:") {
            out.push_str("127.0.0.1:*");
            i += 10;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        } else if b[i].is_ascii_hexdigit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_hexdigit() {
                i += 1;
            }
            match volatile(&text[start..i]) {
                true => out.push('#'),
                false => out.push_str(&text[start..i]),
            }
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// The most message lines a signature keeps; a longer one has no signature, never a cut one.
const MESSAGE_LINES: usize = 200;

/// A line a block's framing is made of, which a test's own output could print to move the framing.
fn framing(line: &str) -> bool {
    let t = line.trim();
    t == "stderr ───" || t == "stdout ───" || status(t) || t.starts_with("note: run with")
}

/// nextest's own section markers, exactly as it prints them: two spaces in, nothing after. Every line of a test's own
/// output is printed four spaces in, so a marker the test printed never reads as one of these, whatever it pads.
const OUT_MARKER: &str = "  stdout ───";
const ERR_MARKER: &str = "  stderr ───";

/// A line that belongs inside a failed test's block and nowhere else: a section marker, a panic line, the hint. Without
/// retries, nextest prints none of them while no block is open, so one seen there was moved out of its block by a
/// status line the test printed (or is a retry's block, which [`signatures`] treats the same way, failing closed).
fn stray(line: &str) -> bool {
    let t = line.trim();
    t == "stderr ───"
        || t == "stdout ───"
        || t.contains(" panicked at ")
        || t.starts_with("note: run with")
}

/// A failed test's own words: where its panic was and what it said, with what changes between runs left out.
/// None unless the block is whole and unambiguous: exactly one `stdout ───` and one `stderr ───` marker, each as
/// nextest prints it ([`ERR_MARKER`]: a marker the test printed is indented as its output, and is refused), exactly one
/// `thread '...' panicked at` line in the standard error, a message that holds no line of the runner's own framing
/// (a status word, a marker, the `note: run with` hint), ended by that hint (a message that contains the hint, ends
/// without it or holds it twice is refused), and not too long. A test that exited, was cut, printed anything shaped
/// like the framing, or has a second panic proves nothing: nothing is then the same. A block cut short by a status
/// line the test printed is refused by [`signatures`], which sees the real framing outside every block.
/// What a test prints is data, not a verdict: this is one comparison among several, never the proof alone.
pub fn signature(block: &[&str]) -> Option<String> {
    let count = |m: &str| block.iter().filter(|l| l.trim() == m).count();
    if count("stdout ───") != 1 || count("stderr ───") != 1 {
        return None;
    }
    let real = |m: &str| block.iter().any(|l| l.trim_end() == m);
    if !real(OUT_MARKER) || !real(ERR_MARKER) {
        return None;
    }
    let from = block.iter().position(|l| l.trim_end() == ERR_MARKER)?;
    let err = &block[from + 1..];
    let mut panics = err
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains(" panicked at "));
    let (at, line) = panics.next()?;
    if panics.next().is_some() || !line.trim_start().starts_with("thread '") {
        return None;
    }
    let (_, location) = line.split_once(" panicked at ")?;
    let rest = &err[at + 1..];
    let hints = rest
        .iter()
        .filter(|l| l.trim().starts_with("note: run with"))
        .count();
    let end = rest
        .iter()
        .position(|l| l.trim().starts_with("note: run with"))?;
    if hints != 1
        || rest[end + 1..]
            .iter()
            .any(|l| !l.trim().is_empty() && !l.trim().chars().all(|c| c == '-' || c == '─'))
    {
        return None;
    }
    let message: Vec<&str> = rest[..end].iter().map(|l| l.trim()).collect();
    if message.len() > MESSAGE_LINES || message.iter().any(|l| framing(l)) {
        return None;
    }
    Some(normalise(&format!(
        "{}\n{}",
        location.trim().trim_end_matches(':'),
        message.join("\n").trim()
    )))
}

/// The open block of a test, signed and kept (the first block of a test is its own).
fn close(open: &mut Option<(Failed, Vec<&str>)>, out: &mut BTreeMap<Failed, Option<String>>) {
    if let Some((f, block)) = open.take() {
        out.entry(f).or_insert_with(|| signature(&block));
    }
}

/// The signature of each failed test in a nextest log: the block of output printed under its first `FAIL`
/// line (the summary repeats the line without one).
///
/// A test can print a status line (`PASS …`, `FAIL [ … ]`) and so end its own block early, with words it chose above
/// the cut and its real panic below it. Real nextest prints no marker, panic line or hint while no block is open, so
/// one seen there ([`stray`]) means the last test's block was cut by its own output: that test has no signature. The
/// fail-closed costs: a log whose blocks nextest repeats after the summary signs nothing, and a retry's block (`TRY n
/// FAIL`, under a profile that retries; the gate's does not) reads as stray and takes the signature of the test
/// before it. Never the other way: a status line a test printed must not hide the real framing.
pub fn signatures(log: &str) -> BTreeMap<Failed, Option<String>> {
    let run = rerun::last_run(log);
    let mut out: BTreeMap<Failed, Option<String>> = BTreeMap::new();
    let mut open: Option<(Failed, Vec<&str>)> = None;
    // The test whose block was the last to close (or whose status line was the last seen): what a stray line is
    // charged to.
    let mut last: Option<Failed> = None;
    for line in run.lines() {
        let t = line.trim();
        if t.starts_with("FAIL [") {
            if let Some((f, _)) = &open {
                last = Some(f.clone());
            }
            close(&mut open, &mut out);
            let mut words = t.split_whitespace().rev();
            if let (Some(test), Some(binary)) = (words.next(), words.next()) {
                let f = Failed {
                    binary: binary.to_string(),
                    test: test.to_string(),
                };
                if !out.contains_key(&f) {
                    open = Some((f, Vec::new()));
                } else {
                    last = Some(f);
                }
            }
        } else if status(t) {
            if let Some((f, _)) = &open {
                last = Some(f.clone());
            }
            close(&mut open, &mut out);
        } else if let Some((_, block)) = open.as_mut() {
            block.push(line);
        } else if stray(line) {
            if let Some(f) = &last {
                out.insert(f.clone(), None);
            }
        }
    }
    close(&mut open, &mut out);
    out
}

/// A run's failures when its log reads whole: none for a run that passed, `None` for a log that cannot be
/// read (it did not build, it was cut, it timed out).
pub fn whole_failures(log: &str) -> Option<Vec<Failed>> {
    let run = rerun::last_run(log);
    // Stricter than the run alone (issue 112): on the base, a timeout, a signal or a failed leak proves nothing about
    // the words a test fails in, so a log with one is not read.
    let unproven = |l: &str| {
        let w = l.split_whitespace().next().unwrap_or_default();
        rerun::failure_word(w) && w != "FAIL"
    };
    if run.lines().any(|l| unproven(l.trim())) {
        return None;
    }
    let counts = run
        .lines()
        .rev()
        .find_map(|l| rerun::summary(l.trim_start()))?;
    if counts.2 == 0 {
        let clean = !run.lines().any(|l| rerun::odd(l.trim()))
            && run
                .lines()
                .filter(|l| l.trim_start().starts_with("Summary ["))
                .count()
                == 1;
        return clean.then(Vec::new);
    }
    rerun::suite_failures(log)
}

/// Tell `failed` (the branch's failures, read from `branch_log`) from main's, given the base run's log: a
/// failure is a base red when it is one of `tried` (the failures the change cannot reach, the only ones run on the
/// base) and the base's log shows it failing too, in the same words. None when the base's log cannot be read whole.
pub fn split(
    base: &str,
    failed: &[Failed],
    tried: &[Failed],
    branch_log: &str,
    base_log: &str,
) -> Option<Split> {
    let on_base = whole_failures(base_log)?;
    let (mine, theirs) = (signatures(branch_log), signatures(base_log));
    let (mut reds, mut own) = (Vec::new(), Vec::new());
    for f in failed {
        let same = tried.contains(f)
            && on_base.contains(f)
            && matches!((mine.get(f), theirs.get(f)), (Some(Some(a)), Some(Some(b))) if a == b);
        match same {
            true => reds.push(f.clone()),
            false => own.push(f.clone()),
        }
    }
    Some(Split {
        base: base.to_string(),
        reds,
        own,
        unreached: None,
    })
}

/// The unmodified base's tree: a detached tree of the base commit, beside the item's own trees and never under
/// them (a directory there is a slot in use), sharing the item's build folder so the base is built by the same
/// toolchain, cache and view. Removed when this goes.
struct BaseTree {
    place: Place,
    tree: Tree,
}

impl Place {
    /// Where an unmodified base's tree is made (`base_red`): beside the trees.
    fn bases(&self) -> PathBuf {
        self.root().join("base")
    }
}

impl BaseTree {
    fn make(p: &Place, of: &Tree, base: &str) -> Result<Self> {
        let root = p.bases();
        std::fs::create_dir_all(&root)?;
        let dir = std::fs::canonicalize(&root)?.join(&of.slug);
        let d = dir.to_string_lossy().to_string();
        let _one = tree::repo_lock();
        if dir.exists() {
            // A tree an earlier call left (a crash between its make and its drop).
            let _ = p.git(&p.repo, &["worktree", "remove", "--force", &d]);
            tree::remove_all(&dir)?;
        }
        let _ = p.git(&p.repo, &["worktree", "prune"]);
        p.git_ok(&p.repo, &["worktree", "add", "-q", "--detach", &d, base])
            .context("making the unmodified base's tree")?;
        Ok(Self {
            place: p.clone(),
            tree: Tree {
                slug: format!("{}-base", of.slug),
                branch: of.branch.clone(),
                dir,
                target: of.target.clone(),
            },
        })
    }
}

impl Drop for BaseTree {
    fn drop(&mut self) {
        let _one = tree::repo_lock();
        let d = self.tree.dir.to_string_lossy().to_string();
        let _ = self
            .place
            .git(&self.place.repo, &["worktree", "remove", "--force", &d]);
        let _ = tree::remove_all(&self.tree.dir);
        let _ = self.place.git(&self.place.repo, &["worktree", "prune"]);
    }
}

/// Run a red gate's failed tests on the unmodified base, in the L1 view, and tell the branch's from main's.
/// `base` is the commit a join's merge was made on; a build passes none, and its base is the merge base with
/// `origin/main`. None when nothing here can be said: the gate was not red in its suite alone, its log does
/// not read whole, the base could not be made or run, its log does not read whole, or none of the failures
/// fails there in the same words.
pub async fn look(p: &Place, tree: &Tree, run: &GateRun, base: Option<&str>) -> Option<Split> {
    let failed = rerun::failed_in_suite(run)?;
    let branch_log = std::fs::read_to_string(&run.log).ok()?;
    let (pc, tc, fc, bc) = (
        p.clone(),
        tree.clone(),
        failed.clone(),
        base.map(str::to_string),
    );
    let (base, apart, unreached) = tokio::task::spawn_blocking(move || -> Option<_> {
        let base = match bc.as_deref() {
            Some(b) => b.to_string(),
            None => pc
                .git_ok(&tc.dir, &["merge-base", "origin/main", "HEAD"])
                .ok()?
                .trim()
                .to_string(),
        };
        // Read against the base commit already chosen, never against a ref that may move meanwhile.
        let changed = reach::changed_from(&pc, &tc, &base).ok()?;
        let graph = reach::read(&tc.dir).ok()?;
        let apart: Vec<Failed> = fc
            .iter()
            .filter(|f| reach::apart(&graph, &changed, &f.binary, &f.test, &tc.dir))
            .cloned()
            .collect();
        Some((base, apart, unreached_inputs(&changed)))
    })
    .await
    .ok()??;
    // A test the change can reach is never a base red and never run there: a gate whose failures are all reached
    // makes no base run at all.
    if apart.is_empty() {
        return None;
    }
    tracing::info!(branch = %tree.branch, tests = apart.len(),
        "self: the suite's failures run once on the unmodified base, in the L1 view");
    let (pc, tc, b) = (p.clone(), tree.clone(), base.clone());
    let made = tokio::task::spawn_blocking(move || BaseTree::make(&pc, &tc, &b))
        .await
        .ok()?
        .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "self: the unmodified base's tree was not made"))
        .ok()?;
    let ran = tree::rerun_tests_named(p, &made.tree, &rerun::filter(&apart), "base").await;
    drop(made);
    let (status, log) = ran
        .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "self: the base run did not run"))
        .ok()?;
    // The runner must have ended as it does when tests fail (nextest's exit 100): a cut or killed run proves nothing.
    if status != Some(100) {
        return None;
    }
    let text = std::fs::read_to_string(&log).ok()?;
    let mut found = split(&base, &failed, &apart, &branch_log, &text)?;
    found.unreached = unreached;
    (!found.reds.is_empty()).then_some(found)
}

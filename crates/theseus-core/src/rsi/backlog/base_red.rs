//! A base red as an item of its own (issue 80).
//!
//! A self gate whose failed tests fail the same way on the unmodified base writes one `self.base.red` row a test
//! (`rsi::base_red`). The nightly read turns each row into an observation here, keyed by the test (so the same
//! base red on two nights, or in two branches' gates, is one cause and one item, folded as any cause is), and the
//! item that results is worked as any is: a builder on a branch of its own, the gate, the review, the join.
//!
//! **What changes for that one item, and nothing else**: the test the item names is in scope for editing. The
//! loop's fixer never edits a test to dodge its own red, and never carries a test edit for a failure it did not
//! cause (a builder's own edits are held by the keel guard and the reviews, as before); here the failure is the item's cause and the edit is the item's work. The fixer's `tests` bound
//! (`join::fix::bounds::tests`) lets that one test's own lines change (setup, a path, a command) and holds
//! everything else it held: no other test of any file, no assertion changed or removed anywhere, no `#[ignore]`,
//! and the keel guard on the fix's commit alone, which is the owner's and unchanged. The scope is read from the
//! item's own evidence ([`scope_of`]), written by the night that filed it, so a model's words or a branch's files
//! can never widen it.

use sha2::{Digest, Sha256};
use theseus_protocol::tasks::TaskEvidence;

use super::read::{Candidate, Obs};
use crate::ledger::LedgerRow;
use crate::rsi::rerun::plain;
use crate::store::Store;

/// The prefix of a base red's cause key.
pub const KEY: &str = "base_red:";

/// The title's prefix; the test follows, as `<binary> <test>`.
const TITLE: &str = "Base red: ";

/// The cause key of a test: the prefix and a digest of its binary and name, so no word of a test's name can be
/// read as a keel class (`keel::class_of` reads words) and the key is the same wherever the test is seen.
pub fn cause_of(binary: &str, test: &str) -> String {
    let d = Sha256::digest(format!("{binary}\n{test}").as_bytes());
    format!("{KEY}{}", hex::encode(&d[..6]))
}

/// What a `self.base.red` row shows: the cause of that test.
pub fn of_row(mut o: Obs, row: &LedgerRow) -> Option<Obs> {
    let d = &row.data;
    let (binary, test) = (d["binary"].as_str()?, d["test"].as_str()?);
    if !plain(binary) || !plain(test) {
        return None;
    }
    o.key = cause_of(binary, test);
    o.title = format!("{TITLE}{binary} {test}");
    o.note = format!(
        "{binary} {test}: {}",
        d["what"]
            .as_str()
            .unwrap_or("fails the same way on the unmodified base")
    );
    o.work = 2;
    Some(o)
}

/// The item's brief: the test, why it is the item's to repair, and what stays as it is.
pub fn objective_of(c: &Candidate, item: &str) -> String {
    let test = c.title.strip_prefix(TITLE).unwrap_or(&c.title);
    format!(
        "Repair main's red test `{test}`: it fails the same way on plain main (the unmodified base), in the same \
         sandbox view every self build runs in, so it fails every self build that does not touch it, and the loop \
         could not recover from it alone. Seen {} times; the evidence is on this task.\n\n\
         **This test is in scope for editing, and nothing else of a test is.** Find why it fails there (a \
         directory or a tool the sandbox view does not hold, an old git, this host, a race) and repair the cause: \
         in the test's own setup if the test is what assumes it, or in the code if the code is. Never weaken, \
         remove or skip it, and never change an assertion; the keel guard and the gate hold the rest. Run it as \
         the self build's view runs it, then call self.propose_change {{ item: \"{item}\", issue: <the issue>, \
         why: <one sentence> }}.",
        c.seen()
    )
}

/// The producer of the night's evidence: what the backlog writes into an item it files, and what no model's call
/// writes under its own name (`task.close` records the calling session as `by`).
const NIGHT: &str = "self-backlog";

/// The tests (`<binary>`, `<test>`) an item has in scope: the one base red its own evidence names. The item must be
/// the backlog's own filing (a mined item), and the evidence the night's own (`by`), each digest agreeing with its
/// title; more than one distinct test is no scope at all, so nothing a writer adds can grant a second.
pub fn scope_of(store: &Store, item: &str) -> Vec<(String, String)> {
    match crate::task_graph::get(store, item) {
        Ok(Some(t)) if t.origin.session == "self:backlog" && t.origin.self_started => {
            scope_from(&t.evidence)
        }
        _ => Vec::new(),
    }
}

/// [`scope_of`], from an item's evidence.
pub fn scope_from(evidence: &[TaskEvidence]) -> Vec<(String, String)> {
    let mut named: Vec<(String, String)> = evidence
        .iter()
        .filter(|e| e.by == NIGHT)
        .filter_map(|e| {
            let cause = e.identity.strip_prefix("cause:")?;
            let title = e.note.as_deref()?.strip_prefix(TITLE)?;
            let (binary, test) = title.split_once(' ')?;
            (cause == cause_of(binary, test)).then(|| (binary.to_string(), test.to_string()))
        })
        .collect();
    named.sort();
    named.dedup();
    match named.len() {
        1 => named,
        _ => Vec::new(),
    }
}

/// Whether `path` (repo-relative) is the source file of the unit test `test` of `binary`, by its whole ancestry: a
/// library's own test (`binary` is the package, no `::` target), in `crates/<package>/src/`, where the file is the
/// test's own module (`a/b/tests_c.rs`, `a/b/tests_c/mod.rs` for `a::b::tests_c::t`; `a/b/tests.rs` for
/// `a::b::tests::t`). An inline module is never resolved (a file can hold several, and this reads no module
/// declarations), and neither is an integration test binary, a `#[path]` module or a layout this does not know:
/// they are no file, and nothing is granted that is not certain.
pub fn file_of(path: &str, binary: &str, test: &str) -> bool {
    if binary.contains("::") || binary.is_empty() {
        return false;
    }
    let Some(rest) = path
        .strip_prefix("crates/")
        .and_then(|r| r.strip_prefix(binary))
        .and_then(|r| r.strip_prefix("/src/"))
        .and_then(|r| r.strip_suffix(".rs"))
    else {
        return false;
    };
    let mut file: Vec<&str> = rest.split('/').collect();
    if file.last() == Some(&"mod") {
        file.pop();
    }
    let mut module: Vec<&str> = test.split("::").collect();
    if module.pop().is_none() || module.is_empty() {
        return false;
    }
    file == module
}

/// Whether the test function `name`, in `path`, is one the scope names.
pub fn allows(scope: &[(String, String)], path: &str, name: &str) -> bool {
    scope
        .iter()
        .any(|(binary, test)| test.rsplit("::").next() == Some(name) && file_of(path, binary, test))
}

/// Whether `path` is the file of a test the scope names.
pub fn allows_file(scope: &[(String, String)], path: &str) -> bool {
    scope
        .iter()
        .any(|(binary, test)| file_of(path, binary, test))
}

//! A base red as an item of its own (issue 80).
//!
//! A self gate whose failed tests fail the same way on the unmodified base writes one `self.base.red` row a test
//! (`rsi::base_red`). The nightly read turns each row into an observation here, keyed by the test (so the same
//! base red on two nights, or in two branches' gates, is one cause and one item, folded as any cause is), and the
//! item that results is worked as any is: a builder on a branch of its own, the gate, the review, the join.
//!
//! **An open problem like any other** (issue 96): the item says which test is red on main, where it was seen
//! red, and how anyone would know it is fixed ([`objective_of`]). The builder and the fixer have the whole tree,
//! the test included; until issue 96 the fixer was held to that one test's own lines by a scope read from the
//! item's evidence, and that scope is gone with the rest of the fixer's file bounds. What holds a weakened test
//! now is what holds anyone's: the independent review and the keel at the join.
//!
//! **And it closes on its own** (issue 96, [`cleared`]): once a green self gate runs the test without recording it
//! as a base red, the next night closes the item, done, remembering nothing, so the cause files again if the
//! test goes red again.

use sha2::{Digest, Sha256};

use super::read::{Candidate, Obs};
use crate::ledger::LedgerRow;
use crate::rsi::rerun::plain;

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

/// The item's brief, an open problem (issue 96): what is wrong, the evidence, and how anyone would know it is
/// done.
pub fn objective_of(c: &Candidate, item: &str) -> String {
    let test = c.title.strip_prefix(TITLE).unwrap_or(&c.title);
    format!(
        "The problem: main's test `{test}` fails in the loop's own gate, the same way on plain main (the unmodified \
         base) as on the branches that do not touch it, so every self build carries it as a known red. Seen {} \
         times; the evidence is on this task, with the gate's words.\n\n\
         It is fixed when the test passes in the loop's gate for the right reason: what it checks is true where the \
         loop runs it (on this machine, as the daemon's user, under the light mask every shell command of the \
         daemon's has), and what it guards is still guarded. The cause may be in the test, in the code it tests, \
         in the gate's scripts or in how the loop runs it; you have the whole tree, and you decide. A cause that \
         only the owner can change (the machine, a setting of his, a keel file), say so in your why. Then call \
         self.propose_change {{ item: \"{item}\", issue: <the issue>, why: <one sentence> }}.",
        c.seen()
    )
}

/// A green self gate, as the ledger tells it: when it ended, its branch and head, and the base reds
/// it recorded (the causes of the tests that failed there the same way as on its base).
struct Green {
    at_ms: u64,
    branch: String,
    head: String,
    reds: Vec<String>,
}

/// The open base-red items whose test has passed since they were last seen (issue 96), each with the
/// words it closes with: a green self gate ended after the item's last sighting, and that gate
/// recorded no base red for the item's test. A green gate ran the whole suite, so a test it did not
/// record as a base red passed in it, or was cleared by a second look, or is gone. `rows` are the
/// ledger's `self.branch.built` and `self.base.red` rows, oldest first (`join::rows_of`); `open` is
/// each open item's id, its cause and when it was last seen. A gate's base reds are its own branch's
/// `self.base.red` rows at the gate (`point: gate`) since that branch's last built row.
pub fn cleared(rows: &[LedgerRow], open: &[(String, String, u64)]) -> Vec<(String, String)> {
    let mut pending: std::collections::HashMap<String, Vec<String>> = Default::default();
    let mut greens: Vec<Green> = Vec::new();
    for r in rows {
        let d = &r.data;
        let branch = d["branch"].as_str().unwrap_or_default().to_string();
        if r.is_kind("self.base.red") && d["point"] == "gate" {
            if let (Some(b), Some(t)) = (d["binary"].as_str(), d["test"].as_str()) {
                pending.entry(branch).or_default().push(cause_of(b, t));
            }
        } else if r.is_kind("self.branch.built") {
            let reds = pending.remove(&branch).unwrap_or_default();
            if d["gate"] == "green" {
                let head = d["head"].as_str().unwrap_or_default();
                greens.push(Green {
                    at_ms: r.at_unix_ms,
                    branch,
                    head: head[..head.len().min(12)].to_string(),
                    reds,
                });
            }
        }
    }
    open.iter()
        .filter(|(_, cause, _)| cause.starts_with(KEY))
        .filter_map(|(item, cause, last_ms)| {
            let g = greens
                .iter()
                .find(|g| g.at_ms > *last_ms && !g.reds.contains(cause))?;
            Some((
                item.clone(),
                format!(
                    "cleared: its test was not red in the green gate of {} at {}, after it was last seen",
                    g.branch, g.head
                ),
            ))
        })
        .collect()
}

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
//! **And it closes on its own** (issue 96, [`cleared`]): once a join's gate runs main's whole suite on its merge
//! without recording the test as a base red, the next night closes the item, done, remembering nothing, so the
//! cause files again if the test goes red again.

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
         base) as on branches that leave it untouched, so every self build carries it as a known red. Seen {} \
         times; the evidence is on this task, with the gate's words.\n\n\
         It is fixed when the test passes in the loop's gate for the right reason: what it checks is true where the \
         loop runs it (on this machine, as the daemon's user, under the light mask every shell command of the \
         daemon's has), and what it guards is still guarded. The cause may be in the test, in the code it tests, \
         in the gate's scripts or in how the loop runs it; you have the whole tree, a keel file included, and you decide. A cause \
         that only the owner can change (the machine, a setting of his), say so in your why. Then call \
         self.propose_change {{ item: \"{item}\", issue: <the issue>, why: <one sentence> }}.",
        c.seen()
    )
}

/// A join, as its row tells it: when, its branch and merge, whether its gate ran the whole suite, and the base reds
/// its gate recorded (the causes of the tests that failed there the same way as on its base).
struct Joined {
    at_ms: u64,
    branch: String,
    merge: String,
    whole: bool,
    reds: Vec<String>,
}

/// The open base-red items whose test has passed on main since they were last seen (issue 96), each with the words
/// it closes with: a join ended after the item's last sighting, main's gate on its merge ran the whole suite
/// (`numbers.suite: full`, which no filtered or withheld run writes), and the join recorded no base red for the
/// item's test (`numbers.base_red`). A whole suite that passed but for its recorded base reds ran the test and saw it
/// pass, or saw it pass on a second look, or the merge took it away; and the merge is main's from then on, reviewed,
/// gated and joined. A branch's own gate is never this evidence: a change that no review has read, or that never
/// joins, says nothing of main. `rows` are the ledger's `self.joined` rows, oldest first (`join::rows_of`); `open` is
/// each open item's id, its cause and when it was last seen.
pub fn cleared(rows: &[LedgerRow], open: &[(String, String, u64)]) -> Vec<(String, String)> {
    let joins: Vec<Joined> = rows
        .iter()
        .filter(|r| r.is_kind("self.joined"))
        .map(|r| {
            let n = &r.data["numbers"];
            let merge = r.data["merge"].as_str().unwrap_or_default();
            Joined {
                at_ms: r.at_unix_ms,
                branch: r.data["branch"].as_str().unwrap_or_default().to_string(),
                merge: merge[..merge.len().min(12)].to_string(),
                whole: n["suite"] == "full",
                reds: n["base_red"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str()?.split_once(' '))
                    .map(|(binary, test)| cause_of(binary, test))
                    .collect(),
            }
        })
        .collect();
    open.iter()
        .filter(|(_, cause, _)| cause.starts_with(KEY))
        .filter_map(|(item, cause, last_ms)| {
            let j = joins
                .iter()
                .find(|j| j.whole && j.at_ms > *last_ms && !j.reds.contains(cause))?;
            Some((
                item.clone(),
                format!(
                    "cleared: its test was not red in main's whole suite at the join of {} as {}, after it was last \
                     seen",
                    j.branch, j.merge
                ),
            ))
        })
        .collect()
}

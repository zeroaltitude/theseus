//! A recorded flake as an item of its own (issue 112).
//!
//! A self gate whose suite's failures all passed when run again alone (`rsi::rerun`) is green over a recorded flake,
//! and its row names each such test: `numbers.reran` of the build's `self.branch.built` row and of the join's
//! `self.joined` row. The nightly read turns each name into an observation here, keyed by the test (so one flaky test
//! seen in two gates, or on two nights, is one cause and one item), and the item is worked as any is: a builder on a
//! branch of its own, the gate, the review, the card. The fix is the test's cause, not a longer timeout where a
//! deterministic one exists.

use sha2::{Digest, Sha256};

use super::read::{Candidate, Obs};
use crate::ledger::LedgerRow;
use crate::rsi::rerun::plain;

/// The prefix of a flaky test's cause key.
pub const KEY: &str = "flaky:";

/// The title's prefix; the test follows, as `<binary> <test>`.
const TITLE: &str = "Flaky test: ";

/// The kinds whose rows name the tests a gate passed only when it ran them again alone.
pub const KINDS: &[&str] = &["self.branch.built", "self.joined"];

/// The cause key of a test: the prefix and a digest of its binary and name, so no word of a test's name is read as
/// a keel class and the key is the same wherever the test is seen.
pub fn cause_of(binary: &str, test: &str) -> String {
    let d = Sha256::digest(format!("{binary}\n{test}").as_bytes());
    format!("{KEY}{}", hex::encode(&d[..6]))
}

/// What a gate's row shows: one observation for each test it passed only alone. `o` is the row's own observation
/// (its id, time and source), copied for each test.
pub fn of_row(o: &Obs, row: &LedgerRow) -> Vec<Obs> {
    let d = &row.data;
    let Some(reran) = d["numbers"]["reran"].as_array() else {
        return Vec::new();
    };
    let point = match row.kind.as_str() {
        "self.joined" => "the join's gate on its merge",
        _ => "a build's gate",
    };
    let branch = d["branch"].as_str().unwrap_or("?");
    (reran.iter())
        .filter_map(|n| n.as_str())
        .filter_map(|n| n.split_once(' '))
        .filter(|(b, t)| plain(b) && plain(t))
        .map(|(binary, test)| {
            let mut one = o.clone();
            one.key = cause_of(binary, test);
            one.title = format!("{TITLE}{binary} {test}");
            one.note = format!(
                "{binary} {test} failed in the suite of {point} (branch {branch}) and passed when run again alone"
            );
            one.work = 2;
            one
        })
        .collect()
}

/// The item's brief, an open problem (issue 96): what is wrong, the evidence, and how anyone would know it is done.
pub fn objective_of(c: &Candidate, item: &str) -> String {
    let test = c.title.strip_prefix(TITLE).unwrap_or(&c.title);
    format!(
        "The problem: the test `{test}` failed in the loop's own gate and passed when it was run again alone, so the \
         gate let it through as a recorded flake. Seen {} times; the evidence is on this task, with each gate's branch.\n\n\
         It is fixed when the test cannot fail for a reason that is not the code's: find what it races (a clock, a \
         socket, a port, the load of the tests beside it, a shared directory) and remove the race; a longer wait \
         is the fix only where no deterministic one exists, and then say why. You have the whole tree, and you \
         decide. Then call self.propose_change {{ item: \"{item}\", issue: <the issue>, why: <one sentence> }}.",
        c.seen()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(kind: &str, reran: serde_json::Value) -> LedgerRow {
        LedgerRow {
            at_unix_ms: 1,
            kind: kind.into(),
            session_id: None,
            turn_id: None,
            data: json!({"branch": "self/b", "numbers": {"reran": reran}}),
        }
    }

    fn obs() -> Obs {
        super::super::read::obs(
            "self.joined",
            1,
            &row("self.joined", serde_json::Value::Null),
        )
    }

    /// Each test a gate passed only alone is an observation of its own, keyed by the test wherever it is seen.
    #[test]
    fn each_test_passed_only_alone_is_one_cause() {
        let o = obs();
        let got = of_row(
            &o,
            &row(
                "self.joined",
                json!(["b job::tests::flaky", "theseusd::sched_cards a_card"]),
            ),
        );
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].key, cause_of("b", "job::tests::flaky"));
        assert_eq!(got[0].title, "Flaky test: b job::tests::flaky");
        assert!(got[0].note.contains("the join's gate"), "{}", got[0].note);
        let built = of_row(
            &o,
            &row("self.branch.built", json!(["b job::tests::flaky"])),
        );
        assert_eq!(built[0].key, got[0].key, "the same test is the same cause");
        assert!(
            built[0].note.contains("a build's gate"),
            "{}",
            built[0].note
        );
    }

    /// A row with no rerun, or a name outside the alphabet, gives nothing.
    #[test]
    fn a_row_with_no_flake_gives_nothing() {
        let o = obs();
        assert!(of_row(&o, &row("self.joined", serde_json::Value::Null)).is_empty());
        assert!(of_row(&o, &row("self.joined", json!(["b fl'aky"]))).is_empty());
    }
}

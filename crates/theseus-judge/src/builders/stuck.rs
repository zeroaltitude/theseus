//! `stuck.v1` (issue 174): is a turn that keeps failing getting anywhere? The state is what the turn was asked
//! and its last rounds, oldest first: what each did, and what it got back, as it was written. Nothing is picked
//! out of the text by its words: which of two failures is new is the question, and the judge's to answer.

use super::*;

/// The newest rounds the state shows.
pub const STUCK_ROUNDS: usize = 6;
/// What one round did, clipped.
const DID_CHARS: usize = 500;

/// One round of the turn: a model's calls and their results.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StuckRound {
    /// The calls: each tool, and what it was given.
    pub did: String,
    /// What the round's commands answered, or its other calls when it ran none.
    #[serde(default)]
    pub got: String,
}

/// `stuck.v1`'s input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StuckInput {
    /// What the turn was asked, or its task's brief.
    pub ask: String,
    /// The rounds since a check last passed, oldest first; the newest [`STUCK_ROUNDS`] are shown.
    #[serde(default)]
    pub rounds: Vec<StuckRound>,
}

pub fn stuck(i: &StuckInput, cap: u64, scrub: &dyn Scrub) -> Prepared {
    let c = Clipper::new(scrub);
    let mut b = StateBuilder::new("stuck", STUCK_VERSION, cap, scrub);
    b.text("ask", 9, share(cap, 14), Keep::Both, &i.ask);
    let shown = newest(&i.rounds, STUCK_ROUNDS);
    let each = 80 / STUCK_ROUNDS as u64;
    for (n, r) in shown.iter().enumerate() {
        let (did, got) = (
            format!("round_{}_did", n + 1),
            format!("round_{}_got", n + 1),
        );
        b.scalar(&did, c.clip(r.did.trim(), DID_CHARS))
            .cut_if(&did, c.cut());
        // The end of an output says what failed, and its start what ran.
        b.text(&got, 5, share(cap, each), Keep::Both, r.got.trim());
    }
    b.scalar("rounds_without_a_passing_check", i.rounds.len());
    Prepared {
        state: Arc::new(b.build()),
        dynamic: Dynamic::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::by_name;
    use crate::state::NoScrub;

    fn round(n: usize) -> StuckRound {
        StuckRound {
            did: format!("proc.run cargo test tide_{n}"),
            got: format!("[exit code 101]\ntest tide_{n} ... FAILED"),
        }
    }

    /// The newest rounds, oldest first, each with what it did and got; an older one is counted, not shown.
    #[test]
    fn the_state_shows_the_newest_rounds_as_they_were_written() {
        let p = by_name("stuck.v1").unwrap();
        let i = StuckInput {
            ask: "Mend the tide card.".into(),
            rounds: (1..=STUCK_ROUNDS + 1).map(round).collect(),
        };
        let prepared = prepare(&p, &Input::Stuck(i), &NoScrub).unwrap();
        let v = prepared.state.value();
        assert_eq!(v["ask"], "Mend the tide card.");
        assert_eq!(v["round_1_did"], "proc.run cargo test tide_2");
        assert!(v["round_6_got"]
            .as_str()
            .unwrap()
            .contains("tide_7 ... FAILED"));
        assert!(v.get("round_7_did").is_none());
        assert_eq!(v["rounds_without_a_passing_check"], STUCK_ROUNDS + 1);
        assert_eq!(p.ask(&prepared.dynamic).len(), 1);
    }
}

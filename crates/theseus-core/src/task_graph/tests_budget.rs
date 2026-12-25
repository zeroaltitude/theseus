//! What his words can name (`budget.rs`): a figure, and a bound on a new piece of work.

use super::*;

const D: Micros = 1_000_000;

#[test]
fn a_figure_is_read_in_dollars_and_in_words() {
    assert_eq!(figures("go to $18"), vec![18.0]);
    assert_eq!(figures("up to $1,000.50 at most"), vec![1000.5]);
    assert_eq!(figures("make it 18 dollars, or $20."), vec![20.0, 18.0]);
    assert_eq!(figures("18 USD is fine"), vec![18.0]);
    assert!(figures("go to double that budget").is_empty());
    assert!(figures("$ is fine, and $0 is nothing").is_empty());
}

/// KEY (issue 167): a sum is a bound on the work only where a word right beside it says so.
#[test]
fn a_price_he_talks_about_is_no_budget() {
    for his in [
        "dredge the harbour, for $40 at most",
        "you may spend $40 on it",
        "up to $40, please",
        "a budget of $40",
        "max 40 dollars",
        "$40 tops",
    ] {
        assert!(caps(his, 40 * D), "{his}");
    }
    for his in [
        "investigate the charge for $40",
        "which $40 charge matters most?",
        "for $5, not $40 at most",
        "check it twice",
        "up to $41",
        "at most $40, or $50",
    ] {
        assert!(!caps(his, 40 * D), "{his}");
    }
}

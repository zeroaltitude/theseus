//! What his words can name (`budget.rs`): a figure, or a factor of the
//! budget the task has now.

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

#[test]
fn a_factor_is_read_from_his_word() {
    assert_eq!(
        factors("I'm permitting you to go to double that budget"),
        vec![2.0]
    );
    assert_eq!(factors("Half of it is plenty"), vec![0.5]);
    assert_eq!(factors("triple it, or 4x"), vec![3.0, 4.0]);
    assert!(factors("keep it as it is").is_empty());
}

/// The incident's words name $18 for a $9 task; a figure he did not say, a
/// factor that does not work out, and a message that names nothing do not.
#[test]
fn his_words_name_the_figure_or_the_factor_that_works_out_to_it() {
    let his = "I'm permitting you to go to double that budget";
    assert!(names(his, 18 * D, 9 * D));
    assert!(!names(his, 40 * D, 9 * D), "double of 9 is not 40");
    assert!(!names(his, 18 * D, 5 * D), "double of 5 is not 18");
    assert!(names("make it $18", 18 * D, 9 * D));
    assert!(names("make it $18.00", 18 * D, 3 * D));
    assert!(!names("make it $18", 19 * D, 9 * D));
    assert!(names("half of that is plenty", 5 * D / 2, 5 * D));
    assert!(!names("go ahead and keep working", 18 * D, 9 * D));
    // A message that refuses anything is never a yes to the figure.
    assert!(!names("do not double it, go to $12", 18 * D, 9 * D));
    assert!(!names("no, don't go to $18", 18 * D, 9 * D));
    assert!(!names("stop at double that", 18 * D, 9 * D));
    // Curly apostrophes refuse too, and two figures, or a figure and a factor, name nothing.
    assert!(!names("Don\u{2019}t double it", 18 * D, 9 * D));
    assert!(!names(
        "the invoice is $100; set this to $18",
        18 * D,
        9 * D
    ));
    assert!(!names("double it, $18 is fine", 18 * D, 9 * D));
    assert!(!names("double it, or triple it", 18 * D, 9 * D));
    assert!(
        names("$18 and 18 dollars", 18 * D, 9 * D),
        "one figure said twice"
    );
}

/// A message that speaks of money, or asks, or supposes, gives nothing: a budget changes on a word that
/// changes one.
#[test]
fn money_in_a_sentence_is_not_a_grant() {
    assert!(grants("I'm permitting you to go to double that budget"));
    assert!(grants("set the budget to $18"));
    assert!(grants("Raise the budget to $18, thanks"));
    assert!(grants("set the budget to 18 dollars"));
    assert!(grants("I'm good with half of that budget, it is plenty"));
    assert!(grants("double the budget"));
    // Money, or a multiplier, with no budget in it: the card.
    assert!(!grants("The invoice is $100"));
    assert!(!grants("make it $18"));
    assert!(!grants("Please double-check the totals."));
    assert!(!grants("Make sure the summary includes the $100 invoice"));
    assert!(!grants("The vendor's invoice went up to $100"));
    assert!(!grants("Half the work is done"));
    assert!(!grants("Make it clear the invoice is $100"));
    assert!(!grants("Set the table for 18 dollars"));
    assert!(!grants("Go with the half version"));
    assert!(!grants("Make it twice as long"));
    assert!(!grants("Double the rate limit in the config"));
}

/// A question, a supposition, a past or reported act, an abbreviation, a "by": the card.
#[test]
fn a_hedged_or_reported_budget_is_not_a_grant() {
    assert!(!grants("Would double that budget help?"));
    assert!(!grants("would double that budget help"));
    assert!(!grants("if you double that budget, it ends"));
    assert!(!grants("that budget is $18 now"));
    assert!(!grants("You should have set the budget to $18"));
    assert!(!grants("I'd raise the budget to $18"));
    assert!(!grants("Maybe raise the budget to $18 next week"));
    assert!(!grants("The client wants us to set the budget to $18"));
    assert!(!grants("Raise the budget by half"));
    assert!(!grants("Raise the budget by $5"));
    assert!(!grants("Set the budget to $10k"));
    assert!(!grants("Halve the marketing budget in the spreadsheet"));
    assert!(!grants("The weekly budget is $50"));
}

/// A call run again after a crash between the kernel's change and its receipt reads his words against
/// the limit they were about; any other state reads them against the limit the task has.
#[test]
fn a_replayed_change_reads_his_words_against_the_figure_he_heard() {
    assert_eq!(read_against(18 * D, 18 * D, Some((9 * D, 18 * D))), 9 * D);
    assert!(names(
        "double that budget",
        18 * D,
        read_against(18 * D, 18 * D, Some((9 * D, 18 * D)))
    ));
    // Nothing begun, or the limit moved since, or another figure: the limit the task has.
    assert_eq!(read_against(9 * D, 18 * D, None), 9 * D);
    assert_eq!(read_against(12 * D, 18 * D, Some((9 * D, 18 * D))), 12 * D);
    assert_eq!(read_against(18 * D, 36 * D, Some((9 * D, 18 * D))), 18 * D);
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

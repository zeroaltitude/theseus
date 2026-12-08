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

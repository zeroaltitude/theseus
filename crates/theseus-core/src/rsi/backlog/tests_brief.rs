//! The rules a self build is told first (issue 6, condition 1): what they say, in plain words.

use super::brief::rules;

// The judge-wrong tests are wired here, in a tests file, and not in `backlog.rs`: a review that
// undoes every non-test change would otherwise take the `mod` line with the fix and run no test
// at all.
#[path = "tests_judge_wrong.rs"]
mod judge_wrong;

#[test]
fn the_rules_name_formatting_a_tests_file_and_where_to_run_tests() {
    let text = rules(3);
    for want in [
        "uses one of your 3 tries",
        "already formatted",
        "tests file of its own",
        "go with the change",
        "mod tests_<what>;",
        "weaker proof",
        "should assert what your change changes",
        "A change to test files alone has nothing to undo: the review reads it instead",
        "cargo clippy -p <crate> --all-targets -- -D warnings",
        "the gate fails on any warning",
        "from your tree with proc.run",
        "run on the machine, as the gate's do",
        "nobody has to answer for them",
        "starts no build while main itself is failing",
        // Issue 96: the whole tree, and what checks a change, said as facts.
        "You have the whole tree",
        "the gate's own scripts",
        "independent review on another model",
        "names every protected thing it touches",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    // Issue 96: no list of prohibitions, and no sandbox the builder is sent to.
    for gone in [
        "never in the file",
        "sandbox: true",
        "Never ",
        "Do not ",
        "do not ",
    ] {
        assert!(!text.contains(gone), "{gone}: {text}");
    }
    // The number is the setting's.
    assert!(rules(5).contains("one of your 5 tries"));
}

/// Written for a builder that is a model, but read by a person in the record: no internal
/// component's name stands in for Theseus.
#[test]
fn the_rules_name_no_internal_part() {
    let text = rules(3).to_lowercase();
    for word in ["kernel", "ledger", "pipeline", "rsi", "wal"] {
        assert!(!text.contains(word), "{word}: {text}");
    }
}

/// Issue 142: the builder is told the code tools by the names it calls them, beside grep and read.
#[test]
fn the_rules_name_the_code_tools_a_builder_calls() {
    let text = rules(3);
    for want in [
        "7. Your code tools take names, with no file or line to find first",
        "code_read with {symbols: [\"Sail::hoist\", \"parse\"]}",
        "who uses one, before you change it: lsp_references with {symbol: \"Sail::hoist\"}",
        "After an edit its result says what the language server found in that file",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
}

/// The tests are to be run as the gate runs them, each in a process of its own (issue 162): in four of nine builds a plain
/// `cargo test` failed or stood still on tests that pass in the gate, and each build went to find out whose they were.
#[test]
fn the_rules_name_the_gates_own_way_to_run_tests() {
    let text = rules(3);
    assert!(text.contains("`scripts/routine-test.sh -p <crate> -E 'test(<module>)'`"));
    assert!(!text.contains("`cargo test"));
}

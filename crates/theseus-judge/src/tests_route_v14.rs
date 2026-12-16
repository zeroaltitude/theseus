//! `route.v14` (the owner's decisions of 2026-12-02 15:43: an unsure answer "would bias towards a higher model,
//! so i'd have it gravitate to the mode-model, sonnet", and the hardest work moves up a model before it moves up in
//! effort, W22 to Fable). route.v14 is route.v13 with the `model` question's instructions and its `opus`, `fable` and
//! `parent` blocks rewritten; every other field, and the `haiku` and `sonnet` blocks, are route.v13's. The labelled
//! cases are the same cases (the file's VERSION 7 only declares route.v14).

use crate::pack::{by_name, Pack};
use crate::route_cases::{CaseSet, V10};

fn v13() -> std::sync::Arc<Pack> {
    crate::pack::retired("route.v13").expect("route.v13 is retired, its file kept")
}

fn v14() -> std::sync::Arc<Pack> {
    crate::pack::retired("route.v14").expect("route.v14 is retired, its file kept")
}

fn means<'a>(p: &'a Pack, option: &str) -> &'a str {
    let q = p.question("model").expect("`model`");
    let o = q.options.iter().find(|o| o.id == option);
    o.and_then(|o| o.means.as_deref())
        .unwrap_or_else(|| panic!("{} offers {option}", p.name()))
}

/// Everything but the `model` question's instructions and three of its blocks is route.v13's: the header, the
/// bars, the no-match, the options and their order, the `haiku` and `sonnet` blocks, the persona question, the
/// rollback rules.
#[test]
fn route_v14_is_route_v13_with_three_blocks_and_the_instructions_rewritten() {
    let (old, new) = (v13(), v14());
    assert_eq!((old.version, new.version), (13, 14));
    assert!(by_name("route.v13").is_none(), "route.v13 is retired");
    assert_eq!(
        (&old.jev_model, old.state_cap_tokens, old.sample),
        (&new.jev_model, new.state_cap_tokens, new.sample)
    );
    assert_eq!(
        (&old.builder, &old.baseline, &old.description),
        (&new.builder, &new.baseline, &new.description)
    );
    assert_eq!(old.rollback, new.rollback);
    let (om, nm) = (
        old.question("model").unwrap(),
        new.question("model").unwrap(),
    );
    assert_eq!(
        (&om.thresholds, &om.no_match, om.decides),
        (&nm.thresholds, &nm.no_match, nm.decides)
    );
    assert_eq!(old.question("persona"), new.question("persona"));
    let ids = |p: &Pack| -> Vec<String> {
        let q = p.question("model").unwrap();
        q.options.iter().map(|o| o.id.clone()).collect()
    };
    assert_eq!(ids(&new), ["haiku", "sonnet", "opus", "fable", "parent"]);
    assert_eq!(ids(&old), ids(&new));
    for same in ["haiku", "sonnet"] {
        assert_eq!(means(&old, same), means(&new, same), "{same}");
    }
    for changed in ["opus", "fable", "parent"] {
        assert_ne!(means(&old, changed), means(&new, changed), "{changed}");
    }
    assert_ne!(om.instructions, nm.instructions);
    // The instructions are route.v13's with one sentence and its rider added, nothing taken away.
    let added = nm.instructions.replace(
        " Among the hard work, a stronger model comes before more effort: work Opus could reach only at its \
         utmost effort is Fable's — deciding how a whole system or one of its core mechanisms should work when no \
         options are given, a novel problem whose many parts interact, a request for the hardest thinking, and a \
         hard problem Opus already tried and did not solve. Weighing options that are already named stays Opus's, \
         whatever system or mechanism they are for.",
        "",
    );
    assert_eq!(added, om.instructions, "only the one sentence is new");
}

/// Item 4's words, each where it belongs: the hardest work is Fable's before Opus runs at its utmost effort, and
/// Opus's block no longer claims the work Fable's names.
#[test]
fn route_v14_sends_the_hardest_work_to_fable_before_more_effort() {
    let p = v14();
    let instructions = &p.question("model").unwrap().instructions;
    assert!(instructions.contains("a stronger model comes before more effort"));
    assert!(instructions.contains("Weighing options that are already named stays Opus's"));
    let opus = means(&p, "opus");
    assert!(opus.contains("an attempt already failed on another model"));
    assert!(opus.contains("a design that weighs options already named"));
    assert!(opus.contains("fits a component whose job is already decided into a system"));
    assert!(opus.contains(
        "Not for deciding how a whole system or one of its core mechanisms should work when no options are given"
    ));
    assert!(opus.contains("nor for a hard problem Opus itself already tried and did not solve"));
    assert!(!opus.contains("fits one component into a system whose shape is settled"));
    let fable = means(&p, "fable");
    assert!(fable.contains("reach only at its utmost effort"));
    assert!(fable.contains("a stronger model is worth more than more effort"));
    assert!(fable.contains("still unsolved after Opus tried it"));
}

/// Item 3's words: `parent` says what the daemon runs for it (`routing::model::unsure_up` in the core), and that
/// light work which should stay on a cheaper model names that model.
#[test]
fn route_v14s_parent_says_an_unsure_answer_leans_up_to_sonnet() {
    let p = v14();
    let parent = means(&p, "parent");
    assert!(parent.contains("a session routing moved below Sonnet goes up to Sonnet"));
    assert!(parent.contains("an unsure answer leans up, never down"));
    assert!(parent.contains("that model is the answer, not this one"));
    assert!(parent.contains("this question's no-match, so an answer under the bar runs it"));
}

/// The cases (VERSION 7) declared route.v14 and read as they did for route.v13: the same cases, labels and `must`
/// list. VERSION 8 declared route.v15 (issue 101, part 2; VERSION 12 declares route.v20), read by route.v14 as it read VERSION 7, with the focus cases
/// added and nothing moved. W22 (the hardest design) is a `must` labelled Fable at max, W50 (unsolved after Opus tried it twice)
/// Fable, and W42 (a design among two named indexes) Opus.
#[test]
fn the_cases_declare_route_v14_and_moved_no_label() {
    let s = CaseSet::parse(V10, &v14()).unwrap();
    assert_eq!(s.pack, "route.v20");
    let old = CaseSet::parse(V10, &v13()).unwrap();
    assert_eq!(old.cases, s.cases);
    let case = |id: &str| s.cases.iter().find(|c| c.id == id).unwrap();
    assert!(case("W22").must);
    for (id, model, effort) in [
        ("W22", "fable", "max"),
        ("W50", "fable", "max"),
        ("W42", "opus", "high"),
    ] {
        assert_eq!(
            (case(id).want.model.as_str(), case(id).want.effort.as_str()),
            (model, effort),
            "{id}"
        );
    }
    assert_eq!(s.cases.iter().filter(|c| c.must).count(), 13);
}

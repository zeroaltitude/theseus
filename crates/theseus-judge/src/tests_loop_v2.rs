//! `loop.v2` (issue 46): `loop.v1` without the four questions no code read and the three rollback rules no
//! code fed. The two questions that decide the stop nudge are v1's, field for field; v1 is retired, its file
//! kept as it was. `loop.v3` (issue 174) asks the promise's question in fuller words and two more, and keeps
//! `work_state` word for word.

use crate::learn::RollbackRule;
use crate::pack::{by_name, Pack};

/// The questions loop.v2 drops: their answers were recorded and nothing read them.
const DROPPED: [&str; 4] = [
    "stopping_point_defined",
    "same_action_repeating",
    "cost_out_of_proportion",
    "wants_human_input",
];

fn ids(p: &Pack) -> Vec<String> {
    p.questions.iter().map(|q| q.id.clone()).collect()
}

/// v2 is v1 parsed, minus [`DROPPED`] and every rule but `nudge_loop`; everything else is equal.
#[test]
fn loop_v2_is_loop_v1_without_the_unread_questions_and_the_unfed_rules() {
    let v1 = by_name("loop.v1")
        .or_else(|| crate::pack::retired("loop.v1"))
        .unwrap();
    let v2 = crate::pack::retired("loop.v2").expect("loop.v2 is retired");
    assert_eq!((v1.version, v2.version), (1, 2));
    for q in DROPPED {
        assert!(ids(&v1).contains(&q.to_string()), "{q} in v1");
    }
    assert_eq!(v1.rollback.len(), 4);
    let mut planted = (*v1).clone();
    planted.version = 2;
    planted.sha256 = v2.sha256.clone();
    planted
        .questions
        .retain(|q| !DROPPED.contains(&q.id.as_str()));
    planted
        .rollback
        .retain(|r| matches!(r, RollbackRule::NudgeLoop));
    assert_eq!(planted, *v2);
    assert_eq!(ids(&v2), ["announced_unfinished", "work_state"]);
}

/// v3 keeps `work_state` as v2 has it, still decides by the promise alone, and asks a re-ask only when the person's
/// yes is in the state.
#[test]
fn loop_v3_keeps_work_state_and_asks_the_re_ask_only_beside_a_yes() {
    use crate::builders::{prepare, Input, LoopInput, SessionKind};
    let v2 = crate::pack::retired("loop.v2").unwrap();
    let v3 = by_name("loop.v3").expect("loop.v3 is embedded");
    assert_eq!(v2.question("work_state"), v3.question("work_state"));
    // No single turn takes the reading of every stop out: the owner's word does.
    let his = RollbackRule::LabelsPerDay {
        label: "wrong".into(),
        count: 10,
    };
    assert_eq!(v3.rollback, [his]);
    let mut i = LoopInput {
        session_kind: SessionKind::Conversation,
        ask: "Write the four plan items.".into(),
        final_text: "Item 1 is written. Should I start item 2?".into(),
        tool_calls: vec![],
        loops: 1,
        spend_usd: 0.0,
        minutes_since_ask: 1,
        agreed: None,
    };
    let asked = |i: &LoopInput| {
        let p = prepare(&v3, &Input::Loop(i.clone()), &crate::state::NoScrub).unwrap();
        let ids: Vec<String> = v3.ask(&p.dynamic).iter().map(|a| a.def.clone()).collect();
        (ids, p.state.value()["already_agreed"].clone())
    };
    let (without, none) = asked(&i);
    assert_eq!(
        without,
        ["announced_unfinished", "open_doubt", "work_state"]
    );
    assert!(none.is_null());
    i.agreed = Some("All four, one after the other.".into());
    let (with, yes) = asked(&i);
    assert!(with.contains(&"asks_again".to_string()), "{with:?}");
    assert_eq!(yes, "All four, one after the other.");
}

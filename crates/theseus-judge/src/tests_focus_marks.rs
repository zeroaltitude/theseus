//! The focus marks in the route slice (issue 115; `builders/focus_marks.rs`, `builders/here.rs`): each shown exchange
//! marked `in focus` or `background`, what the focus judgment found said once as `focus`, the marks read by the route
//! slice alone, a state with no marks byte for byte the one before, and route.v17's mark cases built as the daemon
//! builds them. Invented words only: the repository is public.

use crate::builders::{
    inbound, route_state, ElsewhereLine, FocusMarks, HereInput, HereLine, InboundInput, BACKGROUND,
    IN_FOCUS, SAID_RESUME,
};
use crate::state::NoScrub;

fn input() -> InboundInput {
    let line = |m: u64, said: &str| HereLine {
        minutes_ago: m,
        who: "operator".into(),
        said: said.into(),
        reply: Some("Done.".into()),
    };
    InboundInput {
        message: "back to that one, then".into(),
        author: "operator".into(),
        place_kind: "discord_dm (private)".into(),
        here: Some(Box::new(HereInput {
            lines: vec![
                line(50, "Why does the kiln timer drift by a minute a day?"),
                line(5, "Which bulbs fit the porch lamp?"),
            ],
            unread: false,
        })),
        everywhere: vec![ElsewhereLine {
            place: "discord:channel:1001".into(),
            minutes_ago: 30,
            who: "operator".into(),
            said: "Plan the seed order for spring.".into(),
            did: None,
        }],
        ..InboundInput::default()
    }
}

fn marked() -> InboundInput {
    InboundInput {
        focus: Some(Box::new(FocusMarks {
            said: SAID_RESUME.into(),
            here: vec![true, false],
            everywhere: vec![false],
        })),
        ..input()
    }
}

#[test]
fn each_shown_exchange_carries_its_mark_and_the_finding_is_said_once() {
    let v = route_state(&marked(), 3000, &NoScrub).state.value();
    let here = v["here"].as_array().unwrap();
    assert_eq!(here[0]["focus"], IN_FOCUS);
    assert_eq!(here[1]["focus"], BACKGROUND);
    assert_eq!(v["everywhere"][0]["focus"], BACKGROUND);
    assert_eq!(v["focus"], SAID_RESUME);
}

#[test]
fn without_marks_the_route_state_has_no_focus_and_the_shared_state_never_has_one() {
    let plain = route_state(&input(), 3000, &NoScrub).state;
    assert!(!plain.json.contains("\"focus\""), "{}", plain.json);
    // The shared inbound state (classify, directive, onto, split) is the same with marks or without.
    assert_eq!(
        inbound(&input(), 3000, &NoScrub).state.json,
        inbound(&marked(), 3000, &NoScrub).state.json
    );
}

#[test]
fn a_mark_follows_its_line_when_older_lines_are_not_shown() {
    // Eight HERE lines, six shown: the marks of the two oldest are not shown with them, and the rest stay aligned.
    let mut i = input();
    let lines: Vec<HereLine> = (0..8)
        .map(|n| HereLine {
            minutes_ago: 100 - n,
            who: "operator".into(),
            said: format!("note {n}"),
            reply: None,
        })
        .collect();
    i.here = Some(Box::new(HereInput {
        lines,
        unread: false,
    }));
    i.focus = Some(Box::new(FocusMarks {
        said: SAID_RESUME.into(),
        here: vec![true, true, false, false, false, false, false, true],
        everywhere: vec![false],
    }));
    let v = route_state(&i, 3000, &NoScrub).state.value();
    // The list says how many older ones it left out in an item of its own; the exchanges are the items with words.
    let here: Vec<&serde_json::Value> = v["here"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x.get("said").is_some())
        .collect();
    assert_eq!(here.len(), 6);
    assert_eq!(here[0]["said"], "note 2");
    assert_eq!(here[0]["focus"], BACKGROUND);
    assert_eq!(here[5]["said"], "note 7");
    assert_eq!(here[5]["focus"], IN_FOCUS);
}

#[test]
fn the_mark_cases_build_marked_states_as_the_daemon_does() {
    let pack = crate::pack::by_name("route.v17").expect("route.v17 is embedded");
    let set = crate::route_cases::CaseSet::parse(crate::route_cases::MARKS, &pack).unwrap();
    assert_eq!(set.cases.len(), 15, "ten dev cases and five holdout");
    for c in &set.cases {
        let i = crate::route_cases::input(c);
        let m = i
            .focus
            .as_ref()
            .unwrap_or_else(|| panic!("{} has marks", c.id));
        let lines = i.here.as_ref().map_or(0, |h| h.lines.len());
        assert_eq!(
            (m.here.len(), m.everywhere.len()),
            (lines, i.everywhere.len()),
            "{}",
            c.id
        );
        let json = route_state(&i, 3000, &NoScrub).state.json.clone();
        assert!(json.contains("\"focus\":"), "{}", c.id);
    }
}

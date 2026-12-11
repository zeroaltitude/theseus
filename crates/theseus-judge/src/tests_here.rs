//! HERE and EVERYWHERE in the inbound state and the route slice (issue 101, part 2; `builders/here.rs`).
//! Invented words only: the repository is public.

use serde_json::Value;

use crate::builders::{
    inbound, prepare, route_state, ElsewhereLine, HereInput, HereLine, InboundInput, Input,
    HERE_NONE, HERE_UNREAD,
};
use crate::state::NoScrub;

fn line(minutes_ago: u64, said: &str, reply: Option<&str>) -> HereLine {
    HereLine {
        minutes_ago,
        who: "operator".into(),
        said: said.into(),
        reply: reply.map(Into::into),
    }
}

fn elsewhere(place: &str, minutes_ago: u64, said: &str) -> ElsewhereLine {
    ElsewhereLine {
        place: place.into(),
        minutes_ago,
        who: "operator".into(),
        said: said.into(),
        did: Some("weighed two layouts for the cellar shelves".into()),
    }
}

fn input() -> InboundInput {
    InboundInput {
        message: "and the blue one too, please".into(),
        author: "operator".into(),
        place_kind: "discord_channel (private)".into(),
        previous_human_message: Some("Paint the left fence post green.".into()),
        last_reply: Some("Done: the left post is green.".into()),
        minutes_since_last_message: Some(3),
        here: Some(Box::new(HereInput {
            lines: vec![
                line(
                    40,
                    "What colours are left in the shed?",
                    Some("Green, blue and a little red."),
                ),
                line(
                    3,
                    "Paint the left fence post green.",
                    Some("Done: the left post is green."),
                ),
            ],
            unread: false,
        })),
        everywhere: vec![
            elsewhere(
                "discord:channel:1001",
                300,
                "How should the cellar shelving be laid out?",
            ),
            elsewhere(
                "local:/srv/orchard",
                90,
                "Rename the pear rows to the new scheme.",
            ),
        ],
        ..InboundInput::default()
    }
}

fn state(i: &InboundInput, cap: u64) -> Value {
    inbound(i, cap, &NoScrub).state.value()
}

#[test]
fn the_route_state_carries_here_oldest_first_and_everywhere_with_its_places() {
    let v = route_state(&input(), 3000, &NoScrub).state.value();
    let here = v["here"].as_array().expect("here is a list");
    assert_eq!(here.len(), 2);
    assert_eq!(here[0]["minutes_ago"], 40);
    assert_eq!(here[1]["said"], "Paint the left fence post green.");
    assert_eq!(here[1]["reply"], "Done: the left post is green.");
    assert_eq!(here[1]["who"], "operator");
    let every = v["everywhere"].as_array().expect("everywhere is a list");
    assert_eq!(every.len(), 2);
    assert_eq!(every[0]["place"], "discord:channel:1001");
    assert_eq!(every[1]["place"], "local:/srv/orchard");
    assert!(every[0]["did"].is_string());
    // The keys come in the builder's order (the state's bytes; a parsed map sorts its keys).
    let json = route_state(&input(), 3000, &NoScrub).state.json.clone();
    let at = |k: &str| json.find(&format!("\"{k}\":")).unwrap();
    assert!(at("last_reply") < at("here") && at("here") < at("everywhere"));
}

#[test]
fn the_shared_inbound_state_carries_here_and_never_another_places_lines() {
    let v = state(&input(), 3000);
    assert_eq!(v["here"].as_array().unwrap().len(), 2);
    assert!(
        v.get("everywhere").is_none(),
        "onto and split read this state"
    );
    let json = inbound(&input(), 3000, &NoScrub).state.json.clone();
    let at = |k: &str| json.find(&format!("\"{k}\":")).unwrap();
    assert!(at("last_reply") < at("here") && at("here") < at("live_tasks"));
}

#[test]
fn a_place_with_no_earlier_exchange_says_so_and_borrows_nothing() {
    let mut i = input();
    i.here = Some(Box::default());
    i.previous_human_message = None;
    i.last_reply = None;
    i.minutes_since_last_message = None;
    let v = state(&i, 3000);
    assert_eq!(v["here"], HERE_NONE);
    assert!(v.get("previous_human_message").is_none());
    assert!(v.get("last_reply").is_none());
    i.here = Some(Box::new(HereInput {
        lines: Vec::new(),
        unread: true,
    }));
    assert_eq!(state(&i, 3000)["here"], HERE_UNREAD);
}

#[test]
fn a_state_built_without_here_or_everywhere_is_byte_for_byte_the_one_before() {
    let mut i = input();
    i.here = None;
    i.everywhere.clear();
    let s = inbound(&i, 3000, &NoScrub).state;
    assert!(!s.json.contains("\"here\"") && !s.json.contains("\"everywhere\""));
    // The serialized input leaves both out as well, so a stored input reads back unchanged.
    let json = serde_json::to_string(&i).unwrap();
    assert!(!json.contains("\"here\"") && !json.contains("\"everywhere\""));
    let back: InboundInput = serde_json::from_str(&json).unwrap();
    assert_eq!(back, i);
}

#[test]
fn at_most_six_exchanges_and_three_lines_are_shown_and_the_rest_counted() {
    let mut i = input();
    i.here = Some(Box::new(HereInput {
        lines: (0..9)
            .map(|n| {
                line(
                    90 - n * 10,
                    &format!("step {n} of the trellis"),
                    Some("noted"),
                )
            })
            .collect(),
        unread: false,
    }));
    i.everywhere = (0..5)
        .map(|n| {
            elsewhere(
                &format!("discord:channel:{n}"),
                500 - n * 50,
                "a line elsewhere",
            )
        })
        .collect();
    let v = state(&i, 3000);
    let here = v["here"].as_array().unwrap();
    // The builder's own cut is marked first, then the newest six.
    assert_eq!(here[0]["cut"], "3 earlier left out");
    assert_eq!(here.len(), 7);
    assert_eq!(here[6]["said"], "step 8 of the trellis");
    let route = route_state(&i, 3000, &NoScrub).state.value();
    let every = route["everywhere"].as_array().unwrap();
    assert_eq!(every[0]["cut"], "2 earlier left out");
    assert_eq!(every.len(), 4);
    assert_eq!(every[3]["place"], "discord:channel:4");
}

#[test]
fn the_trim_order_is_everywhere_first_then_the_oldest_of_here_then_the_message() {
    let long = "a long sentence about the garden wall and its stones ".repeat(30);
    let base = || {
        let mut i = input();
        i.previous_human_message = Some(long.clone());
        i.last_reply = Some(long.clone());
        i.here = Some(Box::new(HereInput {
            lines: (0..6).map(|n| line(60 - n, &long, Some(&long))).collect(),
            unread: false,
        }));
        i.everywhere = (0..3)
            .map(|n| elsewhere(&format!("discord:channel:{n}"), 100 + n, &long))
            .collect();
        i
    };
    let cap = 3000;
    let count = |v: &Value, k: &str| {
        v[k].as_array()
            .map_or(0, |a| a.iter().filter(|x| x.get("cut").is_none()).count())
    };
    let build = |i: &InboundInput| route_state(i, cap, &NoScrub).state;
    // What each field shows under its own share alone, with nothing else pressing on the total.
    let alone = build(&base()).value();
    let (here_alone, every_alone) = (count(&alone, "here"), count(&alone, "everywhere"));
    assert!(
        here_alone >= 4 && every_alone >= 2,
        "{here_alone} {every_alone}"
    );
    // Then more and more pressure from the message's own fields: the total is kept by trimming
    // everywhere first, then here from its oldest end, and the message last.
    let mut saw_every_trimmed = false;
    let mut saw_here_trimmed = false;
    for personas in 0..12 {
        let mut i = base();
        i.message = long.repeat(4);
        i.personas = (0..personas)
            .map(|n| crate::builders::PersonaInput {
                id: format!("p{n}"),
                name: format!("Persona {n}"),
                card: long.clone(),
            })
            .collect();
        let s = build(&i);
        assert!(s.tokens <= cap);
        let v = s.value();
        let (here_n, every_n) = (count(&v, "here"), count(&v, "everywhere"));
        saw_every_trimmed |= every_n < every_alone;
        if here_n < here_alone {
            saw_here_trimmed = true;
            assert_eq!(
                every_n, 0,
                "with {personas} personas everywhere outlived part of here"
            );
        }
        if let Some(h) = v["here"].as_array() {
            assert_eq!(
                h.last().unwrap()["minutes_ago"],
                55,
                "here lost its newest exchange first"
            );
        }
        assert!(
            v["message"].is_string(),
            "with {personas} personas the message went"
        );
    }
    assert!(
        saw_every_trimmed && saw_here_trimmed,
        "the pressure never reached here"
    );
}

#[test]
fn the_route_slice_carries_both_and_the_effort_slice_neither() {
    let i = input();
    let route = route_state(&i, 3000, &NoScrub).state.value();
    assert!(route["here"].is_array() && route["everywhere"].is_array());
    let effort = crate::pack::by_name("effort.v2").unwrap();
    let e = prepare(&effort, &Input::Inbound(i), &NoScrub)
        .unwrap()
        .state
        .value();
    assert!(e.get("here").is_none() && e.get("everywhere").is_none());
    assert_eq!(
        e["previous_human_message"],
        "Paint the left fence post green."
    );
}

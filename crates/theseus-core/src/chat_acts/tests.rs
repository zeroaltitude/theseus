//! The pure half of the chat acts: what is OFFERED and what a description
//! says. The whole-core half — the tools called by a scripted model through a
//! real turn — is `tests_chat_acts.rs`.

use super::*;

/// The three are held out of every kept catalog, and nothing else is.
#[test]
fn the_three_are_conditional_and_no_other_tool_is() {
    for n in NAMES {
        assert!(conditional(n), "{n}");
        assert!(is_chat_act_wire(&theseus_tools::wire_name(n)), "{n}");
    }
    for n in [
        "fs.write",
        "task.create",
        "owner_ask",
        "import.sync.request",
    ] {
        assert!(!conditional(n), "{n}");
    }
}

/// A message is bound to the turn it started and to no other: the structural
/// rule, measured. The first turn claims it; a later turn gets nothing, and
/// the staged message is dropped so it cannot be claimed later either.
#[test]
fn a_message_is_bound_to_the_turn_it_started_and_to_no_other() {
    let heard = Heard::default();
    let arrived = std::time::Instant::now();
    let said = Said {
        text: "run the original".into(),
        who: Answerer::from("owner"),
        owner_input: true,
    };
    heard.stage("ses_1", arrived, said);
    assert_eq!(
        heard
            .claim("ses_1", arrived, "turn_1")
            .map(|s| s.text)
            .as_deref(),
        Some("run the original"),
        "the turn it started claims it"
    );
    assert_eq!(
        heard
            .claim("ses_1", arrived, "turn_1")
            .map(|s| s.text)
            .as_deref(),
        Some("run the original"),
        "and every loop of that turn reads the same thing"
    );
    assert!(
        heard.claim("ses_1", arrived, "turn_2").is_none(),
        "a later turn claims nothing"
    );
    assert_eq!(
        heard.len(),
        0,
        "and the staged message is gone, not left for a third turn"
    );
    assert!(heard.claim("ses_1", arrived, "turn_3").is_none());
}

/// The answer tool's description names each waiting question and its answers;
/// with one waiting it says the field may be omitted.
#[test]
fn the_answer_description_names_what_is_waiting() {
    let q = |id: &str, tool: &str| theseus_protocol::ConfirmRequest {
        correlation_id: id.into(),
        session_id: "ses_1".into(),
        execution_id: "exe_1".into(),
        tool: tool.into(),
        reason: "because".into(),
        by: "test".into(),
        ..Default::default()
    };
    let one = tools::answer_description(&[q("cor_aaaabbbb", "fs.write")]);
    assert!(one.contains("One question is waiting"), "{one}");
    assert!(one.contains("fs.write"), "{one}");
    assert!(one.contains("`yes` or `no`"), "{one}");
    assert!(one.contains("may be omitted"), "{one}");

    let two = tools::answer_description(&[
        q("cor_aaaabbbb", "fs.write"),
        q("cor_ccccdddd", crate::ask::OWNER_ASK),
    ]);
    assert!(two.contains("2 questions are waiting"), "{two}");
    assert!(two.contains("ask them instead of guessing"), "{two}");
    assert!(
        two.contains("by its number from 1"),
        "the ask's own answers: {two}"
    );
}

/// The allow tool's description states the held call and whose decision it is.
#[test]
fn the_allow_description_states_the_held_call_and_whose_decision_it_is() {
    let h = |id: &str| theseus_protocol::work::undo::HeldCall {
        id: id.into(),
        session_id: "ses_1".into(),
        turn_id: None,
        tool: "fs.write".into(),
        input: serde_json::json!({"path": "/w/notes.txt"}),
        summary: "fs.write notes.txt".into(),
        judgment: "jdg_1".into(),
        shape: Some("move_aside".into()),
        held_ms: 1,
        allowed: None,
        ran_ms: None,
    };
    let one = tools::allow_description(&[h("hld_1a2b3c4d")]);
    assert!(one.contains("the operator's decision, not yours"), "{one}");
    assert!(one.contains("hld_1a2b3c4d"), "{one}");
    assert!(one.contains("One call is held"), "{one}");
    let two = tools::allow_description(&[h("hld_1a2b3c4d"), h("hld_9z8y7x6w")]);
    assert!(two.contains("2 calls are held"), "{two}");
    assert!(two.contains("ask them which instead of choosing"), "{two}");
}

#[test]
fn another_request_cannot_replace_a_turns_words_or_authority() {
    let heard = Heard::default();
    let arrived = std::time::Instant::now();
    let said = |text: &str, owner_input| Said {
        text: text.into(),
        who: Answerer::from("owner"),
        owner_input,
    };
    heard.stage("ses_race", arrived, said("first", false));
    assert!(
        !heard
            .claim("ses_race", arrived, "turn_first")
            .unwrap()
            .owner_input
    );
    heard.stage(
        "ses_race",
        arrived + std::time::Duration::from_nanos(1),
        said("second", true),
    );
    let first = heard.claim("ses_race", arrived, "turn_first").unwrap();
    assert_eq!(first.text, "first");
    assert!(!first.owner_input);
}

#[test]
fn each_request_claims_only_its_own_staged_input_and_releases_it() {
    let heard = Heard::default();
    let first = std::time::Instant::now();
    let second = first + std::time::Duration::from_nanos(1);
    for (arrived, text, owner_input) in [(first, "first", false), (second, "second", true)] {
        heard.stage(
            "ses_pair",
            arrived,
            Said {
                text: text.into(),
                who: Answerer::from("owner"),
                owner_input,
            },
        );
    }
    let a = heard.claim("ses_pair", first, "turn_a").unwrap();
    let b = heard.claim("ses_pair", second, "turn_b").unwrap();
    assert_eq!(a.text, "first");
    assert!(!a.owner_input);
    assert_eq!(b.text, "second");
    assert!(b.owner_input);
    drop(HeardRequest {
        heard: &heard,
        session: "ses_pair".into(),
        arrived: second,
    });
    assert!(heard.claim("ses_pair", second, "turn_b").is_none());
    assert_eq!(
        heard.claim("ses_pair", first, "turn_a").unwrap().text,
        "first"
    );
}

/// Another person's words that join a turn end what the owner's message that
/// started it may do in chat (issue 76): the turn claims nothing more and its
/// offer is gone, so a chat act called in it finds none and is refused.
/// Another session's claim stands.
#[test]
fn another_persons_steer_ends_the_turns_claim_and_its_offer() {
    let board = Board::default();
    let arrived = std::time::Instant::now();
    let said = || Said {
        text: "answer it".into(),
        who: Answerer::from("owner"),
        owner_input: true,
    };
    board.heard.stage("ses_1", arrived, said());
    board.heard.stage("ses_2", arrived, said());
    assert!(board.heard.claim("ses_1", arrived, "turn_1").is_some());
    assert!(board.heard.claim("ses_2", arrived, "turn_9").is_some());
    let offered = Offered {
        turn: "turn_1".into(),
        said: said(),
        waiting: vec![],
        held: vec![],
        project: None,
        help: vec![],
    };
    board
        .offered
        .lock()
        .unwrap()
        .insert("ses_1".into(), offered);
    assert!(board.offered("ses_1", "turn_1").is_some());
    board.others_joined("ses_1", "turn_1");
    assert!(
        board.offered("ses_1", "turn_1").is_none(),
        "its offer is gone"
    );
    assert!(
        board.heard.claim("ses_1", arrived, "turn_1").is_none(),
        "and its claim"
    );
    assert!(
        board.heard.claim("ses_2", arrived, "turn_9").is_some(),
        "another session's stands"
    );
}

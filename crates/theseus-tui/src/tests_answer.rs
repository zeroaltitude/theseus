//! The answer keys over `work.answer` (theseus-ds5os): one path for every
//! kind of question. A question's own first option is what `y` sends (a
//! budget question's `reset`), a key whose answer the daemon would refuse is
//! hidden when the question says this connection `may_answer` nothing, and a
//! `confirm.resolved` from another surface clears the card.

use crossterm::event::KeyCode;
use serde_json::json;
use theseus_protocol::work::QuestionKind;
use theseus_protocol::BudgetAsk;

use crate::tests::*;
use theseus_protocol::{attention, utc_hm};

/// The world with the spec review's question changed by `edit`.
fn asking(
    edit: impl FnOnce(&mut theseus_protocol::ConfirmRequest),
) -> std::sync::Arc<std::sync::Mutex<World>> {
    let world = harbour_world();
    {
        let mut w = world.lock().unwrap();
        let mut q = gate_question("ses_spec01", "cor_spec01", 98, 98 + 252);
        edit(&mut q);
        w.board["confirms"] = json!([q]);
    }
    world
}

/// A budget question's `y` sends `reset`, the first option the daemon words
/// for it, through `work.answer`.
#[tokio::test]
async fn y_on_a_budget_question_sends_its_first_option() {
    let world = asking(|q| {
        q.tool = "budget.reset".into();
        q.budget = Some(BudgetAsk {
            spent_usd: 10.02,
            limit_usd: 10.0,
            needed_usd: 0.5,
            lifetime_usd: 42.0,
            go_on_usd: None,
        });
        q.options = q.question(QuestionKind::Budget, true).options;
    });
    let mut rig = Rig::new(120, 20, script(world));
    rig.shows("ready  DM +1").await;
    rig.press(&[KeyCode::Tab, KeyCode::Char('y')]).await;
    rig.asked("work.answer", 1).await;
    assert_eq!(
        rig.daemon().asked("work.answer"),
        [json!({"question_id": "cor_spec01", "option": "reset", "author": "the TUI"})]
    );
}

/// What `y` and the daemon's own options agree on, with no screen: the first
/// option of each kind's answers is the plain yes.
#[test]
fn y_is_the_first_option_of_each_kind() {
    use crate::board::Question;
    let mut q = gate_question("ses_spec01", "cor_spec01", 98, 98 + 252);
    // A daemon that sends no options: by its kind.
    assert_eq!(Question::Whole(&q).yes(), "approve");
    for (kind, first) in [
        (QuestionKind::Approval, "approve"),
        (QuestionKind::Budget, "reset"),
        (QuestionKind::Change, "accept"),
        (QuestionKind::Extension, "ack"),
    ] {
        q.options = q.question(kind, true).options;
        assert_eq!(Question::Whole(&q).yes(), first);
        assert_eq!(q.options.last().unwrap().id, "decline");
    }
    assert!(Question::Whole(&q).may_answer());
    q.may_answer = Some(false);
    assert!(!Question::Whole(&q).may_answer());
}

/// A question this connection may not answer hides its keys: nothing is
/// sent, and the flash says where to answer instead.
#[tokio::test]
async fn a_question_this_connection_may_not_answer_sends_nothing() {
    let world = asking(|q| q.may_answer = Some(false));
    let mut rig = Rig::new(120, 20, script(world));
    rig.shows("ready  DM +1").await;
    rig.press(&[KeyCode::Tab]).await;
    rig.shows("[y] approve").await;
    rig.press(&[KeyCode::Char('y')]).await;
    rig.shows("theseus answer").await;
    rig.press(&[KeyCode::Char('n')]).await;
    rig.settle().await;
    assert!(rig.daemon().asked("work.answer").is_empty());
    assert!(rig.daemon().asked("action.confirm").is_empty());
}

/// Another surface answered: its `confirm.resolved` (with the option) clears
/// the card here, and the question is not drawn again if it arrives late.
#[tokio::test]
async fn a_resolution_from_another_surface_clears_the_card() {
    let world = asking(|_| {});
    let mut rig = Rig::new(120, 20, script(world));
    rig.shows("ready  DM +1").await;
    rig.press(&[KeyCode::Tab]).await;
    rig.shows("[y] approve").await;
    rig.daemon().notify(
        "confirm.resolved",
        json!({"session_id": "ses_spec01", "correlation_id": "cor_spec01",
               "approved": true, "by": "the CLI", "option": "approve"}),
    );
    // The push's change follows, with nothing pending.
    let mut spec = view(
        99,
        "ses_spec01",
        theseus_protocol::SessionKind::Conversation,
        None,
        "waiting",
        input(),
        vec![],
        1,
        1.2,
    );
    spec.attention = attention(&spec, &utc_hm);
    rig.daemon().notify("execution.changed", changed(&spec));
    rig.until("the card to clear", |r| {
        !r.screen().iter().any(|l| l.contains("[y] approve"))
    })
    .await;
    assert!(rig.daemon().asked("work.answer").is_empty());
}

/// A question with options (`owner_ask`, theseus-j7cje): its card shows the
/// question with each option numbered, a number sends that option through
/// `work.answer`, and `y` sends nothing.
#[tokio::test]
async fn a_number_answers_a_question_with_options() {
    let world = asking(|q| {
        q.tool = "owner_ask".into();
        q.input = json!({"question": "Which plan?",
                         "options": [{"label": "Careful"}, {"label": "Fast", "detail": "skips the check"}],
                         "default": 1});
        q.options = q.question(QuestionKind::Ask, true).options;
    });
    let mut rig = Rig::new(120, 24, script(world));
    rig.shows("ready  DM +1").await;
    rig.press(&[KeyCode::Tab]).await;
    rig.shows("[2] Fast — skips the check").await;
    rig.press(&[KeyCode::Char('y')]).await;
    rig.shows("press their number").await;
    assert!(rig.daemon().asked("work.answer").is_empty());
    rig.press(&[KeyCode::Char('3')]).await;
    rig.shows("no option 3").await;
    rig.press(&[KeyCode::Char('2')]).await;
    rig.asked("work.answer", 1).await;
    assert_eq!(
        rig.daemon().asked("work.answer"),
        [json!({"question_id": "cor_spec01", "option": "choice:1", "author": "the TUI"})]
    );
}

/// The longest settings card the daemon allows: twelve settings of 380
/// characters before and after.
fn longest_card() -> String {
    let mut text = String::from("Change 12 settings?\n");
    for i in 0..12 {
        text.push_str(&format!(
            "- memory.k{i}: \"{}\" → \"{}!\" (after a restart)\n",
            "a".repeat(380),
            "b".repeat(380)
        ));
    }
    text.push_str("Theseus's reason, in its own words: \"x\"\n");
    text
}

/// A settings question on the board's card: the card does not draw part of the
/// daemon's words under `[y] approve`; it says it is too long for the pane and
/// where to read it, and `y` sends nothing. A `n` still declines.
#[tokio::test]
async fn a_settings_question_is_not_answered_under_part_of_its_card() {
    let card = longest_card();
    let world = asking(|q| {
        q.tool = "config.ack".into();
        q.reason = card.clone();
        q.plain = Some(theseus_protocol::PlainWords {
            who: "Theseus".into(),
            what: "change 12 settings (`memory.k0`, …); the values are on the card".into(),
            detail: card.clone(),
            yes: "has the daemon write these settings itself.".into(),
            no: "changes nothing.".into(),
            ..Default::default()
        });
    });
    let mut rig = Rig::new(120, 24, script(world));
    rig.shows("ready  DM +1").await;
    rig.press(&[KeyCode::Tab]).await;
    rig.shows("Theseus wants to change 12 settings").await;
    rig.shows("the whole card is 14 lines, too long for this pane")
        .await;
    let text = rig.screen().join("\n");
    assert!(
        !text.contains("aaaaaaaa") && !text.contains("bbbbbbbb"),
        "no part of a value: {text}"
    );
    rig.press(&[KeyCode::Char('y')]).await;
    rig.shows("read the whole card in `theseus chat` (v)").await;
    assert!(
        rig.daemon().asked("work.answer").is_empty()
            && rig.daemon().asked("action.confirm").is_empty()
    );
}

/// A numbered card of the daemon's own says in public or moves main what its number names: the pane holds a part of it, so no number
/// answers it here, and it says where one does.
#[tokio::test]
async fn a_numbered_card_of_the_daemons_own_is_not_answered_under_part_of_it() {
    let world = asking(|q| {
        q.tool = theseus_protocol::work::ask::OWN_CARD.into();
        q.input = json!({"choices": ["Take it", "Later"]});
        q.options = serde_json::from_value(json!([
            {"id": "choice:0", "label": "Take it", "style": "plain", "takes_note": false, "effect": "x"},
            {"id": "choice:1", "label": "Later", "style": "plain", "takes_note": false, "effect": "x"}
        ]))
        .unwrap();
        q.reason = longest_card();
        q.plain = Some(theseus_protocol::PlainWords {
            who: "Theseus".into(),
            what: "have you decide on report #7".into(),
            detail: longest_card(),
            ..Default::default()
        });
    });
    let mut rig = Rig::new(120, 24, script(world));
    rig.shows("ready  DM +1").await;
    rig.press(&[KeyCode::Tab]).await;
    rig.shows("Theseus wants to have you decide on report #7")
        .await;
    rig.shows("the whole card is 14 lines, too long for this pane")
        .await;
    for key in ['1', 'y', 'n'] {
        rig.press(&[KeyCode::Char(key)]).await;
    }
    rig.press(&[KeyCode::Char('1')]).await;
    rig.shows("read the whole card first").await;
    assert!(rig.daemon().asked("work.answer").is_empty());
}

/// A call the floor holds is drawn with the daemon's own words for which
/// program or path and where the look is (issue 26), under "why": the card a
/// text surface prints from `PlainWords::lines`, for a hold and for nothing else.
#[test]
fn a_floor_hold_card_carries_the_daemons_words() {
    use crate::board::Question;
    let held = "it names a program the daemon words, which always asks; a look has a tool";
    let mut q = gate_question("ses_spec01", "cor_spec01", 98, 98 + 252);
    q.floor = true;
    q.plain = Some(theseus_protocol::PlainWords {
        who: "the session".into(),
        what: "run `x`".into(),
        why: held.into(),
        held: held.into(),
        risk: "touches secrets".into(),
        yes: "runs this one call.".into(),
        no: "refuses it.".into(),
        detail: String::new(),
    });
    let said: Vec<String> = crate::card::lines(Question::Whole(&q), 100, None, 0)
        .into_iter()
        .map(|(_, l)| l)
        .collect();
    assert!(
        said.iter().any(|l| l.contains(&format!("why: {held}"))),
        "{said:?}"
    );
}

/// A yes that counts only as his press on Discord is neither offered nor sent from here: the pane says where, and a no still goes.
#[tokio::test]
async fn a_yes_that_counts_on_discord_alone_is_not_offered_here() {
    let world = asking(|q| {
        q.tool = theseus_protocol::work::ask::OWN_CARD.into();
        q.input = json!({"protected": "The gate: scripts/gate.sh"});
        q.reason = "Merge this change?".into();
        q.plain = Some(theseus_protocol::PlainWords {
            who: "Theseus".into(),
            what: "merge a change".into(),
            detail: longest_card(),
            ..Default::default()
        });
    });
    let mut rig = Rig::new(160, 24, script(world));
    rig.shows("ready  DM +1").await;
    rig.press(&[KeyCode::Tab]).await;
    rig.shows("Theseus wants to merge a change").await;
    rig.shows("a yes counts only as your press").await;
    rig.shows("[n] decline").await;
    let text = rig.screen().join("\n");
    assert!(
        !text.contains("[y]") && !text.contains("theseus answer"),
        "{text}"
    );
    rig.press(&[KeyCode::Char('y')]).await;
    assert!(
        rig.daemon().asked("work.answer").is_empty()
            && rig.daemon().asked("action.confirm").is_empty()
    );
}

/// While the whole question is still read, a yes to one of the daemon's own cards is not offered: whether it counts from here is in
/// that. Any other question's keys are as they were.
#[test]
fn a_question_still_being_read_offers_no_yes_that_may_not_count() {
    use crate::board::Question;
    let keys = |tool: &str| {
        let mut p = pending("act_1", "Merge this change?");
        p.tool = tool.into();
        let said = crate::card::lines(Question::Brief(&p), 100, None, 0);
        said.last().unwrap().1.clone()
    };
    assert_eq!(keys("self.contribute.ack"), "  [n] decline");
    assert_eq!(keys("proc.run"), "  [y] approve  [n] decline");
}

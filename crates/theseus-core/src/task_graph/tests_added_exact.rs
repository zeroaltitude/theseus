//! His own message added to a run of his: the text that is written is the harness's to the letter, what he is told of it
//! holds no secret, the other live runs are the ones the judge was asked beside, and the everyday way from his direct
//! chat to the change.

use super::recall::{recalled, remembers, Note};
use super::*;
use crate::config::MemoryMode;

const STORE: &str = "Count what is in the store";

fn change() -> &'static str {
    crate::judge::task_words::CHANGE
}

/// A value the vault holds, with whitespace inside it that a line in one piece does not keep.
const VALUE: &str = "plum ladder  5521\n\tkelp orbit";

fn vault() -> Arc<crate::secrets::SecretBoard> {
    let board = crate::secrets::SecretBoard::empty();
    board.hold("harbour_key", crate::secrets::Secret::new(VALUE.into()));
    board
}

/// What he is told holds no part of a secret his message holds, however the line lays it: his words are masked as he wrote
/// them, before they are put on one line and cut. So wherever in his message the value stands, and across the cut too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_secret_in_his_words_is_masked_before_they_are_put_on_one_line() {
    let _vault = vault();
    let lead = "also check the lamps ".repeat(8);
    for before in [
        "also open the shed with ".to_string(),
        // The cut, at 160 characters, falls inside the value; and right at its start.
        lead.chars().take(150).collect(),
        lead.chars().take(159).collect(),
    ] {
        let said = format!("{before}{VALUE} and then the bollards");
        let a = Asked::new().await;
        a.says(owner(), &said, (&a.run, "adds"), vec![a.call("widens")])
            .await;
        assert!(a.task().objective.ends_with(&said), "added as he wrote it");
        let told = a.told();
        let line = told[0].said();
        for part in ["plum", "ladder", "5521", "kelp", "orbit"] {
            assert!(!line.contains(part), "{} characters: {line}", before.len());
        }
        // Where the cut is, the stand-in may be cut as any word is.
        assert!(before.len() > 100 || line.contains("[redacted:"), "{line}");
    }
}

/// His message as a line more of what done means, where it narrows: he is shown the line, masked as well, and Undo takes it
/// away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_more_of_what_done_means_is_shown_and_undone() {
    let _vault = vault();
    let secret = format!("only the shed that opens with {VALUE}");
    for (said, shown) in [
        ("the north quay only.", "the north quay only."),
        (secret.as_str(), "only the shed that opens with [redacted:"),
    ] {
        let a = Asked::new().await;
        let before = a.task();
        let mut call = a.call("narrows");
        let mut lines = before.acceptance.clone();
        lines.push(said.into());
        call["patch"] = json!({"acceptance": lines});
        let res = a
            .says(owner(), said, (&a.run, "restricts"), vec![call])
            .await;
        assert_eq!(res.awaiting_confirm, None, "{said}: no card");
        assert_eq!(a.task().acceptance, lines);
        assert_eq!(a.task().objective, before.objective);
        let told = a.told();
        let line = told[0].said();
        let words = format!("your own words, added to what done means: \u{201c}{shown}");
        assert!(line.contains(&words), "{line}");
        assert!(!line.contains("5521") && !line.contains("kelp"), "{line}");
        let undo = theseus_protocol::plan::PlanAct::Undo { id: told[0].undo() };
        a.core
            .project_act(&theseus_protocol::plan::PlanActParams::of(undo), "cli")
            .await
            .unwrap();
        assert_eq!(a.task().acceptance, before.acceptance, "taken back");
    }
}

/// What no mask can hide is not shown: a value too short for the scrubber, which leaves such a one as it is, and any value
/// while one is still loading. He is told that his words were added, and where.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn words_no_mask_can_hide_a_secret_in_are_left_out() {
    use crate::secrets::{Secret, SecretBoard};
    let said = "only the shed that opens with 482913";
    for loading in [false, true] {
        let _vault = match loading {
            true => SecretBoard::new(["shed_pin".to_string()], std::time::Instant::now()),
            false => {
                let board = SecretBoard::empty();
                board.hold("shed_pin", Secret::new("482913".into()));
                board
            }
        };
        for (line, end) in [
            (false, "added to what it is for."),
            (true, "added to what done means."),
        ] {
            let a = Asked::new().await;
            let mut call = a.call("narrows");
            if line {
                let mut lines = a.task().acceptance;
                lines.push(said.into());
                call["patch"] = json!({"acceptance": lines});
            }
            a.says(owner(), said, (&a.run, "restricts"), vec![call])
                .await;
            let told = a.told()[0].said();
            assert!(!told.contains("482913"), "loading {loading}: {told}");
            assert!(told.ends_with(end), "{told}");
        }
    }
}

/// A short value is left out too where only the line shown has it (his line break became a space), and where it began in the
/// goal as it was and ends in his words.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_short_secret_the_notice_would_make_or_end_is_left_out() {
    use crate::secrets::{Secret, SecretBoard};
    for (said, part, line, across) in [
        (
            "only the shed that opens with 482\n913",
            "482 913",
            false,
            false,
        ),
        (
            "only the shed that opens with 482\n913",
            "482 913",
            true,
            false,
        ),
        ("4829 opens the only shed to check", "4829", false, true),
    ] {
        let a = Asked::new().await;
        let before = a.task();
        let value = match across {
            true => format!("{}; {part}", before.objective.chars().last().unwrap()),
            false => part.to_string(),
        };
        assert!(value.len() < 8, "too short to be masked: {value}");
        let board = SecretBoard::empty();
        board.hold("shed_pin", Secret::new(value));
        let mut call = a.call("narrows");
        if line {
            let mut lines = before.acceptance.clone();
            lines.push(said.into());
            call["patch"] = json!({"acceptance": lines});
        }
        a.says(owner(), said, (&a.run, "restricts"), vec![call])
            .await;
        let now = a.task();
        match line {
            true => assert_eq!(now.acceptance.last().unwrap(), said),
            false => assert!(now.objective.ends_with(said), "{}", now.objective),
        }
        let told = a.told()[0].said();
        assert!(!told.contains(part), "{told}");
        assert!(told.contains("changed by your own words"), "{told}");
    }
}

/// The model may write the text itself, and then it is the very text the harness would write, or it asks. So does a call
/// that puts his message in both places: one message makes one change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_model_writes_is_the_harnesss_text_or_asks() {
    let said = "Also check the file named \"tide  report\".";
    for (added, line, made) in [
        (
            Some("; Also check the file named \"tide  report\"."),
            None,
            true,
        ),
        (
            Some("; Also check the file named \"tide report\"."),
            None,
            false,
        ),
        (
            Some("; Also check the file named \"tide  report\"..."),
            None,
            false,
        ),
        (
            Some("Also check the file named \"tide  report\"."),
            None,
            false,
        ),
        (None, Some(said), true),
        (
            None,
            Some("Also check the file named \"tide  report\""),
            false,
        ),
        (
            Some("; Also check the file named \"tide  report\"."),
            Some(said),
            false,
        ),
    ] {
        let a = Asked::new().await;
        let before = a.task();
        let mut call = a.call("narrows");
        if let Some(added) = added {
            call["patch"]["objective"] = json!(format!("{}{added}", before.objective));
        }
        if let Some(line) = line {
            let mut lines = before.acceptance.clone();
            lines.push(line.into());
            call["patch"]["acceptance"] = json!(lines);
        }
        let res = a
            .says(owner(), said, (&a.run, "restricts"), vec![call])
            .await;
        let what = format!("{added:?} {line:?}");
        assert_eq!(res.awaiting_confirm.is_none(), made, "{what}");
        assert_eq!(a.task().version != before.version, made, "{what}");
        if !made {
            assert_eq!(proposed(&a.core)[0]["card"], "not_its_kind", "{what}");
        }
    }
}

/// The run as a conversation's model started it, in words of its own.
fn worded_by_a_model(a: &Asked) {
    use theseus_protocol::work::card::{Started, StartedBy};
    let key = format!("session.started.{}", a.task().session.unwrap());
    let started = Started::new(StartedBy::Conversation, None);
    let row = NewRecord::json(kinds::META, Some(&key), &started).unwrap();
    a.core.store.append(&[row]).unwrap();
}

/// A reply of Theseus's from another conversation may repeat a page that only that conversation holds. Recalled an exchange
/// ago, it can sway which task is named now as it could then: a run a model worded still asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recall_an_exchange_earlier_still_counts() {
    for earlier in [true, false] {
        let a = Asked::with_memory(MemoryMode::Live).await;
        worded_by_a_model(&a);
        if earlier {
            remembers(&a, Note::Reply);
            let then = submit(&a.core, owner(), "good morning", Some(&a.session)).await;
            assert_eq!(recalled(&a, &then.turn_id), 1, "recalled then");
        }
        (a.core.runner.memory).set_ask(crate::tests_recall::index_of(&a.core, vec![]));
        let before = a.task();
        let res = a
            .says(owner(), ADDS, (&a.run, "adds"), vec![a.call("widens")])
            .await;
        assert_eq!(recalled(&a, &res.turn_id), 0, "and not now");
        assert_eq!(res.awaiting_confirm.is_some(), earlier, "earlier {earlier}");
        assert_eq!(a.task().objective == before.objective, earlier);
        assert_eq!(words_asked(&a).is_empty(), earlier, "Jev is not asked");
    }
}

/// What befalls the other live runs of the conversation.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Other {
    Same,
    Changed,
    Ended,
    Begun,
}

impl Other {
    const ALL: [Other; 4] = [Other::Same, Other::Changed, Other::Ended, Other::Begun];

    fn befalls(self, a: &Asked, other: &str) {
        let store = &a.core.store;
        match self {
            Other::Same => {}
            Other::Changed => {
                let mut rec = crate::task_graph::get(store, other).unwrap().unwrap();
                rec.objective = "Check the bollards on both quays".into();
                rec.version += 1;
                store
                    .append(&[crate::task_graph::record(&rec).unwrap()])
                    .unwrap();
            }
            Other::Ended => {
                let runs = a.core.kernel.tasks(None).unwrap();
                let run = (runs.iter())
                    .find(|e| crate::task_graph::of_session(&e.session_id) == other)
                    .unwrap();
                a.core.kernel.cancel_execution(&run.id, "test").unwrap();
            }
            Other::Begun => drop(a.start("Check the bollards on both quays")),
        }
    }
}

/// The other live runs are those that were there before Jev was asked, each as it was: one that changed, ended or began
/// while he was, may be what the words were for, and Jev has not said that it is not. Then the card, whether or not there
/// is anything from outside.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_changes_while_jev_is_asked_keeps_the_card() {
    for report in [true, false] {
        for what in Other::ALL {
            let a = Asked::new().await;
            let other = a.start(STORE);
            (a.jev).script_when(STORE, None, change(), sure("other"));
            (a.jev).script_when(
                "Check the bollards on both quays",
                None,
                change(),
                sure("other"),
            );
            if report {
                hears_from_outside(&a, true).await;
            }
            let before = a.task();
            a.jev.hold_when("task_objective");
            let calls = vec![a.call("widens")];
            let turn = a.says(owner(), ADDS, (&a.run, "adds"), calls);
            let meanwhile = async {
                comes("Jev is asked of the run", || !words_asked(&a).is_empty()).await;
                what.befalls(&a, &other);
                loop {
                    a.jev.release();
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            };
            let res = tokio::select! {
                res = turn => res,
                () = meanwhile => unreachable!(),
            };
            let made = what == Other::Same;
            assert_eq!(res.awaiting_confirm.is_none(), made, "{what:?} {report}");
            assert_eq!(a.task().objective != before.objective, made, "{what:?}");
        }
    }
}

/// A run that ended after he wrote may be the one he meant, though it is live no more by the time Jev is asked: it is among
/// the others then. One that had ended before he wrote is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_ended_after_he_wrote_is_still_one_he_may_have_meant() {
    let a = Asked::new().await;
    let (before, after) = (a.start(STORE), a.start("Check the bollards"));
    Other::Ended.befalls(&a, &before);
    let at = theseus_protocol::now_unix_ms();
    comes("the next millisecond", || {
        theseus_protocol::now_unix_ms() > at
    })
    .await;
    let res = submit(&a.core, owner(), ADDS, Some(&a.session)).await;
    Other::Ended.befalls(&a, &after);
    let ex = crate::exchange::exchange(&a.core.store, &res.turn_id).unwrap();
    let node = ex.unwrap().ask.unwrap();
    let rec = a
        .core
        .store
        .get_session::<crate::session::SessionRecord>(&a.session);
    let execution = rec.unwrap().unwrap().execution_id.unwrap();
    let others = rivals(&a.core.store, &a.core.kernel, &execution, (&node, &a.run)).unwrap();
    assert_eq!(others.len(), 1, "{others:?}");
    assert!(!others[&after].1, "it is live no more");
}

/// The same between the gate and the change: the call finds the other runs as they were asked beside, under the task's
/// lock, or changes nothing and spends nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_run_that_changes_before_the_lock_keeps_the_task_as_it_was() {
    // One that begins takes the plan's lock, which the call holds by then: it is before the gate's or after the change.
    for what in [Other::Same, Other::Changed, Other::Ended] {
        let a = Asked::new().await;
        let other = a.start(STORE);
        (a.jev).script_when(STORE, None, change(), sure("other"));
        hears_from_outside(&a, true).await;
        let before = a.task();
        let held = a.core.store.lock_task(&a.run);
        let turn = a.says(owner(), ADDS, (&a.run, "adds"), vec![a.call("widens")]);
        let meanwhile = async {
            comes("the run at the task's lock", || {
                a.core.store.task_writers_waiting() > 0
            })
            .await;
            what.befalls(&a, &other);
            drop(held);
        };
        let (res, ()) = tokio::join!(turn, meanwhile);
        assert_eq!(res.awaiting_confirm, None, "the gate had let it run");
        let made = what == Other::Same;
        assert_eq!(a.task().objective != before.objective, made, "{what:?}");
        assert_eq!(a.told().len(), usize::from(made), "{what:?}");
        for (_, n) in a.core.store.session_nodes(&a.session).unwrap() {
            let spent = receipt(&a.core.store, &n.id).unwrap().is_some();
            assert!(made || !spent, "{what:?}: nothing spent");
        }
    }
}

/// Him, in his direct chat.
fn him() -> Client {
    Client::new("discord#1", Surface::Discord)
}

/// The everyday shape, nothing planted: in his direct chat, with memory live, he asks for a task; the conversation's model
/// starts it with a brief of its own that quotes his message for its goal; and his next message is about it. With a note
/// recalled in both turns, his words are added at once and he is told in the chat, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn in_his_chat_a_task_that_quotes_him_takes_his_next_words_with_a_notice() {
    let mut a = Asked::in_his_chat();
    remembers(&a, Note::Reply);
    let asked = "Write down the state of the moorings on both quays, please.";
    let start = json!({
        "title": "Moorings", "brief": "Survey each mooring and list its state, in the words of the harbour book.",
        "start_after": "2h",
        "arrangement": {"pieces": [{"quote": "the state of the moorings on both quays", "role": "objective"}]},
    });
    a.model.next(&a.session, vec![start], None);
    let first = submit(&a.core, him(), asked, Some(&a.session)).await;
    assert!(recalled(&a, &first.turn_id) > 0, "a note was recalled");
    let runs = a.core.kernel.tasks(None).unwrap();
    assert_eq!(runs.len(), 1, "the model started it");
    a.run = crate::task_graph::of_session(&runs[0].session_id);
    let before = a.task();
    assert_eq!(before.objective, asked, "its goal is his message, whole");
    assert!(!crate::started::by_owner(
        &a.core.store,
        &runs[0].session_id
    ));

    let res = a
        .says(him(), ADDS, (&a.run, "adds"), vec![a.call("widens")])
        .await;
    assert!(recalled(&a, &res.turn_id) > 0, "a note was recalled");
    assert_eq!(res.awaiting_confirm, None, "{:?}", proposed(&a.core));
    assert!(proposed(&a.core).is_empty(), "nothing waited");
    assert_eq!(a.task().objective, format!("{asked}; {ADDS}"));
    let seen = words_asked(&a);
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].contains("Moorings"), "no title: {}", seen[0]);
    let told = a.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].said().contains(ADDS));
    assert!(told[0].post.is_some(), "told where he speaks");
}

/// The notice as the list of what changed holds it, and as its message is posted to him.
fn notice(a: &Asked) -> [String; 2] {
    let told = a.told()[0].clone();
    let posted = crate::project::asked::undo_body(&told);
    let posted = posted["text"].as_str().expect("its text").to_string();
    [told.said(), posted]
}

/// The excerpt as it is shown is checked: a value that only the cut's ellipsis completes is not shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_short_secret_the_cuts_ellipsis_completes_is_left_out() {
    let lead: String = "also check the lamps "
        .repeat(8)
        .chars()
        .take(156)
        .collect();
    let said = format!("{lead}7306 and then the bollards");
    let value = "7306\u{2026}";
    assert!(value.len() < 8, "too short to be masked");
    let board = crate::secrets::SecretBoard::empty();
    board.hold("shed_pin", crate::secrets::Secret::new(value.into()));
    let a = Asked::new().await;
    a.says(owner(), &said, (&a.run, "adds"), vec![a.call("widens")])
        .await;
    assert!(a.task().objective.ends_with(&said), "the change applies");
    for told in notice(&a) {
        assert!(!told.contains(value), "{told}");
        assert!(told.contains("changed by your own words"), "{told}");
    }
}

/// The task's title is copied into the notice, and a short value in it is left out of what is posted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_short_secret_in_the_title_is_left_out_of_the_notice() {
    let a = Asked::new().await;
    let before = a.task();
    let value: String = before
        .title
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let value = before.title.split_whitespace().last().unwrap_or(&value);
    assert!(value.len() < 8, "too short to be masked: {value}");
    let board = crate::secrets::SecretBoard::empty();
    board.hold("shed_pin", crate::secrets::Secret::new(value.into()));
    let said = "the north quay only.";
    a.says(owner(), said, (&a.run, "adds"), vec![a.call("widens")])
        .await;
    assert!(a.task().objective.ends_with(said), "the change applies");
    let [_, posted] = notice(&a);
    assert!(!posted.contains(value), "{posted}");
    assert!(posted.contains("[left out]"), "{posted}");
    assert!(posted.contains("changed by your own words"), "{posted}");
    // The title stands under the notice too, in the question's menu.
    let mut change = a.told()[0].clone();
    change.asks = vec![theseus_protocol::help::PlanAsk {
        task: before.id.clone(),
        seen: String::new(),
        title: before.title.clone(),
        choices: Vec::new(),
        answered: None,
    }];
    let body = crate::project::asked::undo_body(&change);
    assert!(!body["text"].as_str().unwrap().contains(value), "{body}");
    assert!(!body["asks"].to_string().contains(value), "{body}");
}

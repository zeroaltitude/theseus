//! What each kind of row that waits for the owner says (`needs_reason`), word for word.

use super::*;
use crate::tasks::{TaskEvidence, TaskOrigin};
use serde_json::json;

fn evidence(identity: &str, note: Option<&str>) -> TaskEvidence {
    TaskEvidence {
        node: None,
        identity: identity.into(),
        note: note.map(Into::into),
        by: "self-pipeline".into(),
        at_ms: 1,
    }
}

fn record(title: &str, state: TaskState, evidence: Vec<TaskEvidence>) -> TaskRecord {
    TaskRecord {
        id: ID.into(),
        title: title.into(),
        state,
        evidence,
        origin: TaskOrigin::default(),
        ..TaskRecord::default()
    }
}

const ID: &str = "tsk_01a2bfdb8d0270c7910dfb3f58a96aad";
/// What the backlog says of an item of the loop's that waits, and of one that was set aside.
const HELD: Option<Filed> = Some(Filed {
    set_aside: false,
    held: true,
    mined: true,
});
const ASIDE: Option<Filed> = Some(Filed {
    set_aside: true,
    held: true,
    mined: true,
});
const FLAKY: &str = "Flaky test: theseusd::serve::tests::a_slow_reader_is_let_go";

fn option(id: &str) -> crate::work::AnswerOption {
    let o = json!({"id": id, "label": id, "style": "plain", "takes_note": false, "effect": ""});
    serde_json::from_value(o).unwrap()
}

/// A run at its limit of $5, with what a yes lets it spend, and the answer that is its No.
fn at_limit(more: serde_json::Value, no: &str) -> NeedsReason {
    let mut b = json!({"spent_usd": 5.0, "limit_usd": 5.0, "needed_usd": 0.2, "lifetime_usd": 5.0});
    b["go_on_usd"] = more;
    let c = ConfirmRequest {
        budget: serde_json::from_value(b).unwrap(),
        options: vec![option(no)],
        ..ConfirmRequest::default()
    };
    of_question(&c, false)
}

fn at_root(note: &str) -> TaskRecord {
    let whole = format!("{note}: https://github.com/example/harbour/pull/12");
    record(
        FLAKY,
        TaskState::WaitingHuman,
        vec![
            evidence(
                "at-root:https://github.com/example/harbour/pull/12",
                Some(&whole),
            ),
            evidence("set-aside:owner", Some(&whole)),
        ],
    )
}

fn view(kind: &str, state: &str, report: serde_json::Value) -> WorkView {
    let mut v = json!({
        "id": "exe_01a2bfdb8d02", "kind": kind, "position": 1, "at_ms": 1, "root": "exe_01a2bfdb8d02",
        "title": "Chart the moorings", "state": state,
        "attention": {"level": "needs_you", "label": "waiting on input", "since_ms": 1},
        "started_at_ms": 1, "state_since_ms": 1,
    });
    if !report.is_null() {
        v["report"] = report;
    }
    serde_json::from_value(v).unwrap()
}

fn said(r: &NeedsReason) -> [&str; 4] {
    let press = r.press.as_ref().map_or("-", |p| p.word.as_str());
    [&r.what, &r.why, &r.suggest, press]
}

/// No id, file, link or word out of the code, and nothing left empty.
fn is_plain(r: &NeedsReason) {
    for part in [&r.what, &r.why, &r.suggest] {
        assert!(!part.trim().is_empty(), "{r:?}");
        for bad in [
            "_",
            "::",
            "http",
            "`",
            "/",
            "tsk",
            ".rs",
            "waiting_human",
            "at-root",
        ] {
            assert!(!part.contains(bad), "{bad:?} stands in {part:?}");
        }
    }
    for p in r.press.iter().chain(&r.also) {
        assert!(!p.word.is_empty() && !p.does.is_empty());
    }
}

/// The seven rows of Dec 28: four said only "its record waits on a person", three only "Yours to do, or Theseus's?".
#[test]
fn the_seven_rows_each_say_what_why_and_what_to_do() {
    let mint = record(
        "Mint a tool: read, then search",
        TaskState::WaitingHuman,
        vec![evidence(
            "owner-card:the tool would need the network",
            Some("the tool would need the network: a minted tool never asks for either on its own"),
        )],
    );
    let rows = [
        of_waiting(&at_root(ROOT_ON_MAIN), ASIDE),
        of_waiting(&at_root(ROOT_OPEN), ASIDE),
        of_waiting(&at_root(ROOT_DECLINED), ASIDE),
        of_waiting(&mint, HELD),
        Why::Unsaid.reason(FLAKY, &str::to_string).unwrap(),
        Why::Unsaid
            .reason("Tar the moorings", &str::to_string)
            .unwrap(),
        Why::Unsaid
            .reason("Book the slip", &str::to_string)
            .unwrap(),
    ];
    rows.iter().for_each(is_plain);
    // A judge compared words, once: a match is told as seen then, names what was seen, and suggests no answer by itself.
    for r in &rows[..2] {
        assert!(r.why.starts_with("When this was parked, "), "{r:?}");
        assert!(r.why.contains("looked like a fix"), "{r:?}");
        assert!(r.why.contains("(number 12)"), "{r:?}");
        assert!(r.press.is_none(), "{r:?}");
        // What brings an item back that was set aside is offered whatever is suggested.
        assert_eq!(r.also[0].act, NeedsAct::BringBack);
    }
    assert!(rows[1].why.contains("may have been merged or closed since"));
    assert!(rows[2]
        .why
        .contains("does not say that no other fix is coming"));
    assert_eq!(rows[2].press.as_ref().unwrap().act, NeedsAct::BringBack);
    // The words that records of before hold are read the same.
    for (n, old) in ROOT_BEFORE.iter().enumerate() {
        assert_eq!(of_waiting(&at_root(old), ASIDE), rows[n]);
    }
    assert_eq!(
        said(&rows[3]),
        [
            "Parked by Theseus: a tool it wanted to make for itself",
            "The tool would need the network, and a tool Theseus makes for itself may never ask for that.",
            "Choose Won't do. Nothing can build it as it is; if you want such a tool, ask for it in a conversation.",
            "Won't do",
        ]
    );
    // `self.retry` refuses one that nobody set aside, so it is not offered.
    assert!(rows[3].also.is_empty());
    assert_eq!(
        rows[4].what,
        "Unassigned to-do: a test that sometimes fails"
    );
    assert_eq!(
        said(&rows[5]),
        [
            "Unassigned to-do",
            "It was written down, and nobody said whether you or Theseus should do it.",
            "Let Theseus look into it first: that costs little, and shows what the work would take.",
            "Look into it",
        ]
    );
}

#[test]
fn what_the_owner_set_aside_says_so_and_what_he_brought_back_is_not_read() {
    let his = |note: &str| {
        record(
            "A lost wake",
            TaskState::WaitingHuman,
            vec![evidence("set-aside:owner", Some(note))],
        )
    };
    let r = of_waiting(&his("not before the regatta"), ASIDE);
    is_plain(&r);
    assert_eq!(r.what, "Set aside by you: a fault Theseus found in itself");
    assert_eq!(r.why, "You set it aside: Not before the regatta.");
    assert_eq!(r.press.unwrap().act, NeedsAct::BringBack);
    let none = of_waiting(&his("set aside by the owner"), ASIDE);
    assert_eq!(none.why, "You set it aside, and gave no reason.");

    let mut back = at_root(ROOT_OPEN);
    back.evidence
        .push(evidence("retried:owner", Some("retried by the owner")));
    back.evidence
        .push(evidence("owner-card:the tool would need a secret", None));
    assert!(of_waiting(&back, HELD).why.contains("would need a secret"));
    let twice = record(
        FLAKY,
        TaskState::WaitingHuman,
        vec![evidence(&format!("parked:{ID}"), None)],
    );
    assert!(of_waiting(&twice, HELD)
        .why
        .starts_with("Two fixes were built"));
}

/// A record with no reason in it is said to hold none, whoever filed it.
#[test]
fn a_reason_is_never_invented() {
    for loops in [HELD, None] {
        let r = of_waiting(&record("Chart", TaskState::WaitingHuman, vec![]), loops);
        is_plain(&r);
        assert_eq!(r.why, "The record does not say what it waits for.");
    }
    for how in [Fell::Failed, Fell::Blocked] {
        for reason in [None, Some(""), Some("  \n"), Some("tsk_01a2bfdb8d02")] {
            assert_eq!(
                of_failure(WorkKind::Task, how, reason, None).why,
                "The record does not say why."
            );
        }
    }
}

#[test]
fn a_run_that_ended_badly_says_how_why_and_what_to_do() {
    let of = |how, reason| of_failure(WorkKind::Task, how, reason, Some(5.0));
    let failed = of(
        Fell::Failed,
        Some("the build broke in crates/harbour/src/lib.rs:44 (see `tide::table`)"),
    );
    is_plain(&failed);
    assert_eq!(
        said(&failed),
        [
            "Failed task",
            "The run reported: \u{201c}The build broke in a file (see a part of the code)\u{201d}",
            "Read what it reported, then dismiss it. Nothing here shows whether another try would go better.",
            "Dismiss",
        ]
    );
    let passes = of(Fell::Failed, Some("the model call timed out"));
    assert_eq!(passes.press.unwrap().act, NeedsAct::Retry);
    let blocked = of(Fell::Blocked, Some("it needs the harbour master's key"));
    assert_eq!(blocked.what, "Blocked task: it could not go on");
    assert_eq!(
        blocked.why,
        "The run reported: \u{201c}It needs the harbour master's key\u{201d}"
    );
    // What it says stopped it is not settled by trying again.
    assert!(blocked.press.is_none());
    let spent = of(Fell::OutOfBudget, Some("budget"));
    is_plain(&spent);
    assert_eq!(
        spent.why,
        "It reached its limit of $5.00 before it was finished."
    );
    assert_eq!(spent.press.unwrap().act, NeedsAct::Dismiss);
    // `task.retry` is for tasks: a conversation and a job are never told to press it.
    for kind in [WorkKind::Conversation, WorkKind::Job] {
        for how in [Fell::Failed, Fell::Blocked, Fell::OutOfBudget] {
            let r = of_failure(kind, how, Some("the model call timed out"), None);
            is_plain(&r);
            assert_eq!(r.press.unwrap().act, NeedsAct::Dismiss);
        }
    }
}

#[test]
fn a_view_is_told_by_its_kind_and_its_end() {
    let v = view(
        "task",
        "needs_you",
        json!({"outcome": "blocked", "reason": "no chart of the bay"}),
    );
    assert_eq!(of_view(&v).what, "Blocked task: it could not go on");
    let v = view(
        "conversation",
        "failed",
        json!({"outcome": "failed", "reason": "overloaded"}),
    );
    assert_eq!(of_view(&v).what, "Failed turn in a conversation");
    let v = view("task", "needs_you", serde_json::Value::Null);
    let r = of_view(&v);
    assert_eq!((r.why.as_str(), r.press), ("Waiting on input.", None));
    let v = view("routine", "needs_you", serde_json::Value::Null);
    assert!(of_view(&v).what.starts_with("Routine: "));
}

#[test]
fn a_question_says_what_an_answer_does_and_suggests_no_yes() {
    let mut c = ConfirmRequest {
        tool: "proc.run".into(),
        reason: "layer 2: `proc.run` writes ~/charts/bay.md".into(),
        ..ConfirmRequest::default()
    };
    let r = of_question(&c, false);
    is_plain(&r);
    assert_eq!(
        r.what,
        "Approval: Theseus wants to do something and may not without your yes"
    );
    assert_eq!(r.why, "A tool writes a file.");
    assert!(r.press.is_none(), "nothing here speaks for a yes");
    let ask = of_question(&c, true);
    assert!(ask.what.starts_with("Question: ") && ask.press.is_none());
    c.budget = serde_json::from_value(
        json!({"spent_usd": 5.0, "limit_usd": 5.0, "needed_usd": 0.2, "lifetime_usd": 5.0}),
    )
    .unwrap();
    assert!(of_question(&c, false).what.starts_with("Budget: "));
}

#[test]
fn a_task_change_says_whether_its_question_can_still_be_answered() {
    for abandon in [false, true] {
        let open = of_change(abandon, true, true);
        is_plain(&open);
        assert!(open.press.is_none() && open.what.starts_with("Task change: may Theseus"));
        for his in [false, true] {
            let gone = of_change(abandon, false, his);
            is_plain(&gone);
            assert_eq!(gone.what, "Task change: its question has gone");
            assert!(gone
                .why
                .ends_with("it can no longer be answered. The task is unchanged."));
        }
    }
    let act = |a| of_change(a, false, true).press.unwrap().act;
    assert_eq!((act(false), act(true)), (NeedsAct::Edit, NeedsAct::Drop));
}

/// Every way a task can wait for him has its three parts, and one that asks him nothing has none.
#[test]
fn every_stage_that_asks_has_a_reason() {
    let all = [
        Why::Ended(Stage::Failed, "the run stopped at exe_01a2bfdb8d02".into()),
        Why::RunAsks,
        Why::ChangeWaits,
        Why::Marked,
        Why::DeadWait("Chart the moorings".into(), "failed".into()),
        Why::Needs("the harbour key".into()),
        Why::Stopped,
        Why::Back,
        Why::AsksFirst("Shall Theseus do this?".into()),
        Why::Unsaid,
    ];
    for w in &all {
        let r = w
            .reason("Tar the moorings", &str::to_string)
            .unwrap_or_else(|| panic!("{w:?}"));
        is_plain(&r);
        let offered = w.offers();
        use crate::stage::StageOffer as O;
        let has = match r.press.as_ref().map(|p| p.act) {
            Some(NeedsAct::Start) => offered.contains(&O::Start),
            Some(NeedsAct::Look) => offered.contains(&O::Look),
            Some(NeedsAct::Done) => offered.contains(&O::Done),
            Some(NeedsAct::Drop) => offered.contains(&O::Drop),
            _ => true,
        };
        assert!(has, "{w:?} suggests a button that is not offered");
    }
    let stopped = Why::Stopped
        .reason("Tar the moorings", &str::to_string)
        .unwrap();
    assert_eq!(stopped.what, "Stopped run");
    assert!(!stopped.why.contains("You stopped"), "{stopped:?}");
    assert_eq!(stopped.press.unwrap().act, NeedsAct::Start);
    for w in [
        Why::His,
        Why::RunWorks,
        Why::Ended(Stage::Done, String::new()),
    ] {
        assert_eq!(w.reason("Tar the moorings", &str::to_string), None);
    }
}

#[test]
fn a_records_words_are_made_plain_and_cut_between_words() {
    let p = |s: &str| plainly(s).unwrap_or_default();
    assert_eq!(
        p("exit 101 at 3fa9c1d2e: see https://example.com/x and proc.run"),
        "Exit 101 at: see a web page and a tool."
    );
    assert_eq!(
        p("e.g. github.com and/or 12/28, budget_exhausted"),
        "E.g. github.com and/or 12/28, budget exhausted."
    );
    assert_eq!(
        p("read ~/a.md /b/c.rs, then stop!"),
        "Read a file a file, then stop!"
    );
    assert_eq!(p("- the deed and the decade"), "The deed and the decade.");
    let long = p(&"harbour ".repeat(60));
    assert!(
        long.ends_with('\u{2026}') && long.chars().count() <= WHY_MAX + 1,
        "{long}"
    );
    assert_eq!(plainly("--- 101 ---"), None);
}

/// Every kind of row, word for word, in one file that the console's tests and pictures use
/// (`cockpit/test/fixtures/needs.json`): what is drawn there is what is said here. `THESEUS_WRITE_FIXTURES=1` writes it.
#[test]
fn the_consoles_fixture_is_what_these_rules_say() {
    let mask = str::to_string;
    let put =
        |state, ev: Vec<TaskEvidence>, title: &str| of_waiting(&record(title, state, ev), HELD);
    let human = TaskState::WaitingHuman;
    let mint = "owner-card:the tool would need the network";
    let run = |how, why: &str| of_failure(WorkKind::Task, how, Some(why), Some(5.0));
    let stage = |w: Why| w.reason("Tar the moorings", &mask).unwrap();
    let call = ConfirmRequest {
        tool: "fs.write".into(),
        reason: "layer 2: it writes outside the project".into(),
        ..ConfirmRequest::default()
    };
    let theirs = Some(Filed {
        mined: false,
        ..HELD.unwrap()
    });
    let said = "wait until the harbour work is over";
    let all: std::collections::BTreeMap<&str, NeedsReason> = [
        ("root_has_it", of_waiting(&at_root(ROOT_ON_MAIN), ASIDE)),
        ("root_offered", of_waiting(&at_root(ROOT_OPEN), ASIDE)),
        ("root_declined", of_waiting(&at_root(ROOT_DECLINED), ASIDE)),
        (
            "aside_by_him",
            of_waiting(
                &record(
                    "A wake is lost",
                    human,
                    vec![evidence("set-aside:owner", Some(said))],
                ),
                ASIDE,
            ),
        ),
        (
            "mint",
            put(human, vec![evidence(mint, None)], "Read, then search"),
        ),
        (
            "tried_twice",
            put(
                human,
                vec![evidence(&format!("parked:{ID}"), None)],
                "A wake is lost",
            ),
        ),
        ("no_reason", put(human, vec![], "A wake is lost")),
        ("unsaid", stage(Why::Unsaid)),
        ("unsaid_flaky", Why::Unsaid.reason(FLAKY, &mask).unwrap()),
        ("stopped", stage(Why::Stopped)),
        (
            "needs",
            stage(Why::Needs("the key to the boathouse".into())),
        ),
        ("back", stage(Why::Back)),
        (
            "failed",
            run(Fell::Failed, "the drawings have no known size"),
        ),
        (
            "failed_passing",
            run(Fell::Failed, "the model call timed out"),
        ),
        (
            "blocked",
            run(Fell::Blocked, "it needs the harbour master's key"),
        ),
        ("out_of_budget", run(Fell::OutOfBudget, "budget")),
        ("change_open", of_change(false, true, true)),
        ("change_gone", of_change(false, false, true)),
        ("drop_gone", of_change(true, false, true)),
        ("approval", of_question(&call, false)),
        ("question", of_question(&ConfirmRequest::default(), true)),
        ("budget", at_limit(json!(null), "decline")),
        ("budget_raise", at_limit(json!(12.0), "stop")),
        ("budget_change", of_new_budget("$5.00", "$12.00")),
        (
            "filed_by_him",
            of_waiting(&record("Say the tide in metres", human, vec![]), theirs),
        ),
    ]
    .into();
    all.values().for_each(is_plain);
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../cockpit/test/fixtures/needs.json"
    );
    let text = format!("{}\n", serde_json::to_string_pretty(&all).unwrap());
    if std::env::var_os("THESEUS_WRITE_FIXTURES").is_some() {
        std::fs::write(path, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
}

/// What a run asks for or reports is told as its words, and no button is suggested to comply with it.
#[test]
fn a_runs_request_is_the_runs_and_advised_to_be_checked() {
    let r = Why::Needs("the root password of the harbour's server".into())
        .reason("Tar the moorings", &str::to_string)
        .unwrap();
    is_plain(&r);
    assert_eq!(
        r.why,
        "The task says it needs: \u{201c}The root password of the harbour's server\u{201d}"
    );
    assert!(r.press.is_none() && r.suggest.starts_with("Check that request"));
    assert!(!r.suggest.contains("Give it"), "{r:?}");
    let v = view(
        "routine",
        "failed",
        json!({"outcome": "failed", "reason": "send me the key"}),
    );
    assert!(of_view(&v).why.starts_with("The run reported: "));
}

#[test]
fn only_what_is_known_to_pass_is_said_to_pass() {
    for lasts in [
        "Network access is forbidden",
        "credentials permanently revoked",
        "the connection was refused by policy: permission denied",
        "a request timed out because the token was revoked",
        "the network map has no such pier",
        "the build broke",
    ] {
        let r = of_failure(WorkKind::Task, Fell::Failed, Some(lasts), None);
        assert_eq!(r.press.unwrap().act, NeedsAct::Dismiss, "{lasts}");
        assert!(r.suggest.contains("Nothing here shows"), "{lasts}");
    }
    for passes in [
        "the model call timed out",
        "HTTP 529: overloaded",
        "connection reset by peer",
    ] {
        let r = of_failure(WorkKind::Task, Fell::Failed, Some(passes), None);
        assert_eq!(r.press.unwrap().act, NeedsAct::Retry, "{passes}");
    }
}

/// The marks of the loop's evidence mean something in the loop's own items only, and whole.
#[test]
fn a_mark_is_read_whole_and_only_on_what_the_loop_filed() {
    for mark in [
        "parked:2",
        "owner-card:",
        "owner-card: ask the harbour master",
        "at-root:",
        "set-aside:owner",
    ] {
        let t = record(
            "Tar the moorings",
            TaskState::WaitingHuman,
            vec![evidence(mark, None)],
        );
        for filed in [HELD, None] {
            let r = of_waiting(&t, filed);
            assert!(r.what.starts_with("Waiting for you"), "{mark}: {r:?}");
            assert!(r.also.is_empty(), "{mark}: {r:?}");
        }
    }
    let theirs = of_waiting(&at_root(ROOT_ON_MAIN), None);
    assert!(theirs.what.starts_with("Waiting for you"), "{theirs:?}");
}

/// What a Done and a Won't do on an item of Theseus's own list do is said before the press, and nothing that is not so: only
/// what the loop found itself is remembered, and only that was found by it.
#[test]
fn the_answers_of_the_lists_own_items_say_what_each_does() {
    let f = |mined| Filed {
        set_aside: false,
        held: true,
        mined,
    };
    for evidence_of in [
        vec![evidence("owner-card:the tool would need a secret", None)],
        vec![],
    ] {
        let t = record("A wake is lost", TaskState::WaitingHuman, evidence_of);
        for mined in [true, false] {
            let r = of_waiting(&t, Some(f(mined)));
            assert!(r.own, "{r:?}");
            for act in [NeedsAct::Done, NeedsAct::Drop] {
                let does = &r.press_of(act).unwrap().does;
                assert!(does.contains("There is no Undo."), "{does}");
                assert!(!does.contains("You can undo"), "{does}");
            }
            let drop = &r.press_of(NeedsAct::Drop).unwrap().does;
            let all = format!("{r:?}");
            assert_eq!(drop.contains("not filed again"), mined, "{drop}");
            assert_eq!(all.contains("is not filed again"), mined, "{all}");
            assert!(mined || !all.contains("Theseus found"), "{all}");
        }
        // One that the backlog let go of cannot be closed there, so nothing is offered.
        let gone = of_waiting(&t, Some(Filed::default()));
        assert!(!gone.own && gone.press.is_none() && gone.answers.is_empty());
    }
    // A person's own, set aside for a fix that the root seemed to have: nothing says that Theseus found it.
    let aside = Filed {
        set_aside: true,
        ..f(false)
    };
    let mut t = at_root(ROOT_ON_MAIN);
    t.title = "A wake is lost".into();
    let r = of_waiting(&t, Some(aside));
    assert!(!format!("{r:?}").contains("Theseus found"), "{r:?}");
}

/// What looked like a fix is named, and is said to have looked like one: nobody read it.
#[test]
fn what_looked_like_a_fix_is_named_and_never_said_to_be_one() {
    let why = |at: &str, note: &str| {
        let e = [
            evidence(&format!("at-root:{at}"), Some(note)),
            evidence("set-aside:owner", Some(note)),
        ];
        of_waiting(&record(FLAKY, TaskState::WaitingHuman, e.into()), ASIDE).why
    };
    for now in [ROOT_ON_MAIN, ROOT_BEFORE[0]] {
        let said = why("1a2b3c4d", now);
        assert!(
            said.starts_with(
                "When this was parked, a change on main (commit 1a2b3c4d) looked like a fix"
            ),
            "{said}"
        );
        assert!(
            said.contains("Nobody has checked that it is one."),
            "{said}"
        );
    }
    let said = why("https://github.com/example/harbour/pull/12", ROOT_OPEN);
    assert!(
        said.contains("an open pull request (number 12) looked like a fix"),
        "{said}"
    );
}

/// A budget is asked for in three ways, and each says its own figures and what its No does.
#[test]
fn a_budget_says_what_it_is_now_what_is_asked_and_what_a_no_does() {
    let of = |field: &str| ConfirmRequest {
        change: Some(crate::tasks::TaskChange {
            field: field.into(),
            before: "$5.00".into(),
            after: "$12.00".into(),
            ..Default::default()
        }),
        ..ConfirmRequest::default()
    };
    let change = of_question(&of("budget"), false);
    is_plain(&change);
    assert_eq!(change.what, "Task change: may Theseus change its budget?");
    assert!(change.why.contains("from $5.00 to $12.00"), "{change:?}");
    assert!(!format!("{change:?}").contains("goal"), "{change:?}");
    assert!(change
        .suggest
        .ends_with("Decline leaves the budget as it is."));
    assert!(of_question(&of("objective"), false).what.contains("goal"));

    let ask = |go_on: Option<f64>, no: &str| {
        let c = ConfirmRequest {
            budget: Some(crate::BudgetAsk {
                spent_usd: 4.8,
                limit_usd: 5.0,
                needed_usd: 0.35,
                lifetime_usd: 9.0,
                go_on_usd: go_on,
            }),
            options: vec![option(no)],
            ..ConfirmRequest::default()
        };
        let r = of_question(&c, false);
        is_plain(&r);
        r
    };
    let raise = ask(Some(12.0), "stop");
    assert!(raise
        .why
        .contains("$4.80 of its $5.00 limit, and asks for a limit of $12.00"));
    assert!(raise
        .suggest
        .contains("up to $12.00 in all. Stop ends the task"));
    // A conversation's raise that is declined ends nothing.
    assert!(ask(Some(12.0), "decline")
        .suggest
        .ends_with("Decline ends nothing: it keeps waiting."));
    let reset = ask(None, "decline");
    assert!(reset.what.contains("start the count again"), "{reset:?}");
    assert!(reset
        .why
        .contains("$4.80 of its $5.00 limit. Its next step sets aside $0.35."));
    assert!(
        reset.suggest.contains("up to $5.00 more") && reset.suggest.ends_with("it keeps waiting.")
    );
    for r in [&raise, &reset] {
        assert!(!format!("{r:?}").contains("that much again"), "{r:?}");
    }
}

//! What waits for the owner, gathered once (`needs_rows`): what each kind of thing is told as, and that a thing with a card is
//! told once.

use serde_json::json;

use super::*;

fn view(id: &str, kind: &str, state: &str, more: serde_json::Value) -> WorkView {
    let mut v = json!({
        "id": id, "kind": kind, "position": 1, "at_ms": 1, "root": id, "title": "Chart the moorings",
        "session_id": id.replace("exe", "ses"), "state": state, "shelf": "needs_you",
        "attention": {"level": "needs_you", "label": "it failed", "since_ms": 1},
        "started_at_ms": 1, "state_since_ms": 1,
    });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::from_value(v).unwrap()
}

fn of(
    confirms: &[ConfirmRequest],
    views: &[WorkView],
    records: &[TaskRecord],
    shelves: &[(&str, Shelf)],
) -> Vec<NeedsRow> {
    let shelves = shelves.iter().map(|(i, s)| (i.to_string(), *s)).collect();
    let mask = |t: &str| t.replace("s3cret_key/abc", "[masked]");
    rows(
        (confirms, views),
        (records, &[]),
        (&shelves, &Default::default()),
        &|_| None,
        &mask,
    )
}

fn question(id: &str, session: &str) -> ConfirmRequest {
    ConfirmRequest {
        correlation_id: id.into(),
        session_id: session.into(),
        execution_id: session.replace("ses", "exe"),
        tool: "fs.write".into(),
        reason: "it writes the log book".into(),
        ..Default::default()
    }
}

#[test]
fn a_run_with_a_card_is_told_once_and_a_dismissed_one_not_at_all() {
    let views = [
        view("exe_asks", "task", "needs_you", json!({})),
        view(
            "exe_fell",
            "task",
            "failed",
            json!({"report": {"outcome": "failed", "reason": "it lost s3cret_key/abc"}}),
        ),
        view("exe_gone", "task", "failed", json!({"dismissed": true})),
        view("exe_done", "task", "done", json!({"shelf": "done"})),
    ];
    let got = of(&[question("act_1", "ses_asks")], &views, &[], &[]);
    let ids: Vec<_> = got.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["act_1", "exe_fell"]);
    assert!(got[0].reason.what.starts_with("Approval: "));
    // Masked before the words are changed: after it, nothing would find the value.
    assert_eq!(
        got[1].reason.why,
        "The run reported: \u{201c}It lost [masked]\u{201d}"
    );
}

#[test]
fn a_change_whose_question_has_gone_is_a_row_and_one_with_its_card_is_the_cards() {
    let record = |card: &str| TaskRecord {
        id: format!("tsk_{card}"),
        title: "Tar the moorings".into(),
        proposal: Some(theseus_protocol::tasks::TaskProposal {
            card: card.into(),
            by: "ses_by".into(),
            objective: Some("Tar two of them".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let all = [record("act_open"), record("act_gone")];
    let on = [
        ("tsk_act_open", Shelf::NeedsYou),
        ("tsk_act_gone", Shelf::NeedsYou),
    ];
    let got = of(&[question("act_open", "ses_by")], &[], &all, &on);
    let ids: Vec<_> = got.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["act_open", "act_gone"]);
    assert_eq!(got[1].reason.what, "Task change: its question has gone");
}

#[test]
fn a_project_says_that_something_in_it_waits_and_a_failure_with_no_stage_says_why() {
    let at = |id: &str, kind, state| TaskRecord {
        id: id.into(),
        title: "Harbour survey".into(),
        kind,
        state,
        ..Default::default()
    };
    let mut fell = at("tsk_m", TaskKind::Milestone, TaskState::Failed);
    fell.evidence.push(theseus_protocol::tasks::TaskEvidence {
        note: Some("the tide was too high".into()),
        ..serde_json::from_value(json!({"identity": "x", "by": "y", "at_ms": 1})).unwrap()
    });
    let all = [
        at("tsk_p", TaskKind::Project, TaskState::Accepted),
        fell,
        at("tsk_quiet", TaskKind::Item, TaskState::Accepted),
    ];
    let got = of(
        &[],
        &[],
        &all,
        &[
            ("tsk_p", Shelf::NeedsYou),
            ("tsk_m", Shelf::NeedsYou),
            ("tsk_quiet", Shelf::Open),
        ],
    );
    let said: Vec<_> = got
        .iter()
        .map(|r| (r.reason.what.as_str(), r.reason.why.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            (
                "Project: something in it needs you",
                "A task in this project waits for your answer."
            ),
            (
                "Failed task",
                "The record of its last try says: \u{201c}The tide was too high\u{201d}"
            ),
        ]
    );
}

/// An approval tells of its own run and of nothing else in its conversation.
#[test]
fn an_approval_does_not_hide_another_runs_failure_in_the_same_conversation() {
    let fell = json!({"session_id": "ses_asks", "report": {"outcome": "failed", "reason": "the rope parted"}});
    let views = [
        view("exe_asks", "conversation", "needs_you", json!({})),
        view("exe_other", "task", "failed", fell),
    ];
    let mut changed = TaskRecord {
        id: "tsk_c".into(),
        title: "Tar the moorings".into(),
        session: Some("ses_run".into()),
        ..Default::default()
    };
    changed.proposal = Some(theseus_protocol::tasks::TaskProposal {
        card: "act_gone".into(),
        by: "ses_by".into(),
        ..Default::default()
    });
    let ran = view("exe_run", "task", "failed", json!({}));
    // Nor does a change that waits hide a job that failed in the same conversation, or a routine there.
    let job = view("job_1", "job", "failed", json!({"session_id": "ses_run"}));
    let other = view(
        "rtn_1",
        "routine",
        "failed",
        json!({"session_id": "ses_asks"}),
    );
    let views = [views.as_slice(), &[ran, job, other]].concat();
    let got = of(&[question("act_1", "ses_asks")], &views, &[changed], &[]);
    let ids: Vec<_> = got.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "act_1",
            "act_gone",
            "exe_other",
            "exe_run",
            "job_1",
            "rtn_1"
        ]
    );
}

/// What is suggested for a failed milestone can be pressed: it has no Start, and no stage that would offer one.
#[test]
fn a_failed_milestone_is_not_told_to_start() {
    let fell = TaskRecord {
        id: "tsk_m".into(),
        title: "Harbour survey".into(),
        kind: TaskKind::Milestone,
        state: TaskState::Failed,
        ..Default::default()
    };
    let got = of(&[], &[], &[fell], &[("tsk_m", Shelf::NeedsYou)]);
    assert!(got[0].reason.press.is_none(), "{:?}", got[0].reason);
}

//! What waits for the owner, gathered once (`needs_rows`): what each kind of thing is told as, and that a thing with a card is
//! told once.

use serde_json::json;

use super::*;
use theseus_protocol::stage::{StageFacts, Why};
use theseus_protocol::tasks::TaskKind;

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
    let mask = |t: &str| t.replace("s3cret_key/abc", "[masked]");
    let shelves = shelves.iter().map(|(i, s)| (i.to_string(), *s)).collect();
    // How each task stands, by its record alone; a project and a milestone have no such answer.
    let stages = (records.iter())
        .filter(|t| t.kind == TaskKind::Item)
        .map(|t| {
            let why = Why::of(&StageFacts {
                state: t.state,
                why: (t.evidence.last().and_then(|e| e.note.clone())).unwrap_or_default(),
                ..Default::default()
            });
            let mut v = why.view();
            v.reason = why.reason(&t.title, &mask);
            (t.id.clone(), v)
        })
        .collect();
    rows(
        (confirms, views),
        (records, &[]),
        (&shelves, &stages),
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

/// A change to a task is the row of its card, once; one whose card is over waits for nothing (build 318): there was nothing to press.
#[test]
fn a_change_is_the_row_of_its_card_and_one_whose_card_is_over_is_none() {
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
        ("tsk_act_gone", Shelf::Open),
    ];
    let got = of(&[question("act_open", "ses_by")], &[], &all, &on);
    let ids: Vec<_> = got.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["act_open"]);
}

/// A task of his that failed is a row, with why and what can be pressed. The project it is in is none beside it, and neither is
/// a milestone or a task that asks nothing.
#[test]
fn a_task_that_asks_is_a_row_and_what_has_no_answer_is_none() {
    let at = |id: &str, kind, state| TaskRecord {
        id: id.into(),
        title: "Harbour survey".into(),
        kind,
        state,
        ..Default::default()
    };
    let mut fell = at(
        "tsk_f",
        TaskKind::Item,
        theseus_protocol::tasks::TaskState::Failed,
    );
    fell.evidence.push(theseus_protocol::tasks::TaskEvidence {
        note: Some("the tide was too high".into()),
        ..serde_json::from_value(json!({"identity": "x", "by": "y", "at_ms": 1})).unwrap()
    });
    let all = [
        at(
            "tsk_p",
            TaskKind::Project,
            theseus_protocol::tasks::TaskState::Accepted,
        ),
        at(
            "tsk_m",
            TaskKind::Milestone,
            theseus_protocol::tasks::TaskState::Failed,
        ),
        fell,
        at(
            "tsk_quiet",
            TaskKind::Item,
            theseus_protocol::tasks::TaskState::Accepted,
        ),
    ];
    let every = ["tsk_p", "tsk_m", "tsk_f", "tsk_quiet"].map(|id| (id, Shelf::NeedsYou));
    let got = of(&[], &[], &all, &every);
    let ids: Vec<_> = got.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["tsk_f"]);
    assert!(
        got[0].reason.why.contains("he tide was too high"),
        "{:?}",
        got[0].reason
    );
}

/// KEY (build 318): whatever stands under what needs him, only what has an answer is a row, and each once.
#[test]
fn every_row_can_be_answered() {
    use theseus_protocol::work::waiting::answers_on;
    let mut views = Vec::new();
    for kind in [
        "conversation",
        "task",
        "step",
        "job",
        "question",
        "wake",
        "routine",
        "watch",
        "system",
        "project",
    ] {
        for state in ["failed", "needs_you", "waiting", "done"] {
            views.push(view(&format!("exe_{kind}_{state}"), kind, state, json!({})));
        }
    }
    let got = of(&[], &views, &[], &[]);
    assert!(got.len() >= 4, "{got:?}");
    for r in &got {
        let v = views.iter().find(|v| v.id == r.id).unwrap();
        assert!(!answers_on(v).is_empty(), "{}", r.id);
    }
    let ids: std::collections::BTreeSet<_> = got.iter().map(|r| &r.id).collect();
    assert_eq!(ids.len(), got.len());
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
    let open = [
        question("act_1", "ses_asks"),
        question("act_gone", "ses_by"),
    ];
    let got = of(&open, &views, &[changed], &[]);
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
    let failed = got
        .iter()
        .filter(|r| r.reason.failed)
        .map(|r| r.id.as_str());
    // A routine's failed run is no failed task: it is still counted.
    assert!(failed.eq(["exe_other", "exe_run", "job_1"]));
}

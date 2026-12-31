//! `look.work`'s review notes, played through the whole core (issue 28): the confirm list's bounded walk lists what the
//! walk of every session did, and a project view is read to a limit.

use serde_json::json;

use super::tests::{change, rig};
use super::tests_work_global::{conversation, said};
use crate::session::SessionRecord;

/// The confirm list walks the sessions that ask and no others, and lists what the walk of every session
/// did, in the same order: the most recently active session first.
#[tokio::test]
async fn the_confirm_list_reads_the_sessions_that_ask_in_the_order_it_always_did() {
    let r = rig();
    let sids = [
        r.session(),
        r.session(),
        r.session(),
        r.session(),
        r.session(),
    ];
    // Three of the five ask, in a different order from their keys; two never do.
    for (i, call) in [
        (3, change("lsp.enabled", json!(false))),
        (0, change("narrative", json!(true))),
        (2, change("kernel.daily_spend_ceiling_usd", json!(300))),
    ] {
        r.turn(&sids[i], call).await;
    }
    let listed = r.core.confirm_list().unwrap();
    assert_eq!(listed.len(), 3, "{listed:?}");
    // The reference: every session by activity, kept when it has a question.
    let mut all: Vec<SessionRecord> = r.core.store.live_sessions().unwrap();
    all.sort_by(|a, b| {
        b.last_active_ms
            .max(b.created_at_unix_ms)
            .cmp(&a.last_active_ms.max(a.created_at_unix_ms))
    });
    let want: Vec<String> = all
        .iter()
        .flat_map(|s| {
            listed
                .iter()
                .filter(|q| q.session_id == s.session_id)
                .map(|q| q.correlation_id.clone())
        })
        .collect();
    let got: Vec<String> = listed.iter().map(|q| q.correlation_id.clone()).collect();
    assert_eq!(got, want);
}

/// The project view is read to a limit: the newest are built and the older counted and said.
#[tokio::test]
async fn the_project_view_is_read_to_a_limit_and_says_how_many_older_it_left() {
    let r = rig();
    let here = conversation(&r).await;
    for i in 0..14 {
        r.core
            .project_create(
                &serde_json::from_value(json!({
                    "title": format!("Harbour survey {i:02}"), "objective": "Chart every mooring",
                    "acceptance": ["every mooring has a depth"],
                    "milestones": [{"title": "Outer harbour", "due": "in 30d"}],
                    "review": "none"
                }))
                .unwrap(),
                "the CLI",
            )
            .unwrap();
    }
    let (shown, older) = r.core.projects_upto(12).unwrap();
    assert_eq!((shown.len(), older), (12, 2));
    assert_eq!(
        r.core
            .project_list(&Default::default())
            .unwrap()
            .projects
            .len(),
        14,
        "the command lists them all"
    );
    let text = said(&r, &here, json!({"what": ["projects"]})).await;
    assert!(text.contains("Projects (14 open)."), "{text}");
    assert!(
        text.contains("… and 2 more older projects not listed here"),
        "{text}"
    );
    assert!(
        text.contains("Harbour survey 13") && !text.contains("Harbour survey 00"),
        "{text}"
    );
}

/// KEY: "that one's done" finds its task in one look: each of the owner's open tasks by its name, with where it is and the
/// id and version that an edit names; and what is in no project alone.
#[tokio::test]
async fn what_he_has_to_do_is_in_one_look() {
    let r = rig();
    let here = conversation(&r).await;
    let act = |act: serde_json::Value| {
        let p = theseus_protocol::plan::PlanActParams::of(serde_json::from_value(act).unwrap());
        let core = r.core.clone();
        async move {
            let out = core.project_act(&p, "the CLI").await.unwrap();
            out.changed[0].clone()
        }
    };
    let harbour = act(json!({"do": "new", "title": "Harbour"})).await;
    let chart = act(json!({"do": "add", "to": harbour.id, "title": "Chart"})).await;
    let rope = act(json!({"do": "add", "to": "inbox", "title": "Rope"})).await;
    let all = said(&r, &here, json!({"what": ["tasks"]})).await;
    let (done, rope) = (
        rope.id.clone(),
        format!("- {} v1 · Rope · Inbox", rope.short()),
    );
    let chart_id = chart.short().to_string();
    let chart = format!(
        "- {} v1 · Chart · project {}",
        chart.short(),
        harbour.short()
    );
    assert!(all.contains(&rope) && all.contains(&chart), "{all}");
    let inbox = said(&r, &here, json!({"what": ["projects"], "id": "inbox"})).await;
    assert!(inbox.contains(&rope) && !inbox.contains("Chart"), "{inbox}");
    act(json!({"do": "done", "ids": [done]})).await;
    // What a conversation noted for itself is in his Inbox as he sees it, and so in this.
    let note = json!({"title": "Sound the bar"});
    r.turn_with("task_create", &conversation(&r).await, note)
        .await;
    let inbox = said(&r, &here, json!({"what": ["projects"], "id": "inbox"})).await;
    assert!(inbox.contains("Sound the bar · Inbox"), "{inbox}");
    // By its id, or by a word of it, also when it has ended; and it is told once.
    let by_id = json!({"what": ["tasks"], "words": chart_id});
    let by_id = said(&r, &here, by_id).await;
    assert_eq!(by_id.matches("Chart").count(), 1, "{by_id}");
    // A step of a run that this conversation wrote down is not in his Inbox, and is found all the same.
    let run = crate::task_graph::NewTask {
        id: "tsk_0000run1".into(),
        title: "A run",
        objective: "Go round".into(),
        acceptance: vec![],
        parent: None,
        deps: vec![],
        session: Some("ses_0000run1".into()),
        origin: Default::default(),
        state: theseus_protocol::tasks::TaskState::InProgress,
    };
    let run = crate::task_graph::record(&run.build(1)).unwrap();
    r.core.store.append(&[run]).unwrap();
    let step = json!({"title": "Check the capstan", "parent": "tsk_0000run1"});
    r.turn_with("task_create", &here, step).await;
    let found = json!({"what": ["tasks"], "words": "capstan"});
    let found = said(&r, &here, found).await;
    assert_eq!(found.matches("Check the capstan").count(), 1, "{found}");
    assert!(found.contains("under tsk_0000run1"), "{found}");
    let found = json!({"what": ["tasks"], "words": "ROPE"});
    let found = said(&r, &here, found).await;
    assert!(
        found.contains("Rope · Inbox · done") && !found.contains("Chart"),
        "{found}"
    );
}

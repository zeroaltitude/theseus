//! What "Needs you" can do with an item of Theseus's own list: Done and Won't do by a request of their own (`own_settle`), and
//! "Bring it back" at the version that was shown. The items are the backlog's, as the night and a person file them.

use theseus_protocol::needs_reason::NeedsReason;
use theseus_protocol::plan::PlanActParams;

use super::*;

/// What stands still on the loop's list, with why: nothing of it is under what waits for him (build 318).
fn held(c: &Arc<Core>) -> std::collections::BTreeMap<String, NeedsReason> {
    let p = serde_json::from_value(json!({"needs": true})).unwrap();
    let r = c.task_list(p).unwrap();
    let needs = r.needs.unwrap();
    assert!(r.held.keys().all(|id| !needs.contains_key(id)));
    r.held
}

/// `item`, set aside, so that it waits for him.
fn waits(c: &Arc<Core>, item: &str) -> u64 {
    let aside = serde_json::from_value(json!({"item": item, "set_aside": true})).unwrap();
    c.self_drop(&aside, &cli()).unwrap();
    task_of(c, item).version
}

/// The night's one item of failed turns, waiting for him.
fn mined(c: &Arc<Core>, t0: u64) -> (String, u64) {
    seed_day(c, t0);
    c.backlog_night(tick()).unwrap();
    let id = (listed(c).into_iter().find(|i| i.cause == CAUSE))
        .unwrap()
        .id;
    let version = waits(c, &id);
    (id, version)
}

const CAUSE: &str = "turn.failed:timeout";

async fn press(c: &Arc<Core>, act: Value, who: Answerer) -> Result<String, String> {
    let p: PlanActParams = serde_json::from_value(json!({"act": act})).unwrap();
    match c.project_act(&p, who).await {
        Ok(done) => {
            let own = matches!(p.act, theseus_protocol::plan::PlanAct::OwnSettle { .. });
            assert!(
                !own || done.undo.is_none(),
                "none is offered that would be refused"
            );
            Ok(done.said)
        }
        Err(e) => Err(e.message),
    }
}

fn settle(id: &str, how: &str, version: u64) -> Value {
    json!({"do": "own_settle", "id": id, "how": how, "version": version, "no_undo_shown": true})
}

/// Against what the next night does with the same fault: a Won't do is remembered, and a Done closes this one alone.
#[tokio::test]
async fn a_wont_do_is_remembered_by_the_next_night_and_a_done_is_not() {
    for (how, again) in [("drop", false), ("done", true)] {
        let c = acting(0, 20);
        let (item, version) = mined(&c, theseus_protocol::now_unix_ms());
        let n1 = tick();
        let said = press(&c, settle(&item, how, version), cli()).await.unwrap();
        assert_eq!(said.contains("is not filed again"), !again, "{said}");
        assert!(said.contains("There is no Undo."), "{said}");
        let state = task_of(&c, &item).state;
        assert_eq!(state == TaskState::Done, again, "{state:?}");
        assert!(!held(&c).contains_key(&item), "it has left the page");
        for h in [2, 3, 4] {
            failed_turn(&c, "timeout: once more", n1 + h * HOUR);
        }
        let night = c.backlog_night(n1 + DAY).unwrap();
        let open = (listed(&c).iter()).any(|i| i.cause == CAUSE && i.state == "proposed");
        assert_eq!(open, again, "{how}: {night:?}");
    }
}

/// What a person filed has a cause of its own, so nothing is remembered of a Won't do and nothing says that it is.
#[tokio::test]
async fn a_wont_do_on_what_a_person_filed_promises_nothing_and_it_can_be_filed_again() {
    let c = acting(0, 20);
    let file = || {
        let p = serde_json::from_value(json!({"finding": "A wake is lost."})).unwrap();
        c.self_file(&p, &cli()).unwrap().item
    };
    let item = file();
    let version = waits(&c, &item);
    let row = format!("{:?}", held(&c)[&item]);
    println!("{row}");
    assert!(!row.contains("Theseus found"), "{row}");
    assert!(!row.contains("not filed again"), "{row}");
    let said = press(&c, settle(&item, "drop", version), cli())
        .await
        .unwrap();
    assert!(said.contains("It can be filed again."), "{said}");
    let dropped = c.self_backlog(&SelfBacklogParams { all: true }).unwrap();
    assert!(dropped.dropped.is_empty(), "{:?}", dropped.dropped);
    let next = file();
    assert_ne!(next, item);
    assert_eq!(task_of(&c, &next).state, TaskState::Proposed);
}

/// Everything short of the page's own request, whole and at the version it showed, is refused in words and changes nothing.
#[tokio::test]
async fn only_the_pages_own_request_at_the_version_it_showed_settles_an_item() {
    let c = acting(0, 20);
    let (item, version) = mined(&c, theseus_protocol::now_unix_ms());
    let good = settle(&item, "drop", version);
    let but = |k: &str, v: Value| {
        let mut a = good.clone();
        a[k] = v;
        a
    };
    let cases = [
        // The older page's, and any other that means a task of his.
        (json!({"do": "drop", "ids": [item]}), "Theseus's own list"),
        (json!({"do": "done", "ids": [item]}), "Theseus's own list"),
        (but("version", Value::Null), "which version"),
        (
            but("version", json!(version - 1)),
            "changed since you looked",
        ),
        (
            but("version", json!(version + 1)),
            "changed since you looked",
        ),
        (but("no_undo_shown", json!(false)), "no Undo"),
        (but("no_undo_shown", Value::Null), ""),
        (but("id", json!("tsk_nothing")), "changed since you looked"),
    ];
    for (act, why) in cases {
        if act["no_undo_shown"].is_null() && act["do"] == "own_settle" {
            // One that leaves it out.
            let mut a = act.clone();
            a.as_object_mut().unwrap().remove("no_undo_shown");
            let said = press(&c, a, cli()).await.unwrap_err();
            assert!(said.contains("no Undo"), "{said}");
            continue;
        }
        let said = press(&c, act.clone(), cli()).await.unwrap_err();
        println!("{act}: {said}");
        assert!(said.contains(why), "{act}: {said}");
    }
    // Not the owner.
    let said = press(&c, good.clone(), stranger()).await.unwrap_err();
    println!("somebody else: {said}");
    let t = task_of(&c, &item);
    assert_eq!((t.version, t.state), (version, TaskState::WaitingHuman));

    // One that waits for nobody: the page has no row for it, and so said nothing of it.
    let back = json!({"item": item, "bring_back": true, "version": version});
    c.self_retry(&serde_json::from_value(back).unwrap(), &cli())
        .unwrap();
    let now = task_of(&c, &item).version;
    assert!(!held(&c).contains_key(&item));
    let said = press(&c, settle(&item, "done", now), cli())
        .await
        .unwrap_err();
    assert!(
        said.contains("not an item of Theseus's own list that stands still"),
        "{said}"
    );
    assert_eq!(task_of(&c, &item).state, TaskState::Proposed);
}

/// A task of his is none of that list, whatever the request says of it.
#[tokio::test]
async fn a_task_of_his_is_not_settled_by_it() {
    let c = acting(0, 20);
    let add = json!({"do": "add", "to": "inbox", "title": "Tar the moorings"});
    press(&c, add, cli()).await.unwrap();
    let all = c.task_list(Default::default()).unwrap();
    let t = (all.records.iter().find(|t| t.title == "Tar the moorings")).unwrap();
    let said = press(&c, settle(&t.id, "drop", t.version), cli())
        .await
        .unwrap_err();
    assert!(said.contains("not an item of Theseus's own list"), "{said}");
}

/// The words quote every conversation, so only the page that asks for them has them.
#[test]
fn the_reasons_are_given_only_where_they_are_asked_for_and_of_the_whole() {
    let c = acting(0, 20);
    let (item, _) = mined(&c, theseus_protocol::now_unix_ms());
    let of = |p: Value| c.task_list(serde_json::from_value(p).unwrap()).unwrap();
    assert!(of(json!({"needs": true})).held.contains_key(&item));
    let bare = of(json!({"needs": true, "bare": true}));
    assert!(bare.needs.is_some() && bare.records.is_empty() && bare.tasks.is_empty());
    for p in [
        json!({}),
        json!({"needs": true, "session_id": "ses_a"}),
        json!({"needs": true, "target": "discord:dm:1"}),
        json!({"needs": true, "query": "wake"}),
    ] {
        let r = of(p.clone());
        assert!(r.needs.is_none() && r.held.is_empty(), "{p}");
    }
}

/// "Bring it back" is pressed on what he saw: an item that is no longer set aside, or that changed, is refused before
/// anything of the retry is done; `theseus self retry` goes on as it did.
#[test]
fn bringing_back_acts_only_on_what_is_set_aside_as_he_saw_it() {
    let c = acting(0, 20);
    let (item, _) = mined(&c, theseus_protocol::now_unix_ms());
    let retry = |p: Value| c.self_retry(&serde_json::from_value(p).unwrap(), &cli());
    let set = |state: TaskState| {
        let mut t = task_of(&c, &item);
        t.version += 1;
        t.state = state;
        c.store
            .append(&[crate::task_graph::record(&t).unwrap()])
            .unwrap();
        t.version
    };
    // It failed since: a retry would have reset its tries.
    let now = set(TaskState::Failed);
    let said = retry(json!({"item": item, "bring_back": true, "version": now}));
    let said = said.unwrap_err().to_string();
    assert!(said.contains("not set aside any more"), "{said}");
    let t = task_of(&c, &item);
    assert_eq!((t.version, t.state), (now, TaskState::Failed));
    let now = set(TaskState::WaitingHuman);
    for old in [json!(now - 1), Value::Null] {
        let said = retry(json!({"item": item, "bring_back": true, "version": old}));
        let said = said.unwrap_err().to_string();
        assert!(said.contains("changed since you looked"), "{said}");
    }
    retry(json!({"item": item, "bring_back": true, "version": now})).unwrap();
    assert_eq!(task_of(&c, &item).state, TaskState::Proposed);
    // The CLI's retry of a failed item asks for no version.
    set(TaskState::Failed);
    retry(json!({"item": item})).unwrap();
}

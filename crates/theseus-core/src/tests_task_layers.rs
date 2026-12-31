//! Layer 1 guards only the owner's tasks (theseus-ext.10): a plan item's
//! objective, acceptance, and abandoning, and a split's child's, apply at
//! once, versioned and visible; a record from before the model's mark reads
//! as the owner's and its change waits; an expired layer-1 question leaves no
//! proposal on its record. The owner's task session's change waiting on its
//! card is `tests_task_graph`'s layer-one test.

use serde_json::json;
use theseus_store::{kinds, NewRecord};

use crate::node::ResultStatus;
use crate::task_graph::{self as graph, TaskState};
use crate::tests_layouts::TASK_BEFORE_MODEL_MARK;
use crate::tests_task_graph::{results, rig, rows, session, turn, until};

/// A plan item's acceptance change and its abandoning apply at once, with no
/// question at the template's posture (notify), each a new version with its
/// row; so does a split's child's. The view marks neither as the operator's,
/// and its head says only a marked task's change waits.
#[tokio::test]
async fn a_plan_items_layer_one_applies_at_once_and_so_does_a_split_childs() {
    let r = rig();
    let c = &r.core;
    let s = session(c);
    r.calls(&[(
        "task_create",
        json!({"title": "Chart the outer harbour", "acceptance": ["a chart exists"]}),
    )]);
    turn(c, &s, "plan it").await;
    let t = r.by_title("Chart the outer harbour");
    assert!(t.origin.by_model && !t.is_owners(), "{t:?}");

    r.calls(&[(
        "task_update",
        json!({"id": t.id, "version": 1, "patch": {"acceptance": ["every buoy has a depth"], "objective": "chart the buoys"}}),
    )]);
    turn(c, &s, "change its acceptance").await;
    assert!(c.confirm_list().unwrap().is_empty(), "nothing waits");
    let (status, text) = results(c, &s, "task.update").pop().unwrap();
    assert_eq!(status, ResultStatus::Ok, "{text}");
    let now = r.task(&t.id);
    assert_eq!(now.version, 2);
    assert_eq!(now.acceptance, ["every buoy has a depth"]);
    assert_eq!(now.objective, "chart the buoys");
    assert!(now.proposal.is_none());
    let updated = rows(c, "task.updated");
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].data["fields"], "objective,acceptance");
    assert!(rows(c, "task.change_proposed").is_empty());
    assert!(rows(c, "task.change_accepted").is_empty());

    // Split it; a child's acceptance changes at once too.
    r.calls(&[(
        "task_split",
        json!({"id": t.id, "version": 2, "into": ["Chart the north side", "Chart the south side"]}),
    )]);
    turn(c, &s, "split it").await;
    let north = r.by_title("Chart the north side");
    assert!(north.origin.by_model, "{north:?}");
    r.calls(&[(
        "task_update",
        json!({"id": north.id, "version": 1, "patch": {"acceptance": ["the north buoys have depths"]}}),
    )]);
    turn(c, &s, "say what the north side takes").await;
    assert!(c.confirm_list().unwrap().is_empty(), "nothing waits");
    let north = r.task(&north.id);
    assert_eq!(
        (north.version, north.acceptance.as_slice()),
        (2, &["the north buoys have depths".to_string()][..])
    );

    // Abandoning the south side applies at once: closed, its row written.
    let south = r.by_title("Chart the south side");
    r.calls(&[(
        "task_close",
        json!({"id": south.id, "version": 1, "outcome": "abandoned"}),
    )]);
    turn(c, &s, "drop the south side").await;
    assert!(c.confirm_list().unwrap().is_empty(), "nothing waits");
    let south = r.task(&south.id);
    assert_eq!((south.state, south.version), (TaskState::Abandoned, 2));
    let closed = rows(c, "task.closed");
    assert_eq!(closed.last().unwrap().data["state"], "abandoned");
    assert!(rows(c, "task.change_accepted").is_empty());

    // The view marks no plan item, and says which changes wait.
    turn(c, &s, "where are we").await;
    let req = r.model.requests.lock().unwrap().last().unwrap().clone();
    let view = serde_json::to_string(&req.messages).unwrap();
    assert!(
        view.contains(&format!("On a task marked \\\"{}\\\"", graph::OWNERS_MARK)),
        "{view}"
    );
    assert!(
        !view.contains(&format!(", {}", graph::OWNERS_MARK)),
        "{view}"
    );
}

/// A record written before the model's mark (the layout sample) reads as the
/// owner's: a change to its acceptance waits on its card, its proposal on the
/// record; and that question, unanswered past its life, is held with its
/// proposal (it expired and cleared it before theseus-v2dnc).
#[tokio::test]
async fn an_old_records_change_waits_and_its_expiry_clears_the_proposal() {
    let r = rig();
    let c = &r.core;
    let s = session(c);
    c.store
        .append(&[NewRecord::bytes(
            kinds::TASK,
            Some("tsk_00000000000000000000000000000091"),
            TASK_BEFORE_MODEL_MARK.as_bytes().to_vec(),
        )])
        .unwrap();
    let old = r.task("tsk_00000000000000000000000000000091");
    assert!(old.is_owners(), "{old:?}");
    r.calls(&[(
        "task_update",
        json!({"id": old.id, "version": 1, "patch": {"acceptance": ["the pier has a depth too"]}}),
    )]);
    turn(c, &s, "change what it takes").await;
    let asked = c.confirm_list().unwrap();
    assert_eq!(asked.len(), 1, "{asked:?}");
    let q = &asked[0];
    assert!(q.reason.contains("layer 1"), "{}", q.reason);
    // The question carries the change, before and after (39b).
    let change = q.change.clone().expect("a layer-1 question's change");
    assert_eq!(
        change.question(),
        "Change the acceptance of tsk_00000000000000000000000000000091 (Chart the harbour \
         soundings)? Before: every buoy has a depth on the chart After: the pier has a depth too"
    );
    let waiting = r.task(&old.id);
    assert_eq!(waiting.version, 1);
    assert_eq!(
        waiting.proposal.as_ref().map(|p| p.card.as_str()),
        Some(q.correlation_id.as_str())
    );

    // Nobody answers: the question is held past its life (theseus-v2dnc), so
    // the proposal stays on the record, and the life is counted in one frame.
    // The list gives it no deadline (theseus-lrc3m); its first life ends at
    // its plan's time plus the TTL.
    assert_eq!(q.expires_at_ms, 0, "a held question lists no expiry");
    let life = q.requested_at_ms + c.kernel.config().confirm_ttl_ms;
    let frames = theseus_store::frames_written_here();
    assert_eq!(c.expire_questions(life - 1), 0);
    assert_eq!(c.expire_questions(life), 0);
    assert_eq!(
        theseus_store::frames_written_here(),
        frames + 1,
        "the life's notice is one frame"
    );
    let left = r.task(&old.id);
    assert_eq!(
        left.proposal.as_ref().map(|p| p.card.as_str()),
        Some(q.correlation_id.as_str())
    );
    assert_eq!(left.version, 1);
    assert_eq!(left.acceptance, ["every buoy has a depth on the chart"]);
    let expired = rows(c, "task.change_expired");
    assert_eq!(expired.len(), 0, "{expired:?}");
    assert!(results(c, &s, "task.update").is_empty());
    assert_eq!(c.confirm_list().unwrap().len(), 1, "still waiting");
    assert_eq!(r.tasks().len(), 1);
}

/// A proposal is written under the lock an act on the same task is made under: what the act changed while the question
/// was on its way stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_proposal_never_writes_over_an_act() {
    let r = rig();
    let c = &r.core;
    let s = session(c);
    let id = "tsk_00000000000000000000000000000091";
    let old = TASK_BEFORE_MODEL_MARK.as_bytes().to_vec();
    let old = NewRecord::bytes(kinds::TASK, Some(id), old);
    c.store.append(&[old]).unwrap();
    r.calls(&[(
        "task_update",
        json!({"id": id, "version": 1, "patch": {"objective": "chart the pier too"}}),
    )]);
    let held = c.store.lock_task(crate::project::acts::LOCK);
    let (core, sid) = (c.clone(), s.clone());
    let asks = tokio::spawn(async move { turn(&core, &sid, "change what it is for").await });
    until("the question waits for the act", || {
        c.store.task_writers_waiting() > 0
    })
    .await;
    let mut act = r.task(id);
    (act.title, act.version) = ("Chart the pier".into(), 2);
    c.store.append(&[graph::record(&act).unwrap()]).unwrap();
    drop(held);
    asks.await.unwrap();
    let now = r.task(id);
    assert_eq!((now.title.as_str(), now.version), ("Chart the pier", 2));
}

/// A question that a cancel settles leaves no proposal behind it on the task it asked about, whosever task that is; a newer
/// proposal, which waits on another card, stays.
#[tokio::test]
async fn a_cancelled_question_takes_its_own_proposal_with_it_and_no_newer() {
    let r = rig();
    let c = &r.core;
    let id = "tsk_00000000000000000000000000000091";
    let old = TASK_BEFORE_MODEL_MARK.as_bytes().to_vec();
    let old = NewRecord::bytes(kinds::TASK, Some(id), old);
    c.store.append(&[old]).unwrap();
    for newer in [false, true] {
        let s = session(c);
        r.calls(&[(
            "task_update",
            json!({"id": id, "version": 1, "patch": {"acceptance": ["the pier has a depth too"]}}),
        )]);
        turn(c, &s, "change what it takes").await;
        let card = c.confirm_list().unwrap().pop().unwrap().correlation_id;
        let mut t = r.task(id);
        assert_eq!(t.proposal.as_ref().unwrap().card, card);
        if newer {
            t.proposal.as_mut().unwrap().card = "act_newer".into();
            c.store.append(&[graph::record(&t).unwrap()]).unwrap();
        }
        let exec = c.kernel.action(&card).unwrap().unwrap().execution_id;
        c.cancel_execution(&exec, "test").await.unwrap();
        let now = r.task(id);
        assert_eq!(now.version, 1);
        let left = now.proposal.as_ref().map(|p| p.card.as_str());
        assert_eq!(left, newer.then_some("act_newer"));
        assert_eq!(graph::line(&now).contains("a change waits"), newer);
        let told = rows(c, "task.updated");
        assert_eq!(told.len(), 1, "for the first alone: {told:?}");
        assert_eq!(told[0].data["fields"], "proposal");
    }
}

/// The question of a task's changed acceptance, asked by a turn of a new conversation: its card.
async fn asked(r: &crate::tests_task_graph::Rig, id: &str) -> String {
    let old = TASK_BEFORE_MODEL_MARK.as_bytes().to_vec();
    let old = NewRecord::bytes(kinds::TASK, Some(id), old);
    r.core.store.append(&[old]).unwrap();
    let s = session(&r.core);
    r.calls(&[(
        "task_update",
        json!({"id": id, "version": 1, "patch": {"acceptance": ["the pier has a depth too"]}}),
    )]);
    turn(&r.core, &s, "change what it takes").await;
    let card = r.core.confirm_list().unwrap().pop().unwrap().correlation_id;
    assert_eq!(r.task(id).proposal.unwrap().card, card);
    card
}

/// He accepted the change, and the run is cancelled before the call goes out: the change is not made, and its proposal waits
/// for nobody.
#[tokio::test]
async fn an_accepted_change_that_a_cancel_overtook_leaves_no_proposal() {
    let r = rig();
    let id = "tsk_00000000000000000000000000000091";
    let card = asked(&r, id).await;
    let a = r.core.kernel.action(&card).unwrap().unwrap();
    // Nothing else runs between the two on this test's one thread.
    r.core.confirm_action(&card, true, None, "test").unwrap();
    r.core
        .cancel_execution(&a.execution_id, "test")
        .await
        .unwrap();
    let now = r.task(id);
    assert_eq!((now.version, &now.proposal), (1, &None));
    assert!(!graph::line(&now).contains("a change waits"));
    assert_eq!(rows(&r.core, "task.updated").len(), 1);
}

/// The same when the call was out already, and waits for the task's lock as the cancel comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_accepted_change_cancelled_as_it_runs_leaves_no_proposal() {
    let r = rig();
    let c = &r.core;
    let id = "tsk_00000000000000000000000000000091";
    let card = asked(&r, id).await;
    let held = c.store.lock_task(crate::project::acts::LOCK);
    c.confirm_action(&card, true, None, "test").unwrap();
    let a = || c.kernel.action(&card).unwrap().unwrap();
    until("the call is out", || {
        a().state == theseus_kernel::ActionState::Dispatched
    })
    .await;
    c.cancel_execution(&a().execution_id, "test").await.unwrap();
    assert!(r.task(id).proposal.is_some(), "the call is running yet");
    drop(held);
    until("the late call's end", || r.task(id).proposal.is_none()).await;
    let now = r.task(id);
    assert_eq!((now.version, now.acceptance.len()), (1, 1));
}

/// The same when the task was changed meanwhile, so that the late call refuses its stale version: the other change stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_stale_accepted_change_cancelled_as_it_runs_leaves_no_proposal() {
    let r = rig();
    let c = &r.core;
    let id = "tsk_00000000000000000000000000000091";
    let card = asked(&r, id).await;
    let held = c.store.lock_task(crate::project::acts::LOCK);
    c.confirm_action(&card, true, None, "test").unwrap();
    let a = || c.kernel.action(&card).unwrap().unwrap();
    until("the call is out", || {
        a().state == theseus_kernel::ActionState::Dispatched
    })
    .await;
    c.cancel_execution(&a().execution_id, "test").await.unwrap();
    let mut other = r.task(id);
    (other.title, other.version) = ("Chart the pier".into(), 2);
    c.store.append(&[graph::record(&other).unwrap()]).unwrap();
    drop(held);
    until("the late call's end", || r.task(id).proposal.is_none()).await;
    let now = r.task(id);
    assert_eq!((now.title.as_str(), now.version), ("Chart the pier", 2));
    assert!(!graph::line(&now).contains("a change waits"));
}

/// A change he said yes to is refused where its task was changed meanwhile, with nobody cancelling anything (build 318): the
/// card is over, so nothing of it may stand on the task as waiting for him.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_accepted_change_that_is_refused_leaves_no_proposal() {
    let r = rig();
    let c = &r.core;
    let id = "tsk_00000000000000000000000000000091";
    let card = asked(&r, id).await;
    let mut other = r.task(id);
    (other.title, other.version) = ("Chart the pier".into(), 2);
    c.store.append(&[graph::record(&other).unwrap()]).unwrap();
    c.confirm_action(&card, true, None, "test").unwrap();
    until("the refused call's end", || r.task(id).proposal.is_none()).await;
    let now = r.task(id);
    assert_eq!((now.title.as_str(), now.version), ("Chart the pier", 2));
}

/// One that an older build left standing on a card that is over is let go of at the next start; one whose card is open is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_change_whose_card_is_over_is_let_go_of_at_a_start() {
    let r = rig();
    let c = &r.core;
    let id = "tsk_00000000000000000000000000000091";
    let card = asked(&r, id).await;
    c.dead_changes_over();
    let stood = r.task(id);
    assert!(stood.proposal.is_some(), "its card is open");
    c.confirm_action(&card, false, None, "test").unwrap();
    until("the declined call's end", || r.task(id).proposal.is_none()).await;
    let left = theseus_protocol::tasks::TaskRecord {
        proposal: stood.proposal,
        ..r.task(id)
    };
    c.store.append(&[graph::record(&left).unwrap()]).unwrap();
    assert!(r.task(id).proposal.is_some());
    c.dead_changes_over();
    assert!(r.task(id).proposal.is_none());
}

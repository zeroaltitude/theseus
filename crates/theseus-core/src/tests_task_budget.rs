//! A task's budget through a whole core (issue 90), with a stand-in model and the incident's exact
//! shape: a task opened at $9 under a session limit of $10 that only notifies, and the owner's "I'm
//! permitting you to go to double that budget". The budget is what was asked even past the session's
//! limit; his words are not read for a yes: every change waits for his yes at the card; the change is a ledger row,
//! the pursuit's own budget follows, and his message is not offered as a standing order.

use serde_json::{json, Value};

use crate::provider::{ProviderRequest, Scripted};
use crate::test_support::rows_100k as rows;
use crate::tests_promise_guard::{answered, first_user, rig_parts, Rig};

const START: &str = "START: build the tide card for Wrenfield";
const BRIEF: &str = "TASKBRIEF Build the tide card for the Wrenfield lane.";
const WORDS: &str = "I'm permitting you to go to double that budget";
const QUOTE: &str = "permitting you to go to double that budget";

fn tool_text(req: &ProviderRequest) -> String {
    serde_json::to_string(req.messages.last().unwrap()).unwrap()
}

fn create(budget: f64) -> Scripted {
    Scripted::tools(
        "Starting it.",
        &[(
            "t_open",
            "task_create",
            json!({"brief": BRIEF, "title": "Tide card", "budget_usd": budget, "fidelity_ack": true,
                   "arrangement": {"pieces": [{"quote": "build the tide card for Wrenfield", "role": "objective"}]}}),
        )],
    )
}

/// `task_update` of `id` at `version` to `to` dollars, citing `said` (none when empty).
fn update(id: &str, version: &str, to: &str, said: &str) -> Scripted {
    let mut input = json!({"id": id, "version": version.parse::<u64>().unwrap(),
                           "patch": {"budget_usd": to.parse::<f64>().unwrap()}});
    if !said.is_empty() {
        input["said"] = json!(said);
    }
    Scripted::tools("Changing it.", &[("u1", "task_update", input)])
}

fn task_turn(req: &ProviderRequest, mode: &str) -> Scripted {
    if answered(req).is_some() {
        return Scripted::text("Done with that.");
    }
    // The task's own call: it raises its own budget.
    match mode.split('|').collect::<Vec<_>>().as_slice() {
        ["self", id, v, to] => update(id, v, to, ""),
        _ => Scripted::text("Working."),
    }
}

fn script(req: &ProviderRequest, mode: &str) -> Scripted {
    if first_user(req).contains("TASKBRIEF") {
        return task_turn(req, mode);
    }
    if answered(req).is_some() {
        return Scripted::text(&format!("RESULT {}", tool_text(req)));
    }
    match mode.split('|').collect::<Vec<_>>().as_slice() {
        ["open", budget] => create(budget.parse().unwrap()),
        ["update", id, v, to, said] => update(id, v, to, said),
        ["mixed", id, v, to] => Scripted::tools(
            "Changing both.",
            &[(
                "u1",
                "task_update",
                json!({"id": id, "version": v.parse::<u64>().unwrap(),
                       "patch": {"budget_usd": to.parse::<f64>().unwrap(), "parent": "inbox"}}),
            )],
        ),
        _ => Scripted::text("Noted."),
    }
}

fn rig(driven: bool, tweak: impl FnOnce(&mut crate::Config)) -> Rig {
    rig_parts(script, driven, tweak, |_| {})
}

fn limit_10(c: &mut crate::Config) {
    c.kernel.spend_limit_usd = 10.0;
}

/// The task the parent opened: its record, and its execution.
fn the_task(r: &Rig) -> (crate::task_graph::TaskRecord, theseus_kernel::Execution) {
    let rec = crate::task_graph::all(&r.core.store)
        .unwrap()
        .into_iter()
        .find(|t| t.title == "Tide card")
        .expect("the task's record");
    let exec = crate::task_graph::execution_of(&rec).expect("a session");
    let exec = r
        .core
        .kernel
        .execution(&exec)
        .unwrap()
        .expect("its execution");
    (rec, exec)
}

fn parent_of(r: &Rig, task: &theseus_kernel::Execution) -> theseus_kernel::Execution {
    r.core
        .kernel
        .execution(task.parent.as_deref().unwrap())
        .unwrap()
        .unwrap()
}

fn changes(r: &Rig) -> Vec<Value> {
    rows(&r.core, "budget.limit_changed")
}

/// The incident's setup: a task at `budget` under a $10 limit, and the owner's session.
async fn opened(r: &Rig, budget: f64) -> (String, String) {
    let sid = r.owners();
    let (res, _) = r.turn(&sid, &format!("open|{budget}"), START).await;
    (sid, res.output)
}

fn micros(usd: f64) -> u64 {
    theseus_kernel::usd_to_micros(usd)
}

/// Line 1: while the limit only notifies, a task is carved what it asked for, past the session's limit,
/// the carve counted in the session's reservations, and the result says it is past.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_asked_past_the_sessions_limit_gets_it_and_is_told_so() {
    let r = rig(false, limit_10);
    let (_, said) = opened(&r, 25.0).await;
    let (_, task) = the_task(&r);
    assert_eq!(
        task.budget.limit_micros,
        micros(25.0),
        "the figure asked for"
    );
    let parent = parent_of(&r, &task);
    assert_eq!(parent.budget.limit_micros, micros(10.0));
    assert_eq!(
        parent
            .budget
            .reservations
            .get(&theseus_kernel::carve_key(&task.id)),
        Some(&micros(25.0)),
        "the carve is held in the session's reservations"
    );
    assert!(said.contains("budget of $25"), "{said}");
    assert!(said.contains("past this session's limit of $10"), "{said}");
    assert!(said.contains("hard multiple"), "{said}");
}

/// A limit that asks keeps the cap: the task is carved what the session has left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn under_a_limit_that_asks_a_task_is_still_capped() {
    let r = rig(false, |c| {
        limit_10(c);
        c.kernel.spend_limit_mode = crate::config::SpendLimitMode::Ask;
    });
    let (_, _) = opened(&r, 25.0).await;
    let (_, task) = the_task(&r);
    assert!(
        task.budget.limit_micros <= micros(10.0),
        "capped at what the session had, not the $25 asked: {}",
        task.budget.limit_micros
    );
}

/// The node of his message that asks for the budget.
fn message(r: &Rig, sid: &str) -> String {
    let nodes = r.core.store.session_nodes(sid).unwrap();
    (nodes.into_iter())
        .find(|(_, n)| {
            matches!(&n.body, crate::node::Body::UserMessage { text, .. } if text.contains(QUOTE))
        })
        .map(|(_, n)| n.id)
        .expect("his message")
}

/// His yes at the card of `res`, and what the turn then said.
async fn yes(r: &Rig, res: &theseus_protocol::TurnSubmitResult) -> String {
    let corr = res.awaiting_confirm.clone().expect("the card");
    r.core.confirm_action(&corr, true, None, "test").unwrap();
    let exec = res.execution_id.as_deref().unwrap();
    let done = r.core.continue_execution(exec).await.unwrap().unwrap();
    done.output
}

/// Line 2, the incident: a task at $9 under a $10 limit, and "go to double that budget" in the owner's own
/// turn. His words are not read for a yes (issue 174): the card asks, and his yes there takes it to $18, past the
/// session's limit, with one ledger row of the old and the new limit; his message was an act, not a rule to keep.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budget_waits_for_his_yes_at_the_card_whatever_his_words() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("update|{}|{}|18|{QUOTE}", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    assert!(res.awaiting_confirm.is_some(), "the card: {res:?}");
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(9.0));
    assert!(changes(&r).is_empty(), "nothing changed before his yes");
    let said = yes(&r, &res).await;
    assert!(said.contains("Raised task"), "{said}");
    assert!(said.contains("$9 to $18"), "{said}");
    let (_, task) = the_task(&r);
    assert_eq!(task.budget.limit_micros, micros(18.0));
    let carve = theseus_kernel::carve_key(&task.id);
    let parent = parent_of(&r, &task);
    assert_eq!(parent.budget.reservations.get(&carve), Some(&micros(18.0)));
    let ch = changes(&r);
    assert_eq!(ch.len(), 1, "{ch:?}");
    assert_eq!(
        (ch[0]["from_usd"].as_f64(), ch[0]["to_usd"].as_f64()),
        (Some(9.0), Some(18.0))
    );
    assert_eq!(ch[0]["past_parent_limit"], true);
    assert!(ch[0]["by"].as_str().unwrap().starts_with("act_"), "{ch:?}");
    assert!(
        (r.core.runner.standing.expected).acted_on(&sid, &message(&r, &sid)),
        "capture was told"
    );
}

/// A call that is refused before any card sets none of his words aside.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_budget_call_sets_no_words_aside() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("mixed|{}|{}|18", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    assert!(res.awaiting_confirm.is_none(), "{res:?}");
    assert!(
        res.output.contains("a budget changes alone"),
        "{}",
        res.output
    );
    assert!(!r
        .core
        .runner
        .standing
        .expected
        .acted_on(&sid, &message(&r, &sid)));
}

/// Down as well as up, by the same card.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_yes_lowers_a_budget() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("update|{}|{}|4.5|", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, "half of that is plenty").await;
    assert!(changes(&r).is_empty(), "nothing changed before his yes");
    let said = yes(&r, &res).await;
    assert!(said.contains("Lowered task"), "{said}");
    let (_, task) = the_task(&r);
    assert_eq!(task.budget.limit_micros, micros(4.5));
    let carve = theseus_kernel::carve_key(&task.id);
    let parent = parent_of(&r, &task);
    assert_eq!(parent.budget.reservations.get(&carve), Some(&micros(4.5)));
    assert_eq!(changes(&r).len(), 1);
}

/// An agent's process is not the owner at the card: its yes to a budget change is refused, the
/// question keeps waiting, and the owner's own yes counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_yes_to_a_budget_change_is_refused() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("update|{}|{}|40|{QUOTE}", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    let corr = res.awaiting_confirm.expect("the card");
    let agent = crate::approval::Answerer {
        label: "agent:claude".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: Some("claude".into()),
    };
    let e = r.core.confirm_action(&corr, true, None, agent).unwrap_err();
    assert!(e.to_string().contains("only the owner answers it"), "{e:#}");
    assert_eq!(
        the_task(&r).1.budget.limit_micros,
        micros(9.0),
        "nothing changed"
    );
    assert!(
        r.core
            .kernel
            .pending_confirms()
            .unwrap()
            .iter()
            .any(|a| a.correlation_id == corr),
        "it still waits"
    );
}

/// A task's own call about its own budget raises the card too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_cannot_raise_its_own_budget() {
    let r = rig(true, limit_10);
    let (_, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    // The task's turn: it calls task_update on its own record. The driver runs it.
    r.model.mode(&format!("self|{}|{}|18", rec.id, rec.version));
    crate::test_support::until_within("the card of its own call", 30, || {
        (r.core.kernel.pending_confirms().unwrap().iter()).any(|a| a.tool == "task.update")
    })
    .await;
    assert_eq!(
        the_task(&r).1.budget.limit_micros,
        micros(9.0),
        "unchanged: it waits for the owner"
    );
    assert!(changes(&r).is_empty());
}

/// The owner changes it from a page (issue 40): his act alone, from a private place, up and down, with no model turn. A
/// figure that is none, a stranger's word and a task that ended change nothing.
#[tokio::test]
async fn the_owner_changes_a_running_tasks_budget_from_a_surface() {
    use crate::test_support::{owner_cli, stranger};
    let r = rig(false, limit_10);
    opened(&r, 2.0).await;
    let (_, task) = the_task(&r);
    let p = |usd: f64| theseus_protocol::ops::TaskBudgetParams {
        task: task.session_id.clone(),
        limit_usd: usd,
        author: None,
        discord: None,
    };
    let limit = || the_task(&r).1.budget.limit_micros;
    let was = limit();
    assert!(r.core.task_budget(&p(4.0), &stranger()).is_err());
    // An agent's process on his own machine reaches both of his surfaces, and neither lets it raise a budget.
    for surface in [crate::approval::Surface::Cli, crate::approval::Surface::Web] {
        let agent = crate::approval::Answerer {
            surface,
            agent: Some("claude".into()),
            ..owner_cli()
        };
        let why = r.core.task_budget(&p(4.0), &agent).unwrap_err();
        assert!(format!("{why:#}").contains("an agent's process"), "{why:#}");
    }
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e9] {
        assert!(r.core.task_budget(&p(bad), &owner_cli()).is_err(), "{bad}");
    }
    assert_eq!((limit(), changes(&r).len()), (was, 0));
    let up = r.core.task_budget(&p(4.0), &owner_cli()).unwrap();
    assert_eq!((up.from_usd, up.to_usd, up.changed), (2.0, 4.0, true));
    assert_eq!(limit(), 4_000_000);
    let row = changes(&r).pop().unwrap();
    assert!(
        row["by"].as_str().unwrap().starts_with("task.budget by "),
        "{row}"
    );
    let again = r.core.task_budget(&p(4.0), &owner_cli()).unwrap();
    assert!(
        !again.changed && again.note.contains("already"),
        "{again:?}"
    );
    let down = r.core.task_budget(&p(1.0), &owner_cli()).unwrap();
    assert_eq!(
        (down.to_usd, limit(), changes(&r).len()),
        (1.0, 1_000_000, 2)
    );
}

/// Build 304: a budget he accepts on the card for a pursuit is a limit he set: the pursuit stops and asks there. It is
/// written in the frame that moves the task's limit, so no crash between the two leaves one without the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_yes_at_the_card_sets_a_pursuits_limit_in_the_same_frame() {
    use theseus_store::Store as _;
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, task) = the_task(&r);
    let p = crate::pursuit::Pursuit {
        session: task.session_id.clone(),
        execution: task.id.clone(),
        record: rec.id.clone(),
        conversation: sid.clone(),
        budget_micros: micros(9.0),
        his: Some(false),
        told: 1,
        ..Default::default()
    };
    r.core.store.append(&[p.record().unwrap()]).unwrap();
    let mode = format!("update|{}|{}|4.5|", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, "half of that is plenty").await;
    yes(&r, &res).await;
    let now = crate::pursuit::read(&r.core.store, &p.session)
        .unwrap()
        .unwrap();
    assert_eq!(
        (now.budget_micros, now.is_his(), now.told),
        (micros(4.5), true, 0)
    );
    let key = crate::pursuit::key(&p.session);
    let at = |kind, key: &str| {
        let found = r.core.store.inner().latest_by_key(kind, key).unwrap();
        found.expect("its record").position
    };
    let (set, moved) = (
        at(theseus_store::kinds::META, &key),
        at(theseus_store::kinds::EXECUTION, &task.id),
    );
    // The frame: the task, its parent, the change's row, the pursuit.
    assert_eq!(set, moved + 3, "one frame");
}

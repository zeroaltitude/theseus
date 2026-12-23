//! A task's budget through a whole core (issue 90), with a stand-in model and the incident's exact
//! shape: a task opened at $9 under a session limit of $10 that only notifies, and the owner's "I'm
//! permitting you to go to double that budget". The budget is what was asked even past the session's
//! limit; his own words raise it with no card; the figure he did not name, a task's own call, another
//! speaker and a message already spent keep the card; the change is a ledger row, the pursuit's own
//! budget follows, and his message is consumed: not offered as a standing order.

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
        // Two calls in one turn on the same words.
        ["twice", id, v, first, second, said] => Scripted::tools(
            "Changing it twice.",
            &[
                (
                    "u1",
                    "task_update",
                    json!({"id": id, "version": v.parse::<u64>().unwrap(),
                           "patch": {"budget_usd": first.parse::<f64>().unwrap()}, "said": said}),
                ),
                (
                    "u2",
                    "task_update",
                    json!({"id": id, "version": v.parse::<u64>().unwrap(),
                           "patch": {"budget_usd": second.parse::<f64>().unwrap()}, "said": said}),
                ),
            ],
        ),
        // A second task under the same conversation.
        ["second"] => Scripted::tools(
            "Another.",
            &[(
                "t_two",
                "task_create",
                json!({"brief": "TASKBRIEF Another job.", "title": "Other card", "budget_usd": 2.0,
                       "fidelity_ack": true,
                       "arrangement": {"pieces": [{"quote": "assemble the harbor chart", "role": "objective"}]}}),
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

/// Line 2, the incident: a task at $9 under a $10 limit, and "go to double that budget" in the owner's own
/// turn, which names $18: it applies at once, with no card, past the session's limit; one ledger row
/// names the old and the new limit; his message is consumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_words_double_a_running_tasks_budget_with_no_card() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, task) = the_task(&r);
    assert_eq!(task.budget.limit_micros, micros(9.0));
    let mode = format!("update|{}|{}|18|{QUOTE}", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    assert!(res.awaiting_confirm.is_none(), "no card: {res:?}");
    assert!(res.output.contains("Raised task"), "{}", res.output);
    assert!(res.output.contains("$9 to $18"), "{}", res.output);
    let (_, task) = the_task(&r);
    assert_eq!(task.budget.limit_micros, micros(18.0));
    let parent = parent_of(&r, &task);
    assert_eq!(
        parent
            .budget
            .reservations
            .get(&theseus_kernel::carve_key(&task.id)),
        Some(&micros(18.0))
    );
    let ch = changes(&r);
    assert_eq!(ch.len(), 1, "{ch:?}");
    assert_eq!(
        (ch[0]["from_usd"].as_f64(), ch[0]["to_usd"].as_f64()),
        (Some(9.0), Some(18.0))
    );
    assert_eq!(ch[0]["past_parent_limit"], true);
    assert!(ch[0]["by"].as_str().unwrap().starts_with("act_"), "{ch:?}");
    // Consumed: the message is an act, not a rule to keep, and its receipt is spent.
    let node = (r.core.store.transcript(&sid).unwrap().into_iter())
        .find_map(|(_, n)| {
            (n.kind == crate::stub::Kind::UserMessage
                && n.turn_id.is_some()
                && r.core
                    .store
                    .get_node(&n.id)
                    .ok()
                    .flatten()
                    .is_some_and(|(_, m)| {
                        matches!(
                m.body, crate::node::Body::UserMessage { ref text, .. } if text.contains(QUOTE))
                    }))
            .then_some(n.id)
        })
        .expect("his message");
    assert!(
        r.core.runner.standing.expected.acted_on(&sid, &node),
        "capture was told"
    );
    let receipt: Option<Value> = r
        .core
        .store
        .get_meta(&format!("{}{node}", crate::task_graph::budget::SAID_PREFIX))
        .unwrap();
    assert!(receipt.is_some(), "the receipt is written");
}

/// A figure his words do not name keeps the card: nothing changes until he says yes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_figure_his_words_do_not_name_waits_for_his_yes_at_the_card() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("update|{}|{}|40|{QUOTE}", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    let corr = res.awaiting_confirm.clone().expect("the card");
    assert_eq!(
        the_task(&r).1.budget.limit_micros,
        micros(9.0),
        "nothing changed"
    );
    assert!(changes(&r).is_empty());
    // His yes at the card runs it: $40, and the row.
    r.core.confirm_action(&corr, true, None, "test").unwrap();
    let exec = res.execution_id.as_deref().unwrap();
    let done = r.core.continue_execution(exec).await.unwrap().unwrap();
    assert!(done.output.contains("Raised task"), "{}", done.output);
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(40.0));
    assert_eq!(changes(&r).len(), 1);
}

/// No message cited, or one that is not of this turn, keeps the card too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_cited_message_or_an_old_one_keeps_the_card() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    // None cited.
    let mode = format!("update|{}|{}|18|", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    assert!(res.awaiting_confirm.is_some(), "no `said`: the card");
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(9.0));
    // A message of an earlier turn (the START message) is no word of this one's.
    let sid2 = r.owners();
    let (_, _) = r.turn(&sid2, "plain", "some other words, about $18").await;
    let mode = format!(
        "update|{}|{}|18|{}",
        rec.id, rec.version, "build the tide card for Wrenfield"
    );
    let (res, _) = r.turn(&sid, &mode, "carry on").await;
    assert!(res.awaiting_confirm.is_some(), "an old message: the card");
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(9.0));
}

/// His message is spent by the act: in the same turn a second call on the same words goes to the card.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_consumed_message_cannot_raise_a_budget_twice() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("twice|{}|{}|18|36|{QUOTE}", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    assert!(
        res.awaiting_confirm.is_some(),
        "the second call asks, its words spent: {res:?}"
    );
    assert_eq!(
        the_task(&r).1.budget.limit_micros,
        micros(18.0),
        "only the first applied"
    );
    assert_eq!(changes(&r).len(), 1);
}

/// Words of an earlier turn are no word of a later one's, whether or not they were spent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_earlier_turns_words_are_not_this_turns() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("update|{}|{}|18|{QUOTE}", rec.id, rec.version);
    let (first, _) = r.turn(&sid, &mode, WORDS).await;
    assert!(first.awaiting_confirm.is_none(), "{first:?}");
    let mode = format!("update|{}|{}|36|{QUOTE}", rec.id, rec.version);
    let (later, _) = r.turn(&sid, &mode, "and again, please").await;
    assert!(later.awaiting_confirm.is_some(), "an old message: the card");
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(18.0));
}

/// With two tasks running, "that budget" is no one's: the words do not apply, the card asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_words_need_one_task_they_can_be_about() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let (two, _) = r
        .turn(&sid, "second", "and one more: assemble the harbor chart")
        .await;
    assert!(two.output.contains("Started task"), "{}", two.output);
    let mode = format!("update|{}|{}|18|{QUOTE}", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    assert!(
        res.awaiting_confirm.is_some(),
        "two tasks: the card: {}",
        res.output
    );
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(9.0));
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

/// Another speaker's turn: his words are not the owner's, so the card is raised.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_speakers_turn_never_changes_a_budget_on_words() {
    let r = rig(false, limit_10);
    let (_, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    // A shared place, where a guest speaks.
    let guest = r.session("chan:guests");
    let mode = format!("update|{}|{}|18|{QUOTE}", rec.id, rec.version);
    let (res, _) = r.turn(&guest, &mode, WORDS).await;
    assert!(res.awaiting_confirm.is_some(), "a guest's turn: the card");
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(9.0));
    assert!(changes(&r).is_empty());
}

/// A task's own session never changes its budget on words: its own call raises the card.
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

/// Lowering: his words name half of the budget; it applies, with no card.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_words_can_lower_a_budget() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("update|{}|{}|4.5|half of that budget", rec.id, rec.version);
    let (res, _) = r
        .turn(
            &sid,
            &mode,
            "I'm good with half of that budget, it is plenty",
        )
        .await;
    assert!(res.awaiting_confirm.is_none(), "{res:?}");
    assert!(res.output.contains("Lowered task"), "{}", res.output);
    let (_, task) = the_task(&r);
    assert_eq!(task.budget.limit_micros, micros(4.5));
    assert_eq!(
        parent_of(&r, &task)
            .budget
            .reservations
            .get(&theseus_kernel::carve_key(&task.id)),
        Some(&micros(4.5))
    );
    assert_eq!(changes(&r).len(), 1);
}

/// Money in a sentence is not a grant: "the invoice is $100", with one task running, names one figure but
/// asks for nothing, so the card asks and nothing changes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_that_only_mentions_a_figure_keeps_the_card() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("update|{}|{}|100|The invoice is $100", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, "The invoice is $100").await;
    assert!(res.awaiting_confirm.is_some(), "the card: {res:?}");
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(9.0));
    let mode = format!(
        "update|{}|{}|18|Would double that budget help?",
        rec.id, rec.version
    );
    let (res, _) = r.turn(&sid, &mode, "Would double that budget help?").await;
    assert!(
        !res.output.contains("Raised task"),
        "a question changes nothing: {}",
        res.output
    );
    assert_eq!(the_task(&r).1.budget.limit_micros, micros(9.0));
    assert!(changes(&r).is_empty());
}

/// The change leaves what it was about to do before the kernel's frame commits, so a call run again after a
/// crash can read his words against the limit he heard.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_leaves_its_figures_before_the_frame_for_a_replay() {
    let r = rig(false, limit_10);
    let (sid, _) = opened(&r, 9.0).await;
    let (rec, _) = the_task(&r);
    let mode = format!("update|{}|{}|18|{QUOTE}", rec.id, rec.version);
    let (res, _) = r.turn(&sid, &mode, WORDS).await;
    assert!(res.awaiting_confirm.is_none(), "{res:?}");
    use theseus_store::Store as _;
    let rows = r
        .core
        .store
        .inner()
        .latest_with_prefix(theseus_store::kinds::META, "task.budget.pending.")
        .unwrap();
    assert_eq!(rows.len(), 1, "one begun change: {rows:?}");
    let v: Value = rows[0].decode().unwrap();
    assert_eq!(
        (v["from"].as_u64(), v["to"].as_u64()),
        (Some(micros(9.0)), Some(micros(18.0)))
    );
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

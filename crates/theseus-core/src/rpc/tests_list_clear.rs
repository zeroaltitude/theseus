//! The owner clears rows from the list (issue 139), through whole cores: the
//! mark on a done task and an idle conversation, kept by the daemon across a
//! restart, carried on the push's views; a message or a wake that brings a
//! conversation back by itself; the refusals in words; the owner's alone; and
//! nothing erased.

use std::sync::Arc;

use serde_json::json;
use theseus_kernel::{Authority, Budget, ExecState, Execution, PendingWake, SessionKind, Wake};
use theseus_protocol::list_clear::ListClearParams;
use theseus_protocol::{ExecutionView, Level};

use crate::approval::{Answerer, Refusal, Surface};
use crate::provider::{FakeProvider, ProviderError, Scripted};
use crate::rpc::Parts;
use crate::test_support::{ledger_rows_2k as rows, turn, until};
use crate::tests_tasks::{answers_a_call, arranged, exec, first_user, last_user, rig, Rig, ASK};
use crate::Core;

fn cli() -> Answerer {
    Answerer {
        label: "the TUI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

/// A conversation that starts one task, which counts to three and is done;
/// with `FAIL` in the conversation's message the task fails instead.
fn rig_with_a_task() -> Rig {
    rig(
        |req| {
            let (first, last) = (first_user(req), last_user(req));
            if first.contains("CHILD:") {
                return if first.contains("FAIL") {
                    Scripted::Fail(ProviderError::InvalidRequest {
                        status: 400,
                        message: "the tool schema was refused".into(),
                    })
                } else {
                    Scripted::text("Counted to three.")
                };
            }
            if answers_a_call(req) {
                return Scripted::text("Started it.");
            }
            if last.starts_with("START") {
                let brief = if last.contains("FAIL") {
                    "CHILD: FAIL count to three"
                } else {
                    "CHILD: count to three"
                };
                return Scripted::tools(
                    "Starting it.",
                    &[(
                        "t_task",
                        "task_create",
                        json!({"brief": brief, "budget_usd": 1.5, "arrangement": arranged()}),
                    )],
                );
            }
            Scripted::text("Fine.")
        },
        |_| {},
    )
}

/// Whether a conversation has settled: waiting on input, nothing in flight,
/// nothing scheduled.
fn settled(e: &Execution) -> bool {
    e.state == ExecState::Waiting
        && matches!(e.wake, None | Some(Wake::Input))
        && e.outstanding.is_empty()
        && e.wakes.is_empty()
}

/// Run a conversation's task to its end: the conversation's session, its
/// execution, and the task, each settled.
async fn ended_task(r: &Rig, ask: &str) -> (String, Execution, Execution) {
    let parent = crate::tests_tasks::parent_session(&r.core);
    turn(&r.core, &parent, ask).await;
    let task = crate::tests_tasks::only_task(&r.core, &parent);
    until("the task ends and its conversation settles", || {
        let t = crate::tests_tasks::exec(&r.core, &task.id);
        let c = crate::tests_tasks::parent_exec(&r.core, &parent);
        t.state.is_terminal() && settled(&c)
    })
    .await;
    let conv = crate::tests_tasks::parent_exec(&r.core, &parent);
    let task = crate::tests_tasks::exec(&r.core, &task.id);
    (parent, conv, task)
}

/// The execution board's view of an execution.
fn exec_view(core: &Core, id: &str) -> ExecutionView {
    let (_, views, _) = core.push.snapshot(1000);
    views.into_iter().find(|v| v.execution_id == id).unwrap()
}

fn cleared(core: &Core, id: &str) -> bool {
    exec_view(core, id).cleared_at_ms.is_some()
}

/// A restarted daemon's core, over a copy of `c`'s store taken now (copied
/// here, with no child process).
fn restarted(c: &Core) -> Arc<Core> {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let dest = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy(&e.path(), &dest);
            } else {
                std::fs::copy(e.path(), dest).unwrap();
            }
        }
    }
    let state = std::path::Path::new(&c.cfg.server.state_dir);
    let to = state.join("store-restarted");
    copy(&state.join("store"), &to);
    let store = crate::store::Store::open(&to).unwrap();
    let model = Arc::new(FakeProvider::default());
    Core::build(Parts::for_tests((*c.cfg).clone(), model, store)).unwrap()
}

fn rows_of(sessions: &[&str], executions: &[&str]) -> ListClearParams {
    ListClearParams {
        sessions: sessions.iter().map(|s| s.to_string()).collect(),
        executions: executions.iter().map(|s| s.to_string()).collect(),
        discord: None,
    }
}

/// A done task and its idle conversation clear in one frame with one row of
/// counts and ids; every view says so; a restart's seed still does; the
/// conversation's history is as it was; and a message to the conversation
/// brings it back by itself, with nothing written for it, while the task
/// stays cleared.
#[tokio::test]
async fn a_done_task_and_an_idle_conversation_clear_and_a_message_brings_the_conversation_back() {
    let r = rig_with_a_task();
    let (parent, conv, task) = ended_task(&r, ASK).await;
    assert_eq!(task.state, ExecState::Complete);
    r.core.push.ensure(&r.core).await.unwrap();
    assert!(!cleared(&r.core, &conv.id) && !cleared(&r.core, &task.id));
    let nodes = r.core.store.session_nodes(&parent).unwrap().len();

    let before = theseus_store::frames_written_here();
    let done = r
        .core
        .clear_rows(&rows_of(&[&parent], &[&task.id]), &cli())
        .unwrap();
    assert_eq!(
        theseus_store::frames_written_here() - before,
        1,
        "one frame"
    );
    assert!(done.refused.is_empty(), "{:?}", done.refused);
    assert_eq!(done.cleared.len(), 2);
    let row = &rows(&r.core, "list.cleared")[0];
    assert_eq!(row.data["count"], 2);
    assert_eq!(row.data["executions"], json!([conv.id, task.id]));
    assert_eq!(row.data["sessions"], json!([parent, task.session_id]));
    assert_eq!(
        row.data.as_object().unwrap().len(),
        4,
        "counts and ids only: {}",
        row.data
    );
    until("the board takes the clear", || {
        cleared(&r.core, &conv.id) && cleared(&r.core, &task.id)
    })
    .await;
    let v = exec_view(&r.core, &conv.id);
    assert_eq!(v.cleared_at_ms, Some(done.at_ms));
    assert_eq!(v.state, "waiting", "the record is as it was");
    assert_eq!(exec_view(&r.core, &task.id).state, "complete");
    assert_eq!(r.core.store.session_nodes(&parent).unwrap().len(), nodes);

    // Clearing again writes nothing and answers the same.
    let before = theseus_store::frames_written_here();
    let again = r
        .core
        .clear_rows(&rows_of(&[], &[&conv.id]), &cli())
        .unwrap();
    assert_eq!(again.cleared.len(), 1);
    assert_eq!(theseus_store::frames_written_here(), before);

    // A restart, and its seed from the store: still cleared.
    let restart = restarted(&r.core);
    restart.push.ensure(&restart).await.unwrap();
    assert!(cleared(&restart, &conv.id) && cleared(&restart, &task.id));

    // A message: the conversation is back, the task is not.
    let marks = rows(&r.core, "list.cleared").len();
    turn(&r.core, &parent, "and one more thing").await;
    until("the conversation comes back", || {
        !cleared(&r.core, &conv.id)
    })
    .await;
    assert!(cleared(&r.core, &task.id));
    assert_eq!(
        rows(&r.core, "list.cleared").len(),
        marks,
        "nothing written for it"
    );
}

/// A wake that fires on a cleared conversation brings it back by itself.
#[tokio::test]
async fn a_wake_that_fires_brings_a_cleared_conversation_back() {
    let r = rig_with_a_task();
    let (parent, conv, _) = ended_task(&r, ASK).await;
    r.core.push.ensure(&r.core).await.unwrap();
    r.core
        .clear_rows(&rows_of(&[&parent], &[]), &cli())
        .unwrap();
    until("the board takes the clear", || cleared(&r.core, &conv.id)).await;
    r.core.kernel.wake(&conv.id, "wake").unwrap();
    until("the conversation comes back", || {
        !cleared(&r.core, &conv.id)
    })
    .await;
    until("its turn ends", || {
        settled(&crate::tests_tasks::parent_exec(&r.core, &parent))
    })
    .await;
    assert!(!cleared(&r.core, &conv.id), "it stays back once it rests");
}

/// `list.unclear` brings a row back, with its own row; a row not cleared is
/// said so.
#[tokio::test]
async fn unclear_brings_a_row_back() {
    let r = rig_with_a_task();
    let (_, _, task) = ended_task(&r, ASK).await;
    r.core.push.ensure(&r.core).await.unwrap();
    r.core
        .clear_rows(&rows_of(&[], &[&task.id]), &cli())
        .unwrap();
    until("the board takes the clear", || cleared(&r.core, &task.id)).await;
    let back = r
        .core
        .unclear_rows(&rows_of(&[&task.session_id], &[]), &cli())
        .unwrap();
    assert_eq!(back.restored.len(), 1);
    assert!(back.not_cleared.is_empty());
    until("the row comes back", || !cleared(&r.core, &task.id)).await;
    let row = &rows(&r.core, "list.uncleared")[0];
    assert_eq!(row.data["executions"], json!([task.id]));
    let none = r
        .core
        .unclear_rows(&rows_of(&[], &[&task.id]), &cli())
        .unwrap();
    assert!(none.restored.is_empty());
    assert_eq!(none.not_cleared, vec![task.id.clone()]);
}

/// A failed task that still asks is refused with words, and once dismissed
/// it clears; an id that names nothing is refused; a call whose every row is
/// refused writes nothing.
#[tokio::test]
async fn a_failure_must_be_dismissed_first_and_refusals_write_nothing() {
    let r = rig_with_a_task();
    let (_, _, task) = ended_task(&r, "START: FAIL, run this as a background task, please").await;
    assert_eq!(task.state, ExecState::Failed);
    let before = theseus_store::frames_written_here();
    let out = r
        .core
        .clear_rows(&rows_of(&["ses_nothing"], &[&task.id]), &cli())
        .unwrap();
    assert!(out.cleared.is_empty());
    let whys: Vec<&str> = out.refused.iter().map(|x| x.why.as_str()).collect();
    assert_eq!(
        whys,
        [
            "no conversation or execution ses_nothing to clear",
            "it failed and still asks for you: dismiss it first"
        ]
    );
    assert_eq!(theseus_store::frames_written_here(), before);
    r.core.dismiss_failure(&task.id, &cli()).unwrap();
    let out = r
        .core
        .clear_rows(&rows_of(&[], &[&task.id]), &cli())
        .unwrap();
    assert_eq!(out.cleared.len(), 1, "{:?}", out.refused);
}

/// Only the owner clears or brings back, from a private place: a person in a
/// shared place and an MCP client are refused, a row each, and nothing is
/// written.
#[tokio::test]
async fn only_the_owner_clears() {
    let r = rig_with_a_task();
    let (parent, _, _) = ended_task(&r, ASK).await;
    let stranger = Answerer {
        label: "discord:777".into(),
        surface: Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: "777".into(),
            channel_id: "9001".into(),
            guild_id: Some("7".into()),
        }),
        agent: None,
    };
    let mcp = Answerer {
        label: "an MCP client".into(),
        surface: Surface::Mcp,
        discord: None,
        agent: None,
    };
    for who in [stranger.clone(), mcp] {
        let e = r
            .core
            .clear_rows(&rows_of(&[&parent], &[]), &who)
            .unwrap_err();
        assert!(
            e.downcast_ref::<Refusal>().is_some(),
            "{}: {e:#}",
            who.label
        );
    }
    let e = r
        .core
        .unclear_rows(&rows_of(&[&parent], &[]), &stranger)
        .unwrap_err();
    assert!(e.downcast_ref::<Refusal>().is_some(), "{e:#}");
    assert_eq!(rows(&r.core, "approval.refused").len(), 3);
    assert!(rows(&r.core, "list.cleared").is_empty());
}

/// An execution in memory, for the words of a refusal.
fn execution(kind: SessionKind, state: ExecState, wake: Option<Wake>) -> Execution {
    Execution {
        id: "exe_0000a1b2c3".into(),
        schema: 2,
        session_id: "ses_0000d4e5f6".into(),
        kind,
        state,
        authority: Authority::default(),
        budget: Budget::new(2_000_000),
        wake,
        outstanding: vec![],
        queued_results: vec![],
        parent: None,
        reports_to: None,
        reports: vec![],
        wakes: vec![],
        wake_parent: false,
        report_wakes: vec![],
        helper: None,
        stopped: None,
        turns: 3,
        interrupted: 0,
        resume_pending: false,
        cancel: None,
        ended_reason: None,
        dismissed: None,
        retry_of: None,
        created_at_ms: 1,
        updated_at_ms: 2,
    }
}

/// Every refusal says why in words: working, a task not done, a question, a
/// call in flight, a wake or a routine scheduled, a failure not dismissed;
/// a conversation waiting on input, and a done task, are clear to go.
#[tokio::test]
async fn each_refusal_says_why_in_words() {
    use ExecState as S;
    use SessionKind::{Conversation as C, Task as T};
    let r = rig_with_a_task();
    let why = |e: &Execution, q: usize| r.core.why_not_cleared(e, q).unwrap();
    let input = Some(Wake::Input);
    assert_eq!(why(&execution(C, S::Waiting, input.clone()), 0), None);
    assert_eq!(why(&execution(C, S::Cancelled, None), 0), None);
    assert_eq!(why(&execution(T, S::Complete, None), 0), None);
    let said = |e: Execution, q: usize| why(&e, q).unwrap_or_default();
    assert_eq!(said(execution(C, S::Running, None), 0), "it is working");
    assert_eq!(said(execution(T, S::Queued, None), 0), "it is working");
    assert_eq!(
        said(execution(T, S::Waiting, input.clone()), 0),
        "the task is not done: it is waiting"
    );
    assert_eq!(
        said(execution(T, S::Failed, None), 0),
        "it failed and still asks for you: dismiss it first"
    );
    assert_eq!(
        said(execution(C, S::Waiting, input.clone()), 2),
        "it waits on you: 2 questions"
    );
    let confirm = Some(Wake::Confirm {
        confirm_id: "cor_1".into(),
    });
    assert_eq!(
        said(execution(C, S::Waiting, confirm), 0),
        "it waits on you"
    );
    let mut busy = execution(C, S::Waiting, input.clone());
    busy.outstanding = vec!["cor_job".into()];
    assert_eq!(said(busy, 0), "a call it made is still running");
    let mut woken = execution(C, S::Waiting, input);
    woken.wakes = vec![PendingWake {
        id: "wak_1".into(),
        due_at_ms: theseus_protocol::now_unix_ms() + 3_600_000,
        ..Default::default()
    }];
    assert!(
        said(woken, 0).starts_with("it has something scheduled: a wake at "),
        "a wake is said with its time"
    );
}

/// A view that needs you or works never says cleared, whatever the mark.
#[test]
fn a_view_that_needs_you_is_never_cleared() {
    use theseus_protocol::list_clear::ClearMark;
    let mut marks = std::collections::HashMap::new();
    marks.insert(
        "exe_0000a1b2c3".to_string(),
        ClearMark { at_ms: 7, upto: 50 },
    );
    let e = execution(
        SessionKind::Conversation,
        ExecState::Waiting,
        Some(Wake::Input),
    );
    let mut v = crate::push::view(&e, vec![], None, 40, 1);
    assert_eq!(crate::push::board_cleared_at(&marks, 50, &v), Some(7));
    assert_eq!(
        crate::push::board_cleared_at(&marks, 51, &v),
        None,
        "a newer record is activity"
    );
    v.attention.level = Level::NeedsYou;
    assert_eq!(crate::push::board_cleared_at(&marks, 50, &v), None);
    v.attention.level = Level::Working;
    assert_eq!(crate::push::board_cleared_at(&marks, 50, &v), None);
}

/// Issue 155, through whole cores: a task that failed under a conversation at rest is on the work board after a restart, as
/// every surface asks for it (`limit: 0`), until the owner dismisses it; then it asks for no one, and its record stays.
#[tokio::test]
async fn a_failure_is_on_the_board_after_a_restart_until_it_is_dismissed() {
    let r = rig_with_a_task();
    let (_, conv, task) = ended_task(&r, &format!("{ASK} FAIL")).await;
    assert_eq!(task.state, ExecState::Failed);
    let board = |core: &Arc<Core>| -> Vec<String> {
        let (_, views, _) = core
            .push
            .work_snapshot(0, &crate::push::WorkScope::default());
        views.into_iter().map(|v| v.id).collect()
    };
    let restart = restarted(&r.core);
    restart.push.ensure(&restart).await.unwrap();
    let ids = board(&restart);
    assert!(ids.contains(&conv.id) && ids.contains(&task.id), "{ids:?}");
    restart.dismiss_failure(&task.id, &cli()).unwrap();
    until("the board hears it", || !board(&restart).contains(&task.id)).await;
    assert_eq!(
        restart.kernel.execution(&task.id).unwrap().unwrap().state,
        ExecState::Failed
    );
}

/// A role that reported is not cleared from under a panel that lives, whichever surface asks (issue 156); once the panel ends
/// it is.
#[tokio::test]
async fn a_live_panels_role_is_not_cleared_until_the_panel_ends() {
    let r = rig_with_a_task();
    let (parent, _, task) = ended_task(&r, ASK).await;
    let meta = |key: &str, v: serde_json::Value| {
        let rec =
            theseus_store::NewRecord::json(theseus_store::kinds::META, Some(key), &v).unwrap();
        r.core.store.append(&[rec]).unwrap();
    };
    let panel = |ended: Option<&str>| {
        let mut p = json!({"id": "pnl_1", "title": "Cache design", "session": parent, "rounds": 2, "round": 1,
            "roles": [{"name": "architect", "brief": "b"}], "waves": [["architect"]], "wave": 0, "rerun": [],
            "open": [], "verdicts": [], "each_usd": 1.0,
            "runs": [{"role": "architect", "round": 1, "session": task.session_id, "execution": task.id}]});
        if let Some(why) = ended {
            p["ended"] = json!(why);
        }
        p
    };
    meta("task.panel.pnl_1", panel(None));
    meta(
        &format!("task.panel_of.{}", task.session_id),
        json!({"panel": "pnl_1", "role": "architect"}),
    );
    let clear = || {
        r.core
            .clear_rows(&rows_of(&[], &[&task.id]), &cli())
            .unwrap()
    };
    let no = clear();
    assert!(no.cleared.is_empty());
    assert!(
        no.refused[0].why.contains("its panel has not ended"),
        "{:?}",
        no.refused
    );
    // Nor is the conversation it hangs from, which would take the panel out of the list with it.
    let over = r
        .core
        .clear_rows(&rows_of(&[&parent], &[]), &cli())
        .unwrap();
    assert!(over.cleared.is_empty());
    assert!(
        over.refused[0].why.contains("a panel under it"),
        "{:?}",
        over.refused
    );
    meta(
        "task.panel.pnl_1",
        panel(Some("every check passed in round 1")),
    );
    assert_eq!(clear().cleared.len(), 1);
}

/// An ended panel goes as one: while a role of it failed and still asks for the owner, no other role of it is cleared
/// (Discord's Clear done asks for each row by itself).
#[tokio::test]
async fn an_ended_panel_is_not_cleared_by_halves() {
    let r = rig_with_a_task();
    let (parent, _, good) = ended_task(&r, ASK).await;
    let (_, _, bad) = ended_task(&r, &format!("{ASK} FAIL")).await;
    assert_eq!(bad.state, ExecState::Failed);
    let run = |role: &str, e: &Execution| json!({"role": role, "round": 1, "session": e.session_id, "execution": e.id});
    let role = |name: &str| json!({"name": name, "brief": "b"});
    let meta = |key: &str, v: serde_json::Value| {
        let rec =
            theseus_store::NewRecord::json(theseus_store::kinds::META, Some(key), &v).unwrap();
        r.core.store.append(&[rec]).unwrap();
    };
    meta(
        "task.panel.pnl_1",
        json!({"id": "pnl_1", "title": "Cache design", "session": parent, "rounds": 1, "round": 1,
        "roles": [role("architect"), role("writer")], "waves": [["architect"], ["writer"]], "wave": 2, "rerun": [], "open": [],
        "runs": [run("architect", &good), run("writer", &bad)], "verdicts": [], "each_usd": 1.0, "ended": "it is over"}),
    );
    for (e, name) in [(&good, "architect"), (&bad, "writer")] {
        meta(
            &format!("task.panel_of.{}", e.session_id),
            json!({"panel": "pnl_1", "role": name}),
        );
    }
    let both = || {
        r.core
            .clear_rows(&rows_of(&[], &[&good.id, &bad.id]), &cli())
            .unwrap()
    };
    let no = both();
    assert!(no.cleared.is_empty() && no.refused.len() == 2, "{no:?}");
    // Dismissed as one too, by the panel's own id: a stranger's word does nothing, and a second one finds nothing left.
    let dismiss = |who: Answerer| r.core.dismiss_panel("pnl_1", &who);
    assert!(dismiss(crate::test_support::stranger()).is_err());
    assert!(exec(&r.core, &bad.id).dismissal().is_none());
    dismiss(cli()).unwrap();
    assert!(exec(&r.core, &bad.id).dismissal().is_some());
    let again = dismiss(cli()).unwrap_err().to_string();
    assert!(again.contains("still asks for you"), "{again}");
    assert_eq!(both().cleared.len(), 2);
}

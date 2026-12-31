//! A task's model (theseus-ypnxt.7): `task.start` with no profile inherited the
//! parent's `last_target`, and a task's first turn (the driver's, with no
//! message of its own) asked route.v8 nothing, so the routed arm was never
//! what a task paid. The rig is `tests_route`'s, with the driver running the
//! tasks and a fake Jev scripted for the brief's class.

use theseus_judge::fake::{FakeJev, FakeMode};
use theseus_kernel::ExecState;
use theseus_protocol::task_start::{TaskStartParams, TaskStartResult};

use crate::approval::{Answerer, Surface};
use crate::routing::model::OPUS;
use crate::session::{SessionRecord, TargetRef};
use crate::test_support::until_event;
use crate::tests_route::{decided, mode, session, Rig};
use crate::tests_tasks::exec;

pub(crate) fn cli() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

/// A rig whose Home last ran on `parent`, with the driver taking tasks' turns.
fn rig_from(jev: Option<&FakeJev>, parent: &str, tweak: impl FnOnce(&mut crate::Config)) -> Rig {
    rig_from_parts(jev, parent, tweak, |_| {})
}

/// [`rig_from`], with `parts` edited after the load's check.
fn rig_from_parts(
    jev: Option<&FakeJev>,
    parent: &str,
    tweak: impl FnOnce(&mut crate::Config),
    parts: impl FnOnce(&mut crate::rpc::Parts),
) -> Rig {
    let r = crate::tests_route::rig_parts(jev, 4, tweak, parts);
    tokio::spawn(crate::harness::drive(r.core.clone()));
    let home = r.core.home().unwrap();
    let (live, _) = r.core.live_profile();
    let at = r
        .core
        .runner
        .resolve_target(&live, Some(parent), None, None)
        .unwrap();
    let mut rec: SessionRecord = r.core.store.get_session(&home.session_id).unwrap().unwrap();
    rec.last_target = Some(TargetRef::from(&at));
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    r
}

pub(crate) fn params(brief: &str, profile: Option<&str>) -> TaskStartParams {
    TaskStartParams {
        brief: brief.into(),
        profile: profile.map(str::to_string),
        ..Default::default()
    }
}

/// Start a task and wait for its first turn to end; its session record.
pub(crate) async fn run(r: &Rig, p: &TaskStartParams) -> (TaskStartResult, SessionRecord) {
    let started = r.core.task_start(p, cli()).unwrap();
    let id = started.session_id.replacen("ses_", "exe_", 1);
    until_event("the task's first turn", || {
        exec(&r.core, &id).state == ExecState::Complete
    })
    .await;
    let rec = session(&r.core, &started.session_id);
    (started, rec)
}

/// The model of the one request the task's turn sent.
fn ran_on(r: &Rig) -> String {
    let all: Vec<_> = r
        .claude
        .requests()
        .into_iter()
        .chain(r.zai.requests())
        .collect();
    assert_eq!(all.len(), 1, "one model call: the task's own turn");
    all[0].model.clone()
}

pub(crate) const BRIEF: &str = "Fix the typo in the quay notice.";

/// Only a trivial brief runs on Haiku (theseus-31pgz).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trivial_brief_runs_on_haiku() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "trivial", 0.95);
    let r = rig_from(Some(&jev), "fable", |_| {});
    let (_, rec) = run(&r, &params("Say hello to the quay.", None)).await;
    assert_eq!(ran_on(&r), "claude-haiku-5-5");
    assert_eq!(rec.last_target.unwrap().profile, "haiku");
}

/// A design brief from a cheap conversation goes up: the base is the class's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_design_brief_from_a_cheap_conversation_goes_to_opus() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "sophisticated", 0.95);
    let r = rig_from(Some(&jev), "sonnet", |_| {});
    let (_, rec) = run(&r, &params("Weigh two designs for the quay ledger.", None)).await;
    assert_eq!(ran_on(&r), OPUS);
    assert_eq!(rec.last_target.unwrap().profile, "opus");
}

/// A brief is never cache-held, however big the parent: `decide_brief` asks
/// the rule with `est_tokens: 0`, so even a cold line of 1 token lets Jev's
/// pick move the task at once (theseus-7l8lr.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_brief_is_never_cache_held_whatever_the_cold_line() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "sophisticated", 0.95);
    let r = rig_from(Some(&jev), "sonnet", |c| c.routing.cold_switch_tokens = 1);
    let (_, rec) = run(&r, &params("Weigh two designs for the quay ledger.", None)).await;
    assert_eq!(decided(&r.core.store)[0]["reason"], "verdict");
    assert_eq!(ran_on(&r), OPUS);
    assert_eq!(rec.last_target.unwrap().profile, "opus");
}

/// Jev off: the parent's model, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_runs_on_its_parents_model_with_jev_off() {
    let r = rig_from(None, "fable", |c| c.judge.enabled = false);
    let (_, rec) = run(&r, &params(BRIEF, None)).await;
    assert_eq!(ran_on(&r), "claude-fable-5-2");
    assert_eq!(rec.last_target.unwrap().profile, "fable");
    assert!(decided(&r.core.store).is_empty());
}

/// A verdict under its class's bar: the parent's model.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_verdict_under_its_bar_leaves_the_parents_model() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "routine_coding", 0.1);
    let r = rig_from(Some(&jev), "fable", |_| {});
    let (_, rec) = run(&r, &params(BRIEF, None)).await;
    assert_eq!(ran_on(&r), "claude-fable-5-2");
    assert_eq!(rec.last_target.unwrap().profile, "fable");
    assert_eq!(decided(&r.core.store)[0]["reason"], "unsure");
}

/// A verdict past the route wait: the parent's model for the first turn, and
/// the verdict, released, sets no base now and waits for no later message.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_verdict_sets_no_base() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "routine_coding", 0.95);
    jev.set_mode(FakeMode::Held);
    let r = rig_from(Some(&jev), "fable", |c| {
        c.routing.max_wait_ms = 300;
        c.judge.total_secs = 30;
    });
    let (started, rec) = run(&r, &params(BRIEF, None)).await;
    assert_eq!(ran_on(&r), "claude-fable-5-2");
    assert_eq!(rec.last_target.unwrap().profile, "fable");
    assert_eq!(decided(&r.core.store)[0]["reason"], "late");
    jev.release();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!r.core.runner.judge.has_late(&started.session_id));
    let after = session(&r.core, &started.session_id);
    assert_eq!(after.last_target.unwrap().profile, "fable");
}

/// A profile asked for is a pin, before and after: the task runs on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_started_with_a_profile_runs_on_it() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "routine_coding", 0.95);
    let r = rig_from(Some(&jev), "fable", |_| {});
    let (_, rec) = run(&r, &params(BRIEF, Some("opus"))).await;
    assert_eq!(ran_on(&r), OPUS);
    assert_eq!(rec.last_target.unwrap().profile, "opus");
    assert_eq!(jev.connections(), 0, "a pinned task asks nothing");
}

/// A task a model starts is told, not asked.
fn told(c: &mut crate::Config) {
    c.policy.enforcement = crate::policy::Posture::Notify;
}

/// A conversation on GLM whose model starts a task with `call`: the started task's session, once its first turn ended.
async fn started_by_a_model(r: &Rig, mut call: serde_json::Value) -> SessionRecord {
    call["arrangement"] = crate::tests_tasks::arranged();
    r.zai.when_tool(
        "task_create",
        crate::provider::Scripted::tools("Starting it.", &[("t_task", "task_create", call)]),
    );
    crate::tests_route::turn(&r.core, None, crate::tests_tasks::ASK, Some("glm")).await;
    let task = || {
        (r.core.kernel.executions().unwrap().into_iter())
            .find(|e| e.kind == theseus_protocol::SessionKind::Task)
    };
    assert!(
        task().is_some(),
        "no task: {:?}",
        r.zai.requests().last().map(|q| q.messages.clone())
    );
    until_event("the task's first turn", || {
        task().is_some_and(|t| t.state == ExecState::Complete)
    })
    .await;
    session(&r.core, &task().unwrap().session_id)
}

/// A task Theseus starts himself, with no model named, is put to Jev as one the owner starts is: its first turn runs
/// on the model and at the effort its brief needs, not on whatever its conversation runs on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_a_model_starts_runs_on_what_its_brief_needs() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "routine_coding", 0.95);
    jev.script(
        "effort",
        theseus_judge::fake::Scripted::Choice {
            option: "medium".into(),
            confidence: 0.95,
        },
    );
    let r = rig_from(Some(&jev), "fable", told);
    let task = started_by_a_model(&r, serde_json::json!({"brief": BRIEF})).await;
    assert_eq!(task.last_target.as_ref().unwrap().profile, "sonnet");
    assert!(crate::turn::brief_step::marked(
        &r.core.store,
        &task.session_id
    ));
    let row = (decided(&r.core.store).into_iter())
        .find(|d| d["reason"] == "verdict")
        .expect("Jev was asked about the brief");
    assert_eq!(row["effort_ran"], "medium", "{row}");
}

/// A model named in the call is the task's, and nothing is asked about its brief.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_a_model_starts_on_a_named_profile_keeps_it() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "routine_coding", 0.95);
    let r = rig_from(Some(&jev), "fable", told);
    let call = serde_json::json!({"brief": BRIEF, "profile": "opus"});
    let task = started_by_a_model(&r, call).await;
    assert_eq!(task.last_target.as_ref().unwrap().profile, "opus");
    assert!(!crate::turn::brief_step::marked(
        &r.core.store,
        &task.session_id
    ));
}

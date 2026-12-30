//! Whose words are the owner's own (`owner_words`, `rpc/own_words.rs`), seen where they go: `todo.v1` is asked about
//! his own messages alone (issues 57 and 167), in the request the other inbound packs ride, whose cost its packs split.

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_judge::fake::FakeJev;
use theseus_kernel::ExecState;

use crate::approval::{Client, Surface};
use crate::peer_proc::Behind;
use crate::tests_call::{call_as, call_on};
use crate::tests_judge::kinds;
use crate::tests_route::{mode, rig};

/// The requests that ask `todo.v1`.
fn asked_todo(jev: &FakeJev) -> Vec<Value> {
    let asks = |b: &Value| {
        let of = |q: &serde_json::Map<String, Value>| q.keys().any(|k| k.starts_with("todo.v1/"));
        b["questions"].as_object().is_some_and(of)
    };
    (jev.seen().into_iter().map(|s| s.body))
        .filter(asks)
        .collect()
}

/// Wait (on the runtime's timer) until `f` holds.
async fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(20), "waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The same words from an agent's CLI and web connections, with no marker, are not taken for the
/// owner's; the owner's own on the CLI are.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_cli_and_web_turn_with_no_marker_is_not_his() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "chat", 0.95);
    let r = rig(Some(&jev), 3, |_| {});
    let say = || json!({"input": "remind me to tar the moors"});
    for surface in [Surface::Cli, Surface::Web] {
        let agent = Client::new(format!("{}#agent", surface.as_str()), surface)
            .behind(Behind::Agent("claude".into()));
        let res = call_as(&r.core, agent, "turn.submit", say()).await;
        assert!(res.error.is_none(), "{surface:?}: {:?}", res.error);
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        asked_todo(&jev).is_empty(),
        "an agent's words were put to Jev"
    );
    let res = call_on(&r.core, Surface::Cli, "turn.submit", say()).await;
    assert!(res.error.is_none(), "{:?}", res.error);
    until("his own", || asked_todo(&jev).len() == 1).await;
}

/// The owner's message starts a task: its first turn (the brief its parent wrote), the wake's
/// turn that continues it, and the parent's turn its report starts are not his words. (These three
/// are the runner's own turns, never `turn.submit`'s, so no note is ever made for them.)
#[tokio::test]
async fn a_tasks_a_wakes_and_a_reports_turn_are_not_his() {
    use crate::tests_task_wakes::{exec, life_with, only_task, parent_session, until as within};
    let jev = FakeJev::start().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let l = life_with(dir.path(), |p| {
        p.cfg.judge.enabled = true;
        p.cfg.judge.api_base = jev.base();
        // Past the turns' own work, below a wait's 20 s guard.
        p.cfg.judge.total_secs = 10;
        crate::tests_inbound::inbound_only(&mut p.cfg);
        p.secrets = crate::tests_judge::board();
    });
    // The owner's DM, as the task tests bind it. Her message is noted as `turn.submit` notes the
    // owner's own, and her turn run as the task tests run it: the inbound
    // step's note and its task check decide each of the four turns.
    let parent = parent_session(&l.core);
    let said = "START CHILD AGAIN 3s: check the build";
    l.core.runner.own_words.note_his(&parent, said);
    crate::test_support::turn(&l.core, &parent, said).await;
    let task = only_task(&l.core, &parent);
    let pid = task.parent.clone().unwrap();
    within("the task's report and the parent's turn", 30, || {
        let p = exec(&l.core, &pid);
        exec(&l.core, &task.id).state == ExecState::Complete
            && p.turns == 2
            && p.state == ExecState::Waiting
    })
    .await;
    assert_eq!(
        exec(&l.core, &task.id).turns,
        2,
        "the first turn, and the wake's"
    );
    // The sink's window, and then some.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    let asked = asked_todo(&jev);
    assert_eq!(asked.len(), 1, "the owner's own message alone");
    // Hers, not the task's brief (which has no `START`).
    let words = asked[0].to_string();
    assert!(words.contains(said), "{words}");
    l.stop().await;
}

/// The inbound batch's cost is split between its packs by question count, at
/// unequal weights: `classify.v6` and `todo.v1` (issue 167)
/// ride one call, each row names that call, and their costs are the call's,
/// split as `batch::shares` splits it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_batchs_packs_split_its_cost_by_question_count() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "chat", 0.95);
    let r = rig(Some(&jev), 1, |_| {});
    let say = json!({"input": "what changed in the harbour schedule"});
    let res = call_on(&r.core, Surface::Cli, "turn.submit", say).await;
    assert!(res.error.is_none(), "{:?}", res.error);
    let of = |pack: &str| -> Option<Value> {
        (kinds(&r.core.store, "judge.call").into_iter())
            .map(|row| row.data)
            .find(|d| d["pack"] == pack)
    };
    const PACKS: [&str; 2] = ["classify.v6", "todo.v1"];
    until("a row each", || PACKS.iter().all(|p| of(p).is_some())).await;
    let all = PACKS.map(|p| of(p).unwrap());
    let n = |d: &Value, k: &str| d[k].as_u64().unwrap();
    for d in &all {
        assert_eq!(d["call"]["id"], all[0]["call"]["id"], "one call");
        assert_eq!(d["call"]["packs"], 2, "{d}");
        assert!(n(d, "questions") > 0 && n(d, "cost_micros") > 0, "{d}");
    }
    let asked = all.each_ref().map(|d| n(d, "questions") as usize);
    let costs = all.each_ref().map(|d| n(d, "cost_micros"));
    assert!(
        asked[0] > asked[1] && costs[0] > costs[1],
        "{asked:?} {costs:?}"
    );
    let whole: usize = asked.iter().sum();
    assert_eq!(all[0]["call"]["questions"].as_u64(), Some(whole as u64));
    let shares = theseus_judge::batch::shares(costs.iter().sum(), &asked);
    assert_eq!(shares, costs);
}

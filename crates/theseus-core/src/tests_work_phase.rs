//! What works now and how far it is, over real records.

use serde_json::json;
use theseus_protocol::{now_unix_ms, TaskListParams};

use super::*;
use crate::rewind::{Before, PreImage};
use crate::tests_task_graph::{rig_on, session, turn, Rig};

fn rig() -> Rig {
    rig_on(tempfile::tempdir().unwrap(), |_| {})
}

fn lands(core: &Core, session: &str, call: &str, step: Step) {
    let l = Landing {
        call: call.into(),
        session: session.into(),
        title: "Mend the pier".into(),
        at_ms: now_unix_ms(),
        step,
        ..Landing::default()
    };
    book::add(&core.store, l).unwrap();
}

fn at_work(core: &Core) -> Vec<(String, Pill, Option<String>)> {
    let p = TaskListParams {
        needs: true,
        ..Default::default()
    };
    let got = core.task_list(p).unwrap().at_work;
    got.into_iter().map(|w| (w.id, w.pill, w.title)).collect()
}

/// KEY (seen live 01-01): his conversation built and tested, and then landed, and the page said that nothing worked, since no
/// turn of it ran.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_at_work_is_listed_and_so_is_its_landing() {
    let r = rig();
    let s = session(&r.core);
    r.core.push.ensure(&r.core).await.unwrap();
    assert_eq!(at_work(&r.core), []);
    let build = json!({"command": "sleep 30; cargo check --version", "background": true});
    r.calls(&[("proc_run", build)]);
    turn(&r.core, &s, "go on").await;
    let tests = (s.clone(), Pill::Testing, None);
    for _ in 0..100 {
        if at_work(&r.core) == std::slice::from_ref(&tests) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(at_work(&r.core), std::slice::from_ref(&tests));

    lands(&r.core, &s, "act_1", Step::Waits);
    let pier = Some("Mend the pier".to_string());
    assert_eq!(
        at_work(&r.core),
        [tests.clone(), ("act_1".into(), Pill::Landing, pier)]
    );
    assert_eq!(r.core.landings_under_way().len(), 1);
    // Live: nothing of it is at work any more, and the conversation is not called so.
    book::of(&r.core.store, "act_1", |l| l.step = Step::Live).unwrap();
    assert_eq!(at_work(&r.core), [tests]);
}

/// KEY: each word of a run comes from its own record, the first that holds; with none it works, and no more is said.
#[tokio::test]
async fn how_far_a_run_is_comes_from_the_record() {
    let r = rig();
    let core = &r.core;
    let who = theseus_kernel::Authority::default();
    let mut e = (core.kernel)
        .open_execution("ses_run", SessionKind::Task, who, None, None)
        .unwrap();
    let mut p = core.phases();
    (e.state, e.wake) = (ExecState::Queued, None);
    p.open.insert("ses_run".into(), e.clone());
    assert_eq!(p.of("ses_run"), Some(Pill::NotStarted), "no place is free");
    e.state = ExecState::Waiting;
    e.wake = Some(Wake::DueAt {
        at_ms: theseus_protocol::task_pause::IN_LINE_AT_MS,
    });
    p.open.insert("ses_run".into(), e.clone());
    assert_eq!(p.of("ses_run"), Some(Pill::NotStarted), "it is in line");
    (e.state, e.wake, e.turns) = (ExecState::Running, None, 1);
    p.open.insert("ses_run".into(), e);
    assert_eq!(p.of("ses_run"), Some(Pill::Working));
    assert_eq!(p.of("ses_other"), None);

    // A note outside any checkout is no change of code; a file in one is.
    let dir = tempfile::tempdir().unwrap();
    let edit = |call: &str, path: std::path::PathBuf, at_ms: u64| {
        let i = PreImage {
            session_id: "ses_run".into(),
            call_id: call.into(),
            tool: "fs.write".into(),
            path: path.to_string_lossy().into(),
            before: Before::Absent,
            after: Some("d1".into()),
            added: 1,
            removed: 0,
            at_ms,
        };
        core.store.append(&[i.record(0).unwrap()]).unwrap();
    };
    edit("c1", dir.path().join("note.txt"), 1);
    assert_eq!(p.of("ses_run"), Some(Pill::Working));
    std::fs::create_dir_all(dir.path().join("repo/.git")).unwrap();
    edit("c2", dir.path().join("repo/pier.rs"), 1);
    assert_eq!(p.of("ses_run"), Some(Pill::Coding));

    lands(core, "ses_run", "act_1", Step::Live);
    p.landings = book::read(&core.store).unwrap();
    assert_eq!(p.of("ses_run"), Some(Pill::Live));
    // It notes something outside, and then goes on with the next change: what is being written is not live.
    let later = now_unix_ms() + 1_000;
    edit("c3", dir.path().join("note.txt"), later);
    assert_eq!(p.of("ses_run"), Some(Pill::Live));
    edit("c4", dir.path().join("repo/quay.rs"), later);
    assert_eq!(p.of("ses_run"), Some(Pill::Coding));
    p.checked.insert("ses_run".into());
    assert_eq!(p.of("ses_run"), Some(Pill::InReview));
    p.jobs.insert("ses_run".into(), false);
    assert_eq!(p.of("ses_run"), Some(Pill::InReview));
    p.jobs.insert("ses_run".into(), true);
    assert_eq!(p.of("ses_run"), Some(Pill::Testing));
    lands(core, "ses_run", "act_2", Step::Merged);
    p.landings = book::read(&core.store).unwrap();
    assert_eq!(p.of("ses_run"), Some(Pill::Landing));
    // A run that has ended lands still; once that is over, nothing of it is at work.
    p.open.clear();
    assert_eq!(p.of("ses_run"), Some(Pill::Landing));
    p.landings.pop();
    assert_eq!(p.of("ses_run"), None);
}

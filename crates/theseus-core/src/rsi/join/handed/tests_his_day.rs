//! The whole of build 325 in one piece, over a whole core with its driver: he asks for a small change in his DM; a task writes,
//! commits and lands it; in the middle he pauses everything, asks what goes on, and lets it go on; and it serves.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use theseus_kernel::ExecState;

use super::tests::desk_parts;
use crate::approval::Answerer;
use crate::config::self_improve::SelfInstall;
use crate::outbox::{body_of, NOW_KEY};
use crate::provider::{ProviderRequest, Scripted};
use crate::rpc::Core;
use crate::rsi::join::tests::git;
use crate::rsi::join::tests_publish::cards;
use crate::test_support::{turn, until, until_event};
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, last_user, only_task, parent_session, posts, Model,
    ASK,
};

/// What the models say: his DM's starts the task and reads how the work stands, the task's commits in `at` and lands.
fn says(req: &ProviderRequest, at: &str) -> Scripted {
    let (first, last) = (first_user(req), last_user(req));
    if first.contains("CHILD:") {
        let calls = json!(req.messages).to_string();
        return match calls.matches("\"tool_result\"").count() {
            0 => {
                let line = format!("cd {at} && echo trimmed > sails.txt && git add -A && git -c user.name=b -c user.email=b@example.com commit -q -m 'trim the sails'");
                Scripted::tools(
                    "",
                    &[("c1", "proc_run", json!({"argv": ["sh", "-c", line]}))],
                )
            }
            1 => {
                let land = json!({"title": "Trim the sails", "dir": at});
                Scripted::tools("", &[("c2", "work_land", land)])
            }
            _ => Scripted::text("The sails are trimmed."),
        };
    }
    match last.as_str() {
        _ if answers_a_call(req) => Scripted::text("It is as the text above says."),
        l if l.starts_with("START") => {
            let task = json!({"brief": "CHILD: trim the sails and land it", "title": "Trim the sails", "budget_usd": 5.0,
                              "arrangement": arranged()});
            Scripted::tools("Starting it.", &[("t1", "task_create", task)])
        }
        l if l.starts_with("What are you doing") => {
            Scripted::tools("", &[("t2", "look_work", json!({"what": ["running"]}))])
        }
        _ => Scripted::text("Fine."),
    }
}

/// The last of `session`, for a failure to say.
fn last_said(core: &Core, session: &str) -> String {
    let all = core.store.session_nodes(session).unwrap();
    let last = (all.iter().rev().take(8)).map(|(_, n)| format!("{:.400}", format!("{:?}", n.body)));
    last.collect::<Vec<_>>().join("\n")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn he_asks_for_a_change_pauses_it_asks_lets_it_go_on_and_it_serves() {
    let at = Arc::new(Mutex::new(String::new()));
    let theirs = at.clone();
    let (model, mut entered) = Model::of(move |req| says(req, &theirs.lock().unwrap()));
    *model.hold.lock().unwrap() = Some("CHILD:".into());
    let told = model.clone();
    let d = desk_parts(
        |c| {
            c.self_improve.install = SelfInstall::Off;
            // The DM these helpers bind is his.
            c.places.owner = None;
            // A daemon started from a file has the looks (`look::register`).
            c.config_file = Some("/nowhere/theseus.toml".into());
        },
        move |p| p.providers.values_mut().for_each(|m| *m = told.clone()),
        true,
    );
    d.builds("sails", &[("notes.txt", "begun\n")]);
    *at.lock().unwrap() = d.at.display().to_string();
    let (core, main) = (&d.r.core, d.main());
    tokio::spawn(crate::harness::drive(core.clone()));
    let him = Answerer::from("the CLI");

    // He asks, and a task takes it. Its commit is made; its next call, to land it, is under way.
    let dm = parent_session(core);
    turn(core, &dm, ASK).await;
    let task = only_task(core, &dm);
    entered.recv().await.unwrap();
    model.gate.add_permits(1);
    entered.recv().await.unwrap();

    let said = core.steer_words("pause everything", &him).await.unwrap();
    assert!(said.contains("Held: \"Trim the sails\""), "{said}");
    model.gate.add_permits(1);
    until("the task stands still", || {
        crate::task::parked_on_hold(&exec(core, &task.id))
    })
    .await;
    let asked = model.requests.lock().unwrap().len();
    turn(core, &dm, "What are you doing?").await;
    let text = (posts(core, "notice").iter())
        .map(|a| body_of(a).clone())
        .filter(|b| b["status"].is_string() && b[NOW_KEY] == true)
        .map(|b| b["text"].as_str().unwrap().to_string())
        .next_back()
        .unwrap_or_else(|| panic!("no text of the daemon's own:\n{}", last_said(core, &dm)));
    assert!(text.starts_with("**Everything is paused since "), "{text}");
    assert!(
        text.contains("**Held or blocked: 1**\n- Trim the sails"),
        "{text}"
    );
    assert_eq!(
        model.requests.lock().unwrap().len(),
        asked + 2,
        "his turn's two calls alone"
    );
    let seams = d.r.seams();
    core.land_pass(&seams, &mut 0).await.unwrap();
    assert_eq!(d.main(), main, "nothing is pushed meanwhile");

    core.steer_words("resume", &him).await.unwrap();
    model.gate.add_permits(20);
    let called = until_event("the landing to be called", || {
        !super::Book::read(&core.store).unwrap().handed.is_empty()
    });
    if (tokio::time::timeout(Duration::from_secs(20), called).await).is_err() {
        let e = exec(core, &task.id);
        let said = last_said(core, &e.session_id);
        panic!("no landing, {:?} on {:?}:\n{said}", e.state, e.wake);
    }
    core.land_pass(&seams, &mut 0).await.unwrap();
    let landed = d.main();
    assert_eq!(git(&d.r.f.upstream, &["show", "main:sails.txt"]), "trimmed");

    // The program that serves holds it: he is told in one line, and the task ends.
    super::tests_asked::started(core, &landed);
    *core.rsi.pipeline.running.lock().unwrap() = Some(landed);
    core.land_pass(&seams, &mut 0).await.unwrap();
    until("the task ends", || {
        exec(core, &task.id).state == ExecState::Complete
    })
    .await;
    assert!(cards(core).is_empty(), "nothing was asked of him");
    let lines = d.r.posts();
    assert!(
        lines.len() == 1 && lines[0].starts_with("✅ Live: Trim the sails"),
        "{lines:?}"
    );
    let now = core.work_now().await;
    assert!(
        now.contains("**Landed today: 1**\n- Trim the sails"),
        "{now}"
    );
    assert!(!now.contains("paused"), "{now}");
}

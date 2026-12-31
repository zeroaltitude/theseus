//! Who and when `vault.use`'s run form runs (issue 64): the owner's own typed turn runs it, and so does
//! a turn a wake or an ended job began in his conversation; a job's own submission and an
//! agent's ask; a grant ends with its turn and with any later occasion, an approval's continuation
//! excepted; and the variable may not steer how the program is found.

use std::time::Duration;

use serde_json::{json, Value};

use super::tests_once::{
    counted, held, proc, rig_once, rig_once_with, run_call, script, script_run, COUNTS, VALUE,
};
use super::*;
use crate::config_change::tests::Rig;
use crate::content::OutsideMode;
use crate::node::ResultStatus;
use crate::secrets::look::tests::logged;

/// The questions waiting in `sid`.
fn asked_in(r: &Rig, sid: &str) -> Vec<theseus_protocol::ConfirmRequest> {
    r.asked()
        .into_iter()
        .filter(|q| q.session_id == sid)
        .collect()
}

/// One `turn.submit` over the RPC, as a client of the command line sends it.
async fn submit(r: &Rig, params: Value) -> Value {
    submit_as(
        r,
        crate::approval::Client::new("sock#1", crate::approval::Surface::Cli),
        params,
    )
    .await
}

/// [`submit`], from the connection `client`.
async fn submit_as(r: &Rig, from: crate::approval::Client, params: Value) -> Value {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = tokio::io::duplex(64 * 1024);
    let (sr, sw) = tokio::io::split(server);
    let srv = tokio::spawn(r.core.clone().serve_connection(sr, sw, from));
    let (cr, mut cw) = tokio::io::split(client);
    let req = theseus_protocol::Request::new(theseus_protocol::Id::Num(1), "turn.submit", params);
    let mut line = serde_json::to_string(&req).unwrap();
    line.push('\n');
    cw.write_all(line.as_bytes()).await.unwrap();
    let mut lines = BufReader::new(cr).lines();
    let out = loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if let theseus_protocol::Message::Response(resp) = serde_json::from_str(&l).unwrap() {
            break match (resp.result, resp.error) {
                (Some(v), _) => v,
                (None, e) => json!({"error": e}),
            };
        }
    };
    cw.shutdown().await.unwrap();
    drop(lines);
    let _ = srv.await;
    out
}

/// G3: at the producer. The owner's own typed turn through `turn.submit` runs the form; a turn a job
/// submitted the same way (it names the session it runs in) is asked first, with nothing read.
#[tokio::test]
async fn a_turn_a_job_submitted_asks_and_the_owners_own_does_not() {
    let o = rig_once();
    let r = &o.r;
    let job = r.session();
    for from_job in [true, false] {
        let sid = r.session();
        r.call_next("vault_use", run_call("./call_lantern.sh"));
        let mut params = json!({"session_id": sid, "input": "run the lantern script with its key"});
        if from_job {
            params["opened_from"] = json!(job);
        }
        let out = submit(r, params).await;
        assert!(out.get("error").is_none(), "{from_job}: {out}");
        let asks = asked_in(r, &sid);
        assert_eq!(asks.len(), usize::from(from_job), "{asks:?}");
        assert_eq!(logged(&o.vault).is_empty(), from_job, "{from_job}");
        if from_job {
            assert_eq!(asks[0].tool, USE);
            assert!(asks[0].reason.contains(once::NOT_TYPED), "{asks:?}");
        } else {
            let (status, text) = r.result(&sid);
            assert_eq!(status, ResultStatus::Ok, "{text}");
        }
    }
}

/// G4: a grant its turn did not use is gone when the turn ends.
#[tokio::test]
async fn an_unused_grant_ends_with_its_turn() {
    let o = rig_once();
    let sid = o.r.session();
    o.r.steps(&sid, vec![("vault_use", run_call("./call_lantern.sh"))])
        .await;
    let (status, text) = o.r.result_of(&sid, "p1");
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert!(!o.r.core.tools.broker.has_once(&sid), "the grant ended");
}

/// G4: a continuation a background job's end began gets nothing from the owner's earlier turn, and
/// a run form of its own is lent with no question.
#[tokio::test]
async fn a_job_ended_continuation_gets_its_own_and_nothing_earlier() {
    let o = rig_once_with(OutsideMode::default(), COUNTS, |c| {
        c.tools.proc_sync_secs = 1
    });
    let r = &o.r;
    let sid = r.session();
    r.steps(
        &sid,
        vec![
            ("vault_use", run_call("./call_lantern.sh")),
            ("proc_run", proc(json!(["sleep", "2"]))),
        ],
    )
    .await;
    r.batch_next(vec![
        script_run(),
        ("vault_use", run_call("./call_lantern.sh")),
        script_run(),
    ]);
    r.drive();
    for _ in 0..200 {
        if counted(&o).len() == 2 {
            break;
        }
        // The job's completion, taken as the daemon's heartbeat takes it.
        r.core.drain_spool();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(counted(&o), ["0".to_string(), VALUE.len().to_string()]);
    assert!(asked_in(r, &sid).is_empty(), "{:?}", asked_in(r, &sid));
}

/// G4: a run the owner approves, in the continuation his answer begins, still takes the grant.
#[tokio::test]
async fn an_approved_continuation_still_gets_it() {
    let o = rig_once_with(OutsideMode::default(), COUNTS, |c| {
        c.policy
            .tools
            .insert("proc.run".into(), crate::policy::Posture::Approve);
    });
    let r = &o.r;
    let sid = r.session();
    r.steps(
        &sid,
        vec![("vault_use", run_call("./call_lantern.sh")), script_run()],
    )
    .await;
    let asks = asked_in(r, &sid);
    assert_eq!(asks.len(), 1, "the run is asked: {asks:?}");
    assert!(
        r.core.tools.broker.has_once(&sid),
        "kept while the run waits"
    );
    r.core
        .confirm_action(&asks[0].correlation_id, true, None, "cli")
        .unwrap();
    r.try_continue(&sid).await.unwrap();
    assert_eq!(
        counted(&o),
        [VALUE.len().to_string()],
        "the approved run had it"
    );
}

/// G6: the variable may not be one that steers how a program is found or loaded: an input
/// error, and nothing is read from the vault.
#[tokio::test]
async fn the_variable_may_not_steer_how_the_program_is_found() {
    let o = rig_once();
    let r = &o.r;
    // Two programs of one name, in two folders.
    for d in ["one", "two"] {
        std::fs::create_dir_all(o.work.join(d)).unwrap();
        script(&o.work.join(d), "lantern", COUNTS);
    }
    for var in [
        "PATH",
        "LD_PRELOAD",
        "DYLD_INSERT_LIBRARIES",
        "THESEUS_SESSION",
        "GNUPGHOME",
    ] {
        let sid = r.session();
        let mut call = run_call("./one/lantern");
        call["run"]["variable"] = json!(var);
        r.turn_with("vault_use", &sid, call).await;
        let (status, text) = r.result(&sid);
        assert_eq!(status, ResultStatus::Error, "{var}: {text}");
        assert!(text.contains("another name"), "{var}: {text}");
    }
    assert!(logged(&o.vault).is_empty(), "the vault was not read");
    assert!(held(r).is_empty());
}

/// H2: at the producer. An identified agent's `turn.submit` through the command line, though the
/// place rule lets it be the owner's input, is asked first; the owner's own is not.
#[tokio::test]
async fn an_agents_submission_asks() {
    let o = rig_once();
    let r = &o.r;
    let sid = r.session();
    r.call_next("vault_use", run_call("./call_lantern.sh"));
    let agent = crate::approval::Client::new("sock#9", crate::approval::Surface::Cli)
        .behind(crate::peer_proc::Behind::Agent("an-agent".into()));
    let out = submit_as(
        r,
        agent,
        json!({"session_id": sid, "input": "run the lantern script with its key"}),
    )
    .await;
    assert!(out.get("error").is_none(), "{out}");
    let asks = asked_in(r, &sid);
    assert_eq!(asks.len(), 1, "an agent's turn asks: {asks:?}");
    assert_eq!(asks[0].tool, USE);
    assert!(
        asks[0].reason.contains(once::NOT_TYPED),
        "{}",
        asks[0].reason
    );
    assert!(
        logged(&o.vault).is_empty(),
        "nothing read for the agent's turn"
    );
}

/// A rig whose `proc.run` is asked, with a program `lantern` in two folders.
fn asked_runs() -> super::tests_once::Once {
    let o = rig_once_with(OutsideMode::default(), COUNTS, |c| {
        c.policy
            .tools
            .insert("proc.run".into(), crate::policy::Posture::Approve);
    });
    for d in ["one", "two"] {
        std::fs::create_dir_all(o.work.join(d)).unwrap();
        script(&o.work.join(d), "lantern", COUNTS);
    }
    o
}

/// H3 (a): a question about one program does not keep the grant of another file of the same
/// name.
#[tokio::test]
async fn a_question_about_another_file_of_the_same_name_keeps_no_grant() {
    let o = asked_runs();
    let r = &o.r;
    let sid = r.session();
    r.steps(
        &sid,
        vec![
            ("vault_use", run_call("./one/lantern")),
            ("proc_run", proc(json!(["./two/lantern"]))),
        ],
    )
    .await;
    assert_eq!(asked_in(r, &sid).len(), 1, "the other file's run is asked");
    assert!(!r.core.tools.broker.has_once(&sid), "the grant ended");
}

/// H3 (b): an approval that arrives together with a new message: the old run gets nothing.
#[tokio::test]
async fn an_approval_that_comes_with_a_new_message_gives_the_old_run_nothing() {
    let o = asked_runs();
    let r = &o.r;
    let sid = r.session();
    r.steps(
        &sid,
        vec![("vault_use", run_call("./call_lantern.sh")), script_run()],
    )
    .await;
    let asks = asked_in(r, &sid);
    assert_eq!(asks.len(), 1, "{asks:?}");
    r.core
        .confirm_action(&asks[0].correlation_id, true, None, "cli")
        .unwrap();
    r.says("something else now");
    r.run_turn(&sid).await;
    assert_eq!(counted(&o), ["0"], "the approved run ran, and got nothing");
}

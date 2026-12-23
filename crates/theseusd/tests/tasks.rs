//! Task sessions with the real `theseusd` (DD7, theseus-qn2): its Discord
//! binding talks to a stand-in for Discord's REST API
//! (`theseus_sim::fake_discord`), its gateway to a port nothing listens on,
//! and its model to a stand-in for the Messages API. Nothing reaches Discord.
//! - `kill -9` while a task's job runs, then a restart: the job's result
//!   arrives, the task finishes, and its report posts once;
//! - `kill -9` while a task is parked on its own wake, then a restart: the
//!   wake fires once, and the task reports once (37b, theseus-7kg);
//! - a cancel stops the task and kills its job's wrapper, and reports once;
//! - a task with `wake_parent` starts its parent's turn, whose reply posts
//!   under the report's line (W1, theseus-lji);
//! - `execution.stop` (`/stop`) kills the session's job and keeps the session,
//!   whose next message continues it (W1).

mod common;

use common::{table, Fixture, FAKE_OP};

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::model::FakeModel;
use common::Daemon;
use serde_json::{json, Value};
use theseus_sim::fake_discord::{FakeDiscord, Msg};

const USER: u64 = 271_828_182_845_904_523;
/// The fake's DM channel with `USER`.
const DM: u64 = USER + 1;

/// What the stand-in model calls for a prompt that contains a phrase.
type Script = Arc<Mutex<Vec<(String, Vec<(&'static str, Value)>)>>>;

struct Rig {
    dir: tempfile::TempDir,
    fake: Arc<FakeDiscord>,
    model: FakeModel,
}

impl Fixture for Rig {
    fn dir(&self) -> &std::path::Path {
        self.dir.path()
    }
}

impl Rig {
    /// `script`: a phrase the last user message contains, and the tool calls
    /// the model makes for it. A call that answers a tool call gets `Done.`.
    fn new(script: Vec<(&str, Vec<(&'static str, Value)>)>) -> Self {
        Self::with(script, |_| {})
    }

    /// `new`, with a last change to the config.
    fn with(
        script: Vec<(&str, Vec<(&'static str, Value)>)>,
        tweak: impl FnOnce(&mut toml::Table),
    ) -> Self {
        let script: Script = Arc::new(Mutex::new(
            script
                .into_iter()
                .map(|(p, c)| (p.to_string(), c))
                .collect(),
        ));
        let model = FakeModel::start(move |prompt| {
            script
                .lock()
                .unwrap()
                .iter()
                .find(|(p, _)| prompt.contains(p.as_str()))
                .map(|(_, calls)| calls.clone())
                .unwrap_or_default()
        });
        let fake = FakeDiscord::start();
        let dir = tempfile::tempdir().unwrap();
        let path = |p: &str| dir.path().join(p);
        let theseusd = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
        for d in ["bin", "projects", "state"] {
            std::fs::create_dir_all(path(d)).unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path("bin/op"), FAKE_OP).unwrap();
        std::fs::set_permissions(path("bin/op"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut t: toml::Table = common::safe_note(&theseusd, &path("projects"), 100.0)
            .parse()
            .unwrap();
        table(&mut t, "model").insert("api_base".into(), model.base.clone().into());
        for (_, p) in table(&mut t, "providers").iter_mut() {
            p.as_table_mut()
                .unwrap()
                .insert("api_base".into(), model.base.clone().into());
        }
        table(&mut t, "policy").insert("enforcement".into(), "notify".into());
        table(&mut t, "tools").insert("proc_sync_secs".into(), 1.into());
        let discord = table(&mut t, "discord");
        discord.insert("enabled".into(), true.into());
        discord.insert("rest_proxy".into(), fake.addr.clone().into());
        discord.insert("gateway_proxy".into(), "ws://127.0.0.1:9".into());
        tweak(&mut t);
        std::fs::write(path("config.toml"), toml::to_string(&t).unwrap()).unwrap();
        std::fs::write(
            path("state/bindings.toml"),
            format!(
                "guild_id = \"314159265358979323\"\n[[dm]]\nuser = \"{USER}\"\nname = \"zeroaltitude\"\n"
            ),
        )
        .unwrap();
        Self { dir, fake, model }
    }

    fn spawn(&self) -> Daemon {
        self.spawn_open_at_bind()
    }

    /// The DM place's session, once the binding has bound it.
    fn session(&self) -> String {
        self.wait("the DM place bound", || {
            let h = self.call("health", Value::Null).ok()?;
            h["bindings"][0]["places"][0]["session_id"]
                .as_str()
                .map(str::to_string)
        })
    }

    fn ask(&self, sid: &str, prompt: &str) -> Value {
        self.call(
            "turn.submit",
            json!({"session_id": sid, "input": prompt, "author": "test", "attachments": []}),
        )
        .unwrap()
    }

    fn tasks(&self) -> Vec<Value> {
        self.call("task.list", json!({})).unwrap()["tasks"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    /// The DM's task reports, as the fake keeps them.
    fn reports(&self) -> Vec<Msg> {
        self.fake
            .messages(DM)
            .into_iter()
            .filter(|m| {
                ["** is done", "** was stopped: ", "** did not finish: "]
                    .iter()
                    .any(|end| m.content.contains(end))
            })
            .collect()
    }

    /// The report nodes in a session.
    fn report_nodes(&self, sid: &str) -> Vec<Value> {
        let h = self
            .call("session.history", json!({"session_id": sid}))
            .unwrap();
        h["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["author"].as_str().is_some_and(|a| a.starts_with("task:")))
            .cloned()
            .collect()
    }
}

/// `kill -9` while the task's job runs in the background: the job outlives
/// the daemon, the restarted daemon takes its result, the task's next turn
/// finishes it, and its report posts once, on the fake REST. The parent's
/// next turn then reads it, once.
#[test]
fn a_kill_mid_task_then_a_restart_finishes_it_and_reports_once() {
    // The job's length is how long the test has to see the task waiting on it, so it is held in proportion on a
    // busy machine (3 s on a quiet one, theseus-20): at 3 s a polling loop that stalled once never saw it.
    let probe = format!(
        "sleep {}; echo probe-done",
        3 * theseus_sim::busy_factor().min(10)
    );
    let r = Rig::new(vec![
        (
            "Run the probe job",
            vec![(
                "proc_run",
                json!({"argv": ["sh", "-c", probe], "timeout_secs": 60}),
            )],
        ),
        (
            "Start the probe",
            vec![(
                "task_create",
                json!({"brief": "Run the probe job and report.", "arrangement":
                       {"pieces": [{"quote": "Start the probe as a task", "role": "objective"}]}}),
            )],
        ),
    ]);
    let daemon = r.spawn();
    let sid = r.session();
    let first = r.ask(&sid, "Start the probe as a task");
    assert_eq!(first["output"], "Done.", "{first}");
    let task = r.wait("the task waiting on its job", || {
        r.tasks().into_iter().find(|t| t["waiting_on"] == "a job")
    });
    // SIGKILL, with the job running under its detached wrapper.
    drop(daemon);
    assert!(r.reports().is_empty(), "no report before the task finished");
    let _daemon = r.spawn();
    r.wait("the task complete", || {
        r.tasks()
            .into_iter()
            .find(|t| t["task_id"] == task["task_id"] && t["state"] == "complete")
    });
    let got = r.wait("the report delivered", || {
        let got = r.reports();
        (!got.is_empty()).then_some(got)
    });
    // Give a second copy, were there one, the time to arrive.
    std::thread::sleep(Duration::from_millis(500));
    let got_again = r.reports();
    assert_eq!(got_again.len(), 1, "one report: {got_again:?}");
    let short = task["short"].as_str().unwrap();
    assert!(
        got[0].content.starts_with("📋 **")
            && got[0].content.contains("** is done\n")
            && got[0].content.ends_with(&format!(" · `…{short}`")),
        "{}",
        got[0].content
    );
    // Its last message: the job's result came back after the restart as a
    // late result, which the stand-in model answers so.
    // The footer names what the task ran on and says it is a subagent's (issue 28), then its turns.
    assert!(
        got[0].content.contains("\nNothing to do.\n-# ")
            && got[0].content.contains(" · subagent task report · 2 turns"),
        "{}",
        got[0].content
    );
    // The parent's next turn reads it, once.
    assert!(r.report_nodes(&sid).is_empty());
    r.ask(&sid, "What did the task report?");
    assert_eq!(r.report_nodes(&sid).len(), 1);
    r.ask(&sid, "Anything else?");
    assert_eq!(r.report_nodes(&sid).len(), 1, "read once");
}

/// `kill -9` while the handed agent's own provider call is in flight (issue 28, `profile.run`): the
/// call has been taken and nothing has come back. The restarted daemon takes the agent up again, and
/// the report still speaks in the conversation as the subagent's message, once.
#[test]
fn a_kill_while_the_handed_agents_call_is_in_flight_then_a_restart_speaks_once() {
    let work = "List the files of the folder and report them.";
    let r = Rig::new(vec![(
        "Hand the listing over",
        vec![("profile_run", json!({"profile": "haiku", "work": work}))],
    )]);
    // The agent's request is the one whose last message is the work; hold it.
    r.model.stall_when("List the files of the folder");
    let daemon = r.spawn();
    let sid = r.session();
    std::thread::scope(|s| {
        s.spawn(|| {
            // The turn waits on the agent, so this returns only when the daemon is gone.
            let _ = r.call(
                "turn.submit",
                json!({"session_id": sid, "input": "Hand the listing over", "author": "test",
                       "attachments": []}),
            );
        });
        r.wait("the agent's call in flight", || {
            r.model
                .requests()
                .iter()
                .any(|q| q.to_string().contains("List the files of the folder"))
                .then_some(())
        });
        let task = r.wait("the handed task", || r.tasks().into_iter().next());
        assert_eq!(task["state"], "running", "{task}");
        // SIGKILL, with the agent's call open.
        drop(daemon);
    });
    assert!(
        r.fake
            .messages(DM)
            .iter()
            .all(|m| !m.content.contains("subagent answer")),
        "nothing spoke before the agent ended"
    );
    r.model.release_stalls();
    let _daemon = r.spawn();
    let spoke = r.wait("the agent's message in the conversation", || {
        let got: Vec<Msg> = r
            .fake
            .messages(DM)
            .into_iter()
            .filter(|m| m.content.contains("subagent answer"))
            .collect();
        (!got.is_empty()).then_some(got)
    });
    // Give a second copy, were there one, the time to arrive.
    std::thread::sleep(Duration::from_millis(700));
    let again: Vec<Msg> = r
        .fake
        .messages(DM)
        .into_iter()
        .filter(|m| m.content.contains("subagent answer"))
        .collect();
    assert_eq!(again.len(), 1, "one message: {again:?}");
    assert!(spoke[0].content.starts_with("🛰️ "), "{}", spoke[0].content);
    assert!(
        spoke[0]
            .content
            .contains("-# haiku · claude-haiku-5-5 · subagent answer"),
        "{}",
        spoke[0].content
    );
}

/// `kill -9` while a task is parked on its own one-shot wake (37b,
/// theseus-7kg): the restarted daemon fires the wake once, its turn continues
/// the task, and the task reports once, after the wake's turn. While it was
/// parked, `wake.list` named the task, and `task.list` said it waits on a
/// wake.
#[test]
fn a_kill_while_a_task_is_parked_on_its_wake_then_a_restart_reports_once() {
    let r = Rig::new(vec![
        (
            "Check the build now and again",
            vec![(
                "wake_at",
                json!({"after": "4s", "note": "Look at the build once more, then report."}),
            )],
        ),
        (
            "Watch the build",
            vec![(
                "task_create",
                json!({"brief": "Check the build now and again shortly, then report.", "arrangement":
                       {"pieces": [{"quote": "Watch the build as a task", "role": "objective"}]}}),
            )],
        ),
    ]);
    let daemon = r.spawn();
    let sid = r.session();
    r.ask(&sid, "Watch the build as a task");
    let task = r.wait("the task parked on its wake", || {
        r.tasks().into_iter().find(|t| t["waiting_on"] == "a wake")
    });
    let short = task["short"].as_str().unwrap().to_string();
    let wakes = r.call("wake.list", json!({})).unwrap()["wakes"].clone();
    assert_eq!(wakes.as_array().unwrap().len(), 1, "{wakes}");
    assert_eq!(wakes[0]["task"], short.as_str(), "{wakes}");
    assert!(r.reports().is_empty(), "a parked task has not reported");
    // SIGKILL, with the wake pending.
    drop(daemon);
    let _daemon = r.spawn();
    r.wait("the task complete", || {
        r.tasks()
            .into_iter()
            .find(|t| t["task_id"] == task["task_id"] && t["state"] == "complete")
    });
    let got = r.wait("the report delivered", || {
        let got = r.reports();
        (!got.is_empty()).then_some(got)
    });
    std::thread::sleep(Duration::from_millis(1_000));
    assert_eq!(r.reports().len(), 1, "one report: {:?}", r.reports());
    assert!(
        got[0].content.starts_with("📋 **")
            && got[0].content.contains("** is done\n")
            && got[0].content.ends_with(&format!(" · `…{short}`")),
        "{}",
        got[0].content
    );
    assert!(
        got[0].content.contains(" · subagent task report · 2 turns"),
        "{}",
        got[0].content
    );
    let wakes = r.call("wake.list", json!({})).unwrap()["wakes"].clone();
    assert!(wakes.as_array().unwrap().is_empty(), "{wakes}");
    // The wake's turn ran once: one request ended on its line (the set
    // call's result quotes the line too, as a tool result).
    let fired = r
        .model
        .requests()
        .iter()
        .filter_map(|q| q["messages"].as_array().and_then(|m| m.last()).cloned())
        .map(|m| m.to_string())
        .filter(|m| m.contains("⏰ wake") && !m.contains("tool_result"))
        .count();
    assert_eq!(fired, 1, "the wake's turn ran once");
}

/// A cancel stops the task and its job: the job's wrapper is terminated, its
/// action settles cancelled with termination verified, and the place hears it
/// once; a second cancel says nothing more.
#[test]
fn a_cancel_stops_the_task_and_its_job_and_reports_once() {
    let r = Rig::new(vec![
        (
            "Run the long job",
            vec![(
                "proc_run",
                json!({"argv": ["sleep", "30"], "timeout_secs": 60}),
            )],
        ),
        (
            "Start the long job",
            vec![(
                "task_create",
                json!({"brief": "Run the long job.", "arrangement":
                       {"pieces": [{"quote": "Start the long job as a task", "role": "objective"}]}}),
            )],
        ),
    ]);
    let _daemon = r.spawn();
    let sid = r.session();
    r.ask(&sid, "Start the long job as a task");
    let task = r.wait("the task waiting on its job", || {
        r.tasks().into_iter().find(|t| t["waiting_on"] == "a job")
    });
    let short = task["short"].as_str().unwrap().to_string();
    let res = r
        .call("task.cancel", json!({"task": short, "author": "test"}))
        .unwrap();
    assert_eq!(res["task"]["state"], "cancelled", "{res}");
    assert_eq!(
        res["cancelled_actions"].as_array().unwrap().len(),
        1,
        "{res}"
    );
    let job = res["cancelled_actions"][0].as_str().unwrap().to_string();
    let actions = r
        .call("action.list", json!({"execution_id": task["execution_id"]}))
        .unwrap();
    let a = actions["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["correlation_id"] == job.as_str())
        .cloned()
        .unwrap();
    assert_eq!(a["state"], "cancelled", "{a}");
    assert_eq!(a["cancel"], "termination_verified", "{a}");
    let got = r.wait("the report delivered", || {
        let got = r.reports();
        (!got.is_empty()).then_some(got)
    });
    assert!(
        got[0].content.starts_with("⏹️ **")
            && got[0].content.contains("** was stopped: ")
            && got[0].content.ends_with(&format!(" · `…{short}`")),
        "{}",
        got[0].content
    );
    assert!(
        got[0].content.contains("cancelled by test"),
        "{}",
        got[0].content
    );
    let again = r
        .call("task.cancel", json!({"task": short, "author": "test"}))
        .unwrap();
    assert!(again["cancelled_actions"].as_array().unwrap().is_empty());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(r.reports().len(), 1, "reported once");
}

/// A session's executions, by the list's rows (W1).
fn execution_of(r: &Rig, sid: &str) -> Value {
    r.call("execution.list", Value::Null).unwrap()["executions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["session_id"] == sid)
        .cloned()
        .unwrap()
}

/// A task with `wake_parent` (W1): its report starts the parent's turn by
/// itself, and that turn's reply reaches the fake once, under the report's
/// line, after the report.
#[test]
fn a_task_with_wake_parent_starts_its_parents_turn_and_the_reply_posts_under_its_line() {
    let r = Rig::new(vec![
        // The task's own prompt quotes its parent's: its phrase comes first.
        ("Say one word", vec![]),
        (
            "Start the chain",
            vec![(
                "task_create",
                json!({"brief": "Say one word.", "wake_parent": true, "arrangement":
                       {"pieces": [{"quote": "Start the chain of tasks", "role": "objective"}]}}),
            )],
        ),
    ]);
    let _daemon = r.spawn();
    let sid = r.session();
    r.ask(&sid, "Start the chain of tasks");
    let task = r.wait("the task complete", || {
        r.tasks().into_iter().find(|t| t["state"] == "complete")
    });
    assert_eq!(task["wake_parent"], true, "{task}");
    let short = task["short"].as_str().unwrap().to_string();
    let line = format!("-# 📋 task {short} reported\n");
    let reply = r.wait("the report's turn's reply", || {
        r.fake
            .messages(DM)
            .into_iter()
            .find(|m| m.content.starts_with(&line))
    });
    assert!(
        reply.content.contains("Nothing to do."),
        "{}",
        reply.content
    );
    let exec = r.wait("the parent's second turn ended", || {
        let e = execution_of(&r, &sid);
        (e["turns"] == 2 && e["state"] == "waiting").then_some(e)
    });
    assert_eq!(exec["turns"], 2);
    assert_eq!(r.report_nodes(&sid).len(), 1, "its input was the report");
    // The report came first, then the reply, once each.
    std::thread::sleep(Duration::from_millis(500));
    let msgs = r.fake.messages(DM);
    let at = |f: &dyn Fn(&Msg) -> bool| msgs.iter().position(f).unwrap();
    assert!(
        at(&|m| m.content.contains("** is done") && m.content.ends_with(&format!("`…{short}`")))
            < at(&|m| m.content.starts_with(&line))
    );
    assert_eq!(
        msgs.iter().filter(|m| m.content.starts_with(&line)).count(),
        1
    );
    assert_eq!(r.reports().len(), 1);
}

/// `execution.stop` (`/stop`, W1) kills the job the session waits on, keeps
/// the session, and its next message continues it: the same execution, and
/// the job's result reads as stopped.
#[test]
fn a_stop_kills_the_sessions_job_and_the_next_message_continues_the_session() {
    let r = Rig::new(vec![(
        "Run the long build",
        vec![(
            "proc_run",
            json!({"argv": ["sleep", "30"], "timeout_secs": 60}),
        )],
    )]);
    let _daemon = r.spawn();
    let sid = r.session();
    r.ask(&sid, "Run the long build");
    let exec = r.wait("the session waiting on its job", || {
        let e = execution_of(&r, &sid);
        (e["state"] == "waiting" && e["outstanding"] == 1).then_some(e)
    });
    let eid = exec["execution_id"].as_str().unwrap().to_string();
    let res = r
        .call(
            "execution.stop",
            json!({"execution_id": eid, "author": "test"}),
        )
        .unwrap();
    assert_eq!(res["stopped"], true, "{res}");
    assert_eq!(res["execution"]["state"], "waiting", "{res}");
    let job = res["stopped_actions"][0].as_str().unwrap().to_string();
    let a = r.call("action.list", json!({"execution_id": eid})).unwrap()["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["correlation_id"] == job.as_str())
        .cloned()
        .unwrap();
    assert_eq!(a["state"], "cancelled", "{a}");
    assert_eq!(a["cancel"], "termination_verified", "{a}");
    // The next message continues the same session, and reads the job as stopped.
    let next = r.ask(&sid, "What happened to the build?");
    assert_eq!(next["session_id"], sid.as_str(), "{next}");
    assert_eq!(next["execution_id"], eid.as_str(), "{next}");
    let h = r
        .call("session.history", json!({"session_id": sid}))
        .unwrap();
    let nodes = h["nodes"].as_array().unwrap();
    assert!(
        nodes.iter().any(|n| n["text"].as_str().is_some_and(
            |t| t.contains("[cancelled: stopped by test; verified: process tree, 1 process]")
        )),
        "the job's late result says it was stopped: {}",
        serde_json::to_string(&nodes).unwrap()
    );
    // And says who stopped it, for the surfaces' `⏹️ stopped by` line
    // (theseus-4uw): the result, not only its text.
    let late = nodes
        .iter()
        .find(|n| n["detail"]["late"] == true)
        .expect("the job's late result");
    assert_eq!(
        (
            late["detail"]["status"].as_str(),
            late["detail"]["meta"]["stopped_by"].as_str(),
            late["detail"]["meta"]["verified"].as_str()
        ),
        (
            Some("cancelled"),
            Some("test"),
            Some("verified: process tree, 1 process")
        ),
        "{late}"
    );
    // The stop answered with the job's verdict (M4 18a).
    assert_eq!(res["verdicts"][0]["verified_by"], "tree", "{res}");
    assert_eq!(execution_of(&r, &sid)["turns"], 2);
}

/// theseus-ewev: a job stopped before its completion has no `result_ref`, so
/// its raw output waited for the spool's sweep after its cancelled result
/// was written. Now the turn that writes that result deletes the file, with
/// no restart, and the result shows what the job printed before the stop.
/// The job printed past its cap's head (theseus-gsn9). Since 18a the stop
/// ends the job's tree and not its wrapper, which writes the end its ring
/// held once the last writer is gone: the file keeps both ends, and the
/// result says how the stop was verified, and loses nothing.
#[test]
fn a_stopped_jobs_raw_output_goes_with_its_cancelled_result() {
    let r = Rig::with(
        vec![(
            "Run the noisy build",
            vec![(
                "proc_run",
                json!({"argv": ["bash", "-c", "head -c 100000 /dev/zero | tr '\\0' '\\n'; echo; echo still building; sleep 30"], "timeout_secs": 60}),
            )],
        )],
        |t| {
            t.get_mut("tools")
                .and_then(toml::Value::as_table_mut)
                .unwrap()
                .insert("job_output_max_bytes".into(), 65_536.into());
        },
    );
    let _daemon = r.spawn();
    let sid = r.session();
    r.ask(&sid, "Run the noisy build");
    let exec = r.wait("the session waiting on its job", || {
        let e = execution_of(&r, &sid);
        (e["state"] == "waiting" && e["outstanding"] == 1).then_some(e)
    });
    let eid = exec["execution_id"].as_str().unwrap().to_string();
    let res = r
        .call(
            "execution.stop",
            json!({"execution_id": eid, "author": "test"}),
        )
        .unwrap();
    assert_eq!(res["stopped"], true, "{res}");
    let job = res["stopped_actions"][0].as_str().unwrap().to_string();
    let raw = r.path(&format!("state/spool/results/{job}.out"));
    // Both ends of a 65,536-byte cap: the head, the marker, and the end.
    let head = 65_536 - 32_768 - 128;
    let kept = std::fs::read(&raw).unwrap();
    assert!(
        kept.len() as u64 > head,
        "{}: {}",
        raw.display(),
        kept.len()
    );
    assert!(kept.ends_with(b"still building\n"), "the end was kept");

    r.ask(&sid, "What happened to the build?");
    assert!(
        !raw.exists(),
        "the stopped job's raw output went with its cancelled result, with no restart"
    );
    let h = r
        .call("session.history", json!({"session_id": sid}))
        .unwrap();
    let late = h["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["detail"]["late"] == true)
        .cloned()
        .expect("the job's late result");
    let text = late["text"].as_str().unwrap();
    assert!(
        text.starts_with("[cancelled: stopped by test; verified: process tree, "),
        "{text}"
    );
    assert!(!text.contains("its end was lost"), "{text}");
}

/// A deferred task (theseus-rcgph) with the real daemon: opened asleep, it is
/// listed with its start and takes no turn; a `kill -9` and a restart keep it,
/// and it starts once, with the note that says so, and reports once.
#[test]
fn a_deferred_task_survives_a_kill_and_a_restart_and_starts_once() {
    // How long the task sleeps is how long the test has to restart the daemon and see it still asleep, so it is
    // held in proportion on a busy machine (6 s on a quiet one, theseus-20).
    let start_after = format!("{}s", 6 * theseus_sim::busy_factor().min(10));
    let r = Rig::new(vec![(
        "Defer the notes",
        vec![(
            "task_create",
            json!({"brief": "Draft the release notes and report.", "start_after": start_after,
                   "arrangement": {"pieces": [{"quote": "Defer the notes as a task", "role": "objective"}]}}),
        )],
    )]);
    let daemon = r.spawn();
    let sid = r.session();
    let first = r.ask(&sid, "Defer the notes as a task");
    assert_eq!(first["output"], "Done.", "{first}");
    let task = r.wait("the sleeping task", || {
        r.tasks().into_iter().find(|t| t["starts_at_ms"].is_u64())
    });
    assert_eq!(task["state"], "waiting", "{task}");
    assert_eq!(task["turns"], 0, "no turn before it is due: {task}");
    assert!(
        task["attention"]["label"]
            .as_str()
            .unwrap()
            .starts_with("▷ starts "),
        "{task}"
    );
    // The daemon goes while it sleeps, and comes back.
    drop(daemon);
    assert!(r.reports().is_empty(), "no report before it started");
    let _daemon = r.spawn();
    // The daemon answers before its board is restored: the task is read again until it carries its
    // start (a listing taken in that gap shows the task with none, under load).
    let kept = r.wait("the restart's task with its start", || {
        r.tasks()
            .into_iter()
            .find(|t| t["task_id"] == task["task_id"] && t["starts_at_ms"].is_u64())
    });
    assert_eq!(
        kept["starts_at_ms"], task["starts_at_ms"],
        "the restart kept its start"
    );
    r.wait("the task complete", || {
        r.tasks()
            .into_iter()
            .find(|t| t["task_id"] == task["task_id"] && t["state"] == "complete")
    });
    r.wait("the report delivered", || {
        let got = r.reports();
        (!got.is_empty()).then_some(got)
    });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(r.reports().len(), 1, "one report");
    let h = r
        .call(
            "session.history",
            json!({"session_id": task["task_id"].as_str().unwrap()}),
        )
        .unwrap();
    let notes: Vec<&Value> = h["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["author"] == "harness:deferred")
        .collect();
    assert_eq!(notes.len(), 1, "the start's note, once: {h}");
    assert!(
        notes[0].to_string().contains("Deferred task, set "),
        "{}",
        notes[0]
    );
}

/// A deferred task's first turn acts on its brief (issue 46): the stand-in calls only for a phrase of the
/// brief, which neither the parent's message nor the arrangement holds, so the call is made only if the
/// first turn's reading takes in the opening, laid before the block beside the message and the start note.
#[test]
fn a_deferred_tasks_first_turn_acts_on_its_brief() {
    // The brief's phrase first: the arrangement quotes the parent's message, so its phrase is there too.
    let r = Rig::new(vec![
        (
            "Tally the harbour boats",
            vec![(
                "proc_run",
                json!({"argv": ["echo", "harbour-tallied"], "timeout_secs": 30}),
            )],
        ),
        (
            "Defer the tally",
            vec![(
                "task_create",
                json!({"brief": "Tally the harbour boats and report.", "start_after": "1s",
                       "arrangement": {"pieces": [{"quote": "Defer the tally as a task", "role": "objective"}]}}),
            )],
        ),
    ]);
    let _daemon = r.spawn();
    let sid = r.session();
    let first = r.ask(&sid, "Defer the tally as a task");
    assert_eq!(first["output"], "Done.", "{first}");
    let task = r.wait("the deferred task", || {
        r.tasks().into_iter().find(|t| t["starts_at_ms"].is_u64())
    });
    r.wait("the task complete", || {
        r.tasks()
            .into_iter()
            .find(|t| t["task_id"] == task["task_id"] && t["state"] == "complete")
    });
    let h = r
        .call(
            "session.history",
            json!({"session_id": task["task_id"].as_str().unwrap()}),
        )
        .unwrap();
    assert!(
        h.to_string().contains("harbour-tallied"),
        "the first turn ran the brief's call: {h}\n{}",
        r.model.last_prompts(6).join("\n")
    );
}

/// A process whose command line holds `needle`, by `/proc` (the sleep a task's job runs).
fn running(needle: &str) -> bool {
    std::fs::read_dir("/proc").unwrap().flatten().any(|e| {
        std::fs::read(e.path().join("cmdline")).is_ok_and(|c| {
            let line = String::from_utf8_lossy(&c).replace('\0', " ");
            line.contains(needle) && !line.contains("theseusd")
        })
    })
}

/// `execution.stop` with `tasks` (theseus-cdcwr): a conversation with two tasks running a job each and a deferred
/// task (a task starts no task: depth one, so the walk's depth is the kernel's test). The stop ends the turn and
/// cancels all three, the jobs' processes gone, and leaves the conversation's own wake; a plain `execution.stop` of
/// the same shape cancels none.
///
/// ITS ONE RED IS EXPLAINED, so nobody files it as a flake (theseus-4vsrz, 2026-11-10). A cloud gate carried
/// this test red with no explanation: 41.7 s inside the suite against 2.6 s run alone. That host is the 4-core
/// cloud routine VM, and the shape — slow in a full suite, fast alone — is its contention signature, not a
/// defect here. The evidence against the test being at fault: **135 PASS and 0 FAIL** across every retained
/// fleet and merge gate log, slowest 7.72 s in-suite; and a PASS at **2.26 s** in the 2026-11-10 03:05 nightly
/// flakehunt run over 9,672 tests, under `[profile.flakehunt]`, where `retries = 2` with
/// `flaky-result = "fail"` means a pass that needed a retry would have failed the run (`flaky=0 failed=0`).
/// A red here on a host with cores to spare is therefore a finding, not this.
#[test]
fn a_stop_all_cancels_every_task_under_the_conversation_and_keeps_its_wake() {
    // This run's own sleeps, so no neighbour's are ever read as this run's.
    // `running` below is a substring match over the whole command line, and with
    // the bare `sleep 4711`/`sleep 4712` this test read every copy of itself on
    // the host: a stranger's sleeper satisfied the positive checks at "the jobs
    // run" and "its tasks run on" with this run's own jobs never having started,
    // and outlived the negative wait "the sleeps gone", failing this run on a
    // process it never created. Seven digits of this run's pid, so no marker
    // holds another's (`pid_max` is seven digits); the idiom is `term/tests.rs`'s
    // `ctrl_c_interrupts_a_command` and `sandbox.rs`'s `301.{pid:07}`.
    let alpha = format!("4711.{:07}", std::process::id());
    let beta = format!("4712.{:07}", std::process::id());
    let (sleep_a, sleep_b) = (format!("sleep {alpha}"), format!("sleep {beta}"));
    let r = Rig::new(vec![
        (
            "Alpha: run the sleeping job",
            vec![(
                "proc_run",
                json!({"argv": ["sleep", alpha], "timeout_secs": 3600}),
            )],
        ),
        (
            "Beta: run the other sleeping job",
            vec![(
                "proc_run",
                json!({"argv": ["sleep", beta], "timeout_secs": 3600}),
            )],
        ),
        (
            "Begin the stop-all scenario",
            vec![
                (
                    "task_create",
                    json!({"brief": "Alpha: run the sleeping job.", "arrangement":
                           {"pieces": [{"quote": "Begin the stop-all scenario", "role": "objective"}]}}),
                ),
                (
                    "task_create",
                    json!({"brief": "Beta: run the other sleeping job.", "arrangement":
                           {"pieces": [{"quote": "Begin the stop-all scenario", "role": "objective"}]}}),
                ),
                (
                    "task_create",
                    json!({"brief": "Delta: report in an hour.", "start_after": "1h", "arrangement":
                           {"pieces": [{"quote": "Begin the stop-all scenario", "role": "objective"}]}}),
                ),
                (
                    "wake_at",
                    json!({"after": "2h", "note": "the conversation's own check-in"}),
                ),
            ],
        ),
    ]);
    let _daemon = r.spawn();
    let sid = r.session();
    let first = r.ask(&sid, "Begin the stop-all scenario");
    assert_eq!(first["output"], "Done.", "{first}");
    r.wait("three tasks, two waiting on jobs", || {
        let t = r.tasks();
        (t.len() == 3 && t.iter().filter(|t| t["waiting_on"] == "a job").count() == 2).then_some(t)
    });
    assert!(running(&sleep_a) && running(&sleep_b));
    let exec = execution_of(&r, &sid)["execution_id"]
        .as_str()
        .unwrap()
        .to_string();

    // A plain stop leaves every task as it was (today's `/stop`).
    let plain = r
        .call(
            "execution.stop",
            json!({"execution_id": exec, "author": "test"}),
        )
        .unwrap();
    assert!(plain.get("cancelled").is_none(), "{plain}");
    assert_eq!(plain["tasks_running"], 3, "{plain}");
    assert_eq!(
        r.tasks().iter().filter(|t| t["state"] == "waiting").count(),
        3,
        "its tasks run on: {:?}",
        r.tasks()
    );
    assert!(running(&sleep_a));

    // With `tasks`: all three, the sleeps gone, the wake kept.
    let res = r
        .call(
            "execution.stop",
            json!({"execution_id": exec, "author": "test", "tasks": true}),
        )
        .unwrap();
    assert_eq!(res["cancelled"].as_array().unwrap().len(), 3, "{res}");
    assert_eq!(res["tasks_running"], 0, "{res}");
    r.wait("the sleeps gone", || {
        (!running(&sleep_a) && !running(&sleep_b)).then_some(())
    });
    for t in r.tasks() {
        assert_eq!(t["state"], "cancelled", "{t}");
    }
    let wakes = r.call("wake.list", json!({})).unwrap();
    assert!(
        wakes["wakes"].to_string().contains("own check-in"),
        "{wakes}"
    );
    // The conversation goes on: its next message is answered.
    assert_eq!(r.ask(&sid, "Hello again")["output"], "Done.");
    // Again: nothing more to cancel.
    let again = r
        .call(
            "execution.stop",
            json!({"execution_id": exec, "author": "test", "tasks": true}),
        )
        .unwrap();
    assert!(again.get("cancelled").is_none(), "{again}");
}

/// The stand-in's rules for the forecast scenario: thirty counting tasks,
/// a slow one, and the rule that starts them.
fn forecast_script() -> Vec<(String, Vec<(&'static str, Value)>)> {
    let mut script: Vec<(String, Vec<(&'static str, Value)>)> = (0..30)
        .map(|i| {
            (
                format!("counting task number {i} please"),
                vec![(
                    "task_create",
                    json!({"brief": format!("Count the buoys, batch {i}."), "arrangement":
                           {"pieces": [{"quote": format!("Start the counting task number {i} please"),
                                        "role": "objective"}]}}),
                )],
            )
        })
        .collect();
    // The slow rule comes first and keys on a word only the task's brief has:
    // the task reads its parent's message whole too, and that starts a task.
    script.insert(
        0,
        (
            "then sleep a while".into(),
            vec![(
                "proc_run",
                json!({"argv": ["sh", "-c", "sleep 5; echo slow-done"], "timeout_secs": 60}),
            )],
        ),
    );
    script.push((
        "Kick off the task".into(),
        vec![(
            "task_create",
            json!({"brief": "Count the buoys, then sleep a while.", "arrangement":
                   {"pieces": [{"quote": "wait it out, please, then report", "role": "objective"}]}}),
        )],
    ));
    script
}

/// A task's forecast, live (theseus-zz752): thirty finished tasks, a restart
/// (the table is read from the store after serving), then a new task whose
/// first line carries the forecast, and a slow one that runs past the p90 of
/// minutes and is told once to a `work.watch` connection.
#[test]
fn a_new_task_has_a_forecast_and_a_slow_one_is_told_once() {
    let script = forecast_script();
    // A command waits in the turn for up to 30 s, so the slow task is slow.
    let r = Rig::with(
        script
            .iter()
            .map(|(p, c)| (p.as_str(), c.clone()))
            .collect(),
        |t| {
            t.entry("tools")
                .or_insert_with(|| toml::Value::Table(Default::default()))
                .as_table_mut()
                .unwrap()
                .insert("proc_sync_secs".into(), 30.into());
        },
    );
    let daemon = r.spawn();
    let sid = r.session();
    for i in 0..30 {
        r.ask(&sid, &format!("Start the counting task number {i} please"));
        r.wait("the task complete", || {
            let done = r
                .tasks()
                .iter()
                .filter(|t| t["state"] == "complete")
                .count();
            (done == i + 1).then_some(())
        });
    }
    // A restart: the table of finished tasks is read from the store.
    drop(daemon);
    let _daemon = r.spawn();
    let sid = r.session();
    r.wait("the finished tasks read", || {
        r.log()
            .contains("forecast: finished tasks read")
            .then_some(())
    });
    // Listen for notices first, as a terminal does.
    let sock = UnixStream::connect(r.path("sock")).unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    (&sock)
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"work.watch\",\"params\":{\"interactive\":true}}\n")
        .unwrap();
    let mut reader = BufReader::new(&sock);
    r.ask(&sid, "Kick off the task: wait it out, please, then report");
    let h = r
        .call("session.history", json!({"session_id": sid}))
        .unwrap();
    let text = h.to_string();
    let at = text
        .rfind("⏳ task")
        .expect("the task's first line is in the conversation");
    let first_line = &text[at..text.len().min(at + 200)];
    assert!(
        first_line.contains("forecast ") && first_line.contains("from 25 like it"),
        "{first_line}"
    );
    eprintln!("first line: {}", first_line.split("\\n").next().unwrap());
    // The slow task runs past its p90 of minutes: one notice, however many
    // frames follow.
    let mut notices = Vec::new();
    let t0 = Instant::now();
    let mut line = String::new();
    let mut ended_at: Option<Instant> = None;
    while t0.elapsed() < Duration::from_secs(40) {
        // A read that times out leaves its partial line in `line`: it is
        // kept, and the next read finishes it.
        let _ = reader.read_line(&mut line);
        if line.ends_with('\n') {
            if line.contains("\"work.notice\"") {
                eprintln!("notice: {}", line.chars().take(300).collect::<String>());
            }
            if line.contains("\"work.notice\"") && line.contains("past_forecast") {
                notices.push(line.clone());
            }
            line.clear();
        }
        if ended_at.is_none()
            && !notices.is_empty()
            && r.tasks().iter().all(|t| t["state"] == "complete")
        {
            ended_at = Some(Instant::now());
        }
        // Two seconds past the task's end, for a second notice, were there one.
        if ended_at.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
            break;
        }
    }
    if notices.len() != 1 {
        for q in r.model.requests().iter().rev().take(4) {
            let msgs = q["messages"].as_array().unwrap();
            let last = msgs.last().unwrap()["content"].to_string();
            eprintln!(
                "DEBUG request: {} messages, last: {}",
                msgs.len(),
                last.chars().take(300).collect::<String>()
            );
        }
        eprintln!("DEBUG tasks: {:?}", r.tasks().last());
    }
    assert_eq!(notices.len(), 1, "told once: {notices:?}");
    assert!(
        notices[0].contains("is past its forecast"),
        "{}",
        notices[0]
    );
}

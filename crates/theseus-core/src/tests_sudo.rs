//! `proc.sudo` through the whole core (lane D). With no line of its own it runs and
//! tells the owner (`told`). Here his settings say `approve`: every call asks, whatever
//! would loosen another call; only the owner's own private turn may call it,
//! and only his own press answers it; sudo is the runtime's, its password goes
//! to its input and nowhere else; with no password sudo runs `-n`, and its
//! refusal says how to name one; a decline or a cancel runs nothing.
//!
//! No sudo runs here: a test launcher keeps each job's arguments and input,
//! and runs a small shell script in the job's place, in process. The real
//! wrapper with a stand-in sudo is theseusd's `tests/sudo.rs`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{json, Value};
use theseus_kernel::job::WrapperArgs;
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::node::{Body, ResultStatus};
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::sudo::{ASKS, TOOL};
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// The owner's Discord id, as `[places] owner` names it.
const OWNER: u64 = 900_000_000_000_000_001;
/// The sudo password the board holds, marked so any copy is found.
const PW: &str = "sudo-pw-7f3a9c-planted";
/// Another value the board holds, which a shell's quoting changes.
const ODD: &str = "alpha'beta123-planted";
/// What the test launcher runs for a job unless a test says otherwise.
const RAN: &str = "echo ran-as-root";

/// One job the launcher was given: its arguments, and its input when fed.
#[derive(Clone)]
struct Job {
    args: WrapperArgs,
    stdin: Option<Vec<u8>>,
}

/// Keeps every job and runs `script` in its place, in process.
struct Fed {
    jobs: Mutex<Vec<Job>>,
    script: Mutex<String>,
}

impl Fed {
    fn run(
        &self,
        spool: &theseus_kernel::Spool,
        args: &WrapperArgs,
        done: crate::toolrun::JobDone,
    ) -> anyhow::Result<u32> {
        let mut a = args.clone();
        a.argv = vec![
            "sh".into(),
            "-c".into(),
            self.script.lock().unwrap().clone(),
        ];
        crate::toolrun::JobLauncher::launch(&crate::toolrun::InlineLauncher, spool, &a, done)
    }
}

impl crate::toolrun::JobLauncher for Fed {
    fn launch(
        &self,
        spool: &theseus_kernel::Spool,
        args: &WrapperArgs,
        done: crate::toolrun::JobDone,
    ) -> anyhow::Result<u32> {
        self.jobs.lock().unwrap().push(Job {
            args: args.clone(),
            stdin: None,
        });
        self.run(spool, args, done)
    }
    fn launch_fed(
        &self,
        spool: &theseus_kernel::Spool,
        args: &WrapperArgs,
        done: crate::toolrun::JobDone,
        stdin: &[u8],
    ) -> anyhow::Result<u32> {
        self.jobs.lock().unwrap().push(Job {
            args: args.clone(),
            stdin: Some(stdin.to_vec()),
        });
        self.run(spool, args, done)
    }
}

struct Rig {
    core: Arc<Core>,
    fed: Arc<Fed>,
    fake: Arc<FakeProvider>,
    dir: tempfile::TempDir,
}

/// A configured daemon (so the tool is registered) whose sudo password is on
/// the board, at a `notify` enforcement, the tool's own line `approve`; `tweak`
/// says the rest.
fn rig(script: Vec<Scripted>, tweak: impl FnOnce(&mut Config)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.tools.proc_sync_secs = 10;
    cfg.policy.enforcement = Posture::Notify;
    cfg.policy.tools.insert(TOOL.into(), Posture::Approve);
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.config_file = Some(dir.path().join("theseus.toml"));
    cfg.index.enabled = false;
    cfg.secrets
        .insert("sudo_password".into(), "op://Test/sudo/password".into());
    cfg.sudo.password = Some("sudo_password".into());
    tweak(&mut cfg);
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script));
    let pairs = [
        ("sudo_password", PW),
        ("odd", ODD),
        ("anthropic_api_key", "test-sudo-provider-key-planted"),
        ("jev_api_key", "jev-test-key-0123456789"),
    ];
    let board =
        crate::secrets::SecretBoard::new(pairs.iter().map(|(n, _)| n.to_string()), Instant::now());
    board.publish(
        pairs
            .iter()
            .map(|(n, v)| {
                (
                    n.to_string(),
                    Ok(crate::secrets::Secret::new(v.to_string())),
                )
            })
            .collect(),
        "test",
    );
    let fed = Arc::new(Fed {
        jobs: Mutex::default(),
        script: Mutex::new(RAN.into()),
    });
    let core = Core::build(crate::rpc::Parts {
        secrets: board.clone(),
        scrubber: Arc::new(crate::scrub::Scrubber::from_board(board)),
        launcher: fed.clone(),
        ..crate::rpc::Parts::for_tests(cfg, fake.clone(), store)
    })
    .unwrap();
    core.tools.sudo.stand_in(PathBuf::from("/stand-in/sudo"));
    Rig {
        core,
        fed,
        fake,
        dir,
    }
}

fn sudo(input: Value) -> Scripted {
    Scripted::tools("Updating the package lists.", &[("t1", "proc_sudo", input)])
}

impl Rig {
    /// A conversation, posting to `place` (`dm:<user>`, `channel:<id>`) when given.
    fn session(&self, place: Option<&str>) -> String {
        let r = SessionRecord::new(SessionKind::Conversation, None);
        self.core.store.put_session(&r.session_id, &r).unwrap();
        if let Some(p) = place {
            self.core.outbox.bind_place(p, &r.session_id).unwrap();
        }
        r.session_id
    }

    /// A turn of `sid`, its input marked and judged as `sink` says.
    async fn turn_with(
        &self,
        sid: &str,
        input: &str,
        sink: impl FnOnce(EventSink) -> EventSink,
    ) -> TurnSubmitResult {
        let rec: SessionRecord = self.core.store.get_session(sid).unwrap().unwrap();
        let (live, _) = self.core.live_profile();
        let target = self
            .core
            .runner
            .resolve_target(&live, None, None, None)
            .unwrap();
        let sink = sink(EventSink::new(self.core.bus.clone(), sid, None));
        self.core
            .runner
            .run(TurnRequest {
                prompt: None,
                session: rec,
                input: Some(input.into()),
                target,
                sink,
                author: "test".into(),
                attachments: vec![],
                arrived: None,
                reply_to: None,
                answer_at: None,
            })
            .await
            .unwrap()
    }

    /// The owner's own turn, typed in person.
    async fn owners_turn(&self, sid: &str, input: &str) -> TurnSubmitResult {
        let mark = crate::view_gate::test_mark(&self.core.runner, sid, true);
        self.turn_with(sid, input, |s| s.with_arrival(Some(mark)).from_owner(true))
            .await
    }

    fn jobs(&self) -> Vec<Job> {
        self.fed.jobs.lock().unwrap().clone()
    }

    fn results(&self, sid: &str) -> Vec<(ResultStatus, String)> {
        self.core
            .store
            .session_nodes(sid)
            .unwrap()
            .into_iter()
            .filter_map(|(_, n)| match &n.body {
                Body::ToolResult {
                    status, content, ..
                } => Some((*status, content.clone())),
                _ => None,
            })
            .collect()
    }

    fn rows(&self, kind: &str) -> Vec<Value> {
        self.core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(5000)
            .unwrap()
            .into_iter()
            .filter(|(_, r)| r.kind == kind)
            .map(|(_, r)| r.data)
            .collect()
    }

    /// Every place the password could have been kept or sent: every node of
    /// `sid`, every ledger row, every request the model was sent, and every
    /// file under the rig's directory.
    fn holds(&self, sid: &str, needle: &str) -> Vec<String> {
        let mut found = Vec::new();
        let nodes = format!("{:?}", self.core.store.session_nodes(sid).unwrap());
        if nodes.contains(needle) {
            found.push("a node".into());
        }
        let rows = format!(
            "{:?}",
            self.core
                .store
                .ledger_tail::<crate::ledger::LedgerRow>(5000)
                .unwrap()
        );
        if rows.contains(needle) {
            found.push("the ledger".into());
        }
        if self
            .fake
            .requests()
            .iter()
            .any(|r| format!("{r:?}").contains(needle))
        {
            found.push("a model request".into());
        }
        let mut files = Vec::new();
        files_holding(self.dir.path(), needle.as_bytes(), &mut files);
        found.extend(files.iter().map(|p| p.display().to_string()));
        found
    }
}

fn files_holding(p: &Path, needle: &[u8], out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(p) else { return };
    for e in rd.flatten() {
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => files_holding(&path, needle, out),
            Ok(t)
                if t.is_file()
                    && std::fs::read(&path)
                        .is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle)) =>
            {
                out.push(path);
            }
            _ => {}
        }
    }
}

/// Every setting that would let another call run unasked is set, and each
/// call of one response still asks on its own card, with no second yes to
/// offer, worded as root's: an `open` enforcement, the session in auto mode,
/// and the sandbox as every job's class (the allow and notify lists this test
/// also set until the command-line floor went are retired, issue 72). Nothing
/// runs before its own press, and one press runs one call: the second card
/// comes once the first is answered.
#[tokio::test]
async fn every_call_asks_whatever_would_let_another_run_unasked() {
    let script = vec![
        Scripted::tools(
            "Two things need root.",
            &[
                ("t1", "proc_sudo", json!({"argv": ["true"]})),
                (
                    "t2",
                    "proc_sudo",
                    json!({"command": "true && echo two", "timeout_secs": 20}),
                ),
            ],
        ),
        Scripted::text("Done."),
    ];
    let r = rig(script, |c| {
        c.policy.enforcement = Posture::Open;
        c.sandbox.default = crate::sandbox::Class::L1;
    });
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    r.core
        .tools
        .modes
        .set(&sid, theseus_protocol::modes::SessionMode::Auto);
    let res = r.owners_turn(&sid, "update the machine").await;
    let exec = res.execution_id.clone().unwrap();
    let mut stop = res.stop_reason.clone();
    let mut seen = Vec::new();
    while stop == "awaiting_confirm" {
        let cards = r.core.pending_confirms(&sid).unwrap();
        assert_eq!(cards.len(), 1, "one card at a time: {cards:?}");
        let q = &cards[0];
        assert_eq!(q.tool, TOOL);
        assert!(
            q.reason.ends_with(&format!("— approve ({ASKS})")),
            "{}",
            q.reason
        );
        assert!(q.grant_offer.is_none(), "no second yes is offered");
        assert!(!q.floor);
        let plain = q.plain.as_ref().expect("the card's plain words");
        assert_eq!(plain.risk, "runs as root");
        assert!(plain.what.starts_with("run `true"), "{}", plain.what);
        assert!(plain.what.ends_with("` as root"), "{}", plain.what);
        assert_eq!(plain.why, "Two things need root.");
        let preview = q
            .preview
            .as_ref()
            .expect("the command, its directory and limit");
        assert!(
            preview.body.starts_with("sudo true")
                && preview.body.contains("as root, with a time limit of"),
            "{}",
            preview.body
        );
        seen.push(preview.body.clone());
        assert_eq!(
            r.jobs().len(),
            seen.len() - 1,
            "nothing runs before its own press"
        );
        r.core
            .confirm_action(&q.correlation_id, true, None, "test")
            .unwrap();
        stop = r
            .core
            .continue_execution(&exec)
            .await
            .unwrap()
            .unwrap()
            .stop_reason;
        assert_eq!(r.jobs().len(), seen.len(), "one press, one call");
    }
    assert_eq!(seen.len(), 2, "each call asked: {seen:?}");
    assert!(seen.iter().any(|b| b.contains("time limit of 20 s")));
    // Each call's gate record says it asks, at L0.
    for (_, n) in r.core.store.session_nodes(&sid).unwrap() {
        if let Body::ToolCall { gate: Some(g), .. } = &n.body {
            let d = g.decision.clone().unwrap_or_default();
            assert_eq!(d.posture.as_deref(), Some("approve"));
            assert_ne!(d.class.as_deref(), Some("l1"), "{d:?}");
        }
    }
    assert!(r.jobs().iter().all(|j| j.args.sandbox.is_none()));
}

/// The owner's press runs the one call: the root-owned shell holding sudo's
/// three calls (`sudo::CHECK_THEN_RUN`: the password checked from the input,
/// the command run with none, the password forgotten), the runtime's sudo and
/// the command after it, and the password on its input, which no argv,
/// environment, card, row, node, model request or file holds. The record
/// names who pressed, what ran, and how it ended.
#[tokio::test]
async fn the_owners_press_runs_one_call_and_the_password_goes_to_sudos_input_alone() {
    let script = vec![
        sudo(json!({"argv": ["apt-get", "update"]})),
        Scripted::text("Done."),
    ];
    let r = rig(script, |_| {});
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid, "update the package lists").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let cards = r.core.pending_confirms(&sid).unwrap();
    assert!(!serde_json::to_string(&cards).unwrap().contains(PW));
    let corr = cards[0].correlation_id.clone();
    r.core.confirm_action(&corr, true, None, "test").unwrap();
    let exec = res.execution_id.clone().unwrap();
    let cont = r.core.continue_execution(&exec).await.unwrap().unwrap();
    assert_eq!(cont.output, "Done.");
    let jobs = r.jobs();
    assert_eq!(jobs.len(), 1, "one press, one call");
    let job = &jobs[0];
    assert_eq!(
        job.args.argv,
        [
            crate::sudo::SH,
            "-c",
            crate::sudo::CHECK_THEN_RUN,
            TOOL,
            "/stand-in/sudo",
            "apt-get",
            "update"
        ]
    );
    assert_eq!(job.stdin.as_deref(), Some(format!("{PW}\n").as_bytes()));
    assert!(job.args.sandbox.is_none(), "sudo runs at L0");
    assert!(
        !job.args.env.iter().any(|(_, v)| v.contains(PW)),
        "no environment holds it"
    );
    assert!(
        job.args.redact.is_empty(),
        "the broker gave the job nothing"
    );
    let results = r.results(&sid);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, ResultStatus::Ok, "{results:?}");
    assert!(results[0].1.contains("ran-as-root"), "{results:?}");
    assert_eq!(r.holds(&sid, PW), Vec::<String>::new());
    // A positive control: the scan reads the store and the ledger.
    assert!(!r.holds(&sid, "/stand-in/sudo").is_empty());
    // The record: who pressed, what ran, and how it ended.
    let answered = r.rows("action.confirm_answered");
    assert!(
        answered
            .iter()
            .any(|a| a["correlation_id"] == json!(corr) && a["approved"] == json!(true)),
        "{answered:?}"
    );
    let started = r.rows("tool.job_started");
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0]["argv"][0], crate::sudo::SH);
    assert_eq!(started[0]["argv"][4], "/stand-in/sudo");
    assert_eq!(started[0]["argv"][6], "update");
    let ended = r.rows("action.succeeded");
    let ended = ended
        .iter()
        .find(|e| e["correlation_id"] == json!(corr))
        .expect("its completion's row");
    assert_eq!(ended["exit_code"], 0);
    assert!(ended["duration_ms"].is_u64(), "{ended}");
}

/// A command that prints the password from anywhere (it never reads it from
/// its input: `sudo::CHECK_THEN_RUN`, and theseusd's `tests/sudo.rs`) has it
/// scrubbed from its result, which keeps no raw copy; nothing else holds it.
#[tokio::test]
async fn a_password_the_command_prints_is_scrubbed_from_its_result() {
    let script = vec![sudo(json!({"argv": ["cat"]})), Scripted::text("Done.")];
    let r = rig(script, |_| {});
    // The launcher's command prints the password from a file outside the rig.
    let outside = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(outside.path(), format!("{PW}\n")).unwrap();
    *r.fed.script.lock().unwrap() = format!("cat '{}'; echo end", outside.path().display());
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid, "cat it").await;
    let corr = r.core.pending_confirms(&sid).unwrap()[0]
        .correlation_id
        .clone();
    r.core.confirm_action(&corr, true, None, "test").unwrap();
    r.core
        .continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    let results = r.results(&sid);
    assert!(
        results[0].1.contains("[redacted:sudo_password]") && results[0].1.contains("end"),
        "{results:?}"
    );
    assert_eq!(r.holds(&sid, PW), Vec::<String>::new());
}

/// With no password configured, sudo runs with `-n` and no input; its own
/// refusal is the result, with the line that says how to name a password.
#[tokio::test]
async fn with_no_password_sudo_runs_n_and_its_refusal_says_how_to_name_one() {
    let script = vec![
        sudo(json!({"argv": ["systemctl", "restart", "nginx"]})),
        Scripted::text("It needs a password."),
    ];
    let r = rig(script, |c| c.sudo.password = None);
    *r.fed.script.lock().unwrap() = "echo 'sudo: a password is required' >&2; exit 1".into();
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid, "restart nginx").await;
    let corr = r.core.pending_confirms(&sid).unwrap()[0]
        .correlation_id
        .clone();
    r.core.confirm_action(&corr, true, None, "test").unwrap();
    r.core
        .continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    let jobs = r.jobs();
    assert_eq!(
        jobs[0].args.argv,
        [
            "/stand-in/sudo",
            "-n",
            "-k",
            "--",
            "systemctl",
            "restart",
            "nginx"
        ]
    );
    assert!(jobs[0].stdin.is_none(), "no input without a password");
    let (status, text) = r.results(&sid).remove(0);
    assert_ne!(status, ResultStatus::Ok);
    assert!(text.contains("sudo: a password is required"), "{text}");
    assert!(
        text.contains("[secrets]") && text.contains("[sudo] password"),
        "how the owner names one: {text}"
    );
}

/// A decline runs nothing, and neither does a cancel of the waiting turn.
#[tokio::test]
async fn a_decline_and_a_cancel_run_nothing() {
    let script = vec![sudo(json!({"argv": ["true"]})), Scripted::text("Left it.")];
    let r = rig(script, |_| {});
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid, "do it").await;
    let corr = r.core.pending_confirms(&sid).unwrap()[0]
        .correlation_id
        .clone();
    r.core
        .confirm_action(&corr, false, Some("not today"), "test")
        .unwrap();
    r.core
        .continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.results(&sid)[0].0, ResultStatus::Declined);
    assert!(r.jobs().is_empty());

    let script = vec![sudo(json!({"argv": ["true"]}))];
    let r = rig(script, |_| {});
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid, "do it").await;
    assert_eq!(res.stop_reason, "awaiting_confirm");
    r.core
        .cancel_execution(&res.execution_id.unwrap(), "test")
        .await
        .unwrap();
    assert!(r.core.pending_confirms(&sid).unwrap().is_empty());
    assert!(r.jobs().is_empty());
}

/// The call refused in a turn, before any card: nothing waits, nothing runs,
/// and the result says why.
fn refused(r: &Rig, sid: &str, res: &TurnSubmitResult, says: &str, who: &str) {
    assert_ne!(res.stop_reason, "awaiting_confirm", "{who}: {res:?}");
    assert!(
        r.core.pending_confirms(sid).unwrap().is_empty(),
        "{who}: a card was raised"
    );
    let results = r.results(sid);
    assert_eq!(results.len(), 1, "{who}: {results:?}");
    assert_ne!(results[0].0, ResultStatus::Ok, "{who}");
    assert!(results[0].1.contains(says), "{who}: {}", results[0].1);
    assert!(r.jobs().is_empty(), "{who}: it ran");
}

/// The script of a call that is refused before it runs.
fn refused_call() -> Vec<Scripted> {
    vec![sudo(json!({"argv": ["true"]})), Scripted::text("Refused.")]
}

/// The wall (issue 91): the owner's own turn in a private place may call it, a guild channel he
/// trusts included, and nobody else's: another person's turn in that channel, a task, a shared
/// channel are each refused before any card. His DM and the terminal ask, as before. (The rest of
/// the callers who may not: the next test.)
#[tokio::test]
async fn only_the_owners_own_private_turn_may_call_it() {
    let call = refused_call;
    let trusted = "channel:900000000000000078";
    let bind = |r: &Rig| {
        r.core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
    };
    // His own turn in the channel he trusts asks, as in his DM.
    let r = rig(call(), |_| {});
    bind(&r);
    let sid = r.session(Some(trusted));
    let mark = crate::config_change::tests_wall::mark_of(OWNER, true);
    let res = r
        .turn_with(&sid, "do it", |s| {
            s.with_arrival(Some(mark)).from_owner(true)
        })
        .await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    // Another person's turn in it is refused, in the wall's words for another's turn.
    let r = rig(call(), |_| {});
    bind(&r);
    let sid = r.session(Some(trusted));
    let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
    let res = r
        .turn_with(&sid, "do it", |s| s.with_arrival(Some(guest)))
        .await;
    refused(
        &r,
        &sid,
        &res,
        crate::config_change::wall::OTHERS_TAIL,
        "a guest in a trusted channel",
    );
    // A shared channel is not offered it.
    let r = rig(call(), |_| {});
    bind(&r);
    let place = "channel:900000000000000077";
    let sid = r.session(Some(place));
    let res = r.owners_turn(&sid, "do it").await;
    refused(&r, &sid, &res, "not offered in a shared one", place);
    // A task's session.
    let r = rig(call(), |_| {});
    let parent = r.session(None);
    let mut rec = SessionRecord::new(SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent,
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    let res = r.owners_turn(&rec.session_id, "do it").await;
    refused(
        &r,
        &rec.session_id,
        &res,
        "not for a task's session",
        "task",
    );
    // The owner's own DM and his terminal ask.
    for place in [Some(format!("dm:{OWNER}")), None] {
        let r = rig(call(), |_| {});
        let sid = r.session(place.as_deref());
        let res = r.owners_turn(&sid, "do it").await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{place:?}: {res:?}");
    }
}

/// Nor may the self loop, an MCP client's session, an agent's or a job's
/// submission or a bot's turn call it, each refused before any card; and no
/// routine's grant names it.
#[tokio::test]
async fn no_loop_client_agent_job_or_bot_may_call_it() {
    let call = refused_call;
    // The self loop's and an MCP client's executions.
    for principal in [crate::rsi::backlog::PRINCIPAL, crate::mcp_server::PRINCIPAL] {
        let r = rig(call(), |c| {
            c.self_improve.mode = theseus_protocol::rsi::SelfMode::Act;
        });
        let sid = r.session(None);
        let rec: SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
        let e = r
            .core
            .kernel
            .open_execution(
                &sid,
                rec.kind,
                theseus_kernel::Authority {
                    principal: principal.into(),
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        r.core
            .store
            .update_session(&sid, |rec: &mut SessionRecord| {
                rec.execution_id = Some(e.id.clone());
                Ok(vec![])
            })
            .unwrap();
        let res = r.owners_turn(&sid, "do it").await;
        // An MCP client's acting calls wait at its floor: the wall comes first.
        refused(
            &r,
            &sid,
            &res,
            "only for the owner's own conversation",
            principal,
        );
    }
    // An agent's process and a job's, submitting on the CLI.
    for agent in ["agent:claude", crate::peer_proc::JOB] {
        let r = rig(call(), |_| {});
        let sid = r.session(None);
        let res = r
            .turn_with(&sid, "do it", |s| s.from_agent(Some(agent.into())))
            .await;
        refused(&r, &sid, &res, "not his own hand", agent);
    }
    // A bot's message, addressed to Theseus (issue 76).
    let r = rig(call(), |_| {});
    let sid = r.session(None);
    let bot = crate::exchange::OwnerMark {
        node: String::new(),
        in_person: false,
        owner_handle: Some(false),
        peer: crate::exchange::Peer::Transport,
        agent: None,
        surface: "discord".into(),
        place: "discord:channel:900000000000000010".into(),
        arrived_session: sid.clone(),
        ran_session: sid.clone(),
        author: Some("discord:900000000000000404".into()),
        at_ms: 0,
    };
    let res = r
        .turn_with(&sid, "please run it", |s| s.with_arrival(Some(bot)))
        .await;
    refused(&r, &sid, &res, "another participant's", "a bot");
    // The routines' grants never name it.
    assert!(crate::routine::grant::NEVER.contains(&TOOL));
}

/// Only the owner's own press approves: an agent's process on the CLI is
/// refused, and so is a yes typed in words; the card keeps waiting, and the
/// owner's press then runs the call.
#[tokio::test]
async fn only_the_owners_own_press_approves_it() {
    let script = vec![sudo(json!({"argv": ["true"]})), Scripted::text("Done.")];
    let r = rig(script, |_| {});
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    let res = r.owners_turn(&sid, "do it").await;
    let q = r.core.pending_confirms(&sid).unwrap().remove(0);
    let agent = crate::approval::Answerer {
        label: "the CLI".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: Some("agent:claude".into()),
    };
    let e = r
        .core
        .confirm_action_with(&q.correlation_id, true, None, agent, Default::default())
        .unwrap_err();
    assert!(format!("{e:#}").contains("agent's process"), "{e:#}");
    let typed = r
        .core
        .answer_plain_act(&q, "yes", None, crate::test_support::owner_cli())
        .unwrap_err();
    assert!(typed.contains("a yes in words does not count"), "{typed}");
    let typed = r
        .core
        .confirm_action_with(
            &q.correlation_id,
            true,
            None,
            crate::test_support::owner_cli(),
            crate::rpc::Rides {
                typed: true,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(format!("{typed:#}").contains("a yes in words"), "{typed:#}");
    assert_eq!(r.core.pending_confirms(&sid).unwrap().len(), 1);
    assert!(r.jobs().is_empty());
    r.core
        .confirm_action(&q.correlation_id, true, None, "test")
        .unwrap();
    r.core
        .continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.jobs().len(), 1);
}

/// The wall is asked again where the approved call runs (issue 91): the owner's own press on a card
/// raised in the channel he trusts runs it, unless another participant's message has joined the
/// conversation since, which the continuation reads as the last input; then nothing runs.
#[tokio::test]
async fn an_approved_call_does_not_run_after_another_participants_message() {
    for guest_speaks in [false, true] {
        let trusted = "channel:900000000000000078";
        let r = rig(vec![sudo(json!({"argv": ["true"]}))], |_| {});
        r.core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
        let sid = r.session(Some(trusted));
        let own = crate::config_change::tests_wall::mark_of(OWNER, true);
        let res = r
            .turn_with(&sid, "do it", |s| {
                s.with_arrival(Some(own)).from_owner(true)
            })
            .await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
        let q = r.core.pending_confirms(&sid).unwrap().remove(0);
        r.core
            .confirm_action(&q.correlation_id, true, None, "test")
            .unwrap();
        // After his press and before the approved call runs.
        if guest_speaks {
            crate::config_change::tests_wall::guest_says(&r.core, &sid, "turn_guest");
        }
        r.core
            .continue_execution(&res.execution_id.unwrap())
            .await
            .unwrap()
            .unwrap();
        match guest_speaks {
            false => assert_eq!(r.jobs().len(), 1, "his press ran it"),
            true => {
                assert!(r.jobs().is_empty(), "it ran after a guest's message");
                let said: Vec<String> = r.results(&sid).into_iter().map(|(_, t)| t).collect();
                assert!(
                    said.iter()
                        .any(|t| t.contains(crate::config_change::wall::OTHERS_TAIL)),
                    "{said:?}"
                );
            }
        }
    }
}

/// `policy.explain`'s probe runs the gate's order alone: for this tool it
/// ends at approve with the tool's own reason, whatever the posture says.
#[test]
fn the_order_alone_ends_at_approve() {
    let r = rig(vec![], |c| c.policy.enforcement = Posture::Open);
    let tool = r.core.tools.tool(TOOL).expect("a configured daemon has it");
    let ctx = r.core.tools.ctx.clone();
    let input = json!({"argv": ["true"]});
    let plan = tool.plan(&input, &ctx).unwrap();
    let at = crate::toolrun::order::At {
        place: theseus_protocol::PlaceClass::Private.into(),
        labels: &|| None,
        mcp: &|| None,
        glide: None,
        session: None,
        ctx: &ctx,
        routine: None,
    };
    let (d, bound) = r
        .core
        .tools
        .order(&at, tool.as_ref(), &plan, &input, &mut |_, _| {});
    assert_eq!(d.posture, Posture::Approve);
    assert!(d.reason.ends_with(&format!("({ASKS})")), "{}", d.reason);
    assert!(!bound.l1());
}

mod caused;
mod queued;
mod told;

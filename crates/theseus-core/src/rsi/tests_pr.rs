//! `self.propose_change` through the whole core (theseus-pw1q.8), over
//! `tests_tree`'s throwaway repository and its stand-in gate: a stand-in
//! model calls the tool, edits the tree with `fs.write`, and calls it again.
//! - mode off: no tool; mode act: offered;
//! - a session whose principal is not `"self"` is refused, and told how his own work lands, writing nothing;
//! - a green attempt: one `self.branch.built` row, a frozen report ending
//!   `<!-- REPORT COMPLETE -->`, the branch kept in `[self] repo` and never
//!   pushed (issue 53), the tree closed;
//! - a halt between phases stops it, and the row says before which;
//! - a change that touches the keel is not held at its own gate (issue 111):
//!   no mark, no card, no refusal; the join's card names it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use theseus_kernel::Authority;
use theseus_protocol::rsi::{SelfHaltParams, SelfMode, SelfResumeParams};
use theseus_protocol::SessionKind;

use super::pr::{COMPLETE, PROPOSE};
use super::tests_tree::{fixture, hermetic, Fixture};
use crate::approval::Answerer;
use crate::bus::EventSink;
use crate::policy::Posture;
use crate::provider::{
    DeltaSink, FakeProvider, Provider, ProviderFuture, ProviderRequest, Scripted,
};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

const WIRE: &str = "self_propose_change";

/// Answers each turn's first request with the call queued for it, and a
/// call's result with a line of text; keeps every request.
#[derive(Default)]
struct Model {
    calls: Mutex<Vec<(String, Value)>>,
    requests: Mutex<Vec<ProviderRequest>>,
    /// Done once, as its next call is answered.
    answering: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Provider for Model {
    fn name(&self) -> &str {
        "fake"
    }
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a> {
        self.requests.lock().unwrap().push(req.clone());
        if let Some(f) = self.answering.lock().unwrap().take() {
            f();
        }
        let answers_a_call = crate::tests_places::answers_a_call(req);
        let answer = match self.calls.lock().unwrap().pop() {
            Some((tool, input)) if !answers_a_call => {
                Scripted::tools("", &[("c1", tool.as_str(), input)])
            }
            _ => Scripted::text("Done."),
        };
        Box::pin(async move {
            FakeProvider::scripted(vec![answer])
                .stream_message(req, on_delta)
                .await
        })
    }
}

pub(crate) struct Rig {
    pub(crate) core: Arc<Core>,
    model: Arc<Model>,
    pub(crate) f: Fixture,
    _work: tempfile::TempDir,
}

pub(crate) fn rig(mode: SelfMode, remote: Option<&str>) -> Rig {
    rig_with(mode, remote, |_| {})
}

fn rig_with(mode: SelfMode, remote: Option<&str>, edit: impl FnOnce(&mut Config)) -> Rig {
    rig_on(fixture(), mode, remote, edit)
}

/// [`rig_with`] over a fixture the test made (a gate of its own).
pub(crate) fn rig_on(
    f: Fixture,
    mode: SelfMode,
    remote: Option<&str>,
    edit: impl FnOnce(&mut Config),
) -> Rig {
    rig_launching(f, mode, remote, edit, None)
}

/// [`rig_on`], with the jobs a call starts handed to `launcher` when there is one.
fn rig_launching(
    f: Fixture,
    mode: SelfMode,
    remote: Option<&str>,
    edit: impl FnOnce(&mut Config),
    launcher: Option<Arc<dyn crate::toolrun::JobLauncher>>,
) -> Rig {
    let work = tempfile::tempdir().unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = f.place.state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(work.path().canonicalize().unwrap().display().to_string());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.self_improve.mode = mode;
    cfg.self_improve.repo = Some(f.place.repo.display().to_string());
    cfg.self_improve.remote = remote.map(str::to_string);
    // The owner, by his Discord id, whose press in the DM answers a publish card that names protected things
    // (issue 111, `join::tests_publish::owner_says_yes`).
    cfg.places.owner = Some(vec![format!(
        "discord:{}",
        crate::rsi::join::tests_publish::OWNER
    )]);
    edit(&mut cfg);
    let store = Store::open(&f.place.state.join("store")).unwrap();
    let model = Arc::new(Model::default());
    let mut parts = crate::rpc::Parts::for_tests(cfg, model.clone(), store);
    if let Some(l) = launcher {
        parts.launcher = l;
    }
    let core = Core::build(parts).unwrap();
    crate::test_support::private_by_id(&core);
    core.tools.self_pr.set_env(hermetic());
    let cli = Answerer::from("the CLI");
    core.self_resume(&SelfResumeParams::default(), &cli)
        .unwrap();
    Rig {
        core,
        model,
        f,
        _work: work,
    }
}

impl Rig {
    /// A session whose execution's principal is `principal`.
    pub(crate) fn session(&self, principal: &str) -> String {
        let mut r = SessionRecord::new(SessionKind::Conversation, None);
        let e = self
            .core
            .kernel
            .open_execution(
                &r.session_id,
                r.kind,
                Authority {
                    principal: principal.into(),
                    ..Default::default()
                },
                None,
                None,
            )
            .unwrap();
        r.execution_id = Some(e.id);
        self.core.store.put_session(&r.session_id, &r).unwrap();
        r.session_id
    }

    /// A call the next request that asks first takes: a nested turn's (a fixer's, a reviewer's).
    pub(crate) fn queue_call(&self, tool: &str, input: Value) {
        self.model.calls.lock().unwrap().push((tool.into(), input));
    }

    /// Every request the stand-in model was sent.
    pub(crate) fn requests(&self) -> Vec<crate::provider::ProviderRequest> {
        self.model.requests.lock().unwrap().clone()
    }

    /// One turn whose model makes `call`, and the result it read.
    pub(crate) async fn turn(&self, sid: &str, tool: &str, input: Value) -> String {
        self.turn_as(sid, None, tool, input).await
    }

    /// [`Self::turn`], the loop halted as its model makes `call`. Its turn stands still after the call, as any of the loop's
    /// does while it is halted, until this lets the loop go on.
    async fn turn_halted(&self, sid: &str, input: Value, p: SelfHaltParams) -> String {
        let core = self.core.clone();
        *self.model.answering.lock().unwrap() = Some(Box::new(move || {
            core.self_halt(&p, &Answerer::from("the CLI")).unwrap();
        }));
        let (said, ()) = tokio::join!(self.turn(sid, WIRE, input), self.goes_on(sid));
        said
    }

    /// The halted loop goes on once the turn in `sid` has one result more.
    async fn goes_on(&self, sid: &str) {
        let results = || {
            let nodes = self.core.store.session_nodes(sid).unwrap();
            (nodes.iter())
                .filter(|(_, n)| matches!(n.body, crate::node::Body::ToolResult { .. }))
                .count()
        };
        let before = results();
        crate::test_support::until_within("result of the call", 60, || results() > before).await;
        let who = Answerer::from("the CLI");
        self.core.self_resume(&Default::default(), &who).unwrap();
    }

    /// A message in `sid`, for whatever turn hears it.
    pub(crate) async fn turn_as(
        &self,
        sid: &str,
        mark: Option<crate::exchange::OwnerMark>,
        tool: &str,
        input: Value,
    ) -> String {
        self.model.calls.lock().unwrap().push((tool.into(), input));
        let req = self.request(sid, "go on", mark);
        self.core.runner.run(req).await.unwrap();
        self.last_result()
    }

    fn request(
        &self,
        sid: &str,
        text: &str,
        mark: Option<crate::exchange::OwnerMark>,
    ) -> TurnRequest {
        let rec: SessionRecord = self.core.store.get_session(sid).unwrap().unwrap();
        let (live, _) = self.core.live_profile();
        let target = self
            .core
            .runner
            .resolve_target(&live, None, None, None)
            .unwrap();
        TurnRequest {
            prompt: None,
            session: rec,
            input: Some(text.into()),
            target,
            sink: EventSink::new(self.core.bus.clone(), sid, None).with_arrival(mark),
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        }
    }

    pub(crate) fn last_result(&self) -> String {
        let reqs = self.model.requests.lock().unwrap();
        let last = reqs.last().unwrap();
        let blocks = last.messages.last().unwrap()["content"].clone();
        blocks
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "tool_result")
            .map(|b| b["content"].to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn offered(&self) -> bool {
        let reqs = self.model.requests.lock().unwrap();
        let tools = serde_json::to_string(&reqs.last().unwrap().tools).unwrap();
        tools.contains(WIRE)
    }

    pub(crate) fn rows(&self) -> Vec<Value> {
        self.core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(100_000)
            .unwrap()
            .into_iter()
            .filter(|(_, r)| r.kind == "self.branch.built")
            .map(|(_, r)| r.data)
            .collect()
    }

    /// Open the tree, and write `file` into it with `fs.write`.
    async fn open_and_edit(&self, sid: &str, file: &str) -> PathBuf {
        let said = self.turn(sid, WIRE, propose()).await;
        assert!(said.contains("Tree open for trim-the-sails"), "{said}");
        let tree = self
            .f
            .place
            .trees()
            .canonicalize()
            .unwrap()
            .join("trim-the-sails");
        let path = tree.join(file);
        let said = self
            .turn(
                sid,
                "fs_write",
                json!({"path": path, "content": "trimmed\n"}),
            )
            .await;
        assert!(path.exists(), "fs.write in the tree ran: {said}");
        tree
    }
}

fn upstream_refs(f: &Fixture) -> String {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(&f.upstream)
        .args(["for-each-ref", "--format=%(refname)"])
        .envs(hermetic())
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

#[tokio::test]
async fn mode_off_offers_no_tool_and_act_does() {
    let off = rig(SelfMode::Off, None);
    assert!(off.core.tools.registry.get(PROPOSE).is_none());
    // An operator's turn: with the mode off a self session's turn spends
    // nothing, so it never reaches the model (the self budget refuses it).
    let sid = off.session("operator");
    off.turn(&sid, "fs_list", json!({"path": "."})).await;
    assert!(!off.offered(), "mode off: no tool");
    let act = rig(SelfMode::Act, None);
    assert!(act.core.tools.registry.get(PROPOSE).is_some());
    let sid = act.session("self");
    act.turn(&sid, "fs_list", json!({"path": "."})).await;
    assert!(act.offered(), "mode act: offered");
}

#[tokio::test]
async fn a_session_that_is_not_the_loops_is_told_the_road() {
    let r = rig(SelfMode::Act, None);
    let sid = r.session("operator");
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("land it with work.land"), "{said}");
    assert!(
        !r.f.place.trees().join("trim-the-sails").exists(),
        "no tree"
    );
    assert!(r.rows().is_empty(), "no row");
}

/// The loop's own session lands nothing by the road of what he asked for.
#[tokio::test]
async fn only_what_he_asked_for_is_landed() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = r.session("self");
    let said = r
        .turn(&sid, "work_land", json!({"title": "Trim the sails"}))
        .await;
    assert!(
        said.contains("not shown to be work that the owner asked for"),
        "{said}"
    );
    assert!(crate::rsi::join::handed::Book::read(&r.core.store)
        .unwrap()
        .handed
        .is_empty());
}

/// Halted, nothing begins, and no probe of L1 is run: the halt's words are the answer (issue 96:
/// no probe of L1 is asked before a build any more, halted or not).
#[tokio::test]
async fn a_halted_switch_does_not_probe_l1() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = r.session("self");
    let said = r
        .turn_halted(&sid, propose(), SelfHaltParams::default())
        .await;
    assert!(!said.contains("the probe must not run"), "{said}");
    assert!(
        said.contains("halted") || said.contains("kill switch"),
        "{said}"
    );
    assert!(r.rows().is_empty(), "no row");
}

#[tokio::test]
async fn a_green_attempt_reports_keeps_its_branch_here_and_closes() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = r.session("self");
    let tree = r.open_and_edit(&sid, "sails.txt").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is green"), "{said}");
    assert!(said.contains("The branch stays on this machine"), "{said}");
    let rows = r.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row["gate"], "green");
    assert_eq!(row["item"], "trim-the-sails");
    assert!(row["stopped_at"].is_null());
    assert_eq!(
        row["numbers"]["pushed"], false,
        "issue 53: nothing pushes a branch"
    );
    let branch = row["branch"].as_str().unwrap().to_string();
    assert!(branch.starts_with("self/") && branch.ends_with("-trim-the-sails"));
    // The frozen report: where S4 says, complete, read-only.
    let report = PathBuf::from(row["report"].as_str().unwrap());
    assert_eq!(
        report,
        r.f.place
            .reports()
            .join(format!("{}.md", branch.replace('/', "-")))
    );
    let text = std::fs::read_to_string(&report).unwrap();
    assert!(text.trim_end().ends_with(COMPLETE), "{text}");
    for want in [
        "- Gate: green",
        "- Item: trim-the-sails",
        "- Issue: theseus-sail1",
        "Trim the sails",
        "(trim-the-sails)",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    assert!(std::fs::metadata(&report).unwrap().permissions().readonly());
    // The branch stays in the repo and never reaches the remote (issue 53): main is all the remote has.
    assert_eq!(
        upstream_refs(&r.f),
        "refs/heads/main",
        "no branch at the remote"
    );
    let here = super::tests_tree::git(
        &r.f.place.repo,
        &["rev-parse", &format!("refs/heads/{branch}")],
    );
    assert_eq!(
        row["head"],
        here.as_str(),
        "the branch is in [self] repo at its head"
    );
    // The tree and its build tree are gone; the branch stays in the repo.
    assert!(!tree.exists());
    assert!(!r.f.place.targets().join("trim-the-sails").exists());
    let listed = r.core.self_branches(&Default::default()).unwrap();
    assert_eq!(listed.branches.len(), 1);
    assert_eq!(listed.branches[0].branch, branch);
    assert_eq!(listed.branches[0].gate.as_deref(), Some("green"));
    assert!(listed.branches[0].tree.is_none());
}

/// The two lines of the owner's card: at the top of the report, in the row and in the news of it, and never in the commit,
/// which may be public. An over-long one builds nothing.
#[tokio::test]
async fn a_change_with_what_and_why_opens_its_report_with_them() {
    let r = rig(SelfMode::Act, Some("origin"));
    bind_the_owners_dm(&r);
    let sid = r.session("self");
    r.open_and_edit(&sid, "sails.txt").await;
    let with = |what: &str| {
        let mut p = propose();
        p["what_changes"] = json!(what);
        p["why_it_matters"] = json!("A calm night's sleep.");
        p
    };
    let said = r.turn(&sid, WIRE, with(&"sail ".repeat(60))).await;
    assert!(
        said.contains("Not run") && said.contains("240 characters at most"),
        "{said}"
    );
    assert!(r.rows().is_empty(), "nothing was built");
    let said = r.turn(&sid, WIRE, with("The sails trim themselves.")).await;
    assert!(said.contains("the gate is green"), "{said}");
    let row = r.rows()[0].clone();
    assert_eq!(
        row["lines"],
        json!({"what": "The sails trim themselves.", "why": "A calm night's sleep."})
    );
    let text = std::fs::read_to_string(row["report"].as_str().unwrap()).unwrap();
    let top = "\n\nWhat: The sails trim themselves.\nWhy: A calm night's sleep.\nChecked: not yet.";
    let at = text.find(top).unwrap_or_else(|| panic!("{text}"));
    assert!(at < text.find("- Item:").unwrap(), "{text}");
    let posts = crate::tests_day_ceiling::posts(&r.core, "self_build");
    let news = posts[0]["text"].as_str().unwrap();
    assert!(
        news.starts_with("What: The sails trim themselves.\nWhy: "),
        "{news}"
    );
    let branch = row["branch"].as_str().unwrap();
    let log = super::tests_tree::git(&r.f.place.repo, &["log", "-1", "--format=%B", branch]);
    assert!(!log.contains("trim themselves"), "{log}");
}

/// One from a caller that knows nothing of them says so, and builds as before.
#[tokio::test]
async fn a_change_without_what_and_why_says_so_in_its_report() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = r.session("self");
    r.open_and_edit(&sid, "sails.txt").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is green"), "{said}");
    let row = r.rows()[0].clone();
    assert!(row.get("lines").is_none(), "{row}");
    let text = std::fs::read_to_string(row["report"].as_str().unwrap()).unwrap();
    let none = super::what_why::NONE;
    assert!(
        text.find(none).unwrap() < text.find("- Item:").unwrap(),
        "{text}"
    );
}

#[tokio::test]
async fn a_red_attempt_keeps_the_tree_and_the_next_is_a_new_branch() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = r.session("self");
    let tree = r.open_and_edit(&sid, "broken.txt").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is red"), "{said}");
    assert!(tree.exists(), "a red tree stays for another attempt");
    assert_eq!(
        upstream_refs(&r.f),
        "refs/heads/main",
        "a red branch is not pushed"
    );
    std::fs::remove_file(tree.join("broken.txt")).unwrap();
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is green"), "{said}");
    let rows = r.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0]["gate"].as_str(), rows[1]["gate"].as_str()),
        (Some("red"), Some("green"))
    );
    let (b1, b2) = (
        rows[0]["branch"].as_str().unwrap(),
        rows[1]["branch"].as_str().unwrap(),
    );
    assert_eq!(
        b2,
        format!("{b1}-2"),
        "each attempt its own branch and report"
    );
    assert!(Path::new(rows[0]["report"].as_str().unwrap()).exists());
}

#[tokio::test]
async fn a_halt_between_phases_stops_it_and_the_row_says_where() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = r.session("self");
    let tree = r.open_and_edit(&sid, "sails.txt").await;
    let p = SelfHaltParams {
        why: Some("the wind turned".into()),
        ..Default::default()
    };
    let said = r.turn_halted(&sid, propose(), p).await;
    assert!(said.contains("Stopped before the commit"), "{said}");
    let rows = r.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["gate"], "halted");
    assert_eq!(rows[0]["stopped_at"], "commit");
    assert!(rows[0]["report"].is_null());
    assert!(tree.exists(), "nothing more was done");
    assert_eq!(upstream_refs(&r.f), "refs/heads/main");
}

/// The owner's DM, bound: where a card would go if this gate posted one (issue 111: it posts none).
fn bind_the_owners_dm(r: &Rig) {
    r.core
        .runner
        .place_rule
        .bind_one(crate::places::BoundPlace {
            target: "discord:dm:7".into(),
            name: "DM".into(),
            private: true,
            ..Default::default()
        });
}

/// A change that touches the keel builds to green at its own gate (issue 111): its gate judges no keel
/// range, so nothing marks the tree, no keel card is posted and no later call is refused. What it
/// touches is the join's card's to name.
#[tokio::test]
async fn a_keel_touching_change_is_not_held_at_its_own_gate() {
    let r = rig(SelfMode::Act, Some("origin"));
    bind_the_owners_dm(&r);
    let sid = r.session("self");
    r.open_and_edit(&sid, "keel.txt").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(!said.contains("stopped at the keel"), "{said}");
    let rows = r.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["gate"], "green", "{:?}", rows[0]);
    assert_eq!(
        crate::tests_day_ceiling::posts(&r.core, "self_keel").len(),
        0,
        "no keel card"
    );
    assert!(
        !r.f.place.trees().join("trim-the-sails.keel").exists(),
        "no keel mark"
    );
    assert_eq!(upstream_refs(&r.f), "refs/heads/main", "nothing was pushed");
}

/// A red build on the three surfaces the owner looks at (theseus-1eemp). The
/// loop pushed and posted on green alone, so the 126 self builds since
/// 2026-10-20, none of them green, left the forum, the item's thread and the
/// note with nothing but the backlog's line that work had started.
mod told {
    use super::*;
    use theseus_protocol::tasks::{TaskOrigin, TaskRecord, TaskState};

    /// Where this item's task reports: the thread the binding bound to it.
    const THREAD: &str = "discord:channel:4242";

    /// A rig whose item has a task of its own, bound to its thread, with the
    /// owner's DM bound as a daemon that has a Discord has it.
    fn rig_with_task() -> (Rig, String) {
        rig_with_task_on(rig(SelfMode::Act, Some("origin")))
    }

    /// [`rig_with_task`] over a rig the test made.
    fn rig_with_task_on(r: Rig) -> (Rig, String) {
        let sid = r.session("self");
        let t = TaskRecord {
            id: "trim-the-sails".into(),
            version: 1,
            title: "Trim the sails".into(),
            state: TaskState::InProgress,
            session: Some(sid.clone()),
            origin: TaskOrigin {
                session: "self:backlog".into(),
                principal: "self".into(),
                ..Default::default()
            },
            ..TaskRecord::default()
        };
        r.core
            .store
            .append(&[crate::task_graph::record(&t).unwrap()])
            .unwrap();
        r.core.outbox.task_bound(&sid, THREAD);
        // A self item's thread is private, as the forum it lives in is; and
        // the owner's DM is bound, as it is on a daemon that has a Discord.
        for (target, name) in [(THREAD, "#self"), ("discord:dm:7", "DM")] {
            r.core
                .runner
                .place_rule
                .bind_one(crate::places::BoundPlace {
                    target: target.into(),
                    name: name.into(),
                    private: true,
                    ..Default::default()
                });
        }
        (r, sid)
    }

    mod base_red;
    mod capped;
    mod second_look;

    fn thread_posts(r: &Rig, kind: &str) -> Vec<Value> {
        r.core
            .outbox
            .open_for(THREAD)
            .iter()
            .filter(|a| crate::outbox::kind_of(a) == kind)
            .map(|a| crate::outbox::body_of(a).clone())
            .collect()
    }

    fn task_of(r: &Rig) -> TaskRecord {
        crate::task_graph::get(&r.core.store, "trim-the-sails")
            .unwrap()
            .expect("the item's task")
    }

    /// Surface one: the item's own thread hears the verdict when the gate
    /// ends, not when the session does, and it names the phase and the report.
    #[tokio::test]
    async fn a_red_gate_posts_the_verdict_to_the_items_thread() {
        let (r, sid) = rig_with_task();
        r.open_and_edit(&sid, "broken.txt").await;
        let said = r.turn(&sid, WIRE, propose()).await;
        assert!(said.contains("the gate is red"), "{said}");
        let posts = thread_posts(&r, "self_build_red");
        assert_eq!(posts.len(), 1, "one line in the item's thread: {posts:?}");
        let text = posts[0]["text"].as_str().unwrap();
        assert!(text.contains("ended red"), "{text}");
        assert!(text.contains("in suite"), "the phase it failed in: {text}");
        assert!(text.contains("self-20"), "the frozen report: {text}");
        assert_eq!(posts[0]["item"], "trim-the-sails");
    }

    /// Surface two: the task record the forum post stands on carries the
    /// gate's verdict as evidence. Its state is the pipeline's to move, so a
    /// red build's item is still in progress after this.
    #[tokio::test]
    async fn a_red_gate_is_evidence_on_the_items_task() {
        let (r, sid) = rig_with_task();
        r.open_and_edit(&sid, "broken.txt").await;
        r.turn(&sid, WIRE, propose()).await;
        let t = task_of(&r);
        let e = t
            .evidence
            .iter()
            .find(|e| e.identity == "gate:red")
            .unwrap_or_else(|| panic!("no gate verdict on the task: {:?}", t.evidence));
        let note = e.note.as_deref().unwrap_or("");
        assert!(
            note.contains("ended red") && note.contains("in suite"),
            "{note}"
        );
        assert!(note.contains("exit 1"), "{note}");
        assert_eq!(e.by, "self-pr");
        assert_eq!(t.state, TaskState::InProgress, "the pipeline closes it");
        assert_eq!(t.version, 2, "one change to it");
    }

    /// Surface three: the next note the owner reads - the night's or the
    /// morning's - says how the build ended beside the line that said it
    /// started, through the fold the starts already go through.
    #[tokio::test]
    async fn a_red_gate_is_in_the_next_note() {
        let (r, sid) = rig_with_task();
        r.open_and_edit(&sid, "broken.txt").await;
        r.turn(&sid, WIRE, propose()).await;
        let folded = r.core.folded_read();
        assert_eq!(folded.ended.len(), 1, "{folded:?}");
        let line = folded.lines().join("\n");
        assert!(
            line.contains("ended red"),
            "the morning note's line: {line}"
        );
        assert!(line.contains("in suite"), "{line}");
        let night = crate::rsi::backlog::Night {
            ended: folded.as_ended(),
            ..Default::default()
        };
        assert!(!night.said_nothing(), "an ending is worth a note");
        let text =
            crate::rsi::backlog::start::night_text(&night, |id| crate::rsi::backlog::start::Item {
                title: id.into(),
                count: 0,
                since_ms: 0,
            });
        assert!(
            text.contains("ended red in suite"),
            "the night's note: {text}"
        );
        assert!(text.contains("1 ended"), "its title counts it: {text}");
    }

    /// A green build says so on the same three surfaces: the owner reads one
    /// vocabulary, and a quiet thread means no build ran.
    #[tokio::test]
    async fn a_green_gate_says_so_too() {
        let (r, sid) = rig_with_task();
        r.open_and_edit(&sid, "sails.txt").await;
        let said = r.turn(&sid, WIRE, propose()).await;
        assert!(said.contains("the gate is green"), "{said}");
        let posts = thread_posts(&r, "self_build");
        assert_eq!(posts.len(), 1, "{posts:?}");
        assert!(posts[0]["text"].as_str().unwrap().contains("ended green"));
        assert!(task_of(&r)
            .evidence
            .iter()
            .any(|e| e.identity == "gate:green"));
        assert_eq!(r.core.folded_read().ended.len(), 1);
    }

    /// The same rig with **nothing bound to the item's session** - the live
    /// daemon's own shape, where a self item's session is in none of the three
    /// ways `Outbox::try_target` resolves one. `dm_bound` is whether the
    /// daemon has a Discord at all.
    ///
    /// The four tests above bind a thread by hand (`Outbox::task_bound`), and
    /// that is exactly why they were green through 126 silent builds: the
    /// binding they make is the one thing the pipeline never makes.
    fn rig_in_no_place(dm_bound: bool) -> (Rig, String) {
        let r = rig(SelfMode::Act, Some("origin"));
        let sid = r.session("self");
        let t = TaskRecord {
            id: "trim-the-sails".into(),
            version: 1,
            title: "Trim the sails".into(),
            state: TaskState::InProgress,
            session: Some(sid.clone()),
            origin: TaskOrigin {
                session: "self:backlog".into(),
                principal: "self".into(),
                ..Default::default()
            },
            ..TaskRecord::default()
        };
        r.core
            .store
            .append(&[crate::task_graph::record(&t).unwrap()])
            .unwrap();
        if dm_bound {
            r.core
                .runner
                .place_rule
                .bind_one(crate::places::BoundPlace {
                    target: "discord:dm:7".into(),
                    name: "DM".into(),
                    private: true,
                    ..Default::default()
                });
        }
        (r, sid)
    }

    /// What the operator's lane holds of `kind`: where approvals go, whichever
    /// DM that is, and where the night's own note already goes.
    fn operator_posts(r: &Rig, kind: &str) -> Vec<Value> {
        r.core
            .outbox
            .open_for(crate::outbox::OPERATOR_TARGET)
            .iter()
            .filter(|a| crate::outbox::kind_of(a) == kind)
            .map(|a| crate::outbox::body_of(a).clone())
            .collect()
    }

    /// Surface one as the live daemon has it (theseus-1eemp): the item's
    /// session resolves to nothing, so the verdict goes to the operator's
    /// lane - the same DM the night's note arrives in - with the phase and the
    /// report it carries in a thread. **Nothing is bound by hand in this
    /// test**, which is what makes it the end-to-end assertion the four above
    /// cannot be: they pass on a tree where `told_where_it_reports` never
    /// fires at all.
    #[tokio::test]
    async fn with_no_thread_a_red_gate_posts_the_verdict_to_the_operator() {
        let (r, sid) = rig_in_no_place(true);
        assert_eq!(
            r.core.outbox.target(&sid),
            None,
            "the pipeline's own shape: the item's session is in no place"
        );
        r.open_and_edit(&sid, "broken.txt").await;
        let said = r.turn(&sid, WIRE, propose()).await;
        assert!(said.contains("the gate is red"), "{said}");
        assert!(
            thread_posts(&r, "self_build_red").is_empty(),
            "there is no thread to post to"
        );
        let posts = operator_posts(&r, "self_build_red");
        assert_eq!(posts.len(), 1, "one line to the operator: {posts:?}");
        let text = posts[0]["text"].as_str().unwrap();
        assert!(text.contains("ended red"), "{text}");
        assert!(text.contains("in suite"), "the phase it failed in: {text}");
        assert!(text.contains("self-20"), "the frozen report: {text}");
        assert_eq!(posts[0]["item"], "trim-the-sails");
        assert_eq!(r.core.folded_read().ended.len(), 1, "and in the note");
    }

    /// A green build reaches the operator by the same route and under its own
    /// kind, so both kinds are driven through `hold_operator_kind` and through
    /// the binding's `every_operator_kind_plans_a_write_on_the_operator_lane`.
    #[tokio::test]
    async fn with_no_thread_a_green_gate_says_so_to_the_operator() {
        let (r, sid) = rig_in_no_place(true);
        r.open_and_edit(&sid, "sails.txt").await;
        let said = r.turn(&sid, WIRE, propose()).await;
        assert!(said.contains("the gate is green"), "{said}");
        let posts = operator_posts(&r, "self_build");
        assert_eq!(posts.len(), 1, "{posts:?}");
        assert!(posts[0]["text"].as_str().unwrap().contains("ended green"));
        assert_eq!(posts[0]["item"], "trim-the-sails");
    }

    /// A headless daemon - no thread and no DM bound - says nothing on this
    /// surface, exactly as before. An operator post with no DM behind it would
    /// wait for ever rather than be refused, because `refuse_unbound` exempts
    /// `OPERATOR_TARGET` by name.
    ///
    /// **The task record is the only surface a headless daemon keeps**, and
    /// that is worth knowing: `folded_add_ended` is gated on the same
    /// `owner_dm_bound` (`backlog/folded.rs:204`), so the note is empty here
    /// too. The note is not a fallback for the post; both want a DM.
    #[tokio::test]
    async fn with_no_dm_bound_a_red_gate_posts_nowhere() {
        let (r, sid) = rig_in_no_place(false);
        r.open_and_edit(&sid, "broken.txt").await;
        r.turn(&sid, WIRE, propose()).await;
        assert!(
            operator_posts(&r, "self_build_red").is_empty(),
            "a post was staged with no DM to deliver it"
        );
        assert!(thread_posts(&r, "self_build_red").is_empty());
        assert!(
            task_of(&r)
                .evidence
                .iter()
                .any(|e| e.identity == "gate:red"),
            "the task record is the surface that is left"
        );
        assert_eq!(
            r.core.folded_read().ended.len(),
            0,
            "the fold wants the same DM: it is not a fallback for the post"
        );
    }
}

/// The daemon's own notice sink (theseus-ccik8's every-30-minutes may-build
/// inform notice goes through it), not a test's stand-in: `Board::place`
/// builds it from the attached core's outbox, so a notice sent through the
/// place a self build runs in lands in the owner's DM as a quiet one.
#[tokio::test]
async fn a_places_own_notice_sink_posts_a_quiet_notice_to_the_owner() {
    let r = rig(SelfMode::Act, None);
    let place = r
        .core
        .tools
        .self_pr
        .place(&r.f.place.repo.to_string_lossy());
    let sink = place.notify.expect("an attached board's place has a sink");
    let text = "The gate has waited 30 minutes for may-build: busy (theseus-ccik8).";
    sink.send(text.to_string());
    let sent: Vec<_> = r
        .core
        .kernel
        .outbox_actions()
        .unwrap()
        .into_iter()
        .filter(|a| crate::outbox::kind_of(a) == "notice")
        .filter(|a| crate::outbox::body_of(a)["text"] == text)
        .collect();
    assert_eq!(sent.len(), 1, "one notice staged: {sent:?}");
    assert_eq!(
        crate::outbox::target_of(&sent[0]),
        crate::outbox::OPERATOR_TARGET
    );
    let body = crate::outbox::body_of(&sent[0]);
    assert_eq!(
        body["quiet"], true,
        "inform: a badge and the digest, never a ping"
    );
}

fn propose() -> Value {
    json!({"item": "trim-the-sails", "issue": "theseus-sail1", "why": "Trim the sails before the wind."})
}

/// A self session's work through the whole core, with a posture that asks
/// before every call. The state dir was on the approve list until the owner
/// retired it (2026-11-03, theseus-c4i8m), and that list is what used to
/// single the tree out; the posture is what makes a call wait now, and
/// self-improvement fails open past it (theseus-cudar), so a self session
/// works in its tree, and in the rest of the state dir, with a notice. The
/// floor is what still asks. Each scenario is a self session of its own,
/// with its task.
mod own_tree {
    use super::*;
    use crate::rsi::own_state;
    use theseus_protocol::tasks::{TaskOrigin, TaskRecord, TaskState};

    mod builder_folder;
    mod git_pin;
    mod own_state_refused;
    mod proc_in_tree;
    mod registries;
    mod turns;

    fn held(edit: impl FnOnce(&mut Config)) -> Rig {
        rig_with(SelfMode::Act, None, |cfg| {
            // Every call waits, so a self session's soft hold is there to
            // fail open and the floor's hard one is there to stay.
            cfg.policy.enforcement = Posture::Approve;
            cfg.policy.tools.clear();
            edit(cfg);
        })
    }

    /// A self session, the task of that name it belongs to, and the task's tree.
    fn task(r: &Rig, id: &str) -> (String, PathBuf) {
        let sid = task_record(r, id);
        let tree = r.f.place.state.join("self").join("trees").join(id);
        std::fs::create_dir_all(&tree).unwrap();
        (sid, tree.canonicalize().unwrap())
    }

    /// A self session and its task's record, with no tree made.
    fn task_record(r: &Rig, id: &str) -> String {
        let sid = r.session("self");
        let t = TaskRecord {
            id: id.into(),
            version: 1,
            title: id.into(),
            state: TaskState::InProgress,
            session: Some(sid.clone()),
            origin: TaskOrigin {
                session: "self:backlog".into(),
                principal: "self".into(),
                ..Default::default()
            },
            ..TaskRecord::default()
        };
        r.core
            .store
            .append(&[crate::task_graph::record(&t).unwrap()])
            .unwrap();
        sid
    }

    /// Whether the session has a call waiting for the owner.
    fn asked(r: &Rig, sid: &str) -> bool {
        !r.core.pending_confirms(sid).unwrap().is_empty()
    }

    #[tokio::test]
    async fn the_self_task_reads_and_writes_its_own_tree_without_asking() {
        let r = held(|_| {});
        let (sid, tree) = task(&r, "sails");
        let file = tree.join("a.txt");
        let input = json!({"path": file, "content": "trimmed\n"});
        r.turn(&sid, "fs_write", input).await;
        assert!(!asked(&r, &sid), "a write in its own tree");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "trimmed\n");
        let said = r.turn(&sid, "fs_read", json!({"path": file})).await;
        assert!(!asked(&r, &sid), "a read in its own tree");
        assert!(said.contains("trimmed"), "{said}");
    }

    /// The owner's own assumption, proved where it matters most: a
    /// self-repair task reads a file, loses a race on it, and is REFUSED --
    /// and recovers by reading it again and writing (theseus-w2cs sub-item 2;
    /// `docs/design/stale-edit.md`). A read-record refusal is an ordinary
    /// tool failure, not an approval, so it never reaches the fail-open step
    /// (`own_tree::failing_open` takes a `policy::Decision`, which is settled
    /// before the tool runs): nothing waits on the owner here, and nothing
    /// needs to fail open. That is why `noted-and-checked-when-exists` is
    /// safe for self sessions where a REQUIRED prior read would not have been.
    #[tokio::test]
    async fn a_self_task_that_lost_a_race_is_told_and_recovers_by_reading_again() {
        let r = held(|_| {});
        let (sid, tree) = task(&r, "sails");
        let file = tree.join("a.txt");
        std::fs::write(&file, "one\ntwo\nthree\n").unwrap();
        r.turn(&sid, "fs_read", json!({"path": file})).await;
        // Something outside this session writes the file: the race.
        std::fs::write(&file, "one\ntwo\nthree\nfour\n").unwrap();
        let edit = json!({"path": file, "old_string": "two", "new_string": "TWO"});
        let said = r.turn(&sid, "fs_edit", edit.clone()).await;
        assert!(said.contains("changed since you read it"), "{said}");
        assert!(said.contains("Read the file again, then write."), "{said}");
        assert!(!asked(&r, &sid), "a stale write asked the owner nothing");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "one\ntwo\nthree\nfour\n",
            "nothing was written"
        );
        // The recovery the refusal names is enough, with no owner in the loop.
        r.turn(&sid, "fs_read", json!({"path": file})).await;
        let said = r.turn(&sid, "fs_edit", edit).await;
        assert!(said.contains("Replaced 1 occurrence"), "{said}");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "one\nTWO\nthree\nfour\n"
        );
    }

    /// The floor is what is still closed to a self session, by name and
    /// through a link: refused, never carded, since issue 116 (it asked the
    /// owner until then). Planted reverts: each refusal below. The rest of the
    /// state dir, and another task's tree, no longer ask: the approve list
    /// that held them is retired (theseus-c4i8m), and a self session fails
    /// open past the posture, so those runs are a notice. That half is
    /// asserted here too, so the widening is read and not discovered.
    #[tokio::test]
    async fn only_the_floor_is_closed_to_it() {
        let r = held(|_| {});
        let state = r.f.place.state.canonicalize().unwrap();
        let (_, other) = task(&r, "tides");
        std::fs::write(other.join("theirs.txt"), "not yours\n").unwrap();
        std::fs::write(state.join("notes.txt"), "the state dir\n").unwrap();
        std::fs::create_dir_all(state.join("store")).unwrap();
        std::fs::write(state.join("store/db"), "the store\n").unwrap();
        for (i, (what, target)) in [
            ("a link out to the store", state.join("store/db")),
            ("the store", state.join("store/db")),
        ]
        .into_iter()
        .enumerate()
        {
            let (sid, tree) = task(&r, &format!("sails{i}"));
            let path = if what.starts_with("a link") {
                std::os::unix::fs::symlink(&target, tree.join("link")).unwrap();
                tree.join("link")
            } else {
                target
            };
            let said = r.turn(&sid, "fs_read", json!({"path": path})).await;
            assert!(!asked(&r, &sid), "{what} made a card (issue 116)");
            assert!(said.contains(own_state::LEAD), "{what}: {said}");
            assert!(
                said.contains("`self.evidence`") && !said.contains("the store\n"),
                "{what}: names the tool to use, and shows nothing: {said}"
            );
        }
        // A write to the state dir's other files, and one in another task's
        // tree, run with a notice now, where each used to ask.
        for (i, (what, path)) in [
            ("the rest of the state dir", state.join("planted.txt")),
            ("another task's tree", other.join("planted.txt")),
        ]
        .into_iter()
        .enumerate()
        {
            let (sid, _) = task(&r, &format!("sails-w{i}"));
            r.turn(&sid, "fs_write", json!({"path": path, "content": "x"}))
                .await;
            assert!(!asked(&r, &sid), "a write to {what} asked");
            assert!(path.exists(), "a write to {what} did not run");
        }
    }

    /// Self-improvement fails open (theseus-cudar): a self session's read the
    /// posture holds (the rest of the state dir: a report, a gate) runs with
    /// a notice and no card, where the floor (the store) is refused (issue
    /// 116; it asked until then) and a session of another principal asks for
    /// the same read. The arm that
    /// read a key on the approve list is gone with the list (theseus-c4i8m).
    /// Planted reverts: each `asked` below.
    #[tokio::test]
    async fn a_self_sessions_soft_hold_runs_with_a_notice_and_no_card() {
        let r = held(|_| {});
        let state = r.f.place.state.canonicalize().unwrap();
        std::fs::create_dir_all(state.join("self/reports")).unwrap();
        std::fs::write(state.join("self/reports/earlier.md"), "the 05:12 run\n").unwrap();
        std::fs::create_dir_all(state.join("store")).unwrap();
        std::fs::write(state.join("store/db"), "the store\n").unwrap();
        let sid = task_record(&r, "sails");
        let said = r
            .turn(
                &sid,
                "fs_read",
                json!({"path": state.join("self/reports/earlier.md")}),
            )
            .await;
        assert!(!asked(&r, &sid), "a report waited for the owner");
        assert!(said.contains("the 05:12 run"), "{said}");
        let notified: Vec<Value> = r
            .core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(100_000)
            .unwrap()
            .into_iter()
            .filter(|(_, row)| row.kind == "tool.notified")
            .map(|(_, row)| row.data)
            .collect();
        assert!(
            notified
                .iter()
                .any(|n| n["session_id"] == sid.as_str() && n.to_string().contains("fails open")),
            "{notified:?}"
        );
        for (what, path) in [("the store", state.join("store/db"))] {
            let (sid, _) = task(&r, &format!("tides-{}", what.replace(' ', "-")));
            let said = r.turn(&sid, "fs_read", json!({"path": path})).await;
            assert!(
                !asked(&r, &sid) && said.contains(own_state::LEAD),
                "{what} is refused, not carded (issue 116): {said}"
            );
        }
        let op = r.session("operator");
        r.turn(
            &op,
            "fs_read",
            json!({"path": state.join("self/reports/earlier.md")}),
        )
        .await;
        assert!(asked(&r, &op), "an operator's read of the same report");
    }

    /// Reads reach the trees root and every tree under it (theseus-qh2tt):
    /// a self session's `fs.grep` and `fs.list` of the root and its `git.log`
    /// in its own tree run without asking; what a link inside a tree points
    /// at is judged where it lands, and a session that is not self asks.
    #[tokio::test]
    async fn a_self_session_reads_the_trees_root_without_asking() {
        let r = held(|_| {});
        let sid = task_record(&r, "sails");
        let mine =
            crate::rsi::tree::open(&r.f.place, "sails", theseus_protocol::now_unix_ms()).unwrap();
        let (_, other) = task(&r, "tides");
        std::fs::write(other.join("theirs.txt"), "a needle here\n").unwrap();
        let state = r.f.place.state.canonicalize().unwrap();
        std::fs::create_dir_all(state.join("store")).unwrap();
        std::fs::write(state.join("store/db"), "the store\n").unwrap();
        std::os::unix::fs::symlink(state.join("store/db"), mine.dir.join("link")).unwrap();
        let root = state.join("self/trees");
        let found = r
            .turn(&sid, "fs_grep", json!({"pattern": "needle", "path": root}))
            .await;
        assert!(!asked(&r, &sid), "fs.grep of the trees root");
        assert!(found.contains("theirs.txt"), "{found}");
        let listed = r.turn(&sid, "fs_list", json!({"path": root})).await;
        assert!(!asked(&r, &sid), "fs.list of the trees root");
        assert!(
            listed.contains("tides") && listed.contains("sails"),
            "{listed}"
        );
        r.turn(&sid, "git_log", json!({"path": mine.dir})).await;
        assert!(!asked(&r, &sid), "git.log in its own tree");
        // Judged where it lands: the store is the floor's, which a self
        // session is refused and never carded for (issue 116).
        let said = r
            .turn(&sid, "fs_read", json!({"path": mine.dir.join("link")}))
            .await;
        assert!(
            !asked(&r, &sid) && said.contains(own_state::LEAD),
            "a link to the store: {said}"
        );
        // A session of any other principal gets nothing new.
        let op = r.session("operator");
        r.turn(&op, "fs_grep", json!({"pattern": "needle", "path": root}))
            .await;
        assert!(asked(&r, &op), "an operator's grep of the trees root");
    }

    /// A session of another principal asks in the tree, as it asks anywhere
    /// the posture holds: failing open is the self principal's and no one
    /// else's. A self session with no task of its own used to ask for a write
    /// there, because the approve list held the state dir and `fails_open`
    /// weighed it; with the list retired (theseus-c4i8m) nothing holds the
    /// tree, so it writes with a notice, which the second arm pins.
    #[tokio::test]
    async fn a_session_that_is_not_self_asks_in_the_tree_too() {
        let r = held(|_| {});
        let (_, tree) = task(&r, "sails");
        std::fs::write(tree.join("a.txt"), "trimmed\n").unwrap();
        let sid = r.session("operator");
        r.turn(&sid, "fs_read", json!({"path": tree.join("a.txt")}))
            .await;
        assert!(asked(&r, &sid), "an operator's read of the tree");
        let sid = r.session("self");
        let path = tree.join("b.txt");
        r.turn(&sid, "fs_write", json!({"path": path, "content": "x"}))
            .await;
        assert!(!asked(&r, &sid), "a self session of no task asked");
        assert!(path.exists(), "and it ran");
    }

    /// A command in the tree runs with a notice now. Until 1.0.4 the approve
    /// list's hold on the state dir reached a run's working directory, so
    /// `fails_open` refused a command there and it asked ("its code runs in L1
    /// or nowhere"); the owner retired the list (2026-11-03, theseus-c4i8m), so
    /// nothing but the floor reaches a run's cwd and a self session's command
    /// fails open like its reads. (It also read the sealed sets, refused, until
    /// they went: issue 124.)
    #[tokio::test]
    async fn a_command_in_the_tree_runs_with_a_notice() {
        let r = held(|_| {});
        let (sid, tree) = task(&r, "sails");
        let input = json!({"argv": ["ls"], "cwd": tree});
        r.turn(&sid, "proc_run", input).await;
        assert!(!asked(&r, &sid), "proc.run in the tree asked");
    }
}

/// A self task's tree is another checkout of what a language server serves (issue 143): through the whole core, a
/// question about code that is the same in both is answered from the served checkout, an edit there asks nobody and
/// says once that no error reports come, and nothing of the tree reaches the server.
mod own_tree_edits {
    use super::*;
    use crate::tests_lsp::InProcess;
    use theseus_protocol::tasks::{TaskOrigin, TaskRecord, TaskState};

    const LIB: &str = "fn wind\n    { 1 }\nend\nfn sail\n    wind\nend\n";

    /// A rig whose one server serves a checkout beside the state directory and has the self trees as mirrors.
    /// `proc.run` waits, so a call that ran a program would ask.
    fn served() -> (Rig, Arc<InProcess>) {
        let r = rig_with(SelfMode::Act, None, |cfg| {
            cfg.policy.tools.insert("proc.run".into(), Posture::Approve);
            let state = cfg.server.state_dir.clone();
            cfg.lsp = toml::from_str(&format!(
                "enabled = true\n[servers.rust]\nextensions = [\"rs\"]\nconnect = \"{state}/run/rust.sock\"\n\
                 root = \"{state}/served\"\nmirrors = [\"{state}/self/trees/*\"]\n"
            ))
            .unwrap();
        });
        let src = r.f.place.state.join("served/src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("lib.rs"), LIB).unwrap();
        let spawner = Arc::new(InProcess::default());
        r.core.tools.lsp.as_ref().unwrap().set_dial(spawner.clone());
        (r, spawner)
    }

    /// A self session, its task, and the task's tree: the served crate's source file, and one of its own.
    fn task(r: &Rig, id: &str) -> (String, PathBuf, PathBuf) {
        let sid = r.session("self");
        let t = TaskRecord {
            id: id.into(),
            version: 1,
            title: id.into(),
            state: TaskState::InProgress,
            session: Some(sid.clone()),
            origin: TaskOrigin {
                session: "self:backlog".into(),
                principal: "self".into(),
                ..Default::default()
            },
            ..TaskRecord::default()
        };
        r.core
            .store
            .append(&[crate::task_graph::record(&t).unwrap()])
            .unwrap();
        let tree = r.f.place.state.join("self").join("trees").join(id);
        std::fs::create_dir_all(tree.join("src")).unwrap();
        std::fs::write(tree.join("Cargo.toml"), "[package]\nname = \"sails\"\n").unwrap();
        std::fs::write(tree.join("src/lib.rs"), LIB).unwrap();
        std::fs::write(tree.join("src/new.rs"), "fn tack\nend\n").unwrap();
        let tree = tree.canonicalize().unwrap();
        (sid, tree.join("src/lib.rs"), tree)
    }

    fn edit(file: &Path) -> Value {
        json!({"path": file, "old_string": "{ 1 }", "new_string": "{ 2 }"})
    }

    fn asked(r: &Rig, sid: &str) -> Option<String> {
        r.core
            .pending_confirms(sid)
            .unwrap()
            .first()
            .map(|c| c.reason.clone())
    }

    fn changed(file: &Path) -> bool {
        std::fs::read_to_string(file).unwrap().contains("{ 2 }")
    }

    #[tokio::test]
    async fn a_self_tasks_edit_in_its_own_tree_does_not_ask() {
        let (r, spawner) = served();
        let (sid, file, _) = task(&r, "sails");
        r.turn(&sid, "fs_edit", edit(&file)).await;
        assert_eq!(asked(&r, &sid), None, "an edit in its own tree");
        assert!(changed(&file), "the edit ran");
        assert_eq!(spawner.count(), 0, "and reached no server");
        let (text, meta) = crate::tests_lsp_edits::result_of(&r.core, &sid, "c1");
        assert_eq!(meta["lsp"]["no_reports"], 1, "{meta}");
        assert!(
            text.contains("[no error reports for this file: ")
                && text.contains("is not the same file as in"),
            "{text}"
        );
    }

    /// The tree's file is the served one until the task edits it: then its symbols are not the server's to give, and a
    /// file only the tree has never was.
    #[tokio::test]
    async fn a_self_tasks_code_read_is_the_served_checkouts_while_the_file_is_the_same() {
        let (r, spawner) = served();
        let (sid, file, tree) = task(&r, "sails");
        let read = |f: &Path| json!({"path": f, "symbol": "wind"});
        let said = r.turn(&sid, "code_read", read(&file)).await;
        assert_eq!(asked(&r, &sid), None, "{said}");
        assert!(
            said.contains(&format!("{}: function wind, lines 1-3", file.display())),
            "{said}"
        );
        assert!(said.contains("[from rust on "), "{said}");
        assert_eq!(spawner.count(), 1);
        r.turn(&sid, "fs_edit", edit(&file)).await;
        for f in [&file, &tree.join("src/new.rs")] {
            let said = r.turn(&sid, "code_read", read(f)).await;
            assert!(
                said.contains("is not the same file as in") && said.contains("use fs_read"),
                "{said}"
            );
        }
        let live = r.core.tools.lsp.as_ref().unwrap().up().pop().unwrap();
        let seen = live.client.request("fake/seen", Value::Null).await.unwrap();
        assert!(!seen.to_string().contains("trees"), "{seen}");
    }
}

mod cut_by_stop;
// Declared test-only here as well: it moves the process clock (theseus-protocol's `only_test_code_moves_the_clock`).
#[cfg(test)]
mod deadline;
mod formatted;
mod gate_precheck;
mod infra;

/// The stop check of a self build's wait reads the kill switch...
#[tokio::test]
async fn the_waits_stop_check_reads_the_halt() {
    let r = rig(SelfMode::Act, None);
    let sid = r.session("self");
    let rec: SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
    let check = super::pr::stop_of(&r.core, &rec.execution_id.unwrap());
    let none = || check.check();
    assert_eq!(none(), None);
    let p = SelfHaltParams {
        why: Some("the wind turned".into()),
        ..Default::default()
    };
    r.core.self_halt(&p, &Answerer::from("the CLI")).unwrap();
    let why = none().expect("a halt stops the wait");
    assert!(why.contains("halted"), "{why}");
}

/// ...and a `/stop` of the call's execution, with no halt.
#[tokio::test]
async fn the_waits_stop_check_reads_the_executions_stop() {
    let r = rig(SelfMode::Act, None);
    let sid = r.session("self");
    let other = r.session("self");
    let rec: SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
    let exec = rec.execution_id.unwrap();
    let orec: SessionRecord = r.core.store.get_session(&other).unwrap().unwrap();
    let check = super::pr::stop_of(&r.core, &exec);
    assert_eq!(check.check(), None);
    // A stop leaves its mark on an execution whose turn is running, as the
    // wait's is.
    let _turns = (
        r.core.kernel.admit_input(&exec).unwrap(),
        r.core
            .kernel
            .admit_input(&orec.execution_id.clone().unwrap())
            .unwrap(),
    );
    r.core
        .stop_execution(&orec.execution_id.unwrap(), "the CLI")
        .await
        .unwrap();
    assert_eq!(
        check.check(),
        None,
        "another session's stop is not this one's"
    );
    r.core.stop_execution(&exec, "the CLI").await.unwrap();
    let why = check
        .check()
        .expect("a stop of the execution stops the wait");
    assert!(why.contains("the CLI"), "{why}");
}

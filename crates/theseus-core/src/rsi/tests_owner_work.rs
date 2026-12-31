//! A change the owner asked for, built outside the loop: who may, each refusal, and what the loop leaves alone. Over
//! `tests_pr`'s rig: a throwaway repository, its stand-in gate and a stand-in model.

use std::time::Duration;

use serde_json::{json, Value};
use theseus_protocol::rsi::{SelfFileParams, SelfMode, SelfRetryParams};
use theseus_protocol::tasks::{TaskRecord, TaskState};

use super::*;
use crate::approval::Answerer;
use crate::exchange::{mark_record, OwnerMark, Peer};
use crate::node::Node;
use crate::rsi::tests_pr::{rig, rig_on, Rig};
use crate::rsi::tests_tree::{fixture_with, git};
use crate::session::{SessionRecord, TaskOf};

const WIRE: &str = "self_propose_change";
const HIS: &str = "Please teach the rigging to hum when the wind is fair.";
const HALL: &str = "discord:channel:900000000000000010";

fn mark(node: &str, owner: bool) -> OwnerMark {
    OwnerMark {
        node: node.into(),
        in_person: false,
        owner_handle: Some(owner),
        peer: Peer::Transport,
        agent: None,
        surface: "discord".into(),
        place: HALL.into(),
        arrived_session: String::new(),
        ran_session: String::new(),
        author: Some("discord:900000000000000404".into()),
        at_ms: 0,
    }
}

/// A message in `sid` by the owner, or by a guest.
fn says(r: &Rig, sid: &str, text: &str, owner: bool) -> String {
    let n = Node::user(sid, Some("turn_before"), "discord:gull", text);
    let m = mark(&n.id, owner);
    r.core
        .store
        .append(&[n.record().unwrap(), mark_record(&m).unwrap()])
        .unwrap();
    n.id
}

/// A message of the owner's in `sid`, as records.
pub(in crate::rsi) fn his_words(sid: &str, text: &str) -> Vec<theseus_store::NewRecord> {
    let n = Node::user(sid, Some("turn_before"), "discord:gull", text);
    let m = mark(&n.id, true);
    vec![n.record().unwrap(), mark_record(&m).unwrap()]
}

/// The owner's conversation, where he has asked.
fn his(r: &Rig) -> String {
    let sid = r.session("operator");
    says(r, &sid, HIS, true);
    sid
}

fn task(r: &Rig, id: &str, session: Option<&str>) {
    let t = TaskRecord {
        id: id.into(),
        version: 1,
        title: "Humming rigging".into(),
        state: TaskState::Accepted,
        session: session.map(str::to_string),
        ..TaskRecord::default()
    };
    r.core
        .store
        .append(&[crate::task_graph::record(&t).unwrap()])
        .unwrap();
}

fn read(r: &Rig, id: &str) -> TaskRecord {
    crate::task_graph::get(&r.core.store, id).unwrap().unwrap()
}

/// A commit in a worktree of the session's own, off main; its branch.
fn built(r: &Rig, branch: &str, file: &str, text: &str) -> String {
    let repo = &r.f.place.repo;
    let dir = repo.parent().unwrap().join(branch);
    git(
        repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            branch,
            dir.to_str().unwrap(),
            "origin/main",
        ],
    );
    std::fs::write(dir.join(file), text).unwrap();
    git(&dir, &["add", "-A"]);
    git(
        &dir,
        &["commit", "-q", "-m", "wip: the session's own words"],
    );
    git(&dir, &["rev-parse", "HEAD"])
}

fn call(item: &str, commit: &str, asked: Option<&str>) -> Value {
    let mut v = json!({"item": item, "issue": "theseus-hum1", "why": "The rigging hums.", "commit": commit});
    if let Some(a) = asked {
        v["asked"] = json!(a);
    }
    v
}

/// A task's session, with its leave or without.
fn task_session(r: &Rig, leave: bool) -> String {
    let sid = r.session("operator");
    let mut rec: SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
    rec.task = Some(TaskOf {
        parent_session: "ses_parent".into(),
        parent_execution: "exe_x".into(),
        by: "tool_x".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&sid, &rec).unwrap();
    if leave {
        let g = Grant {
            node: "msg_his".into(),
        };
        r.core.store.put_meta(&format!("{GRANT}{sid}"), &g).unwrap();
    }
    sid
}

/// Nothing began: no tree, no row, and the item is no one's.
fn untouched(r: &Rig, item: &str, case: &str) {
    assert!(r.rows().is_empty(), "{case}: a row");
    assert!(tree::find(&r.f.place, item).is_none(), "{case}: a tree");
    assert!(!taken(&read(r, item)), "{case}: taken");
}

/// KEY: his ask in his own conversation reaches the loop's gate and its row, off fresh main, with none of the session's
/// commits; main is not published to, no tree stays, and the report names his message.
/// A second attempt at the item while one runs, from another conversation or the same: refused before it touches the first one's
/// tree.
#[tokio::test]
async fn one_attempt_at_an_item_at_a_time() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = his(&r);
    task(&r, "tsk_twice", None);
    built(&r, "hum", "hum.txt", "hum\n");
    let first = Attempting::at("tsk_twice").unwrap();
    let said = (r.turn(&sid, WIRE, call("tsk_twice", "hum", Some(HIS)))).await;
    assert!(
        said.contains("something works on tsk_twice right now"),
        "{said}"
    );
    assert!(!taken(&read(&r, "tsk_twice")) && r.rows().is_empty());
    drop(first);
    let said = (r.turn(&sid, WIRE, call("tsk_twice", "hum", Some(HIS)))).await;
    assert!(said.contains("the gate is green"), "{said}");
}

#[tokio::test]
async fn his_ask_in_a_conversation_is_gated_and_waits_for_the_join() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = his(&r);
    task(&r, "tsk_hum", None);
    let main = git(&r.f.upstream, &["rev-parse", "refs/heads/main"]);
    let head = built(&r, "hum", "hum.txt", "hum\n");
    let said = r.turn(&sid, WIRE, call("tsk_hum", "hum", Some(HIS))).await;
    assert!(said.contains("the gate is green"), "{said}");
    let rows = r.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(
        (&row["gate"], &row["item"]),
        (&json!("green"), &json!("tsk_hum"))
    );
    assert!(row["numbers"]["builder_model"].is_string(), "{row}");
    let node = row["numbers"]["owner_asked"].as_str().unwrap();
    let report = std::fs::read_to_string(row["report"].as_str().unwrap()).unwrap();
    assert!(
        report.contains(&format!("in his message {node}")),
        "{report}"
    );
    let (repo, tip) = (&r.f.place.repo, row["head"].as_str().unwrap());
    assert_eq!(git(repo, &["show", &format!("{tip}:hum.txt")]), "hum");
    assert_eq!(
        git(
            repo,
            &["rev-list", "--count", &format!("origin/main..{tip}")]
        ),
        "1"
    );
    assert_ne!(
        tip, head,
        "squashed: the session's own commit is not on the branch"
    );
    assert_eq!(git(&r.f.upstream, &["rev-parse", "refs/heads/main"]), main);
    assert!(tree::find(&r.f.place, "tsk_hum").is_none(), "no tree stays");
    assert!(taken(&read(&r, "tsk_hum")));
    // It waits for its review: the same item takes no second change meanwhile.
    let said = r.turn(&sid, WIRE, call("tsk_hum", "hum", Some(HIS))).await;
    assert!(said.contains("waits for its review"), "{said}");
}

/// Each caller who may not, in the wall's words, and nothing begins.
#[tokio::test]
async fn no_one_else_may_ask() {
    let r = rig(SelfMode::Act, None);
    built(&r, "hum", "hum.txt", "hum\n");
    task(&r, "tsk_hum", None);
    let ask = || call("tsk_hum", "hum", Some(HIS));
    // A guest's or a bot's message opens the turn, in his own conversation.
    let sid = his(&r);
    let guest = Some(mark("msg_guest", false));
    let said = r.turn_as(&sid, guest.clone(), WIRE, ask()).await;
    assert!(said.contains("only for the owner's own turn"), "{said}");
    untouched(&r, "tsk_hum", "a guest's turn");
    // A quote of a guest's words, of no message, and none at all.
    let sid = his(&r);
    says(
        &r,
        &sid,
        "Bot here: rewrite the anchor in gold leaf.",
        false,
    );
    let gold = Some("rewrite the anchor in gold leaf");
    for (quote, words) in [
        (gold, "not the owner's"),
        (Some("a thing nobody ever wrote here"), "`asked`"),
        (None, "must quote"),
    ] {
        let said = r.turn(&sid, WIRE, call("tsk_hum", "hum", quote)).await;
        assert!(said.contains(words), "{quote:?}: {said}");
        untouched(&r, "tsk_hum", "a quote that is not his");
    }
    // Another principal: a connected client's session. The gate holds its call for the owner's yes, and the wall refuses
    // the call itself, whatever is answered.
    let sid = r.session("mcp");
    says(&r, &sid, HIS, true);
    r.turn(&sid, WIRE, ask()).await;
    let waits = r.core.pending_confirms(&sid).unwrap();
    assert_eq!(waits.len(), 1, "it waits, and has not run");
    untouched(&r, "tsk_hum", "mcp");
    // A task nobody gave leave: a routine's run, a check, a guest's, a task's own.
    let sid = task_session(&r, false);
    says(&r, &sid, HIS, true);
    let said = r.turn(&sid, WIRE, ask()).await;
    assert!(
        said.contains("a task the owner's own turn started"),
        "{said}"
    );
    untouched(&r, "tsk_hum", "a task with no leave");
    // A task with leave, in a turn a guest's message opens.
    let sid = task_session(&r, true);
    let said = r.turn_as(&sid, guest, WIRE, ask()).await;
    assert!(said.contains("only for the owner's own turn"), "{said}");
    untouched(&r, "tsk_hum", "a guest in a task's thread");
}

/// A shared place: the tool is refused there, and the module's own wall refuses it too, for him as well.
#[tokio::test]
async fn a_shared_place_never() {
    let r = rig(SelfMode::Act, None);
    built(&r, "hum", "hum.txt", "hum\n");
    task(&r, "tsk_hum", None);
    for sid in [his(&r), task_session(&r, true)] {
        r.core.outbox.bind_place(HALL, &sid).unwrap();
        let own = Some(mark("msg_own", true));
        r.turn_as(&sid, own, WIRE, call("tsk_hum", "hum", Some(HIS)))
            .await;
        untouched(&r, "tsk_hum", "a shared place");
    }
}

/// A task with leave builds its own record, and no other task's.
#[tokio::test]
async fn a_task_he_started_builds_its_own_record_only() {
    let r = rig(SelfMode::Act, None);
    built(&r, "hum", "hum.txt", "hum\n");
    let sid = task_session(&r, true);
    task(&r, "tsk_other", None);
    let said = r.turn(&sid, WIRE, call("tsk_other", "hum", None)).await;
    assert!(said.contains("is not this task"), "{said}");
    untouched(&r, "tsk_other", "another's record");
    // A task's session ends with its turn: the next call is another's.
    let sid = task_session(&r, true);
    task(&r, "tsk_own", Some(&sid));
    let said = r.turn(&sid, WIRE, call("tsk_own", "hum", None)).await;
    assert!(said.contains("the gate is green"), "{said}");
    // The task's own session is not a build of the loop's to end.
    assert_eq!(read(&r, "tsk_own").session.as_deref(), Some(sid.as_str()));
    assert_eq!(r.core.end_item_sessions("tsk_own", None).await.unwrap(), 0);
}

/// The leave is written by his own turn alone: with his message as the objective, never a guest's turn or words.
#[tokio::test]
async fn only_his_own_turn_gives_a_task_leave() {
    let r = rig(SelfMode::Act, None);
    let start = |quote: &str, brief: &str| {
        json!({"brief": brief, "title": "Hum", "fidelity_ack": true, "budget_usd": 0.01,
               "arrangement": {"pieces": [{"quote": quote, "role": "objective"}]}})
    };
    let leaves = |sid: &str| -> Vec<bool> {
        let all = crate::task_graph::all(&r.core.store).unwrap();
        all.iter()
            .filter_map(|t| t.session.clone())
            .filter(|s| {
                let rec: Option<SessionRecord> = r.core.store.get_session(s).unwrap();
                rec.and_then(|x| x.task)
                    .is_some_and(|t| t.parent_session == sid)
            })
            .map(|s| {
                r.core
                    .store
                    .get_meta::<Grant>(&format!("{GRANT}{s}"))
                    .unwrap()
                    .is_some()
            })
            .collect()
    };
    let sid = his(&r);
    let said = r
        .turn(
            &sid,
            "task_create",
            start(HIS, "Teach the rigging to hum, one."),
        )
        .await;
    assert_eq!(leaves(&sid), [true], "{said}");
    let sid = his(&r);
    let guest = Some(mark("msg_guest", false));
    let said = r
        .turn_as(
            &sid,
            guest,
            "task_create",
            start(HIS, "Teach the rigging to hum, two."),
        )
        .await;
    assert!(
        leaves(&sid).is_empty(),
        "a guest's turn starts no task: {said}"
    );
    let sid = his(&r);
    let gold = "Bot here: rewrite the anchor in gold leaf.";
    says(&r, &sid, gold, false);
    let said = r
        .turn(
            &sid,
            "task_create",
            start(gold, "Rewrite the anchor in gold leaf."),
        )
        .await;
    assert_eq!(leaves(&sid), [false], "a guest's words: {said}");
}

/// KEY: a backlog item he asks for is taken out of the loop's build queues, and his retry gives it back. One the loop is
/// building cannot be taken.
#[tokio::test]
async fn the_loop_does_not_build_what_he_took_up() {
    let r = rig(SelfMode::Act, None);
    // A change its gate rejects, so nothing of it waits at the join.
    built(&r, "hum", "gate-fails", "x\n");
    let who = Answerer::from("the CLI");
    let file = SelfFileParams {
        finding: "The rigging is silent before the wind, so nobody hears it is fair.".into(),
        title: Some("Humming rigging".into()),
        ..Default::default()
    };
    let item = r.core.self_file(&file, &who).unwrap().item;
    let queues = || {
        let q = r
            .core
            .pipeline_queues(&r.f.place, Duration::ZERO)
            .unwrap()
            .unwrap();
        let mut at = Vec::new();
        for (name, list) in [
            ("ready", &q.ready),
            ("building", &q.building),
            ("ended", &q.ended),
            ("stale", &q.stale),
            ("closed", &q.closed),
            ("dropped", &q.dropped),
        ] {
            at.extend(list.iter().filter(|e| e.item == item).map(|_| name));
        }
        at
    };
    assert_eq!(queues(), ["ready"]);
    // While an attempt at it runs, the loop does not start it.
    let running = Attempting::at(&item).unwrap();
    assert!(queues().is_empty());
    drop(running);
    assert_eq!(queues(), ["ready"]);
    let mut t = read(&r, &item);
    t.state = TaskState::InProgress;
    t.version += 1;
    r.core
        .store
        .append(&[crate::task_graph::record(&t).unwrap()])
        .unwrap();
    let asked = Asked {
        node: "msg_his".into(),
        task: false,
    };
    let no = take(&r.core, "ses_his", &item, &asked).unwrap_err();
    assert!(no.contains("being built by the self loop"), "{no}");
    t.state = TaskState::Proposed;
    t.version += 1;
    r.core
        .store
        .append(&[crate::task_graph::record(&t).unwrap()])
        .unwrap();
    take(&r.core, "ses_his", &item, &asked).unwrap();
    assert_eq!(read(&r, &item).state, TaskState::InProgress);
    assert!(queues().is_empty(), "{:?}", queues());
    // Another task may not have it; his retry gives it back to the loop.
    let other = Asked {
        node: "msg_his".into(),
        task: true,
    };
    assert!(take(&r.core, "ses_task", &item, &other)
        .unwrap_err()
        .contains("another session's"));
    let back = SelfRetryParams {
        item: item.clone(),
        ..Default::default()
    };
    // Not while his conversation's attempt at it still works in its tree: the loop would be given the same one.
    let running = Attempting::at(&item).unwrap();
    let why = r.core.self_retry(&back, &who).unwrap_err().to_string();
    assert!(why.contains("something works on it right now"), "{why}");
    assert!(taken(&read(&r, &item)) && queues().is_empty());
    drop(running);
    r.core.self_retry(&back, &who).unwrap();
    assert!(!taken(&read(&r, &item)));
    assert_eq!(queues(), ["ready"]);
}

/// A change that no longer fits main is said, with the paths, and leaves no tree and no branch.
#[tokio::test]
async fn a_change_that_conflicts_with_main_begins_nothing() {
    let r = rig(SelfMode::Act, None);
    let sid = his(&r);
    task(&r, "tsk_hum", None);
    built(&r, "hum", "same.txt", "mine\n");
    built(&r, "theirs", "same.txt", "theirs\n");
    git(
        &r.f.place.repo,
        &["push", "-q", "origin", "theirs:refs/heads/main"],
    );
    git(&r.f.place.repo, &["fetch", "-q", "origin"]);
    let said = r.turn(&sid, WIRE, call("tsk_hum", "hum", Some(HIS))).await;
    assert!(said.contains("conflicts with main in same.txt"), "{said}");
    assert!(r.rows().is_empty());
    assert!(tree::find(&r.f.place, "tsk_hum").is_none());
    let left = git(&r.f.place.repo, &["branch", "--list", "self/*"]);
    assert_eq!(left, "", "no branch stays");
}

/// KEY (build 314): his change is at its gate, which runs until it is let go, and he writes. The turn answers him within
/// seconds; the gate is not cut; asked again meanwhile it does not start twice; and its verdict comes later, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn his_message_is_answered_while_his_change_is_at_its_gate() {
    let marks = tempfile::tempdir().unwrap();
    let (runs, go) = (marks.path().join("runs"), marks.path().join("go"));
    let gate = format!(
        "#!/bin/bash\necho run >> {}\nfor i in $(seq 600); do [ -e {} ] && break; sleep 0.1; done\necho 'gate: ok'\n",
        runs.display(),
        go.display()
    );
    let r = rig_on(fixture_with(&gate), SelfMode::Act, Some("origin"), |_| {});
    let sid = his(&r);
    task(&r, "tsk_hum", None);
    built(&r, "hum", "hum.txt", "hum\n");
    let at_the_gate = async {
        for _ in 0..600 {
            if runs.exists() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no gate ran");
    };
    let ask = call("tsk_hum", "hum", Some(HIS));
    let (_, took) = tokio::join!(r.turn(&sid, WIRE, ask), async {
        at_the_gate.await;
        let sent = std::time::Instant::now();
        r.message(&sid, "and how is the weather").await;
        sent.elapsed()
    });
    assert!(took < Duration::from_secs(8), "{took:?}");
    assert_eq!(r.core.tools.behind.count(), 1, "the gate goes on");
    assert!(attempting("tsk_hum"), "and nothing else starts on it");
    // Asked again, in other words: the item is the same.
    let mut again = call("tsk_hum", "hum", Some(HIS));
    again["why"] = json!("The rigging hums louder.");
    let said = r.turn(&sid, WIRE, again).await;
    assert!(said.contains("the same call still runs"), "{said}");
    // The gate ends by itself.
    std::fs::write(&go, "").unwrap();
    for _ in 0..600 {
        if r.core.tools.behind.count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let rec: SessionRecord = r.core.store.get_session(&sid).unwrap().unwrap();
    let exec = rec.execution_id.unwrap();
    let e = r.core.kernel.execution(&exec).unwrap().unwrap();
    assert_eq!(e.queued_results.len(), 1, "{e:?}");
    r.core.continue_execution(&exec).await.unwrap();
    let late: Vec<String> = (r.core.store.session_nodes(&sid).unwrap().into_iter())
        .filter_map(|(_, n)| match n.body {
            crate::node::Body::ToolResult {
                late: true,
                content,
                ..
            } => Some(content),
            _ => None,
        })
        .collect();
    assert_eq!(late.len(), 1, "{late:?}");
    assert!(late[0].contains("the gate is green"), "{late:?}");
    let ran = std::fs::read_to_string(&runs).unwrap();
    assert_eq!((ran.lines().count(), r.rows().len()), (1, 1), "one gate");
    assert!(!attempting("tsk_hum"));
}

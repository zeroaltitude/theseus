//! `cause::owners`: whose doing a turn is, followed back through its record.

use serde_json::json;
use theseus_protocol::SessionKind;

use super::cause::{owners, record, Cause};
use super::{mark_record, OwnerMark};
use crate::node::{Body, Node, Origin, ResultStatus};
use crate::session::{SessionRecord, TaskOf};
use crate::store::Store;

/// Conversations written by hand, a node at a time.
struct Tale {
    store: Store,
    sid: String,
    _dir: tempfile::TempDir,
}

impl Tale {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store")).unwrap();
        let rec = SessionRecord::new(SessionKind::Conversation, None);
        store.put_session(&rec.session_id, &rec).unwrap();
        Tale {
            store,
            sid: rec.session_id,
            _dir: dir,
        }
    }

    /// A task of `parent`'s, opened by the call `by`, as the tale's conversation from here on.
    fn task(&mut self, by: &str) {
        let mut rec = SessionRecord::new(SessionKind::Task, None);
        rec.task = Some(TaskOf {
            parent_session: self.sid.clone(),
            parent_execution: "exe_none".into(),
            by: by.into(),
            target: None,
            arrangement: None,
            check: None,
            notify_done: false,
        });
        self.store.put_session(&rec.session_id, &rec).unwrap();
        self.sid = rec.session_id;
        let brief = Node::relayed(&self.sid, None, Origin::Agent, "session:ses_p", "do it");
        self.store.append(&[brief.record().unwrap()]).unwrap();
    }

    fn said(&self, turn: &str, his: bool) {
        let n = Node::user(&self.sid, Some(turn), "discord:x", "go");
        let author = if his { 1 } else { 404 };
        let m = OwnerMark {
            node: n.id.clone(),
            ..crate::config_change::tests_wall::mark_of(author, his)
        };
        self.store
            .append(&[n.record().unwrap(), mark_record(&m).unwrap()])
            .unwrap();
    }

    fn call(&self, turn: &str, id: &str) {
        let body = Body::ToolCall {
            tool_use_id: "c".into(),
            tool: "proc.run".into(),
            wire_name: "proc_run".into(),
            input: json!({}),
            assistant_node: String::new(),
            correlation_id: Some(id.into()),
            gate: None,
        };
        self.put(turn, body);
    }

    fn result(&self, turn: &str, id: &str) {
        let body = Body::ToolResult {
            tool_use_id: "c".into(),
            tool: "proc.run".into(),
            status: ResultStatus::Ok,
            is_error: false,
            content: "done".into(),
            correlation_id: Some(id.into()),
            bytes_total: 0,
            truncated: false,
            full_ref: None,
            duration_ms: None,
            late: true,
            meta: json!(null),
            image: None,
            external: None,
            payload: None,
            parts: vec![],
        };
        self.put(turn, body);
    }

    fn put(&self, turn: &str, body: Body) {
        let n = Node::tool_call(&self.sid, Some(turn), None, body);
        self.store.append(&[n.record().unwrap()]).unwrap();
    }

    /// The model's last words of a turn.
    fn ended(&self, turn: &str) {
        let body = json!({"kind": "assistant_message", "model": "m", "provider": "p",
            "blocks": [{"type": "text", "text": "Done."}]});
        let body: Body = serde_json::from_value(body).unwrap();
        let n = Node::assistant(&self.sid, turn, 0, body);
        self.store.append(&[n.record().unwrap()]).unwrap();
    }

    /// A message of the harness's, with what it says caused it.
    fn told(&self, turn: &str, author: &str, cause: Option<Cause>) {
        let n = Node::relayed(&self.sid, Some(turn), Origin::Harness, author, "news");
        let mut records = vec![n.record().unwrap()];
        records.extend(cause.map(|c| record(&n.id, &[c]).unwrap()));
        self.store.append(&records).unwrap();
    }

    fn his(&self, turn: &str) -> bool {
        owners(&self.store, &self.sid, turn)
    }
}

/// A guest's turn with a call, then the owner's with one, each ended.
fn two() -> Tale {
    let t = Tale::new();
    t.said("turn_guest", false);
    t.call("turn_guest", "act_01");
    t.ended("turn_guest");
    t.said("turn_his", true);
    t.call("turn_his", "act_02");
    t.result("turn_his", "act_02");
    t.ended("turn_his");
    t
}

/// A job's late result leads to the turn that started the job, and a turn with nothing of its own to the
/// one before it.
#[test]
fn a_jobs_end_and_a_turn_that_goes_on_are_the_doing_of_the_turn_behind_them() {
    let t = two();
    assert!(!Tale::new().his("turn_none"), "nothing before it");
    assert!(t.his("turn_his") && !t.his("turn_guest"));
    assert!(t.his("turn_retry"), "it goes on with his turn");
    t.result("turn_job", "act_01");
    assert!(!t.his("turn_job"), "the guest's job ended");
    t.ended("turn_job");
    assert!(!t.his("turn_retry2"), "and a turn that goes on with it");
    t.result("turn_job2", "act_02");
    assert!(t.his("turn_job2"), "his job ended");
    t.ended("turn_job2");
    t.result("turn_job3", "act_99");
    assert!(!t.his("turn_job3"), "a call no one can find");
    t.ended("turn_job3");
    // Both came: his message and a guest's job's end.
    t.said("turn_both", true);
    t.result("turn_both", "act_01");
    assert!(!t.his("turn_both"), "every cause, not one of them");
}

/// A wake or a report leads to the call or the turn that made it, and one that kept neither to no one.
#[test]
fn a_wake_and_a_report_are_the_doing_of_what_made_them() {
    let t = two();
    let call = |c: &str| Some(Cause::Call(c.into()));
    t.told("turn_guests", "wake:ab12", call("act_01"));
    assert!(!t.his("turn_guests"));
    t.ended("turn_guests");
    t.told("turn_own", "task:ab12", call("act_02"));
    assert!(t.his("turn_own"));
    t.ended("turn_own");
    t.told("turn_panel", "task:ab12", call("act_02r1w0p3"));
    assert!(t.his("turn_panel"), "a role of his panel");
    t.ended("turn_panel");
    t.told("turn_near", "task:ab12", call("act_02f"));
    assert!(!t.his("turn_near"), "another call's id that starts as his");
    t.ended("turn_near");
    let turn = Some(Cause::Turn("turn_his".into()));
    t.told("turn_promise", "wake:ab12", turn);
    assert!(t.his("turn_promise"), "a promise's wake, by its turn");
    t.ended("turn_promise");
    t.told("turn_old", "wake:ab12", None);
    assert!(!t.his("turn_old"), "an older build's wake");
    t.ended("turn_old");
    // The harness's own notes say nothing of whose it is.
    t.said("turn_noted", true);
    t.told("turn_noted", "harness:clock", None);
    assert!(t.his("turn_noted"));
}

/// A turn a guest's wake set off parks on a question about the budget. The turn that takes the answer goes
/// on with its work, whatever of the owner's came due meanwhile. Once it has ended, it is behind them.
#[test]
fn a_turn_left_unfinished_is_part_of_the_one_after_it() {
    for ended in [false, true] {
        let t = two();
        t.told(
            "turn_parked",
            "wake:ab12",
            Some(Cause::Call("act_01".into())),
        );
        if ended {
            t.ended("turn_parked");
        }
        t.result("turn_next", "act_02");
        assert_eq!(t.his("turn_next"), ended);
    }
}

/// A task's turn is the doing of the turn whose call opened it, not of whoever wrote last to its parent,
/// up through every parent.
#[test]
fn a_tasks_turn_is_the_doing_of_the_call_that_opened_it_through_its_parents() {
    for (by, his) in [("act_01", false), ("act_02", true), ("act_99", false)] {
        let mut t = two();
        t.task(by);
        assert_eq!(t.his("turn_task"), his, "{by}");
        t.call("turn_task", "act_03");
        t.task("act_03");
        assert_eq!(t.his("turn_child"), his, "{by}, a task's task");
    }
}

/// KEY: a task that no call opened is his request's work where his own yes did, or a turn of his asked for it, whoever thought of it;
/// where neither is kept it is nobody's. A report of it is as it is.
#[test]
fn a_task_opened_by_his_yes_is_his_doing() {
    for (kept, his) in [
        ("yes", true),
        ("turn_his", true),
        ("turn_guest", false),
        ("", false),
    ] {
        let mut t = two();
        let kept = match kept {
            "" => None,
            "yes" => Some(Cause::His),
            turn => Some(Cause::Sent(t.sid.clone(), turn.into())),
        };
        if let Some(c) = &kept {
            let made = record("act_yes", std::slice::from_ref(c)).unwrap();
            t.store.append(&[made]).unwrap();
        }
        t.told(
            "turn_report",
            "task:ab12",
            Some(Cause::Call("act_yes".into())),
        );
        assert_eq!(t.his("turn_report"), his, "{kept:?}: its report");
        t.task("act_yes");
        assert_eq!(t.his("turn_task"), his, "{kept:?}");
    }
}

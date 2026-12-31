//! The choice of a review as the model gives it with `self.propose_change`: what is taken, what is asked for first, and what
//! the ledger and the report keep. Through the whole core, over `tests_pr`'s rig.

use serde_json::{json, Value};
use theseus_protocol::rsi::SelfMode;
use theseus_protocol::tasks::{TaskRecord, TaskState};

use super::*;
use crate::rsi::tests_pr::{rig, rig_on, Rig};
use crate::rsi::tests_tree::{fixture, git};

const WIRE: &str = "self_propose_change";
const HIS: &str = "Please teach the rigging to hum when the wind is fair.";
const GUARD: &str = "print('keel: test: crates/sails/src/lib.rs:7: test-changed: the_jib_holds')\n\
                     print('keel: tests named: 1')\n";

/// The owner's conversation, his item in the graph, and a commit that changes it, in a worktree of its own.
fn his(r: &Rig) -> (String, String) {
    let sid = r.session("operator");
    r.core
        .store
        .append(&crate::rsi::owner_work::tests::his_words(&sid, HIS))
        .unwrap();
    record(r, "tsk_hum", "Humming rigging", None);
    let repo = &r.f.place.repo;
    let dir = repo.parent().unwrap().join("hum");
    let to = dir.to_str().unwrap();
    git(
        repo,
        &["worktree", "add", "-q", "-b", "hum", to, "origin/main"],
    );
    (sid, commit(&dir, "hum\n"))
}

fn commit(dir: &std::path::Path, text: &str) -> String {
    std::fs::write(dir.join("hum.txt"), text).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "wip: hum"]);
    git(dir, &["rev-parse", "HEAD"])
}

fn record(r: &Rig, id: &str, title: &str, session: Option<&str>) {
    let t = TaskRecord {
        id: id.into(),
        version: 1,
        title: title.into(),
        state: TaskState::Accepted,
        session: session.map(str::to_string),
        ..TaskRecord::default()
    };
    let rec = crate::task_graph::record(&t).unwrap();
    r.core.store.append(&[rec]).unwrap();
}

async fn call(r: &Rig, sid: &str, review: Value) -> String {
    let mut v = json!({"item": "tsk_hum", "issue": "theseus-hum1", "why": "The rigging hums.", "commit": "hum", "asked": HIS});
    if !review.is_null() {
        v["review"] = review;
    }
    r.turn(sid, WIRE, v).await
}

/// A fixture whose main has a guard that names one changed test.
fn guarded() -> crate::rsi::tests_tree::Fixture {
    let f = fixture();
    let other = f.upstream.parent().unwrap().join("guard");
    let (from, to) = (f.upstream.to_str().unwrap(), other.to_str().unwrap());
    git(f.upstream.parent().unwrap(), &["clone", "-q", from, to]);
    std::fs::write(other.join("scripts/keel-guard.py"), GUARD).unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "the guard"]);
    git(&other, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    git(&f.place.repo, &["fetch", "-q", "origin"]);
    f
}

/// What it chose is kept with the branch, of the very commit that waits for the join, and the report says it.
#[tokio::test]
async fn no_review_is_kept_with_the_branch_and_said_in_the_report() {
    let r = rig(SelfMode::Act, Some("origin"));
    let (sid, _) = his(&r);
    let said = call(
        &r,
        &sid,
        json!({"decision": "no review", "why": "One word,\n undone in a minute."}),
    )
    .await;
    assert!(said.contains("the gate is green"), "{said}");
    assert!(
        said.contains("No second model will read it, as you decided"),
        "{said}"
    );
    let row = r.rows().pop().unwrap();
    let c = &row["numbers"]["review"];
    assert_eq!(c["decision"], "no review", "{row}");
    assert_eq!(c["why"], "One word, undone in a minute.");
    assert_eq!(
        (&c["of"], &c["by"]),
        (&row["head"], &row["numbers"]["builder_model"])
    );
    let report = std::fs::read_to_string(row["report"].as_str().unwrap()).unwrap();
    assert!(report.contains("- Review: none asked for by "), "{report}");
}

#[tokio::test]
async fn nothing_said_keeps_no_choice_and_a_review_keeps_its_reason() {
    for (given, kept) in [
        (Value::Null, Value::Null),
        (
            json!({"decision": "review", "why": "New ground."}),
            json!("review"),
        ),
    ] {
        let r = rig(SelfMode::Act, Some("origin"));
        let (sid, _) = his(&r);
        let said = call(&r, &sid, given).await;
        assert!(said.contains("A second model reads it first."), "{said}");
        assert_eq!(r.rows()[0]["numbers"]["review"]["decision"], kept);
    }
}

/// A test the change touches is asked about before a gate is spent; its answer by the test's bare name is taken.
#[tokio::test]
async fn a_changed_test_wants_its_answer_before_the_gate() {
    let r = rig_on(guarded(), SelfMode::Act, Some("origin"), |_| {});
    let (sid, _) = his(&r);
    let said = call(
        &r,
        &sid,
        json!({"decision": "no review", "why": "One word."}),
    )
    .await;
    assert!(
        said.contains("`the_jib_holds` in crates/sails/src/lib.rs, changed"),
        "{said}"
    );
    assert!(r.rows().is_empty(), "no gate ran, so it is no attempt");
    let answers = json!([{"test": "the_jib_holds", "why": "the_boom_holds checks it now"}]);
    let said = call(
        &r,
        &sid,
        json!({"decision": "no review", "why": "One word.", "tests": answers}),
    )
    .await;
    assert!(said.contains("the gate is green"), "{said}");
    let kept = r.rows()[0]["numbers"]["review"]["tests"][0].clone();
    assert_eq!(
        kept["test"],
        "`the_jib_holds` in crates/sails/src/lib.rs, changed"
    );
    assert_eq!(kept["why"], "the_boom_holds checks it now");
}

/// A choice that cannot be taken begins nothing.
#[tokio::test]
async fn a_choice_that_is_not_one_begins_nothing() {
    let r = rig(SelfMode::Act, Some("origin"));
    let (sid, _) = his(&r);
    for (given, says) in [
        (
            json!({"decision": "no review", "why": " "}),
            "`review.why` is empty",
        ),
        (json!({"decision": "skip", "why": "x"}), "unknown variant"),
        (json!({"decision": "no review"}), "missing field `why`"),
        (
            json!({"decision": "review", "why": "x", "tests": [{"test": "a", "why": "b"}]}),
            "`review.earlier` go with",
        ),
    ] {
        let said = call(&r, &sid, given.clone()).await;
        assert!(said.contains(says), "{given}: {said}");
        assert!(r.rows().is_empty(), "{given}");
    }
}

/// An earlier review is a task there is, not this session's own, of a commit there is; and whether that is the commit handed
/// in is read, not taken on its word.
#[tokio::test]
async fn an_earlier_review_is_looked_up() {
    let r = rig(SelfMode::Act, Some("origin"));
    let (sid, read) = his(&r);
    record(&r, "tsk_look", "Read the humming", Some("ses_reader"));
    record(&r, "tsk_own", "Its own work", Some(&sid));
    let given = |task: &str, commit: &str| json!({"decision": "no review", "why": "Read already.", "earlier": {"task": task, "commit": commit}});
    for (task, commit, says) in [
        ("tsk_none", read.as_str(), "names no task"),
        ("tsk_own", &read, "this very session's"),
        ("tsk_look", "0123456789", "is no commit of"),
    ] {
        let said = call(&r, &sid, given(task, commit)).await;
        assert!(said.contains(says), "{task}: {said}");
        assert!(r.rows().is_empty(), "{task}");
    }
    let dir = r.f.place.repo.parent().unwrap().join("hum");
    let now = commit(&dir, "hum louder\n");
    let said = call(&r, &sid, given("tsk_look", &read)).await;
    assert!(said.contains("the gate is green"), "{said}");
    let c = Choice::of_row(&r.rows()[0]).unwrap();
    let e = c.earlier.clone().unwrap();
    assert_eq!(
        (e.title.as_str(), &e.commit, &e.handed),
        ("Read the humming", &read, &now)
    );
    assert!(
        c.words().contains("The commit handed in is another one"),
        "{}",
        c.words()
    );
}

/// The loop's own builder gives it with the call that finishes the change.
#[tokio::test]
async fn the_loops_builder_chooses_as_it_finishes() {
    let r = rig(SelfMode::Act, Some("origin"));
    let sid = r.session("self");
    let ask = json!({"item": "x1", "issue": "theseus-sail1", "why": "Trim the sails."});
    r.turn(&sid, WIRE, ask.clone()).await;
    let t = crate::rsi::tree::find(&r.f.place, "x1").expect("its tree is open");
    std::fs::write(t.dir.join("trim.txt"), "trim\n").unwrap();
    let mut done = ask;
    done["review"] = json!({"decision": "no review", "why": "A word."});
    let said = r.turn(&sid, WIRE, done).await;
    assert!(said.contains("No second model will read it"), "{said}");
    let row = r.rows().pop().unwrap();
    assert_eq!(row["numbers"]["review"]["of"], row["head"], "{row}");
}

/// What to weigh is told where the choice is made, and no more is asked of the call than before.
#[test]
fn the_tool_and_the_brief_say_what_to_weigh() {
    use theseus_tools::Tool as _;
    let s = crate::rsi::pr::ProposeChange.input_schema();
    let told = s["properties"]["review"]["description"].as_str().unwrap();
    let brief = crate::rsi::backlog::brief::rules(3);
    for text in [told, &brief] {
        assert!(text.contains(WEIGH), "{text}");
    }
    assert_eq!(s["required"], json!(["item", "issue", "why"]));
}

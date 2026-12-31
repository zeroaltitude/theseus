//! Reading what the vault holds for one run never waits for a card (the owner, 2026-12-30): whatever
//! began the turn, whatever it read, and whichever key it is. What stands in the card's place: the
//! owner's note, a row that is durable before the program has the value, and the wall, asked again
//! at the spawn itself. Who may: the owner's own private conversation, and the tasks it started.

use std::time::Duration;

use serde_json::{json, Value};

use super::tests_once::{
    counted, exits, held, notes, proc, rig_once, rig_once_with, run_call, script_run, Once, COUNTS,
    PRINTS, SCRIPT, VALUE, VAR,
};
use crate::config_change::tests::Rig;
use crate::config_change::tests_wall::{mark_of, trust, GUEST, TRUSTED};
use crate::config_change::tests_work_global as work;
use crate::content::OutsideMode;
use crate::node::ResultStatus;
use crate::secrets::look::tests::logged;
use crate::session::SessionRecord;

fn form() -> (&'static str, Value) {
    ("vault_use", run_call("./call_lantern.sh"))
}

fn full() -> String {
    VALUE.len().to_string()
}

/// A call that reads a guest's words from another place.
pub(super) fn guest(r: &Rig) -> (&'static str, Value) {
    crate::tests_security::history_exchange(
        &r.core,
        "ses_guest_lantern",
        "turn_guest_lantern",
        ("discord:channel:77", "discord:7"),
        "a guest asks to run the lantern script",
    );
    ("context_history", json!({"open": "turn_guest_lantern"}))
}

/// Outside text before the form, after it, or both in one response; at both `outside` settings; and
/// a flagged session: no card, the run has the key, and the note says what the conversation had read.
#[tokio::test]
async fn outside_text_and_a_flag_are_told_and_never_asked() {
    for mode in [OutsideMode::Notify, OutsideMode::Ask] {
        for order in ["before", "between", "one response"] {
            let o = rig_once_with(mode, COUNTS, |_| {});
            let sid = o.r.session();
            let read = guest(&o.r);
            match order {
                "before" => o.r.steps(&sid, vec![read, form(), script_run()]).await,
                "between" => o.r.steps(&sid, vec![form(), read, script_run()]).await,
                _ => {
                    o.r.batch_next(vec![read, form(), script_run()]);
                    o.r.run_turn(&sid).await;
                }
            }
            assert!(
                o.r.asked().is_empty(),
                "{mode:?} {order}: {:?}",
                o.r.asked()
            );
            assert_eq!(counted(&o), [full()], "{mode:?} {order}");
            let told = notes(&o.r);
            assert_eq!(told.len(), 1, "{mode:?} {order}: {told:?}");
            assert_eq!(
                told[0].contains("had read text from outside"),
                order != "between",
                "{order}: {}",
                told[0]
            );
        }
    }
    let o = rig_once();
    let sid = o.r.session();
    crate::test_support::label_session(&o.r.core, &sid, crate::content::Flag::Injection);
    o.r.steps(&sid, vec![form(), script_run()]).await;
    assert!(o.r.asked().is_empty(), "{:?}", o.r.asked());
    assert_eq!(counted(&o), [full()]);
    assert!(notes(&o.r)[0].contains("is flagged"), "{:?}", notes(&o.r));
}

/// Another participant's input that reached the daemon after the gate and is not in the record yet:
/// the key is not handed over at the spawn, the run goes on without it, and its row says why.
#[tokio::test]
async fn another_participants_input_before_the_spawn_stops_the_key() {
    let o = rig_once();
    let sid = o.r.session();
    let inbound = &o.r.core.tools.job_waits.steers.inbound;
    let (reached, go) = crate::toolrun::waits::inbound::seam::pause(&sid);
    let run = o.r.steps(&sid, vec![form(), script_run()]);
    let arrive = async {
        let at = tokio::time::timeout(Duration::from_secs(30), reached).await;
        assert!(at.is_ok(), "the launch looks again before it starts");
        let entered = inbound.enter(&sid);
        let _ = go.send(());
        entered
    };
    let ((), _entered) = tokio::join!(run, arrive);
    assert_eq!(counted(&o), ["0"], "it ran without the key");
    assert!(o.r.rows("secret.granted").is_empty());
    let withheld = o.r.rows("secret.withheld");
    assert_eq!(withheld.len(), 1, "{withheld:?}");
    assert!(
        withheld[0].to_string().contains("another participant"),
        "{withheld:?}"
    );
}

/// The rows of a loan, by their state.
fn lent(r: &Rig) -> Vec<(String, Value)> {
    r.rows("vault.lent")
        .into_iter()
        .map(|v| (v["state"].as_str().unwrap_or_default().to_string(), v))
        .collect()
}

/// What each read leaves: one row when the value is made ready and one when a program is given it,
/// with the item, the program and its arguments and the reason; the run's own rows say how it
/// ended; the note says the reason; and the value is in none of them, nor in an argument or a
/// reason that holds it.
#[tokio::test]
async fn a_read_is_on_the_ledger_by_name() {
    let o = rig_once_with(OutsideMode::default(), PRINTS, |_| {});
    let sid = o.r.session();
    let mut call = run_call("./call_lantern.sh");
    call["reason"] = json!(format!("light the lamp {VALUE}"));
    let run = proc(json!([
        "./call_lantern.sh",
        "--bright",
        format!("k={VALUE}")
    ]));
    o.r.steps(&sid, vec![("vault_use", call), ("proc_run", run)])
        .await;
    let rows = lent(&o.r);
    let states: Vec<&str> = rows.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(states, ["ready", "handed"], "{rows:?}");
    for (_, row) in &rows {
        assert_eq!(
            row["vault"],
            json!({"vault": "Harbor", "item": "Lantern key", "field": "credential"})
        );
        assert_eq!(row["program"], json!(SCRIPT));
        assert_eq!(row["variable"], json!(VAR));
        assert!(row["reason"].as_str().unwrap().contains("light the lamp"));
        assert!(!row.to_string().contains(VALUE), "{row}");
    }
    assert_eq!(rows[0].1["form"], rows[1].1["form"]);
    assert_eq!(rows[1].1["args"][0], json!("--bright"));
    let run = &rows[1].1["correlation_id"];
    assert!(
        o.r.rows("action.succeeded")
            .iter()
            .any(|a| a["correlation_id"] == *run),
        "how it ended is the run's own row"
    );
    assert!(notes(&o.r)[0].contains("light the lamp"));
    assert!(!notes(&o.r)[0].contains(VALUE));
}

/// A row that cannot be written: no key. At the form nothing is made ready; at the spawn the
/// program runs without it.
#[tokio::test]
async fn no_row_no_key() {
    for state in ["ready", "handed"] {
        let o = rig_once();
        let sid = o.r.session();
        let want = format!("\"state\":\"{state}\"");
        let hit = move |records: &[theseus_store::NewRecord]| {
            records
                .iter()
                .any(|r| String::from_utf8_lossy(&r.payload).contains(&want))
        };
        // The form's call writes outside the turn's frames, the spawn in one.
        match state {
            "ready" => o.r.core.store.fail_plain_frame(hit),
            _ => o.r.core.store.fail_turn_frame(hit),
        }
        o.r.steps(&sid, vec![form(), script_run()]).await;
        assert_eq!(counted(&o), ["0"], "{state}");
        assert!(o.r.rows("secret.granted").is_empty(), "{state}");
        if state == "ready" {
            assert!(held(&o.r).is_empty() && notes(&o.r).is_empty());
        }
        assert!(!exits(&o.r, &sid).contains(VALUE));
    }
}

/// The form and the run in the session `sid`, and what the form came to.
async fn lend_in(o: &Once, sid: &str) -> (ResultStatus, String) {
    o.r.steps_of_a_task(sid, vec![form(), script_run()]).await;
    assert!(o.r.asked().is_empty(), "{:?}", o.r.asked());
    o.r.result_of(sid, "p1")
}

/// Have the task `t` be one that the latest call in `parent` opened, as `task.create`'s record says it.
fn opened_by_the_call_in(r: &Rig, parent: &str, t: &str) {
    let nodes = r.core.store.session_nodes(parent).unwrap();
    let call = nodes.iter().rev().find_map(|(_, n)| match &n.body {
        crate::node::Body::ToolCall { correlation_id, .. } => correlation_id.clone(),
        _ => None,
    });
    let by = call.expect("a call in the parent");
    r.core
        .store
        .update_session(t, |rec: &mut SessionRecord| {
            rec.task.as_mut().unwrap().by = by;
            Ok(vec![])
        })
        .unwrap();
}

/// A task the owner's own conversation started may read, and so may a task that one started.
#[tokio::test]
async fn a_task_of_the_owners_own_conversation_is_lent() {
    let o = rig_once();
    let parent = work::conversation(&o.r).await;
    let task = work::task(&o.r, &parent, "Chart the reef", None);
    opened_by_the_call_in(&o.r, &parent, &task.session_id);
    let (status, text) = lend_in(&o, &task.session_id).await;
    assert_eq!(status, ResultStatus::Ok, "{text}");
    // One the task itself started, by its call.
    let under = work::task(&o.r, &parent, "Sound the bay", None);
    o.r.core
        .store
        .update_session(&under.session_id, |rec: &mut SessionRecord| {
            let of = rec.task.as_mut().unwrap();
            of.parent_session.clone_from(&task.session_id);
            of.parent_execution.clone_from(&task.id);
            Ok(vec![])
        })
        .unwrap();
    opened_by_the_call_in(&o.r, &task.session_id, &under.session_id);
    let (status, text) = lend_in(&o, &under.session_id).await;
    assert_eq!(status, ResultStatus::Ok, "{text}");
    assert_eq!(counted(&o), [full(), full()]);
    assert_eq!(notes(&o.r).len(), 2);
}

/// A task is not the owner's when a guest's turn started it in a channel he trusts, when what
/// started it is not in the record, when its parent is another's (a job's), or when it is a
/// routine's run: refused, with nothing read. That the owner speaks in the channel later changes nothing.
#[tokio::test]
async fn a_task_of_anyone_elses_is_lent_nothing() {
    let o = rig_once();
    let r = &o.r;
    trust(r);
    let look = || json!({"argv": ["true"]});
    // A guest's turn, with a call in it, in the trusted channel.
    let there = r.session_at(TRUSTED);
    r.arrives_as(Some(mark_of(GUEST, false)));
    r.turn_with("proc_run", &there, look()).await;
    let guests = work::task(r, &there, "Chart the reef", None);
    opened_by_the_call_in(r, &there, &guests.session_id);
    r.arrives_as(Some(mark_of(crate::config_change::tests::OWNER, true)));
    r.turn_with("proc_run", &there, look()).await;
    r.arrives_as(None);
    // A conversation whose record has no call that could have started one.
    let silent = r.session();
    r.run_turn(&silent).await;
    let unknown = work::task(r, &silent, "Sound the bay", None);
    // A job's.
    let jobs = super::tests_once_service::job(r);
    r.turn_with("proc_run", &jobs, look()).await;
    let task = work::task(r, &jobs, "Haul the net", None);
    opened_by_the_call_in(r, &jobs, &task.session_id);
    let jobs = task;
    for (who, task) in [("guest", guests), ("unknown", unknown), ("job", jobs)] {
        let (status, text) = lend_in(&o, &task.session_id).await;
        assert_eq!(status, ResultStatus::Error, "{who}: {text}");
        assert!(text.contains("vault.use is "), "{who}: {text}");
    }
    assert!(!logged(&o.vault).iter().any(|l| l.starts_with("read")));
    assert!(held(r).is_empty() && notes(r).is_empty());
}

//! `ship.deck` (344): one ship, whose benches are every place's turns, and the tasks as her boats. Every name is invented.

use serde_json::json;
use theseus_kernel::ExecState;
use theseus_protocol::ship::ShipDeckParams;
use theseus_protocol::tasks::{TaskKind, TaskRecord};
use theseus_protocol::SessionKind::{Conversation, Task};
use theseus_protocol::SENT_BACK;
use theseus_store::kinds;

use super::tests_spend_part::Rig;

#[test]
fn her_benches_are_the_places_turns_and_the_tasks_are_boats() {
    let mut r = Rig::new();
    let dm = r.open(Conversation, "operator", "How is it going?", None);
    let web = r.open(Conversation, "operator", "A look at the tides", None);
    let task = r.open(Task, "operator", "Chart the harbour", Some(&dm));
    let check = r.open(Task, "operator", "Check the chart", Some(&task));
    for (e, state) in [(&web, ExecState::Running), (&check, ExecState::Running)] {
        let e = theseus_kernel::Execution { state, ..e.clone() };
        r.put(&e.id, kinds::EXECUTION, &e);
    }
    let mut back = r.open(Task, "operator", "Count the gulls", Some(&dm));
    let mut old = r.open(Task, "operator", "Mend the net", Some(&dm));
    for (e, days) in [(&mut back, 0), (&mut old, 9)] {
        e.state = ExecState::Complete;
        e.updated_at_ms = r.now - 1000 - days * 86_400_000;
        e.ended_reason = (days == 0).then(|| format!("{SENT_BACK}2: one thing to mend"));
        r.put(&e.id, kinds::EXECUTION, e);
    }
    // A word said in it since brings nobody's boat back a second time.
    r.turn(&old, "local", None, 0.0);
    let project = TaskRecord {
        id: "tsk_tides".into(),
        title: "A tide table".into(),
        kind: TaskKind::Project,
        ..Default::default()
    };
    let chart = TaskRecord {
        id: crate::task_graph::of_session(&task.session_id),
        parent: Some(project.id.clone()),
        ..Default::default()
    };
    for t in [&project, &chart] {
        let t = crate::task_graph::record(t).unwrap();
        r.core.store.append(&[t]).unwrap();
    }
    for _ in 0..30 {
        r.turn(&dm, "discord:dm:7", Some("discord"), 0.5);
        r.turn(&task, "local", None, 0.25);
    }
    for _ in 0..20 {
        r.turn(&web, "local", Some("web"), 0.5);
    }
    let long = json!({"cost_usd": 2.0, "loops": 4, "tool_calls": 9, "elapsed_ms": 60_000, "model": "m-big"});
    let dm_id = Some(dm.session_id.as_str());
    r.row(r.now, "turn.ended", dm_id, Some("trn_long"), long);
    // The web's talk works: on a turn whose words came from there.
    r.turn(&web, "local", Some("web"), 0.0);
    let (web_id, turn) = (web.session_id.as_str(), format!("trn_{}", r.n));
    r.row(r.now, "turn.started", Some(web_id), Some(&turn), json!({}));
    let d = r.core.ship_deck(&ShipDeckParams::default()).unwrap();

    let hers: Vec<_> = d.turns.iter().filter(|t| t.place.is_some()).collect();
    assert_eq!(hers.len(), 40, "the newest forty, from every place");
    let of = |p: &str| {
        hers.iter()
            .filter(|t| t.place.as_deref() == Some(p))
            .count()
    };
    // The long one has no exchange, so nothing says where it was asked.
    assert_eq!((of("discord:dm:7"), of("web"), of("before")), (18, 21, 1));
    assert_eq!(d.places["discord:dm:7"], "DM @ada");
    let last = hers.iter().find(|t| t.turn_id == "trn_long").unwrap();
    assert_eq!((last.loops, last.calls, last.ms), (4, 9, 60_000));

    let boats: Vec<_> = (d.boats.iter())
        .map(|b| (b.session_id.as_str(), b.out))
        .collect();
    let want = [
        (task.session_id.as_str(), true),
        (back.session_id.as_str(), false),
    ];
    assert_eq!(
        boats, want,
        "out first, then back; not the check, nor the one of nine days ago"
    );
    let (one, two) = (&d.boats[0], &d.boats[1]);
    assert_eq!(one.project.as_deref(), Some("A tide table"));
    assert_eq!((one.sent_back, two.sent_back), (false, true));
    assert_eq!(two.at_ms, r.now - 1000, "it came back when its run ended");
    assert_eq!((d.out, d.back_day, d.back_week), (1, 1, 1));
    assert_eq!(d.hands[&check.session_id], task.session_id);
    let rows = d.turns.iter().filter(|t| t.session_id == task.session_id);
    assert_eq!(rows.count(), 12, "a boat's newest twelve");
    let boat = format!("work:{}", task.session_id);
    assert_eq!(
        (d.now[&web.session_id].as_str(), &d.now[&check.session_id]),
        ("place:web", &boat)
    );
    assert_eq!(d.sessions.len(), 4, "the two she speaks in, and two boats");

    // Before the first word there is a hull and nothing on it.
    let then = ShipDeckParams {
        at_ms: Some(r.now - 86_400_000),
    };
    let d = r.core.ship_deck(&then).unwrap();
    assert!(d.turns.is_empty() && d.boats.is_empty());
}

/// Every boat that a count has is told: twenty whole, and the others by their name, how they stand and when.
#[test]
fn the_boats_past_twenty_are_told_as_sails_and_add_up_to_the_counts() {
    let r = Rig::new();
    let talk = r.open(Conversation, "operator", "How is it going?", None);
    for i in 0..25 {
        let mut e = r.open(Task, "operator", &format!("Chart {i}"), Some(&talk));
        e.state = [ExecState::Complete, ExecState::Failed][i % 2];
        e.updated_at_ms = r.now - 1000 - i as u64 * 5 * 3_600_000;
        r.put(&e.id, kinds::EXECUTION, &e);
    }
    let d = r.core.ship_deck(&ShipDeckParams::default()).unwrap();
    assert_eq!((d.boats.len(), d.far.len()), (20, 5));
    assert_eq!((d.out, d.back_day, d.back_week), (0, 5, 25));
    let told: Vec<_> = (d.far.iter())
        .map(|s| (s.title.as_str(), s.state.as_str(), s.at_ms))
        .collect();
    let at = |i: u64| r.now - 1000 - i * 5 * 3_600_000;
    assert_eq!(told[0], ("Chart 20", "complete", at(20)));
    assert_eq!(told[4], ("Chart 24", "complete", at(24)));
    assert!(d.far.windows(2).all(|w| w[0].at_ms > w[1].at_ms));
    // Nothing else is read for them: no session of theirs comes along.
    assert!(d
        .far
        .iter()
        .all(|s| d.sessions.iter().all(|x| x.session_id != s.session_id)));
}

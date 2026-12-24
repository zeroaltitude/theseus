//! A panel as one group in the list, whose a row is, and what `X` leaves (issue 156): and that no group, filter or clear
//! ever hides a row that waits for the owner.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{json, Value};
use theseus_protocol::{utc_hm, ExecutionView, SessionKind};

use crate::app::App;
use crate::board::{Only, Row};
use crate::tests::*;

const HOME: &str = "ses_home001";

fn part(role: &str, order: u32, round: u32, ended: bool) -> Value {
    let mut p = json!({"id": "pnl_1", "title": "Cache design", "role": role, "order": order, "round": round,
        "at_round": 2, "rounds": 2});
    if ended {
        p["ended"] = json!("every check passed in round 2");
    }
    p
}

/// A row as both boards tell it.
fn tell(app: &mut App, v: ExecutionView, extra: Value) {
    let kind = if v.kind == SessionKind::Task {
        "task"
    } else {
        "conversation"
    };
    let state = if v.state == "complete" {
        "done"
    } else {
        v.state.as_str()
    };
    let mut w = json!({"id": v.execution_id, "kind": kind, "position": v.position, "at_ms": v.at_ms,
        "root": format!("exe_{HOME}"), "session_id": v.session_id, "title": v.session_id, "state": state,
        "parent": v.parent_session_id.as_ref().map(|p| format!("exe_{p}")), "attention": v.attention,
        "started_at_ms": v.position, "state_since_ms": T0});
    for (k, x) in extra.as_object().unwrap() {
        w[k] = x.clone();
    }
    app.board.work.live = true;
    app.board.work.apply(serde_json::from_value(w).unwrap());
    app.board.apply(v);
}

fn app() -> App {
    theseus_client::render::time::pin_for_tests();
    App::new(utc_hm)
}

/// An architect that reported and a writer in its second round, its first ended as `writer_one`.
fn panel_app(ended: bool, writer_one: &str) -> App {
    let mut app = app();
    tell(
        &mut app,
        conv(1, HOME, "waiting", input(), 0.1),
        json!({"state": "ready"}),
    );
    let two = if ended { "complete" } else { "running" };
    for (n, sid, state, p) in [
        (2, "ses_arch01", "complete", part("architect", 0, 1, ended)),
        (3, "ses_writ01", writer_one, part("writer", 1, 1, ended)),
        (4, "ses_writ02", two, part("writer", 1, 2, ended)),
    ] {
        tell(
            &mut app,
            task(n, sid, HOME, state, 0.1),
            json!({"panel": p}),
        );
    }
    app
}

fn words(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|r| format!("{}|{}", r.label, r.name))
        .collect()
}

#[test]
fn a_live_panel_is_a_heading_and_its_roles_and_a_filter_keeps_it_whole() {
    let mut app = panel_app(false, "complete");
    let rows = app.rows();
    let at = rows
        .iter()
        .position(|r| r.session_id == "panel:pnl_1")
        .expect("its heading");
    assert_eq!(
        rows[at].label,
        "⧉ Cache design · round 2 of 2 · Writer · round 2 works · pnl_1"
    );
    let names: Vec<&str> = rows[at + 1..at + 3]
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(names, ["Architect", "Writer · round 2"]);
    assert_eq!(rows[at + 3].label, "▸ 1 earlier round");
    app.only = Only::Working;
    let rows = app.rows();
    assert!(
        rows.iter().any(|r| r.name == "Architect"),
        "the one that reported stays: {:?}",
        words(&rows)
    );
}

#[test]
fn an_ended_panel_folds_and_opens_but_a_failed_round_holds_it_open() {
    let has = |app: &App, name: &str| app.rows().iter().any(|r| r.name == name);
    let mut app = panel_app(true, "complete");
    assert!(!has(&app, "Architect"), "folded: {:?}", words(&app.rows()));
    app.board.toggle_panel("pnl_1");
    assert!(has(&app, "Architect"), "open: {:?}", words(&app.rows()));
    let app = panel_app(true, "failed");
    let rows = app.rows();
    let failed = rows.iter().find(|r| r.session_id == "ses_writ01");
    assert_eq!(failed.expect("the failed round is in sight").name, "Writer");
    assert!(
        rows.iter().any(|r| r.label.contains("Writer needs you")),
        "{:?}",
        words(&rows)
    );
}

/// An earlier round is behind its own row, which enter opens and closes; the report of round 1 is read from there, a search
/// finds it closed, and being looked at opens the way to it.
#[test]
fn an_earlier_round_is_opened_from_its_row_and_found_by_a_search() {
    let mut app = panel_app(true, "complete");
    let ids = |app: &App| -> Vec<String> { app.rows().into_iter().map(|r| r.session_id).collect() };
    let fold = "panel:pnl_1#writer";
    let first = |app: &App| ids(app).iter().any(|s| s == "ses_writ01");
    app.board.toggle_panel("pnl_1");
    assert!(ids(&app).iter().any(|s| s == fold) && !first(&app));
    app.selected = Some(fold.into());
    app.key(KeyEvent::from(KeyCode::Enter));
    let at = ids(&app).iter().position(|s| s == fold).unwrap();
    assert_eq!(ids(&app)[at + 1], "ses_writ01");
    app.key(KeyEvent::from(KeyCode::Char('x')));
    assert!(app.flash.as_ref().unwrap().1.contains("cleared as one"));
    app.key(KeyEvent::from(KeyCode::Enter));
    assert!(!first(&app), "closed again");
    app.board.toggle_panel("pnl_1");
    app.filter = "ses_writ01".into();
    assert!(
        first(&app),
        "a search finds it in a closed panel: {:?}",
        ids(&app)
    );
    app.filter.clear();
    app.board.open_panel_of("ses_writ01");
    assert!(first(&app), "looked at, so it is in the list");
}

/// What the owner holds or must answer is in the list whatever it hangs from: an earlier round of a role, or a task that
/// ended and was seen.
#[test]
fn a_paused_or_failed_task_under_a_folded_row_is_in_the_list() {
    let mut app = panel_app(true, "complete");
    let mut held = task(5, "ses_held01", "ses_writ01", "waiting", 0.1);
    held.attention.level = theseus_protocol::Level::Idle;
    tell(&mut app, held, json!({"paused": true}));
    tell(
        &mut app,
        task(6, "ses_over01", HOME, "complete", 0.1),
        json!({}),
    );
    tell(
        &mut app,
        task(7, "ses_fail01", "ses_over01", "failed", 0.1),
        json!({}),
    );
    // Everything that ended was looked at.
    for sid in ["ses_arch01", "ses_writ01", "ses_writ02", "ses_over01"] {
        app.focus(sid);
    }
    app.board.open_panels.clear();
    let ids: Vec<String> = app.rows().into_iter().map(|r| r.session_id).collect();
    for id in ["ses_writ01", "ses_held01", "ses_over01", "ses_fail01"] {
        assert!(ids.iter().any(|x| x == id), "{id}: {ids:?}");
    }
}

/// The list shows what is now; an agent's row and a quiet one are in their drawers, which `O` opens by number and `0` closes;
/// a row that waits for the owner and one he paused show whatever is open.
#[test]
fn only_yours_hides_an_agents_rows_but_not_one_that_waits_for_you() {
    let mut app = app();
    let shelved = |mut v: theseus_protocol::ExecutionView, s: &str| {
        v.shelf = serde_json::from_value(json!(s)).unwrap();
        v
    };
    for (n, sid, shelf) in [
        (1, "ses_mine01", "conversation"),
        (2, "ses_agen01", "agents"),
        (3, "ses_quie01", "quiet"),
        (4, "ses_unsaid", ""),
    ] {
        let mut v = conv(n, sid, "waiting", input(), 0.1);
        if !shelf.is_empty() {
            v = shelved(v, shelf);
        }
        tell(&mut app, v, json!({"state": "ready"}));
    }
    let failed = task(5, "ses_fail01", "ses_agen01", "failed", 0.1);
    tell(&mut app, shelved(failed, "needs_you"), json!({}));
    let ids = |app: &App| -> Vec<String> { app.rows().into_iter().map(|r| r.session_id).collect() };
    let shows = |app: &App, want: &[&str]| {
        for id in [
            "ses_mine01",
            "ses_agen01",
            "ses_quie01",
            "ses_unsaid",
            "ses_fail01",
        ] {
            assert_eq!(
                ids(app).iter().any(|x| x == id),
                want.contains(&id),
                "{id} in {:?}",
                ids(app)
            );
        }
    };
    // One he paused himself is his to let go on, whoever started it.
    let mut held = task(6, "ses_held01", "ses_agen01", "waiting", 0.1);
    held.attention.level = theseus_protocol::Level::Idle;
    tell(&mut app, shelved(held, "paused"), json!({"paused": true}));
    assert!(ids(&app).iter().any(|x| x == "ses_held01"));
    // Its agent's conversation is above the failure, so it shows with it.
    shows(
        &app,
        &["ses_mine01", "ses_agen01", "ses_unsaid", "ses_fail01"],
    );
    app.key(KeyEvent::from(KeyCode::Char('O')));
    assert!(
        app.drawer_words().contains("5 Agents 1 · 6 Quiet 1"),
        "{}",
        app.drawer_words()
    );
    app.key(KeyEvent::from(KeyCode::Char('6')));
    shows(
        &app,
        &["ses_agen01", "ses_quie01", "ses_unsaid", "ses_fail01"],
    );
    app.key(KeyEvent::from(KeyCode::Char('0')));
    let now = ["ses_mine01", "ses_agen01", "ses_unsaid", "ses_fail01"];
    shows(&app, &now);
    // A filter from before leaves nothing out of a drawer he opens after it, nor of now when he goes back.
    for before in ['w', 'r'] {
        app.key(KeyEvent::from(KeyCode::Char(before)));
        assert!(!ids(&app).iter().any(|x| x == "ses_fail01"), "{before}");
        app.key(KeyEvent::from(KeyCode::Char('O')));
        app.key(KeyEvent::from(KeyCode::Char('6')));
        shows(
            &app,
            &["ses_agen01", "ses_quie01", "ses_unsaid", "ses_fail01"],
        );
        app.key(KeyEvent::from(KeyCode::Esc));
        app.key(KeyEvent::from(KeyCode::Char(before)));
        app.key(KeyEvent::from(KeyCode::Char('O')));
        app.key(KeyEvent::from(KeyCode::Char('0')));
        shows(&app, &now);
    }
    // `d` is the drawer Done in one key, so what waits for him is there too.
    app.only = Only::Done;
    assert!(ids(&app).iter().any(|x| x == "ses_fail01"));
}

/// A panel is one in its drawer, whatever its rounds and whether he reviewed it: the number is what opening it draws, under a
/// conversation that is itself listed elsewhere; and one that ended in two ways is in one drawer.
#[test]
fn a_panel_is_one_in_the_number_of_its_drawer() {
    let shelved = |mut v: ExecutionView, s: &str| {
        v.shelf = serde_json::from_value(json!(s)).unwrap();
        v
    };
    for reviewed in [false, true] {
        let mut app = app();
        let home = conv(1, HOME, "waiting", input(), 0.1);
        tell(
            &mut app,
            shelved(home, "conversation"),
            json!({"state": "ready", "shelf": "conversation"}),
        );
        let mut run = |n: u64, sid: &str, how: (&str, &str), panel: Option<Value>| {
            let mut v = shelved(task(n, sid, HOME, how.0, 0.1), how.1);
            v.cleared_at_ms = reviewed.then_some(T0);
            let mut w = json!({"shelf": how.1, "cleared_at_ms": v.cleared_at_ms});
            if let Some(p) = panel {
                w["panel"] = p;
            }
            tell(&mut app, v, w);
        };
        let done = ("complete", "done");
        run(2, "ses_arch01", done, Some(part("architect", 0, 1, true)));
        run(3, "ses_writ01", done, Some(part("writer", 1, 1, true)));
        run(4, "ses_writ02", done, Some(part("writer", 1, 2, true)));
        run(5, "ses_alone1", done, None);
        let mut other = part("pilot", 0, 1, true);
        other["id"] = json!("pnl_2");
        run(6, "ses_pilo01", done, Some(other.clone()));
        other["role"] = json!("mate");
        run(7, "ses_mate01", ("cancelled", "dropped"), Some(other));
        let n = |app: &App, d: usize| app.board.drawers()[d].1;
        assert_eq!(
            (n(&app, 0), n(&app, 3)),
            (2, 1),
            "done, dropped; reviewed {reviewed}"
        );
        for (key, want) in [
            ('1', ["panel:pnl_1", "ses_alone1"].as_slice()),
            ('4', &["panel:pnl_2"]),
        ] {
            app.key(KeyEvent::from(KeyCode::Char('O')));
            app.key(KeyEvent::from(KeyCode::Char(key)));
            let mut rows: Vec<String> = app.rows().into_iter().map(|r| r.session_id).collect();
            assert_eq!(
                rows.remove(0),
                HOME,
                "what they hang under stands above them"
            );
            rows.sort();
            assert_eq!(rows, want, "{key}, reviewed {reviewed}");
            app.key(KeyEvent::from(KeyCode::Char('0')));
        }
        // A search finds a panel as one, by any role and reviewed or not, and says which drawer that is.
        for (sid, panel, place) in [
            ("ses_mate01", "panel:pnl_2", " · in Won't do"),
            ("ses_pilo01", "panel:pnl_2", " · in Won't do"),
            ("ses_arch01", "panel:pnl_1", " · in Done"),
        ] {
            app.filter = sid.into();
            let head = app.rows().remove(0);
            assert_eq!(head.session_id, panel, "{sid}, reviewed {reviewed}");
            assert!(head.label.ends_with(place), "{sid}: {}", head.label);
            assert!(app.board.panel_of_row(panel).is_some(), "enter opens it");
        }
    }
}

/// The first digit typed replaces the 7, and the line says what stays and why.
#[tokio::test]
async fn x_in_bulk_says_what_stays_and_a_typed_number_replaces_the_seven() {
    let mut rig = harbour_rig(160, 24);
    rig.shows("DM").await;
    rig.press(&[KeyCode::Char('X')]).await;
    rig.shows("active in the last 7 days stay").await;
    rig.press(&[KeyCode::Char('3')]).await;
    rig.shows("N: 3 · ").await;
    rig.shows("active in the last 3 days stay").await;
}

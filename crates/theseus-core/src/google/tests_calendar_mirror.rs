//! The Discord calendar's read of Google (issue 129) through the calendar
//! cache, against the loopback Google of `tests_calendar_cache`: a personal
//! event shows its title and place; one with an attendee or organizer on a
//! sensitive domain, one naming a sensitive name, every event of a sensitive
//! calendar and a free/busy block are Busy; declined and cancelled ones are
//! left out; the same event in two calendars is one, Busy; a sync change that
//! makes an event work makes it Busy; without the names everything is Busy;
//! a calendar that fails makes the read not whole; and no title reaches a row.

use std::time::Duration;

use serde_json::json;
use theseus_google::fake::REFRESH_TOKEN;

use super::mirror::{key_of, Face, MirrorRead};
use super::tests::*;
use super::tests_calendar_cache::{cal_rig_with, day, ev, Mode, NOON};
use super::Google;

const CORP: &str = "corp.example.test";
const NAME: &str = "Widget Works";

fn guarded(c: &mut crate::Config) {
    c.google.sensitive_domains = Some(vec![CORP.into()]);
    c.privacy.sensitive_names = vec![NAME.into()];
}

fn face_of(read: &MirrorRead, id: &str) -> Option<Face> {
    read.events
        .iter()
        .find(|e| e.key == key_of(id))
        .map(|e| e.face.clone())
}

#[tokio::test]
async fn personal_shows_its_words_and_work_only_busy() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    let mut with_corp = ev("p2", "Planning", NOON.0, NOON.1);
    with_corp["attendees"]
        .as_array_mut()
        .unwrap()
        .push(json!({"email": format!("lead@{CORP}")}));
    let mut corp_organizer = ev("p3", "Coffee", NOON.0, NOON.1);
    corp_organizer["organizer"] = json!({"email": format!("pm@{CORP}")});
    let mut declined = ev("p5", "Party", NOON.0, NOON.1);
    declined["attendees"][0]["responseStatus"] = json!("declined");
    let mut described = ev("p6", "Catch-up", NOON.0, NOON.1);
    described["description"] = json!(format!("notes for the {NAME} review"));
    cals.personal.lock().unwrap().items = vec![
        ev("p1", "Dinner", NOON.0, NOON.1),
        with_corp,
        corp_organizer,
        ev("p4", &format!("{NAME} offsite"), NOON.0, NOON.1),
        declined,
        described,
        json!({"id": "p7", "status": "cancelled"}),
        ev("both", "Lunch", NOON.0, NOON.1),
    ];
    cals.work.lock().unwrap().items = vec![
        ev("w1", "Standup", NOON.0, NOON.1),
        ev("both", "Lunch", NOON.0, NOON.1),
    ];
    let (from, to) = day();
    let read = r
        .core
        .calendar_mirror(from, to)
        .await
        .expect("google is on");
    assert!(read.whole);
    assert_eq!(
        face_of(&read, "p1"),
        Some(Face::Open {
            title: "Dinner".into(),
            place: Some("Room 4".into()),
            link: Some("https://calendar.example.test/e/p1".into()),
        })
    );
    for id in ["p2", "p3", "p4", "p6", "w1", "both"] {
        assert_eq!(face_of(&read, id), Some(Face::Busy), "{id}");
    }
    assert_eq!(face_of(&read, "p5"), None, "declined is left out");
    assert_eq!(face_of(&read, "p7"), None, "cancelled is left out");
    assert_eq!(
        read.events
            .iter()
            .filter(|e| e.key == key_of("both"))
            .count(),
        1,
        "one event in two calendars is one"
    );
    // Nothing Busy carries a word, and no row names an event.
    let shown = format!("{:?}", read.events);
    for word in [
        "Planning", "Coffee", "offsite", "Standup", "Lunch", "Catch-up", "Party",
    ] {
        assert!(!shown.contains(word), "{word}: {shown}");
    }
    // Nor a link: Google's names the entry and its calendar.
    for id in ["p2", "p3", "p4", "p6", "w1", "both"] {
        assert!(!shown.contains(&format!("/e/{id}")), "{id}: {shown}");
    }
    r.core.store.flush_waiting();
    let rows = serde_json::to_string(&ledgered(&r.core, "google.called")).unwrap();
    assert!(!rows.is_empty() && rows != "[]");
    for word in ["Dinner", "Room 4", "Planning", "Standup"] {
        assert!(!rows.contains(word), "{word}: {rows}");
    }
}

#[tokio::test]
async fn a_sync_change_that_makes_an_event_work_makes_it_busy() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    {
        let mut p = cals.personal.lock().unwrap();
        p.items = vec![ev("p1", "Dinner", NOON.0, NOON.1)];
        let mut changed = ev("p1", "Dinner", NOON.0, NOON.1);
        changed["updated"] = json!("2026-10-21T10:00:00Z");
        changed["attendees"]
            .as_array_mut()
            .unwrap()
            .push(json!({"email": format!("cfo@{CORP}")}));
        p.delta = vec![changed];
    }
    let (from, to) = day();
    let first = r.core.calendar_mirror(from, to).await.unwrap();
    assert!(matches!(face_of(&first, "p1"), Some(Face::Open { .. })));
    r.g.calendars.age(Duration::from_secs(301));
    let again = r.core.calendar_mirror(from, to).await.unwrap();
    assert_eq!(face_of(&again, "p1"), Some(Face::Busy));
}

#[tokio::test]
async fn free_busy_blocks_are_busy_and_a_failed_calendar_makes_the_read_not_whole() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    cals.personal.lock().unwrap().items = vec![ev("p1", "Dinner", NOON.0, NOON.1)];
    {
        let mut w = cals.work.lock().unwrap();
        w.mode = Mode::BusyOnly;
        w.busy = vec![(NOON.0.into(), NOON.1.into())];
    }
    let (from, to) = day();
    let read = r.core.calendar_mirror(from, to).await.unwrap();
    assert!(read.whole, "free/busy is a read");
    let blocks: Vec<_> = read
        .events
        .iter()
        .filter(|e| e.key != key_of("p1"))
        .collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].face, Face::Busy);
    cals.work.lock().unwrap().mode = Mode::Unavailable;
    r.g.calendars.age(Duration::from_secs(301));
    let failed = r.core.calendar_mirror(from, to).await.unwrap();
    assert!(!failed.whole);
}

#[tokio::test]
async fn without_the_names_every_event_is_busy() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    cals.personal.lock().unwrap().items = vec![ev("p1", "Dinner", NOON.0, NOON.1)];
    // A Google built without `google::build` was never handed the names.
    let g = Google::from_config(&r.core.cfg.google, board(Some(REFRESH_TOKEN))).unwrap();
    let (from, to) = day();
    let (read, _, _) = g.calendar_mirror(from, to).await;
    assert_eq!(face_of(&read, "p1"), Some(Face::Busy));
    // The daemon's, built with them, shows it.
    let built = r.core.calendar_mirror(from, to).await.unwrap();
    assert!(matches!(face_of(&built, "p1"), Some(Face::Open { .. })));
}

#[tokio::test]
async fn an_unread_calendar_list_shows_busy_only_and_deletes_nothing_until_read() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    let down = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let d = down.clone();
    r.fake
        .route("GET", "/calendar/v3/users/me/calendarList", move |_| {
            if d.load(std::sync::atomic::Ordering::SeqCst) {
                theseus_google::fake::Reply::json(503, json!({"error": {"code": 503}}))
            } else {
                theseus_google::fake::Reply::json(200, json!({"items": []}))
            }
        });
    cals.personal.lock().unwrap().items = vec![ev("p1", "Dinner", NOON.0, NOON.1)];
    let (from, to) = day();
    let read = r.core.calendar_mirror(from, to).await.unwrap();
    assert_eq!(
        face_of(&read, "p1"),
        Some(Face::Busy),
        "who owns it is not known"
    );
    assert!(!read.whole);
    // Read again once older than its time, and then trusted.
    down.store(false, std::sync::atomic::Ordering::SeqCst);
    r.g.calendars.age(Duration::from_secs(301));
    let read = r.core.calendar_mirror(from, to).await.unwrap();
    assert!(read.whole);
    assert!(matches!(face_of(&read, "p1"), Some(Face::Open { .. })));
}

#[tokio::test]
async fn a_cut_window_shows_busy_only_and_is_not_whole() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    let many: Vec<_> = (0..super::calendar_cache::MAX_EVENTS + 1)
        .map(|n| ev(&format!("p{n}"), "Dinner", NOON.0, NOON.1))
        .collect();
    cals.personal.lock().unwrap().items = many;
    let (from, to) = day();
    let read = r.core.calendar_mirror(from, to).await.unwrap();
    assert!(!read.whole);
    assert!(read.events.iter().all(|e| e.face == Face::Busy));
}

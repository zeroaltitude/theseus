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
use crate::config::calendar::Work;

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
        .calendar_mirror(from, to, Work::Busy)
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
    let first = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
    assert!(matches!(face_of(&first, "p1"), Some(Face::Open { .. })));
    r.g.calendars.age(Duration::from_secs(301));
    let again = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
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
    let read = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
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
    let failed = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
    assert!(!failed.whole);
}

#[tokio::test]
async fn without_the_names_every_event_is_busy() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    cals.personal.lock().unwrap().items = vec![ev("p1", "Dinner", NOON.0, NOON.1)];
    // A Google built without `google::build` was never handed the names.
    let g = Google::from_config(&r.core.cfg.google, board(Some(REFRESH_TOKEN))).unwrap();
    let (from, to) = day();
    let (read, _, _) = g.calendar_mirror(from, to, Work::Busy).await;
    assert_eq!(face_of(&read, "p1"), Some(Face::Busy));
    // The daemon's, built with them, shows it.
    let built = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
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
    let read = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
    assert_eq!(
        face_of(&read, "p1"),
        Some(Face::Busy),
        "who owns it is not known"
    );
    assert!(!read.whole);
    // Read again once older than its time, and then trusted.
    down.store(false, std::sync::atomic::Ordering::SeqCst);
    r.g.calendars.age(Duration::from_secs(301));
    let read = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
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
    let read = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
    assert!(!read.whole);
    assert!(read.events.iter().all(|e| e.face == Face::Busy));
    // And with `work = "open"`, as a calendar not read whole is (issue 138).
    let open = r.core.calendar_mirror(from, to, Work::Open).await.unwrap();
    assert!(!open.whole);
    assert!(open.events.iter().all(|e| e.face == Face::Busy));
}

/// `[discord.calendar] work = "open"` (issue 138): an event known to be work
/// shows its title, place and link as a personal one does, and the same
/// event on two calendars is one, open; what is marked private, or cannot be
/// told, stays Busy; no description or attendee is on any face; and no
/// title reaches a row.
#[tokio::test]
async fn with_open_work_shows_in_full_and_what_is_withheld_stays_busy() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    let mut with_corp = ev("p2", "Planning", NOON.0, NOON.1);
    with_corp["attendees"]
        .as_array_mut()
        .unwrap()
        .push(json!({"email": format!("lead@{CORP}")}));
    let mut described = ev("p6", "Catch-up", NOON.0, NOON.1);
    described["description"] = json!(format!("notes for the {NAME} review"));
    let mut private = ev("p8", "Interview", NOON.0, NOON.1);
    private["visibility"] = json!("private");
    private["organizer"] = json!({"email": format!("hr@{CORP}")});
    let mut confidential = ev("w2", "Board prep", NOON.0, NOON.1);
    confidential["visibility"] = json!("confidential");
    let mut omitted = ev("w3", "All hands", NOON.0, NOON.1);
    omitted["attendeesOmitted"] = json!(true);
    let mut roomless = ev("w4", "Offsite", NOON.0, NOON.1);
    roomless["attendees"]
        .as_array_mut()
        .unwrap()
        .push(json!({"displayName": "a room"}));
    cals.personal.lock().unwrap().items = vec![
        ev("p1", "Dinner", NOON.0, NOON.1),
        with_corp,
        ev("p4", &format!("{NAME} offsite"), NOON.0, NOON.1),
        described,
        private,
        ev("both", "Lunch", NOON.0, NOON.1),
    ];
    cals.work.lock().unwrap().items = vec![
        ev("w1", "Standup", NOON.0, NOON.1),
        confidential,
        omitted,
        roomless,
        ev("both", "Lunch", NOON.0, NOON.1),
    ];
    let (from, to) = day();
    let read = r
        .core
        .calendar_mirror(from, to, Work::Open)
        .await
        .expect("google is on");
    assert!(read.whole);
    let full = |id: &str, title: &str| Face::Open {
        title: title.into(),
        place: Some("Room 4".into()),
        link: Some(format!("https://calendar.example.test/e/{id}")),
    };
    // p2 has a work attendee, p4 and p6 name the work, w1 and "both" are on
    // the sensitive calendar: each shows as a personal event does.
    for (id, title) in [
        ("p1", "Dinner"),
        ("p2", "Planning"),
        ("p4", &format!("{NAME} offsite")),
        ("p6", "Catch-up"),
        ("w1", "Standup"),
        ("both", "Lunch"),
    ] {
        assert_eq!(face_of(&read, id), Some(full(id, title)), "{id}");
    }
    assert_eq!(
        read.events
            .iter()
            .filter(|e| e.key == key_of("both"))
            .count(),
        1,
        "one event in two calendars is one, open"
    );
    // Private (beside a work organizer), confidential, attendees left out,
    // an attendee with no address: Busy, open or not.
    for id in ["p8", "w2", "w3", "w4"] {
        assert_eq!(face_of(&read, id), Some(Face::Busy), "{id}");
    }
    let shown = format!("{:?}", read.events);
    for word in [
        "Interview",
        "Board prep",
        "All hands",
        "Offsite",
        "/e/p8",
        "/e/w2",
        "/e/w3",
        "/e/w4",
    ] {
        assert!(!shown.contains(word), "{word}: {shown}");
    }
    // No description, attendee or call link is on any face.
    for word in ["notes for the", "guest.two", "lead@", "hr@", "meet.example"] {
        assert!(!shown.contains(word), "{word}: {shown}");
    }
    r.core.store.flush_waiting();
    let rows = serde_json::to_string(&ledgered(&r.core, "google.called")).unwrap();
    for word in ["Dinner", "Planning", "Standup", "Room 4", "/e/"] {
        assert!(!rows.contains(word), "{word}: {rows}");
    }
    // The same read with busy, the default: work is Busy as it was.
    let busy = r.core.calendar_mirror(from, to, Work::Busy).await.unwrap();
    for id in ["p2", "p4", "p6", "w1", "both", "p8", "w2", "w3", "w4"] {
        assert_eq!(face_of(&busy, id), Some(Face::Busy), "{id}");
    }
    assert_eq!(face_of(&busy, "p1"), Some(full("p1", "Dinner")));
}

#[tokio::test]
async fn with_open_a_block_or_a_failed_calendar_stays_busy() {
    let (r, cals) = cal_rig_with(vec![], guarded).await;
    cals.personal.lock().unwrap().items = vec![ev("p1", "Dinner", NOON.0, NOON.1)];
    {
        let mut w = cals.work.lock().unwrap();
        w.mode = Mode::BusyOnly;
        w.busy = vec![(NOON.0.into(), NOON.1.into())];
    }
    let (from, to) = day();
    let read = r.core.calendar_mirror(from, to, Work::Open).await.unwrap();
    let blocks: Vec<_> = read
        .events
        .iter()
        .filter(|e| e.key != key_of("p1"))
        .collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].face, Face::Busy, "a free/busy block");
    // The work calendar read in full, then failing: what it kept is not
    // shown open.
    {
        let mut w = cals.work.lock().unwrap();
        w.mode = Mode::Ok;
        w.items = vec![ev("w1", "Standup", NOON.0, NOON.1)];
    }
    r.g.calendars.age(Duration::from_secs(301));
    let read = r.core.calendar_mirror(from, to, Work::Open).await.unwrap();
    assert!(matches!(face_of(&read, "w1"), Some(Face::Open { .. })));
    cals.work.lock().unwrap().mode = Mode::Unavailable;
    r.g.calendars.age(Duration::from_secs(301));
    let failed = r.core.calendar_mirror(from, to, Work::Open).await.unwrap();
    assert!(!failed.whole);
    assert!(
        !matches!(face_of(&failed, "w1"), Some(Face::Open { .. })),
        "{:?}",
        failed.events
    );
}

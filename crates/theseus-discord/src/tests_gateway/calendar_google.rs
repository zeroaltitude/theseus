//! The guild calendar's Google events (issue 129) through the stand-in's
//! scheduled-event routes: a personal event by its title and place, a work
//! event as "Busy" at "Calendar" and nothing else; an event that turns to work
//! is edited to Busy in every field; a calendar that cannot be read deletes
//! none; a restart makes none twice; Google off takes them down; a guild the
//! bindings file stops trusting has them taken down; and no title or place
//! is in the store, the ledger or health. What each event may show is core's
//! verdict (`google::mirror`, tested there): here it comes in as a test's
//! Google (`GOOGLE`), by the state dir.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use theseus_core::google::mirror::{key_of, Face, MirrorRead, Mirrored};
use theseus_core::provider::{FakeProvider, Provider};
use theseus_sim::fake_discord::{FakeEvent, DEFAULT_GUILD};

use super::{guild, Rig, ANA, LAB};
use crate::runtime::calendar::{Cx, Pace, GOOGLE, PACES};

const FAST: Pace = Pace {
    debounce: Duration::from_millis(150),
    grace: Duration::from_millis(150),
    every: Duration::from_secs(3600),
    lead_ms: 0,
    google: Duration::from_millis(200),
};

const HOUR: u64 = 3_600_000;
/// The words of a work event the guard was handed as Busy, and those of a
/// personal one: neither may be anywhere but where it is allowed.
const DINNER: &str = "Dinner with the cousins";
const CAFE: &str = "Cafe Rosa";

fn bindings() -> String {
    format!(
        "guild_id = \"{DEFAULT_GUILD}\"\nprivate = true\n\
         [[channel]]\nid = \"{LAB}\"\nname = \"lab\"\nusers = [\"{ANA}\"]\nmention_only = false\n\
         [[dm]]\nuser = \"{ANA}\"\nname = \"ana\"\n"
    )
}

/// The rig, its calendar running (`on`) or not (a test drives a `Cx`).
async fn rig(on: bool) -> Rig {
    let model =
        |_: &std::path::Path, _| -> Arc<dyn Provider> { Arc::new(FakeProvider::scripted(vec![])) };
    Rig::start_tweaked(model, guild(true), &bindings(), &[], move |cfg| {
        PACES
            .lock()
            .unwrap()
            .push((cfg.server.state_dir.clone(), FAST));
        GOOGLE
            .lock()
            .unwrap()
            .push((cfg.server.state_dir.clone(), None));
        cfg.discord.calendar.enabled = on;
        cfg.discord.calendar.guild = DEFAULT_GUILD.to_string();
    })
    .await
}

fn event(id: &str, start_ms: u64, face: Face) -> Mirrored {
    Mirrored {
        key: key_of(id),
        start_ms,
        end_ms: start_ms + HOUR,
        all_day: false,
        face,
    }
}

/// A personal event's link to its Google Calendar entry.
const LINK: &str = "https://calendar.example.test/event?eid=ZGlubmVy";

fn dinner() -> Face {
    Face::Open {
        title: DINNER.into(),
        place: Some(CAFE.into()),
        link: Some(LINK.into()),
    }
}

impl Rig {
    /// What the test's Google answers from now on.
    fn google(&self, read: Option<MirrorRead>) {
        let dir = self.core.cfg.server.state_dir.clone();
        let mut g = GOOGLE.lock().unwrap();
        g.retain(|(d, _)| *d != dir);
        g.push((dir, read));
    }

    fn read(&self, events: Vec<Mirrored>, whole: bool) {
        self.google(Some(MirrorRead { events, whole }));
    }

    fn evs(&self) -> Vec<FakeEvent> {
        self.fake.events()
    }

    fn at(&self, ahead: u64) -> u64 {
        self.core.kernel.now_ms() + ahead
    }

    /// A pass's context, trusted while `trust` says so, its health words kept.
    fn cx(&self, trust: Arc<AtomicBool>, told: Arc<Mutex<Vec<String>>>) -> Cx {
        Cx::open(
            &self.core,
            &self.core.cfg.discord.calendar,
            Default::default(),
            0,
            Arc::new(move |w: String| told.lock().unwrap().push(w)),
            Arc::new(move || trust.load(Ordering::SeqCst)),
        )
        .unwrap()
    }

    /// Every word that left for Discord, the store's calendar entry, and every
    /// ledger row, as text.
    fn everything_written(&self) -> String {
        self.core.store.flush_waiting();
        let rows: Vec<(u64, theseus_core::ledger::LedgerRow)> =
            self.core.store.ledger_tail(100_000).unwrap();
        let saved: Option<serde_json::Value> =
            self.core.store.get_meta("discord.calendar").unwrap();
        format!(
            "{}\n{}\n{}",
            serde_json::to_string(&rows.iter().map(|(_, r)| &r.data).collect::<Vec<_>>()).unwrap(),
            serde_json::to_string(&saved).unwrap(),
            self.core
                .bindings
                .all()
                .iter()
                .filter_map(|b| b.last_error.clone())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
}

fn quiet() -> (Arc<AtomicBool>, Arc<Mutex<Vec<String>>>) {
    (Arc::new(AtomicBool::new(true)), Arc::default())
}

#[tokio::test]
async fn a_personal_event_shows_its_title_and_place_and_a_work_event_only_busy() {
    let r = rig(true).await;
    let work_at = r.at(2 * HOUR);
    r.read(
        vec![
            event("p1", r.at(HOUR), dinner()),
            event("w1", work_at, Face::Busy),
        ],
        true,
    );
    r.until("both events", || r.evs().len() == 2).await;
    let mut evs = r.evs();
    evs.sort_by(|a, b| a.starts.cmp(&b.starts));
    let shown: Vec<(&str, &str)> = evs
        .iter()
        .map(|e| (e.name.as_str(), e.location.as_str()))
        .collect();
    assert_eq!(shown, [(DINNER, CAFE), ("Busy", "Calendar")]);
    assert_eq!(
        evs[1].description,
        format!("From Google Calendar.\n\ntheseus-calendar:{}", key_of("w1"))
    );
    // The personal event links to its entry; the work one has no link.
    assert_eq!(
        evs[0].description,
        format!(
            "From Google Calendar.\n{LINK}\n\ntheseus-calendar:{}",
            key_of("p1")
        )
    );
    // A work event's body held its time and nothing else.
    let busy: Vec<serde_json::Value> = r
        .fake
        .event_bodies()
        .into_iter()
        .filter(|b| b["name"] == "Busy")
        .collect();
    assert_eq!(busy.len(), 1, "{busy:?}");
    let mut keys: Vec<&str> = busy[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "description",
            "entity_metadata",
            "entity_type",
            "name",
            "privacy_level",
            "scheduled_end_time",
            "scheduled_start_time"
        ]
    );
    // The personal event's words are in Discord, and nowhere of ours.
    let ours = r.everything_written();
    assert!(!ours.contains("Dinner") && !ours.contains("Rosa"), "{ours}");
    assert!(!ours.contains("eid="), "{ours}");

    // An edit in Google follows at the next pass, with no work-board change.
    let later = r.at(3 * HOUR);
    r.read(
        vec![
            event("p1", later, dinner()),
            event("w1", work_at, Face::Busy),
        ],
        true,
    );
    r.until("the edit", || {
        r.evs()
            .iter()
            .any(|e| e.name == DINNER && e.history == ["create", "edit"])
    })
    .await;
    assert_eq!(r.evs().len(), 2, "an edit, not a second event");
}

#[tokio::test]
async fn an_event_that_turns_to_work_is_edited_to_busy_in_every_field_then_goes() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let mut cx = r.cx(trust, told);
    let at = r.at(HOUR);
    r.read(vec![event("e1", at, dinner())], true);
    cx.pass().await;
    assert_eq!(r.evs()[0].name, DINNER);
    // Now an attendee from work was added: core judges it Busy.
    r.read(vec![event("e1", at, Face::Busy)], true);
    cx.pass().await;
    let e = &r.evs()[0];
    assert_eq!(
        (e.name.as_str(), e.location.as_str(), e.history.clone()),
        (
            "Busy",
            "Calendar",
            vec!["create".to_string(), "edit".to_string()]
        )
    );
    assert!(!e.description.contains("Dinner"), "{}", e.description);
    assert!(
        !e.description.contains("eid="),
        "no link on Busy: {}",
        e.description
    );
    let last = r.fake.event_bodies().pop().unwrap();
    assert_eq!(
        (&last["name"], &last["entity_metadata"]["location"]),
        (&serde_json::json!("Busy"), &serde_json::json!("Calendar"))
    );
    // Cancelled (or declined) in Google: its event goes.
    r.read(Vec::new(), true);
    cx.pass().await;
    assert!(r.evs().is_empty(), "{:?}", r.evs());
}

#[tokio::test]
async fn a_calendar_that_cannot_be_read_deletes_none_of_googles() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let mut cx = r.cx(trust, told);
    r.read(
        vec![
            event("a", r.at(HOUR), Face::Busy),
            event("b", r.at(2 * HOUR), dinner()),
        ],
        true,
    );
    cx.pass().await;
    assert_eq!(r.evs().len(), 2);
    r.read(Vec::new(), false);
    cx.pass().await;
    assert_eq!(r.evs().len(), 2, "a read that is not whole deletes nothing");
    // And what it no longer reads shows Busy: it may have turned to work.
    let mut faces: Vec<(String, String)> = r
        .evs()
        .iter()
        .map(|e| (e.name.clone(), e.location.clone()))
        .collect();
    faces.dedup();
    assert_eq!(faces, [("Busy".to_string(), "Calendar".to_string())]);
    r.read(Vec::new(), true);
    cx.pass().await;
    assert!(r.evs().is_empty());
}

#[tokio::test]
async fn a_restart_finds_googles_events_and_makes_none_twice() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    r.read(
        vec![
            event("a", r.at(HOUR), Face::Busy),
            event("b", r.at(2 * HOUR), dinner()),
        ],
        true,
    );
    r.cx(trust.clone(), told.clone()).pass().await;
    let made = r.evs();
    // The store lost the write that named them: the listing finds them.
    r.core
        .store
        .put_meta(
            "discord.calendar",
            &serde_json::json!({"guild": DEFAULT_GUILD, "entries": []}),
        )
        .unwrap();
    r.cx(trust, told).pass().await;
    let now = r.evs();
    assert_eq!(
        now.iter().map(|e| e.id).collect::<Vec<_>>(),
        made.iter().map(|e| e.id).collect::<Vec<_>>()
    );
    assert!(now.iter().all(|e| e.history == ["create"]), "{now:?}");
    // What the store keeps of them is a digest, never the words.
    let saved: serde_json::Value = r.core.store.get_meta("discord.calendar").unwrap().unwrap();
    let text = saved.to_string();
    assert!(
        !text.contains("Dinner") && !text.contains("Rosa") && !text.contains("Busy"),
        "{text}"
    );
    assert_eq!(saved["entries"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn google_off_takes_its_events_down_and_leaves_the_agendas() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let mut cx = r.cx(trust, told);
    r.read(vec![event("a", r.at(HOUR), Face::Busy)], true);
    let home = r.core.home().unwrap();
    r.core
        .kernel
        .create_wake(
            &home.execution_id,
            None,
            theseus_kernel::wake_owner::reminder(r.at(2 * HOUR), "stretch"),
            "the test",
        )
        .unwrap();
    // The work board's agenda takes the new wake a moment later.
    for _ in 0..100 {
        cx.pass().await;
        if r.evs().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(r.evs().len(), 2, "{:?}", r.evs());
    r.google(None);
    cx.pass().await;
    let names: Vec<String> = r.evs().iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, ["stretch"]);
}

#[tokio::test]
async fn a_guild_the_bindings_stop_trusting_has_the_events_taken_down() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let mut cx = r.cx(trust.clone(), told.clone());
    r.read(
        vec![
            event("a", r.at(HOUR), Face::Busy),
            event("b", r.at(2 * HOUR), dinner()),
        ],
        true,
    );
    cx.pass().await;
    assert_eq!(r.evs().len(), 2);
    trust.store(false, Ordering::SeqCst);
    cx.pass().await;
    assert!(r.evs().is_empty(), "{:?}", r.evs());
    let words = told.lock().unwrap().join("\n");
    assert!(
        words.contains("no longer one the bindings file trusts"),
        "{words}"
    );
    // And nothing more is written, though Google still has them.
    let before = r.fake.event_bodies().len();
    cx.pass().await;
    assert_eq!(r.fake.event_bodies().len(), before);
    assert!(r.evs().is_empty());
}

#[tokio::test]
async fn googles_cap_holds_the_soonest_and_zero_mirrors_none() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let events: Vec<Mirrored> = (0..45)
        .map(|n| event(&format!("e{n}"), r.at(HOUR + n * 60_000), Face::Busy))
        .collect();
    r.read(events, true);
    r.cx(trust.clone(), told.clone()).pass().await;
    assert_eq!(r.evs().len(), 40, "the default cap");
    let mut c = r.core.cfg.discord.calendar.clone();
    c.google_events = 0;
    let t = trust.clone();
    let mut zero = Cx::open(
        &r.core,
        &c,
        Default::default(),
        0,
        Arc::new(|_| {}),
        Arc::new(move || t.load(Ordering::SeqCst)),
    )
    .unwrap();
    zero.pass().await;
    assert!(r.evs().is_empty(), "0 mirrors none: {}", r.evs().len());
}

#[tokio::test]
async fn a_rate_limited_write_waits_discords_time_and_goes() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    r.fake.rate_limit_events(2);
    r.read(vec![event("a", r.at(HOUR), Face::Busy)], true);
    r.cx(trust, told.clone()).pass().await;
    assert_eq!(r.evs().len(), 1, "made after two waits");
    let limited = r
        .fake
        .event_requests()
        .iter()
        .filter(|s| s.outcome == "rate_limited")
        .count();
    assert_eq!(limited, 2);
    assert!(
        told.lock().unwrap().is_empty(),
        "{:?}",
        told.lock().unwrap()
    );
}

#[tokio::test]
async fn trust_lost_during_a_rate_limit_wait_sends_nothing_more() {
    let r = rig(false).await;
    let (_, told) = quiet();
    // Trusted for the pass's own ask, the write's and the first send's; not after.
    let asks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let a = asks.clone();
    let mut cx = Cx::open(
        &r.core,
        &r.core.cfg.discord.calendar,
        Default::default(),
        0,
        Arc::new(move |w: String| told.lock().unwrap().push(w)),
        Arc::new(move || a.fetch_add(1, Ordering::SeqCst) < 3),
    )
    .unwrap();
    r.fake.rate_limit_events(1);
    r.read(vec![event("a", r.at(HOUR), dinner())], true);
    cx.pass().await;
    assert!(r.evs().is_empty(), "{:?}", r.evs());
    assert_eq!(
        r.fake.event_bodies().len(),
        1,
        "the one refused send, and no retry"
    );
}

#[tokio::test]
async fn a_restart_into_a_guild_no_longer_trusted_takes_the_events_down() {
    let first = rig(false).await;
    let (trust, told) = quiet();
    first.read(
        vec![
            event("a", first.at(HOUR), Face::Busy),
            event("b", first.at(2 * HOUR), dinner()),
        ],
        true,
    );
    first.cx(trust, told).pass().await;
    assert_eq!(first.evs().len(), 2);
    let saved: serde_json::Value = first
        .core
        .store
        .get_meta("discord.calendar")
        .unwrap()
        .unwrap();
    first.stop();
    let sent = first.fake.event_bodies().len();
    let untrusted = bindings().replace("private = true\n", "");
    let model =
        |_: &std::path::Path, _| -> Arc<dyn Provider> { Arc::new(FakeProvider::scripted(vec![])) };
    let again = Rig::start_seeded(
        first.fake.clone(),
        model,
        &untrusted,
        &[],
        |cfg| {
            PACES
                .lock()
                .unwrap()
                .push((cfg.server.state_dir.clone(), FAST));
            GOOGLE
                .lock()
                .unwrap()
                .push((cfg.server.state_dir.clone(), None));
            cfg.discord.calendar.enabled = true;
            cfg.discord.calendar.guild = DEFAULT_GUILD.to_string();
        },
        move |core| core.store.put_meta("discord.calendar", &saved).unwrap(),
    )
    .await;
    again
        .until("the events taken down", || again.evs().is_empty())
        .await;
    assert_eq!(again.fake.event_bodies().len(), sent, "nothing was written");
}

/// The local midnight that begins `ms`'s day in the daemon's zone.
fn day_of(r: &Rig, ms: u64) -> u64 {
    let z = jiff::Timestamp::from_millisecond(ms as i64)
        .unwrap()
        .to_zoned(r.core.kernel.config().zone.clone())
        .start_of_day()
        .unwrap();
    z.timestamp().as_millisecond() as u64
}

/// The writes that reached the scheduled-events routes (listings left out).
fn writes(r: &Rig) -> usize {
    r.fake
        .event_requests()
        .iter()
        .filter(|s| s.method != "GET")
        .count()
}

fn made(r: &Rig, id: &str) -> usize {
    let mark = format!("theseus-calendar:{}", key_of(id));
    r.evs()
        .iter()
        .filter(|e| e.description.ends_with(&mark))
        .count()
}

#[tokio::test]
async fn one_week_by_whole_days_its_cap_kept_for_the_day_and_the_next_day_added_once() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let mut c = r.core.cfg.discord.calendar.clone();
    c.google_events = 3;
    let mut cx = Cx::open(
        &r.core,
        &c,
        Default::default(),
        0,
        Arc::new(move |w: String| told.lock().unwrap().push(w)),
        Arc::new(move || trust.load(Ordering::SeqCst)),
    )
    .unwrap();
    // A day two days on, so every time below is ahead of Discord's clock.
    let day = day_of(&r, r.at(60 * HOUR));
    let next = day_of(&r, day + 36 * HOUR);
    let mut events: Vec<Mirrored> = (1..=5)
        .map(|n| event(&format!("d{n}"), day + (8 + n) * HOUR, Face::Busy))
        .collect();
    events.push(event("n1", next + 9 * HOUR, dinner()));
    r.read(events, true);

    // 08:00: the day's soonest three, nothing of the next day (the cap).
    cx.pass_at(day + 8 * HOUR).await;
    let firsts: Vec<usize> = ["d1", "d2", "d3", "d4", "d5", "n1"]
        .iter()
        .map(|id| made(&r, id))
        .collect();
    assert_eq!(firsts, [1, 1, 1, 0, 0, 0]);
    let morning = writes(&r);
    assert_eq!(morning, 3);

    // 10:30: d1 is over and settled, d2 runs; d4 takes no slot.
    cx.pass_at(day + 10 * HOUR + 30 * 60_000).await;
    assert_eq!((made(&r, "d4"), made(&r, "d5")), (0, 0));
    let settled = writes(&r);
    assert!(settled > morning, "d1 settled");
    // A steady day writes nothing.
    cx.pass_at(day + 10 * HOUR + 45 * 60_000).await;
    assert_eq!(writes(&r), settled, "nothing changed between");
    // 20:00: d2 and d3 are over too; d4 and d5 never came in.
    cx.pass_at(day + 20 * HOUR).await;
    let evening = writes(&r);
    assert_eq!((made(&r, "d4"), made(&r, "d5")), (0, 0));

    // Just after midnight the window moves: the new day comes in, once.
    cx.pass_at(next + 60_000).await;
    assert_eq!(made(&r, "n1"), 1);
    let after_midnight = writes(&r);
    assert_eq!(after_midnight, evening + 1, "one create");
    cx.pass_at(next + 2 * 60_000).await;
    cx.pass_at(next + HOUR).await;
    assert_eq!(made(&r, "n1"), 1);
    assert_eq!(writes(&r), after_midnight, "no write after midnight's");
    // The yesterday's events left are never made: their time has passed.
    assert_eq!((made(&r, "d4"), made(&r, "d5")), (0, 0));
}

#[tokio::test]
async fn the_week_ends_at_the_seventh_local_midnight() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let mut cx = r.cx(trust, told);
    let day = day_of(&r, r.at(60 * HOUR));
    let last = day_of(&r, day + 6 * 24 * HOUR + 12 * HOUR);
    let end = day_of(&r, last + 36 * HOUR);
    r.read(
        vec![
            event("last", last + 22 * HOUR, Face::Busy),
            event("past-end", end + HOUR, Face::Busy),
        ],
        true,
    );
    cx.pass_at(day + HOUR).await;
    assert_eq!((made(&r, "last"), made(&r, "past-end")), (1, 0));
    // The next day, the window holds it.
    cx.pass_at(day_of(&r, day + 36 * HOUR) + HOUR).await;
    assert_eq!(made(&r, "past-end"), 1);
}

#[tokio::test]
async fn a_changed_link_is_an_edit_and_a_restart_does_not_write_it_again() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let mut cx = r.cx(trust.clone(), told.clone());
    let at = r.at(2 * HOUR);
    r.read(vec![event("p1", at, dinner())], true);
    cx.pass().await;
    let other = "https://calendar.example.test/event?eid=b3RoZXI";
    let moved = Face::Open {
        title: DINNER.into(),
        place: Some(CAFE.into()),
        link: Some(other.into()),
    };
    r.read(vec![event("p1", at, moved)], true);
    cx.pass().await;
    let e = &r.evs()[0];
    assert_eq!(e.history, ["create", "edit"]);
    assert_eq!(e.description.lines().nth(1), Some(other));
    // A new run lists the guild and finds the link there: no write.
    let before = writes(&r);
    let mut again = r.cx(trust, told);
    again.pass().await;
    again.pass().await;
    assert_eq!(writes(&r), before, "{:?}", r.fake.event_requests());
}

#[tokio::test]
async fn an_overnight_event_keeps_its_slot_for_the_day_after_it_ends() {
    let r = rig(false).await;
    let (trust, told) = quiet();
    let mut c = r.core.cfg.discord.calendar.clone();
    c.google_events = 1;
    let open = |trust: Arc<AtomicBool>, told: Arc<Mutex<Vec<String>>>| {
        Cx::open(
            &r.core,
            &c,
            Default::default(),
            0,
            Arc::new(move |w: String| told.lock().unwrap().push(w)),
            Arc::new(move || trust.load(Ordering::SeqCst)),
        )
        .unwrap()
    };
    let mut cx = open(trust.clone(), told.clone());
    let day = day_of(&r, r.at(60 * HOUR));
    let next = day_of(&r, day + 36 * HOUR);
    let after = day_of(&r, next + 36 * HOUR);
    // 23:00 to 01:00 across the midnight; 09:00 the next day; 09:00 the day after.
    let mut late = event("late", next - HOUR, Face::Busy);
    late.end_ms = next + HOUR;
    r.read(
        vec![
            late,
            event("nine", next + 9 * HOUR, Face::Busy),
            event("later", after + 9 * HOUR, Face::Busy),
        ],
        true,
    );

    // 22:30: the cap of one is the late event.
    cx.pass_at(next - 90 * 60_000).await;
    assert_eq!((made(&r, "late"), made(&r, "nine")), (1, 0));
    // After midnight it still stands, and holds the day's one slot.
    cx.pass_at(next + 60_000).await;
    assert_eq!(made(&r, "nine"), 0);
    // It ends at 01:00 and is settled; its slot stays taken for the day.
    cx.pass_at(next + 2 * HOUR).await;
    cx.pass_at(next + 3 * HOUR).await;
    assert_eq!(
        made(&r, "nine"),
        0,
        "an overnight event that ended frees no slot"
    );
    // A restart keeps the day as it was drawn.
    let mut again = open(trust, told);
    again.pass_at(next + 4 * HOUR).await;
    assert_eq!(made(&r, "nine"), 0, "nor after a restart");
    // The next midnight draws the day afresh.
    again.pass_at(after + 60_000).await;
    assert_eq!(made(&r, "later"), 1);
}

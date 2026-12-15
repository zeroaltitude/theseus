//! The guild calendar when Discord refuses a write (issue 129), through the
//! stand-in, which refuses as Discord does (400, 50035, an `errors` object
//! naming the field): one refused item is skipped and the pass goes on; the
//! warning names the operation, the item's key and the field, never a title,
//! place or link; a refusal is told once, a different one again; health says
//! it while it lasts and not after a pass that writes all it meant to; an
//! event under way is left as it shows (Discord begins it by itself, and the
//! stand-in refuses an edit to one under way, the likely cause of the live
//! 400), and goes when it turns to work; and an edit to Busy that is refused
//! deletes the event instead.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use theseus_core::google::mirror::{key_of, Face, MirrorRead, Mirrored};
use theseus_core::provider::{FakeProvider, Provider};
use theseus_sim::fake_discord::DEFAULT_GUILD;

use super::{guild, Rig, ANA, LAB};
use crate::runtime::calendar::{Cx, Pace, GOOGLE, PACES};

const FAST: Pace = Pace {
    debounce: Duration::from_millis(150),
    grace: Duration::from_millis(150),
    every: Duration::from_secs(3600),
    lead_ms: 0,
    google: Duration::from_secs(3600),
};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
/// A personal event's words: shown in Discord, and never in a warning or health.
const DINNER: &str = "Dinner with the cousins";
const CAFE: &str = "Cafe Rosa";
const LINK: &str = "https://calendar.example.test/event?eid=ZGlubmVy";

fn bindings() -> String {
    format!(
        "guild_id = \"{DEFAULT_GUILD}\"\nprivate = true\n\
         [[channel]]\nid = \"{LAB}\"\nname = \"lab\"\nusers = [\"{ANA}\"]\nmention_only = false\n\
         [[dm]]\nuser = \"{ANA}\"\nname = \"ana\"\n"
    )
}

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

fn dinner() -> Face {
    Face::Open {
        title: DINNER.into(),
        place: Some(CAFE.into()),
        link: Some(LINK.into()),
    }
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

/// What a test's pass told, and what health's `calendar` said, in order.
#[derive(Clone, Default)]
struct Heard {
    told: Arc<Mutex<Vec<String>>>,
    health: Arc<Mutex<Vec<Option<String>>>>,
}

impl Heard {
    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().clone()
    }

    fn health(&self) -> Option<String> {
        self.health.lock().unwrap().last().cloned().flatten()
    }

    /// Nothing heard holds a personal event's words.
    fn clean(&self) {
        let all = format!("{:?} {:?}", self.told(), self.health.lock().unwrap());
        for w in ["Dinner", "cousins", "Rosa", "eid=", "example.test"] {
            assert!(!all.contains(w), "{w} in {all}");
        }
    }
}

impl Rig {
    fn google_reads(&self, events: Vec<Mirrored>) {
        let dir = self.core.cfg.server.state_dir.clone();
        let mut g = GOOGLE.lock().unwrap();
        g.retain(|(d, _)| *d != dir);
        g.push((
            dir,
            Some(MirrorRead {
                events,
                whole: true,
            }),
        ));
    }

    fn cx_heard(&self, heard: &Heard) -> Cx {
        let told = Arc::clone(&heard.told);
        let health = Arc::clone(&heard.health);
        let trust = Arc::new(AtomicBool::new(true));
        Cx::open(
            &self.core,
            &self.core.cfg.discord.calendar,
            Default::default(),
            0,
            Arc::new(move |w: String| told.lock().unwrap().push(w)),
            Arc::new(move || trust.load(Ordering::SeqCst)),
        )
        .unwrap()
        .with_health(Arc::new(move |h| health.lock().unwrap().push(h)))
    }

    fn shows(&self, id: &str) -> bool {
        let mark = format!("theseus-calendar:{}", key_of(id));
        self.fake
            .events()
            .iter()
            .any(|e| e.status < 3 && e.description.ends_with(&mark))
    }

    /// The writes the stand-in refused as a bad form.
    fn forms_refused(&self) -> usize {
        self.fake
            .event_requests()
            .iter()
            .filter(|s| s.outcome == "invalid")
            .count()
    }
}

#[tokio::test]
async fn one_refused_write_skips_its_item_and_the_pass_goes_on() {
    let r = rig(false).await;
    let heard = Heard::default();
    let mut cx = r.cx_heard(&heard);
    let now = r.core.kernel.now_ms();
    r.google_reads(vec![
        event("a", now + HOUR, Face::Busy),
        event("b", now + 2 * HOUR, dinner()),
        event("c", now + 3 * HOUR, Face::Busy),
    ]);
    r.fake
        .refuse_writes_named(DINNER, "entity_metadata.location", "BASE_TYPE_MAX_LENGTH");
    cx.pass_at(now).await;
    // The one after the refused one is made too: the pass went on.
    assert_eq!(
        (r.shows("a"), r.shows("b"), r.shows("c")),
        (true, false, true)
    );
    let told = heard.told();
    assert_eq!(told.len(), 1, "{told:?}");
    let b = key_of("b");
    assert!(
        told[0].starts_with(&format!(
            "create of {b}: Discord answered 400 (50035): Invalid Form Body; it named \
             entity_metadata.location (BASE_TYPE_MAX_LENGTH)"
        )),
        "{}",
        told[0]
    );
    assert_eq!(
        heard.health().as_deref(),
        Some(
            format!(
                "refused by Discord: create {b}: entity_metadata.location (BASE_TYPE_MAX_LENGTH)"
            )
            .as_str()
        )
    );

    // The next pass tries it once more, and does not tell it again.
    cx.pass_at(now + MINUTE).await;
    assert_eq!(r.forms_refused(), 2, "one try a pass");
    assert_eq!(heard.told().len(), 1);
    assert!(heard.health().is_some(), "still said while it lasts");

    // A different refusal of the same item is told.
    r.fake.accept_writes();
    r.fake
        .refuse_writes_named(DINNER, "name", "BASE_TYPE_BAD_LENGTH");
    cx.pass_at(now + 2 * MINUTE).await;
    let told = heard.told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[1].contains("it named name (BASE_TYPE_BAD_LENGTH)"),
        "{}",
        told[1]
    );

    // Accepted: made, and health has nothing more to say.
    r.fake.accept_writes();
    cx.pass_at(now + 3 * MINUTE).await;
    assert!(r.shows("b"));
    assert_eq!(heard.health(), None);
    assert_eq!(heard.told().len(), 2);
    heard.clean();
}

#[tokio::test]
async fn an_event_under_way_is_left_as_it_shows_and_goes_when_it_turns_to_work() {
    let r = rig(false).await;
    let heard = Heard::default();
    let mut cx = r.cx_heard(&heard);
    // Discord refuses an edit to an event under way (the hypothesis).
    r.fake.refuse_edits_under_way(true);
    let now = r.core.kernel.now_ms();
    let (p, q, l) = (now + HOUR, now + HOUR + 5 * MINUTE, now + HOUR + 6 * MINUTE);
    r.google_reads(vec![
        event("p", p, dinner()),
        event("q", q, dinner()),
        event("l", l, dinner()),
    ]);
    cx.pass_at(now).await;
    assert!(r.shows("p") && r.shows("q") && r.shows("l"));
    let before = r.fake.event_bodies().len();
    let creates = || {
        r.fake
            .event_requests()
            .iter()
            .filter(|s| s.method == "POST")
            .count()
    };
    let made = creates();

    // All under way; Discord began them by itself.
    let t = l + 10 * MINUTE;
    r.fake.begin_due(t);
    // p turned to work; q was renamed and moved to a new place; l runs an
    // hour longer.
    let supper = Face::Open {
        title: "Supper".into(),
        place: Some("Home".into()),
        link: None,
    };
    let mut longer = event("l", l, dinner());
    longer.end_ms += HOUR;
    r.google_reads(vec![
        event("p", p, Face::Busy),
        event("q", q, supper),
        longer,
    ]);
    cx.pass_at(t).await;
    // p's edit to Busy was tried, refused, and p deleted instead: it does
    // not go on showing the title. q was sent nothing and shows as it was.
    // l's new end was tried without its start, and refused.
    assert!(!r.shows("p"), "{:?}", r.fake.events());
    assert!(r.shows("q") && r.shows("l"));
    let bodies = r.fake.event_bodies();
    assert_eq!(bodies.len(), before + 2, "p's edit to Busy and l's new end");
    assert_eq!(bodies[before]["name"], "Busy");
    for sent in &bodies[before..] {
        assert!(sent.get("scheduled_start_time").is_none(), "{sent}");
    }
    assert_eq!(r.forms_refused(), 2);
    let told = heard.told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told[0].starts_with(&format!("edit of {}: ", key_of("p")))
            && told[0].contains("scheduled_start_time (GUILD_SCHEDULED_EVENT_SCHEDULE_PAST)")
            && told[0].contains("deleted instead"),
        "{}",
        told[0]
    );
    assert!(
        told[1].starts_with(&format!("edit of {}: ", key_of("l"))),
        "{}",
        told[1]
    );
    assert!(heard.health().is_some());

    // At l's old end Discord ends it; the pass settles it and makes nothing
    // again with its start passed. Nothing more is told, and health clears.
    let old_end = l + HOUR;
    r.fake.begin_due(old_end);
    cx.pass_at(old_end + MINUTE).await;
    assert!(!r.shows("l"));
    assert_eq!(creates(), made, "no create with a start passed");
    assert_eq!(heard.told().len(), 2);
    cx.pass_at(old_end + 2 * MINUTE).await;
    assert_eq!(creates(), made);
    assert_eq!(heard.health(), None, "{:?}", heard.health());
    heard.clean();
}

#[tokio::test]
async fn a_refused_edit_to_busy_deletes_the_event_instead() {
    let r = rig(false).await;
    let heard = Heard::default();
    let mut cx = r.cx_heard(&heard);
    let now = r.core.kernel.now_ms();
    r.google_reads(vec![event("p", now + HOUR, dinner())]);
    cx.pass_at(now).await;
    assert!(r.shows("p"));
    r.fake.refuse_writes_named(
        "Busy",
        "scheduled_end_time",
        "GUILD_SCHEDULED_EVENT_SCHEDULE_PAST",
    );
    r.google_reads(vec![event("p", now + HOUR, Face::Busy)]);
    cx.pass_at(now + MINUTE).await;
    assert!(!r.shows("p"), "it does not go on showing the title");
    let told = heard.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(&format!("edit of {}: ", key_of("p")))
            && told[0].contains("deleted instead"),
        "{}",
        told[0]
    );
    heard.clean();
}

#[tokio::test]
async fn health_says_the_calendars_trouble_while_it_lasts() {
    let r = rig(true).await;
    let home = r.core.home().unwrap();
    let remind = |ahead: u64, note: &str| {
        r.core
            .kernel
            .create_wake(
                &home.execution_id,
                None,
                theseus_kernel::wake_owner::reminder(r.core.kernel.now_ms() + ahead, note),
                "the test",
            )
            .unwrap()
            .wake
            .id
    };
    let calendar = || {
        r.core
            .bindings
            .all()
            .first()
            .and_then(|b| b.calendar.clone())
    };
    r.fake.refuse_writes_named(
        "stretch",
        "scheduled_end_time",
        "GUILD_SCHEDULED_EVENT_SCHEDULE_PAST",
    );
    let wake = remind(HOUR, "stretch");
    remind(2 * HOUR, "walk");
    r.until("the refusal in health, and the other made", || {
        calendar().is_some_and(|c| c.contains(&format!("create {wake}#0: scheduled_end_time")))
            && r.fake.events().iter().any(|e| e.name == "walk")
    })
    .await;
    // Accepted, the next pass (on a change) makes it and health clears.
    r.fake.accept_writes();
    remind(3 * HOUR, "drink water");
    r.until("made, and health clear", || {
        calendar().is_none() && r.fake.events().iter().any(|e| e.name == "stretch")
    })
    .await;
    assert_eq!(r.ledger("discord.error").len(), 1, "told once");
}

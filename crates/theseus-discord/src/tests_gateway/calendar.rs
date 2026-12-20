//! The guild calendar (theseus-4zc4d) through the stand-in's scheduled-event
//! routes: a reminder, a routine's run and a milestone's verb become events;
//! a moved item edits its event, a cancelled one deletes it, a passed one is
//! settled; the soonest ten stand and the eleventh waits; a restart finds its
//! events again and makes no duplicate; off, not one request is made; and a
//! private title never reaches a guild the bindings file does not trust. And
//! `work` (issue 138): health says it, a guild not trusted gets nothing with
//! `open` either, and a change of it rewrites the Google work events standing,
//! both ways.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use theseus_core::config::calendar::Work;
use theseus_core::google::mirror::{key_of, Face, MirrorRead, Mirrored};
use theseus_core::provider::{FakeProvider, Provider};
use theseus_sim::fake_discord::{FakeEvent, APP_ID, DEFAULT_GUILD};

use super::{guild, Rig, ANA, LAB};
use crate::runtime::calendar::{Cx, Pace, GOOGLE, GOOGLE_OPEN, PACES};

/// Quick, so a test need not wait ten minutes.
const FAST: Pace = Pace {
    debounce: Duration::from_millis(150),
    grace: Duration::from_millis(150),
    every: Duration::from_secs(3600),
    lead_ms: 0,
    // No Google here (`calendar_google.rs` has it): no extra passes.
    google: Duration::from_secs(3600),
};

/// Ana's guild, which the bindings file trusts or not, with `#lab` bound.
fn bindings(trusted: bool) -> String {
    format!(
        "guild_id = \"{DEFAULT_GUILD}\"\n{}\
         [[channel]]\nid = \"{LAB}\"\nname = \"lab\"\nusers = [\"{ANA}\"]\nmention_only = false\n\
         [[dm]]\nuser = \"{ANA}\"\nname = \"ana\"\n",
        if trusted { "private = true\n" } else { "" }
    )
}

async fn rig(on: bool, trusted: bool) -> Rig {
    rig_work(on, trusted, Work::Busy).await
}

/// The rig with `[discord.calendar] work` set.
async fn rig_work(on: bool, trusted: bool, work: Work) -> Rig {
    let model =
        |_: &std::path::Path, _| -> Arc<dyn Provider> { Arc::new(FakeProvider::scripted(vec![])) };
    Rig::start_tweaked(model, guild(true), &bindings(trusted), &[], move |cfg| {
        PACES
            .lock()
            .unwrap()
            .push((cfg.server.state_dir.clone(), FAST));
        cfg.discord.calendar.enabled = on;
        cfg.discord.calendar.guild = DEFAULT_GUILD.to_string();
        cfg.discord.calendar.work = work;
    })
    .await
}

impl Rig {
    /// A reminder in Home, `ahead_ms` from now; its wake id.
    fn remind(&self, ahead_ms: u64, note: &str) -> String {
        let home = self.core.home().unwrap();
        let due = self.core.kernel.now_ms() + ahead_ms;
        self.core
            .kernel
            .create_wake(
                &home.execution_id,
                None,
                theseus_kernel::wake_owner::reminder(due, note),
                "the test",
            )
            .unwrap()
            .wake
            .id
    }

    fn events(&self) -> Vec<FakeEvent> {
        self.fake.events()
    }

    fn open_events(&self) -> Vec<FakeEvent> {
        self.events().into_iter().filter(|e| e.status < 3).collect()
    }
}

const HOUR: u64 = 3_600_000;

#[tokio::test]
async fn a_reminder_becomes_an_event_that_moves_settles_and_goes() {
    let r = rig(true, true).await;
    let wake = r.remind(HOUR, "stretch");
    r.until("the event", || r.events().len() == 1).await;
    let e = &r.events()[0];
    assert_eq!(
        (e.name.as_str(), e.location.as_str(), e.status),
        ("stretch", "Theseus", 1)
    );
    assert!(
        e.description
            .ends_with(&format!("theseus-calendar:{wake}#0")),
        "{}",
        e.description
    );
    assert_eq!(e.history, ["create"]);

    // Moved: the wake is snoozed, and the same event is edited, not remade.
    let home = r.core.home().unwrap();
    let before = r.events()[0].starts.clone();
    r.core
        .kernel
        .snooze_wake(
            &home.execution_id,
            &wake,
            r.core.kernel.now_ms() + 2 * HOUR,
            false,
            "the test",
        )
        .unwrap();
    r.until("the edit", || r.events()[0].starts != before).await;
    assert_eq!(r.events().len(), 1, "an edit, not a second event");
    assert_eq!(r.events()[0].history, ["create", "edit"]);

    // Cancelled: the event goes.
    r.core
        .kernel
        .cancel_wake(&home.execution_id, &wake, "the test")
        .unwrap();
    r.until("the delete", || r.events().is_empty()).await;
    assert!(r
        .fake
        .event_requests()
        .iter()
        .any(|s| s.method == "DELETE" && s.outcome == "deleted"));

    // Passed: a reminder due in a moment is made, fires, and its event is
    // completed (started first: Discord moves a status only forward).
    r.remind(600, "stand up");
    r.until("settled", || {
        r.events()
            .iter()
            .any(|e| e.name == "stand up" && e.status == 3)
    })
    .await;
    let done = r
        .events()
        .into_iter()
        .find(|e| e.name == "stand up")
        .unwrap();
    assert_eq!(done.history, ["create", "status:2", "status:3"]);
    // And the store forgot it: the pass saves after the settle's PATCH, so
    // the event can read settled a moment before the store is written.
    r.until("the store forgot it", || {
        let saved: Option<serde_json::Value> = r.core.store.get_meta("discord.calendar").unwrap();
        saved.is_some_and(|s| s["entries"] == json!([]))
    })
    .await;
}

#[tokio::test]
async fn the_soonest_ten_stand_and_the_eleventh_waits_for_a_place() {
    let r = rig(true, true).await;
    let ids: Vec<String> = (0..11)
        .map(|n| r.remind(HOUR + n * 60_000, &format!("item {n}")))
        .collect();
    r.until("ten events", || r.events().len() == 10).await;
    // Give a pass the chance to make an eleventh, as a bug would.
    tokio::time::sleep(Duration::from_millis(600)).await;
    let names: Vec<String> = r.events().iter().map(|e| e.name.clone()).collect();
    assert_eq!(names.len(), 10, "{names:?}");
    assert!(!names.contains(&"item 10".to_string()), "{names:?}");

    // One goes; the eleventh takes its place.
    let home = r.core.home().unwrap();
    r.core
        .kernel
        .cancel_wake(&home.execution_id, &ids[0], "the test")
        .unwrap();
    r.until("the eleventh", || {
        r.events().iter().any(|e| e.name == "item 10")
    })
    .await;
    assert_eq!(r.open_events().len(), 10);
}

#[tokio::test]
async fn a_restart_finds_its_events_by_the_store_and_by_their_marker() {
    let r = rig(true, true).await;
    r.remind(HOUR, "water the plants");
    r.remind(2 * HOUR, "call the dentist");
    r.until("two events", || r.events().len() == 2).await;
    let made = r.events();

    // A restart: a fresh context over the same store and guild.
    let c = &r.core.cfg.discord.calendar;
    let again = || {
        crate::runtime::calendar::Cx::open(
            &r.core,
            c,
            Default::default(),
            0,
            Arc::new(|_| {}),
            Arc::new(|| true),
        )
        .unwrap()
    };
    let mut cx = again();
    cx.pass().await;
    assert_eq!(r.events().len(), 2, "no duplicate after a restart");

    // The write that named the events lost: the guild's own listing does.
    r.core
        .store
        .put_meta(
            "discord.calendar",
            &json!({"guild": c.guild, "entries": []}),
        )
        .unwrap();
    let mut cx = again();
    cx.pass().await;
    let now = r.events();
    assert_eq!(now.len(), 2, "no duplicate when the store forgot: {now:?}");
    assert_eq!(
        now.iter().map(|e| e.id).collect::<Vec<_>>(),
        made.iter().map(|e| e.id).collect::<Vec<_>>()
    );
    assert!(
        now.iter().all(|e| e.history == ["create"]),
        "nothing was edited either: {now:?}"
    );
}

#[tokio::test]
async fn off_not_one_request_is_made() {
    let r = rig(false, true).await;
    r.remind(HOUR, "stretch");
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        r.fake.event_requests().is_empty(),
        "{:?}",
        r.fake.event_requests()
    );
    assert!(r.events().is_empty());
    // The same wait with it on, so the wait above is proven long enough.
    let on = rig(true, true).await;
    on.remind(HOUR, "stretch");
    on.until("an event", || !on.events().is_empty()).await;
}

#[tokio::test]
async fn a_guild_the_bindings_file_does_not_trust_gets_nothing_and_health_says_why() {
    let r = rig(true, false).await;
    r.remind(HOUR, "call the plumber about the invoice");
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        r.fake.event_requests().is_empty(),
        "{:?}",
        r.fake.event_requests()
    );
    assert!(r.events().is_empty());
    let err = r
        .core
        .bindings
        .all()
        .first()
        .and_then(|b| b.last_error.clone())
        .unwrap_or_default();
    assert!(
        err.contains("calendar") && err.contains("not one the bindings file trusts"),
        "{err}"
    );
}

#[tokio::test]
async fn a_title_with_money_is_named_neutrally() {
    let r = rig(true, true).await;
    r.remind(HOUR, "pay the $400 invoice");
    r.until("the event", || r.events().len() == 1).await;
    assert_eq!(r.events()[0].name, "Theseus · reminder");
    assert!(!r.events()[0].description.contains("invoice"));
}

#[tokio::test]
async fn a_full_guild_is_told_once_and_the_rest_wait() {
    let r = rig(true, true).await;
    r.fake.set_event_limit(2);
    for n in 0..3 {
        r.remind(HOUR + n * 60_000, &format!("item {n}"));
    }
    r.until("two events and a word in health", || {
        r.events().len() == 2
            && r.core
                .bindings
                .all()
                .first()
                .is_some_and(|b| b.last_error.as_deref().is_some_and(|e| e.contains("full")))
    })
    .await;
    let creates = r
        .fake
        .event_requests()
        .iter()
        .filter(|s| s.outcome == "limit")
        .count();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(r.events().len(), 2);
    // Told once, though it was refused again at later passes.
    assert_eq!(
        r.ledger("discord.error").len(),
        1,
        "after {creates} refusals"
    );
}

#[tokio::test]
async fn a_bot_without_manage_events_is_told_once_and_stops() {
    let r = rig(true, true).await;
    r.fake.refuse_events(true);
    r.remind(HOUR, "stretch");
    r.until("the refusal in health", || {
        r.core.bindings.all().first().is_some_and(|b| {
            b.last_error
                .as_deref()
                .is_some_and(|e| e.contains("Manage Events"))
        })
    })
    .await;
    assert!(r.events().is_empty());
    assert_eq!(r.ledger("discord.error").len(), 1);
}

/// The 403 line in health gives the grant link for the calendar's guild (issue 141): the
/// application's id, the guild preselected, and the full set with the events permissions.
#[tokio::test]
async fn a_403_gives_the_grant_link_for_the_calendars_guild() {
    let r = rig(true, true).await;
    r.fake.refuse_events(true);
    r.remind(HOUR, "stretch");
    let link = format!(
        "grant it with https://discord.com/oauth2/authorize?client_id={APP_ID}\
         &scope=bot+applications.commands&permissions=17927462046800\
         &guild_id={DEFAULT_GUILD}&disable_guild_select=true"
    );
    r.until("the grant link in health", || {
        r.core.bindings.all().first().is_some_and(|b| {
            b.last_error
                .as_deref()
                .is_some_and(|e| e.contains("Manage Events") && e.contains(&link))
        })
    })
    .await;
    assert!(r.events().is_empty());
}

/// Health says when the calendar's last pass ran and what it did (issue 141): created, then
/// edited with the other unchanged; and a pass put off by Discord's rate limit says so, with
/// the last pass that ran.
#[tokio::test]
async fn health_says_the_calendars_last_pass_and_one_put_off() {
    let r = rig(true, true).await;
    let pass = || {
        r.core
            .bindings
            .all()
            .first()
            .and_then(|b| b.calendar_pass.clone())
            .unwrap_or_default()
    };
    let first = r.remind(HOUR, "stretch");
    r.remind(2 * HOUR, "water the plants");
    // One pass for both, or one each: the second then leaves the first unchanged.
    r.until("two created", || {
        let p = pass();
        r.events().len() == 2
            && (p.contains(": 2 created, 0 edited, 0 deleted, 0 unchanged")
                || p.contains(": 1 created, 0 edited, 0 deleted, 1 unchanged"))
    })
    .await;
    assert!(pass().starts_with("last pass "), "{}", pass());
    let home = r.core.home().unwrap();
    r.core
        .kernel
        .snooze_wake(
            &home.execution_id,
            &first,
            r.core.kernel.now_ms() + 3 * HOUR,
            false,
            "the test",
        )
        .unwrap();
    r.until("one edited, one unchanged", || {
        pass().contains(": 0 created, 1 edited, 0 deleted, 1 unchanged")
    })
    .await;
    let ran = pass();
    // Three 429s: the write and its two tries again; the pass is put off.
    r.fake.rate_limit_events(3);
    r.remind(4 * HOUR, "call the dentist");
    r.until("a pass put off", || pass().starts_with("a pass put off "))
        .await;
    let off = pass();
    assert!(
        off.contains(": Discord did not answer the create (429); the next pass tries again; ")
            && off.ends_with(&ran),
        "{off}"
    );
    assert_eq!(r.events().len(), 2, "nothing made while it was put off");
}

#[tokio::test]
async fn a_routine_runs_as_an_event() {
    use crate::rpc_client::RpcClient;
    use theseus_core::approval::{Client, Surface};

    let r = rig(true, true).await;
    let (rpc, _n) = RpcClient::connect(r.core.clone(), Client::new("test", Surface::Cli));
    let made: Result<serde_json::Value, _> = rpc
        .call(
            "routine.create",
            json!({"title": "hourly sweep", "schedule": "every 1h", "brief": "look around"}),
        )
        .await;
    made.expect("a routine");
    r.until("the run's event", || {
        r.events().iter().any(|e| e.name == "hourly sweep")
    })
    .await;
    let e = r
        .events()
        .into_iter()
        .find(|e| e.name == "hourly sweep")
        .unwrap();
    assert!(
        e.description.starts_with("A Theseus routine."),
        "{}",
        e.description
    );
}

#[tokio::test]
async fn a_shared_places_reminder_is_named_neutrally_and_a_private_ones_by_title() {
    // `#lab` is bound shared here: the guild is trusted, its channel says
    // `private = false`.
    let model =
        |_: &std::path::Path, _| -> Arc<dyn Provider> { Arc::new(FakeProvider::scripted(vec![])) };
    let b = bindings(true).replace(
        "mention_only = false\n",
        "mention_only = false\nprivate = false\n",
    );
    let r = Rig::start_tweaked(model, guild(true), &b, &[], |cfg| {
        PACES
            .lock()
            .unwrap()
            .push((cfg.server.state_dir.clone(), FAST));
        cfg.discord.calendar.enabled = true;
        cfg.discord.calendar.guild = DEFAULT_GUILD.to_string();
    })
    .await;
    r.say((ANA, "ana"), Some(LAB), "hello");
    r.until("lab's session", || {
        r.core
            .outbox
            .place_session(&format!("channel:{LAB}"))
            .ok()
            .flatten()
            .is_some()
    })
    .await;
    let sid = r
        .core
        .outbox
        .place_session(&format!("channel:{LAB}"))
        .unwrap()
        .unwrap();
    let exe = r
        .core
        .store
        .get_session::<theseus_core::session::SessionRecord>(&sid)
        .unwrap()
        .unwrap()
        .execution_id
        .unwrap();
    let due = r.core.kernel.now_ms() + HOUR;
    r.core
        .kernel
        .create_wake(
            &exe,
            None,
            theseus_kernel::wake_owner::reminder(due, "secret errand"),
            "the test",
        )
        .unwrap();
    r.remind(2 * HOUR, "open errand");
    r.until("both events", || r.events().len() == 2).await;
    let names: Vec<String> = r.events().iter().map(|e| e.name.clone()).collect();
    assert!(
        names.contains(&"Theseus · reminder".to_string()),
        "{names:?}"
    );
    assert!(names.contains(&"open errand".to_string()), "{names:?}");
    assert!(!names.iter().any(|n| n.contains("secret")), "{names:?}");
}

#[tokio::test]
async fn calendar_event_masks_before_the_name_cut() {
    let r = rig(true, true).await;
    let value = "vault-token-4c8e1f7a92b3";
    r.core.secrets.hold(
        "calendar_token",
        theseus_core::secrets::Secret::new(value.into()),
    );
    r.remind(HOUR, &format!("{}{}", "x".repeat(90), value));
    r.until("the masked event", || r.events().len() == 1).await;
    let name = &r.events()[0].name;
    assert!(!name.contains("vault"), "{name}");
    assert!(name.contains("[redact"), "{name}");
}

/// A Google event of an hour from `start_ms`, showing `face`.
fn gcal(id: &str, start_ms: u64, face: Face) -> Mirrored {
    Mirrored {
        key: key_of(id),
        start_ms,
        end_ms: start_ms + HOUR,
        all_day: false,
        face,
    }
}

/// A work event's face with `work = "open"`: as a personal one's.
fn standup(n: u32) -> Face {
    Face::Open {
        title: format!("Standup {n}"),
        place: Some(format!("Room {n}")),
        link: Some(format!("https://calendar.example.test/event?eid=c3t{n}")),
    }
}

impl Rig {
    /// What the test's Google answers a pass with `busy`, and one with `open`.
    fn google_by_work(&self, busy: Vec<Mirrored>, open: Vec<Mirrored>) {
        let dir = self.core.cfg.server.state_dir.clone();
        for (table, events) in [(&GOOGLE, busy), (&GOOGLE_OPEN, open)] {
            let mut g = table.lock().unwrap();
            g.retain(|(d, _)| *d != dir);
            g.push((
                dir.clone(),
                Some(MirrorRead {
                    events,
                    whole: true,
                }),
            ));
        }
    }

    /// A pass's context as a start with `work` makes it, over the store's
    /// saved entries.
    fn cx_work(&self, work: Work) -> Cx {
        let mut c = self.core.cfg.discord.calendar.clone();
        c.work = work;
        Cx::open(
            &self.core,
            &c,
            Default::default(),
            0,
            Arc::new(|_| {}),
            Arc::new(|| true),
        )
        .unwrap()
    }

    fn by_name(&self, name: &str) -> FakeEvent {
        self.events()
            .into_iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name}: {:?}", self.events()))
    }
}

#[tokio::test]
async fn health_says_what_a_work_event_shows() {
    for (work, word) in [(Work::Busy, "busy"), (Work::Open, "open")] {
        let r = rig_work(true, true, work).await;
        r.until("the calendar's work in health", || {
            r.core
                .bindings
                .all()
                .first()
                .is_some_and(|b| b.calendar_work.as_deref() == Some(word))
        })
        .await;
    }
    // Off, it says nothing.
    let off = rig_work(false, true, Work::Open).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(off
        .core
        .bindings
        .all()
        .iter()
        .all(|b| b.calendar_work.is_none()));
}

#[tokio::test]
async fn open_changes_nothing_about_a_guild_the_bindings_file_does_not_trust() {
    let r = rig_work(true, false, Work::Open).await;
    let at = r.core.kernel.now_ms() + HOUR;
    r.google_by_work(
        vec![gcal("w1", at, Face::Busy)],
        vec![gcal("w1", at, standup(1))],
    );
    r.remind(HOUR, "stretch");
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        r.fake.event_requests().is_empty(),
        "{:?}",
        r.fake.event_requests()
    );
    assert!(r.events().is_empty());
    let err = r
        .core
        .bindings
        .all()
        .first()
        .and_then(|b| b.last_error.clone())
        .unwrap_or_default();
    assert!(err.contains("not one the bindings file trusts"), "{err}");
}

/// A change of `work` rewrites what stands (issue 138): a pass with `busy`,
/// then a start with `open` over the same saved entries edits every work
/// event ahead to its title, place and link, and a start with `busy` again
/// edits each back to Busy with no link. A work event under way keeps Busy
/// when the setting turns to `open` (an event under way is edited only to
/// show less), and a personal event is not touched.
#[tokio::test]
async fn a_change_of_work_rewrites_the_work_events_standing_both_ways() {
    let r = rig(false, true).await;
    let now = r.core.kernel.now_ms();
    let (w1, w2, soon) = (now + 2 * HOUR, now + 3 * HOUR, now + 20 * 60_000);
    let dinner = Face::Open {
        title: "Dinner".into(),
        place: Some("Home".into()),
        link: None,
    };
    let busy = vec![
        gcal("w1", w1, Face::Busy),
        gcal("w2", w2, Face::Busy),
        gcal("soon", soon, Face::Busy),
        gcal("p1", now + 4 * HOUR, dinner.clone()),
    ];
    let open = vec![
        gcal("w1", w1, standup(1)),
        gcal("w2", w2, standup(2)),
        gcal("soon", soon, standup(3)),
        gcal("p1", now + 4 * HOUR, dinner),
    ];
    r.google_by_work(busy, open);

    // Busy, the default: every work event shows Busy at "Calendar".
    r.cx_work(Work::Busy).pass().await;
    let evs = r.events();
    assert_eq!(evs.len(), 4, "{evs:?}");
    assert_eq!(evs.iter().filter(|e| e.name == "Busy").count(), 3);
    assert!(evs
        .iter()
        .filter(|e| e.name == "Busy")
        .all(|e| e.location == "Calendar" && !e.description.contains("https://")));

    // A start with `open`, half an hour on: "soon" is under way.
    let later = now + 30 * 60_000;
    r.cx_work(Work::Open).pass_at(later).await;
    for (n, id) in [(1, "w1"), (2, "w2")] {
        let e = r.by_name(&format!("Standup {n}"));
        assert_eq!(e.location, format!("Room {n}"));
        assert_eq!(
            e.description,
            format!(
                "From Google Calendar.\nhttps://calendar.example.test/event?eid=c3t{n}\n\n\
                 theseus-calendar:{}",
                key_of(id)
            )
        );
        assert_eq!(e.history, ["create", "edit"], "edited, not made again");
    }
    let under_way = r.by_name("Busy");
    assert_eq!(under_way.history, ["create"], "under way: it keeps Busy");
    assert_eq!(r.by_name("Dinner").history, ["create"]);
    assert_eq!(r.events().len(), 4);

    // And back to `busy`: each is Busy again, and its link is gone.
    r.cx_work(Work::Busy).pass_at(later).await;
    let evs = r.events();
    assert_eq!(evs.len(), 4, "{evs:?}");
    for e in evs.iter().filter(|e| e.name != "Dinner") {
        assert_eq!((e.name.as_str(), e.location.as_str()), ("Busy", "Calendar"));
        assert!(!e.description.contains("https://"), "{}", e.description);
        assert!(!e.description.contains("Standup"), "{}", e.description);
    }
    let rewritten = evs
        .iter()
        .filter(|e| e.history == ["create", "edit", "edit"])
        .count();
    assert_eq!(rewritten, 2, "{evs:?}");
    assert_eq!(r.by_name("Dinner").history, ["create"]);
}

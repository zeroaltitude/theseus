//! The morning note (theseus-batvg.6; issues 157 and 167), against the loopback
//! fake: the unread mail that matters and the drafts waiting, which a model
//! words; and the day (his meetings, his tasks, what Theseus does about each),
//! which the daemon says itself, to his direct messages alone. Each test asks at
//! a time it names.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_google::fake::gmail::MsgSpec;
use theseus_google::fake::{Fake, Reply, REFRESH_TOKEN};
use theseus_protocol::Initiative;

use super::tests::{board, config, ledgered};
use crate::config::PersonaConfig;
use crate::places::BoundPlace;
use crate::provider::{FakeProvider, Scripted};
use crate::store::Store;
use crate::test_support::{rows_100k as rows, until_within as until};
use crate::{Config, Core};

const EVENTS_PATH: &str = "/calendar/v3/calendars/primary/events";
const OWNER: u64 = 271_828_182_845_904_523;
const SAID: &str = "Your day is laid out.";

struct Morning {
    core: Arc<Core>,
    fake: Fake,
    model: Arc<FakeProvider>,
    _dir: tempfile::TempDir,
}

/// A core with `[google]` at a fake, a persona that speaks the morning note,
/// the owner's DM bound, and `tweak` on the config; `google` off builds it with
/// no `[google]` at all.
async fn rig(google: bool, script: Vec<Scripted>, tweak: impl FnOnce(&mut Config)) -> Morning {
    rig_as(google, script, tweak, true).await
}

/// [`rig`], the config's load checks run only when `checked`: a test of the
/// run time's own floor builds a config the load refuses.
async fn rig_as(
    google: bool,
    script: Vec<Scripted>,
    tweak: impl FnOnce(&mut Config),
    checked: bool,
) -> Morning {
    let fake = Fake::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path(), &fake, "file:/tmp/unused-google-refresh-token");
    if !google {
        cfg.google = Default::default();
        cfg.secrets.remove("google_client");
        cfg.secrets.remove("google_refresh_token");
    }
    // The account is a consumer one here: its own calendar (the fake lists the
    // account, of a domain the default rule counts as a workplace's) is not
    // sensitive. The calendar tests below mark one sensitive themselves.
    cfg.google.sensitive_domains = Some(Vec::new());
    cfg.initiative.morning_hour = 0;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.personas.insert(
        "ondine".into(),
        PersonaConfig {
            name: Some("Ondine".into()),
            emoji: Some("🌊".into()),
            initiative: Initiative::Normal,
            ..Default::default()
        },
    );
    cfg.context.default_persona = Some("ondine".into());
    tweak(&mut cfg);
    if checked {
        cfg.validate().unwrap();
    }
    let store = Store::open(&dir.path().join("store")).unwrap();
    let model = Arc::new(FakeProvider::scripted(script));
    let zai = Arc::new(FakeProvider::scripted(vec![Scripted::text(SAID); 4]));
    let mut parts = crate::rpc::Parts::for_tests(cfg, model.clone(), store);
    parts.providers.insert("zai".into(), zai);
    // The judge where a test's config has one; no Google key is asked for there.
    let judged = parts.cfg.judge.enabled && !google;
    parts.secrets = match judged {
        true => crate::tests_judge::board(),
        false => board(Some(REFRESH_TOKEN)),
    };
    let core = Core::build(parts).unwrap();
    if judged {
        crate::test_support::patient(&core);
    }
    core.bind_places(vec![BoundPlace {
        target: format!("discord:dm:{OWNER}"),
        name: "DM @wren".into(),
        ..Default::default()
    }]);
    Morning {
        core,
        fake,
        model,
        _dir: dir,
    }
}

/// The morning every test asks at: the events below are later that day.
fn morning() -> u64 {
    crate::wake::parse_at("2026-10-22T15:55:00Z").unwrap()
}

/// The notes that were posted, as their bodies.
fn posted(core: &Core) -> Vec<Value> {
    (core.kernel.outbox_actions().unwrap().into_iter())
        .filter(|a| crate::outbox::kind_of(a) == "initiative")
        .map(|a| crate::outbox::body_of(&a).clone())
        .collect()
}

/// The one note's text.
fn text(core: &Core) -> String {
    let all = posted(core);
    assert_eq!(all.len(), 1, "{all:?}");
    all[0]["text"].as_str().unwrap().to_string()
}

/// Wait for the day's mark, which is written with the note, or alone.
async fn done(core: &Core) {
    until("the day's mark", 20, || {
        matches!(
            core.store
                .get_meta::<String>(crate::initiative::morning::MARK),
            Ok(Some(_))
        )
    })
    .await;
}

/// Ask for the note and wait for it: the facts the model was given.
async fn note(m: &Morning, who: &Arc<FakeProvider>) -> String {
    assert!(m.core.post_morning_at(morning()), "the day is claimed");
    until("the morning note", 20, || {
        !rows(&m.core, "initiative.spoke").is_empty()
    })
    .await;
    let requests = who.requests();
    let body = requests
        .last()
        .map(|r| serde_json::to_string(&r.body()).unwrap())
        .unwrap_or_default();
    body.replace("\\n", "\n")
}

fn said() -> Vec<Scripted> {
    vec![Scripted::text(SAID); 4]
}

fn event(id: &str, start: &str, end: &str, title: &str, attendees: usize, call: bool) -> Value {
    let mut e = json!({"id": id, "summary": title, "status": "confirmed",
        "start": {"dateTime": start}, "end": {"dateTime": end},
        "organizer": {"email": "owner@example.test", "self": true},
        "attendees": (0..attendees).map(|i| json!({"email": format!("p{i}@example.test")})).collect::<Vec<_>>()});
    if call {
        e["hangoutLink"] = "https://meet.example.test/abc-defg".into();
    }
    e
}

fn unread(id: &str, from: &str, subject: &str) -> MsgSpec {
    MsgSpec::new(id, from, subject, "Hello.").label("UNREAD")
}

/// `HH:MM–HH:MM` in the daemon's zone for two UTC clock times on 2026-10-22.
fn span(a: &str, b: &str) -> String {
    format!(
        "{}–{}",
        local_hm("2026-10-22", a),
        local_hm("2026-10-22", b)
    )
}

/// `HH:MM` in the daemon's zone for the UTC clock time `utc_hm` on `date`.
fn local_hm(date: &str, utc_hm: &str) -> String {
    let ms = crate::wake::parse_at(&format!("{date}T{utc_hm}:00Z")).unwrap();
    let off = crate::recall::stamp::system(ms).offset_secs;
    let secs = (ms / 1000) as i64 + off;
    let into_day = secs.rem_euclid(86_400);
    format!("{:02}:{:02}", into_day / 3600, into_day % 3600 / 60)
}

/// A day of meetings alone: the note says them itself, by the clock, and no model is asked; it goes to his direct messages
/// wherever his notices go, and no ledger row and no other record of it holds a title.
#[tokio::test(flavor = "multi_thread")]
async fn a_day_with_meetings_is_said_without_a_model() {
    let m = rig(true, said(), |_| {}).await;
    m.fake.json(
        "GET",
        EVENTS_PATH,
        json!({"items": [
            event("e2", "2026-10-22T16:15:00Z", "2026-10-22T16:45:00Z", "Budget call", 0, false),
            event("e1", "2026-10-22T16:00:00Z", "2026-10-22T16:30:00Z", "Design review", 3, true),
            event("e3", "2026-10-22T18:00:00Z", "2026-10-22T18:30:00Z", "Focus time", 1, false),
            event("e0", "2026-10-22T15:00:00Z", "2026-10-22T15:30:00Z", "Over by now", 1, false)]}),
    );
    assert!(m.core.post_morning_at(morning()));
    done(&m.core).await;
    let said = text(&m.core);
    let lines = [
        format!(
            "{} Design review (at the same time as another)",
            span("16:00", "16:30")
        ),
        format!(
            "{} Budget call (at the same time as another)",
            span("16:15", "16:45")
        ),
        format!("{} Focus time", span("18:00", "18:30")),
    ];
    assert!(said.contains(&lines.join("\n")), "{said}");
    assert!(
        said.contains("**Today, ") && !said.contains("Over by now"),
        "{said}"
    );
    assert!(m.model.requests().is_empty(), "no model is asked for a day");
    let body = &posted(&m.core)[0];
    assert_eq!(
        (&body["announce"], &body["private"]),
        (&json!(false), &json!(true))
    );
    let spoke = rows(&m.core, "initiative.spoke");
    assert!(spoke[0].get("text").is_none(), "{spoke:?}");
    let called = ledgered(&m.core, "google.called");
    assert!(
        called.iter().any(|c| c["method"] == "calendar.events.list"),
        "{called:?}"
    );
    assert!(called
        .iter()
        .all(|c| c["class"] == "read" && !c.to_string().contains("Design")));
    assert!(!m.core.post_morning_at(morning()), "once a day");
}

/// What the night did is the model's to word; the day is not in what it is given, not even that there is one.
#[tokio::test(flavor = "multi_thread")]
async fn the_model_that_words_the_night_is_told_nothing_of_the_day() {
    let m = rig(true, said(), |_| {}).await;
    m.fake.json(
        "GET",
        EVENTS_PATH,
        json!({"items": [event("e1", "2026-10-22T16:00:00Z", "2026-10-22T16:30:00Z", "Design review", 3, true)]}),
    );
    let mb = m.fake.mail();
    mb.thread(
        "t1",
        vec![unread("m1", "Dana <dana@example.test>", "Contract")],
    );
    let brief = note(&m, &m.model).await;
    assert!(brief.contains("Contract"), "{brief}");
    assert!(
        !brief.contains("Design") && !brief.contains("calendar"),
        "{brief}"
    );
    let said = text(&m.core);
    let at = |s: &str| said.find(s).unwrap_or_else(|| panic!("no {s}: {said}"));
    assert!(at(SAID) < at("**Today, ") && at("**Today, ") < at("Design review"));
}

/// His tasks beside his meetings, each with what Theseus does about it; what asks him apart; and a day with neither has no
/// note, whatever else is open.
#[tokio::test(flavor = "multi_thread")]
async fn his_tasks_of_the_day_are_said_with_what_theseus_does_about_each() {
    let act = |a: serde_json::Value| -> theseus_protocol::plan::PlanActParams {
        serde_json::from_value(json!({"act": a})).unwrap()
    };
    let add = |core: Arc<Core>, a: serde_json::Value| {
        let p = act(a);
        async move {
            core.project_act(&p, "cli")
                .await
                .map_err(|e| e.message)
                .unwrap()
        }
    };
    let quiet = rig(false, said(), |_| {}).await;
    add(
        quiet.core.clone(),
        json!({"do": "add", "to": "inbox", "title": "Buy milk", "owner": "owner"}),
    )
    .await;
    assert!(quiet.core.post_morning_at(morning()));
    done(&quiet.core).await;
    assert!(posted(&quiet.core).is_empty(), "nothing is on");

    let m = rig(false, said(), |_| {}).await;
    // The kernel's clock is the machine's: the day asked about is the one after its own, so that no hour of it matters.
    let midnight = |ms| crate::google::calendar::day_start(ms, &crate::recall::stamp::system);
    let tomorrow = midnight(midnight(m.core.kernel.now_ms()) + 36 * 3_600_000);
    let due = crate::wake::local(tomorrow);
    let due = format!("{:04}-{:02}-{:02} 23:59", due.year, due.month, due.day);
    for (title, more) in [
        ("Ring the dentist", json!({"owner": "owner", "due": due})),
        ("Buy milk", json!({"owner": "owner"})),
        ("A fence nobody was named for", json!({})),
    ] {
        let mut a = json!({"do": "add", "to": "inbox", "title": title});
        for (k, v) in more.as_object().unwrap() {
            a[k] = v.clone();
        }
        add(m.core.clone(), a).await;
    }
    assert!(m.core.post_morning_at(tomorrow + 9 * 3_600_000));
    done(&m.core).await;
    let said = text(&m.core);
    assert!(
        said.contains("23:59 Ring the dentist: Theseus reminds you"),
        "{said}"
    );
    assert!(!said.contains("Buy milk"), "it is on no day: {said}");
    assert!(
        said.contains(
            "**Theseus needs from you**\nA fence nobody was named for: Yours to do, or Theseus's?"
        ),
        "{said}"
    );
    assert!(m.model.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn morning_note_counts_unread_and_drafts_waiting() {
    let m = rig(true, said(), |_| {}).await;
    let mb = m.fake.mail();
    mb.thread(
        "t1",
        vec![unread(
            "m1",
            "Dana Colleague <dana@example.test>",
            "Contract",
        )],
    );
    mb.thread(
        "t2",
        vec![unread("m2", "Pat Peer <pat@example.test>", "Lunch?")],
    );
    mb.thread(
        "t3",
        vec![unread("m3", "Sam Stranger <sam@example.test>", "Question")],
    );
    mb.thread(
        "t4",
        vec![unread("m4", "Shop <deals@example.test>", "Sale").label("CATEGORY_PROMOTIONS")],
    );
    mb.thread(
        "t5",
        vec![MsgSpec::new(
            "m5",
            "Old <old@example.test>",
            "Read already",
            "Hi.",
        )],
    );
    for d in ["d1", "d2"] {
        mb.put_draft(
            d,
            MsgSpec::new(&format!("x{d}"), "owner@example.test", "Draft", "Hi."),
        );
    }
    let brief = note(&m, &m.model).await;
    assert!(
        brief.contains("Unread mail that matters (last 12 hours): 3"),
        "{brief}"
    );
    assert!(
        brief.contains("- Dana Colleague <dana@example.test> · Contract"),
        "{brief}"
    );
    assert!(
        !brief.contains("Sale") && !brief.contains("Read already"),
        "{brief}"
    );
    assert!(brief.contains("Drafts waiting for a send: 2"), "{brief}");
    assert!(
        brief.contains("2 drafts wait for the owner to send"),
        "{brief}"
    );
    // The template, when no model speaks, no longer says nothing needs the owner.
    let spoke = rows(&m.core, "initiative.spoke");
    assert_eq!(spoke[0]["text"], SAID);
}

/// A Google read that fails leaves its lines out; it never stops the note.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_google_read_never_blocks_the_note() {
    let m = rig(true, said(), |_| {}).await;
    m.fake.json(
        "GET",
        EVENTS_PATH,
        json!({"items": [event("e1", "2026-10-22T16:00:00Z", "2026-10-22T16:30:00Z", "Standup", 0, false)]}),
    );
    m.fake.route("GET", "/gmail/v1/users/me/messages", |_| {
        Reply::json(
            403,
            json!({"error": {"code": 403, "message": "no", "errors": [{"reason": "forbidden"}]}}),
        )
    });
    let mb = m.fake.mail();
    mb.thread(
        "t1",
        vec![unread("m1", "Dana <dana@example.test>", "Contract")],
    );
    assert!(m.core.post_morning_at(morning()));
    done(&m.core).await;
    assert!(
        text(&m.core).contains("Standup"),
        "the day is said all the same"
    );
    assert!(
        m.model.requests().is_empty(),
        "there is nothing else to word"
    );
}

/// With no `[google]` section nothing here reads or adds anything: the note's
/// facts are what they were, no Google call is made, and its sentence still
/// ends as it did.
#[tokio::test(flavor = "multi_thread")]
async fn without_google_the_morning_note_is_what_it_was() {
    let promise = Scripted::text("Pushed. I'll let you know when it lands.");
    let jev = crate::test_support::jev_reads(&[("when it lands", "announced_unfinished", 0.95)]);
    // The promise counted alone (issue 73's rule would hold the turn and spend the note's answer).
    let m = rig(false, vec![promise, Scripted::text(SAID)], |c| {
        crate::test_support::judged_by(c, &jev);
        c.judge.stop_nudge = false;
        c.initiative.promise_guard = false;
    })
    .await;
    let rec = crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    m.core.store.put_session(&rec.session_id, &rec).unwrap();
    crate::test_support::turn_in(&m.core, Some(&rec.session_id), "hello").await;
    assert_eq!(ledgered(&m.core, "promise.unkept").len(), 1);
    assert!(m.core.post_morning_if_due());
    done(&m.core).await;
    let brief = serde_json::to_string(&m.model.requests().last().unwrap().body()).unwrap();
    assert!(
        !brief.contains("Today") && !brief.contains("unreachable"),
        "{brief}"
    );
    assert!(ledgered(&m.core, "google.called").is_empty());
    assert!(m.fake.log().is_empty(), "no request left for Google");
}

// --------------------------------------- every configured calendar (jid7t.1)

mod calendars {
    use super::*;
    use crate::google::tests_calendar_cache::{cli, ev, install, rpc_as, two, Mode};

    /// The two calendars, a note with the events of each.
    async fn rigged(
        script: Vec<Scripted>,
        tweak: impl FnOnce(&mut Config),
    ) -> (Morning, crate::google::tests_calendar_cache::Cals) {
        rigged_as(script, tweak, true).await
    }

    async fn rigged_as(
        script: Vec<Scripted>,
        tweak: impl FnOnce(&mut Config),
        checked: bool,
    ) -> (Morning, crate::google::tests_calendar_cache::Cals) {
        let m = rig_as(
            true,
            script,
            |c| {
                two(c);
                tweak(c);
            },
            checked,
        )
        .await;
        let cals = install(&m.fake);
        cals.personal.lock().unwrap().items = vec![ev(
            "p1",
            "Dentist",
            "2026-10-22T16:00:00Z",
            "2026-10-22T16:30:00Z",
        )];
        cals.work.lock().unwrap().items = vec![ev(
            "w1",
            "Board prep",
            "2026-10-22T16:15:00Z",
            "2026-10-22T16:45:00Z",
        )];
        (m, cals)
    }

    async fn spoken(m: &Morning) {
        assert!(m.core.post_morning_at(morning()), "the day is claimed");
        done(&m.core).await;
    }

    /// Every calendar is in the day, one that is sensitive too: its words reach his direct messages and no ledger row. Two that
    /// overlap say so.
    #[tokio::test(flavor = "multi_thread")]
    async fn every_calendar_is_in_the_day_and_in_no_row() {
        let (m, _) = rigged(said(), |_| {}).await;
        spoken(&m).await;
        let text = text(&m.core);
        for (at, title) in [
            (span("16:00", "16:30"), "Dentist"),
            (span("16:15", "16:45"), "Board prep"),
        ] {
            assert!(
                text.contains(&format!("{at} {title} (at the same time as another)")),
                "{text}"
            );
        }
        assert!(!serde_json::to_string(&all_rows(&m.core))
            .unwrap()
            .contains("Board prep"));
    }

    /// A calendar that cannot be read leaves its events out, also those it knew before, and stops nothing; it brings no note
    /// by itself.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_calendar_that_cannot_be_read_blocks_nothing() {
        let (m, cals) = rigged(said(), |_| {}).await;
        cals.work.lock().unwrap().mode = Mode::NotFound;
        spoken(&m).await;
        let text = text(&m.core);
        assert!(
            text.contains("Dentist") && !text.contains("Board prep"),
            "{text}"
        );
        let (m, cals) = rigged(said(), |_| {}).await;
        cals.work.lock().unwrap().mode = Mode::NotFound;
        cals.personal.lock().unwrap().mode = Mode::NotFound;
        spoken(&m).await;
        assert!(posted(&m.core).is_empty());
    }

    /// Both calendars read through the page's method, the tool and the brief:
    /// not one event's title, place, attendee address or call link is in any
    /// ledger row.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_event_content_is_in_any_ledger_row() {
        // The model's tool path first: a turn that calls `calendar_events`, then
        // the brief's four replies.
        let mut script = vec![
            Scripted::tools(
                "",
                &[("c1", "calendar_events", json!({"calendars": "all"}))],
            ),
            Scripted::text("Read."),
        ];
        script.extend(vec![
            Scripted::text("Board prep and the Dentist in Room 4.");
            4
        ]);
        let (m, cals) = rigged(script, |_| {}).await;
        cals.work.lock().unwrap().busy =
            vec![("2026-10-22T16:00:00Z".into(), "2026-10-22T17:00:00Z".into())];
        let (from, to) = crate::google::tests_calendar_cache::day();
        rpc_as(
            &m.core,
            cli(),
            "calendar.window",
            json!({"from_ms": from, "to_ms": to}),
        )
        .await
        .unwrap();
        cals.work.lock().unwrap().mode = Mode::BusyOnly;
        m.core
            .tools
            .google
            .as_ref()
            .unwrap()
            .calendars
            .age(std::time::Duration::from_secs(400));
        rpc_as(
            &m.core,
            cli(),
            "calendar.window",
            json!({"from_ms": from, "to_ms": to}),
        )
        .await
        .unwrap();
        cals.work.lock().unwrap().mode = Mode::Ok;
        // A turn in a private session where the model reads the calendars itself.
        crate::test_support::turn_in(&m.core, None, "what is on my calendar?").await;
        assert!(
            m.model
                .requests()
                .iter()
                .any(|r| serde_json::to_string(&r.body())
                    .unwrap()
                    .contains("Board prep")),
            "the model was given the events (the tool ran)"
        );
        spoken(&m).await;
        let rows = all_rows(&m.core);
        assert!(
            rows.iter().any(|r| r.contains("google.called")),
            "the reads are rows"
        );
        assert!(
            rows.iter()
                .any(|r| r.contains("tool.ended") || r.contains("action.")),
            "the tool run wrote its rows"
        );
        let wrote = rows.join("\n");
        for secret in [
            "Dentist",
            "Board prep",
            "Room 4",
            "guest.one@example.test",
            "guest.two@example.test",
            "meet.example.test",
            "calendar.example.test/e/",
        ] {
            assert!(!wrote.contains(secret), "{secret} is in a ledger row");
        }
    }

    /// Every ledger row, as its JSON text.
    fn all_rows(core: &Core) -> Vec<String> {
        core.store
            .ledger_tail::<crate::ledger::LedgerRow>(100_000)
            .unwrap()
            .into_iter()
            .map(|(_, r)| serde_json::to_string(&r).unwrap())
            .collect()
    }
}

/// `project.today` and the drawers he keeps open are his alone: his terminal, his web page and his direct messages; no agent's
/// process, no channel, nobody else in a direct message, and nothing is read before that is settled.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_on_is_told_to_him_alone() {
    use crate::approval::{Client, Surface};
    use crate::google::tests_calendar_cache::{cli, rpc_as};
    use crate::peer_proc::Behind;
    let m = rig(true, said(), |_| {}).await;
    let origin = |user: u64, channel: &str, guild: Option<&str>| json!({"discord": {"user_id": user.to_string(), "channel_id": channel, "guild_id": guild}});
    let own = || cli().behind(Behind::Owner);
    let discord = || Client::new("discord", Surface::Discord);
    let theirs = [
        (cli().behind(Behind::Agent("claude".into())), json!({})),
        (discord(), json!({})),
        (discord(), origin(OWNER, "42", Some("7"))),
        (discord(), origin(4_242, "42", None)),
        (Client::new("mcp#1", Surface::Mcp), json!({})),
    ];
    for (client, params) in theirs {
        let e = rpc_as(&m.core, client, "project.today", params.clone()).await;
        assert!(e.is_err(), "{params}: {e:?}");
    }
    assert!(m.fake.log().is_empty(), "nothing was read for them");
    for (client, params) in [
        (own(), json!({"days": 7})),
        (discord(), origin(OWNER, "42", None)),
    ] {
        let v = rpc_as(&m.core, client, "project.today", params.clone()).await;
        let t: theseus_protocol::today::TodayResult = serde_json::from_value(v.unwrap()).unwrap();
        assert_eq!(t.days.len(), if params["days"].is_null() { 1 } else { 7 });
    }
    for days in [0, 15] {
        let e = rpc_as(&m.core, own(), "project.today", json!({"days": days})).await;
        assert!(e.unwrap_err().contains("from 1 to 14 days"));
    }

    // The drawers: one changed at a time, kept in the drawers' order; what is always shown is no drawer.
    let keep = |client, drawer: &str, keep: bool, more: Value| {
        let mut p = json!({"drawer": drawer, "keep": keep});
        p["discord"] = more["discord"].clone();
        rpc_as(&m.core, client, "list.keep", p)
    };
    let kept = |v: Result<Value, String>| v.unwrap()["kept"].clone();
    assert_eq!(
        kept(keep(own(), "failed", true, json!({})).await),
        json!(["failed"])
    );
    let his = origin(OWNER, "42", None);
    assert_eq!(
        kept(keep(discord(), "done", true, his.clone()).await),
        json!(["done", "failed"])
    );
    assert_eq!(
        kept(keep(own(), "done", true, json!({})).await),
        json!(["done", "failed"])
    );
    assert_eq!(
        kept(keep(own(), "failed", false, json!({})).await),
        json!(["done"])
    );
    assert!(keep(own(), "in_flight", true, json!({}))
        .await
        .unwrap_err()
        .contains("no drawer"));
    // An agent in his terminal is told nothing of them, and changes none.
    let agent = || cli().behind(Behind::Agent("claude".into()));
    let told = rpc_as(&m.core, agent(), "list.kept", json!({})).await;
    assert!(told.unwrap_err().contains("the owner's alone"));
    let e = keep(agent(), "agents", true, json!({})).await.unwrap_err();
    assert!(!e.contains("Agents"), "{e}");
    let stranger = origin(4_242, "42", None);
    assert!(keep(discord(), "agents", true, stranger.clone())
        .await
        .is_err());
    assert!(rpc_as(&m.core, discord(), "list.kept", stranger)
        .await
        .is_err());
    assert_eq!(
        kept(rpc_as(&m.core, discord(), "list.kept", his).await),
        json!(["done"])
    );
}

/// KEY (review 7): a reminder that he pauses by itself is promised nowhere, neither on the task's own line nor in the day, and is
/// again once he lets it go on.
#[tokio::test(flavor = "multi_thread")]
async fn a_paused_reminder_is_promised_nowhere() {
    use crate::google::tests_calendar_cache::{cli, rpc_as};
    use crate::peer_proc::Behind;
    let m = rig(false, said(), |_| {}).await;
    let ask =
        |method: &'static str, p: Value| rpc_as(&m.core, cli().behind(Behind::Owner), method, p);
    let act = |a: Value| ask("project.act", json!({ "act": a }));
    let midnight = |ms| crate::google::calendar::day_start(ms, &crate::recall::stamp::system);
    let tomorrow = midnight(midnight(m.core.kernel.now_ms()) + 36 * 3_600_000);
    let l = crate::wake::local(tomorrow);
    let at = |hm: &str| format!("{:04}-{:02}-{:02} {hm}", l.year, l.month, l.day);
    let added = act(
        json!({"do": "add", "to": "inbox", "title": "Ring the dentist", "owner": "owner", "due": at("17:00")}),
    );
    let id = added.await.unwrap()["changed"][0]["id"].clone();
    let id = id.as_str().unwrap().to_string();
    let remind =
        json!({"do": "edit", "id": id, "patch": {"help": "remind", "remind": at("15:00")}});
    act(remind).await.unwrap();
    let wake = crate::project::remind::due_id(&id);
    let says = async || {
        let list = ask("task.list", json!({})).await.unwrap();
        let line = list["stages"][&id]["helps"].as_str().unwrap().to_string();
        let day = ask("project.today", json!({"days": 2})).await.unwrap();
        let does = day["days"][1]["items"][0]["does"].as_str().unwrap();
        (line, does.to_string())
    };
    let (line, does) = says().await;
    assert!(line.starts_with("Theseus reminds you "), "{line}");
    assert_eq!(line, does);
    ask("wake.pause", json!({ "wake": wake })).await.unwrap();
    let (line, does) = says().await;
    let paused = line.starts_with("Its reminder on ") && line.ends_with(" is paused");
    assert!(paused, "{line}");
    assert_eq!(does, "yours, its reminder paused");
    ask("wake.resume", json!({ "wake": wake })).await.unwrap();
    assert!(says().await.0.starts_with("Theseus reminds you "));
}

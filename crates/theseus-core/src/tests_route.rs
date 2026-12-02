//! Routing (M5 25e; `crate::routing`, `turn::route_step`): `route.v1` at
//! `inbound`, live, in a request of its own beside `classify.v4` and
//! `role.v1`'s (theseus-ddbi; `tests_route_wait`), and
//! the turn it moves, against the fake Jev, with the profiles on two fake
//! providers (`anthropic` and `zai`), so each request shows where it went.
//! A routed turn's later loop keeps its recall (theseus-pa1xx).

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_judge::fake::{FakeJev, FakeMode, Scripted as Jev};
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::ledger::LedgerRow;
use crate::provider::FakeProvider;
use crate::rpc::{Core, Parts};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::tests_judge::{board, kinds, off, texts};
use crate::turn::TurnRequest;
use crate::Config;

pub(crate) struct Rig {
    pub(crate) core: Arc<Core>,
    /// The `anthropic` provider's fake: sonnet, opus, fable.
    pub(crate) claude: Arc<FakeProvider>,
    /// The `zai` provider's fake: glm (5.3 Flash) and glm53.
    pub(crate) zai: Arc<FakeProvider>,
    /// A second rig on the same dir is a restart.
    pub(crate) dir: Arc<tempfile::TempDir>,
}

/// Every judge pack but the inbound point's off, so its one call is the
/// only one; `route.v1` live, as the build gives it.
fn routing_only(c: &mut Config) {
    c.judge.packs.insert("loop.v2".into(), off());
    c.judge
        .packs
        .insert(crate::judge::gate::SECURITY_PACK.into(), off());
    for p in [
        crate::judge::categorize::PACK,
        crate::judge::rerank::RERANK_PACK,
    ] {
        c.judge.packs.insert(p.into(), off());
    }
}

/// The placements before Haiku 5.5 (theseus-3okf): a trivial detour to GLM
/// 5.3 Flash and routine programming on GLM 5.3, both on the `zai` fake, for
/// the tests whose detour or switch is meant to leave the session's provider.
/// GLM is only that second provider there, so its profiles run an
/// unrestricted model (`Config::serve_glm_unrestricted`, theseus-a1wvq.3).
pub(crate) fn glm_placements(c: &mut Config) {
    c.serve_glm_unrestricted();
}

/// The acting effort pack's name over effort.v1's five levels: effort.v2 offers low, high and max
/// (route.v13), and the sticky rule and a checkpoint's raise are about levels one step apart, which
/// only a pack of five can answer. A test of those rules stands this in for `EFFORT_PACK`.
pub(crate) fn five_effort_levels(r: &Rig) {
    let mut p =
        (*theseus_judge::pack::retired("effort.v1").expect("effort.v1's file is kept")).clone();
    p.version = 2;
    r.core
        .runner
        .judge
        .stand_in(crate::judge::inbound::EFFORT_PACK, p);
}

/// The acting route pack's name over route.v12's text, which offers `deepseek_flash`: route.v13
/// does not, and `routing::model::OPTIONS` still runs Flash for a pack that does, which is what a
/// test of a Flash pick stands this in for.
pub(crate) fn offering_flash(r: &Rig) {
    let mut p =
        (*theseus_judge::pack::retired("route.v12").expect("route.v12's file is kept")).clone();
    p.version = 13;
    r.core
        .runner
        .judge
        .stand_in(crate::judge::inbound::ROUTE_PACK, p);
}

/// Opus 5.5 without its effort ceiling (`CatalogEntry::effort_ceiling`), as a
/// `[catalog]` table lifts it: for a test whose point is a level Jev set on it.
pub(crate) fn opus_uncapped(c: &mut Config) {
    let row = crate::catalog::CatalogRow {
        effort_ceiling: Some(crate::config::Effort::Max),
        ..Default::default()
    };
    c.catalog.insert("claude-opus-5-5".into(), row);
}

pub(crate) fn rig(jev: Option<&FakeJev>, n: usize, tweak: impl FnOnce(&mut Config)) -> Rig {
    let dir = Arc::new(crate::scratch::tempdir());
    rig_on(dir, jev, n, tweak, board())
}

/// The rig, with `parts` edited before the core is built (telemetry's
/// pipeline, theseus-490i).
pub(crate) fn rig_parts(
    jev: Option<&FakeJev>,
    n: usize,
    tweak: impl FnOnce(&mut Config),
    parts: impl FnOnce(&mut Parts),
) -> Rig {
    let dir = Arc::new(crate::scratch::tempdir());
    rig_built(dir, jev, n, tweak, board(), parts)
}

/// The rig on `dir`'s store, with `secrets` as the board. A verdict's wait
/// is 5 s, which no load reaches (theseus-biy3: under starvation, a verdict
/// came after the build's 200 ms and the turn read `late`); it ends as the
/// verdict lands, so a quick one costs nothing. A test about lateness takes
/// it from the fake's `Held` answer, never from the wait.
pub(crate) fn rig_on(
    dir: Arc<tempfile::TempDir>,
    jev: Option<&FakeJev>,
    n: usize,
    tweak: impl FnOnce(&mut Config),
    secrets: Arc<crate::secrets::SecretBoard>,
) -> Rig {
    rig_built(dir, jev, n, tweak, secrets, |_| {})
}

/// The rig with the kernel on `clock`, for a test that drives time itself (theseus-2ix1k).
pub(crate) fn rig_on_clock(
    jev: Option<&FakeJev>,
    n: usize,
    tweak: impl FnOnce(&mut Config),
    clock: Arc<dyn theseus_kernel::Clock>,
) -> Rig {
    let dir = Arc::new(crate::scratch::tempdir());
    rig_with(dir, jev, n, tweak, board(), |_| {}, clock)
}

fn rig_built(
    dir: Arc<tempfile::TempDir>,
    jev: Option<&FakeJev>,
    n: usize,
    tweak: impl FnOnce(&mut Config),
    secrets: Arc<crate::secrets::SecretBoard>,
    parts: impl FnOnce(&mut Parts),
) -> Rig {
    rig_with(
        dir,
        jev,
        n,
        tweak,
        secrets,
        parts,
        Arc::new(theseus_kernel::RealClock),
    )
}

fn rig_with(
    dir: Arc<tempfile::TempDir>,
    jev: Option<&FakeJev>,
    n: usize,
    tweak: impl FnOnce(&mut Config),
    secrets: Arc<crate::secrets::SecretBoard>,
    parts: impl FnOnce(&mut Parts),
    clock: Arc<dyn theseus_kernel::Clock>,
) -> Rig {
    let mut cfg = crate::tests_judge::judge_config(dir.path(), jev);
    routing_only(&mut cfg);
    cfg.routing.max_wait_ms = 5_000;
    // The template's keys are placeholders, which name no item: a pick on a
    // provider with one is a fallback at pick time (route.v10).
    cfg.name_every_provider_key();
    tweak(&mut cfg);
    cfg.validate().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let claude = Arc::new(FakeProvider::scripted(texts(n)));
    let zai = Arc::new(FakeProvider::scripted(texts(n)));
    let mut p = Parts::for_tests(cfg, claude.clone(), store);
    p.providers.insert("zai".into(), zai.clone());
    p.secrets = secrets;
    parts(&mut p);
    let core = Core::build_with_clock(p, clock).unwrap();
    crate::tests_judge::warm(&core);
    Rig {
        core,
        claude,
        zai,
        dir,
    }
}

/// A person's message: on the live profile, or on `chosen` as the owner's
/// choice (`ask -P`).
pub(crate) async fn turn(
    core: &Arc<Core>,
    session: Option<&str>,
    input: &str,
    chosen: Option<&str>,
) -> TurnSubmitResult {
    turn_attached(core, session, input, chosen, Vec::new()).await
}

/// [`turn`] with files that came with the input.
pub(crate) async fn turn_attached(
    core: &Arc<Core>,
    session: Option<&str>,
    input: &str,
    chosen: Option<&str>,
    attachments: Vec<theseus_protocol::Attachment>,
) -> TurnSubmitResult {
    try_turn_attached(core, session, input, chosen, attachments)
        .await
        .unwrap()
}

/// [`turn_attached`], the turn's failure returned.
pub(crate) async fn try_turn_attached(
    core: &Arc<Core>,
    session: Option<&str>,
    input: &str,
    chosen: Option<&str>,
    attachments: Vec<theseus_protocol::Attachment>,
) -> anyhow::Result<TurnSubmitResult> {
    try_turn_by(core, session, input, chosen, attachments, "test").await
}

/// [`turn`] written by `author` (`self:backlog`: Theseus's own pipeline).
pub(crate) async fn turn_by(
    core: &Arc<Core>,
    session: Option<&str>,
    input: &str,
    author: &str,
) -> TurnSubmitResult {
    try_turn_by(core, session, input, None, Vec::new(), author)
        .await
        .unwrap()
}

async fn try_turn_by(
    core: &Arc<Core>,
    session: Option<&str>,
    input: &str,
    chosen: Option<&str>,
    attachments: Vec<theseus_protocol::Attachment>,
    author: &str,
) -> anyhow::Result<TurnSubmitResult> {
    let rec = match session {
        Some(id) => core
            .store
            .get_session::<SessionRecord>(id)
            .unwrap()
            .unwrap(),
        None => {
            let r = SessionRecord::new(SessionKind::Conversation, None);
            core.store.put_session(&r.session_id, &r).unwrap();
            r
        }
    };
    let (live, _) = core.live_profile();
    let mut target = core
        .runner
        .resolve_target(&live, chosen, None, None)
        .unwrap();
    target.chosen = chosen.map(|p| format!("profile {p}"));
    let sink = EventSink::new(core.bus.clone(), &rec.session_id, None);
    let arrived = core
        .runner
        .tools
        .chat_acts
        .heard
        .test_arrival(&rec.session_id);
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: author.into(),
            attachments,
            arrived,
            reply_to: None,
            answer_at: None,
        })
        .await
}

/// Jev's answer to a message, in the words of the class the old route pack
/// asked (route.v10 asks `model` instead, theseus-h66v4): a trivial or quick
/// message is Haiku, a review or a hard design question Opus, programming
/// Sonnet, conversation the session's own Sonnet.
pub(crate) fn mode(jev: &FakeJev, m: &str, confidence: f64) {
    let model = match m {
        "trivial" | "quick" => "haiku",
        "sophisticated" | "review" | "deep_coding" => "opus",
        _ => "sonnet",
    };
    jev.script(
        "model",
        Jev::Choice {
            option: model.into(),
            confidence,
        },
    );
}

pub(crate) fn decided(store: &Store) -> Vec<Value> {
    kinds(store, "route.decided")
        .into_iter()
        .map(|r| r.data)
        .collect()
}

pub(crate) fn session(core: &Core, id: &str) -> SessionRecord {
    core.store
        .get_session::<SessionRecord>(id)
        .unwrap()
        .unwrap()
}

/// Wait (on the runtime's timer) until the `judge:route` scope has `n` rows.
pub(crate) async fn until_route_rows(store: &Store, n: usize) -> Vec<LedgerRow> {
    let t0 = Instant::now();
    loop {
        let rows: Vec<LedgerRow> = store
            .scope_after("judge:route", 0)
            .unwrap()
            .into_iter()
            .map(|r| r.decode().unwrap())
            .collect();
        if rows.len() >= n {
            return rows;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "{} of {n} route rows",
            rows.len()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Wait (on the runtime's timer) until the fake Jev has read `n` calls: the
/// turn reads `route.v1`'s answer, never the batch's beside it, so the
/// batch may still be on its way (theseus-ddbi).
pub(crate) async fn until_calls(jev: &FakeJev, n: usize) {
    let t0 = Instant::now();
    while jev.connections() < n {
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "{} of {n} calls",
            jev.connections()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Late, by order (theseus-biy3): the fake holds every verdict (`Held`), and
/// the client's own limit is far past any turn's work, so a held verdict
/// comes only once the test releases it. The wait is the build's 200 ms, to
/// keep the test short: a held verdict is late at any wait.
fn held(c: &mut Config) {
    c.routing.max_wait_ms = 200;
    c.judge.total_secs = 30;
}

/// Wait (on the runtime's timer) until the session holds a late verdict:
/// the released one has landed, so the next message reads it.
pub(crate) async fn until_late(core: &Core, sid: &str) {
    let t0 = Instant::now();
    while !core.runner.judge.has_late(sid) {
        assert!(t0.elapsed() < Duration::from_secs(20), "no late verdict");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Above `cold_switch_tokens`, a switch waits for a second turn in a row
/// that agrees; under `switch_confidence`, nothing routes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn above_cold_switch_tokens_a_switch_waits_for_a_second_agreeing_turn() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "sophisticated", 0.95);
    let r = rig(Some(&jev), 3, |c| c.routing.cold_switch_tokens = 1);
    let one = turn(
        &r.core,
        None,
        "Design the write-ahead log's segment format.",
        None,
    )
    .await;
    assert_eq!(one.profile, "sonnet");
    assert_eq!(one.route.as_ref().unwrap().reason, "cache_hold");
    let hold = session(&r.core, &one.session_id)
        .routed
        .unwrap()
        .hold
        .unwrap();
    assert_eq!(hold.profile, "opus");
    let two = turn(
        &r.core,
        Some(&one.session_id),
        "And its recovery path?",
        None,
    )
    .await;
    assert_eq!(
        (
            two.profile.as_str(),
            two.route.as_ref().unwrap().reason.as_str()
        ),
        ("opus", "verdict")
    );
    assert!(session(&r.core, &one.session_id)
        .routed
        .unwrap()
        .hold
        .is_none());
    // Under the confidence (route.v10's model confirms at 0.40), the session stays where it is.
    mode(&jev, "routine_coding", 0.3);
    let three = turn(&r.core, Some(&one.session_id), "Now tidy the names.", None).await;
    assert_eq!(
        (
            three.profile.as_str(),
            three.route.as_ref().unwrap().reason.as_str()
        ),
        ("opus", "unsure")
    );
}

/// A turn whose profile the owner chose is not routed: its verdict is
/// recorded in shadow, and the turn says `pinned`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pinned_turn_is_recorded_in_shadow_and_never_moved() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "sophisticated", 0.95);
    let r = rig(Some(&jev), 1, |_| {});
    let res = turn(
        &r.core,
        None,
        "Weigh two designs for the log.",
        Some("sonnet"),
    )
    .await;
    assert_eq!(res.profile, "sonnet");
    assert_eq!(r.claude.requests()[0].model, "claude-sonnet-5-5");
    assert_eq!(res.route.unwrap().reason, "pinned");
    let rows = until_route_rows(&r.core.store, 1).await;
    assert_eq!(rows[0].data["mode"], "shadow");
    assert_eq!(rows[0].data["context"]["pinned"], true);
    assert_eq!(rows[0].data["context"]["chosen"], "profile sonnet");
    assert!(session(&r.core, &res.session_id).routed.is_none());
}

/// The pane's carried profile is no choice; `-P`, `-p`, and `-m` are.
#[test]
fn the_panes_carried_profile_is_no_pin() {
    let p = |v: Value| serde_json::from_value::<theseus_protocol::TurnSubmitParams>(v).unwrap();
    let chosen = |v| crate::routing::chosen(&p(v));
    assert_eq!(chosen(serde_json::json!({"input": "hi"})), None);
    assert_eq!(
        chosen(serde_json::json!({"input": "hi", "profile": "opus", "carried": true})),
        None
    );
    assert_eq!(
        chosen(serde_json::json!({"input": "hi", "profile": "opus"})).as_deref(),
        Some("profile opus")
    );
    assert_eq!(
        chosen(serde_json::json!({"input": "hi", "model": "glm-5.3"})).as_deref(),
        Some("model glm-5.3")
    );
    assert_eq!(
        chosen(serde_json::json!({"input": "hi", "profile": "opus", "carried": true, "provider": "zai"})).as_deref(),
        Some("provider zai")
    );
}

/// Each failing Jev, and the judge off, leave the request as it is unrouted.
/// A failed call ends the wait: under the rig's 5 s wait, `no_verdict` (not
/// `late`) says the failure, not the wait's end, released the turn. A held
/// verdict is `late`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_jev_or_the_judge_off_leaves_the_request_unrouted() {
    let off_rig = rig(None, 1, |_| {});
    let base = turn(&off_rig.core, None, "Say done.", None).await;
    assert!(base.route.is_none(), "the judge off: nothing asked");
    let base_req = serde_json::to_value(&off_rig.claude.requests()[0]).unwrap();
    for (m, reason) in [
        (FakeMode::Down, "no_verdict"),
        (FakeMode::Held, "late"),
        (
            FakeMode::RateLimited {
                retry_after_secs: 7,
            },
            "no_verdict",
        ),
        (FakeMode::Malformed, "no_verdict"),
    ] {
        let jev = FakeJev::start().unwrap();
        mode(&jev, "sophisticated", 0.95);
        jev.set_mode(m.clone());
        let r = match m {
            FakeMode::Held => rig(Some(&jev), 1, held),
            _ => rig(Some(&jev), 1, |_| {}),
        };
        let res = turn(&r.core, None, "Say done.", None).await;
        jev.release();
        assert_eq!(res.profile, "sonnet", "{m:?}");
        assert_eq!(res.route.as_ref().unwrap().reason, reason, "{m:?}");
        let req = serde_json::to_value(&r.claude.requests()[0]).unwrap();
        assert_eq!(req, base_req, "{m:?}: the request");
    }
}

/// A turn asked Jev with its breaker closed, so its failed calls are
/// `no_verdict` however many of them there were: five transient failures in a
/// row open the breaker, and this rig's message makes exactly five calls
/// (route, effort, work, split and the batch). The turn once read the breaker
/// at its first compile, so which side of the fifth failure that read fell on,
/// a millisecond's width, decided `no_verdict` against `shadow` (a turn that
/// began with the breaker open is `shadow`). Here the turn is held at its first
/// compile until its own calls have opened the breaker, the order the test
/// above met only by chance: the answer is the same either way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_whose_own_failed_calls_open_the_breaker_still_reads_no_verdict() {
    let jev = FakeJev::start().unwrap();
    jev.set_mode(FakeMode::Down);
    let r = rig(Some(&jev), 1, |_| {});
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    assert!(
        !r.core.runner.judge.breaker_open(),
        "closed as the turn asks"
    );
    let core = r.core.clone();
    crate::turn::first_compile_hook(
        &rec.session_id,
        Box::new(move || {
            let t0 = Instant::now();
            while !core.runner.judge.breaker_open() {
                assert!(
                    t0.elapsed() < Duration::from_secs(10),
                    "its own calls never opened it"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }),
    );
    let res = turn(&r.core, Some(&rec.session_id), "Say done.", None).await;
    assert!(
        r.core.runner.judge.breaker_open(),
        "open by the time it read"
    );
    assert_eq!(res.profile, "sonnet");
    assert_eq!(res.route.as_ref().unwrap().reason, "no_verdict");
}

/// A verdict past the wait applies from the next message: the first turn
/// says `late` and stays; the next, whose own verdict is late too, moves on
/// the first's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_verdict_applies_from_the_next_message() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "sophisticated", 0.95);
    jev.set_mode(FakeMode::Held);
    let r = rig(Some(&jev), 2, held);
    let one = turn(&r.core, None, "Weigh two designs for the log.", None).await;
    assert_eq!(
        (
            one.profile.as_str(),
            one.route.as_ref().unwrap().reason.as_str()
        ),
        ("sonnet", "late")
    );
    jev.release();
    until_late(&r.core, &one.session_id).await;
    let two = turn(&r.core, Some(&one.session_id), "And the other one?", None).await;
    jev.release();
    assert_eq!(two.profile, "opus", "{:?}", two.route);
    let d = decided(&r.core.store);
    assert_eq!(
        d[1]["judgment"],
        until_route_rows(&r.core.store, 1).await[0].data["id"]
    );
}

/// A person's message warms Jev's connections as it arrives (theseus-otny):
/// `warm::CONNECTIONS` `HEAD`s of the judge's path, nothing billed, beside the admission's
/// frames; a message while the client is warm sends none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_warms_jevs_connections_once_while_they_stay_warm() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "chat", 0.95);
    let r = rig(Some(&jev), 2, |_| {});
    let one = turn(&r.core, None, "What does the manifest hold?", None).await;
    assert_eq!(one.route.as_ref().unwrap().reason, "verdict");
    assert_eq!(
        jev.warmups(),
        crate::judge::warm::CONNECTIONS,
        "the kept connections opened at the message"
    );
    until_calls(&jev, 5).await;
    assert_eq!(
        jev.connections(),
        5,
        "and five calls: route.v10's, effort.v2's, work.v1's, split.v1's and the batch"
    );
    turn(&r.core, Some(&one.session_id), "And where is it?", None).await;
    assert_eq!(
        jev.warmups(),
        crate::judge::warm::CONNECTIONS,
        "warm: no second warm-up"
    );
    until_calls(&jev, 10).await;
    assert_eq!(jev.connections(), 10);
}

/// Jev known unreachable (theseus-otny): once a try to reach it fails to
/// connect, and nothing has answered since, a message's turn does not wait
/// for a verdict that cannot come. (A closed loopback port refuses on most
/// machines, and drops on this one, so the connect fails one way or the
/// other within its 1 s timeout.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_does_not_wait_on_an_unreachable_jev() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 2, |c| {
        c.judge.api_base = "http://127.0.0.1:9".into()
    });
    let one = turn(&r.core, None, "Say done.", None).await;
    assert_eq!(one.profile, "sonnet");
    let t0 = Instant::now();
    while !r.core.runner.judge.jev_unreachable() {
        assert!(t0.elapsed() < Duration::from_secs(10), "never unreachable");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let two = turn(&r.core, Some(&one.session_id), "Say done again.", None).await;
    let d = decided(&r.core.store);
    assert_eq!(d.len(), 2);
    assert!(d[1]["wait_ms"].as_u64().unwrap() < 50, "no wait: {}", d[1]);
    let reason = two.route.as_ref().unwrap().reason.clone();
    // After the first message's five failed requests the breaker is open, and an open breaker
    // reads as `shadow`: no verdict, no wait.
    assert!(
        ["unreachable", "no_verdict", "shadow"].contains(&reason.as_str()),
        "{reason}"
    );
}

/// A late verdict applies to the session's next message alone: a message
/// whose own verdict comes in time takes it, so a later late one never moves
/// on a verdict two messages old (review R3's join fix; seen live, a sed
/// one-liner on Opus, and a design question on GLM 5.3 Flash as a detour).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_verdict_applies_to_the_next_message_alone() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "sophisticated", 0.95);
    jev.set_mode(FakeMode::Held);
    // The second message's verdict must come in time: the rig's 5 s wait,
    // which a held verdict waits out.
    let r = rig(Some(&jev), 3, |c| c.judge.total_secs = 30);
    let one = turn(&r.core, None, "Weigh two designs for the log.", None).await;
    assert_eq!(one.route.as_ref().unwrap().reason, "late");
    // Its verdict lands while no message waits for it.
    jev.release();
    until_late(&r.core, &one.session_id).await;
    // The next message's own verdict comes in time: chat's.
    mode(&jev, "chat", 0.95);
    jev.set_mode(FakeMode::Up);
    let two = turn(&r.core, Some(&one.session_id), "What is a frame?", None).await;
    assert_eq!(
        (
            two.profile.as_str(),
            two.route.as_ref().unwrap().reason.as_str()
        ),
        ("sonnet", "verdict")
    );
    // The third's own verdict is late, and the first's is two messages old.
    jev.set_mode(FakeMode::Held);
    let three = turn(&r.core, Some(&one.session_id), "And the other one?", None).await;
    jev.release();
    assert_eq!(
        (
            three.profile.as_str(),
            three.route.as_ref().unwrap().reason.as_str()
        ),
        ("sonnet", "late"),
        "{:?}",
        three.route
    );
}

/// route.v1's ladder events today: `pinned` ones.
fn pins(core: &Core) -> usize {
    let day = core.runner.judge.today();
    core.store
        .scope_after(&crate::judge::ladder::events_scope("route", &day), 0)
        .unwrap()
        .into_iter()
        .filter(|r| {
            let row: LedgerRow = r.decode().unwrap();
            row.data["event"]["event"] == "pinned"
        })
        .count()
}

/// The owner's pin of another profile within 10 minutes after a routed turn
/// lands on route.v1's ladder, once (26a's `pins_per_day`; batch 5's join,
/// theseus-9j7x); a pin in a session with no routed turn before it lands
/// none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pin_after_a_routed_turn_lands_on_the_ladder() {
    let jev = FakeJev::start().unwrap();
    mode(&jev, "deep_coding", 0.95);
    let r = rig(Some(&jev), 3, |_| {});
    turn(&r.core, None, "Just rename them.", Some("glm53")).await;
    let one = turn(
        &r.core,
        None,
        "Why does the reader panic on this frame?",
        None,
    )
    .await;
    assert_ne!(one.profile, "glm53", "routed elsewhere");
    turn(
        &r.core,
        Some(&one.session_id),
        "Just rename them.",
        Some("glm53"),
    )
    .await;
    let t0 = Instant::now();
    while pins(&r.core) == 0 {
        assert!(t0.elapsed() < Duration::from_secs(10), "no pin landed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        pins(&r.core),
        1,
        "one pin: the lone session's pin landed none"
    );
}

// ------------------------------------------- routing's state only while it acts (theseus-9yyr)

/// One request through the protocol server, as a client sends it: its
/// result.
pub(crate) async fn call(core: &Arc<Core>, method: &str, params: Value) -> Value {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let (client, server) = tokio::io::duplex(64 * 1024);
    let (sr, sw) = tokio::io::split(server);
    let srv = tokio::spawn(core.clone().serve_connection(sr, sw, "test".into()));
    let (cr, mut cw) = tokio::io::split(client);
    let req = theseus_protocol::Request::new(theseus_protocol::Id::Num(1), method, params);
    let mut line = serde_json::to_string(&req).unwrap();
    line.push('\n');
    cw.write_all(line.as_bytes()).await.unwrap();
    let mut lines = tokio::io::BufReader::new(cr).lines();
    let r = loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if let theseus_protocol::Message::Response(r) = serde_json::from_str(&l).unwrap() {
            break r;
        }
    };
    cw.shutdown().await.unwrap();
    drop(lines);
    let _ = srv.await;
    assert!(r.error.is_none(), "{method}: {:?}", r.error);
    r.result.unwrap_or(Value::Null)
}

/// A board on which Jev's key did not resolve.
pub(crate) fn keyless() -> Arc<crate::secrets::SecretBoard> {
    let b = crate::secrets::SecretBoard::new(["jev_api_key".to_string()], Instant::now());
    b.publish(
        std::collections::BTreeMap::from([(
            "jev_api_key".to_string(),
            Err("the vault does not hold it".to_string()),
        )]),
        "test",
    );
    b
}

/// A session routing moved to Opus, and its rig (`n` answers a provider).
/// The wait for a verdict is long, so a loaded machine never makes one late;
/// it ends as the verdict lands.
pub(crate) async fn moved_to_opus(jev: &FakeJev, n: usize) -> (Rig, String) {
    moved_to_opus_with(jev, n, |_| {}).await
}

/// [`moved_to_opus`] with `tweak` applied to the config after the placements.
pub(crate) async fn moved_to_opus_with(
    jev: &FakeJev,
    n: usize,
    tweak: impl FnOnce(&mut Config),
) -> (Rig, String) {
    mode(jev, "sophisticated", 0.95);
    let r = rig(Some(jev), n, |c| {
        c.routing.max_wait_ms = 5_000;
        glm_placements(c);
        tweak(c);
    });
    let one = turn(
        &r.core,
        None,
        "Weigh two designs for a crash-safe write-ahead log.",
        None,
    )
    .await;
    assert_eq!(one.profile, "opus");
    assert_eq!(
        session(&r.core, &one.session_id)
            .routed
            .unwrap()
            .profile
            .as_deref(),
        Some("opus")
    );
    until_route_rows(&r.core.store, 1).await;
    (r, one.session_id)
}

/// Routing off, the judge off, and Jev's key gone, each
/// after a restart onto it: a session routing moved runs on its own profile
/// at its next message, and its `routed` is cleared.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn routing_off_the_judge_off_or_no_jev_return_a_routed_session() {
    type Tweak = fn(&mut Config);
    let cases: [(&str, Tweak, bool); 3] = [
        ("routing off", |c| c.routing.enabled = false, true),
        ("the judge off", |c| c.judge.enabled = false, true),
        ("Jev's key gone", |_| {}, false),
    ];
    let jev = FakeJev::start().unwrap();
    for (what, tweak, key) in cases {
        let (r, sid) = moved_to_opus(&jev, 1).await;
        let dir = r.dir.clone();
        drop(r);
        let secrets = if key { board() } else { keyless() };
        let r = rig_on(dir, Some(&jev), 1, tweak, secrets);
        let two = turn(&r.core, Some(&sid), "And its recovery path?", None).await;
        assert_eq!(
            (two.profile.as_str(), two.model.as_str()),
            ("sonnet", "claude-sonnet-5-5"),
            "{what}"
        );
        assert_eq!(r.claude.requests()[0].model, "claude-sonnet-5-5", "{what}");
        let s = session(&r.core, &sid);
        assert!(s.routed.is_none(), "{what}: {:?}", s.routed);
    }
}

/// The note recall finds for every message in the detour tests: an invented
/// fact in a session of its own, which the stand-in index answers.
const KEY_NOTE: &str = "Remember: the lock-keeper's spare key hangs behind the tide board.";

/// A rig whose recall is live in front of the model (`[memory] mode =
/// "live"`, as the owner's install runs it), the stand-in index answering
/// `KEY_NOTE`'s session for every message, and a verdict's wait long enough
/// that a loaded machine never makes one late. With the note's node id.
fn recalling(jev: &FakeJev, n: usize) -> (Rig, String) {
    let r = rig(Some(jev), n, |c| {
        c.memory.mode = crate::config::MemoryMode::Live;
        c.routing.max_wait_ms = 5_000;
        glm_placements(c);
    });
    let notes = crate::tests_recall::session(&r.core, None, &[KEY_NOTE]);
    let ask = crate::tests_recall::index_of(&r.core, vec![notes.clone()]);
    r.core.runner.memory.set_ask(ask);
    let note = r.core.store.session_nodes(&notes).unwrap()[0].1.id.clone();
    (r, note)
}

/// A session's `Recall` nodes.
fn recall_nodes(core: &Core, sid: &str) -> Vec<crate::node::Node> {
    let nodes = core.store.session_nodes(sid).unwrap().into_iter();
    nodes
        .map(|(_, n)| n)
        .filter(|n| matches!(n.body, crate::node::Body::Recall { .. }))
        .collect()
}

/// The edges into `node`: each `Recall` node's `derived_from` to its source.
fn edges_into(core: &Core, node: &str) -> usize {
    let scope = crate::graph::Edge::scope_into(node);
    let records = core.store.scope_after(&scope, 0).unwrap();
    records
        .iter()
        .filter(|r| r.kind == theseus_store::kinds::EDGE)
        .count()
}

/// A request's message that carries the recalled note.
fn carries_note(m: &Value) -> bool {
    let m = m.to_string();
    m.contains("[Recalled by the harness") || m.contains("tide board")
}

/// A quick pick's later loop keeps its recall (theseus-pa1xx): once the
/// first loop's plan frame has written the `Recall` node, the next compile
/// lets that node through with its window, and 35a's check admits it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quick_picks_later_loop_keeps_its_recall() {
    use crate::provider::Scripted;
    let jev = FakeJev::start().unwrap();
    mode(&jev, "quick", 0.95);
    let haiku = Arc::new(FakeProvider::scripted(vec![
        Scripted::tools("", &[("t1", "job_read", serde_json::json!({}))]),
        Scripted::text("Behind the tide board."),
    ]));
    let p = haiku.clone();
    let r = rig_parts(
        Some(&jev),
        1,
        |c| {
            c.memory.mode = crate::config::MemoryMode::Live;
            c.routing.max_wait_ms = 5_000;
        },
        move |parts| {
            parts.providers.insert("anthropic".into(), p);
        },
    );
    let notes = crate::tests_recall::session(&r.core, None, &[KEY_NOTE]);
    let ask = crate::tests_recall::index_of(&r.core, vec![notes]);
    r.core.runner.memory.set_ask(ask);
    let msg = "Call the job_read tool once, then say where the lock-keeper keeps the spare key.";
    let res = turn(&r.core, None, msg, None).await;
    assert_eq!(res.route.as_ref().unwrap().reason, "verdict");
    assert_eq!((res.tool_calls, res.recalled), (1, 1));
    let reqs = haiku.requests();
    assert_eq!(reqs.len(), 2, "two loops");
    for (i, q) in reqs.iter().enumerate() {
        let n = q.messages.iter().filter(|m| carries_note(m)).count();
        assert_eq!(n, 1, "loop {i} carries the note once: {:?}", q.messages);
    }
    assert!(unadmitted(&r.core).is_empty());
}

/// A non-trivial routed turn still writes and sends its recall, unchanged
/// (theseus-n7nc): the row held while routing decided is recorded once the
/// route is known, and says `ran`. A switch (Opus, compiled again on its
/// profile) and a verdict that keeps the session's own (Sonnet: the first
/// compile is the one used) each send the note after the message, write the
/// `Recall` node and its edge, and count the note in the footer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_routed_turn_still_writes_and_sends_its_recall() {
    let jev = FakeJev::start().unwrap();
    let (r, note) = recalling(&jev, 2);
    for (verdict, profile, model) in [
        ("sophisticated", "opus", "claude-opus-5-5"),
        ("chat", "sonnet", "claude-sonnet-5-5"),
    ] {
        mode(&jev, verdict, 0.95);
        let ask = "Where does the lock-keeper keep the spare key?";
        let res = turn(&r.core, None, ask, None).await;
        assert_eq!(
            (res.profile.as_str(), res.recalled),
            (profile, 1),
            "{verdict}"
        );
        let q = r.claude.requests().pop().unwrap();
        assert_eq!(q.model, model);
        let (last, before) = q.messages.split_last().unwrap();
        assert!(carries_note(last), "{verdict}: the note, after the message");
        assert!(!before.iter().any(carries_note), "{verdict}");
        let nodes = recall_nodes(&r.core, &res.session_id);
        assert_eq!(nodes.len(), 1, "{verdict}: its Recall node");
        let crate::node::Body::Recall { recall_id, .. } = &nodes[0].body else {
            unreachable!()
        };
        let rows = crate::tests_recall::recalls(&r.core, &res.session_id);
        assert_eq!(rows.len(), 1, "{verdict}: one recall row");
        assert_eq!(
            (rows[0].recall_id.as_str(), rows[0].outcome.as_str()),
            (recall_id.as_str(), "ran"),
            "{verdict}"
        );
    }
    assert_eq!(
        edges_into(&r.core, &note),
        2,
        "each turn's node, into the note"
    );
}

/// A switched turn's recall drops reach the compilation it stores
/// (theseus-3urn). Recall's pack has room for one of the two heron notes, so
/// it drops the other for its budget. On a switch, the first compile (on the
/// session's profile, then discarded) took the drops, and the stored one, on
/// Opus, named none; a verdict that keeps the first compile stored them, and
/// still does.
///
/// The switch is the whole of it, so the turn must have its verdict, and two
/// bounds stand between it and one. The build's `judge.total_secs` was 1 s
/// (`tests_judge::judge_config` now gives 10 s, and this rig 30 s), and a
/// second would bound the `route.v1` call itself (`Urgency::Live`), so on a
/// loaded host the call was abandoned
/// before it answered, the turn read `no_verdict` and ran on the session's
/// own profile, and this test failed on the profile -- the only red of an
/// otherwise green gate, about 1 run in 12 (theseus-2yh04). It is raised here
/// past any turn's work, as `held` and every other test here that asserts a
/// switch already do. The turn's own wait is raised with it: 5 s is
/// `Config::validate`'s cap on `routing.max_wait_ms`, so it is set in `Parts`,
/// after the config is validated (theseus-ler3c). Neither bound times
/// anything here -- each ends as the verdict lands, so a quick one costs
/// nothing -- and both stay well inside nextest's 120 s kill, so a verdict
/// that never comes still fails on the assertion rather than as a hang.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_switched_turns_compilation_names_its_recall_drops() {
    let jev = FakeJev::start().unwrap();
    let r = rig_parts(
        Some(&jev),
        2,
        |c| {
            c.memory.mode = crate::config::MemoryMode::Live;
            c.memory.recall_budget_tokens = 30;
            c.judge.total_secs = 30;
        },
        |p| p.cfg.routing.max_wait_ms = 30_000,
    );
    // Each note 21 tokens: one fits the pack, two do not.
    let notes = crate::tests_recall::session(
        &r.core,
        None,
        &[
            "the heron nests by the weir in spring, and the reeds there are cut back each autumn",
            "the heron fishes at dawn by the mill, where the race runs shallow over the stones",
        ],
    );
    let ask = crate::tests_recall::index_of(&r.core, vec![notes.clone()]);
    r.core.runner.memory.set_ask(ask);
    let ids: Vec<String> = r
        .core
        .store
        .session_nodes(&notes)
        .unwrap()
        .into_iter()
        .map(|(_, n)| n.id)
        .collect();
    for (verdict, profile) in [("sophisticated", "opus"), ("chat", "sonnet")] {
        mode(&jev, verdict, 0.95);
        let res = turn(&r.core, None, "Where does the heron nest and fish?", None).await;
        assert_eq!(
            (res.profile.as_str(), res.recalled),
            (profile, 1),
            "{verdict}"
        );
        let s = session(&r.core, &res.session_id);
        let c = r
            .core
            .store
            .get_compilation(s.compilation_id.as_deref().unwrap())
            .unwrap()
            .unwrap();
        let budget = c.budget.expect("a budget report");
        let dropped: Vec<&str> = budget
            .dropped
            .iter()
            .filter(|d| d.tier == "recall")
            .filter_map(|d| d.node_id.as_deref())
            .collect();
        assert_eq!(dropped.len(), 1, "{verdict}: {budget:?}");
        assert!(ids.iter().any(|id| id == dropped[0]), "{verdict}");
    }
}

/// The `context.unadmitted` rows.
fn unadmitted(core: &Core) -> Vec<Value> {
    let rows: Vec<(u64, LedgerRow)> = core.store.ledger_tail(2000).unwrap();
    rows.into_iter()
        .filter(|(_, r)| r.kind == "context.unadmitted")
        .map(|(_, r)| r.data)
        .collect()
}

//! A session's hold is a pin (the owner's decision of 2026-12-02 18:58: "stay on X" means every message runs on X
//! until it is let go): every turn of a held session runs on the held profile at that profile's own effort, and
//! routing moves none of them. Each path a held session's turns take, through the core, with the fake Jev saying
//! another model and another effort: a person's message (`turn.submit`), the driver's continuation (a failed turn's
//! retry), a wake's turn, a task's turns (its brief and its checkpoints), a conversation turn's checkpoints, and
//! route.v14's unsure rule and route.v13's warm-cache guard. Letting go gives the session back to routing, a turn's
//! own `-P` still outranks the hold (as the hold outranks `profile use`: `rpc::tests_live_pin`), and a hold is no
//! correction of routing on route.v1's ladder or in the learning loop's `chosen` rule.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_kernel::ExecState;
use theseus_protocol::ops::SessionProfileParams;
use theseus_protocol::task_start::TaskStartParams;
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::catalog::{CatalogRow, LongPrompt};
use crate::compiler::effort::effective;
use crate::config::Effort;
use crate::ledger::LedgerRow;
use crate::policy::Posture;
use crate::provider::{FakeProvider, ProviderError, Scripted};
use crate::routing::model::{OPUS, SONNET};
use crate::rpc::Core;
use crate::session::SessionRecord;
use crate::test_support::{owner_cli as cli, until_event};
use crate::tests_route::{decided, rig, rig_parts, session, turn, Rig};
use crate::tests_route_open::says;
use crate::tests_turn_checkpoint::{checkpoints, loops, ASK};
use crate::Config;

const HAIKU: &str = "claude-haiku-5-5";

/// A conversation with no turn yet.
fn conversation(core: &Core) -> String {
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    rec.session_id
}

/// Hold `sid` to `profile`, or let go (`None`), as the owner from the CLI (`theseus sessions model`).
fn hold(core: &Core, sid: &str, profile: Option<&str>) {
    let p = SessionProfileParams {
        session_id: sid.into(),
        profile: profile.map(str::to_string),
        author: None,
        discord: None,
    };
    let got = core.session_set_profile(&p, &cli()).unwrap();
    assert_eq!(
        (got.refused, got.profile.as_deref()),
        (None, profile),
        "the hold is as asked"
    );
}

/// A person's message through `turn.submit`, the only door one takes, with `extra` params: the response, its
/// error kept.
async fn submit(
    core: &Arc<Core>,
    sid: &str,
    input: &str,
    extra: Value,
) -> theseus_protocol::Response {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let mut params = json!({"session_id": sid, "input": input});
    let fields = extra.as_object().unwrap().clone();
    params.as_object_mut().unwrap().extend(fields);
    let (client, server) = tokio::io::duplex(64 * 1024);
    let (sr, sw) = tokio::io::split(server);
    let srv = tokio::spawn(core.clone().serve_connection(sr, sw, "test".into()));
    let (cr, mut cw) = tokio::io::split(client);
    let req = theseus_protocol::Request::new(theseus_protocol::Id::Num(1), "turn.submit", params);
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
    r
}

/// [`submit`], answered.
async fn say(core: &Arc<Core>, sid: &str, input: &str, extra: Value) -> TurnSubmitResult {
    let r = submit(core, sid, input, extra).await;
    assert!(r.error.is_none(), "{:?}", r.error);
    serde_json::from_value(r.result.unwrap()).unwrap()
}

/// The route's reason, as the turn's result says it.
fn reason(res: &TurnSubmitResult) -> &str {
    res.route.as_ref().map_or("", |r| r.reason.as_str())
}

/// Each request's model, and the effort it ran at.
fn ran(p: &FakeProvider) -> Vec<(String, Option<Effort>)> {
    p.requests()
        .iter()
        .map(|q| (q.model.clone(), effective(q)))
        .collect()
}

/// `n` requests, all on Haiku at the `haiku` profile's own `low`.
fn on_haiku_low(n: usize) -> Vec<(String, Option<Effort>)> {
    vec![(HAIKU.to_string(), Some(Effort::Low)); n]
}

/// The route rig with `claude` as the `anthropic` provider.
fn rig_with(jev: &FakeJev, claude: &Arc<FakeProvider>, tweak: impl FnOnce(&mut Config)) -> Rig {
    let provider = claude.clone();
    rig_parts(Some(jev), 0, tweak, move |p| {
        p.providers.insert("anthropic".into(), provider);
    })
}

/// The route pack's questions Jev was asked, by id.
fn asked(jev: &FakeJev) -> Vec<String> {
    jev.seen()
        .iter()
        .flat_map(|s| {
            s.body["questions"]
                .as_object()
                .map(|q| q.keys().cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        })
        .collect()
}

/// The `haiku` profile is the template's, at its own `low`, which no answer of Jev's below names.
fn haiku_is_low(core: &Core) {
    assert_eq!(core.cfg.profile("haiku").unwrap().effort, Some(Effort::Low));
}

/// A held message runs on the hold at the profile's own effort whatever Jev would pick, and Jev is not asked the
/// model or the effort; the row says it was held. Before the hold was a pin, Jev moved it (the live finding of
/// 2026-12-02: a held Sol session's first turn ran at Jev's `low`, its second on Haiku).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_message_runs_on_the_hold_at_the_profiles_own_effort() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.97);
    let r = rig(Some(&jev), 2, |_| {});
    haiku_is_low(&r.core);
    let sid = conversation(&r.core);
    hold(&r.core, &sid, Some("haiku"));
    for input in [
        "Design the memory layer for a million turns.",
        "And its index?",
    ] {
        let res = say(&r.core, &sid, input, json!({})).await;
        assert_eq!(
            (res.profile.as_str(), res.model.as_str(), reason(&res)),
            ("haiku", HAIKU, "pinned"),
            "{:?}",
            res.route
        );
    }
    assert_eq!(ran(&r.claude), on_haiku_low(2));
    let rows = decided(&r.core.store);
    assert_eq!(rows.len(), 2, "{rows:?}");
    for d in &rows {
        assert_eq!(
            (
                d["reason"].as_str(),
                d["detail"].as_str(),
                d["switch"].as_bool()
            ),
            (Some("pinned"), Some("held to haiku"), Some(false)),
            "{d}"
        );
        assert!(d["pick"].is_null(), "Jev picked nothing: {d}");
        assert_eq!(
            (&d["effort"], &d["effort_reason"], &d["effort_ran"]),
            (&Value::Null, &json!("recorded"), &json!("low")),
            "Jev was asked no effort; the row says the profile's own, which ran: {d}"
        );
        assert_eq!(d["effort_applied"], false, "{d}");
    }
    assert!(
        session(&r.core, &sid).routed.is_none(),
        "routing kept nothing"
    );
    // A pin with one persona asks the route pack nothing (issue 46): a moment more, and no model or effort question.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let asked = asked(&jev);
    assert!(
        !asked
            .iter()
            .any(|q| q.ends_with("/model") || q.ends_with("/effort")),
        "{asked:?}"
    );
}

/// A pinned turn's row says the effort its request carried, as the compiler put it on the wire: for a model that thinks
/// implicitly (GLM, DeepSeek), the nearest of the three levels it takes. A held GLM profile at `medium` and at `xhigh`
/// sends `high`, and its row says `high`, recorded only (a look at the effort row, R3-B1).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_implicit_models_row_says_the_level_its_request_carried() {
    for level in [Effort::Medium, Effort::Xhigh] {
        let jev = FakeJev::start().unwrap();
        says(&jev, "opus", "max", 0.97);
        let r = rig(Some(&jev), 1, |c| {
            c.set_profile_effort("glm", Some(level));
        });
        let sid = conversation(&r.core);
        hold(&r.core, &sid, Some("glm"));
        let res = say(&r.core, &sid, "Rename the call sites.", json!({})).await;
        assert_eq!(
            (res.profile.as_str(), reason(&res)),
            ("glm", "pinned"),
            "{level:?}"
        );
        let req = &r.zai.requests()[0];
        assert_eq!(
            req.output_config,
            Some(json!({"effort": "high"})),
            "{level:?} goes as high"
        );
        let d = &decided(&r.core.store)[0];
        assert_eq!(
            (&d["effort"], &d["effort_reason"], &d["effort_ran"]),
            (&Value::Null, &json!("recorded"), &json!("high")),
            "{level:?}: {d}"
        );
        assert_eq!(d["effort_applied"], false, "{d}");
    }
}

/// Letting go gives the session back to routing from its next message, from its own base: the held turn ended the move
/// routing made before the hold (as a held turn did while a hold was routed), and Jev's model and effort run again.
/// The pins' count follows the hold.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn letting_go_gives_the_session_back_to_routing_from_its_own_base() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "haiku", "low", 0.97);
    let r = rig(Some(&jev), 3, |_| {});
    let sid = conversation(&r.core);
    let moved = say(&r.core, &sid, "Say hello.", json!({})).await;
    assert_eq!(
        (moved.profile.as_str(), reason(&moved)),
        ("haiku", "verdict")
    );
    assert!(session(&r.core, &sid).routed.is_some(), "routing moved it");
    hold(&r.core, &sid, Some("opus"));
    let pins = r.core.profile_pins().unwrap();
    assert_eq!((pins.pinned_sessions, pins.pins.len()), (1, 1));
    let held = say(&r.core, &sid, "Design the memory layer.", json!({})).await;
    assert_eq!((held.profile.as_str(), reason(&held)), ("opus", "pinned"));
    assert!(
        session(&r.core, &sid).routed.is_none(),
        "the hold ended routing's move"
    );
    hold(&r.core, &sid, None);
    let pins = r.core.profile_pins().unwrap();
    assert_eq!((pins.pinned_sessions, pins.pins.len()), (0, 0));
    says(&jev, "opus", "max", 0.97);
    let free = say(&r.core, &sid, "And its index?", json!({})).await;
    let route = free.route.as_ref().unwrap();
    assert_eq!(
        (
            free.profile.as_str(),
            route.reason.as_str(),
            route.from.as_str()
        ),
        ("opus", "verdict", "sonnet"),
        "routed again, from the session's own base"
    );
    let last = r.claude.requests().last().cloned().unwrap();
    assert_eq!(
        (last.model.as_str(), effective(&last)),
        (OPUS, Some(Effort::Max)),
        "Jev's model and Jev's effort again"
    );
}

/// A turn's own profile (`-P`) still outranks the hold, for that turn; a pane's carried one does not, and the next
/// message is held again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turns_own_profile_outranks_the_hold_for_that_turn() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.97);
    let r = rig(Some(&jev), 3, |_| {});
    let sid = conversation(&r.core);
    hold(&r.core, &sid, Some("haiku"));
    let own = say(
        &r.core,
        &sid,
        "Weigh the two designs.",
        json!({"profile": "sonnet"}),
    )
    .await;
    assert_eq!((own.profile.as_str(), reason(&own)), ("sonnet", "pinned"));
    let carried = json!({"profile": "sonnet", "carried": true});
    let pane = say(&r.core, &sid, "And the other?", carried).await;
    assert_eq!((pane.profile.as_str(), reason(&pane)), ("haiku", "pinned"));
    let back = say(&r.core, &sid, "Thanks.", json!({})).await;
    assert_eq!((back.profile.as_str(), reason(&back)), ("haiku", "pinned"));
    let details: Vec<Value> = decided(&r.core.store)
        .iter()
        .map(|d| d["detail"].clone())
        .collect();
    assert_eq!(
        details,
        [
            json!("-P sonnet"),
            json!("held to haiku"),
            json!("held to haiku")
        ]
    );
}

/// The driver's continuation of a held conversation, here a failed message's retry, runs on the hold at its effort:
/// `target_for_session`, what every continuation, wake, report and task's turn runs on, marks it pinned.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_conversations_continuation_runs_on_the_hold_at_its_effort() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.97);
    let claude = Arc::new(FakeProvider::scripted(vec![
        Scripted::Fail(ProviderError::Overloaded {
            message: "overloaded_error".into(),
        }),
        Scripted::text("Back with the tide table."),
    ]));
    // A failed turn is the driver's to retry: none inside the turn.
    let r = rig_with(&jev, &claude, |c| c.model.retries.transient = 0);
    let sid = conversation(&r.core);
    hold(&r.core, &sid, Some("haiku"));
    let (live, _) = r.core.live_profile();
    let next = r
        .core
        .runner
        .target_for_session(&session(&r.core, &sid), &live)
        .unwrap();
    assert_eq!(
        (next.profile.as_str(), next.chosen.as_deref()),
        ("haiku", Some("held to haiku"))
    );
    let failed = submit(&r.core, &sid, "Design the memory layer.", json!({})).await;
    assert!(failed.error.is_some(), "the message's model call fails");
    let exec = session(&r.core, &sid).execution_id.unwrap();
    let e = r.core.kernel.execution(&exec).unwrap().unwrap();
    assert_eq!(
        (e.state.as_str(), e.resume_pending),
        ("queued", true),
        "the failure queued its retry"
    );
    let retry = r.core.continue_execution(&exec).await.unwrap().unwrap();
    assert!(retry.continuation);
    assert_eq!(
        (retry.profile.as_str(), retry.output.as_str()),
        ("haiku", "Back with the tide table.")
    );
    assert_eq!(ran(&claude), on_haiku_low(2));
}

/// A held continuation keeps the move routing made before the hold, and its base (`routed.from`), as continuations
/// always have: a task's base lives nowhere else, and its checkpoints and route.v14's unsure rule read it again once
/// the hold is let go (the first review's B1). Here on a conversation, by the same path a task's turns take (the
/// driver's, with no input): a message routing moves to Haiku fails, the session is held on Opus, and the driver's
/// retry runs held. Once the hold is let go, an unsure answer leans the session up from Haiku to its own Sonnet, from
/// the move the held turn kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_continuation_keeps_routings_move_and_its_base() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "haiku", "low", 0.97);
    let claude = Arc::new(FakeProvider::scripted(vec![
        Scripted::Fail(ProviderError::Overloaded {
            message: "overloaded_error".into(),
        }),
        Scripted::text("Back with the tide table."),
        Scripted::text("Sure."),
    ]));
    let r = rig_with(&jev, &claude, |c| c.model.retries.transient = 0);
    let sid = conversation(&r.core);
    let failed = submit(&r.core, &sid, "Say hello.", json!({})).await;
    assert!(failed.error.is_some(), "the message's model call fails");
    let moved = session(&r.core, &sid).routed;
    let m = moved.clone().expect("routing moved it");
    assert_eq!(
        (m.profile.as_deref(), m.from.as_deref()),
        (Some("haiku"), Some("sonnet"))
    );
    hold(&r.core, &sid, Some("opus"));
    let exec = session(&r.core, &sid).execution_id.unwrap();
    let retry = r.core.continue_execution(&exec).await.unwrap().unwrap();
    assert_eq!((retry.profile.as_str(), retry.continuation), ("opus", true));
    assert_eq!(
        session(&r.core, &sid).routed,
        moved,
        "the held continuation kept the move and its base"
    );
    hold(&r.core, &sid, None);
    says(&jev, "haiku", "high", 0.31);
    let after = say(&r.core, &sid, "And now?", json!({})).await;
    let route = after.route.as_ref().unwrap();
    assert_eq!(
        (
            after.profile.as_str(),
            route.reason.as_str(),
            route.from.as_str()
        ),
        ("sonnet", "unsure", "haiku"),
        "{route:?}"
    );
    let models: Vec<String> = claude.requests().iter().map(|q| q.model.clone()).collect();
    assert_eq!(models, [HAIKU, OPUS, SONNET]);
}

/// A held conversation's wake: the turn the driver runs at its time, the note its input, is on the hold at its effort.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_conversations_wake_runs_on_the_hold_at_its_effort() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.97);
    let claude = Arc::new(FakeProvider::scripted(vec![
        Scripted::tools(
            "Setting it.",
            &[(
                "t_wake",
                "wake_at",
                json!({"after": "2s", "note": "check the tide tables"}),
            )],
        ),
        Scripted::text("Wake set."),
        Scripted::text("Checked the tide tables."),
    ]));
    let r = rig_with(&jev, &claude, |c| c.policy.enforcement = Posture::Notify);
    tokio::spawn(crate::harness::drive(r.core.clone()));
    let sid = conversation(&r.core);
    hold(&r.core, &sid, Some("haiku"));
    let set = say(
        &r.core,
        &sid,
        "Wake me to check the tide tables.",
        json!({}),
    )
    .await;
    assert_eq!(reason(&set), "pinned");
    until_event("the wake's turn", || claude.requests().len() == 3).await;
    let wake = serde_json::to_string(&claude.requests()[2].messages).unwrap();
    assert!(wake.contains("⏰ wake"), "the wake's turn: {wake}");
    assert_eq!(ran(&claude), on_haiku_low(3));
    // Since issue 79 a conversation's wake is judged as a message is: held, its row says so, as the message's
    // does, and Jev's Opus moved nothing.
    until_event("the wake's route row", || decided(&r.core.store).len() == 2).await;
    for d in decided(&r.core.store) {
        assert_eq!(
            (
                d["reason"].as_str(),
                d["detail"].as_str(),
                d["switch"].as_bool()
            ),
            (Some("pinned"), Some("held to haiku"), Some(false)),
            "{d}"
        );
    }
}

/// A task the owner started with no profile (its brief would pick its model, its checkpoints move it), held before it
/// starts: every loop of it runs on the hold at its effort, and neither its brief nor a checkpoint is asked of it,
/// though its loops keep failing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_tasks_turns_take_no_brief_and_no_checkpoint() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.97);
    jev.script_when(
        "failing: 3 failed",
        None,
        "model",
        Jev::Choice {
            option: "sonnet".into(),
            confidence: 0.95,
        },
    );
    let claude = Arc::new(FakeProvider {
        delay_ms: 60,
        ..FakeProvider::scripted(loops(8))
    });
    let r = rig_with(&jev, &claude, |c| c.name_every_provider_key());
    r.core.push.ensure(&r.core).await.unwrap();
    tokio::spawn(crate::harness::drive(r.core.clone()));
    let p = TaskStartParams {
        start_after_ms: Some(1_500),
        ..crate::tests_task_brief::params(crate::tests_task_brief::BRIEF, None)
    };
    let started = r.core.task_start(&p, cli()).unwrap();
    // As a checkpoint leaves a task it moved: the move, and the task's base, which lives nowhere else.
    let moved = crate::routing::Routed {
        profile: Some("opus".into()),
        from: Some("sonnet".into()),
        hold: None,
    };
    let mut rec = session(&r.core, &started.session_id);
    rec.routed = Some(Box::new(moved.clone()));
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    hold(&r.core, &started.session_id, Some("haiku"));
    let id = started.session_id.replacen("ses_", "exe_", 1);
    until_event("the held task's turn", || {
        crate::tests_tasks::exec(&r.core, &id).state == ExecState::Complete
    })
    .await;
    assert_eq!(ran(&claude), on_haiku_low(9));
    let rows = decided(&r.core.store);
    assert!(
        rows.iter()
            .all(|d| d["source"] != "task checkpoint" && d["source"] != "task brief"),
        "{rows:?}"
    );
    assert_eq!(
        session(&r.core, &started.session_id).routed,
        Some(Box::new(moved)),
        "the held task kept its base for after the hold"
    );
}

/// A held conversation's turn whose loops keep failing asks no checkpoint: every loop stays on the hold at its effort.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_turn_asks_no_checkpoint_however_its_loops_go() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.97);
    jev.script_when(
        "failing: 3 failed",
        None,
        "model",
        Jev::Choice {
            option: "sonnet".into(),
            confidence: 0.95,
        },
    );
    let claude = Arc::new(FakeProvider {
        delay_ms: 60,
        ..FakeProvider::scripted(loops(8))
    });
    let r = rig_with(&jev, &claude, |_| {});
    let sid = conversation(&r.core);
    hold(&r.core, &sid, Some("haiku"));
    let res = say(&r.core, &sid, ASK, json!({})).await;
    assert_eq!(reason(&res), "pinned", "{:?}", res.route);
    assert_eq!(ran(&claude), on_haiku_low(9));
    assert!(checkpoints(&r).is_empty());
}

/// Haiku 5.5 at its long tier's published prices from the first token, so it costs more than a warm Sonnet cache.
fn haiku_long(c: &mut Config) {
    let tier = LongPrompt {
        above_tokens: 1,
        input_per_mtok: 0.50,
        output_per_mtok: 2.50,
        cache_read_per_mtok: 0.05,
        cache_write_per_mtok: 0.625,
        cache_write_1h_per_mtok: 1.00,
    };
    let row = CatalogRow {
        long_prompt: Some(tier),
        ..Default::default()
    };
    c.catalog.insert(HAIKU.into(), row);
}

/// route.v13's warm-cache guard and the cache hold, and route.v14's unsure rule, run only where routing decides, so
/// never on a held turn. Unheld, this session's three turns would read `cache_hold` (a held switch to Haiku), then
/// `cache_hold` again (the guard: Haiku costs more than Sonnet's warm cache), then `unsure` (an answer under its
/// bar); held, each is pinned on Sonnet at the profile's own effort, and Jev's levels never reach a request.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_cache_rules_and_the_unsure_rule_never_act_on_a_held_turn() {
    let jev = FakeJev::start().unwrap();
    let r = rig(Some(&jev), 3, |c| {
        c.routing.cold_switch_tokens = 1;
        haiku_long(c);
    });
    let sid = conversation(&r.core);
    hold(&r.core, &sid, Some("sonnet"));
    says(&jev, "haiku", "low", 0.95);
    let one = say(&r.core, &sid, "What does the manifest hold?", json!({})).await;
    let two = say(&r.core, &sid, "Thanks. Is that all?", json!({})).await;
    says(&jev, "haiku", "high", 0.31);
    let three = say(&r.core, &sid, "And the rest of it?", json!({})).await;
    for res in [&one, &two, &three] {
        assert_eq!(
            (res.profile.as_str(), reason(res)),
            ("sonnet", "pinned"),
            "{:?}",
            res.route
        );
    }
    let reqs = r.claude.requests();
    let models: Vec<&str> = reqs.iter().map(|q| q.model.as_str()).collect();
    assert_eq!(models, [SONNET; 3]);
    assert!(
        reqs.iter().all(|q| effective(q).is_none()),
        "Sonnet's profile leaves effort to the model: Jev's level never reached it"
    );
    assert!(session(&r.core, &sid).routed.is_none());
}

/// route.v1's ladder events today: `pinned` ones.
fn ladder_pins(core: &Core) -> usize {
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

/// The owner's pin of another profile within 10 minutes after a routed turn is route.v1's ladder event (26a); a
/// hold made then is not, though it is a pin: it is the owner's standing choice for the session, often made by the
/// very message routing placed, and it never counted while it was routed. Nor is a pin after a held turn, a
/// message's or a continuation's (the first review's B2), which is no pin after a routed turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hold_after_a_routed_turn_is_no_ladder_event_where_a_pin_is() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.97);
    let mut script = vec![Scripted::text("Fine."); 8];
    script[3] = Scripted::Fail(ProviderError::Overloaded {
        message: "overloaded_error".into(),
    });
    let claude = Arc::new(FakeProvider::scripted(script));
    let r = rig_with(&jev, &claude, |c| c.model.retries.transient = 0);
    // A routed message, the hold, a held message, then a -P.
    let one = turn(&r.core, None, "Weigh the two designs.", None).await;
    assert_eq!((one.profile.as_str(), reason(&one)), ("opus", "verdict"));
    hold(&r.core, &one.session_id, Some("haiku"));
    let held = say(&r.core, &one.session_id, "And the index?", json!({})).await;
    assert_eq!((held.profile.as_str(), reason(&held)), ("haiku", "pinned"));
    let own = json!({"profile": "sonnet"});
    let after = say(&r.core, &one.session_id, "And the log?", own).await;
    assert_eq!(
        (after.profile.as_str(), reason(&after)),
        ("sonnet", "pinned")
    );
    // A routed message whose call fails, the hold, the driver's held retry, then a -P.
    let b = conversation(&r.core);
    let failed = submit(&r.core, &b, "Weigh these two too.", json!({})).await;
    assert!(failed.error.is_some(), "its model call fails");
    hold(&r.core, &b, Some("haiku"));
    let exec = session(&r.core, &b).execution_id.unwrap();
    let retry = r.core.continue_execution(&exec).await.unwrap().unwrap();
    assert_eq!(
        (retry.profile.as_str(), retry.continuation),
        ("haiku", true)
    );
    let own = json!({"profile": "sonnet"});
    let after = say(&r.core, &b, "And theirs?", own).await;
    assert_eq!(
        (after.profile.as_str(), reason(&after)),
        ("sonnet", "pinned")
    );
    // The control: a routed message, then a -P, with no hold between.
    let two = turn(&r.core, None, "Weigh the other two.", None).await;
    assert_eq!(two.profile, "opus");
    let pin = turn(&r.core, Some(&two.session_id), "And theirs?", Some("haiku")).await;
    assert_eq!(reason(&pin), "pinned");
    let t0 = Instant::now();
    while ladder_pins(&r.core) == 0 {
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "the pin landed none"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(ladder_pins(&r.core), 1, "the pin's, and none for the hold");
}

/// A judgment of the route pack, live, in `session`, at `at_ms`, its model answer `opus`.
fn route_seen(id: &str, session: &str, at_ms: u64) -> crate::learning::Seen {
    use crate::tests_learning::{choice, judgment};
    let answers = vec![choice("model", "opus", 0.95, &["haiku", "sonnet", "opus"])];
    let mut j = judgment(id, "route.v24", answers, json!({"session": session}), 300);
    j.mode = theseus_judge::Mode::Live;
    crate::learning::Seen {
        position: at_ms,
        at_ms,
        row_ms: at_ms,
        judgment: j,
    }
}

/// The learning loop's `chosen` rule labels a routed turn's model answer by the owner's pin of the session's next
/// message; a hold made then labels nothing: it says what the owner wants of the conversation, not that the routed
/// message's model was wrong (and it may name a model Jev cannot offer).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hold_after_a_routed_turn_labels_nothing_where_a_pin_does() {
    let r = rig(None, 0, |_| {});
    let now = theseus_protocol::now_unix_ms();
    let mut scope = crate::learning::Scope::default();
    // The owner's choice for the next message is in its route row: Jev is not asked there (issue 176).
    for (session, id, chose) in [
        ("ses_held", "jdg_routed_a", "held to haiku"),
        ("ses_pinned", "jdg_routed_b", "-P haiku"),
    ] {
        let seen = route_seen(id, session, now - 60_000);
        scope.judgments.insert(id.into(), vec![seen]);
        let mut row = crate::ledger::LedgerRow::new(
            theseus_protocol::LedgerKind::RouteDecided,
            Some(session),
            Some("trn_next"),
            json!({"reason": "pinned", "detail": chose}),
        );
        row.at_unix_ms = now - 30_000;
        let rec = theseus_store::NewRecord::json(theseus_store::kinds::LEDGER, None, &row);
        r.core.store.append(&[rec.unwrap()]).unwrap();
    }
    let got = r.core.system_labels("route", &scope, now);
    let labels: Vec<(&str, &str, &Value)> = got
        .iter()
        .map(|l| (l.judgment.as_str(), l.rule, &l.label))
        .collect();
    assert_eq!(labels, [("jdg_routed_b", "chosen", &json!("haiku"))]);
}

//! `theseus profile use` is an operator's pin when route.v10 acts (theseus-h66v4
//! row 3, finding A): someone who runs it has named a model as plainly as one
//! who passes `-P`, so the model is honored, `reason = pinned`, and Jev is not
//! asked the model. Under route.v8 it is what it always was, the baseline Jev
//! routes from.

use serde_json::Value;
use theseus_judge::fake::FakeJev;
use theseus_protocol::{
    method, Id, Message, ProfileUseParams, Request, TurnSubmitParams, TurnSubmitResult,
};

use super::tests::roundtrip;
use crate::routing::model::OPUS;
use crate::tests_route::decided;
use crate::tests_route_open::{open, says};

const DESIGN: &str = "design the memory layer for a million turns";

fn use_profile(id: u64, name: &str) -> Request {
    Request::new(
        Id::Num(id),
        method::PROFILE_USE,
        ProfileUseParams { name: name.into() },
    )
}

pub(super) fn ask(id: u64, input: &str, profile: Option<&str>) -> Request {
    ask_in(id, input, profile, None, false)
}

/// [`ask`] in `session`, as a pane that carries its last turn's profile (`carried`) sends it.
fn ask_in(
    id: u64,
    input: &str,
    profile: Option<&str>,
    session: Option<&str>,
    carried: bool,
) -> Request {
    Request::new(
        Id::Num(id),
        method::TURN_SUBMIT,
        TurnSubmitParams {
            surface: None,
            dir: None,
            carried,
            prompt: None,
            session_id: session.map(str::to_string),
            input: input.into(),
            profile: profile.map(str::to_string),
            provider: None,
            model: None,
            author: None,
            attachments: vec![],
            reply_to: None,
            opened_from: None,
            thread: None,
            speaking: None,
            in_reply_to: None,
            route_at_ms: None,
            deadline_secs: None,
            via: None,
            messages: vec![],
        },
    )
}

/// `profile use`, answered, and only then the turn: the daemon does not order
/// the two on one connection (`profile.use` names no session), so a test that
/// means "after" waits for the answer.
async fn after_use(
    core: &std::sync::Arc<crate::rpc::Core>,
    name: &str,
    turn: Request,
) -> TurnSubmitResult {
    let used = roundtrip(core.clone(), vec![use_profile(1, name)]).await;
    assert!(used
        .iter()
        .any(|m| matches!(m, Message::Response(r) if r.error.is_none())));
    result(&roundtrip(core.clone(), vec![turn]).await, 2)
}

pub(super) fn result(msgs: &[Message], id: u64) -> TurnSubmitResult {
    msgs.iter()
        .find_map(|m| match m {
            Message::Response(r) if r.id == Id::Num(id) => Some(r),
            _ => None,
        })
        .and_then(|r| r.result.clone())
        .map(|v| serde_json::from_value(v).unwrap())
        .unwrap_or_else(|| panic!("no result for {id}: {msgs:?}"))
}

/// W40 as the design words it: `theseus profile use haiku`, then a Fable-shaped
/// question, with Jev saying Fable at 0.97: it stays on Haiku, pinned, and the
/// model question was never put to Jev.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn profile_use_is_a_pin_when_route_v10_acts() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "fable", "max", 0.97);
    let o = open(&jev, 1, |_| {});
    let res = after_use(&o.r.core, "haiku", ask(2, DESIGN, None)).await;
    assert_eq!(
        (res.profile.as_str(), res.model.as_str()),
        ("haiku", "claude-haiku-5-5")
    );
    assert_eq!(res.route.as_ref().unwrap().reason, "pinned");
    assert_eq!(o.r.claude.requests()[0].model, "claude-haiku-5-5");
    // The batch; a pin with one persona asks the route pack nothing (issue 46), so a moment
    // more, and no route request comes.
    crate::tests_route::until_calls(&jev, 1).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let asked: Vec<String> = jev
        .seen()
        .iter()
        .flat_map(|s| {
            s.body["questions"]
                .as_object()
                .map(|q| q.keys().cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        })
        .collect();
    assert!(
        !asked
            .iter()
            .any(|q| q.ends_with("/model") || q.ends_with("/effort")),
        "{asked:?}"
    );
    let d = &decided(&o.r.core.store)[0];
    assert_eq!(d["reason"], "pinned");
    assert_eq!(d["detail"], "profile use haiku");
    assert!(d["pick"].is_null(), "Jev picked nothing: {d}");
}

/// Before any `profile use`, the live profile is the config's: the no-verdict
/// default and nothing more, and Jev routes from it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_configured_live_profile_is_not_a_pin() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "fable", "high", 0.97);
    let o = open(&jev, 1, |_| {});
    assert_eq!(o.r.core.live_profile().1, "config");
    let msgs = roundtrip(o.r.core.clone(), vec![ask(1, DESIGN, None)]).await;
    let res = result(&msgs, 1);
    assert_eq!(res.profile, "fable");
    assert_eq!(res.route.unwrap().reason, "verdict");
}

/// theseus-h66v4.6 (the owner, 2026-10-30 16:01: "always, yes"): `profile use` is a pin whatever
/// it names, the config's own default among it: the word the operator typed is a pin, and the
/// config's `[model] live` is the only thing that is not one. After `profile release` the live
/// profile is the config's again and Jev chooses.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn profile_use_always_pins_even_the_profile_the_config_already_names() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "fable", "max", 0.97);
    let o = open(&jev, 2, |_| {});
    let (default, source) = o.r.core.live_profile();
    assert_eq!(source, "config");
    // Naming the default is still the operator's word: pinned, Jev not asked the model.
    let res = after_use(&o.r.core, &default, ask(2, DESIGN, None)).await;
    assert_eq!(res.profile, default, "stays where the operator put it");
    assert_eq!(res.route.as_ref().unwrap().reason, "pinned");
    assert_eq!(
        o.r.core.live_profile(),
        (default.clone(), "runtime".to_string())
    );
    // Released, the config's default is a baseline again and Jev's word moves the turn.
    let released = roundtrip(
        o.r.core.clone(),
        vec![Request::new(
            Id::Num(3),
            method::PROFILE_RELEASE,
            Value::Null,
        )],
    )
    .await;
    assert!(
        released
            .iter()
            .any(|m| matches!(m, Message::Response(r) if r.error.is_none())),
        "{released:?}"
    );
    assert_eq!(o.r.core.live_profile().1, "config");
    let res = result(
        &roundtrip(o.r.core.clone(), vec![ask(4, DESIGN, None)]).await,
        4,
    );
    assert_eq!(res.route.unwrap().reason, "verdict");
}

/// `profile use`, answered; no turn yet.
async fn used(core: &std::sync::Arc<crate::rpc::Core>, name: &str) {
    let used = roundtrip(core.clone(), vec![use_profile(1, name)]).await;
    assert!(used
        .iter()
        .any(|m| matches!(m, Message::Response(r) if r.error.is_none())));
}

/// The place `#lab`, bound with `profile` as its own, and a session in it.
fn lab_with(core: &std::sync::Arc<crate::rpc::Core>, profile: &str) -> String {
    use crate::tests_places::LAB;
    core.bind_places(vec![crate::places::BoundPlace {
        persona: None,
        target: format!("discord:channel:{LAB}"),
        name: "#lab".into(),
        private: true,
        guild: Some("100000000000000001".into()),
        ceiling: Some(theseus_protocol::PlaceCeiling {
            profile: Some(profile.into()),
            ..Default::default()
        }),
    }]);
    crate::tests_places::session(core, Some(&format!("channel:{LAB}")))
}

/// theseus-h66v4.6 fix pass, F6 (theseus-dq3m1: a profile's name is not a fact about where it came
/// from). A pin is the operator's word, carried as a fact of the turn: its profile came from
/// `profile use`, not from a place's own configuration, a session's hold or a pane's base. The
/// place's profile here happens to be the very name `profile use` set, which the old test of two
/// equal names read as a pin; the place's configuration chose it, and the owner calls that a non-pin.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_places_own_profile_is_no_pin_even_when_it_has_the_name_profile_use_set() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "fable", "high", 0.97);
    let o = open(&jev, 2, |_| {});
    let lab = lab_with(&o.r.core, "haiku");
    used(&o.r.core, "haiku").await;
    let res = result(
        &roundtrip(
            o.r.core.clone(),
            vec![ask_in(2, DESIGN, None, Some(&lab), false)],
        )
        .await,
        2,
    );
    assert_eq!(
        res.route.as_ref().unwrap().reason,
        "verdict",
        "the place's profile is a baseline Jev routes from, whatever it is called"
    );
    assert_eq!(res.profile, "fable", "Jev's word moved the turn");
}

/// A session's held profile is a pin of its own (the owner's decision of 2026-12-02: "stay on X"
/// means every message runs on X until it is let go), and it outranks `profile use`'s: the held
/// session runs on its hold, pinned and said so, whatever `profile use` set, its name or another.
/// Until then a hold was a baseline Jev routed from.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sessions_hold_is_a_pin_that_outranks_profile_use() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "fable", "high", 0.97);
    let o = open(&jev, 2, |_| {});
    let sid = crate::tests_places::session(&o.r.core, None);
    o.r.core
        .session_set_profile(
            &theseus_protocol::ops::SessionProfileParams {
                session_id: sid.clone(),
                profile: Some("haiku".into()),
                author: None,
                discord: None,
            },
            &crate::tests_task_brief::cli(),
        )
        .unwrap();
    for (id, live) in [(2, "haiku"), (3, "opus")] {
        used(&o.r.core, live).await;
        let res = result(
            &roundtrip(
                o.r.core.clone(),
                vec![ask_in(id, DESIGN, None, Some(&sid), false)],
            )
            .await,
            id,
        );
        assert_eq!(
            (
                res.profile.as_str(),
                res.route.as_ref().unwrap().reason.as_str()
            ),
            ("haiku", "pinned"),
            "under profile use {live}"
        );
    }
    let details: Vec<Value> = decided(&o.r.core.store)
        .iter()
        .map(|d| d["detail"].clone())
        .collect();
    assert_eq!(
        details,
        [Value::from("held to haiku"), Value::from("held to haiku")]
    );
}

/// `profile use` pins every turn that names nothing, and the base a routed session's pane
/// carries names nothing: the turn runs on the profile the operator set, pinned, whatever Jev
/// moved the session to before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn profile_use_pins_a_session_routing_had_moved() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "high", 0.97);
    let o = open(&jev, 3, |_| {});
    let first = result(
        &roundtrip(o.r.core.clone(), vec![ask(1, DESIGN, None)]).await,
        1,
    );
    assert_eq!(first.route.as_ref().unwrap().reason, "verdict");
    assert_eq!(first.profile, "opus", "Jev moved it");
    used(&o.r.core, "haiku").await;
    let again = result(
        &roundtrip(
            o.r.core.clone(),
            vec![ask_in(
                3,
                DESIGN,
                Some(&first.profile),
                Some(&first.session_id),
                true,
            )],
        )
        .await,
        3,
    );
    assert_eq!(again.route.as_ref().unwrap().reason, "pinned");
    assert_eq!(again.profile, "haiku");
}

/// A wake's turn is routed as a message is since issue 79, so `profile use` pins it as it pins the owner's
/// message: the wake the turn set runs on the profile the operator named, Jev's Sonnet moves it nowhere, and its row
/// says the pin. Without the driver's pin, the wake would have gone where Jev said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_after_profile_use_is_pinned_as_the_message_was() {
    use crate::provider::{FakeProvider, Scripted};
    let jev = FakeJev::start().unwrap();
    says(&jev, "sonnet", "high", 0.97);
    let claude = std::sync::Arc::new(FakeProvider::scripted(vec![
        Scripted::tools(
            "Setting it.",
            &[(
                "t_wake",
                "wake_at",
                serde_json::json!({"after": "2s", "note": "check the tide tables"}),
            )],
        ),
        Scripted::text("Wake set."),
        Scripted::text("Checked the tide tables."),
    ]));
    let provider = claude.clone();
    let r = crate::tests_route::rig_parts(
        Some(&jev),
        0,
        |c| c.policy.enforcement = crate::policy::Posture::Notify,
        move |p| {
            p.providers.insert("anthropic".into(), provider);
        },
    );
    tokio::spawn(crate::harness::drive(r.core.clone()));
    let res = after_use(
        &r.core,
        "opus",
        ask(2, "Wake me to check the tide tables.", None),
    )
    .await;
    assert_eq!(res.route.as_ref().unwrap().reason, "pinned");
    crate::test_support::until_event("the wake's turn", || claude.requests().len() == 3).await;
    let models: Vec<String> = claude.requests().iter().map(|q| q.model.clone()).collect();
    assert_eq!(
        models, [OPUS; 3],
        "the wake stayed where profile use put it"
    );
    crate::test_support::until_event("the wake's route row", || decided(&r.core.store).len() == 2)
        .await;
    for d in decided(&r.core.store) {
        assert_eq!(
            (
                d["reason"].clone(),
                d["detail"].clone(),
                d["switch"].clone()
            ),
            (
                Value::from("pinned"),
                Value::from("profile use opus"),
                Value::from(false)
            ),
            "{d}"
        );
    }
}

/// The wake of [`a_profile_use_after_the_wake_was_set_pins_the_wake`] and its kin: a wake set on the turn Jev sends
/// to Sonnet; `retire`, when given, then stands as that conversation's last target (a profile no longer configured,
/// whose fallback keeps its provider and model under the live name); `profile use haiku` before it fires, with Jev
/// saying Opus by then. The model each of the three calls went to, and the wake's route row.
async fn wake_after_use(retire: Option<crate::session::TargetRef>) -> (Vec<String>, Value) {
    use crate::provider::{FakeProvider, Scripted};
    let jev = FakeJev::start().unwrap();
    says(&jev, "sonnet", "high", 0.97);
    let claude = std::sync::Arc::new(FakeProvider::scripted(vec![
        Scripted::tools(
            "Setting it.",
            &[(
                "t_wake",
                "wake_at",
                serde_json::json!({"after": "3s", "note": "check the tide tables"}),
            )],
        ),
        Scripted::text("Wake set."),
        Scripted::text("Checked the tide tables."),
    ]));
    let provider = claude.clone();
    let r = crate::tests_route::rig_parts(
        Some(&jev),
        0,
        |c| c.policy.enforcement = crate::policy::Posture::Notify,
        move |p| {
            p.providers.insert("anthropic".into(), provider);
        },
    );
    tokio::spawn(crate::harness::drive(r.core.clone()));
    let msgs = roundtrip(
        r.core.clone(),
        vec![ask(2, "Wake me to check the tide tables.", None)],
    )
    .await;
    let set = result(&msgs, 2);
    assert_eq!(set.profile, "sonnet", "Jev sent the message there");
    if let Some(gone) = retire {
        let store = &r.core.store;
        let mut rec = store
            .get_session::<crate::session::SessionRecord>(&set.session_id)
            .unwrap()
            .unwrap();
        rec.last_target = Some(gone);
        store.put_session(&set.session_id, &rec).unwrap();
    }
    // Before it fires: Jev would now say Opus, and the operator names Haiku.
    says(&jev, "opus", "high", 0.97);
    let used = roundtrip(r.core.clone(), vec![use_profile(3, "haiku")]).await;
    assert!(used
        .iter()
        .any(|m| matches!(m, Message::Response(r) if r.error.is_none())));
    crate::test_support::until_event("the wake's turn", || claude.requests().len() == 3).await;
    let models: Vec<String> = claude.requests().iter().map(|q| q.model.clone()).collect();
    crate::test_support::until_event("the wake's route row", || decided(&r.core.store).len() == 2)
        .await;
    (models, decided(&r.core.store)[1].clone())
}

/// A `profile use` taken after the wake was set, with no message since, pins the wake as it would pin the owner's
/// next message (review r1 of issue 79 line 3): the wake, set on the turn Jev sent to Sonnet, runs on the Haiku the
/// operator named after it, though Jev now says Opus, and its row says the pin. Before the fix the driver kept the
/// conversation's last profile, Sonnet, saw it was not the live one, pinned nothing, and Jev moved the wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_use_after_the_wake_was_set_pins_the_wake() {
    let (models, row) = wake_after_use(None).await;
    assert_eq!(
        models[2], "claude-haiku-5-5",
        "the wake ran where profile use put it: {models:?}"
    );
    assert_eq!(
        (row["reason"].clone(), row["detail"].clone()),
        (Value::from("pinned"), Value::from("profile use haiku")),
        "{row}"
    );
}

/// The same when the conversation last ran on a profile no longer configured (review r2 of issue 79 line 3): its
/// fallback keeps its provider and model (Opus) under the live profile's name, and the wake still runs on the live
/// profile's own model, pinned, not on the old one under the live name.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_whose_last_profile_was_retired_runs_on_the_live_profiles_own_model() {
    let gone = crate::session::TargetRef {
        profile: "retired-work".into(),
        provider: "anthropic".into(),
        model: OPUS.into(),
    };
    let (models, row) = wake_after_use(Some(gone)).await;
    assert_eq!(
        models[2], "claude-haiku-5-5",
        "the live profile's own model, not the retired one's: {models:?}"
    );
    assert_eq!(
        (row["reason"].clone(), row["detail"].clone()),
        (Value::from("pinned"), Value::from("profile use haiku")),
        "{row}"
    );
}

/// An explicit profile for the turn beats the pin, as it beats the live one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_named_profile_beats_the_live_pin() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "haiku", "low", 0.97);
    let o = open(&jev, 1, |_| {});
    let res = after_use(&o.r.core, "haiku", ask(2, DESIGN, Some("opus"))).await;
    assert_eq!(res.profile, "opus");
    let d = &decided(&o.r.core.store)[0];
    assert_eq!(
        (d["reason"].clone(), d["detail"].clone()),
        (Value::from("pinned"), Value::from("-P opus"))
    );
}

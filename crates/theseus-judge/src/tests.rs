//! The crate's tests that cross modules: the wire against fixtures of the
//! verified shape, the client against the fake Jev in each mode, and the
//! judge end to end (batching, the breaker, pricing, drift, recording).

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::band::Band;
use crate::batch::namespaced;
use crate::breaker::{BreakerConfig, Transition};
use crate::builders::{prepare, Input, ProbeInput};
use crate::client::*;
use crate::fake::{FakeJev, FakeMode, Scripted};
use crate::judge::*;
use crate::pack::{by_name, Pack};
use crate::price;
use crate::state::NoScrub;

/// Whether `UPDATE_GOLDEN`'s value asks for a write: exactly `1`, so `0`, an
/// empty value and an unset one all compare.
fn writes_golden(v: Option<&std::ffi::OsStr>) -> bool {
    v == Some(std::ffi::OsStr::new("1"))
}

#[test]
fn update_golden_writes_only_for_1() {
    use std::ffi::OsStr;
    assert!(!writes_golden(None), "unset compares");
    assert!(!writes_golden(Some(OsStr::new("0"))), "0 compares");
    assert!(!writes_golden(Some(OsStr::new(""))), "empty compares");
    assert!(writes_golden(Some(OsStr::new("1"))), "1 writes");
}

/// Compares `actual` with a golden file under the crate; `UPDATE_GOLDEN=1`
/// writes it instead (then read it, and commit it).
pub(crate) fn golden(path: &str, actual: &str) {
    let full = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    if writes_golden(std::env::var_os("UPDATE_GOLDEN").as_deref()) {
        std::fs::write(&full, format!("{actual}\n")).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&full)
        .unwrap_or_else(|_| panic!("{path} is missing; run the test with UPDATE_GOLDEN=1"));
    assert_eq!(actual, expected.trim_end_matches('\n'), "{path} changed");
}

const KEY: &str = "apik-test-0123456789-abcdefghijklmnop";

fn probe_pack() -> Arc<Pack> {
    by_name("probe.v1").unwrap()
}

fn probe_input() -> ProbeInput {
    serde_json::from_str(include_str!("../fixtures/inputs/probe.json")).unwrap()
}

/// The discovery call's questions (cause, severity, needs_human), as the
/// test pack asks them, namespaced as the live call was.
fn discovery_request() -> Request {
    let pack = probe_pack();
    let p = prepare(&pack, &Input::Probe(probe_input()), &NoScrub).unwrap();
    let questions = pack
        .ask(&p.dynamic)
        .into_iter()
        .filter(|a| a.id != "severity_applies")
        .map(|a| (namespaced(&pack.name(), &a.id), a.question))
        .collect();
    Request {
        state: p.state.json.clone(),
        model: price::JEV_MODEL.into(),
        questions,
        assets: Vec::new(),
    }
}

const DISCOVERED: &str = include_str!("../fixtures/wire/discover.response.json");

fn malformed_reason(body: &str) -> (String, Option<Usage>) {
    match parse_response(body.as_bytes(), &discovery_request()) {
        Err(JevError::Malformed { reason, usage, .. }) => (reason, usage),
        other => panic!("not malformed: {other:?}"),
    }
}

/// The discovered body with one edit.
fn edited(f: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(DISCOVERED).unwrap();
    f(&mut v);
    v.to_string()
}

// --------------------------------------------------------------- the wire

#[test]
fn the_real_response_parses_against_its_request() {
    let r = parse_response(DISCOVERED.as_bytes(), &discovery_request()).unwrap();
    assert_eq!(r.model, "jev-1.13.0", "the version that answered that day");
    assert_eq!(
        r.usage,
        Usage {
            input_tokens: 586,
            output_tokens: 98
        }
    );
    let ids: Vec<&str> = r.answers.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "probe.v1/cause",
            "probe.v1/needs_human",
            "probe.v1/severity"
        ]
    );
    match r.answer("probe.v1/cause").unwrap() {
        Answer::Choice {
            choice,
            probabilities,
            confidence,
        } => {
            assert_eq!(choice, "dependency_change");
            assert_eq!(*confidence, 1.0);
            // In the question's option order, whatever the body's.
            let order: Vec<&str> = probabilities.iter().map(|(o, _)| o.as_str()).collect();
            assert_eq!(
                order,
                vec![
                    "dependency_change",
                    "flaky_infrastructure",
                    "code_bug",
                    "other"
                ]
            );
        }
        a => panic!("{a:?}"),
    }
    let sev = r.answer("probe.v1/severity").unwrap();
    assert_eq!(
        *sev,
        Answer::Score {
            score: 1.81,
            probabilities: vec![0.01, 0.17, 0.82, 0.0],
            confidence: 0.81
        }
    );
    assert_eq!(sev.score_level(), Some(2));
    assert_eq!(
        *r.answer("probe.v1/needs_human").unwrap(),
        Answer::Noul { noul: 0.89 }
    );
}

#[test]
fn the_request_body_has_the_verified_shape_and_keeps_option_order() {
    // As it was sent on the day the shape was verified, to the version of that day.
    let mut req = discovery_request();
    req.model = "jev-1.13.0".into();
    let body = req.body();
    golden("fixtures/wire/probe.request.json", &body);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert!(v["state"].is_object(), "a named-field state");
    assert_eq!(v["model"], "jev-1.13.0");
    let q = &v["questions"];
    assert_eq!(q["probe.v1/cause"]["type"], "choice");
    assert!(q["probe.v1/cause"]["criteria"]["other"].is_string());
    assert_eq!(q["probe.v1/severity"]["type"], "score");
    assert_eq!(
        q["probe.v1/severity"]["criteria"].as_array().unwrap().len(),
        4
    );
    assert_eq!(q["probe.v1/needs_human"]["type"], "noul");
    assert!(q["probe.v1/needs_human"]["criteria"]["true"].is_string());
    // The state's bytes go out exactly as built (and hashed).
    assert!(body.starts_with(&format!("{{\"state\":{},", req.state)));
    // Options in the pack's order, the no-match option last.
    let at = |s: &str| body.find(s).unwrap();
    assert!(
        at("\"dependency_change\"") < at("\"code_bug\"") && at("\"code_bug\"") < at("\"other\"")
    );
    // A Choice option without words goes out as null, as the verified shape has it.
    let bare = Question::Choice {
        instructions: "Which?".into(),
        options: vec![
            ChoiceOption {
                id: "a".into(),
                means: Some("A".into()),
            },
            ChoiceOption {
                id: "other".into(),
                means: None,
            },
        ],
    };
    assert_eq!(
        bare.wire(),
        r#"{"type":"choice","instructions":"Which?","criteria":{"a":"A","other":null}}"#
    );
    let noul = Question::Noul {
        instructions: "Is it?".into(),
        when_true: None,
        when_false: None,
    };
    assert_eq!(noul.wire(), r#"{"type":"noul","instructions":"Is it?"}"#);
}

#[test]
fn each_malformed_case_is_malformed_and_keeps_the_usage() {
    // A missing id.
    let (r, u) = malformed_reason(&edited(|v| {
        v["answers"]
            .as_object_mut()
            .unwrap()
            .remove("probe.v1/needs_human");
    }));
    assert!(r.contains("no answer for \"probe.v1/needs_human\""), "{r}");
    assert_eq!(u.map(|u| u.input_tokens), Some(586));
    // An extra id.
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/surprise"] = json!({"type": "noul", "noul": 0.5});
    }));
    assert!(r.contains("which was not asked"), "{r}");
    // A wrong type: a Noul's answer where a Choice was asked, typed or not.
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/cause"] = json!({"type": "noul", "noul": 0.5});
    }));
    assert!(r.contains("typed \"noul\""), "{r}");
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/cause"] = json!({"noul": 0.5});
    }));
    assert!(r.contains("no choice (wrong type)"), "{r}");
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/needs_human"]["noul"] = json!("high");
    }));
    assert!(r.contains("not a number"), "{r}");
    // A choice outside its options.
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/cause"]["choice"] = json!("cosmic_rays");
    }));
    assert!(r.contains("not one of its options"), "{r}");
    // Probabilities that don't sum to about 1.
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/cause"]["probabilities"]["other"] = json!(0.5);
    }));
    assert!(r.contains("sum to 1.5000"), "{r}");
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/severity"]["probabilities"]["3"] = json!(0.2);
    }));
    assert!(r.contains("sum to 1.2000"), "{r}");
    // The shape's own checks: a level or option left out, a legend that
    // names other levels, a value outside 0..1, a score off its scale.
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/severity"]["probabilities"]
            .as_object_mut()
            .unwrap()
            .remove("3");
    }));
    assert!(r.contains("level 3 no probability"), "{r}");
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/cause"]["probabilities"]
            .as_object_mut()
            .unwrap()
            .remove("code_bug");
    }));
    assert!(r.contains("no probability"), "{r}");
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/severity"]["legend"]["1"] = json!("Mild");
    }));
    assert!(r.contains("legend"), "{r}");
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/needs_human"]["noul"] = json!(1.2);
    }));
    assert!(r.contains("outside 0..1"), "{r}");
    let (r, _) = malformed_reason(&edited(|v| {
        v["answers"]["probe.v1/severity"]["score"] = json!(4.0);
    }));
    assert!(r.contains("outside 0..3"), "{r}");
    // No usage, or no JSON at all: malformed, and the usage is unknown.
    let (r, u) = malformed_reason(&edited(|v| {
        v.as_object_mut().unwrap().remove("usage");
    }));
    assert!(r.contains("no usage") && u.is_none(), "{r}");
    match parse_response(b"<html>gateway error</html>", &discovery_request()) {
        Err(e @ JevError::Malformed { .. }) => assert!(e.usage_unknown()),
        other => panic!("{other:?}"),
    }
    // Unknown extra fields are tolerated; only meaning is strict.
    let ok = edited(|v| {
        v["id"] = json!("resp_1");
        v["answers"]["probe.v1/needs_human"]["note"] = json!("extra");
    });
    assert!(parse_response(ok.as_bytes(), &discovery_request()).is_ok());
}

#[test]
fn errors_say_their_class_and_whether_usage_is_unknown() {
    let total = JevError::Timeout {
        phase: TimeoutPhase::Total,
        elapsed_ms: 5000,
    };
    assert!(total.is_transient() && total.usage_unknown() && total.counts_for_breaker());
    let connect = JevError::Timeout {
        phase: TimeoutPhase::Connect,
        elapsed_ms: 2000,
    };
    assert!(connect.is_transient() && !connect.usage_unknown());
    let queue = JevError::Timeout {
        phase: TimeoutPhase::Queue,
        elapsed_ms: 3000,
    };
    assert!(
        queue.is_transient() && !queue.counts_for_breaker(),
        "a local queue is not Jev's failure"
    );
    for (status, class) in [
        (429, "rate_limited"),
        (401, "auth"),
        (403, "auth"),
        (400, "invalid_request"),
        (404, "invalid_request"),
        (413, "over_state"),
        (500, "server"),
        (503, "server"),
    ] {
        let e = JevError::from_status(status, "{}", None, 10, price::JEV_MODEL);
        assert_eq!(e.class(), class, "{status}");
    }
    // Jev's own answer to a version it does not know, as it stood on 2026-12-25; and an unknown word of ours that is
    // not the version.
    let unknown = |m: &str| {
        let body = format!(
            r#"{{"detail":{{"error_type":"api_usage_error","message":"Unknown model: {m}"}}}}"#
        );
        JevError::from_status(400, &body, None, 10, price::JEV_MODEL)
    };
    assert_eq!(
        unknown(price::JEV_MODEL),
        JevError::ModelGone {
            status: 400,
            message: format!("Unknown model: {}", price::JEV_MODEL),
        }
    );
    assert_eq!(unknown("something else").class(), "invalid_request");
    let rl = JevError::from_status(
        429,
        r#"{"error":{"message":"slow down"}}"#,
        Some(7),
        10,
        price::JEV_MODEL,
    );
    assert_eq!(
        rl,
        JevError::RateLimited {
            message: "slow down".into(),
            retry_after_secs: Some(7)
        }
    );
}

// ------------------------------------------------------ the client, faked

fn client_for(fake: &FakeJev, total_ms: u64, in_flight: usize) -> JevClient {
    JevClient::new(
        ClientConfig {
            api_base: fake.base(),
            connect: Duration::from_secs(2),
            total: Duration::from_millis(total_ms),
            max_in_flight: in_flight,
            reserved: None,
        },
        Arc::new(StaticKey::new(KEY.into())),
    )
    .unwrap()
}

fn jev_err(c: &Called) -> &JevError {
    match &c.result {
        Err(CallError::Jev(e)) => e,
        other => panic!("not a Jev error: {other:?}"),
    }
}

#[tokio::test]
async fn up_answers_as_scripted_with_the_key_as_a_bearer() {
    let fake = FakeJev::start().unwrap();
    fake.script(
        "cause",
        Scripted::Choice {
            option: "code_bug".into(),
            confidence: 0.95,
        },
    );
    fake.script(
        "probe.v1/severity",
        Scripted::Score {
            level: 3,
            confidence: 0.7,
        },
    );
    fake.script("needs_human", Scripted::Noul(0.08));
    let c = client_for(&fake, 2000, 8)
        .call(&discovery_request(), Urgency::Background)
        .await;
    let r = c.result.as_ref().unwrap();
    assert!(
        matches!(r.answer("probe.v1/cause"), Some(Answer::Choice { choice, .. }) if choice == "code_bug")
    );
    assert_eq!(
        r.answer("probe.v1/severity").unwrap().score_level(),
        Some(3)
    );
    assert_eq!(
        *r.answer("probe.v1/needs_human").unwrap(),
        Answer::Noul { noul: 0.08 }
    );
    let seen = fake.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].bearer_len, Some(KEY.len()));
    assert_eq!(seen[0].body["model"], price::JEV_MODEL);
    assert_eq!(
        c.rate_limit.get("x-ratelimit-limit").map(String::as_str),
        Some("600")
    );
    assert!(c.timing.http_ms <= c.timing.total_ms);
}

#[tokio::test]
async fn each_fake_mode_maps_to_its_error_class() {
    let fake = FakeJev::start().unwrap();
    let client = client_for(&fake, 400, 8);
    let req = discovery_request();

    fake.set_mode(FakeMode::Down);
    let c = client.call(&req, Urgency::Background).await;
    let e = jev_err(&c);
    assert_eq!(e.class(), "network", "{e}");
    assert!(e.is_transient() && !e.usage_unknown());

    fake.set_mode(FakeMode::Slow(Duration::from_millis(1500)));
    let c = client.call(&req, Urgency::Background).await;
    let e = jev_err(&c);
    assert!(
        matches!(
            e,
            JevError::Timeout {
                phase: TimeoutPhase::Total,
                ..
            }
        ),
        "{e}"
    );
    assert!(
        e.usage_unknown(),
        "a total timeout after the send holds its reservation"
    );

    fake.set_mode(FakeMode::RateLimited {
        retry_after_secs: 7,
    });
    let c = client.call(&req, Urgency::Background).await;
    assert!(matches!(
        jev_err(&c),
        JevError::RateLimited {
            retry_after_secs: Some(7),
            ..
        }
    ));
    assert_eq!(
        c.rate_limit
            .get("x-ratelimit-remaining")
            .map(String::as_str),
        Some("0")
    );

    fake.set_mode(FakeMode::Malformed);
    let c = client.call(&req, Urgency::Background).await;
    let e = jev_err(&c);
    assert_eq!(e.class(), "malformed");
    assert!(!e.usage_unknown(), "the body still said what it cost");

    for (status, class) in [(500, "server"), (400, "invalid_request"), (403, "auth")] {
        fake.set_mode(FakeMode::Status(status));
        let c = client.call(&req, Urgency::Background).await;
        assert_eq!(jev_err(&c).class(), class, "{status}");
    }
}

#[tokio::test]
async fn an_auth_error_never_echoes_the_key() {
    let fake = FakeJev::start().unwrap();
    fake.set_mode(FakeMode::EchoAuth);
    let c = client_for(&fake, 2000, 8)
        .call(&discovery_request(), Urgency::Background)
        .await;
    let e = jev_err(&c);
    assert_eq!(e.class(), "auth");
    let shown = format!("{e} {e:?} {}", serde_json::to_string(e).unwrap());
    assert!(!shown.contains(KEY), "{shown}");
    assert!(shown.contains("[redacted]"), "{shown}");
    assert_eq!(
        format!("{:?}", StaticKey::new(KEY.into())),
        "StaticKey([redacted])"
    );
}

#[tokio::test]
async fn shadow_is_shed_with_no_free_permit_and_live_waits_to_its_deadline() {
    let fake = FakeJev::start().unwrap();
    fake.set_mode(FakeMode::Slow(Duration::from_millis(800)));
    let client = Arc::new(client_for(&fake, 3000, 1));
    let req = Arc::new(discovery_request());
    let (c2, r2) = (client.clone(), req.clone());
    let holder = tokio::spawn(async move { c2.call(&r2, Urgency::Background).await });
    // Let the first call take the only permit.
    for _ in 0..200 {
        if client.in_flight() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(client.in_flight(), 1);
    let shed = client.call(&req, Urgency::Background).await;
    assert!(matches!(shed.result, Err(CallError::Shed)));
    assert!(shed.timing.total_ms < 100, "shedding is immediate");
    assert_eq!(client.shed_total(), 1);
    let now = std::time::Instant::now();
    assert_eq!(client.take_shed_report(now), Some(1));
    assert_eq!(
        client.take_shed_report(now),
        None,
        "one report a minute at most"
    );
    let live = client
        .call(&req, Urgency::live(Duration::from_millis(150)))
        .await;
    assert!(matches!(
        live.result,
        Err(CallError::Jev(JevError::Timeout {
            phase: TimeoutPhase::Queue,
            ..
        }))
    ));
    assert!(holder.await.unwrap().result.is_ok());
    assert_eq!(client.in_flight(), 0);
    // A live call with a free permit runs under its own deadline.
    let slow_live = client
        .call(&req, Urgency::live(Duration::from_millis(300)))
        .await;
    assert!(matches!(
        slow_live.result,
        Err(CallError::Jev(JevError::Timeout {
            phase: TimeoutPhase::Total,
            ..
        }))
    ));
}

/// The warm-up (theseus-otny): `n` HEADs at once, no key and no body, each
/// answer leaving the client warm; a warm client sends none. A call's answer
/// warms it too.
#[tokio::test]
async fn a_warm_up_opens_connections_and_a_warm_client_sends_none() {
    let fake = FakeJev::start().unwrap();
    let client = client_for(&fake, 2000, 8);
    assert!(!client.warm() && !client.unreachable());
    let (_, warm) = client.warm_up(2).await.expect("sent");
    assert!(warm);
    assert_eq!((fake.warmups(), fake.connections()), (2, 0), "no call");
    assert!(fake.seen().is_empty(), "no body, no key");
    assert!(client.warm_up(2).await.is_none(), "warm: nothing sent");
    assert_eq!(fake.warmups(), 2);
    let cold = client_for(&fake, 2000, 8);
    let c = cold.call(&discovery_request(), Urgency::Background).await;
    assert!(c.result.is_ok(), "{:?}", c.result);
    assert!(cold.warm(), "a call's answer warms the client");
}

/// What a round of [`JevClient::refresh`] guarantees, with the connections
/// kept ([`FakeJev::keep_alive`]): **its requests, not its sockets**. Three
/// rounds of five send exactly fifteen warm-ups and bill nothing, and the
/// rounds after the first open no socket of their own -- but the count of
/// sockets is hyper's, so this pins `>= n`, never `== n`. theseus-core's
/// keeper test pins `== n`; the hunt above it says why that is the bar in
/// question and not a bar this client meets by construction
/// (theseus-4vsrz).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refresh_sends_its_warm_ups_again_on_the_connections_it_holds() {
    let fake = FakeJev::start().unwrap();
    // A new connection's first answer waits 200 ms (its set-up), so round 1's five are all in
    // flight before any answer frees a socket: with no wait, hyper could send the fifth on a socket
    // the first had just freed, and round 1 opened four (`opened=4`, a self gate of 2026-12-11; issue
    // 112). Kept connections answer at once, so the later rounds still ride them.
    fake.keep_alive(Duration::from_millis(200));
    let client = client_for(&fake, 2000, 8);
    for round in 1..=3 {
        client.refresh(5).await.expect("sent");
        assert_eq!(fake.warmups(), 5 * round, "five a round, round {round}");
        assert_eq!(fake.connections(), 0, "nothing billed, round {round}");
        assert!(
            fake.opened() >= 5,
            "five went out, round {round}: opened={}",
            fake.opened()
        );
    }
    // The point of keeping them: the later rounds rode what the first
    // opened, so no round after the first needs five sockets of its own.
    assert!(
        fake.opened() < 15,
        "the rounds rode kept connections: opened={}",
        fake.opened()
    );
    assert!(fake.seen().is_empty(), "no body, no key");
}

/// The fake's latencies (theseus-ddbi): a request of one pack's questions
/// waits `single`, a batch of several packs' `batch`.
#[tokio::test]
async fn the_fakes_latency_is_by_the_packs_a_request_asks() {
    let fake = FakeJev::start().unwrap();
    fake.set_latency(Duration::ZERO, Duration::from_millis(400));
    let client = client_for(&fake, 4000, 8);
    let one = discovery_request();
    let mut two = one.clone();
    let (id, q) = two.questions[0].clone();
    two.questions.push((id.replacen("/", "-other/", 1), q));
    let t0 = std::time::Instant::now();
    assert!(client.call(&one, Urgency::Background).await.result.is_ok());
    assert!(t0.elapsed() < Duration::from_millis(400));
    let t0 = std::time::Instant::now();
    let _ = client.call(&two, Urgency::Background).await;
    assert!(t0.elapsed() >= Duration::from_millis(400));
}

/// Unreachable: a try that fails to connect, with no answer since. A
/// closed loopback port refuses on most machines and drops on this one;
/// either way the connect fails within its timeout.
#[tokio::test]
async fn a_failed_connect_marks_jev_unreachable_until_it_answers() {
    let client = JevClient::new(
        ClientConfig {
            api_base: "http://127.0.0.1:9".into(),
            connect: Duration::from_secs(1),
            total: Duration::from_secs(1),
            max_in_flight: 2,
            reserved: None,
        },
        Arc::new(StaticKey::new(KEY.into())),
    )
    .unwrap();
    let (_, warm) = client.warm_up(1).await.expect("sent");
    assert!(!warm);
    assert!(client.unreachable());
    let c = client.call(&discovery_request(), Urgency::Background).await;
    assert!(c.result.is_err());
    assert!(client.unreachable(), "still");
}

#[tokio::test]
async fn no_key_and_an_oversized_state_send_nothing() {
    struct Unsettled;
    impl KeySource for Unsettled {
        fn key(&self) -> Option<zeroize::Zeroizing<String>> {
            None
        }
    }
    let fake = FakeJev::start().unwrap();
    let client = JevClient::new(
        ClientConfig {
            api_base: fake.base(),
            ..ClientConfig::default()
        },
        Arc::new(Unsettled),
    )
    .unwrap();
    let c = client.call(&discovery_request(), Urgency::Background).await;
    assert!(matches!(c.result, Err(CallError::NoKey)));
    let mut big = discovery_request();
    big.state = serde_json::to_string(&json!({"log": "x".repeat(200_000)})).unwrap();
    let c = client_for(&fake, 2000, 8)
        .call(&big, Urgency::Background)
        .await;
    assert!(matches!(
        jev_err(&c),
        JevError::OverState { limit: 32_000, .. }
    ));
    assert_eq!(fake.connections(), 0);
}

// --------------------------------------------------------- the judge, faked

fn judge_for(fake: &FakeJev) -> Recording<JevJudge, Arc<MemorySink>> {
    let judge = JevJudge::new(client_for(fake, 2000, 8), BreakerConfig::default());
    Recording::new(judge, Arc::new(MemorySink::default()))
}

fn ask_with(pack: Arc<Pack>, input: ProbeInput) -> Ask {
    let p = prepare(&pack, &Input::Probe(input), &NoScrub).unwrap();
    Ask::new(pack, &p, Mode::Measured, json!({"session": "s1"}))
}

/// The core mints a judgment's id at its dispatch, to mark a turn's trace
/// with it: the judgment carries that id; an ask without one gets its own.
#[tokio::test]
async fn a_judgment_takes_the_id_its_dispatch_minted() {
    let fake = FakeJev::start().unwrap();
    let judge = judge_for(&fake);
    let mut minted = ask_with(probe_pack(), probe_input());
    minted.id = Some("jdg_0000minted".into());
    let js = judge
        .judge(DecisionPoint {
            asks: vec![minted, ask_with(probe_pack(), probe_input())],
            urgency: Urgency::Background,
        })
        .await;
    assert_eq!(js[0].id, "jdg_0000minted");
    assert!(js[1].id.starts_with("jdg_") && js[1].id != js[0].id);
}

fn versioned(v: u32) -> Arc<Pack> {
    let mut p = (*probe_pack()).clone();
    p.version = v;
    Arc::new(p)
}

/// A judgment carries the id the core minted at its dispatch (the id the
/// turn's trace marks), and mints its own when the ask names none.
#[tokio::test]
async fn a_judgment_carries_the_id_minted_at_its_dispatch() {
    let fake = FakeJev::start().unwrap();
    let judge = judge_for(&fake);
    let minted = crate::new_id();
    let mut named = ask_with(probe_pack(), probe_input());
    named.id = Some(minted.clone());
    let unnamed = ask_with(versioned(2), probe_input());
    assert_eq!(unnamed.id, None, "Ask::new names none");
    let js = judge
        .judge(DecisionPoint {
            asks: vec![named, unnamed],
            urgency: Urgency::Background,
        })
        .await;
    assert_eq!(js[0].id, minted);
    assert!(js[1].id.starts_with("jdg_") && js[1].id != minted);
}

#[tokio::test]
async fn shared_states_ride_one_call_and_split_its_cost_by_question_count() {
    let fake = FakeJev::start().unwrap();
    fake.script("needs_human", Scripted::Noul(0.95));
    fake.script(
        "cause",
        Scripted::Choice {
            option: "dependency_change".into(),
            confidence: 0.7,
        },
    );
    let judge = judge_for(&fake);
    let mut other = probe_input();
    other.event = "The nightly build passed.".into();
    let point = DecisionPoint {
        asks: vec![
            ask_with(probe_pack(), probe_input()),
            ask_with(versioned(2), probe_input()),
            ask_with(versioned(3), other),
        ],
        urgency: Urgency::Background,
    };
    let js = judge.judge(point).await;
    assert_eq!(fake.connections(), 2, "two states, two calls");
    assert_eq!(js.len(), 3);
    assert_eq!(
        js[0].call.as_ref().unwrap().id,
        js[1].call.as_ref().unwrap().id
    );
    assert_ne!(
        js[0].call.as_ref().unwrap().id,
        js[2].call.as_ref().unwrap().id
    );
    assert_eq!(js[0].call.as_ref().unwrap().questions, 8);
    let seen = fake.seen();
    let ids: Vec<String> = seen
        .iter()
        .flat_map(|s| {
            s.body["questions"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        ids.contains(&"probe.v1/cause".to_string()) && ids.contains(&"probe.v2/cause".to_string())
    );
    // Every request asks the one version, whatever the pack.
    for s in &seen {
        assert_eq!(s.body["model"], price::JEV_MODEL);
    }
    for j in &js {
        assert!(j.actionable(), "{:?}", j.outcome);
        assert_eq!(j.model, price::JEV_MODEL);
        assert_eq!(j.answers.len(), 4);
        assert_eq!(j.context["session"], "s1");
    }
    // Answers come back under each pack's own ids, banded.
    let nh = js[1].answer("needs_human").unwrap();
    assert!(nh.band.acts_true());
    assert_eq!(js[1].answer("cause").unwrap().band.band, Band::Confirm);
    // The shared call's usage and cost split evenly (4 questions each).
    let (u0, u1) = (js[0].usage.unwrap(), js[1].usage.unwrap());
    let call_tokens = u0.input_tokens + u1.input_tokens;
    assert!(u0.input_tokens.abs_diff(u1.input_tokens) <= 1);
    let price = price::JevPrice::jev();
    let call_cost = price.cost_micros(&Usage {
        input_tokens: call_tokens,
        output_tokens: u0.output_tokens + u1.output_tokens,
    });
    assert_eq!(
        js[0].cost_micros.unwrap() + js[1].cost_micros.unwrap(),
        call_cost
    );
    assert!(js[0].reserve_micros.is_some());
    // Every judgment was recorded.
    assert_eq!(judge.sink().judgments(), js);
}

#[tokio::test]
async fn an_answer_from_another_model_is_drift_and_never_actionable() {
    let fake = FakeJev::start().unwrap();
    fake.answer_as(Some("jev-1.14.0"));
    let js = judge_for(&fake)
        .judge(DecisionPoint {
            asks: vec![ask_with(probe_pack(), probe_input())],
            urgency: Urgency::Background,
        })
        .await;
    assert_eq!(js[0].outcome, Outcome::Answered);
    assert!(js[0].model_drift);
    assert_eq!(js[0].answered_by.as_deref(), Some("jev-1.14.0"));
    assert!(!js[0].actionable());
    assert_eq!(js[0].answers.len(), 4, "recorded, not acted on");
}

/// Its maker took the version away (issue 179): the judge says which one it is, stops asking after a few tries as in an
/// outage, says so no more once Jev answers again, and no other refusal reads as this one.
#[tokio::test]
async fn a_version_its_maker_took_away_is_said_and_costs_nothing() {
    let fake = FakeJev::start().unwrap();
    let judge = judge_for(&fake);
    let one = || DecisionPoint {
        asks: vec![ask_with(probe_pack(), probe_input())],
        urgency: Urgency::Background,
    };
    fake.set_mode(FakeMode::Says(400, "the state is no object".into()));
    judge.judge(one()).await;
    assert_eq!(judge.inner().gone(), None, "a refusal of the request");
    fake.set_mode(FakeMode::Says(
        400,
        format!("Unknown model: {}", price::JEV_MODEL),
    ));
    let j = judge.judge(one()).await.remove(0);
    assert!(
        matches!(&j.outcome, Outcome::Failed { class, transient: false, usage_unknown: false, .. } if class == "model_gone"),
        "{:?}",
        j.outcome
    );
    assert!(!j.actionable());
    assert_eq!(j.cost_micros, None);
    assert_eq!(judge.inner().gone(), Some(price::JEV_MODEL));
    // It is there again.
    fake.set_mode(FakeMode::Up);
    judge.judge(one()).await;
    assert_eq!(judge.inner().gone(), None);
    // Gone for good: the breaker opens, and nobody waits for it.
    fake.set_mode(FakeMode::Says(
        400,
        format!("Unknown model: {}", price::JEV_MODEL),
    ));
    for _ in 0..5 {
        judge.judge(one()).await;
    }
    let before = fake.connections();
    let j = judge.judge(one()).await.remove(0);
    assert_eq!(
        j.outcome,
        Outcome::Skipped {
            reason: Skip::CircuitOpen
        }
    );
    assert_eq!(fake.connections(), before);
    assert_eq!(judge.inner().gone(), Some(price::JEV_MODEL), "still said");
}

/// The core mints a judgment's id at its dispatch (one convention for every
/// point in a turn): the judgment, answered or skipped, carries it. An ask
/// with none gets a fresh `jdg_` id.
#[tokio::test]
async fn a_minted_id_is_the_judgments_and_none_mints_one() {
    let fake = FakeJev::start().unwrap();
    let judge = judge_for(&fake);
    let mut minted = ask_with(probe_pack(), probe_input());
    minted.id = Some("jdg_minted0001".into());
    let mut skipped = ask_with(versioned(2), probe_input());
    skipped.id = Some("jdg_minted0002".into());
    skipped.asked.clear();
    let fresh = ask_with(probe_pack(), probe_input());
    assert_eq!(fresh.id, None);
    let js = judge
        .judge(DecisionPoint {
            asks: vec![minted, skipped, fresh],
            urgency: Urgency::Background,
        })
        .await;
    assert_eq!(js[0].id, "jdg_minted0001");
    assert_eq!(js[0].outcome, Outcome::Answered);
    assert_eq!(js[1].id, "jdg_minted0002");
    assert!(js[2].id.starts_with("jdg_") && js[2].id.len() > 20);
    let recorded: Vec<String> = judge.sink().judgments().into_iter().map(|j| j.id).collect();
    assert!(recorded.contains(&"jdg_minted0001".to_string()));
}

#[tokio::test]
async fn an_outage_opens_the_breaker_and_then_costs_nothing() {
    let fake = FakeJev::start().unwrap();
    fake.set_mode(FakeMode::Down);
    let judge = judge_for(&fake);
    let one = || DecisionPoint {
        asks: vec![ask_with(probe_pack(), probe_input())],
        urgency: Urgency::Background,
    };
    let mut transitions = Vec::new();
    for _ in 0..5 {
        let j = judge.judge(one()).await.remove(0);
        assert!(
            matches!(&j.outcome, Outcome::Failed { class, transient: true, .. } if class == "network")
        );
        transitions.extend(j.circuit);
    }
    assert_eq!(
        transitions,
        vec![Transition::Opened {
            failures: 5,
            for_secs: 60
        }]
    );
    let before = fake.connections();
    let started = std::time::Instant::now();
    let j = judge.judge(one()).await.remove(0);
    assert_eq!(
        j.outcome,
        Outcome::Skipped {
            reason: Skip::CircuitOpen
        }
    );
    assert_eq!(fake.connections(), before, "no call while open");
    assert!(started.elapsed() < Duration::from_millis(50));
    assert!(matches!(
        judge.inner().breaker_status(),
        crate::breaker::Status::Open { .. }
    ));
}

/// A breaker of its own covers its pack's whole lineage, not the one
/// version it was registered with (theseus-zbttu). The learning loop writes
/// new versions of a root (`recall_cross.v101` of `recall_cross.v1`), and a
/// version that fell to the shared breaker would let one slow lineage stop
/// every other pack, and would have no breaker to name.
#[test]
fn a_breaker_of_its_own_covers_every_version_of_its_pack() {
    let judge = JevJudge::new(
        JevClient::new(
            ClientConfig::default(),
            Arc::new(StaticKey::new(KEY.into())),
        )
        .unwrap(),
        BreakerConfig::default(),
    )
    .with_breaker("rerank", &["rerank.v1"], BreakerConfig::default())
    .with_breaker(
        "recall_cross",
        &["recall_cross.v1"],
        BreakerConfig::default(),
    );
    // The positive count first: with no breaker registered, every bar below
    // would be met by an empty set.
    let own: Vec<String> = judge.own_breakers().into_iter().map(|(n, _)| n).collect();
    assert_eq!(own, ["rerank", "recall_cross"]);
    // The version it was registered with, and every other version of it.
    assert_eq!(judge.breaker_of("recall_cross.v1"), Some("recall_cross"));
    assert_eq!(judge.breaker_of("recall_cross.v101"), Some("recall_cross"));
    assert_eq!(judge.breaker_of("rerank.v1"), Some("rerank"));
    assert_eq!(judge.breaker_of("rerank.v101"), Some("rerank"));
    // Another lineage still answers to the shared breaker, and an id is
    // matched whole: `recall_crossing` is not `recall_cross`.
    assert_eq!(judge.breaker_of("classify.v4"), None);
    assert_eq!(judge.breaker_of("recall_crossing.v1"), None);
    assert_eq!(judge.breaker_of("rerank_notes.v1"), None);
}

/// And the batch answers to it in the same way: an outage of a learned
/// version's asks opens that lineage's own breaker and leaves the shared one
/// closed, so the other packs go on calling (theseus-zbttu).
#[tokio::test]
async fn an_outage_of_a_learned_version_opens_its_own_breaker_alone() {
    let fake = FakeJev::start().unwrap();
    fake.set_mode(FakeMode::Down);
    let mut learned = (*probe_pack()).clone();
    learned.version = 101;
    assert_eq!(learned.name(), "probe.v101");
    let learned = Arc::new(learned);
    let judge = JevJudge::new(client_for(&fake, 2000, 8), BreakerConfig::default()).with_breaker(
        "probe",
        &["probe.v1"],
        BreakerConfig::default(),
    );
    let mut transitions = Vec::new();
    for _ in 0..5 {
        let j = judge
            .judge(DecisionPoint {
                asks: vec![ask_with(learned.clone(), probe_input())],
                urgency: Urgency::Background,
            })
            .await
            .remove(0);
        assert!(
            matches!(&j.outcome, Outcome::Failed { class, transient: true, .. } if class == "network")
        );
        transitions.extend(j.circuit);
    }
    // The positive bar: the failures did open a breaker, and it is probe's.
    assert_eq!(
        transitions,
        vec![Transition::Opened {
            failures: 5,
            for_secs: 60
        }]
    );
    assert!(matches!(
        judge.own_breakers().as_slice(),
        [(name, crate::breaker::Status::Open { .. })] if name == "probe"
    ));
    assert!(matches!(
        judge.breaker_status(),
        crate::breaker::Status::Closed { failures: 0 }
    ));
}

#[tokio::test]
async fn a_pack_with_nothing_to_ask_is_skipped_without_a_call() {
    let fake = FakeJev::start().unwrap();
    let judge = judge_for(&fake);
    let mut a = ask_with(probe_pack(), probe_input());
    a.asked.clear();
    let js = judge
        .judge(DecisionPoint {
            asks: vec![a],
            urgency: Urgency::Background,
        })
        .await;
    assert_eq!(
        js[0].outcome,
        Outcome::Skipped {
            reason: Skip::NoQuestions
        }
    );
    assert_eq!(fake.connections(), 0);
}

/// An id the core minted at the dispatch is the judgment's; without one,
/// the judge mints its own.
#[tokio::test]
async fn a_minted_id_is_the_judgments_own() {
    let fake = FakeJev::start().unwrap();
    let judge = judge_for(&fake);
    let mut minted = ask_with(probe_pack(), probe_input());
    minted.id = Some("jdg_minted0001".into());
    let plain = ask_with(probe_pack(), probe_input());
    assert_eq!(plain.id, None, "Ask::new mints nothing");
    let js = judge
        .judge(DecisionPoint {
            asks: vec![minted, plain],
            urgency: Urgency::Background,
        })
        .await;
    assert_eq!(js[0].id, "jdg_minted0001");
    assert!(js[1].id.starts_with("jdg_") && js[1].id != js[0].id);
}

/// Every L2 live call of 2026-09-30 (`jev-probe --pack`), rebuilt from its
/// fixture and batched as the judge batches it, fits inside its
/// reservation: the packs, the input, and what Jev billed.
#[test]
fn every_live_call_fits_inside_its_reservation() {
    let client = JevClient::new(
        ClientConfig::default(),
        Arc::new(StaticKey::new(KEY.into())),
    )
    .unwrap();
    let judge = JevJudge::new(client, BreakerConfig::default());
    let p = price::JevPrice::jev();
    let calls: [(&[&str], &str, u64, u64); 8] = [
        // The live calls were loop.v1's: it is read from its retired file (issue 46).
        (&["loop.v1"], "loop", 1_435, 194),
        (&["security.v1"], "security", 1_258, 207),
        (&["classify.v2", "role.v1"], "inbound", 1_353, 297),
        (&["classify.v3", "role.v1"], "inbound", 1_353, 297),
        (&["classify.v4", "role.v1"], "inbound", 1_353, 297),
        (&["continue.v1"], "continue", 804, 113),
        (&["categorize.v1"], "categorize", 732, 103),
        (&["role.v1"], "inbound", 664, 73),
    ];
    for (packs, input, input_tokens, output_tokens) in calls {
        let path = format!(
            "{}/fixtures/inputs/{input}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(path).unwrap();
        let asks: Vec<Ask> = packs
            .iter()
            .map(|n| {
                let pack = by_name(n).or_else(|| crate::pack::retired(n)).unwrap();
                let i = Input::parse(pack.builder, &text).unwrap();
                let prepared = prepare(&pack, &i, &NoScrub).unwrap();
                Ask::new(pack, &prepared, Mode::Measured, json!({}))
            })
            .collect();
        let reserved = judge.reserve_micros(&asks);
        let billed = p.cost_micros(&Usage {
            input_tokens,
            output_tokens,
        });
        assert!(
            reserved >= billed,
            "{packs:?}: reserved {reserved}, billed {billed}"
        );
    }
}

/// The live `categorize.v1` calls of theseus-q0rn, rebuilt to the same
/// reservation by bytes: 50 topics (52 options) billed 1,798 input and 477
/// output tokens (96 µ$) where 82 were reserved, and 2 topics (4 options)
/// 688 and 54 (32 µ$) against 37. With each option's input reserved, both
/// reserve at least what they cost.
#[test]
fn a_choice_reserves_input_for_its_options() {
    use crate::builders::{CategorizeInput, TopicInput};
    let p = price::JevPrice::jev();
    let pack = crate::pack::retired("categorize.v1").unwrap();
    let fixture = format!(
        "{}/fixtures/inputs/categorize.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let base: CategorizeInput =
        serde_json::from_str(&std::fs::read_to_string(fixture).unwrap()).unwrap();
    let words = "moorings, tides, the harbour master's notices, chandlery orders ".repeat(4);
    // (topics, description bytes, reserved live, billed in and out, now)
    for (topics, len, live, input_tokens, output_tokens, pinned) in
        [(50, 33, 82, 1_798, 477, 104), (2, 255, 37, 688, 54, 39)]
    {
        let mut i = base.clone();
        i.memberships.clear();
        i.candidates = (0..topics)
            .map(|k| TopicInput {
                id: format!("topic-{k:02}"),
                description: words[..len].to_string(),
            })
            .collect();
        let prepared = prepare(&pack, &Input::Categorize(i), &NoScrub).unwrap();
        let ask = Ask::new(pack.clone(), &prepared, Mode::Measured, json!({}));
        let batches = crate::batch::plan(vec![crate::judge::part(0, &ask)], price::JEV_MODEL);
        let req = &batches[0].request;
        let output = req
            .questions
            .iter()
            .map(|(_, q)| price::output_allowance(q))
            .sum();
        let by_bytes = p.reserve_micros(req.body().len(), output);
        assert!(
            by_bytes.abs_diff(live) <= 1,
            "{topics} topics: {by_bytes} by bytes, {live} live"
        );
        let billed = p.cost_micros(&Usage {
            input_tokens,
            output_tokens,
        });
        let reserved = p.reserve_request(req);
        assert!(reserved >= billed, "{topics} topics: {reserved} < {billed}");
        assert_eq!(reserved, pinned, "{topics} topics");
    }
}

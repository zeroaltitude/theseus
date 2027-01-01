//! A quick reply's one-turn detour, end to end on the daemon's turn path (issue 131, part 3; the owner, 2026-12-16
//! 22:27: trivial messages such as "hi" went to Haiku, and he wants Cerebras to take them), with the owner's own
//! settings for Cerebras (the free plan, a `gpt_oss` profile at 2,048 of output) and the fake Jev:
//!
//! - route.v26's Q cases (`packs/route.v26.shape.cases.toml`): Jev answering a case's labels, the call lands on the
//!   labelled model, on a new conversation; and a quick one lands on gpt-oss-120b on a long conversation warm on
//!   Sonnet too, past the cache hold, and the session stays on Sonnet;
//! - the two limits' words: the plan's tokens a minute is never called a window, and a request no fresh minute holds
//!   fails before any call saying so; a `429` on the plan says its minute was spent.

use std::sync::Arc;

use super::tests::says;
use crate::provider::{FakeProvider, Scripted};
use crate::routing::model::SONNET;
use crate::routing::model::{PER_MINUTE, TOO_BIG};
use crate::tests_route::{decided, rig_parts, session, turn, Rig};
use crate::turn::route_step::Weight;
use crate::turn::{Failure, TurnError, MINUTE_CLASS};
use theseus_judge::fake::FakeJev;

const CASES: &str = include_str!("../../../../../theseus-judge/packs/route.v26.shape.cases.toml");

/// The owner's Cerebras settings (the free plan, the `gpt_oss` profile's output at 2,048), Claude answering `n`
/// times, and `long`: every switch past the first message weighs the session's context against a line of one token,
/// as a long Discord DM's does against the default's.
fn owners(jev: &FakeJev, n: usize, long: bool) -> (Rig, Arc<FakeProvider>) {
    let texts = (0..n)
        .map(|i| Scripted::text(&format!("Quick answer {i}.")))
        .collect();
    let fake = Arc::new(FakeProvider::scripted(texts));
    let f = fake.clone();
    let r = rig_parts(
        Some(jev),
        n,
        |c| {
            c.serve_cerebras(Some("free"));
            c.set_max_output("gpt_oss", 2_048);
            if long {
                c.routing.cold_switch_tokens = 1;
            }
        },
        |p| {
            p.providers.insert("cerebras".into(), f);
        },
    );
    (r, fake)
}

/// The Q cases: (id, message, model, tools, history).
fn q_cases() -> Vec<(String, String, String, String, String)> {
    let file: toml::Table = toml::from_str(CASES).unwrap();
    let s = |c: &toml::Value, k: &str| c[k].as_str().unwrap().to_string();
    file["case"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c.get("model").is_some())
        .map(|c| {
            (
                s(c, "id"),
                s(c, "message"),
                s(c, "model"),
                s(c, "tools"),
                s(c, "history"),
            )
        })
        .collect()
}

/// Each Q case opens a conversation of its own: Jev answering its labels, the call goes to the model the case
/// labels, gpt-oss-120b on Cerebras or Haiku on Anthropic, and a quick one goes without tools.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_quick_case_lands_on_the_model_the_pack_says() {
    let cases = q_cases();
    assert_eq!(cases.len(), 6);
    let jev = FakeJev::start().unwrap();
    let (r, cerebras) = owners(&jev, cases.len(), false);
    for (id, message, model, tools, history) in &cases {
        says(&jev, model, tools, history);
        let (c0, a0) = (cerebras.requests().len(), r.claude.requests().len());
        let res = turn(&r.core, None, message, None).await;
        let (on_cerebras, on_claude) = (cerebras.requests(), r.claude.requests());
        match model.as_str() {
            "gpt_oss" => {
                assert_eq!((on_cerebras.len(), on_claude.len()), (c0 + 1, a0), "{id}");
                assert_eq!(on_cerebras[c0].model, "gpt-oss-120b", "{id}");
                assert!(
                    on_cerebras[c0].tools.is_empty(),
                    "{id}: a quick reply offers no tool"
                );
                assert_eq!(res.model, "gpt-oss-120b", "{id}");
            }
            // No small talk: the floor answers.
            "haiku" if tools != "no_tools" || history == "much" => {
                assert_eq!(on_claude[a0].model, SONNET, "{id}");
            }
            "haiku" => {
                assert_eq!((on_cerebras.len(), on_claude.len()), (c0, a0 + 1), "{id}");
                assert_eq!(on_claude[a0].model, "claude-haiku-5-5", "{id}");
                assert_eq!(
                    on_claude[a0].tools.is_empty(),
                    tools == "no_tools" && history != "much",
                    "{id}"
                );
            }
            other => panic!("{id}: no Q case labels {other}"),
        }
    }
}

/// "hi" on a long DM warm on Sonnet, the owner's case of 2026-12-16 22:26: an earlier turn of work on Sonnet, then a
/// greeting Jev is sure is gpt_oss's and quick. It goes to gpt-oss-120b at once, though the session's context is past
/// the cache hold's line (which would wait for an agreeing turn a greeting never has) and its cache is warm on
/// Sonnet (which the warm-cache guard prices as a whole prefix written cold). The session stays on Sonnet: its next
/// message, a question about the work, starts and runs there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hi_on_a_long_warm_dm_is_a_one_turn_detour_to_gpt_oss() {
    let jev = FakeJev::start().unwrap();
    let (r, cerebras) = owners(&jev, 3, true);
    says(&jev, "sonnet", "needs_tools", "much");
    let first = turn(
        &r.core,
        None,
        "Walk me through the pier log's export again.",
        None,
    )
    .await;
    let sid = first.session_id.clone();
    assert_eq!(first.model, SONNET);

    says(&jev, "gpt_oss", "no_tools", "none");
    let hi = turn(&r.core, Some(&sid), "hi", None).await;
    assert_eq!(
        hi.model, "gpt-oss-120b",
        "the greeting went to gpt-oss-120b"
    );
    let sent = cerebras.requests();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].tools.is_empty());
    assert_eq!(r.claude.requests().len(), 1, "Sonnet was not called for it");
    let row = &decided(&r.core.store)[1];
    assert_eq!(row["reason"], "verdict", "{row}");
    let detail = row["detail"].as_str().unwrap_or("");
    assert!(
        detail.contains("a one-turn detour: the session stays on"),
        "{detail}"
    );
    // The session is where it was: no move recorded, its last target not the detour's.
    let s = session(&r.core, &sid);
    assert!(
        s.routed.as_ref().is_none_or(|r| r.profile.is_none()),
        "{:?}",
        s.routed
    );
    assert_ne!(
        s.last_target.as_ref().map(|t| t.model.as_str()),
        Some("gpt-oss-120b")
    );

    says(&jev, "parent", "needs_tools", "much");
    let next = turn(&r.core, Some(&sid), "And which keeper signs it?", None).await;
    assert_eq!(next.model, SONNET, "the next message starts on Sonnet");
    assert_eq!(cerebras.requests().len(), 1);
}

/// The fit's words name the limit that bound it, and the plan's tokens a minute is never called a window (the owner's
/// rule that a report must not mislead): `theseus why`'s, a task's brief's and a checkpoint's are these.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_fit_names_the_limit_that_bound_it() {
    let jev = FakeJev::start().unwrap();
    let (r, _) = owners(&jev, 1, false);
    let runner = &r.core.runner;
    let minute = runner.too_big_words(
        "gpt_oss",
        "gpt-oss-120b",
        PER_MINUTE,
        Weight::counted(30_000, 28_500),
    );
    assert!(
        minute.contains("more than the plan's 30,000 tokens a minute"),
        "{minute}"
    );
    assert!(minute.contains("(cerebras plan free)"), "{minute}");
    assert!(
        minute.contains("its window is not what bound it"),
        "{minute}"
    );
    assert!(!minute.contains("window of"), "{minute}");
    let window = runner.too_big_words(
        "gpt_oss",
        "gpt-oss-120b",
        TOO_BIG,
        Weight::counted(60_000, 50_000),
    );
    assert!(
        window.contains("more than its 65,536-token window"),
        "{window}"
    );
    assert!(!window.contains("a minute"), "{window}");
}

/// A request no fresh minute holds fails before any call, as the plan's per-minute limit, never the model's window,
/// and nothing is sent: a turn pinned to gpt_oss on the free plan whose profile reserves 29,000 tokens of output, so
/// that its request and that output pass the 30,000 a minute, while its window (65,536 less the output and the
/// headroom) still takes the request. It is the minute that bounds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_no_minute_holds_fails_naming_the_plans_minute() {
    let jev = FakeJev::start().unwrap();
    let cerebras = Arc::new(FakeProvider::scripted(vec![Scripted::text("Never sent.")]));
    let f = cerebras.clone();
    let r = rig_parts(
        Some(&jev),
        1,
        |c| {
            c.serve_cerebras(Some("free"));
            c.set_max_output("gpt_oss", 29_000);
        },
        |p| {
            p.providers.insert("cerebras".into(), f);
        },
    );
    let err =
        crate::tests_route::try_turn_attached(&r.core, None, "hello", Some("gpt_oss"), Vec::new())
            .await
            .expect_err("refused before any call");
    let te = err.downcast_ref::<TurnError>().expect("a turn's failure");
    assert_eq!(te.class, MINUTE_CLASS, "{:#}", te.source);
    let text = format!("{:#}", te.source);
    assert!(text.contains("the plan's 30,000 tokens a minute"), "{text}");
    assert!(
        text.contains("The model's window (65,536 tokens) is not what bound it"),
        "{text}"
    );
    assert!(!text.contains("window of 30,000"), "{text}");
    assert!(cerebras.requests().is_empty(), "nothing was sent");
}

/// A `429` on a model whose plan names tokens a minute says, in plain words, that the minute's tokens were spent and a
/// fresh minute refills them; any other failure, or a model with no such plan, is left as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rate_limit_on_the_plan_says_its_minute_was_spent() {
    let jev = FakeJev::start().unwrap();
    let (r, _) = owners(&jev, 1, false);
    let runner = &r.core.runner;
    let failure = |class: &str| Failure {
        class: class.into(),
        transient: true,
        usage_unknown: false,
        reason: format!("provider:{class}"),
        source: anyhow::anyhow!("rate limited (429): too many tokens"),
    };
    let words = runner
        .minute_spent_words("gpt-oss-120b", &failure("rate_limited"))
        .expect("said");
    assert!(
        words.starts_with("rate limited (429): too many tokens"),
        "{words}"
    );
    assert!(
        words.contains("the plan's 30,000 tokens a minute (cerebras plan free)"),
        "{words}"
    );
    assert!(words.contains("a fresh minute refills them"), "{words}");
    assert_eq!(
        runner.minute_spent_words("gpt-oss-120b", &failure("overloaded")),
        None
    );
    assert_eq!(
        runner.minute_spent_words(SONNET, &failure("rate_limited")),
        None
    );
}

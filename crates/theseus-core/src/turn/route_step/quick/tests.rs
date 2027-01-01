//! A quick reply and the fit by the plan (issue 131), on the daemon's own turn path with the fake Jev and invented
//! messages: Jev's shape answers compile a quick reply small and without tools for gpt-oss-120b; a reply that needs a
//! tool keeps them; a 429 on the quick model is answered on the session's model; the plan's tokens a minute and a
//! profile's working window bound what routing may send there.

use std::sync::Arc;

use theseus_judge::fake::{FakeJev, Scripted as Jev};

use super::{quick_room, QUICK_HERE_TOKENS};
use crate::judge::quick::History;
use crate::provider::{FakeProvider, ProviderError, RateLimitInfo, Scripted};
use crate::routing::model::SONNET;
use crate::routing::model::{PER_MINUTE, TOO_BIG};
use crate::tests_route::{decided, rig_parts, turn, Rig};
use crate::turn::route_step::Weight;

/// Jev's answers: the model, and the reply's shape, each at 0.95; a reply that needs neither tool nor history is to small
/// talk.
pub(super) fn says(jev: &FakeJev, model: &str, tools: &str, history: &str) {
    let kind = match (tools, history) {
        ("no_tools", "none" | "recent") => "social",
        _ => "follow_up",
    };
    for (q, option) in [
        ("kind", kind),
        ("model", model),
        ("effort", "low"),
        ("tools", tools),
        ("history", history),
    ] {
        jev.script(
            q,
            Jev::Choice {
                option: option.into(),
                confidence: 0.95,
            },
        );
    }
}

/// A rig with Cerebras on `plan` and its `gpt_oss` profile, the provider's fake answering `cerebras`.
pub(super) fn rig(
    jev: &FakeJev,
    plan: Option<&str>,
    cerebras: Vec<Scripted>,
) -> (Rig, Arc<FakeProvider>) {
    rig_on(jev, plan, cerebras, "sonnet")
}

/// [`rig`] with `live` as the live profile: a small one, and the floor leaves a place's turns on small models.
pub(super) fn rig_on(
    jev: &FakeJev,
    plan: Option<&str>,
    cerebras: Vec<Scripted>,
    live: &str,
) -> (Rig, Arc<FakeProvider>) {
    let fake = Arc::new(FakeProvider::scripted(cerebras));
    let f = fake.clone();
    let r = rig_parts(
        Some(jev),
        2,
        |c| {
            c.serve_cerebras(plan);
            c.model.live = live.into();
        },
        |p| {
            p.providers.insert("cerebras".into(), f);
        },
    );
    (r, fake)
}

#[test]
fn a_quick_replys_history_is_small_or_none() {
    assert_eq!(quick_room(History::None).here, Some(0));
    assert_eq!(quick_room(History::Recent).here, Some(QUICK_HERE_TOKENS));
    assert_eq!(quick_room(History::Recent).keep, Some(0));
}

/// The two limits, each weighed its own way (the owner's correction of 2026-12-16 22:30: a plan's tokens a minute
/// is a bucket that refills, not a window). The free trial's window, 65,536, is hard: the upper bound, the profile's
/// 8,192 of output and the compiler's 4,096 of headroom. Its 30,000 tokens a minute is soft: the plain estimate and
/// the output alone, to the last token, and never a window. A working window lower still bounds the window lower;
/// Sonnet's is untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_plans_tokens_a_minute_and_a_working_window_bound_the_fit() {
    let jev = FakeJev::start().unwrap();
    let (r, _) = rig(&jev, None, vec![]);
    let runner = &r.core.runner;
    let w = |n: u64| Weight::counted(n, n);
    let unusable = |w: Weight, name: &str| runner.route_profiles_for(w)[name].unusable;
    assert_eq!(unusable(w(21_808), "gpt_oss"), None);
    assert_eq!(unusable(w(21_809), "gpt_oss"), Some(PER_MINUTE));
    assert_eq!(unusable(w(21_809), "sonnet"), None);
    // The window, hard, at the upper bound: 65,536 less 8,192 and 4,096 is 53,248.
    assert_eq!(unusable(Weight::counted(53_248, 1_000), "gpt_oss"), None);
    assert_eq!(
        unusable(Weight::counted(53_249, 1_000), "gpt_oss"),
        Some(TOO_BIG)
    );
    // The plan lowers no window: the minute is its own limit.
    assert_eq!(runner.working_limit("gpt_oss", "gpt-oss-120b"), None);
    assert_eq!(runner.minute_limit("gpt-oss-120b"), Some(30_000));
    assert_eq!(runner.working_limit("sonnet", SONNET), None);
    assert_eq!(runner.minute_limit(SONNET), None);

    let (r, _) = rig_parts_paygo_with_window(&jev);
    let runner = &r.core.runner;
    assert_eq!(
        runner.working_limit("gpt_oss", "gpt-oss-120b"),
        Some(20_000)
    );
    let unusable = |n: u64| runner.route_profiles_for(w(n))["gpt_oss"].unusable;
    assert_eq!((unusable(7_712), unusable(7_713)), (None, Some(TOO_BIG)));
}

/// Pay as you go, with the `gpt_oss` profile's working window at 20,000.
fn rig_parts_paygo_with_window(jev: &FakeJev) -> (Rig, Arc<FakeProvider>) {
    let fake = Arc::new(FakeProvider::scripted(vec![]));
    let f = fake.clone();
    let r = rig_parts(
        Some(jev),
        1,
        |c| {
            c.serve_cerebras(Some("paygo"));
            c.set_working_window("gpt_oss", 20_000);
        },
        |p| {
            p.providers.insert("cerebras".into(), f);
        },
    );
    (r, fake)
}

/// A thank-you Jev sends to gpt_oss, needing no tool and no history: the request Cerebras gets offers no tool, and
/// `theseus why` says it was a quick reply and names the plan.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quick_reply_is_compiled_without_tools_for_the_quick_model() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "gpt_oss", "no_tools", "none");
    let (r, cerebras) = rig(&jev, Some("paygo"), vec![Scripted::text("You're welcome!")]);
    let res = turn(&r.core, None, "Thanks, that fixed it!", None).await;
    let sent = cerebras.requests();
    assert_eq!(sent.len(), 1, "one call, on the quick model");
    assert_eq!(sent[0].model, "gpt-oss-120b");
    assert!(sent[0].tools.is_empty(), "{:?}", sent[0].tools.len());
    assert!(r.claude.requests().is_empty());
    assert_eq!(res.route.as_ref().unwrap().reason, "verdict");
    let detail = decided(&r.core.store)[0]["detail"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(
        detail.contains("a quick reply: no tools, no history"),
        "{detail}"
    );
    assert!(detail.contains("cerebras plan paygo"), "{detail}");
    // `theseus why` states how the plan's two limits are weighed (issue 131, the owner's correction of 22:30).
    assert!(
        detail
            .contains("the window bounds one request, and the tokens a minute refill each minute"),
        "{detail}"
    );
}

/// Issue 137: the tools note's menu names tools to load, and a quick reply offers none, so its request leaves the
/// menu out and is what it was before the menu; a reply that needs a tool keeps it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quick_reply_leaves_the_tools_menu_out() {
    for (tools, menu) in [("no_tools", false), ("needs_tools", true)] {
        let jev = FakeJev::start().unwrap();
        says(&jev, "gpt_oss", tools, "none");
        let fake = Arc::new(FakeProvider::scripted(vec![Scripted::text("ok")]));
        let f = fake.clone();
        let r = rig_parts(
            Some(&jev),
            2,
            |c| {
                c.serve_cerebras(Some("paygo"));
                c.model.live = "haiku".into();
            },
            |p| {
                p.cfg.tools.defer.enabled = true;
                p.providers.insert("cerebras".into(), f);
            },
        );
        turn(&r.core, None, "Thanks, that fixed it!", None).await;
        let sent = fake.requests();
        assert_eq!(sent[0].model, "gpt-oss-120b", "{tools}");
        let system = crate::tests_places::system_text(&sent[0]);
        assert_eq!(
            system.contains(crate::tools_defer::menu::SENTENCE),
            menu,
            "{tools}: {system}"
        );
    }
}

/// The same pick, but Jev says the reply needs a tool: the request keeps its tools (it is not a quick reply).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_that_needs_a_tool_keeps_its_tools() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "gpt_oss", "needs_tools", "none");
    let (r, cerebras) = rig_on(&jev, Some("paygo"), vec![Scripted::text("Done.")], "haiku");
    turn(&r.core, None, "What's on my calendar today?", None).await;
    let sent = cerebras.requests();
    assert_eq!(sent[0].model, "gpt-oss-120b");
    assert!(!sent[0].tools.is_empty());
    let detail = decided(&r.core.store)[0]["detail"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(!detail.contains("a quick reply"), "{detail}");
}

/// The quick model answers 429: the turn is answered on the session's own model, its request whole (its tools
/// offered), and does not fail.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rate_limited_quick_reply_is_answered_on_the_sessions_model() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "gpt_oss", "no_tools", "recent");
    let limited = Scripted::Fail(ProviderError::RateLimited {
        message: "too many requests".into(),
        retry_after_secs: Some(30),
        // The key's own figure: the free trial's, where the config says pay as you go.
        rate_limit: RateLimitInfo {
            tokens_limit: Some(30_000),
            ..RateLimitInfo::default()
        },
    });
    let (r, cerebras) = rig(&jev, Some("paygo"), vec![limited]);
    let res = turn(&r.core, None, "Good morning!", None).await;
    assert_eq!(
        cerebras.requests().len(),
        1,
        "the quick model was tried once"
    );
    let claude = r.claude.requests();
    assert_eq!(claude.len(), 1, "then the session's model answered");
    assert_eq!(claude[0].model, SONNET);
    assert!(
        !claude[0].tools.is_empty(),
        "compiled as any turn's, its tools offered"
    );
    assert_eq!(res.model, SONNET);
    assert!(res.output.contains("Done: answer 0."), "{}", res.output);
    // The move left no trace on where the session's next turn starts.
    let s = crate::tests_route::session(&r.core, &res.session_id);
    assert!(s.routed.is_none(), "{:?}", s.routed);
    assert_ne!(
        s.last_target.as_ref().map(|t| t.model.as_str()),
        Some("gpt-oss-120b")
    );
    // The 429's limit disagrees with the plan the config names, and health says so.
    let plans = r.core.health().plans;
    let p = plans
        .iter()
        .find(|p| p.model == "gpt-oss-120b")
        .expect("the plan in health");
    assert_eq!(
        (p.plan.as_str(), p.reported_tokens_per_minute),
        ("paygo", Some(30_000))
    );
}

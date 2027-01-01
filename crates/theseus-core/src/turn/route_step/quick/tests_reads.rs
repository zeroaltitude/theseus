//! A minimal tool set on the turn path (issue 132), with the fake Jev and invented messages: route.v26's `reads`
//! offers a reply the read set alone, on a switch and on a cold stay; a profile's `tools` narrows a turn pinned to it;
//! and the fit weighs a pick whose profile offers fewer tools without the rest.

use theseus_judge::fake::FakeJev;

use super::tests::{rig, says};
use crate::provider::{ProviderRequest, Scripted};
use crate::routing::model::PER_MINUTE;
use crate::routing::model::SONNET;
use crate::tests_route::{rig_parts, turn};
use crate::tool_allow::READS;
use crate::turn::route_step::Weight;

fn names(q: &ProviderRequest) -> Vec<String> {
    (q.tools.iter())
        .filter_map(|d| d["name"].as_str().map(str::to_string))
        .collect()
}

/// The read set where no language server is set up.
const READ_WIRES: [&str; 4] = ["context_history", "fs_grep", "fs_list", "fs_read"];

/// Jev says the reply only reads and picks Haiku: the call Haiku gets offers the read set alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_that_only_reads_is_offered_the_read_set_on_a_switch() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "haiku", "reads", "none");
    let (r, _) = super::tests::rig_on(&jev, Some("paygo"), vec![], "gpt_oss");
    let res = turn(&r.core, None, "What's in the docs folder?", None).await;
    let sent = r.claude.requests();
    assert_eq!(sent.len(), 1, "one call");
    assert_eq!(sent[0].model, "claude-haiku-5-5");
    assert_eq!(names(&sent[0]), READ_WIRES);
    assert_eq!(res.route.as_ref().unwrap().reason, "verdict");
}

/// The same answer where the turn stays on its own model's cold cache (a new conversation): its tools settle again,
/// narrowed; a reply that needs other tools keeps the whole set.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_that_only_reads_on_a_cold_stay_is_offered_the_read_set() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "sonnet", "reads", "none");
    let (r, _) = rig(&jev, Some("paygo"), vec![]);
    turn(&r.core, None, "Show me the README.", None).await;
    let sent = r.claude.requests();
    assert_eq!(sent[0].model, SONNET);
    assert_eq!(names(&sent[0]), READ_WIRES);

    let jev = FakeJev::start().unwrap();
    says(&jev, "sonnet", "needs_tools", "none");
    let (r, _) = rig(&jev, Some("paygo"), vec![]);
    turn(&r.core, None, "Delete the old logs folder.", None).await;
    let sent = r.claude.requests();
    assert!(
        sent[0].tools.len() > READ_WIRES.len(),
        "the whole set: {}",
        sent[0].tools.len()
    );
}

/// A turn pinned to a profile whose `tools` names the read set (the owner's `theseus ask -P gpt_oss`): the request
/// gpt-oss-120b gets offers those tools alone, and nothing of them is deferred.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_on_a_profile_with_tools_is_offered_those_alone() {
    let jev = FakeJev::start().unwrap();
    let fake = std::sync::Arc::new(crate::provider::FakeProvider::scripted(vec![
        Scripted::text("Three files."),
    ]));
    let f = fake.clone();
    let r = rig_parts(
        Some(&jev),
        1,
        |c| {
            c.serve_cerebras(Some("paygo"));
            c.set_profile_tools("gpt_oss", READS);
        },
        |p| {
            p.providers.insert("cerebras".into(), f);
        },
    );
    turn(&r.core, None, "List the docs folder.", Some("gpt_oss")).await;
    let sent = fake.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].model, "gpt-oss-120b");
    assert_eq!(names(&sent[0]), READ_WIRES);
}

/// The fit (issue 132, line 4): a pick is weighed with the tools its own compile carries. A profile whose `tools` offers
/// fewer than the request carries is credited the rest at the pick's own JSON figure (its set taken at its widest);
/// on the free plan's 30,000 tokens a minute, a request whose tools outweigh the room fits gpt_oss once its profile
/// names the read set.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pick_is_weighed_with_the_tools_its_own_compile_carries() {
    let jev = FakeJev::start().unwrap();
    let w = Weight {
        upper: 25_000,
        plain: 25_000,
        tools_bytes: 20_000,
        tools_base: 20_000,
        ..Weight::default()
    };
    let (r, _) = rig(&jev, None, vec![]);
    assert_eq!(
        r.core.runner.route_profiles_for(w)["gpt_oss"].unusable,
        Some(PER_MINUTE),
        "the whole set does not fit the minute"
    );
    let fake = std::sync::Arc::new(crate::provider::FakeProvider::scripted(vec![]));
    let r = rig_parts(
        Some(&jev),
        1,
        |c| {
            c.serve_cerebras(None);
            c.set_profile_tools("gpt_oss", READS);
        },
        |p| {
            p.providers.insert("cerebras".into(), fake);
        },
    );
    let runner = &r.core.runner;
    assert_eq!(runner.route_profiles_for(w)["gpt_oss"].unusable, None);
    let reads: Vec<String> = READS.iter().map(|n| n.to_string()).collect();
    let kept = runner.allowed_bytes(&reads);
    assert!(kept > 0 && kept < 20_000, "{kept}");
    let gpt = crate::catalog::cerebras::RATES;
    let p = r.core.cfg.all_profiles()["gpt_oss"].clone();
    let off = ((20_000 - kept) as f64 / gpt.json).floor() as u64;
    assert_eq!(runner.picked(&p, w).at(gpt), (25_000 - off, 25_000 - off));
    // A request that carries no more than the set is credited nothing.
    let small = Weight {
        tools_bytes: kept,
        tools_base: kept,
        ..w
    };
    assert_eq!(runner.picked(&p, small).at(gpt), (25_000, 25_000));
}

/// The review's two findings on the fit (issue 132): a request narrowed by its own profile, weighed for a pick that
/// offers the whole set, carries the rest too (never lighter than its compile); and the tools' credit is taken at the
/// pick's JSON figure, never scaled by a census of mostly prose.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broader_pick_weighs_more_and_tools_are_weighed_as_json() {
    let jev = FakeJev::start().unwrap();
    let (r, _) = rig(&jev, None, vec![]);
    let runner = &r.core.runner;
    let sonnet = r.core.cfg.all_profiles()["sonnet"].clone();
    let claude = crate::catalog::TokenRates::of(SONNET);
    let narrowed = Weight {
        upper: 10_000,
        plain: 10_000,
        tools_bytes: 3_000,
        tools_base: 60_000,
        ..Weight::default()
    };
    let more = ((60_000 - 3_000) as f64 / claude.json).ceil() as u64;
    let (upper, plain) = runner.picked(&sonnet, narrowed).at(claude);
    assert_eq!(plain, 10_000 + more);
    assert!(upper >= 10_000 + more, "{upper}");
    assert_eq!(
        runner.route_profiles_for(narrowed)["gpt_oss"].unusable,
        Some(PER_MINUTE),
        "the whole set does not fit the free minute, however small the narrowed request was"
    );
    // A census of mostly prose, counted at Claude's figures, weighed for gpt-oss-120b with the read set: the tools'
    // credit is their bytes at gpt-oss-120b's JSON figure, beside the census's own re-estimate.
    let census = crate::provider::Census {
        json: 20_000,
        text: 60_000,
        ..Default::default()
    };
    let w = Weight {
        upper: census.tokens(claude),
        plain: census.tokens(claude),
        census: Some((census, claude)),
        tools_bytes: 20_000,
        tools_base: 20_000,
        pick_tools: Some(2_000),
        ..Weight::default()
    };
    let gpt = crate::catalog::cerebras::RATES;
    let fresh = census.tokens(gpt);
    let off = (18_000_f64 / gpt.json).floor() as u64;
    assert_eq!(w.at(gpt).1, fresh - off);
}

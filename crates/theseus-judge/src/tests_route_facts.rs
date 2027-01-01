//! route.v10's state facts and the job message builder (theseus-9f72b): the
//! facts in the inbound state (three since issue 46, which stopped writing
//! `restricted_models`), the 3,000-token cap with all of them at
//! their worst, and a background job as the same ask every other site makes.

use serde_json::Value;

use crate::builders::{
    job, job_input, prepare, InboundInput, Input, JobInput, JobKind, PricePeriod, RestrictedModels,
    RouteFacts, SwitchCost, TASK_MODELS,
};
use crate::state::NoScrub;

fn input() -> InboundInput {
    serde_json::from_str(include_str!("../fixtures/inputs/inbound.json")).unwrap()
}

fn facts() -> RouteFacts {
    RouteFacts {
        price_period: PricePeriod::OffPeak,
        restricted_models: RestrictedModels::Allowed,
        last_reply_model: Some("claude-sonnet-5-5".into()),
        task_models: vec!["claude-sonnet-5-5".into(), "deepseek-flash".into()],
        est_tokens: None,
        current_model: None,
        switch_cost: None,
        cheaper_model: None,
        previous_turn: None,
        objective: None,
        next_model_up: None,
    }
}

fn state_of(i: InboundInput) -> (Value, Vec<String>, u64) {
    let p = crate::pack::retired("route.v8").unwrap();
    let b = prepare(&p, &Input::Inbound(i), &NoScrub).unwrap();
    (b.state.value(), b.state.fields.clone(), b.state.tokens)
}

#[test]
fn the_four_facts_reach_the_state() {
    let mut i = input();
    i.route = Some(facts());
    let (v, _, _) = state_of(i);
    assert_eq!(v["price_period"], "off_peak");
    assert!(v.get("restricted_models").is_none(), "{v}");
    assert_eq!(v["last_reply_model"], "claude-sonnet-5-5");
    assert_eq!(
        v["task_models"],
        serde_json::json!(["claude-sonnet-5-5", "deepseek-flash"])
    );
}

#[test]
fn a_state_without_facts_has_none_of_the_four() {
    let (v, _, _) = state_of(input());
    for k in [
        "price_period",
        "restricted_models",
        "last_reply_model",
        "task_models",
    ] {
        assert!(v.get(k).is_none(), "{k} in a state with no facts");
    }
}

/// Outside a task, and before any reply, only the two the daemon always knows.
#[test]
fn the_last_reply_and_the_task_models_are_left_out_when_there_are_none() {
    let mut i = input();
    i.route = Some(RouteFacts {
        last_reply_model: None,
        task_models: Vec::new(),
        restricted_models: RestrictedModels::NotAllowed,
        price_period: PricePeriod::Peak,
        est_tokens: None,
        current_model: None,
        switch_cost: None,
        cheaper_model: None,
        previous_turn: None,
        objective: None,
        next_model_up: None,
    });
    let (v, _, _) = state_of(i);
    assert_eq!(v["price_period"], "peak");
    assert!(v.get("restricted_models").is_none(), "{v}");
    assert!(v.get("last_reply_model").is_none());
    assert!(v.get("task_models").is_none());
}

#[test]
fn facts_parse_from_the_inputs_json_and_a_stray_key_is_refused() {
    let mut v: Value =
        serde_json::from_str(include_str!("../fixtures/inputs/inbound.json")).unwrap();
    v["route"] = serde_json::json!({"price_period": "peak", "restricted_models": "not_allowed"});
    let i: InboundInput = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(i.route.unwrap().price_period, PricePeriod::Peak);
    v["route"]["cost_now"] = 1.into();
    assert!(serde_json::from_value::<InboundInput>(v).is_err());
}

/// The worst a state can be: a megabyte message, the previous message and
/// reply, 2,000 live tasks, and every fact at its longest. The cap holds, and
/// the facts, which are small and sure, are the last things the cap cuts.
#[test]
fn the_state_stays_under_its_cap_with_every_fact_at_its_worst() {
    let big = "a very long line of text that goes on ".repeat(30_000);
    let item = "an item of two kilobytes or so ".repeat(64);
    let mut i = input();
    i.message = big.clone();
    i.previous_human_message = Some(big.clone());
    i.last_reply = Some(big);
    i.live_tasks = (0..2_000)
        .map(|n| crate::builders::TaskInput {
            id: format!("t{n}"),
            brief: item.clone(),
            state: item.clone(),
        })
        .collect();
    i.route = Some(RouteFacts {
        price_period: PricePeriod::OffPeak,
        restricted_models: RestrictedModels::NotAllowed,
        last_reply_model: Some("m".repeat(5_000).into()),
        task_models: (0..500)
            .map(|n| format!("{n}-{}", "model".repeat(400)))
            .collect(),
        est_tokens: Some(u64::MAX),
        current_model: Some("m".repeat(5_000).into()),
        switch_cost: Some(SwitchCost::CheaperToStay),
        cheaper_model: Some("c".repeat(5_000).into()),
        previous_turn: None,
        objective: None,
        next_model_up: None,
    });
    let p = crate::pack::retired("route.v8").unwrap();
    assert_eq!(p.state_cap_tokens, 3000);
    let b = prepare(&p, &Input::Inbound(i), &NoScrub).unwrap();
    assert!(b.state.tokens <= 3000, "{} tokens", b.state.tokens);
    for k in [
        "price_period",
        "last_reply_model",
        "task_models",
        "current_model",
        "switch_cost",
        "cheaper_model",
    ] {
        assert!(b.state.fields.iter().any(|f| f == k), "{k} was cut");
    }
    let v = b.state.value();
    // theseus-h66v4.8: the name is clipped like the model ids beside it.
    assert!(v["cheaper_model"].as_str().unwrap().chars().count() <= 40);
    let models = v["task_models"].as_array().unwrap();
    assert_eq!(models.len(), TASK_MODELS);
    assert!(models
        .iter()
        .all(|m| m.as_str().unwrap().chars().count() <= 60));
}

fn kinds() -> Vec<JobKind> {
    vec![
        JobKind::Compaction {
            oldest_tokens: 12_000,
            summary_tokens: 800,
            labels: vec!["code".into(), "confidential".into()],
        },
        JobKind::Synthesis {
            subject: "the tide tables".into(),
            sources: 3,
            owner_material: false,
        },
        JobKind::SelfBuilder {
            brief: "retry the flaky fetch\nwith a shorter wait".into(),
            private: false,
        },
        JobKind::SelfReviewer {
            diff_summary: "adds a retry to fetch.rs".into(),
            builder_model: Some("claude-sonnet-5-5".into()),
            private: false,
        },
    ]
}

fn job_in(kind: JobKind, f: RouteFacts) -> JobInput {
    JobInput { kind, facts: f }
}

#[test]
fn a_job_is_one_paragraph_asked_in_place_job_with_the_facts() {
    for kind in kinds() {
        let ji = job_input(&job_in(kind.clone(), facts()));
        assert_eq!(ji.place_kind, "job", "{kind:?}");
        assert!(!ji.message.trim().is_empty(), "{kind:?}");
        assert!(!ji.message.contains('\n'), "{kind:?}: {}", ji.message);
        assert!(ji.live_tasks.is_empty() && ji.live_threads.is_empty());
        assert_eq!(
            ji.route.as_ref().unwrap().price_period,
            PricePeriod::OffPeak
        );
        // The state, which the route pack reads, carries the place and facts.
        let p = crate::pack::retired("route.v8").unwrap();
        let b = job(&job_in(kind.clone(), facts()), p.state_cap_tokens, &NoScrub);
        let v = b.state.value();
        assert_eq!(v["place_kind"], "job", "{kind:?}");
        assert_eq!(v["price_period"], "off_peak", "{kind:?}");
        assert!(b.state.tokens <= p.state_cap_tokens);
    }
}

#[test]
fn each_jobs_message_says_its_work() {
    let m = |k: JobKind| job_input(&job_in(k, facts())).message;
    let ks = kinds();
    let c = m(ks[0].clone());
    assert!(c.contains("oldest 12000 tokens"), "{c}");
    assert!(c.contains("at most 800 tokens"), "{c}");
    assert!(c.contains("code, confidential"), "{c}");
    let s = m(ks[1].clone());
    assert!(
        s.contains("3 sources") && s.contains("the tide tables"),
        "{s}"
    );
    let b = m(ks[2].clone());
    assert!(
        b.contains("retry the flaky fetch with a shorter wait"),
        "{b}"
    );
    let r = m(ks[3].clone());
    assert!(r.contains("adds a retry to fetch.rs"), "{r}");
}

/// The reviewer's state names the builder's model beside the task's, so the
/// pack can see who wrote the change.
#[test]
fn the_reviewers_state_names_the_builders_model() {
    let mut f = facts();
    f.task_models = Vec::new();
    let ji = job_input(&job_in(kinds()[3].clone(), f));
    assert_eq!(
        ji.route.unwrap().task_models,
        vec!["claude-sonnet-5-5".to_string()]
    );
}

/// No job floors `restricted_models` since the restricted-origin rule was
/// deleted (2026-11-21): the facts go through as given, private or not.
#[test]
fn a_jobs_restricted_models_is_the_facts_own() {
    for kind in kinds() {
        for r in [RestrictedModels::Allowed, RestrictedModels::NotAllowed] {
            let mut f = facts();
            f.restricted_models = r;
            let ji = job_input(&job_in(kind.clone(), f));
            assert_eq!(ji.route.unwrap().restricted_models, r, "{kind:?}");
        }
    }
}

#[test]
fn a_huge_job_stays_under_the_cap() {
    let big = "a very long line of text that goes on ".repeat(30_000);
    let ji = job_in(
        JobKind::SelfBuilder {
            brief: big,
            private: false,
        },
        facts(),
    );
    let b = job(&ji, 3000, &NoScrub);
    assert!(b.state.tokens <= 3000, "{} tokens", b.state.tokens);
    assert!(b.state.fields.iter().any(|f| f == "price_period"));
}

/// The step up (issue 120): the model one class above the task's own model, worked out by code from the newest of
/// `task_models`, and in the state only when the facts carry it, which the daemon and the probe set only for a route
/// version that reads it (route.v19 on): every older version's state is byte for byte the one before.
#[test]
fn the_step_up_is_code_from_the_tasks_own_model_and_only_a_reader_sees_it() {
    use crate::builders::{next_model_up, reads_next_model_up, StepUp};
    assert_eq!(next_model_up("deepseek-flash"), Some(StepUp::Sonnet));
    assert_eq!(next_model_up("claude-haiku-5-5"), Some(StepUp::Sonnet));
    assert_eq!(next_model_up("claude-sonnet-5-5"), Some(StepUp::Opus));
    // A stalled Opus steps up to nothing: Fable is for what Opus failed at, never for a stall (build 324).
    assert_eq!(next_model_up("claude-opus-5-5"), None);
    assert_eq!(next_model_up("claude-fable-5-2"), None);
    assert_eq!(next_model_up("gpt-6-astra"), None);
    assert_eq!(next_model_up("gpt-oss-120b"), Some(StepUp::Sonnet));
    let mut f = facts();
    f.step_up();
    // The newest of task_models ran the loops: deepseek-flash, so sonnet.
    assert_eq!(f.next_model_up, Some(StepUp::Sonnet));
    let mut i = input();
    i.route = Some(f.clone());
    let (v, _, _) = state_of(i);
    assert_eq!(v["next_model_up"], "sonnet");
    let mut plain = input();
    plain.route = Some(facts());
    let (v, _, _) = state_of(plain);
    assert!(v.get("next_model_up").is_none(), "{v}");
    // Outside a task there is no model to step from.
    let mut none = facts();
    none.task_models.clear();
    none.step_up();
    assert_eq!(none.next_model_up, None);
    // The live route version (route.v26, issue 131) reads it, as route.v20 and route.v19 (retired) did; route.v17,
    // retired, never did.
    let live = crate::pack::by_name("route.v26").unwrap();
    assert!(reads_next_model_up(
        &crate::pack::retired("route.v19").unwrap()
    ));
    assert!(reads_next_model_up(&live));
    let old = crate::pack::retired("route.v17").unwrap();
    assert!(!reads_next_model_up(&old));
}

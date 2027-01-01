//! `route.v13` and `effort.v2` (the owner, 2026-12-02: "we just don't want Sonnet to be chosen as often; trivial
//! SHOULD go lower (Haiku, etc.) and hard SHOULD go higher (Fable, Opus should sometimes be chosen)", and "this all
//! applies to the thinking setting we send as well"). route.v13 is route.v12 with the `model` question's
//! instructions and option blocks rewritten and no `deepseek_flash` option; every other field is v12's. effort.v2
//! has three levels where effort.v1 had five. The labelled cases moved four labels by the owner's word and their
//! efforts onto the three levels (the file's VERSION 6).

use crate::builders::{route_input, InboundInput, Input, Objective, PreviousTurn, ThreadNow};
use crate::pack::{by_name, Pack};
use crate::route_cases::{CaseSet, V10};
use crate::state::NoScrub;

fn v12() -> std::sync::Arc<Pack> {
    crate::pack::retired("route.v12").expect("route.v12 is retired, its file kept")
}

fn v13() -> std::sync::Arc<Pack> {
    crate::pack::retired("route.v13").expect("route.v13 is retired, its file kept")
}

fn means<'a>(p: &'a Pack, option: &str) -> &'a str {
    let q = p.question("model").expect("`model`");
    let o = q.options.iter().find(|o| o.id == option);
    o.and_then(|o| o.means.as_deref())
        .unwrap_or_else(|| panic!("{} offers {option}", p.name()))
}

/// Everything but the `model` question's words and options is v12's: the header, the bars, the no-match, the
/// persona question, the rollback rules. The options are the four Claude models and `parent`, in v12's order.
#[test]
fn route_v13_is_route_v12_with_new_words_and_no_flash() {
    let (old, new) = (v12(), v13());
    assert_eq!((old.version, new.version), (12, 13));
    assert_eq!(
        (old.state_cap_tokens, old.sample),
        (new.state_cap_tokens, new.sample)
    );
    assert_eq!(
        (&old.builder, &old.baseline, &old.description),
        (&new.builder, &new.baseline, &new.description)
    );
    assert_eq!(old.rollback, new.rollback);
    let (om, nm) = (
        old.question("model").unwrap(),
        new.question("model").unwrap(),
    );
    assert_eq!(om.thresholds, nm.thresholds);
    assert_eq!(
        (om.no_match.as_deref(), nm.no_match.as_deref()),
        (Some("parent"), Some("parent"))
    );
    assert_eq!(om.decides, nm.decides);
    assert_eq!(old.question("persona"), new.question("persona"));
    let ids = |p: &Pack| -> Vec<String> {
        let q = p.question("model").unwrap();
        q.options.iter().map(|o| o.id.clone()).collect()
    };
    assert_eq!(ids(&new), ["haiku", "sonnet", "opus", "fable", "parent"]);
    assert_eq!(
        ids(&old),
        [
            "haiku",
            "sonnet",
            "opus",
            "fable",
            "deepseek_flash",
            "parent"
        ]
    );
}

/// The words that carry the owner's decision, each where it belongs, and the words that kept Sonnet the
/// default gone.
#[test]
fn route_v13_says_no_model_is_the_default_and_where_the_work_goes() {
    let p = v13();
    let instructions = &p.question("model").unwrap().instructions;
    for said in [
        "judge the work, not the length of the message",
        "inherits that work's difficulty",
        "No model is the default",
        "`objective` and `previous_turn`",
    ] {
        assert!(instructions.contains(said), "{said:?}");
    }
    assert!(!instructions.contains("Sonnet is the usual answer"));
    assert!(!instructions.contains("Flash"), "no option is Flash's");
    let sonnet = means(&p, "sonnet");
    assert!(sonnet.contains("The middle tier, for ordinary work"));
    assert!(sonnet.contains("A build (a task to write and land a change) is Sonnet's by default"));
    assert!(sonnet.contains("$0.10 a cache read"), "the catalog's price");
    assert!(!sonnet.contains("Choose it when unsure"));
    let opus = means(&p, "opus");
    assert!(opus.contains("Any one of these is enough"));
    assert!(opus.contains("a live incident"));
    assert!(opus.contains("a build an independent review rejected"));
    assert!(!opus.contains("Not for programming itself"));
    let fable = means(&p, "fable");
    assert!(fable.contains("still unsolved after Opus tried it"));
    assert!(fable.contains("think very hard or as hard as it can"));
    assert!(means(&p, "haiku").contains("Not where the state says `switch_cost = cheaper_to_stay`"));
    assert!(means(&p, "parent").contains("light work"));
}

/// effort.v2: low, high and max; an answer under the 0.60 bar is `high`, the usual effort, as in effort.v1.
#[test]
fn effort_v2_has_three_levels_and_high_is_the_usual() {
    let p = crate::pack::retired("effort.v2").expect("its file kept");
    assert!(by_name("effort.v1").is_none(), "effort.v1 is retired");
    let old = crate::pack::retired("effort.v1").expect("its file kept");
    let (q, oq) = (
        p.question("effort").unwrap(),
        old.question("effort").unwrap(),
    );
    let ids: Vec<&str> = q.options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["low", "high", "max"]);
    assert_eq!(q.no_match.as_deref(), Some("high"));
    assert_eq!(q.thresholds, oq.thresholds);
    assert_eq!(p.builder, old.builder);
    for said in [
        "Judge the work, not the length of the message",
        "`previous_turn` says what effort the last turn ran at and whether it failed",
        "High is the effort for ordinary work",
    ] {
        assert!(q.instructions.contains(said), "{said:?}");
    }
}

/// effort.v4 (build 322): effort.v3 with `medium` between `low` and `high`, the usual effort and an unsure answer's;
/// `high` says what makes code and what makes design hard, and `max` is the few cases it names.
#[test]
fn effort_v4_has_four_levels_and_medium_is_the_usual() {
    let p = by_name("effort.v4").unwrap();
    let old = crate::pack::retired("effort.v3").expect("its file kept");
    let (q, oq) = (
        p.question("effort").unwrap(),
        old.question("effort").unwrap(),
    );
    let ids: Vec<&str> = q.options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["low", "medium", "high", "max"]);
    assert_eq!(oq.no_match.as_deref(), Some("high"));
    assert_eq!(q.no_match.as_deref(), Some("medium"));
    assert_eq!(q.thresholds, oq.thresholds);
    assert_eq!(p.builder, old.builder);
    assert!(q
        .instructions
        .contains("Medium is the effort for ordinary work"));
    let means = |id: &str| {
        let o = q.options.iter().find(|o| o.id == id).unwrap();
        o.means.clone().unwrap()
    };
    assert!(means("medium").contains("most code") && means("medium").contains("most design"));
    assert!(
        means("high").contains("Code is hard when")
            && means("high").contains("Design is hard when")
    );
    assert!(means("max").contains("several rounds of review"));
}

/// The cases' VERSION 6: W8 and W26 are Opus by the owner's word, at `high` since VERSION 17 (a first try at hard
/// work; `max` is for where high was not enough); W11 and W14 stay on Sonnet, there being no Flash; every effort is
/// one of effort.v4's levels; the 13 `must` cases are the same 13.
#[test]
fn the_cases_are_on_route_v13s_options_and_effort_v4s_levels() {
    let s = CaseSet::parse(V10, &v13()).unwrap();
    let case = |id: &str| s.cases.iter().find(|c| c.id == id).unwrap();
    for id in ["W8", "W26"] {
        assert_eq!(
            (case(id).want.model.as_str(), case(id).want.effort.as_str()),
            ("opus", "high"),
            "{id}"
        );
    }
    for id in ["W11", "W14"] {
        assert_eq!(case(id).want.model, "sonnet", "{id}");
    }
    assert!(s
        .cases
        .iter()
        .all(|c| ["low", "medium", "high", "max"].contains(&c.want.effort.as_str())));
    let must: Vec<&str> = s
        .cases
        .iter()
        .filter(|c| c.must)
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(
        must,
        ["W1", "W8", "W9", "W11", "W14", "W15", "W16", "W17", "W18", "W22", "W26", "W30", "W31"]
    );
    // route.v12 still reads the same file, to be compared with route.v13 on it.
    let old = CaseSet::parse(V10, &v12()).unwrap();
    assert_eq!(old.cases, s.cases);
}

fn facts() -> crate::builders::RouteFacts {
    crate::builders::RouteFacts {
        price_period: crate::builders::PricePeriod::Peak,
        restricted_models: crate::builders::RestrictedModels::Allowed,
        last_reply_model: Some("claude-sonnet-5-5".into()),
        task_models: Vec::new(),
        est_tokens: Some(60_000),
        current_model: Some("claude-sonnet-5-5".into()),
        switch_cost: Some(crate::builders::SwitchCost::AboutTheSame),
        cheaper_model: None,
        previous_turn: None,
        objective: None,
        next_model_up: None,
    }
}

fn state(pack: &str, i: &InboundInput) -> serde_json::Value {
    let p = by_name(pack).unwrap();
    crate::builders::prepare(&p, &Input::Inbound(i.clone()), &NoScrub)
        .unwrap()
        .state
        .value()
}

/// The route and effort states say what the session is working on (`objective`): a task's brief from the
/// facts, else the goal of the thread the message is in; and a state with neither carries no such key. The
/// route state carries `previous_turn` too.
#[test]
fn the_route_and_effort_states_carry_the_objective_and_the_route_the_previous_turn() {
    let mut f = facts();
    let plain = route_input("yes please", "discord_dm", f.clone());
    for pack in ["route.v26", "effort.v4"] {
        let v = state(pack, &plain);
        assert!(v.get("objective").is_none(), "{pack}: {v}");
    }
    f.objective = Some(Box::new(Objective(
        "Rename `cn_profiles` across the crate".into(),
    )));
    f.previous_turn = Some(Box::new(PreviousTurn {
        effort: "max".into(),
        failed: true,
    }));
    let task = route_input("try it again", "task", f);
    for pack in ["route.v26", "effort.v4"] {
        let v = state(pack, &task);
        assert_eq!(
            v["objective"], "Rename `cn_profiles` across the crate",
            "{pack}"
        );
        assert_eq!(
            v["previous_turn"],
            serde_json::json!({"effort": "max", "failed": true}),
            "{pack}"
        );
    }
    let mut thread = route_input("go on", "discord_thread", facts());
    thread.thread_now = Some(Box::new(ThreadNow {
        title: "pr round".into(),
        goal: "Land the fix for the join queue.\nThen the docs.".into(),
        turns: Vec::new(),
    }));
    for pack in ["route.v26", "effort.v4"] {
        assert_eq!(
            state(pack, &thread)["objective"],
            "Land the fix for the join queue.",
            "{pack}"
        );
    }
}

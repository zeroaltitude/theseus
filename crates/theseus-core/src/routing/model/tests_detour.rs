//! A quick reply's one-turn detour (issue 131, part 3; the owner, 2026-12-16 22:27: trivial messages such as "hi"
//! went to Haiku, and he wants Cerebras to take them): a sure pick of another model on a quick turn goes at once,
//! past the cache hold, and keeps whatever hold the session carried; an answer naming no model, a pick of the
//! session's own model and a pick the floor refuses are no detour. And the plan's tokens a minute, weighed soft.

use super::super::tests;
use super::super::{short_cost, Ask, Hold, HoldNext, Pick, Profile, Profiles, Reason, Verdict};
use super::{detour, fits_minute, one_turn, ONE_TURN, PARENT, PER_MINUTE, TOO_BIG};
use crate::catalog::cerebras::GPT_OSS;
use crate::config::RoutingConfig;

fn profile(provider: &str, model: &str) -> Profile {
    let c = crate::catalog::Catalog::builtin();
    let e = c.get(model).expect("in the catalog");
    Profile {
        provider: provider.into(),
        model: model.into(),
        unusable: None,
        short_cost: Some(short_cost(e)),
        vision: e.vision,
    }
}

fn profiles() -> Profiles {
    [
        ("sonnet", profile("anthropic", "claude-sonnet-5-5")),
        ("haiku", profile("anthropic", "claude-haiku-5-5")),
        ("gpt_oss", profile("cerebras", GPT_OSS)),
    ]
    .into_iter()
    .map(|(n, p)| (n.to_string(), p))
    .collect()
}

fn answered(choice: &str, sure: bool) -> Verdict {
    Verdict {
        mode: choice.into(),
        confidence: 0.69,
        model: Some(Box::new(Pick {
            choice: choice.into(),
            confidence: if sure { 0.69 } else { 0.17 },
            sure,
            no_match: Some(PARENT.into()),
        })),
        ..tests::verdict("", 0.69)
    }
}

/// A long Discord DM on Sonnet: its own context far past `cold_switch_tokens`, the line past which a switch waits
/// one agreeing turn.
fn long_dm(v: &Verdict) -> Ask<'_> {
    tests::ask(v, "sonnet", 180_000)
}

/// "hi" on a long DM, Jev sure of gpt_oss: the usual rule holds the move for an agreeing turn that a greeting never
/// gets; the detour sends it at once, `verdict`, and keeps the session's own hold untouched.
#[test]
fn a_sure_pick_on_a_quick_turn_goes_at_once_past_the_cache_hold() {
    let (cfg, ps, v) = (
        RoutingConfig::default(),
        profiles(),
        answered("gpt_oss", true),
    );
    let usual = super::decide(&cfg, &ps, &long_dm(&v));
    assert_eq!(
        (usual.profile.as_str(), usual.switch, usual.reason),
        ("sonnet", false, Reason::CacheHold),
        "the cache hold is what kept a greeting off gpt_oss"
    );
    let d = detour(&cfg, &ps, &long_dm(&v)).expect("a detour");
    assert_eq!(
        (d.profile.as_str(), d.switch, d.reason, d.hold),
        ("gpt_oss", true, Reason::Verdict, HoldNext::Keep)
    );
    // A hold the session carried for another model is kept, not taken by the detour.
    let h = Hold {
        mode: "haiku".into(),
        profile: "haiku".into(),
        turn: "trn_before".into(),
    };
    let held = Ask {
        hold: Some(&h),
        ..long_dm(&v)
    };
    assert_eq!(
        detour(&cfg, &ps, &held).map(|d| d.hold),
        Some(HoldNext::Keep)
    );
}

/// At `cold_switch_tokens = 0` every switch holds; a detour still goes now.
#[test]
fn a_detour_goes_now_even_where_every_switch_holds() {
    let mut cfg = RoutingConfig::default();
    cfg.cold_switch_tokens = 0;
    let (ps, v) = (profiles(), answered("gpt_oss", true));
    let d = detour(&cfg, &ps, &long_dm(&v)).expect("a detour");
    assert_eq!((d.profile.as_str(), d.switch), ("gpt_oss", true));
}

/// No detour where the answer names no model (`parent`, or gpt_oss under its bar, which runs `parent`), where the
/// pick is the session's own model, or where the floor refuses it (the window, the plan's minute, no profile): the
/// usual path decides those.
#[test]
fn no_model_named_its_own_model_or_a_refused_pick_is_no_detour() {
    let (cfg, ps) = (RoutingConfig::default(), profiles());
    for v in [answered(PARENT, true), answered("gpt_oss", false)] {
        assert_eq!(detour(&cfg, &ps, &long_dm(&v)), None, "{:?}", v.model);
    }
    let v = answered("sonnet", true);
    assert_eq!(detour(&cfg, &ps, &long_dm(&v)), None);
    let v = answered("gpt_oss", true);
    for why in [TOO_BIG, PER_MINUTE] {
        let mut refused = profiles();
        refused.get_mut("gpt_oss").unwrap().unusable = Some(why);
        assert_eq!(detour(&cfg, &refused, &long_dm(&v)), None, "{why}");
    }
    let mut none = profiles();
    none.remove("gpt_oss");
    assert_eq!(detour(&cfg, &none, &long_dm(&v)), None);
}

/// The plan's tokens a minute is a bucket that refills (the owner, 2026-12-16 22:30): the plain estimate and the
/// output fit it up to its last token, with no headroom; one token over does not fit; nothing weighed fits.
#[test]
fn the_plans_minute_is_weighed_soft_to_its_last_token() {
    // The free plan's 30,000 a minute, the owner's profile's 2,048 of output.
    assert!(fits_minute(30_000, Some(2_048), 27_952));
    assert!(!fits_minute(30_000, Some(2_048), 27_953));
    assert!(fits_minute(30_000, Some(2_048), 0));
    // The task of 2026-12-16 22:3x (17,564 tokens by Claude's figures) fits a fresh minute.
    assert!(fits_minute(30_000, Some(2_048), 17_564));
    // A window's hard fit at the same figures leaves the compiler's 4,096 of headroom and weighs the upper bound:
    // the minute does not.
    let c = crate::catalog::Catalog::builtin();
    let e = c.get(GPT_OSS).unwrap();
    assert!(!super::fits_within(
        e,
        Some(2_048),
        Some(30_000),
        27_952 + 4_096
    ));
}

/// Build 259: a sure pick of a `ONE_TURN` option (gpt_oss alone, to start) is a detour whatever the turn's shape;
/// an answer under its bar, and a sure pick of the other cheap options, are not.
#[test]
fn only_a_sure_pick_of_gpt_oss_is_one_turn_whatever_the_shape() {
    assert_eq!(ONE_TURN, ["gpt_oss"]);
    assert!(one_turn(&answered("gpt_oss", true)));
    assert!(!one_turn(&answered("gpt_oss", false)));
    for other in ["haiku", "deepseek_flash", "sonnet", PARENT] {
        assert!(!one_turn(&answered(other, true)), "{other}");
    }
    assert!(!one_turn(&tests::verdict("", 0.9)), "no model answer");
}

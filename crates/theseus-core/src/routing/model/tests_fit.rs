//! `gpt_oss`, Cerebras's gpt-oss-120b, as a pick (issue 131): the option and the cheap tier, the context fit's
//! arithmetic, the floor's fallback from a profile the turn marked too small for its request, from a picture and from
//! no profile at all, and the warm-cache guard holding a move to it back from a warm cache, its hits being priced as
//! input. The turn's own marking is `turn::route_step`'s (`tests_fit` there).

use super::super::tests;
use super::super::{decide, short_cost, Ask, Pick, Profile, Profiles, Reason, Verdict};
use super::{fits, room, Warm, CHEAP_TIER, OPTIONS, PARENT, TOO_BIG};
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

/// Sonnet, Haiku, and the quick-reply profile.
fn with_gpt_oss() -> Profiles {
    [
        ("sonnet", profile("anthropic", "claude-sonnet-5-5")),
        ("haiku", profile("anthropic", "claude-haiku-5-5")),
        ("gpt_oss", profile("cerebras", GPT_OSS)),
    ]
    .into_iter()
    .map(|(n, p)| (n.to_string(), p))
    .collect()
}

fn picked(choice: &str) -> Verdict {
    Verdict {
        mode: choice.into(),
        confidence: 0.95,
        model: Some(Box::new(Pick {
            choice: choice.into(),
            confidence: 0.95,
            sure: true,
            no_match: Some(PARENT.into()),
        })),
        ..tests::verdict("", 0.95)
    }
}

fn ask(v: &Verdict) -> Ask<'_> {
    tests::ask(v, "sonnet", 1_000)
}

#[test]
fn gpt_oss_is_an_option_of_the_cheap_tier_on_its_catalog_row() {
    assert_eq!(super::model_of("gpt_oss"), Some(GPT_OSS));
    assert!(CHEAP_TIER.contains(&"gpt_oss"));
    assert_eq!(OPTIONS.iter().filter(|(o, _)| *o == "gpt_oss").count(), 1);
}

/// The room is the window less the output the profile's call reserves: 131,072 less 8,192 with the template's cap,
/// less the model's own 40,000 without one. A request fits at the room's very edge and not one token past it; 0 fits.
#[test]
fn a_request_fits_the_window_less_the_reserved_output() {
    let c = crate::catalog::Catalog::builtin();
    let e = c.get(GPT_OSS).unwrap();
    assert_eq!((room(e, Some(8_192)), room(e, None)), (122_880, 91_072));
    assert!(fits(e, Some(8_192), 122_880) && !fits(e, Some(8_192), 122_881));
    assert!(fits(e, None, 91_072) && !fits(e, None, 91_073));
    assert!(fits(e, None, 0));
    // Sonnet's window takes what gpt-oss's cannot.
    let sonnet = c.get("claude-sonnet-5-5").unwrap();
    assert!(fits(sonnet, None, 122_881));
}

/// A pick of a profile the turn marked too small for its request stays on the session's model, `fallback`; the
/// same pick on a profile with room runs there.
#[test]
fn a_pick_of_a_profile_too_small_for_the_request_falls_back() {
    let (cfg, v) = (RoutingConfig::default(), picked("gpt_oss"));
    let fits = decide(&cfg, &with_gpt_oss(), &ask(&v));
    assert_eq!(
        (fits.profile.as_str(), fits.switch, fits.reason),
        ("gpt_oss", true, Reason::Verdict)
    );
    let mut small = with_gpt_oss();
    small.get_mut("gpt_oss").unwrap().unusable = Some(TOO_BIG);
    let over = decide(&cfg, &small, &ask(&v));
    assert_eq!(
        (over.profile.as_str(), over.switch, over.reason),
        ("sonnet", false, Reason::Fallback)
    );
}

/// The model reads text only: a turn with a picture stays. With no profile for it (the shipped config), the pick
/// stays where it was, as every option with no profile does.
#[test]
fn a_picture_or_no_profile_stays_where_it_was() {
    let (cfg, v) = (RoutingConfig::default(), picked("gpt_oss"));
    let d = decide(
        &cfg,
        &with_gpt_oss(),
        &Ask {
            images: true,
            ..ask(&v)
        },
    );
    assert_eq!((d.profile.as_str(), d.reason), ("sonnet", Reason::Fallback));
    let mut none = with_gpt_oss();
    none.remove("gpt_oss");
    let d = decide(&cfg, &none, &ask(&v));
    assert_eq!(
        (d.profile.as_str(), d.switch, d.reason),
        ("sonnet", false, Reason::Fallback)
    );
}

/// A move to it from a session warm on Sonnet stays: its hits cost what input costs, so the next request costs more
/// there than reading Sonnet's cache. With nothing warm the move stands.
#[test]
fn the_warm_cache_guard_holds_a_move_to_it_back() {
    let c = crate::catalog::Catalog::builtin();
    let (cfg, ps, v) = (RoutingConfig::default(), with_gpt_oss(), picked("gpt_oss"));
    let moved = decide(&cfg, &ps, &ask(&v));
    assert!(moved.switch);
    let warm = Warm {
        model: "claude-sonnet-5-5",
        prefix_tokens: 64_000,
        period: theseus_judge::builders::PricePeriod::Peak,
        catalog: &c,
    };
    let g = super::warm_guard(moved.clone(), "gpt_oss", "sonnet", &ps, Some(&warm));
    assert_eq!(
        (g.profile.as_str(), g.reason, g.switch),
        ("sonnet", Reason::CacheHold, false)
    );
    assert_eq!(
        super::warm_guard(moved.clone(), "gpt_oss", "sonnet", &ps, None),
        moved
    );
}

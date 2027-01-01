//! route.v10's `model` path, purely (theseus-h66v4 row 3, design §1.4 steps 3, 4,
//! 6 and 7): the pick Jev names, the floor, the cache hold, and the rules that
//! are gone (the place cap, the class walk, the step down, and the detour: a
//! pick never trims the context, theseus-h66v4.1).

use super::*;

const COLD: u64 = 30_000;

fn catalog_profile(provider: &str, model: &str) -> Profile {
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

/// The five option models, each under the name the template gives it (the 5.6 models since issue 149).
fn five_options() -> Profiles {
    [
        ("haiku", "anthropic", "claude-haiku-5-5"),
        ("sonnet", "anthropic", "claude-sonnet-5-6"),
        ("opus", "anthropic", "claude-opus-5-6"),
        ("fable", "anthropic", "claude-fable-5-2"),
        ("dsflash", "deepseek", "deepseek-flash"),
    ]
    .into_iter()
    .map(|(n, p, m)| (n.to_string(), catalog_profile(p, m)))
    .collect()
}

/// route.v10's own declared default for its `model` question, read out of the
/// pack. Every pick this file builds carries it, as a live one does.
fn declared() -> String {
    theseus_judge::pack::by_name(crate::judge::inbound::ROUTE_PACK)
        .expect("the acting route pack is embedded")
        .question("model")
        .expect("route.v10 asks `model`")
        .no_match
        .clone()
        .expect("route.v10 declares a no_match")
}

fn pick(choice: &str, confidence: f64, sure: bool) -> Box<Pick> {
    carrying(choice, confidence, sure, Some(declared()))
}

fn carrying(choice: &str, confidence: f64, sure: bool, no_match: Option<String>) -> Box<Pick> {
    Box::new(Pick {
        choice: choice.into(),
        confidence,
        sure,
        no_match,
    })
}

/// route.v10's verdict: a sure `model` answer at 0.95.
fn open(model: &str) -> Verdict {
    Verdict {
        mode: model.into(),
        confidence: 0.95,
        model: Some(pick(model, 0.95, true)),
        ..super::tests::verdict("", 0.95)
    }
}

fn ask<'a>(v: &'a Verdict, base: &'a str, est: u64) -> Ask<'a> {
    super::tests::ask(v, base, est)
}

fn cfg() -> RoutingConfig {
    let mut c = RoutingConfig::default();
    c.cold_switch_tokens = COLD;
    c
}

fn d(v: &Verdict, base: &str, est: u64) -> Decision {
    decide(&cfg(), &five_options(), &ask(v, base, est))
}

#[test]
fn an_option_names_a_catalog_model_and_the_profile_that_runs_it() {
    for (option, model) in [
        ("haiku", "claude-haiku-5-5"),
        ("sonnet", "claude-sonnet-5-6"),
        ("opus", "claude-opus-5-6"),
        ("fable", "claude-fable-5-2"),
        ("deepseek_flash", "deepseek-flash"),
        ("astra", "gpt-6.3-astra"),
    ] {
        assert_eq!(model::model_of(option), Some(model), "{option}");
        assert!(crate::catalog::Catalog::builtin().get(model).is_some());
    }
    assert_eq!(
        model::model_of("kimi"),
        None,
        "a model nowhere best is a pin"
    );
    let ps = five_options();
    assert_eq!(model::profile_for("opus", &ps), Some("opus"));
    assert_eq!(model::profile_for("deepseek_flash", &ps), Some("dsflash"));
    assert_eq!(model::profile_for("kimi", &ps), None);
    // Two profiles run one model: the one named for the option wins, then the
    // first by name; an unusable one is passed over for a usable one.
    let mut two = five_options();
    two.insert(
        "haiku_high".into(),
        catalog_profile("anthropic", "claude-haiku-5-5"),
    );
    assert_eq!(model::profile_for("haiku", &two), Some("haiku"));
    two.get_mut("haiku").unwrap().unusable = Some("key");
    assert_eq!(model::profile_for("haiku", &two), Some("haiku_high"));
    two.remove("haiku");
    two.remove("haiku_high");
    assert_eq!(
        model::profile_for("haiku", &two),
        None,
        "no profile runs it"
    );
}

#[test]
fn a_sure_pick_runs_and_switches_a_small_session() {
    let v = open("opus");
    let got = d(&v, "sonnet", 12_000);
    assert_eq!(
        got,
        Decision {
            profile: "opus".into(),
            reason: Reason::Verdict,
            switch: true,
            hold: HoldNext::Clear,
        }
    );
}

#[test]
fn a_pick_at_the_base_stays_and_clears_a_hold() {
    let v = open("sonnet");
    let got = d(&v, "sonnet", 400_000);
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("sonnet", Reason::Verdict, false)
    );
    assert_eq!(got.hold, HoldNext::Clear);
}

/// A pick under the `model` question's bar stays on the turn's own profile and
/// says `unsure`.
///
/// **That is the pack's own instruction, not a divergence from it**
/// (theseus-ig13o): route.v10 declares `no_match = "parent"`, the answer
/// carries it, and `decide` runs it. See
/// `the_declared_default_is_what_the_live_path_runs`.
#[test]
fn a_pick_under_the_bar_stays_and_says_unsure() {
    let v = Verdict {
        model: Some(pick("opus", 0.45, false)),
        ..open("opus")
    };
    let got = d(&v, "sonnet", 1_000);
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("sonnet", Reason::Unsure, false)
    );
}

/// **The rule** (theseus-ig13o, and the owner's one word of 2026-11-07 16:46,
/// "Parent"): the `model` question's declared default is what the live path
/// runs under the bar, and route.v10 declares `parent` — the model the turn is
/// already on. Five facts in one test, because each alone is misleading:
///
/// 1. the pack declares `parent`, and the ask carries it onto the answer, so
///    the value is genuinely in hand on the live path;
/// 2. `Pick::ran` applies it: the declared default under the bar, Jev's own
///    option at or above it;
/// 3. `decide` runs it — an under-bar answer leaves the turn on its own
///    profile, `unsure`, from whatever base, which is what `parent` means;
/// 4. **the value is read, not merely agreed with**: a planted default naming
///    a real model routes the under-bar answer *there*. Without this the test
///    would pass just as well against a `decide` that ignored the pack and
///    stayed by coincidence, which is what it did until this row;
/// 5. `parent` names no catalog model and resolves to no profile, so staying
///    is the only thing it can mean — it can never fall through to a lookup.
///
/// Until 2026-11-07 the pack declared `sonnet` and this path stood on the
/// turn's own profile, so the reviewable table and the act were two rules.
/// Honouring `sonnet` was built and measured and moved twelve tests, two of
/// them named rules the other way
/// (`tests_task_brief::a_verdict_under_its_bar_leaves_the_parents_model`,
/// `tests_data_open::a_judged_clean_session_runs_on_the_restricted_model`).
/// The owner closed it from the pack's side instead, so those twelve stand.
#[test]
fn the_declared_default_is_what_the_live_path_runs() {
    // 1. Declared, and carried onto the answer by the ask.
    assert_eq!(declared(), model::PARENT);
    let carried = theseus_judge::pack::by_name(crate::judge::inbound::ROUTE_PACK)
        .expect("the acting route pack")
        .ask(&theseus_judge::pack::Dynamic::default())
        .iter()
        .find(|a| a.def == "model")
        .and_then(|a| a.no_match.clone());
    assert_eq!(carried.as_deref(), Some(model::PARENT));
    // 2. `ran` applies it.
    let under = carrying("opus", 0.45, false, carried);
    assert_eq!(under.ran(), Some(model::PARENT));
    assert_eq!(pick("opus", 0.95, true).ran(), Some("opus"));
    // 3. `decide` runs it: the parent's model, from any base.
    for base in ["haiku", "fable", "sonnet"] {
        let v = Verdict {
            model: Some(pick("opus", 0.45, false)),
            ..open("opus")
        };
        let got = d(&v, base, 1_000);
        assert_eq!(
            (got.profile.as_str(), got.reason, got.switch),
            (base, Reason::Unsure, false),
            "the declared `parent`, from {base}"
        );
        assert_eq!(got.hold, HoldNext::Clear);
    }
    // 4. Read, not agreed with: a planted default that names a model routes
    //    there, and one the daemon cannot run is a `fallback`, not a stay.
    for (planted, want) in [
        (Some("sonnet"), ("sonnet", Reason::Unsure, true)),
        (Some("fable"), ("fable", Reason::Unsure, true)),
        (Some("kimi"), ("haiku", Reason::Fallback, false)),
        (None, ("haiku", Reason::Unsure, false)),
    ] {
        let v = Verdict {
            model: Some(carrying("opus", 0.45, false, planted.map(str::to_string))),
            ..open("opus")
        };
        let got = d(&v, "haiku", 1_000);
        assert_eq!(
            (got.profile.as_str(), got.reason, got.switch),
            want,
            "a declared {planted:?} is what runs"
        );
    }
    // 5. `parent` is no model and no profile: staying is all it can mean.
    assert_eq!(model::model_of(model::PARENT), None);
    assert_eq!(model::profile_for(model::PARENT, &five_options()), None);
}

/// Jev may name `parent` itself, above the bar: the same act, said as a
/// verdict rather than as an unsure answer. No profile is looked up, so a base
/// no profile runs is not turned into a `fallback`.
#[test]
fn a_sure_parent_answer_stays_on_the_turns_own_model() {
    let v = open(model::PARENT);
    let got = d(&v, "opus", 400_000);
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("opus", Reason::Verdict, false)
    );
    assert_eq!(got.hold, HoldNext::Clear);
}

#[test]
fn a_pick_that_cannot_run_says_fallback() {
    let v = open("opus");
    // No key: the profile is unusable for it.
    let mut ps = five_options();
    ps.get_mut("opus").unwrap().unusable = Some("key");
    let got = decide(&cfg(), &ps, &ask(&v, "sonnet", 1_000));
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("sonnet", Reason::Fallback, false)
    );
    // No profile for the model.
    let mut ps = five_options();
    ps.remove("opus");
    let got = decide(&cfg(), &ps, &ask(&v, "sonnet", 1_000));
    assert_eq!(
        (got.profile.as_str(), got.reason),
        ("sonnet", Reason::Fallback)
    );
    // A model that cannot read the turn's images.
    let mut ps = five_options();
    ps.get_mut("opus").unwrap().vision = false;
    let a = Ask {
        images: true,
        ..ask(&v, "sonnet", 1_000)
    };
    let got = decide(&cfg(), &ps, &a);
    assert_eq!(
        (got.profile.as_str(), got.reason),
        ("sonnet", Reason::Fallback)
    );
    // A pick no option names (a pack newer than the table).
    let v = open("kimi");
    let got = d(&v, "sonnet", 1_000);
    assert_eq!(
        (got.profile.as_str(), got.reason),
        ("sonnet", Reason::Fallback)
    );
}

#[test]
fn the_cache_hold_defers_a_full_switch_one_turn_and_never_longer() {
    let v = open("opus");
    // Over the cold line: held one turn.
    let first = d(&v, "sonnet", COLD);
    assert_eq!(
        (first.profile.as_str(), first.reason, first.switch),
        ("sonnet", Reason::CacheHold, false)
    );
    let HoldNext::Set(h) = &first.hold else {
        panic!("a hold is set: {first:?}");
    };
    assert_eq!(
        (h.mode.as_str(), h.profile.as_str(), h.turn.as_str()),
        ("opus", "opus", "turn_1")
    );
    // The next agreeing pick switches, at any size.
    let a = Ask {
        hold: Some(h),
        ..ask(&v, "sonnet", 900_000)
    };
    let second = decide(&cfg(), &five_options(), &a);
    assert_eq!(
        (
            second.profile.as_str(),
            second.reason,
            second.switch,
            second.hold
        ),
        ("opus", Reason::Verdict, true, HoldNext::Clear)
    );
    // Under the cold line: no hold at all.
    let small = d(&v, "sonnet", COLD - 1);
    assert_eq!((small.reason, small.switch), (Reason::Verdict, true));
    // A hold for another model does not agree.
    let other = Hold {
        profile: "fable".into(),
        ..h.clone()
    };
    let a = Ask {
        hold: Some(&other),
        ..ask(&v, "sonnet", 900_000)
    };
    assert_eq!(
        decide(&cfg(), &five_options(), &a).reason,
        Reason::CacheHold
    );
}

#[test]
fn nothing_of_the_old_walk_is_left() {
    // No step down: a session Jev moved up goes down only because Jev says so,
    // at once, with no row of agreeing verdicts.
    let v = open("sonnet");
    let got = decide(&cfg(), &five_options(), &ask(&v, "opus", 1_000));
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("sonnet", Reason::Verdict, true)
    );
    // The answer names a model: the dearest on offer, from the cheapest.
    let v = open("fable");
    let got = decide(&cfg(), &five_options(), &ask(&v, "haiku", 1_000));
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("fable", Reason::Verdict, true)
    );
}

#[test]
fn a_verdict_without_a_model_answer_stays_on_the_base() {
    let v = super::tests::verdict("sophisticated", 0.95);
    assert!(v.model.is_none());
    let got = decide(
        &cfg(),
        &five_options(),
        &super::tests::ask(&v, "sonnet", 1_000),
    );
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("sonnet", Reason::NoVerdict, false)
    );
}

fn fixture() -> theseus_judge::Pack {
    theseus_judge::Pack::parse(include_str!("../../fixtures/packs/route.open.toml")).unwrap()
}

/// Every option a pack's `model` question offers is one the daemon can run, and
/// the table names no model the pack does not offer: the two lists are one. The
/// fixture carries the five models only, so the check bites here on the models
/// themselves; **route.v10 is the five and then [`model::PARENT`]**, which
/// names no model and is asserted separately, and the embedded sweep below
/// bites on it and on any pack that later asks `model`.
#[test]
fn the_models_options_and_the_daemons_table_are_one_list() {
    let offered = |p: &theseus_judge::Pack| -> Vec<String> {
        p.questions
            .iter()
            .find(|q| q.id == "model")
            .unwrap()
            .options
            .iter()
            .map(|o| o.id.clone())
            .collect()
    };
    let named: Vec<String> = model::OPTIONS.iter().map(|(o, _)| o.to_string()).collect();
    let pack = fixture();
    assert_eq!(model::unknown_options(&pack), Vec::<String>::new());
    assert_eq!(offered(&pack), named, "same options, same order");
    // The acting pack: rows of the table in its order (route.v14 offers no Flash, which stays the
    // operator's pin), then the one option that is not a model; `model::offered` is those rows, the
    // candidates the switch's price weighs.
    let acting = theseus_judge::pack::by_name("route.v26").expect("route.v26");
    assert_eq!(model::unknown_options(&acting), Vec::<String>::new());
    let mut want: Vec<String> = model::offered(&acting)
        .iter()
        .map(|(o, _)| o.to_string())
        .collect();
    assert_eq!(
        want,
        ["haiku", "sonnet", "opus", "fable", "gpt_oss", "astra"]
    );
    assert!(want.iter().all(|o| named.contains(o)));
    want.push(model::PARENT.to_string());
    assert_eq!(offered(&acting), want, "rows of the table, then `parent`");
}

#[test]
fn a_foreign_option_is_found() {
    let text = include_str!("../../fixtures/packs/route.open.toml")
        .replace("{ id = \"fable\"", "{ id = \"kimi\"");
    let pack = theseus_judge::Pack::parse(&text).unwrap();
    assert_eq!(model::unknown_options(&pack), ["kimi"]);
}

/// Any embedded pack that asks `model` (route.v10 once it is embedded) names only
/// options the table can run: a pack that gained a `model` question with foreign
/// options would flip the whole regime and fall back on every turn.
#[test]
fn every_embedded_pack_that_asks_model_names_only_what_the_table_runs() {
    let packs = theseus_judge::pack::embedded().as_ref().unwrap();
    for p in packs {
        assert_eq!(
            model::unknown_options(p),
            Vec::<String>::new(),
            "{} offers a model the daemon cannot run",
            p.name()
        );
    }
}

// A task's checkpoint and brief ask the same rule as a turn does (`decide`).

/// A task's checkpoint takes Jev's `model` pick, up or down, with no base to
/// return to and no place cap to refuse it.
#[test]
fn a_checkpoint_takes_jevs_pick_up_or_down_and_no_cap_refuses_it() {
    let ps = five_options();
    for (pick, from, to) in [("opus", "sonnet", "opus"), ("haiku", "opus", "haiku")] {
        let v = open(pick);
        let got = decide(
            &cfg(),
            &ps,
            &Ask {
                verdict: &v,
                base: from,
                context_tokens: 1_000,
                hold: None,
                images: false,
            },
        );
        assert_eq!(
            (got.profile.as_str(), got.reason, got.switch),
            (to, Reason::Verdict, true),
            "{from} -> {pick}"
        );
    }
}

/// A checkpoint's cache hold is the rule's: a move at or above the cold-switch
/// estimate waits one agreeing checkpoint, and the agreeing one moves.
#[test]
fn a_checkpoint_move_over_the_cold_size_waits_for_one_agreeing_verdict() {
    let ps = five_options();
    let v = open("opus");
    let ask = |hold| Ask {
        verdict: &v,
        base: "sonnet",
        context_tokens: COLD + 1,
        hold,
        images: false,
    };
    let first = decide(&cfg(), &ps, &ask(None));
    assert_eq!(
        (first.profile.as_str(), first.reason),
        ("sonnet", Reason::CacheHold)
    );
    let HoldNext::Set(held) = first.hold else {
        panic!("the first sets a hold");
    };
    let second = decide(&cfg(), &ps, &ask(Some(&held)));
    assert_eq!(
        (second.profile.as_str(), second.reason, second.switch),
        ("opus", Reason::Verdict, true)
    );
}

/// A task's brief takes Jev's pick as the task's starting model, whatever the
/// parent runs on: the step asks with nothing to keep warm (`context_tokens: 0`)
/// and nothing held.
#[test]
fn a_brief_starts_a_task_on_jevs_pick() {
    let v = open("haiku");
    let got = d(&v, "opus", 0);
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("haiku", Reason::Verdict, true)
    );
}

/// The acting route pack's `fable` description names the model the router's `fable` option runs and its
/// prices as the catalog holds them, so the judge is never told one model's name and prices for an
/// option that runs another (issue 5 of 1.0.7: `route.v10` said Fable 5.1 while the option ran 5.2).
#[test]
fn the_packs_fable_description_names_the_model_the_option_runs_at_its_catalog_prices() {
    let pack = theseus_judge::pack::by_name(crate::judge::inbound::ROUTE_PACK).expect("embedded");
    let means = pack
        .question("model")
        .expect("`model`")
        .options
        .iter()
        .find(|o| o.id == "fable")
        .and_then(|o| o.means.clone())
        .expect("a fable option with a description");
    let model = model::model_of("fable").expect("the fable option names a model");
    let e = crate::catalog::Catalog::builtin()
        .get(model)
        .expect("in the catalog")
        .clone();
    let version = model
        .strip_prefix("claude-fable-")
        .expect("a Fable id")
        .replace('-', ".");
    let want = format!(
        "Fable {version} (Anthropic, US): ${} in, ${} out, ${:.2} a cache read per million",
        e.input_per_mtok, e.output_per_mtok, e.cache_read_per_mtok
    );
    assert!(means.starts_with(&want), "{means}\n   wants {want}");
}

// ---- the warm-cache guard (route.v13; the routing review's P3)

fn warm_on<'a>(model: &'a str, prefix: u64, c: &'a crate::catalog::Catalog) -> model::Warm<'a> {
    model::Warm {
        model,
        prefix_tokens: prefix,
        period: theseus_judge::builders::PricePeriod::Peak,
        catalog: c,
    }
}

/// A move to Haiku from a warm 150K Sonnet session is a false economy: Haiku's input past 100K ($0.50)
/// is five times Sonnet's cache read ($0.10), so the turn stays, `cache_hold` with nothing held. Under
/// 100K Haiku's $0.10 costs what the cache read does, and the move stands; with nothing warm there is
/// no cache to keep, and it stands too.
#[test]
fn a_move_to_the_cheap_tier_on_a_warm_long_session_stays() {
    let c = crate::catalog::Catalog::builtin();
    let ps = five_options();
    let v = open("haiku");
    // Under cold_switch_tokens the move is at once: the guard reads that decision.
    let moved = d(&v, "sonnet", 10);
    assert!(moved.switch && moved.profile == "haiku");
    let warm = warm_on("claude-sonnet-5-6", 150_000, &c);
    let g = model::warm_guard(moved.clone(), "haiku", "sonnet", &ps, Some(&warm));
    assert_eq!(
        (g.profile.as_str(), g.reason, g.switch, &g.hold),
        ("sonnet", Reason::CacheHold, false, &HoldNext::Clear)
    );
    let short = warm_on("claude-sonnet-5-6", 80_000, &c);
    assert_eq!(
        model::warm_guard(moved.clone(), "haiku", "sonnet", &ps, Some(&short)),
        moved,
        "no dearer than staying"
    );
    assert_eq!(
        model::warm_guard(moved.clone(), "haiku", "sonnet", &ps, None),
        moved,
        "nothing warm"
    );
}

/// A move the cache hold set aside for an agreeing turn is the same move: the guard clears it, so the
/// next agreeing pick does not take it either while staying stays cheaper.
#[test]
fn a_held_move_to_the_cheap_tier_is_cleared() {
    let c = crate::catalog::Catalog::builtin();
    let ps = five_options();
    let v = open("haiku");
    let held = d(&v, "sonnet", 150_000);
    assert_eq!(held.reason, Reason::CacheHold);
    assert!(matches!(held.hold, HoldNext::Set(_)));
    let warm = warm_on("claude-sonnet-5-6", 150_000, &c);
    let g = model::warm_guard(held, "haiku", "sonnet", &ps, Some(&warm));
    assert_eq!(
        (g.profile.as_str(), g.reason, g.switch, &g.hold),
        ("sonnet", Reason::CacheHold, false, &HoldNext::Clear)
    );
}

/// What the guard leaves alone: a move up (quality decides first; the cache hold already waits), a
/// move down that is no cheap-tier option (Opus back to Sonnet), a pick of the warm model itself, and a
/// decision that neither moves nor holds.
#[test]
fn the_guard_holds_only_the_cheap_tiers_false_economy() {
    let c = crate::catalog::Catalog::builtin();
    let ps = five_options();
    let warm = warm_on("claude-sonnet-5-6", 150_000, &c);
    let up = d(&open("opus"), "sonnet", 10);
    assert!(up.switch);
    assert_eq!(
        model::warm_guard(up.clone(), "opus", "sonnet", &ps, Some(&warm)),
        up
    );
    let warm_opus = warm_on("claude-opus-5-6", 150_000, &c);
    let down = d(&open("sonnet"), "opus", 10);
    assert!(down.switch);
    assert_eq!(
        model::warm_guard(down.clone(), "sonnet", "opus", &ps, Some(&warm_opus)),
        down,
        "Sonnet is no cheap-tier option"
    );
    let stay = d(&open("sonnet"), "sonnet", 150_000);
    assert!(!stay.switch);
    assert_eq!(
        model::warm_guard(stay.clone(), "sonnet", "sonnet", &ps, Some(&warm)),
        stay
    );
    // Warm on Haiku already: a Haiku pick keeps nothing from it.
    let on_haiku = warm_on("claude-haiku-5-5", 150_000, &c);
    let moved = d(&open("haiku"), "sonnet", 10);
    assert_eq!(
        model::warm_guard(moved.clone(), "haiku", "sonnet", &ps, Some(&on_haiku)),
        moved
    );
    assert_eq!(model::CHEAP_TIER, ["haiku", "deepseek_flash", "gpt_oss"]);
}

/// `offered` is the rows of the table a pack's `model` question names, in the table's order: route.v13's
/// four Claude options, and every row for a pack that asks no `model`.
#[test]
fn a_packs_offered_options_are_rows_of_the_table() {
    let acting = theseus_judge::pack::by_name(crate::judge::inbound::ROUTE_PACK).unwrap();
    assert_eq!(
        model::offered(&acting),
        [
            ("haiku", "claude-haiku-5-5"),
            ("sonnet", "claude-sonnet-5-6"),
            ("opus", "claude-opus-5-6"),
            ("fable", "claude-fable-5-2"),
            ("gpt_oss", "gpt-oss-120b"),
            ("astra", "gpt-6.3-astra"),
        ]
    );
    let work = theseus_judge::pack::by_name("work.v1").unwrap();
    assert_eq!(model::offered(&work), model::OPTIONS.to_vec());
}

// ---- route.v14: an unsure answer leans up to the mode model, and the warm return

/// A verdict whose `model` answer names no model: `parent`, Jev's own (`sure`) or the bar's.
fn unsure(sure: bool) -> Verdict {
    Verdict {
        model: Some(pick(model::PARENT, if sure { 0.92 } else { 0.31 }, sure)),
        ..open("sonnet")
    }
}

/// `unsure_up` after `decide`, with `own` as the session's own base and `warm` the models whose cache lives.
fn up(v: &Verdict, base: &str, est: u64, own: &str, warm: &[&str]) -> Decision {
    let a = ask(v, base, est);
    let d = decide(&cfg(), &five_options(), &a);
    model::unsure_up(&cfg(), d, &a, own, &five_options(), &|m| warm.contains(&m))
}

/// The C2 trace's case (the offline replay of 2026-12-02): a session routing moved to Haiku, its own base
/// Sonnet, gets an answer that names no model. Under route.v13 it stayed on Haiku; now it runs as a pick of
/// Sonnet, the mode model, and the row says `unsure`. Jev's own `parent` and the bar's are the same answer.
#[test]
fn an_unsure_answer_takes_a_session_routing_moved_below_sonnet_up_to_it() {
    for sure in [false, true] {
        let got = up(&unsure(sure), "haiku", 1_000, "sonnet", &[]);
        assert_eq!(
            (got.profile.as_str(), got.reason, got.switch, &got.hold),
            ("sonnet", Reason::Unsure, true, &HoldNext::Clear),
            "sure {sure}"
        );
    }
    // A pick of Haiku is an answer that names a model: the session stays where Jev put it.
    let v = open("haiku");
    let got = up(&v, "haiku", 1_000, "sonnet", &[]);
    assert_eq!((got.profile.as_str(), got.switch), ("haiku", false));
    // So is no answer at all (Jev down, a pin): no verdict is not an unsure one.
    let v = super::tests::verdict("", 0.9);
    let got = up(&v, "haiku", 1_000, "sonnet", &[]);
    assert_eq!(
        (got.profile.as_str(), got.reason),
        ("haiku", Reason::NoVerdict)
    );
}

/// Sonnet stays where it is, and Opus and Fable are never moved down by an unsure answer, whatever the
/// session's own base: uncertainty biases up.
#[test]
fn an_unsure_answer_never_moves_a_session_down() {
    for base in ["sonnet", "opus", "fable"] {
        for sure in [false, true] {
            let got = up(&unsure(sure), base, 1_000, "sonnet", &["claude-sonnet-5-6"]);
            assert_eq!(
                (got.profile.as_str(), got.switch, &got.hold),
                (base, false, &HoldNext::Clear),
                "{base}, sure {sure}"
            );
        }
    }
}

/// The edge the owner's rule leaves open: a session whose own base is itself below Sonnet (a place set on Haiku,
/// a task whose brief picked Haiku) keeps route.v13's rule. The gravitation undoes routing's move; it does not
/// overrule the operator's configuration on every answer Jev is unsure of.
#[test]
fn a_session_whose_own_base_is_below_sonnet_stays_on_an_unsure_answer() {
    let got = up(&unsure(false), "haiku", 1_000, "haiku", &[]);
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("haiku", Reason::Unsure, false)
    );
    // Below by price, not by a list: Flash is below Sonnet too.
    let got = up(&unsure(false), "dsflash", 1_000, "sonnet", &[]);
    assert_eq!((got.profile.as_str(), got.switch), ("sonnet", true));
    let got = up(&unsure(false), "dsflash", 1_000, "haiku", &[]);
    assert_eq!((got.profile.as_str(), got.switch), ("dsflash", false));
}

/// It is a pick of Sonnet, decided as one: over the cold line with Sonnet's cache cold it waits one agreeing
/// turn (`cache_hold`, a hold for Sonnet), and the next unsure answer agrees; with Sonnet's cache warm it goes at
/// once (the warm return). A Sonnet the floor refuses leaves the stay as it was.
#[test]
fn an_unsure_move_up_keeps_the_cache_hold_unless_sonnets_cache_lives() {
    let held = up(&unsure(false), "haiku", COLD, "sonnet", &[]);
    assert_eq!(
        (held.profile.as_str(), held.reason, held.switch),
        ("haiku", Reason::CacheHold, false)
    );
    let HoldNext::Set(h) = &held.hold else {
        panic!("a hold: {held:?}");
    };
    assert_eq!((h.mode.as_str(), h.profile.as_str()), ("sonnet", "sonnet"));
    let v = unsure(false);
    let a = Ask {
        hold: Some(h),
        ..ask(&v, "haiku", 900_000)
    };
    let d = decide(&cfg(), &five_options(), &a);
    let next = model::unsure_up(&cfg(), d, &a, "sonnet", &five_options(), &|_| false);
    assert_eq!(
        (next.profile.as_str(), next.reason, next.switch),
        ("sonnet", Reason::Unsure, true),
        "the second unsure answer agrees"
    );
    let warm = up(
        &unsure(false),
        "haiku",
        COLD,
        "sonnet",
        &["claude-sonnet-5-6"],
    );
    assert_eq!(
        (warm.profile.as_str(), warm.reason, warm.switch, &warm.hold),
        ("sonnet", Reason::Unsure, true, &HoldNext::Clear)
    );
    let mut ps = five_options();
    ps.get_mut("sonnet").unwrap().unusable = Some("key");
    let a = ask(&v, "haiku", 1_000);
    let d = decide(&cfg(), &ps, &a);
    let got = model::unsure_up(&cfg(), d, &a, "sonnet", &ps, &|_| true);
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("haiku", Reason::Unsure, false)
    );
}

/// The warm return, for Jev's own picks: a held move to Sonnet, or to the session's own base, goes at once while
/// that model's cache lives; a cold one waits, and a held move anywhere else is never its business.
#[test]
fn a_held_pick_of_sonnet_or_the_base_goes_at_once_while_its_cache_lives() {
    let held = d(&open("sonnet"), "haiku", COLD);
    assert_eq!(held.reason, Reason::CacheHold);
    let back = |d: Decision, own: &str, warm: &[&str]| {
        model::warm_return(d, own, &five_options(), &|m| warm.contains(&m))
    };
    let got = back(held.clone(), "sonnet", &["claude-sonnet-5-6"]);
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch, &got.hold),
        ("sonnet", Reason::Verdict, true, &HoldNext::Clear)
    );
    let got = back(held, "sonnet", &["claude-haiku-5-5"]);
    assert_eq!((got.reason, got.switch), (Reason::CacheHold, false));
    // The session's own base, warm: Opus here, the place's own profile.
    let to_opus = d(&open("opus"), "haiku", COLD);
    let got = back(to_opus.clone(), "opus", &["claude-opus-5-6"]);
    assert_eq!((got.profile.as_str(), got.switch), ("opus", true));
    // Opus is neither the mode model nor this session's base: the hold stands, warm or not.
    let got = back(to_opus, "sonnet", &["claude-opus-5-6"]);
    assert_eq!((got.reason, got.switch), (Reason::CacheHold, false));
    // A switch and a stay are left alone.
    let small = d(&open("sonnet"), "haiku", 1_000);
    assert_eq!(back(small.clone(), "sonnet", &[]), small);
}

/// The pack's `parent` block and this path are one rule: the block names the mode model the rule moves to.
#[test]
fn the_acting_packs_parent_block_names_the_mode_model() {
    let p = theseus_judge::pack::by_name(crate::judge::inbound::ROUTE_PACK).unwrap();
    let q = p.question("model").unwrap();
    let parent = q.options.iter().find(|o| o.id == model::PARENT).unwrap();
    let means = parent.means.as_deref().unwrap();
    assert_eq!(model::MODE, "sonnet");
    assert!(
        means.contains("a session routing moved below Sonnet goes up to Sonnet"),
        "{means}"
    );
    assert!(model::model_of(model::MODE).is_some());
}

/// `returns_warm`: a switch, now, to the mode model or to the session's own base while that model's cache lives;
/// the turn does not weigh such a move in the warm-cache guard (the first review's B3).
#[test]
fn a_switch_back_to_a_warm_base_or_the_mode_model_is_a_warm_return() {
    let ps = five_options();
    let to = |p: &str| Decision {
        profile: p.into(),
        reason: Reason::Verdict,
        switch: true,
        hold: HoldNext::Clear,
    };
    let lives = |m: &str| m == "claude-haiku-5-5" || m == "claude-sonnet-5-6";
    assert!(model::returns_warm(&to("haiku"), "haiku", &ps, &lives));
    assert!(model::returns_warm(&to("sonnet"), "opus", &ps, &lives));
    assert!(
        !model::returns_warm(&to("haiku"), "sonnet", &ps, &lives),
        "neither"
    );
    assert!(
        !model::returns_warm(&to("opus"), "opus", &ps, &lives),
        "cold"
    );
    let held = Decision {
        switch: false,
        ..to("haiku")
    };
    assert!(!model::returns_warm(&held, "haiku", &ps, &lives), "no move");
}

// ---- issue 106: a cold cache routes fresh

/// The 2026-12-05 to 2026-12-11 case: a session one hard turn moved to Opus, its own base Sonnet, gets an answer
/// that names no model after its cache has gone cold. Warm, it stays on Opus (route.v14: Opus is never moved down by
/// an unsure answer); cold, it goes to its own base, as a new conversation in its place would start. Jev's own
/// `parent` and the bar's are the same answer, and the reason the rule would name is kept.
#[test]
fn a_cold_cache_sends_an_answer_of_no_model_to_the_sessions_own_base() {
    for sure in [false, true] {
        let v = unsure(sure);
        let a = ask(&v, "opus", 100_000);
        let warm = up(&v, "opus", 100_000, "sonnet", &[]);
        assert_eq!((warm.profile.as_str(), warm.switch), ("opus", false));
        let got = model::fresh(&cfg(), &five_options(), &a, "sonnet");
        let why = if sure {
            Reason::Verdict
        } else {
            Reason::Unsure
        };
        assert_eq!(
            (got.profile.as_str(), got.reason, got.switch, &got.hold),
            ("sonnet", why, true, &HoldNext::Clear),
            "sure {sure}"
        );
    }
    // A session whose own base is Opus (a place set on it) is where a new conversation starts: it stays.
    let v = unsure(false);
    let got = model::fresh(&cfg(), &five_options(), &ask(&v, "opus", 100_000), "opus");
    assert_eq!((got.profile.as_str(), got.switch), ("opus", false));
    // So does a session whose own base is Haiku and that routing never moved: the operator's choice.
    let got = model::fresh(&cfg(), &five_options(), &ask(&v, "haiku", 100_000), "haiku");
    assert_eq!((got.profile.as_str(), got.switch), ("haiku", false));
}

/// A cold cache has nothing for the cache hold to protect: a confident pick over the cold line switches now, and
/// a hold an earlier turn left (here for Haiku) is dropped rather than agreed with or waited on.
#[test]
fn a_cold_cache_waits_for_no_agreeing_turn() {
    let v = open("sonnet");
    let held = d(&v, "opus", COLD * 3);
    assert_eq!(
        (held.profile.as_str(), held.reason),
        ("opus", Reason::CacheHold)
    );
    let old = Hold {
        mode: "haiku".into(),
        profile: "haiku".into(),
        turn: "turn_old".into(),
    };
    let a = Ask {
        hold: Some(&old),
        ..ask(&v, "opus", COLD * 3)
    };
    let got = model::fresh(&cfg(), &five_options(), &a, "sonnet");
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch, &got.hold),
        ("sonnet", Reason::Verdict, true, &HoldNext::Clear)
    );
}

/// The floor holds on a cold cache: an own base that cannot run the turn (its key not ready) leaves the session
/// where it is, as any refused pick does; no answer at all stays as it would.
#[test]
fn a_cold_cache_keeps_the_floor_and_reads_no_answer_as_none() {
    let mut ps = five_options();
    ps.get_mut("sonnet").unwrap().unusable = Some("key");
    let v = unsure(false);
    let got = model::fresh(&cfg(), &ps, &ask(&v, "opus", 1_000), "sonnet");
    assert_eq!((got.profile.as_str(), got.switch), ("opus", false));
    let v = super::tests::verdict("", 0.9);
    let got = model::fresh(&cfg(), &five_options(), &ask(&v, "opus", 1_000), "sonnet");
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch),
        ("opus", Reason::NoVerdict, false)
    );
}

/// At `cold_switch_tokens = 0` every warm switch holds (nothing is under the line); a cold cache still holds none
/// (the first review's B2).
#[test]
fn a_cold_cache_holds_no_switch_even_at_a_zero_cold_line() {
    let mut c = cfg();
    c.cold_switch_tokens = 0;
    let v = open("sonnet");
    let warm = decide(&c, &five_options(), &ask(&v, "opus", 0));
    assert_eq!(
        (warm.profile.as_str(), warm.reason),
        ("opus", Reason::CacheHold)
    );
    let got = model::fresh(&c, &five_options(), &ask(&v, "opus", 0), "sonnet");
    assert_eq!(
        (got.profile.as_str(), got.reason, got.switch, &got.hold),
        ("sonnet", Reason::Verdict, true, &HoldNext::Clear)
    );
}

// ---- build 324: Fable is left on any answer that is not Fable's name

/// `leave_dear` after `decide` on Fable: `put` the profile the owner's conversation runs on, `warm` the live caches.
fn left(v: &Verdict, est: u64, put: Option<&str>, warm: &[&str], hold: Option<&Hold>) -> Decision {
    let a = Ask {
        hold,
        ..ask(v, "fable", est)
    };
    let d = decide(&cfg(), &five_options(), &a);
    model::leave_dear(&cfg(), d, &a, put, &five_options(), &|m| warm.contains(&m))
}

#[test]
fn an_answer_that_names_no_model_takes_work_off_fable_to_opus() {
    for sure in [false, true] {
        let d = left(&unsure(sure), 1_000, None, &[], None);
        assert_eq!(
            (d.profile.as_str(), d.reason, d.switch),
            ("opus", Reason::Unsure, true),
            "sure {sure}"
        );
    }
    // What the owner put on Fable stays there; a conversation routing moved there does not.
    let d = left(&unsure(false), 1_000, Some("fable"), &[], None);
    assert_eq!((d.profile.as_str(), d.switch), ("fable", false));
    let d = left(&unsure(false), 1_000, Some("sonnet"), &[], None);
    assert_eq!((d.profile.as_str(), d.switch), ("opus", true));
    // No answer at all moves nothing.
    let d = left(&super::tests::verdict("", 0.9), 1_000, None, &[], None);
    assert_eq!((d.profile.as_str(), d.reason), ("fable", Reason::NoVerdict));
}

/// A Fable pick that reached the question's bar and not Fable's own, as `theseus_judge`'s record of it reads.
fn thin_fable() -> Verdict {
    let mut v = open("fable");
    let m = v.model.as_mut().unwrap();
    (m.sure, m.confidence, m.no_match) = (false, 0.51, Some(model::REST.into()));
    v
}

/// On every path, and whoever put the work on Fable: a task, a conversation of his own on Fable, one gone cold, and a
/// quick reply, which takes no detour off it. From any other model the same answer runs Opus, and says `unsure`.
#[test]
fn fables_name_keeps_work_on_fable_under_its_own_bar_too() {
    let (v, ps) = (thin_fable(), five_options());
    for (est, put) in [(1_000, None), (COLD, Some("fable")), (COLD, Some("sonnet"))] {
        let d = left(&v, est, put, &[], None);
        assert_eq!((d.profile.as_str(), d.switch), ("fable", false), "{put:?}");
        assert_eq!(d.hold, HoldNext::Clear, "{put:?}");
    }
    let on = ask(&v, "fable", 1_000);
    let cold = model::fresh(&cfg(), &ps, &on, "sonnet");
    assert_eq!((cold.profile.as_str(), cold.switch), ("fable", false));
    assert!(model::detour(&cfg(), &ps, &on).is_none());
    let from = decide(&cfg(), &ps, &ask(&v, "sonnet", 1_000));
    assert_eq!(
        (from.profile.as_str(), from.reason, from.switch),
        ("opus", Reason::Unsure, true)
    );
}

/// On a long context the move back waits one agreeing answer, as any does; while Opus's cache lives it goes at once.
#[test]
fn the_way_back_weighs_the_cache() {
    let held = left(&unsure(false), COLD, None, &[], None);
    assert_eq!(
        (held.profile.as_str(), held.reason),
        ("fable", Reason::CacheHold)
    );
    let HoldNext::Set(h) = &held.hold else {
        panic!("a hold: {held:?}");
    };
    assert_eq!(h.profile, "opus");
    let next = left(&unsure(false), COLD, None, &[], Some(h));
    assert_eq!((next.profile.as_str(), next.switch), ("opus", true));
    let warm = left(&unsure(false), COLD, None, &[model::OPUS], None);
    assert_eq!((warm.profile.as_str(), warm.switch), ("opus", true));
}

/// The grade and the daemon cannot part on a model with a bar of its own (build 324): for work on each model, and each
/// answer Jev may give, a case is right exactly when its label is the model the running task would be on.
#[test]
fn the_replay_grades_what_a_task_on_any_model_runs() {
    use theseus_judge::route_cases::{grade, CaseSet, V10};
    let pack = theseus_judge::pack::by_name(crate::judge::inbound::ROUTE_PACK).unwrap();
    let set = CaseSet::parse(V10, &pack).unwrap();
    for on in ["sonnet", "opus", "fable"] {
        for raw in ["sonnet", "opus", "fable", "parent"] {
            for confidence in [0.36, 0.51, 0.69, 0.8] {
                let choice = crate::tests_route_data::choice("model", raw, confidence);
                let answers = theseus_judge::replay::reband(&[choice], &pack);
                let a = &answers[0];
                let verdict = Verdict {
                    model: Some(Box::new(Pick {
                        choice: raw.into(),
                        confidence,
                        sure: a.band.band != theseus_judge::band::Band::Escalate,
                        no_match: a.no_match.clone(),
                    })),
                    ..super::tests::verdict("", confidence)
                };
                let (ps, a) = (five_options(), ask(&verdict, on, 0));
                let d = decide(&cfg(), &ps, &a);
                let d = model::leave_dear(&cfg(), d, &a, None, &ps, &|_| false);
                let j = crate::tests_route_data::judgment(answers.clone(), false);
                for label in ["sonnet", "opus", "fable"] {
                    let mut case = set.cases[0].clone();
                    case.want.model = label.into();
                    let g = grade(&pack, &case, Some(&j), Some(on));
                    assert_eq!(
                        g.model.agrees,
                        label == d.profile,
                        "on {on}, {raw} {confidence}: runs {}, label {label}",
                        d.profile
                    );
                }
            }
        }
    }
}

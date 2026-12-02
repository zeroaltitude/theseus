//! route.v10's `model` path (theseus-h66v4, row 3; design §1.4): what the daemon
//! does with Jev's answers, and nothing beyond them.
//!
//! - **The pick** is the `model` answer at or above its `confirm` bar (`sure`).
//!   Under it **the question's own declared default runs** ([`super::Pick::ran`],
//!   carried off the pack that was asked, theseus-ig13o), and route.v10
//!   declares [`PARENT`]: the turn stays on the model it is already on,
//!   `unsure`. **So the pack's table and this path are one rule, read from the
//!   pack** — the owner, 2026-11-07 16:46, asked for one word, "Parent", and
//!   that word is the pack's.
//!
//!   Until then the pack declared `sonnet` while this path stood on the turn's
//!   own profile, and the replay graded an under-bar answer as `sonnet`
//!   (`route_cases::check`), so the pack's measured accuracy described a
//!   daemon that routed to Sonnet here and no such daemon existed. Honouring
//!   `sonnet` instead was built and measured and **moved twelve tests**, among
//!   them `tests_task_brief::a_verdict_under_its_bar_leaves_the_parents_model`.
//!   Changing the declaration, not the act, is what the owner chose.
//!   `tests_model::the_declared_default_is_what_the_live_path_runs` holds the
//!   two together — a planted default of a real model routes there, so the
//!   value is read and not merely agreed with.
//! - **Which profile** runs a pick: one configured to run the option's catalog
//!   model ([`OPTIONS`]), the profile named for the option first. Jev reaches a
//!   model by its id, never by a profile's name.
//! - **The floor**: a pick with no usable profile (no profile for the model, its provider or
//!   key not ready, a model that cannot read the turn's images) is `fallback`.
//! - **The cache hold** (design §1.4 step 7, the one hysteresis, money's and
//!   not a cap): a pick that differs from the session's model, with the session
//!   carrying `cold_switch_tokens` or more of its own context, waits one
//!   agreeing turn; the next agreeing pick switches. It defers a switch by one
//!   turn and never refuses a model.
//!
//!   **What it weighs is the session's context, never the request's size**
//!   (theseus-ataas, 2026-11-07). [`Ask::context_tokens`] is the compile's
//!   estimate less the request's fixed prefix — the tools and the system
//!   blocks, which a session carries identically on its first message and its
//!   hundredth, and which whichever model answers writes cold either way. That
//!   prefix is most of an ordinary request — `tests_route_cliff` measures it
//!   and holds it so — so weighing the whole estimate left an ordinary first
//!   message four tokens under the line (29,996 of 30,000 on the rig the day
//!   this was written, which is in that test's doc): eighteen more
//!   characters in the model-facing tools note moved one turn from Opus to
//!   Sonnet, and the next release's prompt growth would have moved others. The
//!   hold protects what a conversation has accumulated; a prefix that is there
//!   before the conversation starts is no reason to defer a switch, so it is
//!   not counted.
//! - **Every turn compiles the whole working context**, on whatever model
//!   answers it. There is no `context` question and no short compile
//!   (theseus-h66v4.1: the owner's 22:50 answers); what a switch costs is the
//!   state's `switch_cost`, which Jev reads.
//!
//! - **The warm-cache guard** ([`warm_guard`], route.v13): a move to the cheap
//!   tier while the session's cache is warm on another model, where the next
//!   request costs more there than staying, stays. It holds back only that
//!   false economy (the routing review's P3, 2026-12-01): a move up, or one
//!   that costs no more, is never its business.
//!
//! No place cap, class list, dear-tier guard, step down or switch limit is read.

use super::{Ask, Decision, Hold, HoldNext, Profile, Profiles, Reason};
use crate::config::RoutingConfig;

/// The one `model` option that names no model: the turn keeps the model it is
/// already on (a session's own profile; for a task, its parent's). route.v10
/// declares it as the question's `no_match`, so an answer under the bar runs
/// it, and Jev may also name it when no listed model is the answer. It is not
/// in [`OPTIONS`] because there is no catalog model and no profile to resolve:
/// the decision is to stay, and [`decide`] takes it before any lookup.
pub const PARENT: &str = "parent";

/// The `model` question's options, and the catalog model each names: the one
/// table routing resolves a pick by. A pack offers some of them (route.v13
/// offers no `deepseek_flash`, so Flash is the operator's pin until a pack
/// offers it again), and the catalog's switch price weighs the ones the acting
/// pack offers ([`offered`]). A model nowhere best is not here: it is
/// reachable only as the operator's pin. [`PARENT`] is not here either, for
/// the opposite reason: it names no model.
pub const OPTIONS: [(&str, &str); 5] = [
    ("haiku", "claude-haiku-5-5"),
    ("sonnet", "claude-sonnet-5-5"),
    ("opus", "claude-opus-5-5"),
    ("fable", "claude-fable-5-2"),
    ("deepseek_flash", "deepseek-flash"),
];

/// The options of a pack's `model` question that [`OPTIONS`] does not name: a
/// pack that asks `model` (what makes route.v10 act, `JudgeService::route_pack`,
/// by whatever path the pack reached the daemon) must name only models the
/// daemon can run, or every pick of the unnamed one is a silent `fallback`.
/// Empty for a pack that asks no `model` question. [`PARENT`] is not one of
/// them: the daemon runs it, by staying.
pub fn unknown_options(pack: &theseus_judge::Pack) -> Vec<String> {
    pack.questions
        .iter()
        .filter(|q| q.id == "model")
        .flat_map(|q| q.options.iter().map(|o| o.id.clone()))
        .filter(|id| id != PARENT && model_of(id).is_none())
        .collect()
}

/// The rows of [`OPTIONS`] a pack's `model` question offers, in [`OPTIONS`]'
/// order: the candidates the switch's price weighs while that pack acts
/// (`catalog::switch_cost_among`), so the state never names as cheaper a model
/// Jev cannot pick. Every row for a pack that asks no `model` question.
pub fn offered(pack: &theseus_judge::Pack) -> Vec<(&'static str, &'static str)> {
    let Some(q) = pack.questions.iter().find(|q| q.id == "model") else {
        return OPTIONS.to_vec();
    };
    OPTIONS
        .iter()
        .copied()
        .filter(|(o, _)| q.options.iter().any(|x| x.id == *o))
        .collect()
}

/// The cheap tier: the options [`warm_guard`] holds back on a session whose
/// cache is warm on another model.
pub const CHEAP_TIER: [&str; 2] = ["haiku", "deepseek_flash"];

/// What [`warm_guard`] knows of the turn: the model the session's prompt cache
/// is warm on, while it lives, and the whole prefix this turn's request
/// carries (its first compile's estimate), at `period`'s prices. The caller
/// gives one only where staying reads that cache: the turn's own model, at the
/// effort level staying would send (a model that takes its level at the top
/// rewrites the messages' cache when the level changes).
#[derive(Debug, Clone, Copy)]
pub struct Warm<'a> {
    pub model: &'a str,
    pub prefix_tokens: u64,
    pub period: theseus_judge::builders::PricePeriod,
    pub catalog: &'a crate::catalog::Catalog,
}

/// The warm-cache guard (route.v13; the routing review's P3 and its
/// `est_tokens` finding, 2026-12-01). A decision that moves the session to a
/// cheap-tier option ([`CHEAP_TIER`]), or holds such a move for an agreeing
/// turn, while `warm` says the session's cache lives on another model, stays on
/// `base` when the next request costs more on the pick than staying
/// (`catalog::costs_more_to_switch`, on this turn's own compile): the reason is
/// `cache_hold` with nothing held, which `theseus why` words "held to keep the
/// cache". The state says the same thing to Jev (`switch_cost =
/// cheaper_to_stay`), and the pack's text keeps light work there; this is the
/// arithmetic kept in code, as Jev's guide asks.
///
/// What it leaves alone: a pick that is not cheap-tier (a move up is quality's
/// business, and the cache hold already waits one agreeing turn), a cold cache
/// (`warm` none: a cold prefix is written whichever model answers), a move that
/// costs no more than staying, and every decision that neither moves nor holds.
pub fn warm_guard(
    d: Decision,
    choice: &str,
    base: &str,
    profiles: &Profiles,
    warm: Option<&Warm<'_>>,
) -> Decision {
    let Some(w) = warm else {
        return d;
    };
    if !CHEAP_TIER.contains(&choice) {
        return d;
    }
    let to = match (&d.hold, d.switch) {
        (_, true) => d.profile.as_str(),
        (HoldNext::Set(h), false) => h.profile.as_str(),
        _ => return d,
    };
    let Some(model) = profiles.get(to).map(|p| p.model.as_str()) else {
        return d;
    };
    if model == w.model
        || !crate::catalog::costs_more_to_switch(
            w.catalog,
            w.model,
            model,
            w.prefix_tokens,
            w.period,
        )
    {
        return d;
    }
    Decision {
        profile: base.to_string(),
        reason: Reason::CacheHold,
        switch: false,
        hold: HoldNext::Clear,
    }
}

/// The catalog model an option names.
pub fn model_of(option: &str) -> Option<&'static str> {
    OPTIONS.iter().find(|(o, _)| *o == option).map(|(_, m)| *m)
}

/// The configured profile that runs an option's model: a usable one first,
/// then the one named for the option, then the first by name. A model that no
/// profile runs has none.
pub fn profile_for<'p>(option: &str, profiles: &'p Profiles) -> Option<&'p str> {
    let model = model_of(option)?;
    profiles
        .iter()
        .filter(|(_, p)| p.model == model)
        .min_by_key(|(name, p)| (p.unusable.is_some(), name.as_str() != option))
        .map(|(name, _)| name.as_str())
}

/// Why a pick's profile cannot run the turn, if it cannot.
fn refusal(p: &Profile, a: &Ask<'_>) -> Option<Reason> {
    (p.unusable.is_some() || p.short_cost.is_none() || (a.images && !p.vision))
        .then_some(Reason::Fallback)
}

/// route.v10's switch rule.
pub fn decide(cfg: &RoutingConfig, profiles: &Profiles, a: &Ask<'_>) -> Decision {
    let v = a.verdict;
    let stay = |reason: Reason| Decision {
        profile: a.base.to_string(),
        reason,
        switch: false,
        hold: HoldNext::Clear,
    };
    let Some(m) = v.model.as_ref() else {
        // No `model` answer (a pin, or Jev left it): the turn's own profile.
        return stay(Reason::NoVerdict);
    };
    // What the answer runs: Jev's own option at or above the `confirm` bar,
    // else the question's declared default, carried off the pack that was
    // asked. A Choice always declares one (the loader refuses a pack whose
    // does not), so `None` here is only a judgment written before
    // theseus-ig13o carried the value: the turn's own profile, as then.
    let Some(choice) = m.ran() else {
        return stay(Reason::Unsure);
    };
    if choice == PARENT {
        // The answer is to stay: no model is named, so there is nothing to
        // look up, nothing to refuse and no hold to set. `unsure` where the
        // bar chose it, `verdict` where Jev did.
        return stay(match m.sure {
            true => Reason::Verdict,
            false => Reason::Unsure,
        });
    }
    let Some(name) = profile_for(choice, profiles) else {
        return stay(Reason::Fallback);
    };
    if let Some(why) = refusal(&profiles[name], a) {
        return stay(why);
    }
    if name == a.base {
        return stay(Reason::Verdict);
    }
    let agreed = a.hold.is_some_and(|h| h.profile == name);
    if a.context_tokens < cfg.cold_switch_tokens || agreed {
        return Decision {
            profile: name.to_string(),
            reason: Reason::Verdict,
            switch: true,
            hold: HoldNext::Clear,
        };
    }
    Decision {
        profile: a.base.to_string(),
        reason: Reason::CacheHold,
        switch: false,
        hold: HoldNext::Set(Hold {
            mode: choice.to_string(),
            profile: name.to_string(),
            turn: v.turn.clone(),
        }),
    }
}

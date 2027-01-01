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
//!   key not ready, a model that cannot read the turn's images, or a request that would not fit
//!   the model's window with the profile's output beside it, issue 131) is `fallback`.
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
//! - **An unsure answer leans up** ([`unsure_up`], route.v14; the owner,
//!   2026-12-02 15:43: "unsure would bias towards a higher model, so i'd have
//!   it gravitate to the mode-model, sonnet"): an answer that names no model,
//!   on a session routing moved below [`MODE`], runs as a pick of it. Sonnet
//!   stays where it is, and Opus is never moved down by one.
//! - **Fable is left on any answer that is not Fable's name** ([`leave_dear`], build 324): there an answer that names
//!   no model is a pick of Opus.
//! - **The warm return** ([`warm_return`], route.v14): a switch the cache hold
//!   would defer, to [`MODE`] or to the session's own base, goes at once while
//!   that model's cache still lives.
//! - **A cold cache routes fresh** ([`fresh`], issue 106): on a conversation
//!   whose prompt cache has gone cold, no agreeing turn is waited for, and an
//!   answer that names no model goes to the session's own base, not to the
//!   model one hard turn moved it to.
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

/// The current Sonnet: what the `sonnet` option runs, the dream writes with (`consolidate::guidance::DREAM_MODEL`) and
/// the template's `sonnet` profile names. A test that means "the current Sonnet" reads this name, so the next model is
/// one line here; one that means an older model's own behaviour names that model.
pub const SONNET: &str = "claude-sonnet-5-6";
/// The current Opus: what the `opus` option runs, and the template's `opus` profile names.
pub const OPUS: &str = "claude-opus-5-6";

/// The `model` question's options, and the catalog model each names: the one
/// table routing resolves a pick by. A pack offers some of them (route.v13
/// offers no `deepseek_flash`, so Flash is the operator's pin until a pack
/// offers it again), and the catalog's switch price weighs the ones the acting
/// pack offers ([`offered`]). A model nowhere best is not here: it is
/// reachable only as the operator's pin. [`PARENT`] is not here either, for
/// the opposite reason: it names no model. `gpt_oss` (issue 131, route.v20)
/// is Cerebras's gpt-oss-120b, for quick replies: an open-weight model on an
/// open-weight host, which the owner put in Jev's hands on 2026-12-16.
/// Since issue 149 (the owner, 2026-12-21 20:30 MST: "selection rules now
/// specify these frontier quality model versions") `sonnet` and `opus` run the
/// 5.6 models, and `astra` runs GPT-6.3 Astra, the one OpenAI model the rules
/// name, rarely picked (route.v24; his 20:44 answer, "usually not chosen");
/// every other OpenAI model stays out (`catalog::gpt`'s tests). The 5.5 models
/// stay in the catalog, for pins and old records.
pub const OPTIONS: [(&str, &str); 7] = [
    ("haiku", "claude-haiku-5-5"),
    ("sonnet", SONNET),
    ("opus", OPUS),
    ("fable", "claude-fable-5-2"),
    ("deepseek_flash", "deepseek-flash"),
    ("gpt_oss", crate::catalog::cerebras::GPT_OSS),
    ("astra", crate::catalog::gpt::ASTRA_63),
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
/// cache is warm on another model. `gpt_oss` is one (issue 131): its cache
/// hit has no published price and is priced as input, so a move to it from a
/// warm cache nearly always costs more than staying, and the guard says so.
pub const CHEAP_TIER: [&str; 3] = ["haiku", "deepseek_flash", "gpt_oss"];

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

/// A quick reply's one-turn detour (issue 131, part 3; the owner, 2026-12-16 22:27: trivial messages such as "hi"
/// should go to Cerebras, not Haiku). Where the turn's shape says quick (no tool, little or no history:
/// `judge::quick`) and Jev's sure answer names a model that can run the turn and is not the session's, the reply goes
/// there at once, and the session stays where it was:
///
/// - **No cache hold.** The hold waits one agreeing turn so that one turn's opinion does not write the session's
///   whole context cold; a quick reply carries no tools and little or no history (`turn::route_step::quick`), so
///   there is nothing of the session's to write, and a "hi" never has an agreeing turn after it.
/// - **No warm-cache guard.** The guard prices a move as the whole prefix written cold on the pick; a detour writes
///   only its small request there, and the session's own cache is left as warm as it was, for its next turn.
/// - **The session is not moved** (the turn's `detour`, read by `route_to`): its routing record and last target stay,
///   so the next message starts on the session's own model, a hold it carried is kept ([`HoldNext::Keep`]), and a
///   `429` on the detour is answered there (`quick_rate_limited`).
/// - **The floor applies as to any pick**: a profile that cannot run the turn (no key, no profile, a request its
///   window or its plan's minute cannot take) is not a detour, and the usual path's fallback answers it.
///
/// None where it is no detour: an answer that names no model (`parent`, or any answer under its bar), a pick of the
/// session's own model, or a pick the floor refuses; the usual path decides those.
///
/// **A sure pick of a [`ONE_TURN`] option is a detour whatever the shape** (issue 131, build 259): the caller asks
/// this for it even when the turn's shape is not quick (an answer about history under its bar, say), and the reply is
/// then compiled whole for that model.
pub fn detour(cfg: &RoutingConfig, profiles: &Profiles, a: &Ask<'_>) -> Option<Decision> {
    if names_no_model(a.verdict) {
        return None;
    }
    let now = Ask {
        context_tokens: 0,
        hold: None,
        ..a.clone()
    };
    // No hold, whatever `cold_switch_tokens` says (at 0 every switch holds): the pick the hold would defer goes now.
    let to = match decide(cfg, profiles, &now) {
        Decision {
            hold: HoldNext::Set(h),
            ..
        } => h.profile,
        Decision {
            switch: true,
            profile,
            ..
        } => profile,
        _ => return None,
    };
    Some(Decision {
        profile: to,
        reason: Reason::Verdict,
        switch: true,
        hold: HoldNext::Keep,
    })
}

/// The options whose sure pick is always a one-turn detour ([`detour`]), whatever the turn's shape (issue 131, build
/// 259; the owner, 2026-12-17: "a quick reply to a model this cheap should not wait"). A switch is held one agreeing
/// turn so that one turn's opinion does not write the session's whole context cold on another model and leave the
/// session's own cache to die; a detour leaves the session where it was, so its own cache is not lost, and what the
/// detour writes on the pick is its own request alone. Where that request costs less than the cache a switch would
/// lose, there is nothing to wait for. gpt-oss-120b is the first such option ($0.35 a million tokens in: the whole
/// request of a 65,000-token conversation is about two cents there). The other cheap options are not on the list:
/// Haiku and DeepSeek Flash keep the hold and the warm-cache guard, and a pick of them moves the session.
pub const ONE_TURN: [&str; 1] = ["gpt_oss"];

/// Whether the verdict's `model` answer is a sure pick of a [`ONE_TURN`] option: one the turn runs as a one-turn
/// detour whatever its shape. An answer under its bar is not one: what it runs is the question's default.
pub fn one_turn(v: &super::Verdict) -> bool {
    v.model
        .as_ref()
        .is_some_and(|m| m.sure && ONE_TURN.contains(&m.choice.as_str()))
}

/// The mode model (route.v14): the option the owner named as the one an unsure
/// answer gravitates to, "the mode-model, sonnet" (2026-12-02 15:43), the
/// middle tier of [`OPTIONS`]. [`unsure_up`] takes a session routing moved
/// below it back up to it; [`warm_return`] lets a held move to it go at once
/// while its cache lives.
pub const MODE: &str = "sonnet";

/// The `model` answer names no model: `parent`, Jev's own pick of it or the
/// question's declared default under the bar ([`super::Pick::ran`]), or an
/// answer with no declared default (a judgment written before theseus-ig13o).
/// These are the answers [`decide`] stays on for want of a model, `verdict` or
/// `unsure`; no answer at all (`no_verdict`: Jev down, slow, a pin) is not one.
fn names_no_model(v: &super::Verdict) -> bool {
    v.model
        .as_ref()
        .is_some_and(|m| m.ran().is_none_or(|c| c == PARENT))
}

/// A profile below the mode model's: its short turn costs less, at the
/// catalog's prices (`Profile::short_cost`), than the profile that runs
/// [`MODE`]. Read off the price, not a list, so a model no pack offers (a
/// place's GLM, a pinned DeepSeek) is placed by what it costs; either side
/// unpriced is no comparison, and so not below.
fn below_mode(profiles: &Profiles, name: &str, mode: &str) -> bool {
    let cost = |n: &str| profiles.get(n).and_then(|p| p.short_cost);
    matches!((cost(name), cost(mode)), (Some(x), Some(m)) if x < m)
}

/// route.v14's unsure rule (the owner's decision of 2026-12-02 15:43, item
/// 3): `d`, the stay [`decide`] made on an answer that names no model, on a
/// session routing moved below the mode model, becomes the decision a pick of
/// [`MODE`] makes there. Uncertainty biases up: under route.v13 such an answer
/// kept a session that one trivial turn had moved to Haiku on Haiku for every
/// ordinary turn after it (the offline replay's trace of 2026-12-02, about
/// twenty turns), and the cheap tier is chosen on evidence, never by default.
///
/// - **It never moves a session down**: one on the mode model stays, and one
///   on Opus is never moved down by an unsure answer (Fable is [`leave_dear`]'s).
/// - **It undoes routing's move, never the operator's choice**: a session
///   whose own base (`own`, the profile it runs on without routing: the
///   place's or the live one, a task's brief's pick) is itself below the mode
///   model keeps route.v13's rule and stays, so a place deliberately set on a
///   cheap model is not lifted by every answer Jev is unsure of.
/// - **It is a pick of the mode model, decided as one**: the floor (a
///   profile that cannot run the turn) and the cache hold apply as to any
///   pick, and [`warm_return`] lets the hold go while the mode model's cache
///   lives. A switch says `unsure`, which is why it moved; a held one says
///   `cache_hold` and waits one agreeing turn, as any pick does; a pick the
///   floor refuses leaves `d` as it was.
/// - What it leaves alone: a decision that moves or holds, any answer that
///   names a model (a confident pick of Haiku keeps a session there), and no
///   answer at all.
pub fn unsure_up(
    cfg: &RoutingConfig,
    d: Decision,
    a: &Ask<'_>,
    own: &str,
    profiles: &Profiles,
    warm: &dyn Fn(&str) -> bool,
) -> Decision {
    if d.switch || d.profile != a.base || !names_no_model(a.verdict) {
        return d;
    }
    let Some(mode) = profile_for(MODE, profiles) else {
        return d;
    };
    if !below_mode(profiles, a.base, mode) || below_mode(profiles, own, mode) {
        return d;
    }
    let mut v = a.verdict.clone();
    if let Some(m) = v.model.as_mut() {
        m.choice = MODE.to_string();
        m.sure = true;
    }
    let up = decide(
        cfg,
        profiles,
        &Ask {
            verdict: &v,
            ..a.clone()
        },
    );
    let up = warm_return(up, own, profiles, warm);
    match (up.switch, &up.hold) {
        (true, _) => Decision {
            reason: Reason::Unsure,
            ..up
        },
        (false, HoldNext::Set(_)) => up,
        _ => d,
    }
}

/// route.v14's warm return (item 3's second half): a switch the cache hold
/// defers ([`decide`]'s `cache_hold` with a hold set) to the mode model
/// ([`MODE`]) or to the session's own base (`own`) goes at once while that
/// model's prompt cache still lives (`warm`, given the model: the session's
/// newest reply from it within its cache lifetime). The hold exists so that
/// one turn's opinion does not write a session's whole context cold; a model
/// whose cache still holds it reads it, so there is nothing to protect, and
/// waiting a turn would only keep the session where the move is leaving.
/// Any other hold, a switch, or a stay is left as it is.
pub fn warm_return(
    d: Decision,
    own: &str,
    profiles: &Profiles,
    warm: &dyn Fn(&str) -> bool,
) -> Decision {
    let HoldNext::Set(h) = &d.hold else {
        return d;
    };
    let to = h.profile.as_str();
    if d.switch || (to != own && Some(to) != profile_for(MODE, profiles)) {
        return d;
    }
    match profiles.get(to) {
        Some(p) if warm(&p.model) => Decision {
            profile: to.to_string(),
            reason: Reason::Verdict,
            switch: true,
            hold: HoldNext::Clear,
        },
        _ => d,
    }
}

/// The cold-cache fresh route (issue 106): the decision on a session whose
/// prompt cache has gone cold, made as a new conversation's would be. The
/// cache hold protects a warm cache, and there is none: so no agreeing turn is
/// waited for (the session's context weighs nothing and any hold left from an
/// earlier turn is dropped), and an answer that names no model
/// ([`names_no_model`]) resolves to the session's own base (`own`, the profile
/// a new conversation in its place starts on: the mode model under the default
/// config), not to the model routing moved it to. A session moved to Opus by one
/// hard turn stayed there through six days of light messages (2026-12-05 to
/// 2026-12-11) by those three rules.
///
/// - **The floor applies as to any pick**: a confident pick is [`decide`]'s, and
///   an own base that cannot run the turn (no profile, its provider or key not
///   ready, no vision for the turn's images) leaves the stay as it was.
/// - **What it leaves alone**: a confident pick of a model ([`decide`]'s, with
///   no hold), an answer of no model on a session already on its own base, and
///   no answer at all. Pins, tasks and briefs never come here (the caller asks
///   it only for a conversation's routed message).
pub fn fresh(cfg: &RoutingConfig, profiles: &Profiles, a: &Ask<'_>, own: &str) -> Decision {
    let cold = Ask {
        context_tokens: 0,
        hold: None,
        ..a.clone()
    };
    // No hold, whatever `cold_switch_tokens` says (at 0 every switch holds): the pick the hold would defer goes now.
    let d = match decide(cfg, profiles, &cold) {
        Decision {
            hold: HoldNext::Set(h),
            ..
        } => Decision {
            profile: h.profile,
            reason: Reason::Verdict,
            switch: true,
            hold: HoldNext::Clear,
        },
        d => d,
    };
    if d.switch || d.profile != a.base || own == a.base || !names_no_model(a.verdict) {
        return d;
    }
    match profiles.get(own) {
        Some(p) if refusal(p, a).is_none() => Decision {
            profile: own.to_string(),
            switch: true,
            hold: HoldNext::Clear,
            ..d
        },
        _ => d,
    }
}

/// Whether `d` moves the session now to the mode model or to its own base
/// (`own`) while that model's prompt cache lives: the move [`warm_return`]
/// lets go at once. Such a move reads a warm cache, so it is not the cold
/// write of the whole prefix that [`warm_guard`] prices a cheap-tier move as,
/// and the turn does not weigh it there (the first review of route.v14, B3:
/// a session whose own base is Haiku, moved up to Sonnet, was held off its
/// own warm base on a long prompt, its Haiku cache priced as cold). A
/// cheap-tier move to a cold model, or to one that is neither, is still the
/// guard's.
pub fn returns_warm(
    d: &Decision,
    own: &str,
    profiles: &Profiles,
    warm: &dyn Fn(&str) -> bool,
) -> bool {
    d.switch
        && (d.profile == own || Some(d.profile.as_str()) == profile_for(MODE, profiles))
        && profiles.get(&d.profile).is_some_and(|p| warm(&p.model))
}

/// The dearest option, which runs only while Jev asks for it by name, and the one the work goes back to
/// ([`leave_dear`]).
pub const DEAR: &str = "fable";
pub const REST: &str = "opus";

/// The way back down from Fable (build 324; the owner, 2026-12-31: Fable only where Opus failed, or he asks). An
/// answer that names no model ([`names_no_model`]: `parent`, or any under its bar) keeps every other session on its
/// model; on Fable it is a pick of Opus. A task that went to Fable at 0.51 ran 83 calls there while twelve answers in
/// a row named Sonnet or Opus, nearly all just under the bar.
///
/// - **Work stays on Fable on its name alone**, at the question's bar: the higher one the pack gives `fable`
///   (`theseus_judge::pack::OwnBar`) is for going there ([`decide`]), so work is not sent back and forth.
/// - **The cache weighs as in any move**: the cache hold waits one agreeing answer on a long context, and a move back
///   to Opus while its cache lives goes at once, since there is nothing to write.
/// - **What the owner put there stays**: `put` is the profile a conversation runs on without routing, none for a task,
///   whose base is Jev's own pick or its parent's.
/// - A sure pick of another model is [`decide`]'s, as from any model, and so is no answer at all.
pub fn leave_dear(
    cfg: &RoutingConfig,
    d: Decision,
    a: &Ask<'_>,
    put: Option<&str>,
    profiles: &Profiles,
    warm: &dyn Fn(&str) -> bool,
) -> Decision {
    let dear = |name: &str| (profiles.get(name)).is_some_and(|p| option_of(&p.model) == Some(DEAR));
    if !dear(a.base) || put.is_some_and(dear) {
        return d;
    }
    let down = match names_no_model(a.verdict) {
        true => {
            let mut v = a.verdict.clone();
            if let Some(m) = v.model.as_mut() {
                (m.choice, m.sure) = (REST.to_string(), true);
            }
            let verdict = &v;
            match decide(
                cfg,
                profiles,
                &Ask {
                    verdict,
                    ..a.clone()
                },
            ) {
                down if down.switch => Decision {
                    reason: Reason::Unsure,
                    ..down
                },
                down => down,
            }
        }
        false => d,
    };
    match &down.hold {
        HoldNext::Set(h)
            if profiles
                .get(&h.profile)
                .is_some_and(|p| option_of(&p.model) == Some(REST) && warm(&p.model)) =>
        {
            Decision {
                profile: h.profile.clone(),
                reason: Reason::Verdict,
                switch: true,
                hold: HoldNext::Clear,
            }
        }
        _ => down,
    }
}

/// The catalog model an option names.
pub fn model_of(option: &str) -> Option<&'static str> {
    OPTIONS.iter().find(|(o, _)| *o == option).map(|(_, m)| *m)
}

/// The option that names a catalog model.
pub fn option_of(model: &str) -> Option<&'static str> {
    OPTIONS.iter().find(|(_, m)| *m == model).map(|(o, _)| *o)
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

/// The profile cannot take this turn's request ([`super::Profile::unusable`]'s word, issue 131): see [`fits`].
pub const TOO_BIG: &str = "context";

/// The profile's plan cannot take this turn's request in a minute ([`super::Profile::unusable`]'s word, issue 131):
/// see [`fits_minute`]. Never the model's window, which [`TOO_BIG`] says.
pub const PER_MINUTE: &str = "per_minute";

/// Whether a request of `request_tokens` (its plain estimate, `compiler::Estimate::tokens`) fits a plan's tokens a
/// minute with the output a call reserves beside it (issue 131; the owner, 2026-12-16 22:30: "this minute is a
/// totally fresh minute"). A plan's tokens a minute is a bucket that refills, not a window: a request that fits a
/// fresh bucket is sent, and a `429` when it is spent is answered as any rate limit is. So it is weighed soft: the
/// plain estimate, with no upper bound and no headroom, where the window is weighed hard ([`fits_within`]: the upper
/// bound and the compiler's headroom). Cerebras counts a call's `max_completion_tokens` against the bucket before the
/// call, so the output is in it. 0 (nothing weighed) fits.
pub fn fits_minute(
    tokens_per_minute: u64,
    max_output_tokens: Option<u32>,
    request_tokens: u64,
) -> bool {
    request_tokens == 0
        || request_tokens + u64::from(max_output_tokens.unwrap_or(0)) <= tokens_per_minute
}

/// A profile's room: the most request its model takes with the profile's output beside it, in tokens. The model's
/// window less the output a call on the profile reserves: its `max_output_tokens` where it names one, else the
/// model's own ceiling.
pub fn room(e: &crate::catalog::CatalogEntry, max_output_tokens: Option<u32>) -> u64 {
    room_within(e, max_output_tokens, None)
}

/// [`room`] under a lower working limit (issue 131): the profile's working window or `[context]`'s, whichever is
/// least (`TurnRunner::working_limit`). A plan's tokens a minute is not one: [`fits_minute`] weighs it.
pub fn room_within(
    e: &crate::catalog::CatalogEntry,
    max_output_tokens: Option<u32>,
    limit: Option<u64>,
) -> u64 {
    let out = max_output_tokens.unwrap_or(e.max_output_tokens);
    let window = limit.map_or(e.context_window, |l| l.min(e.context_window));
    window.saturating_sub(u64::from(out))
}

/// [`fits`] under a lower working limit ([`room_within`]).
pub fn fits_within(
    e: &crate::catalog::CatalogEntry,
    max_output_tokens: Option<u32>,
    limit: Option<u64>,
    request_tokens: u64,
) -> bool {
    request_tokens <= room_within(e, max_output_tokens, limit)
}

/// Whether a request of `request_tokens` (its upper bound, `compiler::Estimate::upper`: the estimate and its margin)
/// fits a profile's [`room`] (issue 131). The turn marks a profile that it does not fit [`TOO_BIG`] as it builds the
/// profiles it routes among (`TurnRunner::route_profiles_for`), so the floor above falls back from a pick of it, as
/// from any profile that cannot run the turn. Routing had no such check before Cerebras's 131K window: every
/// option's window was 200K or more, and a turn past one met the provider's refusal and the compiler's ring instead.
/// A task's brief weighs its first request and a checkpoint the task's latest; 0 (no compile weighed: the owner's
/// correction, whose word is not refused for size) fits anywhere.
pub fn fits(
    e: &crate::catalog::CatalogEntry,
    max_output_tokens: Option<u32>,
    request_tokens: u64,
) -> bool {
    request_tokens <= room(e, max_output_tokens)
}

#[cfg(test)]
mod tests_detour;
#[cfg(test)]
mod tests_fit;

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
    // An answer under its bar that runs a model all the same is a pick under its option's own bar
    // (`theseus_judge::pack::OwnBar`): what runs is Jev's only in part, and its row says `unsure`. That bar is for
    // going to the option's model: work already there stays on it (build 324).
    let reason = match m.sure {
        true => Reason::Verdict,
        false => Reason::Unsure,
    };
    let on = profiles.get(a.base).and_then(|p| option_of(&p.model));
    if !m.sure && on == Some(m.choice.as_str()) {
        return stay(reason);
    }
    let Some(name) = profile_for(choice, profiles) else {
        return stay(Reason::Fallback);
    };
    if let Some(why) = refusal(&profiles[name], a) {
        return stay(why);
    }
    if name == a.base {
        return stay(reason);
    }
    let agreed = a.hold.is_some_and(|h| h.profile == name);
    if a.context_tokens < cfg.cold_switch_tokens || agreed {
        return Decision {
            profile: name.to_string(),
            reason,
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

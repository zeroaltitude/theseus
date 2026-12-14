//! route.v10's state facts as the daemon computes them (theseus-9f72b): the
//! price period from the clock, the last reply's model and a task's models
//! from its nodes.
//!
//! `restricted_models` is always `allowed`: no model is kept off a session
//! for its origin since 2026-11-21, and the switch's price reads every
//! candidate. Since route.v12 (issue 46) the builder writes it into no state;
//! the field stays on the facts, so a stored input still reads.
//!
//! Nothing here asks Jev to compute: the hour is read from the instant given,
//! so a test passes the instant and no clock is mocked.

use theseus_judge::builders::{InboundInput, Objective, RestrictedModels, RouteFacts, TASK_MODELS};
use theseus_judge::{Input, Pack};

use crate::catalog::{price_period_at, switch_cost_among, Catalog};
use crate::node::{Body, Node};

/// What the daemon knows of a session's prefix beyond its nodes (route.v13; the routing review's P3,
/// 2026-12-01). Both are left out (`Default`) where nothing else is known, and the facts are then what
/// they were before route.v13.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Prefix {
    /// The previous turn's own compile estimate, its `route.decided` row's `est_tokens`
    /// (`routing::effort::previous::previous_compile`): what this message's request will carry, near
    /// enough. The last request's prompt, which a turn's tool loops inflate and the next compile does not
    /// carry whole, overstated it: over the owner's direct messages, 2026-11-17 to 12-01, it was a median 1.27
    /// times the turn's own compile and up to 12.8 times, where the previous compile was a median 0.98.
    pub(crate) previous_compile: Option<u64>,
    /// How long the warm model's prompt cache lives (`[cache] ttl`): when the last reply is older than
    /// this, no model is warm, so the facts name none and a switch costs `about_the_same` (a cold prefix is
    /// written whichever model answers).
    pub(crate) ttl_ms: Option<u64>,
}

/// How long each model's prompt cache lives, for the facts' warmth (route.v13):
/// the shortest TTL of the profiles that run it (`[cache] ttl`, or a profile's
/// own), else `[cache] ttl`. The shortest, because a cache the facts call cold
/// when it is warm costs at most a switch it would have saved, while one they
/// call warm when it is cold keeps light work on a dear model, and the turn's
/// warm-cache guard, which reads the same rule at its decision
/// (`TurnRunner::warm_now`), holds it there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CacheTtls {
    pub(crate) global_ms: u64,
    pub(crate) by_model: std::collections::BTreeMap<String, u64>,
}

impl CacheTtls {
    /// The TTL the facts read for `model`'s cache.
    pub(crate) fn of(&self, model: Option<&str>) -> u64 {
        model
            .and_then(|m| self.by_model.get(m))
            .copied()
            .unwrap_or(self.global_ms)
    }

    /// The table `cfg` sets: `[cache] ttl`, and each model's shortest among the
    /// profiles that run it, as each resolves (`Config::ttl_of`).
    pub(crate) fn of_config(cfg: &crate::Config) -> Self {
        Self::from_profiles(
            cfg.cache.ttl.ms(),
            cfg.all_profiles().iter().filter_map(|(name, p)| {
                cfg.ttl_of(name)
                    .map(|(ttl, _)| (p.model.as_str(), ttl.ms()))
            }),
        )
    }

    /// Each model's shortest TTL among `profiles` (its model, its TTL in ms).
    pub(crate) fn from_profiles<'a>(
        global_ms: u64,
        profiles: impl IntoIterator<Item = (&'a str, u64)>,
    ) -> Self {
        let mut by_model = std::collections::BTreeMap::<String, u64>::new();
        for (model, ms) in profiles {
            let e = by_model.entry(model.to_string()).or_insert(ms);
            *e = (*e).min(ms);
        }
        Self {
            global_ms,
            by_model,
        }
    }
}

/// The facts for an ask about the message after `before`, the session's nodes
/// up to it (a checkpoint's is the whole task session): `task` is a task's
/// session, whose every writing model is listed once, oldest first. The
/// prefix is the nodes' own, and every option of `routing::model::OPTIONS`
/// is priced ([`facts_with`] is the daemon's; this is its tests').
#[cfg(test)]
pub(crate) fn facts_of(before: &[Node], task: bool, now_ms: u64) -> RouteFacts {
    facts_with(
        before,
        task,
        now_ms,
        Prefix::default(),
        &crate::routing::model::OPTIONS,
    )
}

/// [`facts_of`] with what the daemon knows of the prefix ([`Prefix`]) and the
/// candidates the switch's price weighs: the acting route pack's options
/// (`routing::model::offered`), so the state never names as cheaper a model
/// the pack does not offer (route.v13 offers no Flash).
pub(crate) fn facts_with(
    before: &[Node],
    task: bool,
    now_ms: u64,
    prefix: Prefix,
    candidates: &[(&str, &str)],
) -> RouteFacts {
    let models = || {
        before.iter().filter_map(|n| match &n.body {
            Body::AssistantMessage { model, .. } => Some(model.as_str()),
            _ => None,
        })
    };
    let mut task_models: Vec<String> = Vec::new();
    if task {
        for m in models() {
            if !task_models.iter().any(|t| t == m) && task_models.len() < TASK_MODELS {
                task_models.push(m.to_string());
            }
        }
    }
    let last = models().next_back();
    let est = prefix
        .previous_compile
        .unwrap_or_else(|| est_tokens(before.iter()));
    let period = price_period_at(now_ms);
    // The warm model is the one that answered last, while its cache lives: its
    // cache holds the prefix. What a switch would cost this message, and which
    // model the cheaper one is, is the catalog's arithmetic at this hour's
    // prices, not Jev's (theseus-h66v4.1, theseus-h66v4.8).
    let current = last.filter(|_| warm(before, now_ms, prefix.ttl_ms));
    let switch = switch_cost_among(builtin(), candidates, current, est, period);
    RouteFacts {
        price_period: period,
        restricted_models: RestrictedModels::Allowed,
        last_reply_model: last.map(Box::from),
        task_models,
        est_tokens: Some(est),
        current_model: current.map(Box::from),
        switch_cost: Some(switch.cost),
        cheaper_model: switch.cheaper_model,
        previous_turn: None,
        objective: task.then(|| brief_line(before)).flatten(),
        next_model_up: None,
    }
}

/// Whether the last reply's cache still lives: its message is no older than
/// `ttl_ms`. With no TTL known, as before route.v13: the last reply's model is
/// taken as warm.
fn warm(before: &[Node], now_ms: u64, ttl_ms: Option<u64>) -> bool {
    let Some(ttl) = ttl_ms else {
        return true;
    };
    before
        .iter()
        .rev()
        .find(|n| matches!(n.body, Body::AssistantMessage { .. }))
        .is_some_and(|n| now_ms.saturating_sub(n.created_at_ms) <= ttl)
}

/// A task's brief, its first line, for a later message in the task's own
/// session: what the session is working on (`objective`). None for the brief's
/// own message (it is not among the nodes before it) and outside a task.
fn brief_line(before: &[Node]) -> Option<Box<Objective>> {
    let n = before.iter().find(|n| crate::task::is_brief(n))?;
    let Body::UserMessage { text, .. } = &n.body else {
        return None;
    };
    let brief = text.split_once("]\n\n").map_or(text.as_str(), |(_, b)| b);
    let line = brief.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(Box::new(Objective(line.to_string())))
}

/// The built-in catalog, built once: the facts are asked for on every message.
fn builtin() -> &'static Catalog {
    static BUILTIN: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    BUILTIN.get_or_init(Catalog::builtin)
}

/// How many tokens the conversation holds (the thread router reads a thread's
/// size the same way, `rpc::thread_flow`): the last request's prompt as the
/// provider counted it (new, cache-read and cache-written input), else a
/// quarter of the text's bytes. The table's "a long context" and "above 100K"
/// are read against it; Jev never works it out.
pub(crate) fn est_tokens<'a>(before: impl DoubleEndedIterator<Item = &'a Node> + Clone) -> u64 {
    let counted = before.clone().rev().find_map(|n| match &n.body {
        Body::AssistantMessage { usage, .. }
            if usage.input_tokens
                + usage.cache_read_input_tokens
                + usage.cache_creation_input_tokens
                > 0 =>
        {
            Some(
                usage.input_tokens
                    + usage.cache_read_input_tokens
                    + usage.cache_creation_input_tokens,
            )
        }
        _ => None,
    });
    counted.unwrap_or_else(|| {
        let bytes: usize = before
            .map(|n| match &n.body {
                Body::UserMessage { text, .. } => text.len(),
                Body::AssistantMessage { blocks, .. } => crate::provider::text_of(blocks).len(),
                _ => 0,
            })
            .sum();
        (bytes / 4) as u64
    })
}

/// Whether the pack asks the `model` question, so reads the facts. A pack that
/// does not (every one before route.v10) is sent the state it always was, byte
/// for byte, so the facts change no live decision until one does.
pub(crate) fn asks_model(pack: &Pack) -> bool {
    pack.questions.iter().any(|q| q.id == "model")
}

/// The inbound input as each kind of pack reads it: the route pack's with no
/// onto fields (and, when it asks `model`, with the facts), and the shared one
/// the other packs read, which carries no facts.
pub(crate) struct Carried {
    pub(crate) plain: Input,
    facts: Input,
    /// The facts with the step up from the task's own model (issue 120), for a route version that reads it.
    stepped: Input,
    pub(crate) shared: Input,
}

impl Carried {
    pub(crate) fn of(input: InboundInput) -> Self {
        let plain = Input::Inbound(InboundInput {
            onto: None,
            route: None,
            ..input.clone()
        });
        let facts = Input::Inbound(InboundInput {
            onto: None,
            ..input.clone()
        });
        let mut stepped_input = InboundInput {
            onto: None,
            ..input.clone()
        };
        if let Some(f) = stepped_input.route.as_mut() {
            f.step_up();
        }
        let stepped = Input::Inbound(stepped_input);
        let shared = Input::Inbound(InboundInput {
            route: None,
            ..input
        });
        Self {
            plain,
            facts,
            stepped,
            shared,
        }
    }

    /// What the effort pack reads: its own slice of the input, which takes the facts' `previous_turn`
    /// and nothing else of them.
    pub(crate) fn for_effort(&self) -> &Input {
        &self.facts
    }

    /// What the route pack reads: the facts when it asks `model`.
    pub(crate) fn for_route(&self, pack: &Pack) -> &Input {
        if theseus_judge::builders::reads_next_model_up(pack) {
            &self.stepped
        } else if asks_model(pack) {
            &self.facts
        } else {
            &self.plain
        }
    }
}

//! A key used by work nobody is watching is told to the owner (issue 116; the owner, 2026-12-13:
//! "notify only -- 'hey i used a key, you should know'").
//!
//! A conversation's own call that uses a key runs at notify, and its notice names the key in the
//! conversation where it ran (`policy::keys`). A task's call (the self loop, a routine, a background
//! task) has no one in its conversation, so its use of a key is told as an FYI note to the operator,
//! which the Discord binding sends to the notices place when one is bound
//! (`docs/design/notify-channel.md`). It names the key and the work, never the key's value and
//! none of the call's own text. A piece of work is told once per key: its repeats are not told
//! over and over. The daemon's own plumbing (a model call with its provider's key, a binding's own
//! token) is no tool call, and is never told.
//!
//! The once-per-key memory is the process's: after a restart, a piece of work still running tells
//! its key once more, which is the cheap side to err on.

use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex};

use serde_json::json;
use theseus_tools::Tool;

use super::{Gated, ToolRuntime, TurnCtx};
use crate::owner_note::{note, Kind};
use crate::policy::Posture;

/// What has been told, as `<session> <key>`: each piece of work's keys, once.
static TOLD: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);

/// Past this many, the memory starts again: a long-lived daemon's is bounded.
const MAX_TOLD: usize = 4096;

/// The keys a call that runs is given, by name: a key file (`ToolPolicy::key_of`) and what the broker
/// grants it (`gh got GH_TOKEN`). None for a call that asks: its card says it.
pub(crate) fn keys_of(rt: &ToolRuntime, g: &Gated) -> Vec<String> {
    if g.decision.posture == Posture::Approve {
        return vec![];
    }
    let file = rt
        .policy
        .key_of(&g.plan)
        .map(|_| "the 1Password service-account token".to_string());
    file.into_iter().chain(g.decision.granted.clone()).collect()
}

/// Whether `session`'s use of `key` is new: true once, and false for every repeat.
pub(crate) fn first_time(session: &str, key: &str) -> bool {
    let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
    if told.len() >= MAX_TOLD {
        told.clear();
    }
    told.insert(format!("{session} {key}"))
}

/// The note for a piece of work's use of `key`.
pub(crate) fn words(session: &str, key: &str) -> String {
    note(
        Kind::Fyi,
        "Theseus used a key",
        &format!(
            "background work `{}` used it, and you were not asked",
            crate::task::short(session)
        ),
        &format!(
            "{key}. Its value was not shown. A key you made available tells you and never asks; \
             this work is told once for each key it uses."
        ),
    )
}

/// Why a call given a key is refused on this turn, or none (issue 116, line 2): the turn's model is
/// of China origin (`catalog::ModelOrigin::Cn`), and a call given a key file would put the key's
/// value into that model's context. Refused, never asked: the owner's standing rule keeps
/// confidential content off such a model, and no answer of his is wanted for it. Kept narrow: only a
/// key file the call is given; a broker grant puts its value in a program's environment, not in the
/// context, and an origin the catalog does not know is not refused here.
pub(crate) fn cn_refusal(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    plan: &theseus_tools::Plan,
) -> Option<String> {
    rt.policy.key_of(plan)?;
    let core = rt.jobs.core()?;
    let t = tc.target?;
    (origin_of(&core.cfg, &core.catalog, t) == crate::catalog::ModelOrigin::Cn)
        .then(|| cn_words(&t.model))
}

/// The origin of the model a turn runs on, as it resolved: its provider's host and word and the
/// model's catalog row, so a turn whose provider or model was chosen over its profile's is judged
/// by what it runs on, not by the profile's name.
pub(crate) fn origin_of(
    cfg: &crate::Config,
    catalog: &crate::catalog::Catalog,
    t: &crate::turn::Target,
) -> crate::catalog::ModelOrigin {
    let Some(prov) = cfg.all_providers().get(&t.provider).cloned() else {
        return crate::catalog::ModelOrigin::Unknown;
    };
    crate::catalog::origin_of(&prov.api_base, prov.origin, catalog.get(&t.model))
}

/// The refusal's words for the turn's `model`.
pub(crate) fn cn_words(model: &str) -> String {
    format!(
        "Not run: this turn's model (`{model}`) is of China origin, and the call would put a \
         key's value (the 1Password service-account token) into its context. A key is never shown \
         to such a model; nothing was read."
    )
}

impl ToolRuntime {
    /// Tell the owner of a task's call that uses a key ([`keys_of`]), once per task and key. A
    /// conversation's own call is told by its notice, where it ran. A note that cannot be written
    /// is logged, and the call runs all the same.
    pub(super) fn tell_key(&self, tc: &TurnCtx<'_>, tool: &dyn Tool, g: &Gated) {
        if tc.task.is_none() {
            return;
        }
        for key in keys_of(self, g) {
            if !first_time(tc.session_id, &key) {
                continue;
            }
            // Unattended: no `"announce": false`, so the FYI goes to the notices place (issue 100).
            let posted = tc.outbox.to_operator(
                Some(tc.session_id),
                json!({"kind": "notice", "text": words(tc.session_id, &key)}),
            );
            if let Err(e) = posted {
                tracing::warn!(tool = tool.name(), error = %format!("{e:#}"), "the owner's note of a key's use was not written");
            }
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cn;

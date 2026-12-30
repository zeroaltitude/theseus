//! The typed GitHub review acts (issue 92), so a loop through a review bot's comments is not a
//! card per shell line: `github.thread_reply`, `github.thread_resolve`, `github.thread_unresolve`,
//! `github.pr_comment` and `github.comment_delete` (the owner's own comments only). A merge, a
//! force-push, a branch delete and a dismissed review have no inverse and are not here: they stay
//! shell commands under today's approval. The design: `docs/design/github-acts.md`.
//!
//! - **The daemon acts, with the token it holds** (`[github] token_secret`): it calls GitHub's
//!   GraphQL API itself ([`api`]); no job is started and no job is handed the token. Every text
//!   the acts return is scrubbed of the board's secret values, and marked outside text.
//! - **Only where the owner says**: `[github.acts] repos` (empty by default: no tool is
//!   registered, so none is offered). A repository not listed is refused at the gate ([`refusal`]).
//! - **Only the owner's own turns, and the tasks he started**: a private place, no other
//!   participant's turn, no agent's input, and a task only when its origin is the owner's.
//! - **Each act carries its inverse**: the undo pack is not asked, code says `reversible`
//!   ([`undo_verdict`]); the `github.acted` row records the inverse call, and the result offers it.
//! - **Each call asks, unless granted** ([`grant`]): the card's second button allows one
//!   repository's pull requests by one author, in that conversation or task only, for
//!   [`grant::TTL_HOURS`] hours. A `[policy.tools]` line the owner writes for an act decides instead.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use theseus_tools::Tool;

use crate::config::Config;
use crate::judge::undo::{Says, UndoVerdict};
use crate::places::PlaceClass;
use crate::scrub::Scrubber;
use crate::secrets::SecretBoard;
use crate::toolrun::TurnCtx;

pub mod api;
pub mod grant;
pub mod read;
pub mod run;
pub mod tool;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_card;
#[cfg(test)]
mod tests_core;
#[cfg(test)]
mod tests_grant;
#[cfg(test)]
mod tests_owner_refusal;
#[cfg(test)]
mod tests_unseen;

pub const REPLY: &str = "github.thread_reply";
pub const RESOLVE: &str = "github.thread_resolve";
pub const UNRESOLVE: &str = "github.thread_unresolve";
pub const COMMENT: &str = "github.pr_comment";
pub const DELETE: &str = "github.comment_delete";
/// The one read, offered with the acts ([`read`]).
pub const READ: &str = "github.read";

/// The acts' names, for the config's check of `[policy.tools]`.
pub const NAMES: [&str; 5] = [REPLY, RESOLVE, UNRESOLVE, COMMENT, DELETE];

/// Whether `tool` is one of the acts.
pub fn is_act(tool: &str) -> bool {
    NAMES.contains(&tool)
}

/// Why a yes typed or spoken in words does not approve an act's card.
pub const BY_PRESS: &str =
    "a GitHub act speaks as the owner's account, so it is allowed by his own \
     press of Approve, or from his own terminal or the web UI: a yes in words does not count";

/// The judgment code gives every act: the undo pack is not asked.
pub const JUDGMENT: &str = "code:github-acts";

/// The undo pack's verdict for an act, decided by code: each act's inverse is another act
/// (`run::Done::inverse`), so nothing it does is beyond recall. None for any other tool.
pub fn undo_verdict(tool: &str) -> Option<UndoVerdict> {
    is_act(tool).then(|| UndoVerdict {
        judgment: JUDGMENT.into(),
        says: Says::Reversible,
        shape: None,
        sends: None,
        p: 1.0,
        floored: false,
    })
}

/// GitHub's API, when no stand-in is named.
pub const API: &str = "https://api.github.com";

/// The configured acts: built with the tool runtime when `[github.acts] repos` names one, and
/// inert until a call.
pub struct Acts {
    /// Lower case, as GitHub compares them.
    pub(crate) repos: Vec<String>,
    pub(crate) endpoint: String,
    pub(crate) token_secret: String,
    pub(crate) board: Arc<SecretBoard>,
    pub(crate) scrubber: Arc<Scrubber>,
    pub(crate) http: reqwest::Client,
    /// A pull request's author, by repository and number: asked once, at the gate.
    pub(crate) authors: Mutex<HashMap<(String, u64), String>>,
    pub grants: grant::Board,
}

/// The acts, when the config names a repository and tools are on; None otherwise.
pub fn build(
    cfg: &Config,
    board: &Arc<SecretBoard>,
    scrubber: &Arc<Scrubber>,
    enabled: bool,
) -> Option<Arc<Acts>> {
    let a = &cfg.github.acts;
    if !enabled || a.repos.is_empty() {
        return None;
    }
    let mut http = reqwest::Client::builder()
        .user_agent(format!("theseus/{}", crate::VERSION))
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none());
    // A loopback stand-in is reached directly, whatever proxy the environment names.
    if a.endpoint.is_some() {
        http = http.no_proxy();
    }
    let http = http.build().ok()?;
    Some(Arc::new(Acts {
        repos: a.repos.iter().map(|r| r.to_ascii_lowercase()).collect(),
        endpoint: a.endpoint.clone().unwrap_or_else(|| API.into()),
        token_secret: cfg.github.token_secret.clone(),
        board: board.clone(),
        scrubber: scrubber.clone(),
        http,
        authors: Mutex::default(),
        grants: grant::Board::default(),
    }))
}

impl Acts {
    /// The read and the five acts, each holding the acts.
    pub fn tools(self: &Arc<Self>) -> Vec<Arc<dyn Tool>> {
        let read = Arc::new(read::Read(self.clone())) as Arc<dyn Tool>;
        std::iter::once(read)
            .chain(
                (tool::Kind::ALL.iter())
                    .map(|k| Arc::new(tool::Act::new(*k, self.clone())) as Arc<dyn Tool>),
            )
            .collect()
    }

    /// Whether `repo` is in `[github.acts] repos`.
    pub fn listed(&self, repo: &str) -> bool {
        self.repos.contains(&repo.to_ascii_lowercase())
    }

    /// `text` with every secret value Theseus holds put out of it.
    pub(crate) fn clean(&self, text: &str) -> String {
        self.scrubber.scrub(text).0
    }
}

/// The repository and pull request an act's input names, read loosely: the plan checks them.
pub fn target(input: &Value) -> Option<(String, u64)> {
    let repo = input.get("repo")?.as_str()?.to_ascii_lowercase();
    let pr = input.get("pr")?.as_u64()?;
    Some((repo, pr))
}

/// Why this turn may not call `tool`, or none: always none for any other tool. For an act, a repository not
/// in `[github.acts] repos`; then the owner's wall: a private place, no agent's input, no other
/// participant's turn, the owner's principal, and in a task only one he started.
pub fn refusal(
    acts: Option<&Arc<Acts>>,
    tc: &TurnCtx<'_>,
    tool: &str,
    input: &Value,
) -> Option<String> {
    if !is_act(tool) && tool != READ {
        return None;
    }
    let Some(acts) = acts else {
        return Some(format!("{tool}{NOT_OFFERED}"));
    };
    let repo = input.get("repo").and_then(Value::as_str).unwrap_or("");
    if is_act(tool) && !acts.listed(repo) {
        return Some(format!(
            "{tool}{NOT_LISTED}, and {repo:?} is not one: nothing was sent. Only the owner adds \
             one, in his settings"
        ));
    }
    wall(tc).map(|why| format!("{tool}{OWNERS}{why}; nothing was sent"))
}

/// What [`refusal`]'s words say after the act's name, one per reason: no repository is listed,
/// this one is not, or the owner's wall. [`is_refusal`] reads the same consts, so a reword of the
/// words cannot leave the check behind.
const NOT_OFFERED: &str = " is not offered: [github.acts] repos names no repository";
const NOT_LISTED: &str = " acts only in the repositories [github.acts] repos names";
const OWNERS: &str = " is the owner's own act: ";

/// Whether `why` is [`refusal`]'s: an act refused because it is the owner's own (his wall, or a
/// repository he has not listed). The gate's record names it so (`policy::modes::refusal_reason`),
/// and not as the place rule's: a task he did not start is refused in a private place.
pub fn is_refusal(why: &str) -> bool {
    NAMES.iter().chain([&READ]).any(|n| {
        why.strip_prefix(n).is_some_and(|rest| {
            [NOT_OFFERED, NOT_LISTED, OWNERS]
                .iter()
                .any(|l| rest.starts_with(l))
        })
    })
}

/// The owner's wall, in words the model reads.
fn wall(tc: &TurnCtx<'_>) -> Option<&'static str> {
    if tc.class != PlaceClass::Private {
        return Some("it is offered only in a private place");
    }
    let kept = tc
        .store
        .get_meta::<String>(&crate::rpc::agent_input_key(tc.session_id))
        .ok()
        .flatten();
    if tc.sink.agent.is_some() || kept.is_some() {
        return Some("this message came through a process that is not his own hand");
    }
    if tc.others_turn() {
        return Some("this turn is another participant's (a guest's, a bot's or a job's)");
    }
    // A session record that cannot be read is read as a task's, as the settings' wall reads it.
    let task = tc.task.is_some()
        || !matches!(
            tc.store.get_session::<crate::session::SessionRecord>(tc.session_id),
            Ok(Some(s)) if s.task.is_none()
        );
    match task {
        true => task_wall(tc),
        false => owner_session(tc),
    }
}

/// Outside a task: the owner's own conversation, in a place only he writes in.
fn owner_session(tc: &TurnCtx<'_>) -> Option<&'static str> {
    let place = tc.outbox.try_target(tc.session_id).ok().flatten();
    if !crate::owner_words::owner_alone(tc.class, place.as_deref()) {
        return Some("this place is shared with others");
    }
    let principal = tc
        .kernel
        .execution(tc.execution_id)
        .ok()
        .flatten()
        .map(|e| e.authority.principal);
    (principal.as_deref() != Some(crate::turn::OPERATOR))
        .then_some("this session belongs to a job, the self loop or a connected client")
}

/// A task: one the owner started (its origin is not self-started), and his principal's.
fn task_wall(tc: &TurnCtx<'_>) -> Option<&'static str> {
    let id = crate::task_graph::of_session(tc.session_id);
    match crate::task_graph::get(tc.store, &id) {
        Ok(Some(t)) if !t.origin.self_started && t.origin.principal == crate::turn::OPERATOR => {
            None
        }
        _ => Some("this task was not started from the owner's own turn"),
    }
}

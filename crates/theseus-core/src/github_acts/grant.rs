//! The acts' narrow grant (issue 92): so a loop through a review bot's comments asks once, not
//! once per call.
//!
//! - **What it covers**: the four acts that post or resolve (since issue 98 a deletion is another kind of
//!   call, and asks each time), and nothing else (no shell line, no other tool); in one
//!   repository; on pull requests one author opened; in the one conversation or task whose card
//!   the owner pressed (a task it starts is another session, and gets nothing); until
//!   [`TTL_HOURS`] hours after the press. A restart forgets every grant: the next call asks.
//! - **Who makes it**: only the owner's own press of the card's second button
//!   (`theseus_protocol::grants::KIND_GITHUB`), from his DM, his terminal or the web UI, never an
//!   agent's process (`rpc/grants.rs`, `confirm_github`). The daemon offers the pattern itself and takes an answer only
//!   when it echoes it, so no client, task or model can name a wider one; nothing else writes
//!   the board.
//! - **What it lowers**: a call only the acts' own ask would make wait ([`gate`]) runs at
//!   `notify` instead. It never lowers the floor, a place's ceiling, a tightening, a granted
//!   secret, a session the `injection` flag marks, or a `[policy.tools]` line the owner wrote.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;
use theseus_protocol::grants::GrantOffer;
use theseus_tools::{Plan, Tool};

use super::is_act;
use crate::policy::{Decision, Notice, Posture};
use crate::toolrun::order::At;
use crate::toolrun::ToolRuntime;

/// How long a grant lasts, in hours.
pub const TTL_HOURS: u64 = 8;

/// Why an act's call waits, in its reason: what every card of the acts says. The offer is made
/// only on a card whose reason holds it, so a call the floor or a place made wait offers none.
pub const ASKS: &str = "a GitHub act waits for the owner's press, or a grant";

/// A notice's `setting` begins so.
pub const SETTING: &str = "ran under the GitHub grant: ";

/// One grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// `grt_...`: what `grants.end` takes (issue 98).
    pub id: String,
    pub repo: String,
    pub author: String,
    pub until_ms: u64,
}

impl Grant {
    /// A grant for `repo`'s pull requests by `author`, until `until_ms`, with a fresh id.
    pub fn new(repo: &str, author: &str, until_ms: u64) -> Self {
        Self {
            id: format!("grt_{}", uuid::Uuid::now_v7().simple()),
            repo: repo.to_string(),
            author: author.to_string(),
            until_ms,
        }
    }

    /// The grant in words: `example/repo, pull requests by octo-bot`.
    pub fn words(&self) -> String {
        format!("{}, pull requests by {}", self.repo, self.author)
    }
}

/// The grants, by session: in memory only.
#[derive(Default)]
pub struct Board {
    by_session: Mutex<HashMap<String, Vec<Grant>>>,
}

impl Board {
    /// The owner's press made one. Only `rpc/grants.rs` and tests call this.
    pub(crate) fn add(&self, session: &str, g: Grant) {
        let mut all = self.by_session.lock().unwrap();
        let v = all.entry(session.to_string()).or_default();
        v.retain(|o| !(o.repo == g.repo && o.author == g.author));
        v.push(g);
    }

    /// Take back what [`Self::add`] put, when the press it was for did not go through.
    pub(crate) fn remove(&self, session: &str, repo: &str, author: &str) {
        if let Some(v) = self.by_session.lock().unwrap().get_mut(session) {
            v.retain(|g| !(g.repo == repo && g.author == author));
        }
    }

    /// Every grant standing at `now_ms`, with its session (issue 98's `grants.list`).
    pub fn all(&self, now_ms: u64) -> Vec<(String, Grant)> {
        let mut all = self.by_session.lock().unwrap();
        all.retain(|_, v| {
            v.retain(|g| g.until_ms > now_ms);
            !v.is_empty()
        });
        all.iter()
            .flat_map(|(s, v)| v.iter().map(move |g| (s.clone(), g.clone())))
            .collect()
    }

    /// End the grant `id` (issue 98's `grants.end`): its session and the grant, or none when none such stands.
    pub fn end(&self, id: &str) -> Option<(String, Grant)> {
        let mut all = self.by_session.lock().unwrap();
        for (s, v) in all.iter_mut() {
            if let Some(at) = v.iter().position(|g| g.id == id) {
                return Some((s.clone(), v.remove(at)));
            }
        }
        None
    }

    /// The grant of `session` that covers an act on `repo`'s pull request by `author` at `now_ms`.
    pub fn cover(&self, session: &str, repo: &str, author: &str, now_ms: u64) -> Option<Grant> {
        let mut all = self.by_session.lock().unwrap();
        let v = all.get_mut(session)?;
        v.retain(|g| g.until_ms > now_ms);
        v.iter()
            .find(|g| g.repo == repo.to_ascii_lowercase() && g.author.eq_ignore_ascii_case(author))
            .cloned()
    }
}

/// The offer a card of an act makes: one repository, the pull request's author, this session.
pub fn offer(repo: &str, author: &str) -> GrantOffer {
    GrantOffer::github(&repo.to_ascii_lowercase(), author, TTL_HOURS)
}

/// The offer a card for `tool`'s call makes: only an act's, only when its own ask made the card
/// wait (not the floor or a place), only for a listed repository, and only once the gate has
/// read the pull request's author.
pub fn offer_for(
    acts: &super::Acts,
    tool: &str,
    input: &Value,
    approve: bool,
    floor: bool,
    reason: &str,
) -> Option<GrantOffer> {
    if !is_act(tool) || tool == super::DELETE || !approve || floor || !reason.contains(ASKS) {
        return None;
    }
    let (repo, pr) = super::target(input)?;
    if !acts.listed(&repo) {
        return None;
    }
    Some(offer(&repo, &acts.known_author(&repo, pr)?))
}

/// The repository and author an offer's pattern names.
pub fn of_pattern(pattern: &str) -> Option<(String, String)> {
    let (repo, author) = pattern.split_once(" by ")?;
    Some((repo.to_string(), author.to_string()))
}

impl ToolRuntime {
    /// Before the order, for an act's call: its pull request's author, asked of GitHub once and
    /// kept, so the order's layer ([`gate`]) and the card's offer can name it. Only for a listed
    /// repository on a call the wall lets through; a failure leaves it unknown, and the call asks.
    pub(crate) async fn github_author(
        &self,
        tc: &crate::toolrun::TurnCtx<'_>,
        tool: &dyn Tool,
        input: &Value,
    ) {
        let Some(acts) = self.github.as_ref() else {
            return;
        };
        if !is_act(tool.name()) || super::refusal(Some(acts), tc, tool.name(), input).is_some() {
            return;
        }
        let Some((repo, pr)) = super::target(input) else {
            return;
        };
        if let Err(e) = acts.author(&repo, pr).await {
            tracing::warn!(error = %e.message, "a pull request's author was not read for an act");
        }
    }
}

/// The grant of the call's session that covers an act's call, in words: its repository, and the
/// author the gate read for its pull request. None with no session (`policy.explain`'s probe).
fn covering(rt: &ToolRuntime, at: &At<'_>, input: &Value) -> Option<String> {
    let acts = rt.github.as_ref()?;
    let (repo, pr) = super::target(input)?;
    let author = acts.known_author(&repo, pr)?;
    let now = theseus_protocol::now_unix_ms();
    acts.grants
        .cover(at.session?, &repo, &author, now)
        .map(|g| g.words())
}

/// The gate's layer for an act (see the module's doc): it asks, unless the session's grant
/// covers the call and nothing but this layer asked. `d` is the decision after the routine's
/// layer. Any other tool's decision is as it was, and so is an act's that `[policy.tools]` names.
pub(crate) fn gate(
    rt: &ToolRuntime,
    at: &At<'_>,
    tool: &dyn Tool,
    plan: &Plan,
    input: &Value,
    l1: bool,
    d: Decision,
) -> Decision {
    let name = tool.name();
    if !is_act(name) || rt.policy.tools.contains_key(name) {
        return d;
    }
    // A deletion is another kind of call than a post (issue 98): no grant covers it, and its card offers none.
    let covers = name != super::DELETE;
    let other_asked = l1
        || d.floor
        || d.granted.is_some()
        || at.place.ceiling.is_some()
        || rt.tightened.get(name).is_some()
        || !rt.policy.posture_only(tool, plan)
        || flagged(at);
    if other_asked && d.posture == Posture::Approve {
        return d;
    }
    match (!other_asked && covers)
        .then(|| covering(rt, at, input))
        .flatten()
    {
        Some(words) => {
            let rule = format!("{name} — notify ({SETTING}{words})");
            Decision {
                notify: Some(Notice {
                    kind: "notify".into(),
                    setting: format!("{SETTING}{words}"),
                    rule: rule.clone(),
                }),
                outside: d.outside,
                own_text: d.own_text,
                ..Decision::new(Posture::Notify, rule)
            }
        }
        None => Decision {
            outside: d.outside,
            own_text: d.own_text,
            granted: d.granted,
            floor: d.floor,
            ..Decision::new(
                Posture::Approve,
                format!("{}: {name} — approve ({ASKS})", plan.summary),
            )
        },
    }
}

/// Whether the session carries the `injection` flag: a grant does not cover its calls.
fn flagged(at: &At<'_>) -> bool {
    at.session.is_some() && (at.labels)().is_some_and(|f| f.has(crate::content::Flag::Injection))
}

//! What comes next, asked (issue 157): `project.next` (what is open, what is next, what is late), what a list carries beside
//! the records (`Core::beside`), and how a task's links stand where they live (`project.links`). Reads: they change nothing.
//! The order is `project::next`'s, and how a task stands `project::stage`'s: neither is worked out here.

use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Value};
use theseus_protocol::next::{NextAsk, NextOf, NextParams, NextResult, NextRow};
use theseus_protocol::plan::{PlanMore, PlanName, PlanPlace, INBOX, INBOX_NAME};
use theseus_protocol::plan_more::{LinkState, LinksParams, LinksResult, PlanLink};
use theseus_protocol::stage::{TaskStage, ToDo, Why};
use theseus_protocol::tasks::TaskRecord;
use theseus_protocol::work::shelf::Shelf;

use super::server::RpcFailure;
use super::Core;
use crate::project::more::Beside;
use crate::project::{next, stage::Tree};
use crate::task_graph as graph;

/// The most tasks an answer lists where nobody says how many.
const LISTED: usize = 20;
const MOST: usize = 200;
/// For how long a link's state is what was asked last.
const FRESH_MS: u64 = 60_000;

/// What stands in a list beside the records: what each has, the order of the open ones, and which of them are late.
#[derive(Debug, Default)]
pub(crate) struct Listed {
    pub more: BTreeMap<String, PlanMore>,
    pub next: Vec<String>,
    pub late: Vec<String>,
}

impl Core {
    /// What a list of `records` carries beside them; `kept` says which it shows.
    pub(crate) fn beside(
        &self,
        records: &[TaskRecord],
        kept: &dyn Fn(&str) -> bool,
    ) -> anyhow::Result<Listed> {
        let beside = Beside::read(&self.store)?;
        let mut order = next::ordered(records, &beside, None);
        order.retain(|id| kept(id));
        Ok(Listed {
            more: (records.iter().filter(|t| kept(&t.id)))
                .filter_map(|t| Some((t.id.clone(), beside.of(&t.id)?.clone())))
                .collect(),
            late: next::late_of(records, &order, self.kernel.now_ms()),
            next: order,
        })
    }

    /// Whether `t` can be begun now, by whoever does it: nothing holds it, its start has come, nobody is at it, it is not
    /// Theseus's already, and no part of it is open, which would come first.
    fn can_begin(
        &self,
        why: &Why,
        t: &TaskRecord,
        (all, beside): (&[TaskRecord], &Beside),
    ) -> bool {
        let start = beside.of(&t.id).and_then(|m| m.start_at_ms);
        let begun = start.is_none_or(|s| s <= self.kernel.now_ms());
        let free = matches!(
            why,
            Why::His | Why::DatePassed(_) | Why::Unsaid | Why::Turn(_) | Why::AsksFirst(_)
        );
        free && begun && !Self::open_parts(all, t) && ToDo::of(&t.owner) != ToDo::Theseus
    }

    /// The task that comes next in `project`: the first of its order that can be begun now.
    pub(crate) fn next_in(&self, all: &[TaskRecord], project: &str) -> Option<PlanName> {
        let beside = Beside::read(&self.store).ok()?;
        let tree = Tree::of(all);
        let ids = next::ordered(all, &beside, Some(project));
        self.with_reads(|r| {
            ids.iter().find_map(|id| {
                let t = all.iter().find(|t| t.id == *id)?;
                let kept = crate::project::doing::get(&self.store, id).ok().flatten();
                let why = r.why(&tree, t, kept.as_ref());
                self.can_begin(&why, t, (all, &beside)).then(|| PlanName {
                    id: t.id.clone(),
                    title: t.title.clone(),
                })
            })
        })
    }

    fn open_parts(all: &[TaskRecord], t: &TaskRecord) -> bool {
        (graph::children(all, &t.id).iter()).any(|c| c.session.is_none() && !c.state.is_closed())
    }

    /// `project.next`.
    pub fn project_next(&self, p: &NextParams) -> Result<NextResult, RpcFailure> {
        let _plan = self.store.lock_task(crate::project::acts::LOCK);
        let all = graph::all_shown(&self.store, &self.kernel)?;
        let place = match p.project.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(n) if n.eq_ignore_ascii_case(INBOX_NAME) || n == INBOX => Some(INBOX.to_string()),
            Some(n) => Some(super::project_items::project_by(&all, n)?.id.clone()),
        };
        let beside = Beside::read(&self.store)?;
        let (shelves, stages) = self.record_shelves(&all, &[]);
        let by: HashMap<&str, &TaskRecord> = all.iter().map(|t| (t.id.as_str(), t)).collect();
        let get = |id: &str| by.get(id).copied();
        let tree = Tree::of(&all);
        let now = self.kernel.now_ms();
        let asked = |t: &TaskRecord| match p.ask {
            NextAsk::Open => true,
            NextAsk::Late => next::late(t, now),
            NextAsk::Next => {
                let kept = crate::project::doing::get(&self.store, &t.id)
                    .ok()
                    .flatten();
                let why = self.with_reads(|r| r.why(&tree, t, kept.as_ref()));
                self.can_begin(&why, t, (&all, &beside))
            }
        };
        let row = |t: &TaskRecord, stage: TaskStage| NextRow {
            id: t.id.clone(),
            title: t.title.clone(),
            place: PlanPlace::of(&get, t, shelves.get(&t.id).copied()),
            stage,
            priority: beside.of(&t.id).and_then(|m| m.priority),
            version: t.version,
            due_at_ms: t.due_at_ms,
            due: t.due_at_ms.map(|d| crate::project::stage::at(d, now)),
            late: next::late(t, now),
            nobodys: ToDo::of(&t.owner) == ToDo::Unsaid,
        };
        // What an agent keeps for itself is in no answer of his.
        let shown = |id: &String| shelves.get(id).is_some_and(|s| *s != Shelf::Agents);
        let mut rows: Vec<NextRow> = next::ordered(&all, &beside, place.as_deref())
            .iter()
            .filter(|id| shown(id))
            .filter_map(|id| get(id))
            .filter(|t| asked(t))
            .filter_map(|t| Some(row(t, stages.get(&t.id)?.clone())))
            .collect();
        let most = p.limit.map_or(LISTED, |n| (n as usize).clamp(1, MOST));
        let more = rows.len().saturating_sub(most) as u32;
        rows.truncate(most);
        let of = place.as_deref().filter(|p| *p != INBOX).and_then(get);
        Ok(NextResult {
            ask: p.ask,
            project: of.map(|t| NextOf {
                id: t.id.clone(),
                title: t.title.clone(),
                version: t.version,
            }),
            rows,
            more,
        })
    }

    /// `project.links`: how each link of a task stands now, asked where it lives. What is kept of it is a minute old at most,
    /// in memory, and is never written down.
    pub async fn project_links(&self, p: &LinksParams) -> Result<LinksResult, RpcFailure> {
        let links = {
            let all = graph::all(&self.store)?;
            let t = graph::resolve(&all, &p.id)
                .map_err(|e| RpcFailure::new(theseus_protocol::error_code::NOT_FOUND, e))?;
            crate::project::more::get(&self.store, &t.id)?.links
        };
        let mut out = Vec::new();
        for l in &links {
            out.push(self.link_state(l).await);
        }
        Ok(LinksResult { links: out })
    }

    async fn link_state(&self, l: &PlanLink) -> LinkState {
        let plain = LinkState {
            url: l.url.clone(),
            title: l.title.clone(),
            ..LinkState::default()
        };
        // Of any other address nothing is asked: it is a link, and opens where he presses it.
        let Some((owner, name, number)) = github_work(&l.url) else {
            return plain;
        };
        let now = self.kernel.now_ms();
        let kept = |m: &HashMap<String, (u64, LinkState)>| {
            let (at, s) = m.get(&l.url)?;
            (at + FRESH_MS > now).then(|| s.clone())
        };
        if let Some(s) = kept(&self.links.lock().unwrap_or_else(|e| e.into_inner())) {
            return LinkState {
                title: plain.title.or(s.title.clone()),
                ..s
            };
        }
        let cannot = |why: &str| LinkState {
            why_not: Some(why.to_string()),
            ..plain.clone()
        };
        let Some(acts) = self.runner.tools.github.clone() else {
            return cannot("Theseus has no access to GitHub here ([github])");
        };
        let asked = acts
            .graphql(ASK, json!({"owner": owner, "name": name, "number": number}))
            .await;
        let state = match asked {
            Ok(v) => match read(&v) {
                Some((title, state)) => LinkState {
                    title: Some(title),
                    state: Some(state.to_string()),
                    ..plain.clone()
                },
                None => return cannot("GitHub knows no such issue or pull request"),
            },
            Err(f) => return cannot(crate::scrub::safe::head(&f.message, 200).0),
        };
        let mut all = self.links.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|_, (at, _)| *at + FRESH_MS > now);
        all.insert(l.url.clone(), (now, state.clone()));
        LinkState {
            title: plain.title.or(state.title),
            ..state
        }
    }
}

const ASK: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){\
    issueOrPullRequest(number:$number){__typename ... on Issue{title state} ... on PullRequest{title state isDraft}}}}";

/// The title and how it stands: `open`, `closed`, `merged`, `draft`.
fn read(v: &Value) -> Option<(String, &'static str)> {
    let i = v.get("repository")?.get("issueOrPullRequest")?;
    let title = i.get("title")?.as_str()?;
    let draft = i.get("isDraft").and_then(Value::as_bool) == Some(true);
    let state = match i.get("state")?.as_str()? {
        "OPEN" if draft => "draft",
        "OPEN" => "open",
        "MERGED" => "merged",
        "CLOSED" => "closed",
        _ => return None,
    };
    Some((crate::scrub::safe::head(title, 200).0.to_string(), state))
}

/// The repository and the number of an issue or a pull request on GitHub, from its address; none for any other address.
fn github_work(url: &str) -> Option<(&str, &str, u64)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let rest = rest.split(['?', '#']).next()?;
    let mut parts = rest.split('/');
    let (owner, name, kind, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let word = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && (s.chars()).all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let of_work = matches!(kind, "issues" | "pull") && word(owner) && word(name);
    of_work.then_some(())?;
    Some((owner, name, number.parse().ok().filter(|n| *n > 0)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only an issue or a pull request on GitHub is asked about, by its repository and number.
    #[test]
    fn a_link_to_work_on_github_is_known_by_its_address() {
        let at = "https://github.com/harbour/survey/issues/12#issuecomment-3";
        assert_eq!(github_work(at), Some(("harbour", "survey", 12)));
        assert_eq!(
            github_work("https://github.com/harbour/survey/pull/7/files?w=1"),
            Some(("harbour", "survey", 7))
        );
        for other in [
            "https://github.com/harbour/survey",
            "https://github.com/harbour/survey/issues",
            "https://github.com/harbour/survey/issues/new",
            "https://github.com.evil.example/harbour/survey/issues/1",
            "http://github.com/harbour/survey/issues/1",
            "https://github.com/har%20bour/survey/issues/1",
        ] {
            assert_eq!(github_work(other), None, "{other}");
        }
    }

    #[test]
    fn a_state_is_one_of_four_words() {
        let of = |state: &str, draft: bool| {
            read(
                &json!({"repository": {"issueOrPullRequest": {"title": "Chart", "state": state, "isDraft": draft}}}),
            )
        };
        assert_eq!(of("OPEN", false), Some(("Chart".into(), "open")));
        assert_eq!(of("OPEN", true), Some(("Chart".into(), "draft")));
        assert_eq!(of("MERGED", false), Some(("Chart".into(), "merged")));
        assert_eq!(
            read(&json!({"repository": {"issueOrPullRequest": null}})),
            None
        );
    }
}

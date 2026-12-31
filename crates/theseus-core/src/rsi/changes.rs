//! The changes that a merge or an install brings in, as its card lists them: each by the name of the task it was made for,
//! with a line on what it does; one that no task is known for, by its commit's own subject.
//!
//! What is listed is read from git alone ([`between`]): a branch that was merged counts as one change, a branch that only
//! joins others counts as those, and a commit made straight on it is one of its own. A commit's task is the one that a join's
//! row, or a task's own evidence, names it for; else the one whose report named it first ([`Core::changes_in`]), for whoever
//! built a change reports it before anyone who reviews it or puts it together with others. That last is a reading of words and
//! can be wrong, so it only ever names a change: which changes there are, and that none is missing, is git's.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use theseus_protocol::tasks::{TaskKind, TaskRecord};

use super::tree::Place;
use crate::rpc::Core;

/// How a list's heading ends: a surface that shows a part of it finds it by this ([`listed`]).
pub const LISTED: &str = " changes):";
/// How each of its lines begins.
pub const ITEM: &str = "- ";
/// The most a list names; it says how many it leaves out.
const MOST: usize = 100;
/// The most characters of a name and of a line.
const NAME: usize = 160;
const LINE: usize = 200;
/// The most commits that are read.
const COMMITS: usize = 5_000;

/// One change, as a card lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brought {
    pub name: String,
    /// What it does, or empty where nothing says more than its name.
    pub does: String,
}

/// A commit, as git's log has it.
#[derive(Debug, Clone, Default)]
struct Commit {
    id: String,
    parents: Vec<String>,
    at_ms: u64,
    subject: String,
    body: String,
}

/// One change: its commits, oldest first, and the merge that brought them, if one did.
#[derive(Debug, Clone, Default)]
struct Group {
    merge: Option<Commit>,
    commits: Vec<Commit>,
}

/// `s` on one line, with nothing in it that does not show, in at most `most` characters: cut at a word.
fn line_of(s: &str, most: usize) -> String {
    let shows = |c: &char| !super::join::takes::look::shows_not(*c);
    let words: Vec<String> = s
        .split_whitespace()
        .map(|w| w.chars().filter(shows).collect())
        .collect();
    let s = words.join(" ");
    match crate::scrub::safe::head(s.trim(), most) {
        (kept, true) => {
            let at = kept.rfind(' ').unwrap_or(kept.len());
            format!("{}…", kept[..at].trim_end())
        }
        (kept, false) => kept.to_string(),
    }
}

/// The first sentence of a commit's own text, without the lines that name who wrote it.
fn first_sentence(body: &str) -> String {
    let para = body.trim().split("\n\n").next().unwrap_or_default();
    let trailer = para
        .split_once(": ")
        .is_some_and(|(k, _)| k.contains('-') && !k.contains(' '))
        || para.starts_with("Keel: ");
    if trailer {
        return String::new();
    }
    let one = line_of(para, 2_000);
    let end = one.find(". ").map_or(one.len(), |i| i + 1);
    line_of(&one[..end], LINE)
}

/// What a merge's subject says beyond that it is a merge: nothing, for one git worded.
fn merged_words(subject: &str) -> Option<String> {
    let rest = subject.strip_prefix("Merge")?;
    let (head, said) = rest.split_once(": ")?;
    let own = head.is_empty() || !head.trim_start().starts_with("branch");
    (own && !said.trim().is_empty()).then(|| said.trim().to_string())
}

impl Group {
    /// The change in its commits' own words.
    fn words(&self) -> String {
        let by_merge = self.merge.as_ref().and_then(|m| merged_words(&m.subject));
        by_merge.unwrap_or_else(|| {
            let first = self.commits.first().or(self.merge.as_ref());
            first.map_or_else(String::new, |c| c.subject.clone())
        })
    }

    /// The change by no task: its words, and the first sentence of its text.
    fn by_words(&self) -> Brought {
        let bodies = self.merge.iter().chain(&self.commits);
        let does = bodies.map(|c| first_sentence(&c.body));
        Brought {
            name: line_of(&self.words(), NAME),
            does: does.into_iter().find(|s| !s.is_empty()).unwrap_or_default(),
        }
    }

    fn ids(&self) -> impl Iterator<Item = &Commit> {
        self.commits.iter().chain(&self.merge)
    }
}

/// The commits `to` holds and `from` does not.
struct Log {
    by_id: BTreeMap<String, Commit>,
}

impl Log {
    fn read(p: &Place, from: &str, to: &str) -> Result<Self> {
        let most = format!("--max-count={COMMITS}");
        let format = "--format=%H%x1f%P%x1f%ct%x1f%s%x1f%b%x1e";
        let not = format!("^{from}");
        let out = p.git_ok(&p.repo, &["log", &most, format, to, &not, "--"])?;
        let commit = |r: &str| -> Option<Commit> {
            let mut f = r.trim_start().splitn(5, '\u{1f}');
            Some(Commit {
                id: f.next().filter(|s| !s.is_empty())?.to_string(),
                parents: f.next()?.split(' ').map(str::to_string).collect(),
                at_ms: f.next()?.parse::<u64>().ok()?.saturating_mul(1000),
                subject: f.next()?.to_string(),
                body: f.next().unwrap_or_default().trim().to_string(),
            })
        };
        let all = out.split('\u{1e}').filter_map(commit);
        Ok(Self {
            by_id: all.map(|c| (c.id.clone(), c)).collect(),
        })
    }

    /// Everything of it that `id` holds.
    fn held(&self, id: &str) -> BTreeSet<String> {
        let (mut seen, mut next) = (BTreeSet::new(), vec![id.to_string()]);
        while let Some(id) = next.pop() {
            if let Some(c) = self.by_id.get(&id) {
                if seen.insert(id) {
                    next.extend(c.parents.iter().cloned());
                }
            }
        }
        seen
    }

    /// The line of first parents down from `to`, oldest first, without `not`.
    fn line(&self, to: &str, not: &BTreeSet<String>) -> Vec<&Commit> {
        let mut out = vec![];
        let mut at = to;
        while let Some(c) = self.by_id.get(at).filter(|c| !not.contains(&c.id)) {
            out.push(c);
            at = c.parents.first().map_or("", String::as_str);
        }
        out.reverse();
        out
    }

    /// The changes on the line down from `to`, without `not`.
    fn groups(&self, to: &str, not: &BTreeSet<String>, out: &mut Vec<Group>) {
        for c in self.line(to, not) {
            if c.parents.len() < 2 {
                out.push(Group {
                    merge: None,
                    commits: vec![c.clone()],
                });
                continue;
            }
            let mut before = self.held(&c.parents[0]);
            before.extend(not.iter().cloned());
            for joined in &c.parents[1..] {
                let own = self.line(joined, &before);
                // It joins others, where one of its own commits brought in something it did not have.
                let joins = own.iter().any(|m| {
                    m.parents.len() > 1 && {
                        let mut had = self.held(&m.parents[0]);
                        had.extend(before.iter().cloned());
                        let brings = |p: &String| self.by_id.contains_key(p) && !had.contains(p);
                        m.parents[1..].iter().any(brings)
                    }
                });
                match (own.is_empty(), joins) {
                    // The main it started from, or what it had already.
                    (true, _) => {}
                    (false, true) => self.groups(joined, &before, out),
                    (false, false) => out.push(Group {
                        merge: Some(c.clone()),
                        commits: own.into_iter().cloned().collect(),
                    }),
                }
                before.extend(self.held(joined));
            }
        }
    }
}

/// The changes that `to` holds and `from` does not, oldest first.
fn between(p: &Place, from: &str, to: &str) -> Result<Vec<Group>> {
    let (log, mut out) = (Log::read(p, from, to)?, vec![]);
    log.groups(to, &BTreeSet::new(), &mut out);
    Ok(out)
}

/// The whole ids and the ends of ids in `s`: seven digits at least, with a letter and a number among them.
fn commits_in(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| {
        (7..=40).contains(&w.len())
            && w.bytes().all(|b| b.is_ascii_hexdigit())
            && w.bytes().any(|b| b.is_ascii_digit())
            && w.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

/// The name the owner knows a task by, and its id: of a step of a plan, the task the plan is of.
fn known_as(store: &crate::store::Store, t: &TaskRecord) -> (String, String) {
    let mut t = t.clone();
    for _ in 0..10 {
        let up = (t.parent.as_deref()).filter(|_| t.session.is_none());
        let Some(up) = up.and_then(|id| crate::task_graph::get(store, id).ok().flatten()) else {
            break;
        };
        if up.kind != TaskKind::Item {
            break;
        }
        t = up;
    }
    let title = super::backlog::plain_title(&t.title);
    (t.id, line_of(&title, NAME))
}

impl Core {
    /// The task each of `commits` was made for, as far as anything says: its id and its name.
    fn tasks_of(&self, commits: &[&Commit]) -> Result<BTreeMap<String, (String, String)>> {
        let mut out: BTreeMap<String, (String, String)> = BTreeMap::new();
        let known = |t: &TaskRecord| {
            let (id, name) = known_as(&self.store, t);
            (!name.is_empty()).then_some((id, name))
        };
        // What the loop joined, by its item.
        let rows = super::join::rows_of(&self.store, &super::join::BUILT)?.unwrap_or_default();
        for d in rows.iter().map(|r| &r.data) {
            let is = |c: &&&Commit| d["merge"] == c.id.as_str() || d["head"] == c.id.as_str();
            let item = || crate::task_graph::get(&self.store, d["item"].as_str()?).ok()?;
            for c in commits.iter().filter(is) {
                if let Some(n) = item().as_ref().and_then(known) {
                    out.insert(c.id.clone(), n);
                }
            }
        }
        let tasks = crate::task_graph::all(&self.store)?;
        // What a task's own evidence names.
        for t in &tasks {
            let said = t
                .evidence
                .iter()
                .filter(|e| !e.identity.starts_with("report:"));
            let ids: Vec<&str> = said
                .filter_map(|e| e.identity.strip_prefix("commit:"))
                .flat_map(commits_in)
                .collect();
            for c in commits {
                if ids.iter().any(|i| c.id.starts_with(i)) && !out.contains_key(&c.id) {
                    out.extend(known(t).map(|n| (c.id.clone(), n)));
                }
            }
        }
        // Whose report named it first: a report is written after the commit it is of.
        let oldest = commits.iter().map(|c| c.at_ms).min().unwrap_or_default();
        let ended = |t: &TaskRecord| {
            let report = t.evidence.iter().rev();
            let mut report = report.filter(|e| e.identity.starts_with("report:"));
            report.next().map(|e| e.at_ms).filter(|at| *at >= oldest)
        };
        let mut told: Vec<(u64, &TaskRecord)> =
            tasks.iter().filter_map(|t| Some((ended(t)?, t))).collect();
        told.sort_by_key(|(at, _)| *at);
        for (at, t) in told {
            if commits.iter().all(|c| out.contains_key(&c.id)) {
                break;
            }
            let Some(text) = self.report_text(Some(t), None) else {
                continue;
            };
            let ids: Vec<&str> = commits_in(&text).collect();
            for c in commits.iter().filter(|c| c.at_ms <= at) {
                if ids.iter().any(|i| c.id.starts_with(i)) && !out.contains_key(&c.id) {
                    out.extend(known(t).map(|n| (c.id.clone(), n)));
                }
            }
        }
        Ok(out)
    }

    /// The changes that `to` holds and `from` does not, as a card names them, oldest first. It runs git and reads the store:
    /// not for a runtime's own thread.
    pub(in crate::rsi) fn changes_in(
        &self,
        p: &Place,
        from: &str,
        to: &str,
    ) -> Result<Vec<Brought>> {
        let groups = between(p, from, to)?;
        let commits: Vec<&Commit> = groups.iter().flat_map(Group::ids).collect();
        let tasks = self.tasks_of(&commits)?;
        let (mut out, mut named) = (vec![], BTreeSet::new());
        for g in &groups {
            let mut own: Vec<(&(String, String), &Commit)> = vec![];
            for c in g.ids() {
                if let Some(t) = tasks.get(&c.id) {
                    if own.iter().all(|(o, _)| o.0 != t.0) {
                        own.push((t, c));
                    }
                }
            }
            let several = own.len() > 1;
            if own.is_empty() {
                out.push(g.by_words());
            }
            for (t, c) in own {
                let does = match several {
                    true => c.subject.clone(),
                    false => g.words(),
                };
                if named.insert(t.0.clone()) {
                    out.push(Brought {
                        name: t.1.clone(),
                        does: line_of(&does, LINE),
                    });
                }
            }
            // Beside two tasks and more, what is neither's stands by itself.
            for c in g
                .commits
                .iter()
                .filter(|c| several && !tasks.contains_key(&c.id))
            {
                let one = Group {
                    merge: None,
                    commits: vec![c.clone()],
                };
                out.push(one.by_words());
            }
        }
        for b in &mut out {
            b.name = self.tools.scrubber.scrub(&b.name).0;
            b.does = self.tools.scrubber.scrub(&b.does).0;
        }
        Ok(out)
    }

    /// What an install of `to` brings besides what this Theseus runs now, for its card; why it cannot be said, where it
    /// cannot. Empty where it brings nothing more than `least` changes.
    pub(in crate::rsi) fn install_brings(
        &self,
        p: &Place,
        to: &str,
        (head, least): (&str, usize),
    ) -> String {
        let runs = self.runs_commit().unwrap_or_default();
        let known = || super::join::git::known(p, &runs).unwrap_or(false);
        if !super::join::root_install::is_commit(&runs) || !known() {
            return "Which other changes it brings cannot be said: the build that runs now is no commit of Theseus's clone."
                .into();
        }
        match self.changes_in(p, &runs, to) {
            Ok(all) if all.len() <= least => String::new(),
            Ok(all) => listed(head, &all),
            Err(e) => unread(&e),
        }
    }
}

/// What a card says where the list could not be made.
pub(in crate::rsi) fn unread(e: &anyhow::Error) -> String {
    tracing::warn!(error = %format!("{e:#}"), "the changes a card brings in were not read");
    "The list of the changes it brings could not be read.".into()
}

/// The list: `head` and how many, then a line for each.
pub fn listed(head: &str, all: &[Brought]) -> String {
    let n = all.len();
    let mut out = match n {
        1 => format!("{head} (1 change):"),
        n => format!("{head} ({n}{LISTED}"),
    };
    for b in all.iter().take(MOST) {
        let does = match b.does.is_empty() || b.does == b.name {
            true => String::new(),
            false => format!(": {}", b.does),
        };
        out.push_str(&format!("\n{ITEM}{}{does}", b.name));
    }
    if n > MOST {
        out.push_str(&format!("\n{ITEM}and {} more, which git has", n - MOST));
    }
    out
}

#[cfg(test)]
#[path = "tests_changes.rs"]
mod tests;

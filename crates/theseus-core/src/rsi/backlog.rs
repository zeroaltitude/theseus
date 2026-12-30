//! The self backlog (theseus-pw1q.7; the owner's decision of 2026-10-09, L7
//! at "Act, notice after"): Theseus files and ranks its own backlog every
//! night, with evidence, and starts the top items. The owner reorders or
//! drops an item with a word, and a dropped item stays dropped.
//!
//! **The night** ([`Core::backlog_night`], run by `backlog_after_serving`
//! an hour after consolidation, on the same nightly pattern, never a timer
//! of its own). It asks [`super::gate`] first and between its phases, and
//! with the mode off or the switch halted it reads nothing and writes
//! nothing. It reads the ledger since the last night (failed calls, failed
//! and refused turns, provider errors, invalid tool input, the owner's
//! routing corrections, Jev's wrong labels, turns past their budgets, spend
//! lines reached, refused acts), health's warnings, the learning loop's
//! report ([`read`]), and a tool's refusals when they rise far above its
//! usual share ([`refusals`]).
//!
//! **Filing.** Each problem is a cause with a stable key (`turn.failed:
//! timeout`, `provider.error:overloaded:anthropic`, `health:disk`), and each
//! item is a task under one parent, "Self-improvement backlog", with
//! `origin.principal = "self"` and `by_model`. It is `proposed` (no session,
//! so nothing runs it on its own), whatever it would change: a cause in a keel
//! class ([`keel`]) carries the class as its mark and starts like any other
//! (issue 111). The owner's one gate is the publish card at the join, which
//! names every protected thing the change touches. Its evidence entries name the rows. A cause that is
//! open already gets the night's new evidence and no new item; a cause the
//! owner dropped is never filed again. At most `[self] backlog_max_open`
//! items stay open: the lowest-ranked past it are dropped with a reason (and
//! may be filed again if they climb).
//!
//! **Ranking** ([`rank`]): a score from how often, what it costs the owner,
//! how recent and how much work, no model call. The titles and objectives are
//! the cause's own words; a night's one cheap phrasing call, which the plan
//! allows, is not made (it would be the first spend outside a turn, and the
//! budget's `reserve` is self-budget's).
//!
//! **Starting.** Up to `[self] backlog_starts` top unmarked items a night (unset:
//! the pipeline's free build slots, `[self] pipeline_builds` less the builds in
//! flight, theseus-awycv) move to running: a session whose execution's principal is the reserved
//! `"self"` (so the budget counts it, and it holds no owner handle), a
//! `self.backlog.started` row, and a line in the night's note to the owner's DM
//! (a start the pipeline makes later is listed in the next note: `folded`). The first turn
//! tells the model to call `self.propose_change { item, issue, why }`, the
//! branch builder's tool; the turn runs from [`tender`], after the night has
//! written.
//!
//! **The owner's word** (`theseus self backlog | drop <item> | move <item>
//! <rank>`): `drop` and `move` are the owner's from any place, as the resume
//! is (`judge_act(Act::SelfBacklog)`, `places::owner_anywhere`), a refusal an
//! `approval.refused` row. A move pins the item to its rank until moved
//! again.
//!
//! What it keeps beside the tasks is one META record ([`state`]).

pub(crate) mod aside;
pub(crate) mod attempts;
pub(crate) mod base_red;
pub(crate) mod brief;
mod filed;
pub(crate) mod flaky;
mod folded;
mod graduate;
pub mod issues;
mod keel;
pub(crate) mod open_work;
mod rank;
mod read;
mod refusals;
pub(crate) use read::plain_title;
pub(crate) mod start;
pub(crate) mod state;
mod tender;
#[cfg(test)]
mod tests_attempts;
#[cfg(test)]
mod tests_base_red;
#[cfg(test)]
mod tests_brief;
#[cfg(test)]
mod tests_invalid_input;
#[cfg(test)]
mod tests_judge_wrong_note;
pub(crate) mod tool;
mod word;

#[cfg(test)]
mod tests_chosen_limit;
#[cfg(test)]
mod tests_refusal_rate;
#[cfg(test)]
mod tests_refused;
#[cfg(test)]
mod tests_refused_answer;
#[cfg(test)]
mod tests_rule_refusal;

pub use read::{from_ledger, of_motif, Obs};
pub(crate) use start::{NoTree, Settled};
pub use word::BadItem;

use std::collections::BTreeMap;
use theseus_protocol::tasks::BECAUSE_MAX;

use anyhow::Result;
use theseus_protocol::tasks::{TaskEvidence, TaskOrigin, TaskRecord, TaskState};
use theseus_store::NewRecord;

use self::read::{Candidate, NIGHT_EVIDENCE};
use self::state::{Dropped, Meta, State};
use super::{gate, Gate};
use crate::fact::rsi_backlog::{BacklogDropped, BacklogFiled, BacklogRanked, Spoken};
use crate::rpc::Core;
use crate::task_graph;

/// The reserved principal of every self step's session.
pub const PRINCIPAL: &str = "self";
/// Whether the loop itself filed `t` (mined, or `theseus self file`), by where it says it came from and never by its
/// principal alone: a fork the owner made of one of the loop's conversations carries that principal too.
pub(crate) fn filed_by_loop(t: &TaskRecord) -> bool {
    t.origin.principal == PRINCIPAL && t.origin.session.starts_with("self:")
}
/// The items that the backlog holds, and of each whether the loop mined it: a Won't do on such a one is remembered with its
/// cause ([`Work::drop_item`]), and the cause of what a person filed is that item's alone.
pub(crate) fn held(store: &crate::store::Store) -> Result<std::collections::HashMap<String, bool>> {
    Ok((State::read(store)?.items.into_iter())
        .map(|(id, m)| (id, !filed::is_person(&m.cause)))
        .collect())
}

/// What the backlog says of `t`, where it is of its list; `held` is [`held`]'s answer.
pub(crate) fn filed_as(
    t: &TaskRecord,
    held: &std::collections::HashMap<String, bool>,
) -> Option<theseus_protocol::needs_reason::Filed> {
    let mined = held.get(&t.id);
    (mined.is_some() || filed_by_loop(t)).then(|| theseus_protocol::needs_reason::Filed {
        set_aside: aside::is_set_aside(t),
        held: mined.is_some(),
        mined: mined == Some(&true),
    })
}
/// The parent task's title.
pub const PARENT_TITLE: &str = "Self-improvement backlog";

/// The id of the record every backlog item hangs under, when the loop has made it. It is the loop's own
/// container, no plan of the owner's: lists of what is planned leave it out (`TaskListResult::apart`),
/// and the owner's close of a project refuses it. Its items are managed with `theseus self`.
pub(crate) fn container(store: &crate::store::Store) -> Option<String> {
    State::read(store).ok()?.parent
}
/// A night reads at most this far back (ms).
const MAX_WINDOW_MS: u64 = 2 * 86_400_000;
const DAY_MS: u64 = 86_400_000;
/// An open item whose only evidence is one sighting, last seen longer ago
/// than this, retires (never suppressed: the cause can be filed again).
const RETIRE_AFTER_MS: u64 = 14 * DAY_MS;
/// The evidence an item gets when its keel mark stops holding it (issue 111).
pub(crate) const RELEASED: &str = "released:keel";

/// What a night did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Night {
    /// What the gate said: `allowed`, `halted` or `off`. Anything else but
    /// `allowed` means the night read and wrote nothing.
    pub gate: String,
    pub candidates: usize,
    pub filed: Vec<String>,
    /// Items that got more evidence.
    pub updated: Vec<String>,
    /// Candidates the owner's drops kept out.
    pub kept_out: usize,
    /// Open items dropped for the backlog's size.
    pub trimmed: Vec<String>,
    /// Open items retired: one sighting, last seen over 14 days ago. Not
    /// remembered as dropped, so the cause files again if it comes back.
    pub retired: Vec<String>,
    /// Open base-red items closed because main's whole suite at a join did not find their test red
    /// since they were last seen (issue 96): not remembered, so the cause files again if it comes back.
    pub cleared: Vec<String>,
    /// Candidates that would have ranked past the size: not filed.
    pub too_low: usize,
    pub ranked: usize,
    pub started: Vec<Started>,
    /// Starts the note tells beyond those listed in `started` (the pipeline's,
    /// folded into this note, past the cap): said as a count.
    pub started_more: usize,
    /// Builds whose gate has ended since the last note (theseus-1eemp). The
    /// note said only that work started, so a red build left no trace in any
    /// of the owner's places: 126 self reports since 2026-10-20, none green,
    /// and nothing said of the 126.
    pub ended: Vec<Ended>,
    /// Items that did not start, with why: their tree could not be opened.
    pub held: Vec<(String, String)>,
    /// Items filed this night with a keel mark (issue 111: they start like any other; the mark is
    /// what the publish card will name).
    pub waiting: Vec<String>,
    /// Observations the repository's own open issues gave this night
    /// (theseus-dl4pu). 0 with `issues_failed` set is a source that FAILED;
    /// 0 with it unset is a source that read and found nothing, or one that
    /// is switched off. The two are never the same thing.
    pub issues: usize,
    /// Why the issue source gave nothing, when the reason is a failure.
    pub issues_failed: Option<String>,
}

/// An item that started: the session its work runs in.
#[derive(Debug, Clone, PartialEq)]
pub struct Started {
    pub item: String,
    pub title: String,
    pub session_id: String,
    /// The first turn's input.
    pub objective: String,
    /// A minted tool's writer: the placeholder name its pending mint is kept
    /// under (`rsi::mint::run`); `None` for a fix.
    pub mint: Option<String>,
}

/// A build whose gate has ended, as the note and the item's thread say it
/// (theseus-1eemp): the verdict in a word, the phase it failed in when it
/// failed, and the frozen report to read.
#[derive(Debug, Clone, PartialEq)]
pub struct Ended {
    pub item: String,
    pub title: String,
    /// `green`, `red` or `keel`, as [`crate::rsi::tree::Verdict`] names it.
    pub verdict: String,
    /// The gate's own phase name (`test build`), when it failed in one.
    pub phase: Option<String>,
    /// The frozen report's path, when one was written.
    pub report: Option<String>,
}

impl Ended {
    /// The one line both the note and the item's thread carry.
    pub fn line(&self) -> String {
        let phase = match (&self.verdict[..], &self.phase) {
            ("green", _) => String::new(),
            (_, Some(p)) => format!(" in {p}"),
            (_, None) => String::new(),
        };
        let report = match &self.report {
            Some(r) => format!("; its report is {r}"),
            None => String::new(),
        };
        format!(
            "the build of {} ended {}{phase}{report}",
            self.title, self.verdict
        )
    }
}

/// An item (a task) is open on the backlog while it waits its turn.
fn is_open(t: &TaskRecord) -> bool {
    matches!(t.state, TaskState::Proposed | TaskState::WaitingHuman)
}

fn date(ms: u64) -> String {
    let l = crate::wake::local(ms);
    format!("{:04}-{:02}-{:02}", l.year, l.month, l.day)
}

/// A cause is seen often enough to file: noisy kinds need two sightings.
fn min_count(key: &str) -> usize {
    const NOISY: &[&str] = &[
        "tool.invalid_input",
        "route.corrected",
        "approval.refused",
        "loop.cap_reached",
        "turn.first_token",
    ];
    if NOISY.iter().any(|n| key.starts_with(n)) {
        2
    } else {
        1
    }
}

/// How anyone would know a mined item is done (issue 96: an item states what is wrong, the evidence, and this).
pub(crate) const DONE: &str =
    "It is done when the cause is not seen again, a test that failed without your \
     change passes with it, and the gate is green.";

/// The objective a filed item carries: the problem, its evidence, what to do.
fn objective_of(c: &Candidate, item: &str) -> String {
    if let Some(g) = &c.graduate {
        return g.brief.replace("{item}", item);
    }
    if let Some(p) = &c.pattern {
        return p.brief.clone();
    }
    if c.key.starts_with(refusals::KEY) {
        return refusals::objective_of(c, item);
    }
    if c.key.starts_with(base_red::KEY) {
        return base_red::objective_of(c, item);
    }
    if c.key.starts_with(flaky::KEY) {
        return flaky::objective_of(c, item);
    }
    // The owner's issue (issue 128): his title and body are the work.
    if c.key.starts_with(issues::KEY_PREFIX) {
        return issues::objective_of(c, item, DONE);
    }
    let seen = match c.key == read::FAILED_MANY {
        true => format!("in {} packs in one night", c.seen()),
        false => format!("{} times", c.seen()),
    };
    format!(
        "Fix the cause `{}`: {}.\n\nSeen {}; the evidence is on this task. {DONE} Find the \
         root cause, fix it with a test that fails without the fix, and call \
         self.propose_change {{ item: \"{item}\", issue: <the issue>, why: <one sentence> }}.",
        c.key, c.title, seen
    )
}

fn evidence_of(o: &read::Obs) -> TaskEvidence {
    TaskEvidence {
        node: None,
        identity: o.id.clone(),
        note: Some(o.note.clone()),
        by: "self-backlog".into(),
        at_ms: o.at_ms,
    }
}

/// A night's working set: the backlog's tasks and record, what changed, and
/// what to say once the frame is written.
struct Work {
    st: State,
    tasks: BTreeMap<String, TaskRecord>,
    changed: Vec<String>,
    parent: Option<TaskRecord>,
    said: Vec<Spoken>,
    now: u64,
}

impl Work {
    /// Whether the items of `cause` have used up `cap` tries since the owner's last retry.
    fn cause_is_capped(&self, cause: &str, cap: u32) -> bool {
        let items: Vec<&TaskRecord> = self
            .st
            .items
            .iter()
            .filter(|(_, m)| m.cause == cause)
            .filter_map(|(id, _)| self.tasks.get(id))
            .collect();
        attempts::of_cause(&items).len() >= cap as usize
    }

    fn touch(&mut self, id: &str) {
        if !self.changed.iter().any(|c| c == id) {
            self.changed.push(id.to_string());
        }
    }

    /// A candidate's new evidence onto the open item of its cause.
    fn add(&mut self, id: &str, c: &Candidate, night: &mut Night) {
        let Some(t) = self.tasks.get_mut(id) else {
            return;
        };
        let known: Vec<String> = t.evidence.iter().map(|e| e.identity.clone()).collect();
        let fresh: Vec<&read::Obs> = c.obs.iter().filter(|o| !known.contains(&o.id)).collect();
        if fresh.is_empty() {
            return;
        }
        let Some(m) = self.st.items.get_mut(id) else {
            return;
        };
        m.count += fresh.len() as u64;
        m.usd += fresh.iter().map(|o| o.usd).sum::<f64>();
        m.person |= fresh.iter().any(|o| o.person);
        m.task_failed |= fresh.iter().any(|o| o.task_failed);
        m.work = m.work.max(fresh.iter().map(|o| o.work).max().unwrap_or(1));
        if let Some(p) = fresh.iter().rev().find_map(|o| o.pattern.as_ref()) {
            m.pattern = Some(p.score.clone());
        }
        m.last_ms = m
            .last_ms
            .max(fresh.iter().map(|o| o.at_ms).max().unwrap_or(0));
        let added: Vec<String> = fresh
            .iter()
            .take(NIGHT_EVIDENCE)
            .map(|o| o.id.clone())
            .collect();
        t.evidence
            .extend(fresh.iter().take(NIGHT_EVIDENCE).map(|o| evidence_of(o)));
        t.version += 1;
        t.updated_at_ms = self.now;
        self.said.push(Spoken::Filed(BacklogFiled {
            item: id.into(),
            title: t.title.clone(),
            cause: m.cause.clone(),
            evidence: added,
            source: m.source.clone(),
            again: true,
            count: m.count,
            keel: m.keel.clone(),
        }));
        night.updated.push(id.to_string());
        self.touch(id);
    }

    /// A new item for a candidate.
    fn file(&mut self, c: &Candidate, night: &mut Night) -> String {
        let id = task_graph::id_from(&crate::new_id("x"));
        let keel = keel::class_of(&c.key);
        let mut t = task_graph::NewTask {
            id: id.clone(),
            title: &c.title,
            objective: objective_of(c, &id),
            acceptance: vec![
                "a test that fails without the fix passes with it".into(),
                "every gate passes".into(),
            ],
            parent: self.st.parent.clone(),
            deps: vec![],
            session: None,
            origin: TaskOrigin {
                session: "self:backlog".into(),
                principal: PRINCIPAL.into(),
                by_model: true,
                self_started: true,
                because: Some(crate::scrub::safe::head(&c.title, BECAUSE_MAX).0.into()),
                project: None,
            },
            // A keel mark holds nothing (issue 111): the item starts like any other, and the publish
            // card names what its change touches.
            state: TaskState::Proposed,
        }
        .build(self.now);
        t.evidence.push(TaskEvidence {
            node: None,
            identity: format!("cause:{}", c.key),
            note: Some(c.title.clone()),
            by: "self-backlog".into(),
            at_ms: self.now,
        });
        t.evidence
            .extend(c.obs.iter().take(NIGHT_EVIDENCE).map(evidence_of));
        let meta = Meta {
            cause: c.key.clone(),
            source: c.source.clone(),
            count: c.obs.len() as u64,
            usd: c.usd(),
            person: c.person(),
            task_failed: c.task_failed(),
            work: c.work(),
            last_ms: c.last_ms(),
            keel: keel.map(str::to_string),
            score: 0,
            rank: 0,
            pin: None,
            pattern: c.pattern.as_ref().map(|p| p.score.clone()),
        };
        self.said.push(Spoken::Filed(BacklogFiled {
            item: id.clone(),
            title: c.title.clone(),
            cause: c.key.clone(),
            evidence: c
                .obs
                .iter()
                .take(NIGHT_EVIDENCE)
                .map(|o| o.id.clone())
                .collect(),
            source: c.source.clone(),
            again: false,
            count: meta.count,
            keel: meta.keel.clone(),
        }));
        if let Some(g) = &c.graduate {
            self.said
                .push(Spoken::Graduate(g.row_of(&id, meta.keel.clone())));
        }
        if keel.is_some() {
            night.waiting.push(id.clone());
        }
        self.st.items.insert(id.clone(), meta);
        self.tasks.insert(id.clone(), t);
        self.touch(&id);
        night.filed.push(id.clone());
        id
    }

    /// A person's own finding as a new item (theseus-cux0o). The mark that a
    /// person chose it is `origin.self_started = false`, `by_model = false`,
    /// no `because`, `origin.session` [`filed::FILED_FROM`], and an evidence
    /// entry naming the filer -- every one of them a field a task already
    /// has, so no stored record gains a field and `MANIFEST_FORMAT` does not
    /// move. [`filed`]'s own doc is the whole rule.
    ///
    /// `work: 1` is the deliberate reading of an unknown size: the rank
    /// divides by `work`, so a person's finding is not penalised for a size
    /// nobody has estimated. `person: true` is the field's own meaning (a
    /// person is waiting on it). It takes its place by score like any item;
    /// `theseus self move <item> 1` pins it, and nothing here pins it for
    /// the filer.
    fn file_person(&mut self, finding: &str, title: &str, by: &str) -> String {
        let id = task_graph::id_from(&crate::new_id("x"));
        self.file_as(id, finding, title, (by, filed::Said::Person))
    }

    fn file_as(
        &mut self,
        id: String,
        finding: &str,
        title: &str,
        (by, said): (&str, filed::Said<'_>),
    ) -> String {
        let cause = filed::cause_of(&id);
        let keel = filed::keel_class(title, finding);
        let mut t = task_graph::NewTask {
            id: id.clone(),
            title,
            objective: said.objective_of(&id, finding, by),
            acceptance: vec![
                "a test that fails without the fix passes with it".into(),
                "every gate passes".into(),
            ],
            parent: self.st.parent.clone(),
            deps: vec![],
            session: None,
            origin: TaskOrigin {
                session: filed::FILED_FROM.into(),
                principal: PRINCIPAL.into(),
                by_model: false,
                self_started: false,
                because: None,
                project: None,
            },
            state: TaskState::Proposed,
        }
        .build(self.now);
        let identity = format!("filed:{by}");
        t.evidence.push(TaskEvidence {
            node: None,
            identity: identity.clone(),
            note: Some(said.note(by)),
            by: by.into(),
            at_ms: self.now,
        });
        let meta = Meta {
            cause: cause.clone(),
            source: filed::SOURCE.into(),
            count: 1,
            usd: 0.0,
            person: true,
            task_failed: false,
            work: 1,
            last_ms: self.now,
            keel: keel.map(str::to_string),
            score: 0,
            rank: 0,
            pin: None,
            pattern: None,
        };
        self.said.push(Spoken::Filed(BacklogFiled {
            item: id.clone(),
            title: title.into(),
            cause,
            evidence: vec![identity],
            source: filed::SOURCE.into(),
            again: false,
            count: 1,
            keel: meta.keel.clone(),
        }));
        self.st.items.insert(id.clone(), meta);
        self.tasks.insert(id.clone(), t);
        self.touch(&id);
        id
    }

    /// A fault that somebody outside reported to the project, which its maintainer took in (issue 180): `words` stood on his card, and are
    /// the whole of it. It is known by the question `asked` that he answered, so that a second try makes no second item.
    fn file_theirs(&mut self, title: &str, words: &str, (url, asked): (&str, &str)) -> String {
        let id = task_graph::id_from(asked);
        if !self.st.items.contains_key(&id) {
            let id = self.file_as(
                id.clone(),
                words,
                title,
                ("the project's maintainer", filed::Said::Outside(url)),
            );
            debug_assert!(self.st.items.contains_key(&id));
        }
        id
    }

    /// Score and order the open items; drop those past `max_open`; write the
    /// ranks that moved. Returns the ids dropped.
    fn rank(&mut self, max_open: usize, by: &str, night: &mut Night) {
        let open: Vec<(String, String, u64, Option<u32>)> = self
            .tasks
            .values()
            .filter(|t| is_open(t))
            .filter_map(|t| {
                let m = self.st.items.get_mut(&t.id)?;
                m.score = rank::score(m, self.now);
                Some((t.id.clone(), m.cause.clone(), m.score, m.pin))
            })
            .collect();
        let order = rank::order(&open);
        for (i, id) in order.iter().enumerate() {
            if i >= max_open {
                if night.filed.contains(id) {
                    // Filed tonight and ranked past the size: never filed.
                    self.forget(id);
                    night.filed.retain(|f| f != id);
                    night.waiting.retain(|f| f != id);
                    night.too_low += 1;
                } else {
                    self.drop_item(
                        id,
                        by,
                        "past the backlog's size: the lowest-ranked go first",
                        false,
                    );
                    night.trimmed.push(id.clone());
                }
                continue;
            }
            self.set_rank(id, i as u32 + 1, by, night);
        }
    }

    /// Retire the open items whose only evidence is one sighting older than
    /// [`RETIRE_AFTER_MS`]: abandoned like a size trim, with `remember` off,
    /// so a later sighting of the cause files it afresh. An item in progress
    /// is not open and is never touched; two sightings are never retired.
    fn retire_stale(&mut self, by: &str, night: &mut Night) {
        let stale: Vec<String> = self
            .tasks
            .values()
            .filter(|t| is_open(t))
            .filter(|t| {
                self.st.items.get(&t.id).is_some_and(|m| {
                    // A person's own finding is never retired on one
                    // sighting: it was filed once because a person meant it
                    // once, and the rule exists for a mined cause that
                    // appeared once and never came back (theseus-cux0o).
                    m.count == 1
                        && !filed::is_person(&m.cause)
                        && self.now.saturating_sub(m.last_ms) > RETIRE_AFTER_MS
                })
            })
            .map(|t| t.id.clone())
            .collect();
        for id in stale {
            self.drop_item(
                &id,
                by,
                "retired: one sighting, more than 14 days ago",
                false,
            );
            night.retired.push(id);
        }
    }

    /// Put back in the order each item that waits only for its keel mark (issue 111): before it, a
    /// cause in a keel class was filed `waiting_human` and never started. The mark stays on the item; an
    /// item the owner set aside, or one a mint left for his word (`owner-card:`), still waits.
    pub(super) fn release_keel_waits(&mut self, by: &str) {
        let held: Vec<String> = (self.tasks.values())
            .filter(|t| t.state == TaskState::WaitingHuman && !aside::is_set_aside(t))
            .filter(|t| {
                !t.evidence
                    .iter()
                    .any(|e| e.identity.starts_with("owner-card:"))
            })
            .filter(|t| self.st.items.get(&t.id).is_some_and(|m| m.keel.is_some()))
            .map(|t| t.id.clone())
            .collect();
        for id in held {
            let Some(t) = self.tasks.get_mut(&id) else {
                continue;
            };
            t.state = TaskState::Proposed;
            t.version += 1;
            t.updated_at_ms = self.now;
            t.evidence.push(TaskEvidence {
                node: None,
                identity: RELEASED.into(),
                note: Some(
                    "its keel mark no longer holds it: it starts like any other, and the publish card names \
                     what its change touches"
                        .into(),
                ),
                by: by.into(),
                at_ms: self.now,
            });
            self.touch(&id);
        }
    }

    /// Close each open base-red item whose test was not red in main's whole suite at a join since it was
    /// last seen (issue 96; `base_red::cleared`): the red is gone from main, so the item is done, and
    /// nothing is remembered, so the cause files again if the test goes red again.
    fn clear_base_reds(&mut self, rows: &[crate::ledger::LedgerRow], by: &str, night: &mut Night) {
        let open: Vec<(String, String, u64)> = self
            .tasks
            .values()
            .filter(|t| is_open(t))
            .filter_map(|t| {
                let m = self.st.items.get(&t.id)?;
                Some((t.id.clone(), m.cause.clone(), m.last_ms))
            })
            .collect();
        for (id, why) in base_red::cleared(rows, &open) {
            self.clear_item(&id, by, &why);
            night.cleared.push(id);
        }
    }

    /// Take back an item made tonight, before its frame is written.
    fn forget(&mut self, id: &str) {
        self.tasks.remove(id);
        self.st.items.remove(id);
        self.changed.retain(|c| c != id);
        self.said.retain(|s| s.item() != id);
    }

    fn set_rank(&mut self, id: &str, rank: u32, by: &str, night: &mut Night) {
        let (Some(m), Some(t)) = (self.st.items.get_mut(id), self.tasks.get(id)) else {
            return;
        };
        if m.rank == rank {
            return;
        }
        self.said.push(Spoken::Ranked(BacklogRanked {
            item: id.into(),
            title: t.title.clone(),
            rank,
            score: m.score,
            was: (m.rank > 0).then_some(m.rank),
            by: by.into(),
        }));
        m.rank = rank;
        night.ranked += 1;
        self.touch(id);
    }

    /// An item leaves the backlog: abandoned, with its reason; the owner's
    /// drop also remembers the cause.
    fn drop_item(&mut self, id: &str, by: &str, reason: &str, remember: bool) {
        self.leave(id, (by, "dropped"), reason, remember, TaskState::Abandoned);
    }

    /// An open base-red item whose red is gone leaves the backlog done (issue 96), with the words
    /// that say what showed it, and nothing remembered.
    fn clear_item(&mut self, id: &str, by: &str, reason: &str) {
        self.leave(id, (by, "cleared"), reason, false, TaskState::Done);
    }

    /// An item leaves the backlog in `state`, with its reason: `how` names who and how in its
    /// evidence (`dropped:<by>`, `cleared:<by>`).
    fn leave(
        &mut self,
        id: &str,
        (by, how): (&str, &str),
        reason: &str,
        remember: bool,
        state: TaskState,
    ) {
        let (Some(m), Some(t)) = (self.st.items.get_mut(id), self.tasks.get_mut(id)) else {
            return;
        };
        t.state = state;
        t.version += 1;
        t.updated_at_ms = self.now;
        t.evidence.push(TaskEvidence {
            node: None,
            identity: format!("{how}:{by}"),
            note: Some(reason.into()),
            by: by.into(),
            at_ms: self.now,
        });
        m.rank = 0;
        if remember {
            // A folded item (`judge.failed`) stands for the packs its notes
            // name: the drop means those packs, never "any night with two
            // failing packs". With no pack named it keeps the item's own key.
            let mut causes = if m.cause == read::FAILED_MANY {
                read::members_of(t.evidence.iter().filter_map(|e| e.note.as_deref()))
            } else {
                Vec::new()
            };
            if causes.is_empty() {
                causes.push(m.cause.clone());
            }
            for cause in causes {
                self.st.dropped.push(Dropped {
                    cause,
                    item: id.into(),
                    at_ms: self.now,
                    by: by.into(),
                });
            }
        }
        self.said.push(Spoken::Dropped(BacklogDropped {
            item: id.into(),
            title: t.title.clone(),
            cause: m.cause.clone(),
            by: by.into(),
            reason: reason.into(),
            remembered: remember,
        }));
        self.touch(id);
    }

    /// The frame: the parent when new, each changed task, the record, the rows.
    fn frame(&self) -> Result<Vec<NewRecord>> {
        let mut frame = Vec::new();
        if let Some(p) = &self.parent {
            frame.push(task_graph::record(p)?);
        }
        for id in &self.changed {
            if let Some(t) = self.tasks.get(id) {
                frame.push(task_graph::record(t)?);
            }
        }
        frame.push(self.st.record()?);
        for s in &self.said {
            frame.push(s.row()?);
        }
        Ok(frame)
    }
}

impl Core {
    /// The backlog's tasks, by id, under its parent.
    /// When `t` has used up its `MAX_ATTEMPTS` tries (counting its cause's other items
    /// too), mark it capped and give the one notice; none when it has tries left or was
    /// capped already. The caller writes `t`.
    pub(crate) fn cap_check(&self, t: &mut TaskRecord, now: u64) -> Option<String> {
        let cap = attempts::MAX_ATTEMPTS;
        if attempts::capped(t) {
            return None;
        }
        let st = State::read(&self.store).ok()?;
        let tasks = self.backlog_tasks(&st).ok()?;
        // An item the backlog has no cause for (one made by hand) counts alone.
        let cause = st.items.get(&t.id).map(|m| m.cause.clone());
        let tries = {
            let mut items: Vec<&TaskRecord> = st
                .items
                .iter()
                .filter(|(id, m)| Some(&m.cause) == cause.as_ref() && **id != t.id)
                .filter_map(|(id, _)| tasks.get(id))
                .collect();
            items.push(t);
            attempts::of_cause(&items)
        };
        if tries.len() < cap as usize {
            return None;
        }
        t.version += 1;
        t.updated_at_ms = now;
        t.evidence.push(attempts::marker(&tries, now));
        Some(attempts::notice(&t.id, &t.title, &tries, cap))
    }

    fn backlog_tasks(&self, st: &State) -> Result<BTreeMap<String, TaskRecord>> {
        let Some(parent) = &st.parent else {
            return Ok(BTreeMap::new());
        };
        Ok(task_graph::all(&self.store)?
            .into_iter()
            .filter(|t| t.parent.as_deref() == Some(parent.as_str()))
            .map(|mut t| {
                t.title = read::plain_title(&t.title);
                (t.id.clone(), t)
            })
            .collect())
    }

    /// Write a working set's frame, then say its rows.
    fn backlog_write(&self, w: &mut Work) -> Result<()> {
        self.backlog_write_with(w, Vec::new())
    }

    /// `backlog_write`, with `more` records in the same frame: what is written with the work, or
    /// not at all (a chat filing's note, issue 57).
    fn backlog_write_with(&self, w: &mut Work, more: Vec<NewRecord>) -> Result<()> {
        if w.changed.is_empty() && w.parent.is_none() && w.said.is_empty() && more.is_empty() {
            return Ok(());
        }
        let mut frame = w.frame()?;
        frame.extend(more);
        self.store.append(&frame)?;
        let rec = self.rec(None);
        for s in w.said.drain(..) {
            s.announce(&rec);
        }
        w.changed.clear();
        w.parent = None;
        Ok(())
    }

    /// The builds in flight, as the pipeline counts them: the length of its
    /// `building` queue, not the items marked in progress, so a build that went
    /// green or whose turn ended holds no slot. None while the ledger's index
    /// is built, when the pipeline starts nothing either.
    fn pipeline_building(&self) -> Result<Option<usize>> {
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            // No tree to build in: the start itself refuses.
            return Ok(Some(0));
        };
        let place = self.tools.self_pr.place(&repo);
        let queues =
            theseus_store::blocking(|| self.pipeline_queues(&place, super::pipeline::GRACE))?;
        Ok(queues.map(|q| q.building.len()))
    }

    /// One night of the backlog at `now_ms`: the module's doc.
    pub fn backlog_night(&self, now_ms: u64) -> Result<Night> {
        let g = gate(&self.self_ctx());
        let mut night = Night {
            gate: g.name().into(),
            ..Night::default()
        };
        if g != Gate::Allowed {
            return Ok(night);
        }
        let _one = self
            .rsi
            .backlog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cfg = &self.cfg.self_improve;
        let mut st = State::read(&self.store)?;
        let tasks = self.backlog_tasks(&st)?;
        let since = st
            .read_ms
            .unwrap_or(now_ms.saturating_sub(DAY_MS))
            .max(now_ms.saturating_sub(MAX_WINDOW_MS));
        let mut obs = read::from_ledger(&self.store, since, now_ms)?;
        obs.extend(read::from_health(&self.health(), now_ms, &date(now_ms)));
        obs.extend(self.graduate_obs(&st, now_ms));
        obs.extend(self.mine_obs(now_ms, &date(now_ms)));
        obs.extend(refusals::spikes(
            &self.store,
            &st,
            &tasks,
            since,
            now_ms,
            &date(now_ms),
        ));
        // The second source, beside the others and never inside them
        // (theseus-dl4pu): the repository's own open issues. A source that
        // FAILS leaves every observation above untouched — `issue_obs` never
        // returns an error and never clears `obs` — which is the difference
        // between a backlog missing one source and a backlog gone empty.
        let before = obs.len();
        let (from_issues, issues_failed) = self.issue_obs(now_ms);
        night.issues = from_issues.len();
        night.issues_failed = issues_failed;
        obs.extend(from_issues);
        debug_assert!(obs.len() >= before, "a source only ever adds");
        let cands = read::group_with(obs, &|k| st.is_dropped(k));
        night.candidates = cands.len();
        st.read_ms = Some(now_ms);
        let mut w = Work {
            tasks,
            parent: None,
            changed: vec![],
            said: vec![],
            now: now_ms,
            st,
        };
        // An item whose newest build never had a gate run is unjudged: its
        // cause is not filed again as though the code had failed (theseus-otkwu).
        let unjudged = match super::join::rows_of(&self.store, &["self.branch.built"])? {
            Some(rows) => super::infra::unjudged_items(&rows),
            None => Default::default(),
        };
        Self::backlog_file(
            &mut w,
            &cands,
            &unjudged,
            attempts::MAX_ATTEMPTS,
            &mut night,
        );
        w.retire_stale("night", &mut night);
        w.release_keel_waits("night");
        if let Some(joins) = super::join::rows_of(&self.store, &["self.joined"])? {
            w.clear_base_reds(&joins, "night", &mut night);
        }
        w.rank(cfg.backlog_max_open as usize, "night", &mut night);
        self.backlog_write(&mut w)?;
        if gate(&self.self_ctx()) != Gate::Allowed {
            return Ok(night);
        }
        self.backlog_sweep(&mut w);
        // Nothing is built where faults are only reported (issue 160).
        if self.cfg.contribute.only_report {
            self.backlog_write(&mut w)?;
            self.backlog_tell(&w, &night);
            return Ok(night);
        }
        // While the pipeline runs, it starts the items (theseus-pw1q.16).
        let starts = match self.rsi.pipeline.runs() {
            true => 0,
            false => match cfg.backlog_starts {
                Some(_) => cfg.night_starts(0),
                None => {
                    // The sweep's endings are written first: the pipeline's
                    // queues read the record, and count the builds in flight
                    // as it does (theseus-awycv).
                    self.backlog_write(&mut w)?;
                    self.pipeline_building()?
                        .map_or(0, |building| cfg.night_starts(building))
                }
            },
        };
        self.backlog_start(&mut w, starts, &mut night, None)?;
        self.backlog_mint_start(&mut w, &mut night)?;
        self.backlog_write(&mut w)?;
        self.backlog_tell(&w, &night);
        Ok(night)
    }

    /// The one parent every item hangs under, made if it is not there yet.
    /// Called by the night's filing and by a person's (`word::self_file`),
    /// so the first item either of them files makes it.
    fn ensure_parent(w: &mut Work) {
        if w.st.parent.is_some() {
            return;
        }
        let id = task_graph::id_from(&crate::new_id("x"));
        w.parent = Some(
            task_graph::NewTask {
                id: id.clone(),
                title: PARENT_TITLE,
                objective: "The problems Theseus found in its own record, ranked, with the \
                            evidence for each."
                    .into(),
                acceptance: vec![],
                parent: None,
                deps: vec![],
                session: None,
                origin: TaskOrigin {
                    session: "self:backlog".into(),
                    principal: PRINCIPAL.into(),
                    by_model: true,
                    self_started: true,
                    because: Some("holds the problems found in its own record".into()),
                    project: None,
                },
                state: TaskState::Accepted,
            }
            .build(w.now),
        );
        w.st.parent = Some(id);
    }

    /// Phase one: the night's candidates onto the backlog.
    fn backlog_file(
        w: &mut Work,
        cands: &[Candidate],
        unjudged: &std::collections::HashSet<String>,
        cap: u32,
        night: &mut Night,
    ) {
        if !cands.is_empty() {
            Self::ensure_parent(w);
        }
        for c in cands {
            if w.st.is_dropped(&c.key) {
                night.kept_out += 1;
                continue;
            }
            // A closed item of this cause whose build was never judged: its
            // cause waits for a person (`self retry`), not for a fresh patch.
            if w.st.items.iter().any(|(id, m)| {
                m.cause == c.key
                    && unjudged.contains(id)
                    && w.tasks.get(id).is_some_and(|t| t.state.is_closed())
            }) {
                night.kept_out += 1;
                continue;
            }
            let existing =
                w.st.items
                    .iter()
                    .find(|(id, m)| {
                        m.cause == c.key && w.tasks.get(*id).is_some_and(|t| !t.state.is_closed())
                    })
                    .map(|(id, _)| id.clone());
            // A cause whose items used up their tries waits for the owner's retry, not for
            // a fresh item to start the same tries again (issue 6, condition 4).
            if existing.is_none() && w.cause_is_capped(&c.key, cap) {
                night.kept_out += 1;
                continue;
            }
            match existing {
                Some(id) => w.add(&id, c, night),
                None if c.obs.len() >= min_count(&c.key) => {
                    w.file(c, night);
                }
                None => {}
            }
        }
        // A parent made for a night that filed nothing is not written.
        if night.filed.is_empty() && w.st.items.is_empty() {
            w.parent = None;
            w.st.parent = None;
        }
    }
}

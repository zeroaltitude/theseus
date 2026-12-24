//! A panel of tasks as every surface shows it (issues 148 and 156): one group with its roles under it, each role
//! named first and its id last.
//!
//! - **The names.** `theseus-core`'s `task_panel.rs` gives each role's task the title [`title`] makes, `Writer ·
//!   round 2 ⧉ Cache design`: the role leads, so a cut row keeps it. [`role_of`] reads it back, and the older form
//!   (`⧉ Cache design · writer · round 2`) too. A view whose task is a panel's carries its [`PanelPart`], and [`named`]
//!   splits any view's name into what leads and what follows, so a surface never parses a title itself.
//! - **The group.** [`groups`] gathers the views by the panel's id: a heading, then its roles in the order they
//!   run, each role's rounds as one row with the newest on top. [`Group::folds`] is the one rule for closing it: the
//!   panel ended, and nothing in it waits for the owner or works.
//!
//! `cockpit/src/lib/panel.ts` mirrors it; `tests/fixtures/panel_groups.json` holds the cases both are tested on.

use super::shelf::Shelf;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{WorkKind, WorkState, WorkView};
use crate::{usd, Level};

/// The mark a panel's name wears.
pub const MARK: &str = "⧉";

/// A task's place in its panel, on its view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PanelPart {
    /// The panel's id (`pnl_…`): what groups it, never its title.
    pub id: String,
    /// The panel's name.
    pub title: String,
    pub role: String,
    /// The role's place among the panel's, in the order they run.
    pub order: u32,
    pub round: u32,
    /// The round the panel is in, and the most it runs.
    pub at_round: u32,
    pub rounds: u32,
    /// The role this one reviews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub check_of: Option<String>,
    /// A review's verdict line, once the panel has read it, and whether it passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub verdict: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub passed: Option<bool>,
    /// What the review said beside its verdict, in words (`a crash loses the set`); absent when it said nothing more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub finding: Option<String>,
    /// Why the panel ended: absent while it lives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ended: Option<String>,
}

/// A role as people read it: `writer` is `Writer`.
pub fn role_name(role: &str) -> String {
    let mut c = role.trim().chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// A role in a round: `Architect`, and from the second round on `Writer · round 2`.
pub fn lead(role: &str, round: u32) -> String {
    match round {
        0 | 1 => role_name(role),
        n => format!("{} · round {n}", role_name(role)),
    }
}

/// A role's task title: `Writer · round 2 ⧉ Cache design`.
pub fn title(panel: &str, role: &str, round: u32) -> String {
    format!("{} {MARK} {}", lead(role, round), panel.trim())
}

/// What a panel role's title says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub panel: String,
    pub role: String,
    pub round: u32,
}

/// The panel, role and round a task's title names; none for any other title. A task opened before issue 156 has the
/// older form.
pub fn role_of(title: &str) -> Option<Role> {
    let title = title.trim();
    let (panel, role, round) = match title.strip_prefix(MARK) {
        Some(rest) => {
            let (head, round) = rest.trim_start().rsplit_once(" · round ")?;
            let (panel, role) = head.rsplit_once(" · ")?;
            (panel, role, round.trim().parse().ok()?)
        }
        None => {
            let (head, panel) = title.split_once(&format!(" {MARK} "))?;
            match head.rsplit_once(" · round ") {
                Some((role, n)) => (panel, role, n.trim().parse().ok()?),
                None => (panel, head, 1),
            }
        }
    };
    (!panel.trim().is_empty() && !role.trim().is_empty() && !role.contains(char::is_whitespace))
        .then(|| Role {
            panel: panel.trim().into(),
            role: role.trim().into(),
            round,
        })
}

/// A view's name in two: what leads a row, a card, a tab or a channel, and the panel's name that may follow it.
/// Any task or step leads with its title.
pub fn named(v: &WorkView) -> (String, Option<String>) {
    if let Some(p) = &v.panel {
        return (lead(&p.role, p.round), Some(p.title.clone()));
    }
    match role_of(&v.title) {
        Some(r) => (lead(&r.role, r.round), Some(r.panel)),
        None => (v.title.clone(), None),
    }
}

/// A task's title with its role first, whichever form it was written in; any other title as it is.
pub fn role_first(title: &str) -> std::borrow::Cow<'_, str> {
    match role_of(title).filter(|_| title.trim_start().starts_with(MARK)) {
        Some(r) => self::title(&r.panel, &r.role, r.round).into(),
        None => title.into(),
    }
}

/// A view's name on one line, where no heading stands above it: `Writer · round 2 ⧉ Cache design`, else its title.
pub fn full_name(v: &WorkView) -> String {
    match named(v) {
        (lead, Some(panel)) => format!("{lead} {MARK} {panel}"),
        (title, None) => title,
    }
}

/// Where a panel stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupState {
    /// Something in it waits for the owner: a question, or a failure he has not dismissed.
    NeedsYou,
    Working,
    /// No role works, and the panel has not ended: its next step is the conversation's to start.
    Waiting,
    Ended,
}

/// One role of a panel: its newest task on top, its earlier rounds behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct RoleRow<'a> {
    pub role: String,
    pub newest: &'a WorkView,
    /// The newest first.
    pub earlier: Vec<&'a WorkView>,
    /// The earlier rounds that stay in sight with their row folded: those that wait for the owner, work or are paused, or
    /// have something under them that does.
    pub in_sight: Vec<&'a WorkView>,
}

/// One round of a panel in a line: what each review said of the work, and what a later round changed because of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    pub round: u32,
    /// Whether every review of it passed; none while no review of it is counted.
    pub passed: Option<bool>,
    pub words: String,
}

impl Round {
    /// `✓ round 2 · Writer changed: the set is written first · Reviewer passed it`.
    pub fn line(&self) -> String {
        let mark = match self.passed {
            Some(true) => "✓",
            Some(false) => "✗",
            None => "·",
        };
        format!("{mark} round {} · {}", self.round, self.words)
    }
}

/// What the rounds' lines are read from: one task of a panel.
#[derive(Debug, Clone, Copy)]
pub struct Ran<'a> {
    pub role: &'a str,
    pub round: u32,
    /// It is a review.
    pub check: bool,
    pub passed: Option<bool>,
    pub finding: Option<&'a str>,
    /// Its card, once it has ended.
    pub card: Option<&'a super::card::TaskCard>,
}

/// A panel's rounds, the first one first, each with something to say. A review speaks once the panel has counted it. A
/// role that ran again says what the review made it change by its own report's words; where its report does not say so,
/// what came of it, and nothing is claimed of the review.
pub fn rounds_told<'a>(ran: impl IntoIterator<Item = Ran<'a>>) -> Vec<Round> {
    let mut by: BTreeMap<u32, Vec<Ran<'a>>> = BTreeMap::new();
    for r in ran {
        by.entry(r.round.max(1)).or_default().push(r);
    }
    by.into_iter()
        .filter_map(|(round, all)| {
            let verdicts: Vec<bool> = (all.iter())
                .filter(|r| r.check)
                .filter_map(|r| r.passed)
                .collect();
            let words: Vec<String> = (all.iter())
                .filter_map(|r| {
                    let who = role_name(r.role);
                    if r.check {
                        let said = match r.passed? {
                            true => format!("{who} passed it"),
                            false => format!("{who} did not pass it"),
                        };
                        return Some(match r.finding {
                            Some(f) => format!("{said}: {f}"),
                            None => said,
                        });
                    }
                    let card = r.card.filter(|_| round > 1)?;
                    Some(match &card.after_review {
                        Some(c) => format!("{who} changed: {c}"),
                        None => format!("{who}: {}", card.outcome),
                    })
                })
                .collect();
            (!words.is_empty()).then(|| Round {
                round,
                passed: (!verdicts.is_empty()).then(|| verdicts.iter().all(|p| *p)),
                words: words.join(" · "),
            })
        })
        .collect()
}

/// A panel's group.
#[derive(Debug, Clone, PartialEq)]
pub struct Group<'a> {
    pub id: String,
    pub title: String,
    pub round: u32,
    pub rounds: u32,
    pub state: GroupState,
    pub roles: Vec<RoleRow<'a>>,
    pub spent_usd: f64,
    /// Why it ended.
    pub ended: Option<String>,
    /// The names of its tasks that wait for the owner, themselves or by something under them.
    pub waits: Vec<String>,
    /// The names of its tasks at work the same way, with `is paused` said of one the owner holds.
    pub works: Vec<String>,
    /// The failures in it and under it that he has not dismissed.
    pub failed: usize,
}

/// Whether a view waits for the owner.
pub fn needs(v: &WorkView) -> bool {
    v.attention.level == Level::NeedsYou && !v.dismissed
}

impl<'a> Group<'a> {
    /// Whether it may close to its heading alone: the panel ended, and nothing in it waits for the owner or works.
    pub fn folds(&self) -> bool {
        self.state == GroupState::Ended
    }

    /// Every task of it, role by role, the newest round first.
    pub fn tasks(&self) -> impl Iterator<Item = &'a WorkView> + '_ {
        (self.roles.iter()).flat_map(|r| std::iter::once(r.newest).chain(r.earlier.iter().copied()))
    }

    /// Where the panel is listed, as one (issue 166), from where the daemon lists its tasks: with what waits for the owner
    /// when anything in it does, with what is paused the same way, else with Agents when one of its tasks is, else in flight while it lives, and then in the
    /// drawer of the task that ended worst. None: nothing says where its tasks are.
    pub fn shelf(&self) -> Option<Shelf> {
        const WORST: [Shelf; 4] = [Shelf::Failed, Shelf::Dismissed, Shelf::Dropped, Shelf::Done];
        let has = |s: Shelf| self.tasks().any(|v| v.shelf == Some(s));
        if !self.waits.is_empty() || has(Shelf::NeedsYou) {
            Some(Shelf::NeedsYou)
        } else if has(Shelf::Paused) {
            Some(Shelf::Paused)
        } else if has(Shelf::Agents) {
            Some(Shelf::Agents)
        } else if !self.folds() {
            Some(Shelf::InFlight)
        } else {
            WORST.into_iter().find(|s| has(*s))
        }
    }

    /// Each round in a line: the reviews' verdicts, and what a later round changed.
    pub fn rounds_told(&self) -> Vec<Round> {
        rounds_told(self.tasks().filter_map(|v| {
            let p = v.panel.as_ref()?;
            Some(Ran {
                role: &p.role,
                round: p.round,
                check: p.check_of.is_some(),
                passed: p.passed,
                finding: p.finding.as_deref(),
                card: v.card.as_ref(),
            })
        }))
    }

    /// Its failures that still ask for him: `execution.dismiss` with the panel's id dismisses them as one.
    pub fn failures(&self) -> usize {
        self.failed
    }

    /// The role at work: its newest task that runs, or the one that asks.
    pub fn at_work(&self) -> Option<&'a WorkView> {
        let newest = |keep: &dyn Fn(&WorkView) -> bool| {
            (self.tasks().filter(|v| keep(v))).max_by_key(|v| (v.started_at_ms, v.id.clone()))
        };
        newest(&|v| needs(v) && !v.state.ended()).or_else(|| newest(&|v| v.state.working()))
    }

    /// `round 1 of 2 · Writer works`, `ended: every check passed in round 2`.
    pub fn standing(&self) -> String {
        let round = format!("round {} of {}", self.round, self.rounds);
        let end = self.ended.as_deref().map(|why| format!("ended: {why}"));
        match self.state {
            GroupState::NeedsYou => {
                let base = end.unwrap_or(round);
                format!("{base} · {} needs you", self.waits.join(", "))
            }
            GroupState::Ended => end.unwrap_or_else(|| "ended".into()),
            GroupState::Working => format!("{round} · {}", self.works.join(", ")),
            GroupState::Waiting => format!("{round} · waiting for the conversation to go on"),
        }
    }

    /// Its heading, one line: `⧉ Cache design · round 1 of 2 · Writer works · $0.31`.
    pub fn heading(&self) -> String {
        format!(
            "{MARK} {} · {} · {}",
            self.title,
            self.standing(),
            usd(self.spent_usd)
        )
    }
}

/// The panel tasks that `is` holds of, themselves or by anything under them, by id, each with the ids of what it holds of: a
/// question a role's own task asks is that role's to show, however its panel is folded.
fn held_by<'a>(
    views: &[&'a WorkView],
    is: impl Fn(&WorkView) -> bool,
) -> HashMap<&'a str, Vec<&'a str>> {
    let mut by_id: HashMap<&str, &WorkView> = HashMap::new();
    for v in views {
        by_id.insert(v.id.as_str(), v);
        if let (WorkKind::Conversation | WorkKind::Task, Some(s)) =
            (v.kind, v.session_id.as_deref())
        {
            by_id.insert(s, v);
        }
    }
    let mut out: HashMap<&str, Vec<&str>> = HashMap::new();
    for v in views.iter().filter(|v| is(v)) {
        let mut at = Some(*v);
        for _ in 0..32 {
            let Some(x) = at else { break };
            if x.panel.is_some() {
                out.entry(x.id.as_str()).or_default().push(v.id.as_str());
            }
            at = x.parent.as_deref().and_then(|p| by_id.get(p).copied());
        }
    }
    out
}

/// The panels among `views`, each a group, those that wait for the owner first, then the newest. A task is in the group
/// its panel's id names; one with no `panel` (a daemon before issue 156) is in none. Give it every view the surface
/// holds, not a filtered list: what waits under a role is found among them.
pub fn groups<'a>(views: impl IntoIterator<Item = &'a WorkView>) -> Vec<Group<'a>> {
    let views: Vec<&WorkView> = views.into_iter().collect();
    let mut by: BTreeMap<&str, Vec<(&PanelPart, &WorkView)>> = BTreeMap::new();
    for v in &views {
        if let (WorkKind::Task, Some(p)) = (v.kind, &v.panel) {
            by.entry(p.id.as_str()).or_default().push((p, v));
        }
    }
    if by.is_empty() {
        return Vec::new();
    }
    let waits = held_by(&views, needs);
    let failures = held_by(&views, crate::is_failure);
    let works = held_by(&views, |v| {
        v.kind == WorkKind::Task && (v.state.working() || v.state == WorkState::Unknown)
    });
    let mut out: Vec<(u64, Group<'_>)> = (by.into_values())
        .map(|all| {
            let (at, mut g) = group_of(all, &waits, &works);
            let under = g.tasks().filter_map(|v| failures.get(v.id.as_str()));
            g.failed = under.flatten().collect::<HashSet<_>>().len();
            (at, g)
        })
        .collect();
    out.sort_by_key(|(at, g)| (g.state != GroupState::NeedsYou, std::cmp::Reverse(*at)));
    out.into_iter().map(|(_, g)| g).collect()
}

/// One panel's group, and when its newest task began.
fn group_of<'a>(
    mut all: Vec<(&'a PanelPart, &'a WorkView)>,
    waits: &HashMap<&str, Vec<&str>>,
    works: &HashMap<&str, Vec<&str>>,
) -> (u64, Group<'a>) {
    all.sort_by_key(|(p, v)| (p.order, std::cmp::Reverse((p.round, v.started_at_ms))));
    // What the panel is in is its newest word: a view sent before the panel's last step says less.
    let told = (all.iter())
        .max_by_key(|(p, v)| (p.ended.is_some(), p.at_round, v.position))
        .map(|(p, _)| *p)
        .expect("a group has a task");
    let began = all
        .iter()
        .map(|(_, v)| v.started_at_ms)
        .max()
        .unwrap_or_default();
    let mut roles: Vec<RoleRow<'_>> = Vec::new();
    let (mut asks, mut at) = (Vec::new(), Vec::new());
    for (p, v) in &all {
        let waiting = waits.contains_key(v.id.as_str());
        let working = works.contains_key(v.id.as_str());
        if waiting {
            asks.push(named(v).0);
        } else if working {
            let does = if v.paused { "is paused" } else { "works" };
            at.push(format!("{} {does}", named(v).0));
        }
        match roles.last_mut().filter(|r| r.role == p.role) {
            Some(r) => {
                r.earlier.push(v);
                r.in_sight.extend((waiting || working).then_some(*v));
            }
            None => roles.push(RoleRow {
                role: p.role.clone(),
                newest: v,
                earlier: vec![],
                in_sight: vec![],
            }),
        }
    }
    let state = match (asks.is_empty(), at.is_empty(), &told.ended) {
        (false, ..) => GroupState::NeedsYou,
        (true, false, _) => GroupState::Working,
        (true, true, Some(_)) => GroupState::Ended,
        (true, true, None) => GroupState::Waiting,
    };
    let spent = all.iter().filter_map(|(_, v)| v.cost.map(|c| c.spent_usd));
    let g = Group {
        id: told.id.clone(),
        title: told.title.clone(),
        round: told.at_round,
        rounds: told.rounds,
        state,
        // An empty sum is -0.0, which prints a sign.
        spent_usd: spent.fold(0.0, |a, c| a + c),
        ended: told.ended.clone(),
        roles,
        waits: asks,
        works: at,
        failed: 0,
    };
    (began, g)
}

/// The tabs of the panel `of` is a role of: the newest task of each of its roles, in the order they run; none when
/// `of` is no panel role. A view with no `panel` (an older daemon's) is matched by its title and its parent.
pub fn tabs<'a>(views: impl Iterator<Item = &'a WorkView>, of: &WorkView) -> Vec<&'a WorkView> {
    if let Some(me) = &of.panel {
        let id = me.id.clone();
        return groups(views)
            .into_iter()
            .find(|g| g.id == id)
            .map(|g| g.roles.iter().map(|r| r.newest).collect())
            .unwrap_or_default();
    }
    let Some(me) = role_of(&of.title) else {
        return Vec::new();
    };
    let mut all: Vec<(&WorkView, Role)> = views
        .filter(|v| v.kind == WorkKind::Task && v.parent == of.parent && v.root == of.root)
        .filter_map(|v| role_of(&v.title).map(|r| (v, r)))
        .filter(|(_, r)| r.panel == me.panel)
        .collect();
    all.sort_by_key(|(v, r)| (v.started_at_ms, r.round));
    let mut out: Vec<(&WorkView, Role)> = Vec::new();
    for (v, r) in all {
        match out
            .iter_mut()
            .find(|(_, o)| o.role.eq_ignore_ascii_case(&r.role))
        {
            Some(slot) if slot.1.round <= r.round => *slot = (v, r),
            Some(_) => {}
            None => out.push((v, r)),
        }
    }
    out.into_iter().map(|(v, _)| v).collect()
}

#[cfg(test)]
#[path = "tests_panel.rs"]
mod tests;

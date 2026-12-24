//! A panel of tasks as one group in the list (issue 156): its heading, then its roles in the order they run, each named
//! first, a role's earlier rounds behind one row under it, which enter opens and closes. The rule is
//! `theseus_protocol::work::panel`'s; this turns its groups into rows. A panel that ended and asks for nothing is its
//! heading alone: enter opens it and closes it again. `x` on the heading clears the group as one, `d` dismisses its failures
//! as one, and under an open one a line for each round says what its review found and what that changed.
//!
//! Here too, whose a row is: `O` leaves out what an agent at the command line or Theseus itself started, but never a
//! row that waits for the owner, nor what it hangs from.

use std::collections::{HashMap, HashSet};

use theseus_protocol::work::card::StartedBy;
use theseus_protocol::work::panel::{self, GroupState};
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::{ExecutionView, Level, SessionKind};

use crate::board::{Board, Row};

/// A heading's row id: `panel:<the panel's id>`. It names no session.
pub const HEAD: &str = "panel:";

/// A panel, as the list draws it.
#[derive(Debug, Clone)]
pub struct Panel {
    pub id: String,
    pub words: String,
    pub state: GroupState,
    /// Where it is listed, as one (issue 166).
    pub shelf: Option<Shelf>,
    pub spent_usd: f64,
    pub roles: Vec<Line>,
    /// Each round in a line: the reviews' verdicts, and what a later round changed.
    pub rounds: Vec<String>,
    /// The failures in it that still ask for him: `d` on its heading dismisses them as one.
    pub failed: usize,
    /// Every task's session and execution, the earlier rounds with them.
    pub tasks: Vec<(String, String)>,
}

/// A row under a panel's heading.
#[derive(Debug, Clone)]
pub struct Line {
    /// What leads it: the role, and its round after the first.
    pub lead: String,
    /// Its session; `panel:<panel>#<role>` for the row a role's earlier rounds are behind.
    pub session: String,
    /// The row it is behind. None for a role's newest round, and for an earlier one with something under way or waiting.
    pub behind: Option<String>,
}

impl Line {
    /// The row a role's earlier rounds are behind, by what opens it.
    fn fold(&self) -> Option<&str> {
        self.session.strip_prefix(HEAD)
    }
}

impl Panel {
    pub fn folds(&self) -> bool {
        self.state == GroupState::Ended
    }

    /// Why it may not be cleared as one, if it may not.
    pub fn why_not_cleared(&self) -> Option<&'static str> {
        match self.state {
            GroupState::NeedsYou => Some("it waits on you"),
            GroupState::Working => Some("it is working"),
            GroupState::Waiting | GroupState::Ended => None,
        }
    }
}

/// The panels of the rows being drawn: which one a session is in, and those already drawn.
pub(crate) struct Drawn<'a> {
    pub panels: Vec<Panel>,
    pub of: HashMap<String, usize>,
    pub told: HashSet<usize>,
    pub done: &'a dyn Fn(&ExecutionView) -> bool,
}

impl Board {
    /// The panels the work board tells of, the ones cleared as one left out.
    pub fn panels(&self) -> Vec<Panel> {
        // An open drawer shows what is in it, reviewed or not.
        self.panels_with(!self.open.is_empty())
    }

    /// Where each panel's runs are drawn, by session: where the panel is listed, as one (`Group::shelf`).
    pub(crate) fn panel_shelves(&self) -> std::collections::HashMap<String, Shelf> {
        let mut out = std::collections::HashMap::new();
        for g in panel::groups(self.work.all()) {
            if let Some(s) = g.shelf() {
                let runs = g.tasks().filter_map(|v| v.session_id.clone());
                out.extend(runs.map(|r| (r, s)));
            }
        }
        out
    }

    /// The panels, those he cleared whole among them when `all` says so.
    pub(crate) fn panels_with(&self, all: bool) -> Vec<Panel> {
        panel::groups(self.work.all())
            .into_iter()
            .filter_map(|g| {
                let shelf = g.shelf();
                let sid = |v: &theseus_protocol::work::WorkView| {
                    v.session_id.clone().filter(|s| self.view(s).is_some())
                };
                let mut roles = Vec::new();
                for r in &g.roles {
                    let line = |v: &theseus_protocol::work::WorkView, behind: Option<&String>| {
                        Some(Line {
                            lead: panel::named(v).0,
                            session: sid(v)?,
                            behind: behind.cloned(),
                        })
                    };
                    roles.extend(line(r.newest, None));
                    roles.extend(r.in_sight.iter().filter_map(|v| line(v, None)));
                    let quiet = |v: &&&_| !r.in_sight.iter().any(|a| std::ptr::eq(*a, **v));
                    let key = format!("{}#{}", g.id, r.role);
                    let earlier: Vec<Line> = (r.earlier.iter().filter(quiet))
                        .filter_map(|v| line(v, Some(&key)))
                        .collect();
                    if !earlier.is_empty() {
                        roles.push(Line {
                            lead: match earlier.len() {
                                1 => "1 earlier round".into(),
                                n => format!("{n} earlier rounds"),
                            },
                            session: format!("{HEAD}{key}"),
                            behind: None,
                        });
                        roles.extend(earlier);
                    }
                }
                let tasks: Vec<(String, String)> = (g.tasks())
                    .filter_map(|v| Some((sid(v)?, v.id.clone())))
                    .collect();
                let cleared = |s: &str| self.view(s).is_some_and(|v| v.cleared_at_ms.is_some());
                let gone = !all
                    && g.state != GroupState::NeedsYou
                    && g.state != GroupState::Working
                    && tasks.iter().all(|(s, _)| cleared(s));
                (!roles.is_empty() && !gone).then(|| Panel {
                    // Its id last, for `theseus panel ID`.
                    words: format!(
                        "{} {} · {} · {}",
                        panel::MARK,
                        g.title,
                        g.standing(),
                        theseus_client::render::task_tree::short_id(&g.id)
                    ),
                    rounds: g.rounds_told().iter().map(panel::Round::line).collect(),
                    failed: g.failures(),
                    state: g.state,
                    shelf,
                    spent_usd: g.spent_usd,
                    roles,
                    tasks,
                    id: g.id,
                })
            })
            .collect()
    }

    /// The panel whose heading is `row`, a reviewed one too: a search and a drawer show it.
    pub fn panel_of_row(&self, row: &str) -> Option<Panel> {
        let id = row.strip_prefix(HEAD)?;
        self.panels_with(true).into_iter().find(|p| p.id == id)
    }

    /// The panel the session `sid` is a role of.
    pub fn panel_of(&self, sid: &str) -> Option<Panel> {
        (self.panels().into_iter()).find(|p| p.tasks.iter().any(|(s, _)| s == sid))
    }

    /// The panels of the rows to be drawn; `all` for a list that holds reviewed ones too, as a search and a drawer do.
    pub(crate) fn drawn<'a>(
        &self,
        done: &'a dyn Fn(&ExecutionView) -> bool,
        all: bool,
    ) -> Drawn<'a> {
        let panels = self.panels_with(all || !self.open.is_empty());
        let mut of = HashMap::new();
        for (n, p) in panels.iter().enumerate() {
            of.extend(p.tasks.iter().map(|(s, _)| (s.clone(), n)));
        }
        Drawn {
            panels,
            of,
            told: HashSet::new(),
            done,
        }
    }

    /// The row of a panel's heading.
    pub(crate) fn heading(&self, p: &Panel, depth: usize, last: bool, d: &Drawn<'_>) -> Row {
        let new = |s: &str| self.view(s).is_some_and(d.done);
        Row {
            session_id: format!("{HEAD}{}", p.id),
            depth,
            last,
            level: match p.state {
                GroupState::NeedsYou => Level::NeedsYou,
                GroupState::Working => Level::Working,
                GroupState::Waiting => Level::Ready,
                GroupState::Ended => Level::Idle,
            },
            done: p.folds() && p.tasks.iter().any(|(s, _)| new(s)),
            dismissed: false,
            cleared: false,
            label: crate::glyph::tidy(&p.words).into_owned(),
            name: String::new(),
            spent_usd: p.spent_usd,
            folded: 0,
            facts: None,
            kind: None,
            under: match !p.folds() || self.open_panels.contains(&p.id) {
                true => p.rounds.clone(),
                false => Vec::new(),
            },
        }
    }

    /// The role the session `sid` has in a panel, as the work board tells it.
    pub fn panel_role(&self, sid: &str) -> Option<&str> {
        Some(self.work.of_session(sid)?.panel.as_ref()?.role.as_str())
    }

    /// The rows that show under a panel's heading: a panel that ended shows none until it is opened, and a role's earlier
    /// rounds wait behind their row. One that `text` finds shows whatever is closed.
    pub(crate) fn lines(&self, p: &Panel, text: &str) -> Vec<Line> {
        let open = !p.folds() || self.open_panels.contains(&p.id);
        let found = |l: &Line| {
            !text.is_empty()
                && (l.lead.to_lowercase().contains(text)
                    || (self.view(&l.session)).is_some_and(|v| self.matches(v, text)))
        };
        let behind = |l: &Line| (l.behind.as_ref()).is_none_or(|k| self.open_panels.contains(k));
        (p.roles.iter())
            .filter(|l| open && behind(l) || l.fold().is_none() && found(l))
            .cloned()
            .collect()
    }

    /// The row a role's earlier rounds are behind.
    pub(crate) fn earlier_row(&self, l: &Line, depth: usize, last: bool) -> Option<Row> {
        let open = self.open_panels.contains(l.fold()?);
        Some(Row {
            session_id: l.session.clone(),
            depth,
            last,
            level: Level::Idle,
            done: false,
            dismissed: false,
            cleared: false,
            label: format!("{} {}", if open { '▾' } else { '▸' }, l.lead),
            name: String::new(),
            spent_usd: 0.0,
            folded: 0,
            facts: None,
            kind: None,
            under: Vec::new(),
        })
    }

    /// Enter on a heading, or on the row earlier rounds are behind: it opens, and closes again.
    pub fn toggle_panel(&mut self, id: &str) {
        if !self.open_panels.remove(id) {
            self.open_panels.insert(id.to_string());
        }
    }

    /// The session `sid` is about to be looked at: its panel opens, so its row is in the list.
    pub fn open_panel_of(&mut self, sid: &str) {
        if let Some(p) = self.panel_of(sid) {
            let behind = p.roles.into_iter().find(|l| l.session == sid);
            self.open_panels.extend(behind.and_then(|l| l.behind));
            self.open_panels.insert(p.id);
        }
    }

    /// Whether `v` is not the owner's own work: an agent's or Theseus's own, or under one of theirs.
    pub fn others(&self, v: &ExecutionView) -> bool {
        let by_info = (self.info(&v.session_id)).and_then(|i| i.started.as_ref());
        let by_view = (self.work.of_session(&v.session_id)).and_then(|w| w.started.as_ref());
        by_info.or(by_view).is_some_and(|s| s.others)
    }

    /// Whether the owner holds the task `sid`, as the work board tells it.
    pub(crate) fn paused(&self, sid: &str) -> bool {
        let held = |w: &theseus_protocol::work::WorkView| w.paused && !w.state.ended();
        self.work.of_session(sid).is_some_and(held)
    }

    /// A one-question run an agent made from the command line and never came back to.
    pub fn agents_ask(&self, v: &ExecutionView) -> bool {
        v.kind == SessionKind::Conversation
            && (self.info(&v.session_id)).is_some_and(|i| {
                let agent = (i.started.as_ref()).is_some_and(|s| s.by == StartedBy::Agent);
                agent && i.turns <= 1 && i.pending_confirms == 0
            })
    }
}

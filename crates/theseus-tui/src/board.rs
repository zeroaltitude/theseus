//! The board (design `stage2` §2.4): every session the TUI knows, as
//! `executions.watch`'s snapshot and its events tell it, applied by the
//! position rule; each session's title, from `session.list`; and the questions
//! waiting for the operator. The sidebar's rows and its trees are read from
//! it.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::panels::Drawn;
use crate::work::{Facts, Work};
use theseus_client::names;
use theseus_protocol::work::kinds::Kind;
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::{
    Attention, ConfirmRequest, ConfirmResolved, ExecutionView, ExecutionsWatchResult, Level,
    PendingConfirm, SessionInfo, SessionKind,
};

/// How many resolved questions the board remembers, so a `confirm.requested`
/// that arrives after its own `confirm.resolved` is not shown again.
const RESOLVED_KEPT: usize = 256;

/// The deepest tree the sidebar draws. Depth is one today (DD7); the view
/// does not assume it, and a loop in the parents cannot hang it.
const MAX_DEPTH: usize = 8;

#[derive(Debug, Default)]
pub struct Board {
    /// Each session's execution, as its latest view (one execution per
    /// session, spec §3.2a).
    views: HashMap<String, ExecutionView>,
    /// Titles, kinds, and models, from `session.list`.
    sessions: HashMap<String, SessionInfo>,
    /// Sessions whose title was asked for, with the turns each view had
    /// then: one is asked again only when its turns grow (theseus-0n1v).
    asked: HashMap<String, u64>,
    /// The questions waiting, whole, by correlation id.
    confirms: HashMap<String, ConfirmRequest>,
    resolved: VecDeque<String>,
    /// The order in which sessions were first seen: a task with no creation
    /// time sorts by it.
    seen_order: HashMap<String, u64>,
    next_seen: u64,
    /// Since a connect, until its first snapshot: the sessions an event has
    /// updated on the new connection. That snapshot is the truth for every
    /// other session, even at a lower position (a daemon on another store).
    reconnected: Option<HashSet<String>>,
    /// What `work.watch` says of the sessions: the words of a row.
    pub work: Work,
    /// The ended panels whose roles show (`panels.rs`).
    pub(crate) open_panels: HashSet<String>,
    /// The drawers that are open (`O`, issue 166): none, and the list shows what matters now.
    pub open: std::collections::BTreeSet<Shelf>,
    /// Those he keeps open (`list.kept`): they stand with what matters now while none is opened.
    pub kept: std::collections::BTreeSet<Shelf>,
}

/// One row of the sidebar.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub session_id: String,
    /// 0 for a top-level session; a task sits one deeper than its parent.
    pub depth: usize,
    /// The last child of its parent (`└`), else `├`.
    pub last: bool,
    pub level: Level,
    /// Done until seen (the client's rule, design §2.2).
    pub done: bool,
    /// A failed task the owner dismissed: it reads `✗ dismissed`, never done.
    pub dismissed: bool,
    /// The owner cleared it from the list (issue 139): shown only by the
    /// cleared filter, or as the parent of a row that shows.
    pub cleared: bool,
    /// What it needs, as the sidebar says it: `confirm proc.run`, `turn 2`.
    pub label: String,
    pub name: String,
    pub spent_usd: f64,
    /// Idle tasks folded under this row.
    pub folded: usize,
    /// What the work board says of it, while the daemon has one (theseus-k2vca).
    pub facts: Option<Facts>,
    /// What kind of thing it is, by the one table every surface reads (issue 158): its sign stands before its name. None for
    /// a row that is no piece of work, and for a panel's heading, whose words begin with its sign.
    pub kind: Option<Kind>,
    /// Lines under it: each round of an open panel, under its heading.
    pub under: Vec<String>,
}

/// Which sessions the sidebar shows: all of them as a tree, or only one level
/// (herdr's b/w/i/d), as a flat list in queue order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Only {
    #[default]
    All,
    NeedsYou,
    Working,
    Ready,
    Done,
    /// The rows the owner cleared (issue 139): `C`, and `u` brings one back.
    Cleared,
}

impl Only {
    pub fn word(self) -> &'static str {
        match self {
            Only::All => "all",
            Only::NeedsYou => "needs you",
            Only::Working => "working",
            Only::Ready => "ready",
            Only::Done => "done",
            Only::Cleared => "cleared",
        }
    }
}

/// A question as the board holds it: whole (from `confirm.requested` or a
/// snapshot), or only the brief a view carries while the whole one is asked
/// for.
#[derive(Debug, Clone, Copy)]
pub enum Question<'a> {
    Whole(&'a ConfirmRequest),
    Brief(&'a PendingConfirm),
}

impl Question<'_> {
    pub fn correlation_id(&self) -> &str {
        match self {
            Question::Whole(c) => &c.correlation_id,
            Question::Brief(p) => &p.correlation_id,
        }
    }

    pub fn expires_at_ms(&self) -> u64 {
        match self {
            Question::Whole(c) => crate::held::deadline_of(c),
            Question::Brief(p) => p.expires_at_ms,
        }
    }

    /// When a held question's label (`waiting 12 min`) next changes, if it is
    /// one the card counts the wait of.
    pub fn next_label_change(&self, now_ms: u64) -> Option<u64> {
        match self {
            Question::Whole(c) => crate::held::next_change(c, now_ms),
            Question::Brief(_) => None,
        }
    }

    /// Whether this connection may answer it (the place rule). A question
    /// heard on the push says nothing, and reads yes: the daemon's refusal
    /// still says where to answer instead.
    pub fn may_answer(&self) -> bool {
        !matches!(self, Question::Whole(c) if c.may_answer == Some(false))
    }

    /// The option a plain yes sends (`work.answer`): the first it offers, or
    /// by its kind when the daemon sent none (a brief).
    pub fn yes(&self) -> &str {
        match self {
            Question::Whole(c) => c.yes_option().map_or(
                if c.budget.is_some() {
                    "reset"
                } else {
                    "approve"
                },
                |o| o.id.as_str(),
            ),
            Question::Brief(p) if p.budget => "reset",
            Question::Brief(_) => "approve",
        }
    }

    /// Whether it is a question with options (`owner_ask`, theseus-j7cje):
    /// answered by choosing one, with the keys 1 to 6.
    pub fn is_ask(&self) -> bool {
        matches!(self, Question::Whole(c) if c.options.iter().any(|o| o.id.starts_with("choice:")))
    }

    /// The answer id of option `n` (from 1) of a question with options.
    pub fn choice(&self, n: usize) -> Option<&str> {
        let Question::Whole(c) = self else {
            return None;
        };
        c.options
            .iter()
            .filter(|o| o.id.starts_with("choice:") && o.id != "choice:other")
            .nth(n.checked_sub(1)?)
            .map(|o| o.id.as_str())
    }
}

/// How many sessions need you, work, failed, and are done until seen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub needs: usize,
    pub working: usize,
    pub failed: usize,
    pub done: usize,
}

/// What an applied view moved: its session's level before it, if the board
/// held the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub before: Option<Level>,
}

impl Board {
    /// Apply a view by the position rule (design §2.4): only if its position
    /// is greater than the last one applied for its session's execution.
    /// What it moved, if it was applied.
    pub fn apply(&mut self, v: ExecutionView) -> Option<Moved> {
        let before = match self.views.get(&v.session_id) {
            Some(old) if v.position <= old.position => return None,
            Some(old) => Some(old.attention.level),
            None => None,
        };
        if let Some(touched) = self.reconnected.as_mut() {
            touched.insert(v.session_id.clone());
        }
        self.put(v);
        Some(Moved { before })
    }

    fn put(&mut self, v: ExecutionView) {
        self.note_seen(&v.session_id);
        // A question the newer view no longer lists was answered or closed,
        // unless it was asked after this view (its event came first).
        self.confirms.retain(|_, c| {
            c.session_id != v.session_id
                || c.requested_at_ms >= v.at_ms
                || v.pending
                    .iter()
                    .any(|p| p.correlation_id == c.correlation_id)
        });
        self.views.insert(v.session_id.clone(), v);
    }

    /// A new connection: its first snapshot replaces what the board held,
    /// but for the sessions an event updates before it arrives.
    pub fn reconnected(&mut self) {
        self.reconnected = Some(HashSet::new());
    }

    /// Take `executions.watch`'s answer: its questions, then its views by the
    /// position rule. The first after a connect is the truth instead: the
    /// views and questions it lacks go, unless an event on the new connection
    /// brought them. Returns the views it took.
    pub fn snapshot(&mut self, snap: ExecutionsWatchResult) -> Vec<ExecutionView> {
        let mut took = Vec::new();
        let Some(touched) = self.reconnected.take() else {
            for c in snap.confirms {
                self.confirm_requested(c);
            }
            for v in snap.executions {
                if self.apply(v.clone()).is_some() {
                    took.push(v);
                }
            }
            return took;
        };
        let listed: HashSet<String> = snap
            .executions
            .iter()
            .map(|v| v.session_id.clone())
            .collect();
        self.views
            .retain(|sid, _| listed.contains(sid) || touched.contains(sid));
        let asked: HashSet<String> = snap
            .confirms
            .iter()
            .map(|c| c.correlation_id.clone())
            .collect();
        self.confirms
            .retain(|id, c| asked.contains(id) || touched.contains(&c.session_id));
        for c in snap.confirms {
            self.confirm_requested(c);
        }
        for v in snap.executions {
            if !touched.contains(&v.session_id) {
                self.put(v.clone());
                took.push(v);
            } else if self.apply(v.clone()).is_some() {
                took.push(v);
            }
        }
        took
    }

    /// Every view the board holds.
    pub fn views(&self) -> impl Iterator<Item = &ExecutionView> {
        self.views.values()
    }

    /// The executions the board holds, by id.
    pub fn execution_ids(&self) -> HashSet<&str> {
        self.views
            .values()
            .map(|v| v.execution_id.as_str())
            .collect()
    }

    pub fn confirm_requested(&mut self, c: ConfirmRequest) {
        if self.resolved.contains(&c.correlation_id) {
            return;
        }
        // A view newer than the question that does not list it: answered.
        if let Some(v) = self.views.get(&c.session_id) {
            if v.at_ms > c.requested_at_ms
                && !v
                    .pending
                    .iter()
                    .any(|p| p.correlation_id == c.correlation_id)
            {
                return;
            }
        }
        self.note_seen(&c.session_id);
        self.confirms.insert(c.correlation_id.clone(), c);
    }

    pub fn confirm_resolved(&mut self, r: &ConfirmResolved) {
        self.confirms.remove(&r.correlation_id);
        if self.resolved.len() >= RESOLVED_KEPT {
            self.resolved.pop_front();
        }
        self.resolved.push_back(r.correlation_id.clone());
    }

    /// Titles from `session.list`.
    pub fn titles(&mut self, sessions: Vec<SessionInfo>) {
        for s in sessions {
            self.asked.entry(s.session_id.clone()).or_insert(0);
            self.sessions.insert(s.session_id.clone(), s);
        }
    }

    /// The sessions to ask `session.list` about, each marked asked at its
    /// view's stage: one seen for the first time; one whose answer lacked
    /// its name (its first view can come before its record is written, and a
    /// title is written with its first turn), once its turns grow or its turn
    /// settles; and the session `focus` names while its answer's turns lag
    /// its view's, so a message typed to it continues on the profile its last
    /// turn ran on (theseus-0n1v). At most two asks a session a turn, never
    /// one a frame.
    pub fn untitled(&mut self, focus: Option<&str>) -> Vec<String> {
        let mut ids: Vec<String> = self
            .views
            .values()
            .filter(|v| match self.asked.get(&v.session_id) {
                None => true,
                Some(at) if stage(v) > *at => {
                    let info = self.sessions.get(&v.session_id);
                    let named = info.is_some_and(|s| {
                        names::words(v.kind, s.label.as_deref(), s.title.as_deref()).is_some()
                    });
                    let lags = focus == Some(v.session_id.as_str())
                        && info.is_none_or(|s| s.turns < v.turns);
                    !named || lags
                }
                Some(_) => false,
            })
            .map(|v| v.session_id.clone())
            .collect();
        ids.sort();
        for sid in &ids {
            let at = self.views.get(sid).map_or(0, stage);
            self.asked.insert(sid.clone(), at);
        }
        ids
    }

    /// Forget which titles were asked for and not answered (a reconnect asks
    /// again).
    pub fn ask_again(&mut self) {
        self.asked = self
            .sessions
            .keys()
            .map(|sid| (sid.clone(), self.views.get(sid).map_or(0, stage)))
            .collect();
    }

    /// A question a view lists that the board does not hold whole: asked for
    /// with `confirm.list`.
    pub fn missing_questions(&self) -> bool {
        self.views.values().any(|v| {
            v.pending
                .iter()
                .any(|p| !self.confirms.contains_key(&p.correlation_id))
        })
    }

    pub fn len(&self) -> usize {
        self.views.len()
    }

    /// A session's latest view.
    pub fn view(&self, sid: &str) -> Option<&ExecutionView> {
        self.views.get(sid)
    }

    /// A session's questions, in its view's order (a budget question first),
    /// then any asked after the view.
    pub fn questions(&self, sid: &str) -> Vec<Question<'_>> {
        let Some(v) = self.views.get(sid) else {
            return Vec::new();
        };
        let mut out: Vec<Question<'_>> = v
            .pending
            .iter()
            .map(|p| match self.confirms.get(&p.correlation_id) {
                Some(c) => Question::Whole(c),
                None => Question::Brief(p),
            })
            .collect();
        let mut later: Vec<&ConfirmRequest> = self
            .confirms
            .values()
            .filter(|c| {
                c.session_id == sid
                    && !v
                        .pending
                        .iter()
                        .any(|p| p.correlation_id == c.correlation_id)
            })
            .collect();
        later.sort_by_key(|c| (c.requested_at_ms, c.correlation_id.clone()));
        out.extend(later.into_iter().map(Question::Whole));
        out
    }

    /// The attention queue (design §2.2's order): every session that needs
    /// you, the longest waiting first, then every one done until seen, the
    /// most recent first.
    pub fn queue(&self, done: &dyn Fn(&ExecutionView) -> bool) -> Vec<String> {
        let hidden = self.hidden();
        let mut q: Vec<&ExecutionView> = self
            .views
            .values()
            .filter(|v| !hidden.contains(v.session_id.as_str()))
            .filter(|v| v.attention.level == Level::NeedsYou || done(v))
            .collect();
        q.sort_by(|a, b| queue_order(a, done(a), b, done(b)));
        q.into_iter().map(|v| v.session_id.clone()).collect()
    }

    /// A session's title, kind, and model, as `session.list` said.
    pub fn info(&self, sid: &str) -> Option<&SessionInfo> {
        self.sessions.get(sid)
    }

    /// The questions the board holds whole for a session, by correlation id.
    #[cfg(test)]
    pub fn confirm_ids(&self, sid: &str) -> Vec<String> {
        let mut ids: Vec<String> = self
            .confirms
            .values()
            .filter(|c| c.session_id == sid)
            .map(|c| c.correlation_id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// A session's name in the sidebar, its notices and its prompts, by the
    /// clients' one rule (`theseus_client::names`, theseus-0n1v): a task's
    /// title, a conversation's label or title, else its kind and the end of
    /// its id.
    pub fn name(&self, sid: &str) -> String {
        let info = self.sessions.get(sid);
        let kind = self
            .views
            .get(sid)
            .map(|v| v.kind)
            .or(info.map(|s| s.kind))
            .unwrap_or(SessionKind::Conversation);
        let (label, title) = (
            info.and_then(|s| s.label.as_deref()),
            info.and_then(|s| s.title.as_deref()),
        );
        // The daemon's own title names a session `session.list` has not
        // answered for yet (or never will: a task's row is made of it).
        let name = match (names::words(kind, label, title), self.work.title(sid)) {
            (None, Some(t)) => names::name(kind, None, Some(t), sid),
            _ => names::name(kind, label, title, sid),
        };
        crate::glyph::tidy(&name).into_owned()
    }

    /// The sidebar: with `Only::All` and no text, every session as a tree (a
    /// task under its parent, oldest first, folded when idle), each tree in
    /// queue order by its most urgent session (the rollup); otherwise the
    /// sessions that match, as a flat list in queue order.
    pub fn rows(&self, only: Only, text: &str, done: &dyn Fn(&ExecutionView) -> bool) -> Vec<Row> {
        let mut rows = self.rows_of(only, text, done);
        if self.work.live {
            let jobs = self.work.jobs();
            for row in &mut rows {
                row.facts = self
                    .views
                    .get(&row.session_id)
                    .and_then(|v| self.work.facts(&row.session_id, v.attention.level, &jobs));
            }
        }
        rows
    }

    fn rows_of(&self, only: Only, text: &str, done: &dyn Fn(&ExecutionView) -> bool) -> Vec<Row> {
        let text = text.trim().to_lowercase();
        // `d` opens Done for as long as it is on; a search looks in every drawer.
        let hidden = match only {
            Only::Done => self.hidden_with(&[Shelf::Done, Shelf::Dismissed].into()),
            _ if !text.is_empty() => HashSet::new(),
            _ => self.hidden(),
        };
        if only != Only::All || !text.is_empty() {
            let mut flat: Vec<&ExecutionView> = self
                .views
                .values()
                .filter(|v| {
                    let d = done(v);
                    let shown = !hidden.contains(v.session_id.as_str());
                    let level_ok = match only {
                        Only::All => shown,
                        Only::NeedsYou => shown && v.attention.level == Level::NeedsYou,
                        Only::Working => shown && !d && v.attention.level == Level::Working,
                        Only::Ready => shown && !d && v.attention.level == Level::Ready,
                        // A drawer, as `O` opens them: what waits for him stands above it.
                        Only::Done => shown && (d || v.attention.level == Level::NeedsYou),
                        Only::Cleared => v.cleared_at_ms.is_some(),
                    };
                    level_ok && (text.is_empty() || self.matches(v, &text))
                })
                .collect();
            flat.sort_by(|a, b| queue_order(a, done(a), b, done(b)));
            // A panel with a row that matches shows whole: a role that reported stays beside the one at work.
            let mut d = self.drawn(done, only == Only::Done || !text.is_empty());
            let mut out = Vec::new();
            // Each find of a search says which drawer it is in, a panel as one.
            let find = |s: Option<Shelf>, row: &mut Row| {
                if let Some(s) = s.filter(|s| !text.is_empty() && !s.is_now()) {
                    row.label = format!("{} · in {}", row.label, s.name());
                }
            };
            for v in flat {
                let at = d.of.get(&v.session_id).copied();
                let Some(n) = at.filter(|_| only != Only::Cleared) else {
                    let mut row = self.row(v, 0, true, done(v), 0);
                    find(self.shelf(v), &mut row);
                    out.push(row);
                    continue;
                };
                if d.told.insert(n) {
                    let p = d.panels[n].clone();
                    let mut head = self.heading(&p, 0, true, &d);
                    find(p.shelf, &mut head);
                    out.push(head);
                    let lines = self.lines(&p, &text);
                    for (i, l) in lines.iter().enumerate() {
                        let last = i + 1 == lines.len();
                        out.extend(self.earlier_row(l, 1, last));
                        if let Some(v) = self.views.get(&l.session) {
                            let mut row = self.row(v, 1, last, done(v), 0);
                            row.name.clone_from(&l.lead);
                            out.push(row);
                        }
                    }
                }
            }
            return out;
        }
        let mut children: HashMap<&str, Vec<&ExecutionView>> = HashMap::new();
        let mut roots = Vec::new();
        for v in self.views.values() {
            if hidden.contains(v.session_id.as_str()) {
                continue;
            }
            match v.parent_session_id.as_deref() {
                Some(p) if self.views.contains_key(p) && p != v.session_id => {
                    children.entry(p).or_default().push(v)
                }
                _ => roots.push(v),
            }
        }
        for kids in children.values_mut() {
            kids.sort_by_key(|v| (self.created(&v.session_id), v.session_id.clone()));
        }
        roots.sort_by(|a, b| {
            let (ua, ub) = (urgent(a, &children, done, 0), urgent(b, &children, done, 0));
            queue_order(ua, done(ua), ub, done(ub)).then_with(|| a.session_id.cmp(&b.session_id))
        });
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let mut d = self.drawn(done, false);
        for root in roots {
            self.walk(root, 0, true, &children, &mut d, &mut visited, &mut out);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn walk<'a>(
        &'a self,
        v: &'a ExecutionView,
        depth: usize,
        last: bool,
        children: &HashMap<&str, Vec<&'a ExecutionView>>,
        d: &mut Drawn<'_>,
        visited: &mut HashSet<&'a str>,
        out: &mut Vec<Row>,
    ) {
        if !visited.insert(v.session_id.as_str()) || depth > MAX_DEPTH {
            return;
        }
        let kids = children
            .get(v.session_id.as_str())
            .map(Vec::as_slice)
            .unwrap_or_default();
        // An idle task folds: nothing more will happen in it, and it was seen. A panel's is in its group.
        let in_panel = |k: &ExecutionView| d.of.contains_key(&k.session_id);
        // What he opened a drawer for is drawn, not folded.
        let asked = |k: &ExecutionView| {
            self.shelf(k)
                .is_some_and(|s| self.open.contains(&s) || self.kept.contains(&s))
        };
        let (shown, folded): (Vec<&ExecutionView>, Vec<&ExecutionView>) = kids
            .iter()
            .copied()
            .partition(|k| in_panel(k) || asked(k) || !self.rests(k, children, d, depth));
        out.push(self.row(v, depth, last, (d.done)(v), folded.len()));
        let n = shown.len();
        for (i, k) in shown.into_iter().enumerate() {
            let Some(at) = d.of.get(&k.session_id).copied() else {
                self.walk(k, depth + 1, i + 1 == n, children, d, visited, out);
                continue;
            };
            if !d.told.insert(at) {
                continue;
            }
            let p = d.panels[at].clone();
            out.push(self.heading(&p, depth + 1, i + 1 == n, d));
            let lines = self.lines(&p, "");
            for (i, l) in lines.iter().enumerate() {
                let last = i + 1 == lines.len();
                out.extend(self.earlier_row(l, depth + 2, last));
                let row = out.len();
                if let Some(v) = self.views.get(&l.session) {
                    self.walk(v, depth + 2, last, children, d, visited, out);
                }
                if let Some(r) = out.get_mut(row) {
                    r.name.clone_from(&l.lead);
                }
            }
        }
    }

    /// Whether `v` and everything under it is at rest and seen. A paused task is at rest too, and the owner's to let go on:
    /// neither it nor what it hangs from folds, and so with a panel that has not ended.
    fn rests(
        &self,
        v: &ExecutionView,
        children: &HashMap<&str, Vec<&ExecutionView>>,
        d: &Drawn<'_>,
        depth: usize,
    ) -> bool {
        let live = (d.of.get(&v.session_id)).is_some_and(|n| !d.panels[*n].folds());
        let kids = children.get(v.session_id.as_str());
        v.attention.level == Level::Idle
            && !(d.done)(v)
            && !live
            && !self.paused(&v.session_id)
            && (depth > MAX_DEPTH
                || (kids.into_iter().flatten()).all(|k| self.rests(k, children, d, depth + 1)))
    }

    fn row(&self, v: &ExecutionView, depth: usize, last: bool, done: bool, folded: usize) -> Row {
        Row {
            session_id: v.session_id.clone(),
            depth,
            last,
            level: v.attention.level,
            done,
            dismissed: v.dismissed && v.state == "failed",
            cleared: v.cleared_at_ms.is_some(),
            label: if done {
                "done".to_string()
            } else if v.dismissed && v.state == "failed" {
                "dismissed".to_string()
            } else {
                short_label(&v.attention)
            },
            name: self.name(&v.session_id),
            spent_usd: v.spent_usd,
            folded,
            facts: None,
            kind: Some(match v.kind {
                SessionKind::Conversation => Kind::Conversation,
                SessionKind::Task if self.panel_role(&v.session_id).is_some() => Kind::Role,
                SessionKind::Task => Kind::Run,
            }),
            under: Vec::new(),
        }
    }

    pub(crate) fn matches(&self, v: &ExecutionView, text: &str) -> bool {
        self.name(&v.session_id).to_lowercase().contains(text)
            || v.session_id.to_lowercase().contains(text)
            || v.attention.label.to_lowercase().contains(text)
    }

    /// When a session was created, as `session.list` said; else the order in
    /// which the board first saw it.
    fn created(&self, sid: &str) -> u64 {
        self.sessions
            .get(sid)
            .map(|s| s.created_at_unix_ms)
            .filter(|ms| *ms > 0)
            .unwrap_or_else(|| self.seen_order.get(sid).copied().unwrap_or(u64::MAX))
    }

    fn note_seen(&mut self, sid: &str) {
        if !self.seen_order.contains_key(sid) {
            self.seen_order.insert(sid.to_string(), self.next_seen);
            self.next_seen += 1;
        }
    }

    /// The header's counts (theseus-k2vca), each session in one: what needs
    /// you (a failure is counted apart), what works, what failed, and what is
    /// done until seen, though its line lies in the drawer Done already: what ends does not vanish (issue 166).
    pub fn tally(&self, done: &dyn Fn(&ExecutionView) -> bool) -> Tally {
        let mut t = Tally::default();
        let hidden = self.hidden();
        for v in self.views.values() {
            // One that he cleared, or that lies under one he cleared, is told no more.
            let up = |x: &&ExecutionView| {
                let p = x.parent_session_id.as_deref()?;
                self.views.get(p)
            };
            let mut above = std::iter::successors(Some(v), up).take(self.views.len());
            let told = self.shelf(v) == Some(Shelf::Done)
                && done(v)
                && above.all(|x| x.cleared_at_ms.is_none());
            if hidden.contains(v.session_id.as_str()) && !told {
                continue;
            }
            // One he dismissed asks for nothing, so it is counted nowhere (issue 155).
            if v.state == "failed" && !v.dismissed {
                t.failed += 1;
            } else if v.attention.level == Level::NeedsYou {
                t.needs += 1;
            } else if done(v) {
                t.done += 1;
            } else if v.attention.level == Level::Working {
                t.working += 1;
            }
        }
        t
    }
}

impl Board {
    /// The sessions the list leaves out (issue 139): each the owner cleared,
    /// and the rows under it, but for a row that needs you or works, which
    /// shows with the rows above it (a task under a cleared conversation that
    /// asks brings the conversation back into the tree).
    pub fn hidden(&self) -> HashSet<&str> {
        self.hidden_with(&self.open)
    }

    /// Where `v` is listed, as the daemon says it.
    pub fn shelf(&self, v: &ExecutionView) -> Option<Shelf> {
        let by_work = || (self.work.of_session(&v.session_id)).and_then(|w| w.shelf);
        let by_info = || self.info(&v.session_id).and_then(|i| i.shelf);
        v.shelf.or_else(by_work).or_else(by_info)
    }

    /// How many are in each drawer: a panel is one, wherever its runs are, as the list draws it.
    pub fn drawers(&self) -> Vec<(Shelf, usize)> {
        let panels = self.panels_with(true);
        let member: HashSet<&str> = (panels.iter())
            .flat_map(|p| p.tasks.iter().map(|(s, _)| s.as_str()))
            .collect();
        let alone = self
            .views
            .values()
            .filter(|v| !member.contains(v.session_id.as_str()));
        let mut at: Vec<Option<Shelf>> = alone.map(|v| self.shelf(v)).collect();
        at.extend(panels.iter().map(|p| p.shelf));
        (Shelf::ALL.into_iter().filter(|s| !s.is_now()))
            .map(|d| (d, at.iter().filter(|s| **s == Some(d)).count()))
            .collect()
    }

    fn hidden_with(&self, open: &std::collections::BTreeSet<Shelf>) -> HashSet<&str> {
        // A panel's run is where its panel is, which is one thing in one place.
        let runs = self.panel_shelves();
        let place = |v: &ExecutionView| {
            let of_panel = runs.get(v.session_id.as_str()).copied();
            of_panel.or_else(|| self.shelf(v))
        };
        // With no drawer open, what is now; what needs the owner always; and one the daemon has not placed is never hidden.
        let shows = |v: &ExecutionView| {
            place(v).is_none_or(|s| {
                let now = || s.is_now() || self.kept.contains(&s);
                s == Shelf::NeedsYou || open.contains(&s) || (open.is_empty() && now())
            })
        };
        // What the list shows of a row is drawn under the rows above it, wherever they are listed themselves. A row he
        // cleared keeps none, unless it needs him, works or is paused.
        let keeps = |v: &ExecutionView| {
            let works = matches!(v.attention.level, Level::NeedsYou | Level::Working);
            let placed = place(v).is_some() && (v.cleared_at_ms.is_none() || !open.is_empty());
            (works || placed || self.paused(&v.session_id)) && shows(v)
        };
        fn up(v: &ExecutionView) -> Option<&str> {
            v.parent_session_id.as_deref()
        }
        let mut kept: HashSet<&str> = HashSet::new();
        for v in self.views.values() {
            if keeps(v) {
                kept.insert(v.session_id.as_str());
                let mut at = up(v);
                for _ in 0..MAX_DEPTH {
                    let Some(p) = at else { break };
                    kept.insert(p);
                    at = self.views.get(p).and_then(up);
                }
            }
        }
        let mut hidden = HashSet::new();
        for v in self.views.values() {
            if kept.contains(v.session_id.as_str()) {
                continue;
            }
            if !shows(v) {
                hidden.insert(v.session_id.as_str());
                continue;
            }
            // An open drawer shows what is in it, reviewed or not.
            if !open.is_empty() {
                continue;
            }
            let mut at = Some(v);
            for _ in 0..=MAX_DEPTH {
                let Some(x) = at else { break };
                if x.cleared_at_ms.is_some() {
                    hidden.insert(v.session_id.as_str());
                    break;
                }
                at = up(x).and_then(|p| self.views.get(p));
            }
        }
        hidden
    }

    /// The sessions under `sid` that have not ended (its tasks, a level down).
    pub fn open_children(&self, sid: &str) -> usize {
        self.views
            .values()
            .filter(|v| v.parent_session_id.as_deref() == Some(sid) && !ended_state(&v.state))
            .count()
    }
}

/// The most urgent session in a tree, by queue order: the tree's place among
/// the others (design §2.2: the order is for queues and rollups).
fn urgent<'a>(
    v: &'a ExecutionView,
    children: &HashMap<&str, Vec<&'a ExecutionView>>,
    done: &dyn Fn(&ExecutionView) -> bool,
    depth: usize,
) -> &'a ExecutionView {
    let mut best = v;
    if depth < MAX_DEPTH {
        for k in children.get(v.session_id.as_str()).into_iter().flatten() {
            let u = urgent(k, children, done, depth + 1);
            if queue_order(u, done(u), best, done(best)).is_lt() {
                best = u;
            }
        }
    }
    best
}

/// A view's place in the queue: needs you, then done, then working, ready,
/// and idle (design §2.2). Within needs you, the longest waiting comes first;
/// within the rest, the most recently changed. Then by session, so the order
/// is total.
pub fn queue_order(
    a: &ExecutionView,
    a_done: bool,
    b: &ExecutionView,
    b_done: bool,
) -> std::cmp::Ordering {
    let rank = |v: &ExecutionView, d: bool| {
        if v.attention.level == Level::NeedsYou {
            0
        } else if d {
            1
        } else {
            v.attention.level.rank()
        }
    };
    let (ra, rb) = (rank(a, a_done), rank(b, b_done));
    ra.cmp(&rb)
        .then_with(|| {
            if ra == 0 {
                a.attention.since_ms.cmp(&b.attention.since_ms)
            } else {
                b.at_ms.cmp(&a.at_ms)
            }
        })
        .then_with(|| a.session_id.cmp(&b.session_id))
}

/// An attention label as the sidebar says it: a question by its tool alone
/// (`confirm proc.run`), a block or a failure by its word; the card says the
/// rest.
pub fn short_label(a: &Attention) -> String {
    let l = a.label.as_str();
    if let Some(rest) = l.strip_prefix("confirm ") {
        let tool = rest.split([':', ' ']).next().unwrap_or(rest);
        return format!("confirm {tool}");
    }
    for word in ["budget", "blocked", "failed"] {
        if l.starts_with(&format!("{word}: ")) {
            return word.to_string();
        }
    }
    one_line(l)
}

/// Where a session's view stands, for the board's asks: two steps a turn,
/// its start and its settling.
fn stage(v: &ExecutionView) -> u64 {
    v.turns * 2 + u64::from(v.state != "running")
}

/// The end of an id, as people name it (`/cancel a1b2c3`).
pub fn short(id: &str) -> String {
    let n = id.chars().count();
    id.chars().skip(n.saturating_sub(6)).collect()
}

/// The first line of a text, trimmed.
pub fn one_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or_default().trim();
    crate::glyph::tidy(line).into_owned()
}

/// progress' view of a row's line (theseus-xlias), read through tui-rows'
/// overlay, which is what the rows show: `3/5 · Running the tests…`.
#[cfg(test)]
impl Board {
    pub fn work_views(&mut self, views: &[theseus_protocol::work::WorkView]) {
        for v in views {
            self.work.apply(v.clone());
        }
    }

    pub fn progress_line(&self, sid: &str) -> Option<String> {
        self.work.of_session(sid)?.progress.as_ref()?.line()
    }
}

/// Whether an execution or `task.list` state word is an ended one.
pub fn ended_state(state: &str) -> bool {
    matches!(
        state,
        "complete" | "cancelled" | "failed" | "budget_exhausted"
    )
}

#[cfg(test)]
mod tests_ended {
    use super::ended_state;

    #[test]
    fn the_ended_states_are_the_four_and_no_other() {
        for s in ["complete", "cancelled", "failed", "budget_exhausted"] {
            assert!(ended_state(s), "{s}");
        }
        for s in ["running", "waiting", "queued", "done"] {
            assert!(!ended_state(s), "{s}");
        }
    }
}

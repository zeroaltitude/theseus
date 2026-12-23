//! `theseus-tui panel ID` (issue 156; the design is on the issue): one pane for a whole panel. It shows the stream of the role
//! at work through the task view's own code, under a dock that tells the panel, its roles, its rounds and what it waits
//! for, and it goes to the next role when that one begins.
//!
//! - **Read-only, twice over.** Keys are taken here before the chat's own dispatch, and only the few below do anything;
//!   a paste is ignored. And [`READS`] is all this pane may ask the daemon: the runner sends nothing else for it
//!   (`Runner::apply`). A question is shown, with no key that answers it.
//! - **It is no look of the owner's.** It has no seen file (`Cfg::seen_path`), so it moves no mark, its watch of the
//!   board is not `interactive`, and it tells a terminal no state of its own (`Reporter` is off).
//! - **What it reads.** The panel itself (`panel.show`) as it opens, when the board says a task of it moved, and every
//!   [`REFRESH_MS`] while it lives, so a push that was lost is made good. Once it has ended nothing is read again.
//! - **Following.** `n` and `p` show another role and stop the following; `l` goes back to the one at work. `h` prints
//!   every review in full. `q` leaves; the panel goes on.
//! - **Two waits, told apart.** A role that has not begun says which role it waits for; the panel that waits for its
//!   conversation says that.

use serde_json::{json, Value};
use theseus_client::render::task_tree::short_id;
use theseus_client::render::time::fmt_hm;
use theseus_protocol::term::words::clip;
use theseus_protocol::work::kinds::Kind;
use theseus_protocol::work::panel::{lead, role_name};
use theseus_protocol::work::panel_show::{PanelInfo, PanelRole, PanelRun};
use theseus_protocol::work::{WorkKind, WorkView};
use theseus_protocol::{method, RpcError};

use super::dock::{Dock, DockCtx};
use super::keys::Action;
use super::state::{call, Chat, Effect, Purpose};
use super::style::{one, span, Line, Sty};
use super::task_view::TaskRef;

/// Every method this pane may call: reads, all of them.
pub(super) const READS: [&str; 4] = [
    method::PANEL_SHOW,
    method::WORK_WATCH,
    method::SESSION_HISTORY,
    method::SESSION_WATCH,
];

/// The panel is read again at least this often while it lives.
pub(super) const REFRESH_MS: u64 = 10_000;
/// And no sooner than this after the last read, however fast the board moves.
const SOONEST_MS: u64 = 500;

/// What the pane knows.
pub(super) struct Pane {
    /// The panel as it was named.
    given: String,
    pub info: Option<PanelInfo>,
    /// It goes to the role at work by itself.
    pub follow: bool,
    /// When the panel is read next; none while a read is out, and once it has ended.
    next_read: Option<u64>,
    read_at: u64,
    /// Why the last read did not come.
    failed: Option<String>,
    /// The roles' tasks shown before: one shown again adds what is new in it.
    seen: std::collections::HashSet<String>,
}

impl Pane {
    pub fn new(given: String) -> Self {
        Self {
            given,
            info: None,
            follow: true,
            next_read: None,
            read_at: 0,
            failed: None,
            seen: Default::default(),
        }
    }

    fn read(&self) -> Effect {
        let id = self.info.as_ref().map_or(&self.given, |i| &i.id);
        call(method::PANEL_SHOW, json!({ "panel": id }), Purpose::Panel)
    }

    /// Every role's newest task, in the order they run.
    fn tabs(&self) -> Vec<(&PanelRole, &PanelRun)> {
        let roles = self.info.iter().flat_map(|i| &i.roles);
        roles.filter_map(|r| Some((r, r.newest()?))).collect()
    }

    /// The task to look at: the last role that began among those at work; with none at work, the last that ran at all.
    fn at_work(&self) -> Option<(&PanelRole, &PanelRun)> {
        let tabs = self.tabs();
        let working = tabs.iter().rev().find(|(_, n)| !n.over());
        let newest = || {
            let round = tabs.iter().map(|(_, n)| n.round).max();
            tabs.iter().rev().find(|(_, n)| Some(n.round) == round)
        };
        working.or_else(newest).copied()
    }
}

impl Chat {
    fn pane_shown(&self) -> Option<&str> {
        self.view.as_ref().map(|v| v.task.session.as_str())
    }

    /// What to ask as a connection comes up: the panel, and on a reconnect what the shown role said meanwhile.
    pub(super) fn pane_connected(&mut self, now_ms: u64) -> Vec<Effect> {
        self.now_ms = now_ms;
        self.offline = false;
        let mut out: Vec<Effect> = self.pane.iter().map(Pane::read).collect();
        if let Some(sid) = self.session.clone() {
            out.extend(self.pane_watch());
            out.push(Self::watch_session(&sid));
            out.extend(self.recover_session(&sid));
        }
        out
    }

    fn pane_watch(&self) -> Option<Effect> {
        let root = &self.pane.as_ref()?.info.as_ref()?.root_session_id;
        Some(call(
            method::WORK_WATCH,
            json!({ "roots": [root], "limit": 0 }),
            Purpose::WorkWatch,
        ))
    }

    /// The panel, read: the dock tells it, and the pane goes to the role at work unless he chose another.
    pub(super) fn pane_read(&mut self, v: Value) -> Vec<Effect> {
        let now = self.now_ms;
        let Ok(info) = serde_json::from_value::<PanelInfo>(v) else {
            return self.fatal("the daemon answered with a panel this build cannot read");
        };
        let Some(p) = self.pane.as_mut() else {
            return Vec::new();
        };
        let first = p.info.is_none();
        let ended = info.ended.clone();
        let was = p.info.as_ref().and_then(|i| i.ended.clone());
        p.next_read = ended.is_none().then_some(now + REFRESH_MS);
        p.read_at = now;
        p.failed = None;
        p.info = Some(info);
        let mut out = Vec::new();
        if first {
            out.extend(self.pane_watch());
        }
        out.extend(self.pane_follow());
        if let (Some(why), None, false) = (ended, was, first) {
            self.say_plain(
                Sty::Cyan,
                &format!("{} the panel ended: {why}", Kind::Panel.sign()),
            );
        }
        out
    }

    /// The panel could not be read. As it opens that is the end; later the pane keeps what it has and says from when.
    pub(super) fn pane_failed(&mut self, e: &RpcError) -> Vec<Effect> {
        let now = self.now_ms;
        match self.pane.as_mut().filter(|p| p.info.is_some()) {
            None => self.fatal(&e.message),
            Some(p) => {
                p.failed = Some(e.message.clone());
                p.next_read = Some(now + REFRESH_MS);
                Vec::new()
            }
        }
    }

    /// The board moved: the panel is read again at once when a task of it did.
    pub(super) fn pane_moved(&mut self, views: &[WorkView]) {
        let now = self.now_ms;
        let Some(p) = self.pane.as_mut() else { return };
        let Some(info) = &p.info else { return };
        let ours = |v: &WorkView| v.panel.as_ref().is_some_and(|x| x.id == info.id);
        if info.ended.is_none() && p.next_read.is_some() && views.iter().any(ours) {
            p.next_read = Some(now.max(p.read_at + SOONEST_MS));
        }
    }

    pub(super) fn pane_deadline(&self) -> Option<u64> {
        self.pane.as_ref().filter(|_| !self.offline)?.next_read
    }

    /// The clock: a read that is due.
    pub(super) fn pane_due(&mut self, now_ms: u64) -> Vec<Effect> {
        let offline = self.offline;
        let Some(p) = self.pane.as_mut().filter(|_| !offline) else {
            return Vec::new();
        };
        if p.next_read.is_none_or(|at| at > now_ms) {
            return Vec::new();
        }
        p.next_read = None;
        vec![p.read()]
    }

    fn pane_follow(&mut self) -> Vec<Effect> {
        let Some(p) = self.pane.as_ref().filter(|p| p.follow) else {
            return Vec::new();
        };
        match p.at_work().map(|(r, n)| (r.role.clone(), n.clone())) {
            Some((role, n)) if self.pane_shown() != Some(n.task_id.as_str()) => {
                self.pane_open(&role, &n)
            }
            _ => Vec::new(),
        }
    }

    /// Show a role's task. One shown before adds only what is new in it: what it said stands above already.
    fn pane_open(&mut self, role: &str, n: &PanelRun) -> Vec<Effect> {
        let again = (self.pane.as_mut()).is_some_and(|p| !p.seen.insert(n.task_id.clone()));
        let title = lead(role, n.round);
        let effects = self.open_task(
            TaskRef {
                id: n.execution_id.clone(),
                session: n.task_id.clone(),
                title: title.clone(),
            },
            false,
        );
        if !again {
            return effects;
        }
        self.say_plain(
            Sty::Cyan,
            &format!("── {} {title}, again ──", Kind::Role.sign()),
        );
        let mut out = vec![Self::watch_session(&n.task_id)];
        out.extend(self.recover_session(&n.task_id));
        out
    }

    /// The header line a role's history opens with.
    pub(super) fn pane_head(&self, title: &str, short: &str) -> Option<String> {
        self.pane.as_ref()?;
        Some(format!("── {} {title} · {short} ──", Kind::Role.sign()))
    }

    /// What is said as the shown role ends.
    pub(super) fn pane_role_ended(&self, word: &str) -> Option<String> {
        self.pane.as_ref()?;
        let v = self.view.as_ref()?;
        let came = self.viewed_work().and_then(|w| w.card.as_ref());
        Some(match came {
            Some(c) => format!("🏁 {} {word}: {}", v.task.title, c.outcome),
            None => format!("🏁 {} {word}", v.task.title),
        })
    }

    /// Every key of this pane. The rest do nothing, whatever the chat does with them.
    pub(super) fn pane_key(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Insert('q')
            | Action::Escape
            | Action::DoubleEscape
            | Action::Interrupt
            | Action::EndOfInput => self.pane_leave(),
            Action::Insert('n') => self.pane_step(1),
            Action::Insert('p') => self.pane_step(-1),
            Action::Insert('l') => {
                if let Some(p) = self.pane.as_mut() {
                    p.follow = true;
                }
                self.pane_follow()
            }
            Action::Insert('h') => {
                self.pane_reviews();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn pane_leave(&mut self) -> Vec<Effect> {
        let info = self.pane.as_ref().and_then(|p| p.info.as_ref());
        let left = info.map(|i| (short_id(&i.id), i.ended.is_none()));
        if let Some((id, lives)) = left {
            let on = if lives { "the panel goes on · " } else { "" };
            self.say_plain(Sty::Dim, &format!("left · {on}theseus panel {id}"));
        }
        vec![Effect::Quit]
    }

    fn pane_step(&mut self, by: isize) -> Vec<Effect> {
        let shown = self.pane_shown().map(str::to_string);
        let Some(p) = self.pane.as_mut() else {
            return Vec::new();
        };
        let tabs: Vec<(String, PanelRun)> = (p.tabs().into_iter())
            .map(|(r, n)| (r.role.clone(), n.clone()))
            .collect();
        p.follow = p.follow && tabs.len() < 2;
        if tabs.len() < 2 {
            self.flash("no other role has begun");
            return Vec::new();
        }
        let at = (tabs.iter())
            .position(|(_, n)| Some(&n.task_id) == shown.as_ref())
            .unwrap_or(0) as isize;
        let (role, n) = tabs[(at + by).rem_euclid(tabs.len() as isize) as usize].clone();
        self.pane_open(&role, &n)
    }

    /// `h`: every review in full, the first one first, into the scrollback.
    fn pane_reviews(&mut self) {
        let info = self.pane.as_ref().and_then(|p| p.info.as_ref());
        let mut reviews: Vec<(u32, String, String)> = info
            .iter()
            .flat_map(|i| &i.roles)
            .filter(|r| r.check_of.is_some())
            .flat_map(|r| r.runs.iter().map(move |n| (r, n)))
            .filter_map(|(r, n)| {
                let of = role_name(r.check_of.as_deref().unwrap_or_default());
                let said = match n.passed {
                    Some(true) => format!("passed {of}"),
                    Some(false) => format!("did not pass {of}"),
                    None => "not counted yet".into(),
                };
                let head = format!(
                    "── {} {} · {said} ──",
                    Kind::Role.sign(),
                    lead(&r.role, n.round)
                );
                Some((n.round, head, n.report.clone()?))
            })
            .collect();
        reviews.sort_by_key(|(round, ..)| *round);
        if reviews.is_empty() {
            self.flash("no review has reported yet");
            return;
        }
        for (_, head, report) in reviews {
            self.gap();
            self.say_plain(Sty::Cyan, &head);
            self.say_reply(&report);
        }
        self.gap();
    }

    /// The questions that wait in the panel, with who asks: said, never answered here.
    fn pane_questions(&self) -> Vec<String> {
        let info = self.pane.as_ref().and_then(|p| p.info.as_ref());
        let Some(info) = info else { return Vec::new() };
        let by_id = |id: &str| {
            let hit = |v: &&WorkView| {
                v.id == id || v.session_id.as_deref() == Some(id) && v.kind == WorkKind::Task
            };
            self.board.views.values().find(hit)
        };
        let mut out: Vec<(u64, String)> = Vec::new();
        let mut told = std::collections::HashSet::new();
        for v in self.board.views.values().filter(|v| !v.state.ended()) {
            let Some(q) = v.question.as_ref().filter(|q| !told.contains(&q.id)) else {
                continue;
            };
            let mut at = Some(v);
            for _ in 0..32 {
                let Some(x) = at else { break };
                if let Some(p) = x.panel.as_ref().filter(|p| p.id == info.id) {
                    let words = q.prompt.lines().next().unwrap_or_default().trim();
                    told.insert(q.id.clone());
                    out.push((
                        q.asked_at_ms,
                        format!("● {} asks: {words}", lead(&p.role, p.round)),
                    ));
                    break;
                }
                at = x.parent.as_deref().and_then(by_id);
            }
        }
        out.sort();
        out.into_iter().map(|(_, w)| w).collect()
    }
}

/// A role in the strip: the one shown in brackets, each with how it stands.
fn tab(r: &PanelRole, shown: Option<&str>) -> String {
    let n = r.newest();
    let mark = match n.map(|n| n.state.as_str()) {
        _ if !r.waits_for.is_empty() => "…",
        None => "…",
        Some("complete") => match n.and_then(|n| n.passed) {
            Some(false) => "✗",
            _ => "✓",
        },
        Some("failed" | "blocked" | "budget_exhausted") => "✗",
        Some("cancelled") => "○",
        Some(_) => "◐",
    };
    let name = match r.waits_for.is_empty() {
        true => lead(&r.role, n.map_or(1, |n| n.round)),
        false => format!("{} {}", role_name(&r.role), r.standing()),
    };
    match n.is_some_and(|n| Some(n.task_id.as_str()) == shown) {
        true => format!("[{name} {mark}]"),
        false => format!("{name} {mark}"),
    }
}

/// The roles on one line; more than fit: the one shown, and how many of them have reported.
fn strip(info: &PanelInfo, shown: Option<&str>, width: usize) -> String {
    let tabs: Vec<String> = info.roles.iter().map(|r| tab(r, shown)).collect();
    let whole = format!("  {}", tabs.join(" · "));
    if whole.chars().count() <= width {
        return whole;
    }
    let is = |r: &&PanelRole| {
        r.newest()
            .is_some_and(|n| Some(n.task_id.as_str()) == shown)
    };
    let me = info.roles.iter().find(is).map(|r| tab(r, shown));
    let done = info
        .roles
        .iter()
        .filter(|r| r.waits_for.is_empty() && r.newest().is_some_and(PanelRun::over));
    let count = format!("{} of {} reported", done.count(), info.roles.len());
    let parts: Vec<String> = me.into_iter().chain([count]).collect();
    format!("  {}", parts.join(" · "))
}

/// The pane's dock, in the place of the chat's: the panel, its roles, its rounds, what runs now, what waits for him, and the
/// keys. It has no input line.
pub(super) fn dock(chat: &Chat, p: &Pane, ctx: &DockCtx, live: Vec<Line>) -> Dock {
    let mut rows: Vec<Line> = Vec::new();
    let fit = |s: String| clip(&s, ctx.width.max(8));
    match &p.info {
        None => rows.push(one(Sty::Dim, "reading the panel…")),
        Some(info) => {
            rows.push(vec![span(Sty::Cyan, fit(info.heading()))]);
            rows.push(one(
                Sty::Plain,
                fit(strip(info, chat.pane_shown(), ctx.width)),
            ));
            for r in info.rounds_told() {
                rows.push(one(Sty::Dim, fit(format!("  {}", r.line()))));
            }
        }
    }
    rows.extend(live);
    for q in chat.pane_questions() {
        rows.push(one(Sty::Yellow, fit(q)));
        rows.push(one(
            Sty::Dim,
            "  answer it in Theseus: this view only shows",
        ));
    }
    if chat.offline || p.failed.is_some() {
        let why = match &p.failed {
            Some(w) if !chat.offline => format!("could not read it again ({w})"),
            _ => "not connected".into(),
        };
        rows.push(one(
            Sty::Yellow,
            fit(format!("{why} · as it was at {}", fmt_hm(p.read_at))),
        ));
    }
    if let Some((text, _)) = &chat.notice {
        rows.push(one(Sty::Yellow, text.clone()));
    }
    let follow = match p.follow {
        true => "follows the role at work",
        false => "l follow again",
    };
    rows.push(one(
        Sty::Dim,
        fit(format!(
            "n/p role · {follow} · h every review in full · q leave"
        )),
    ));
    Dock {
        cursor: (rows.len() - 1, 0),
        rows,
    }
}

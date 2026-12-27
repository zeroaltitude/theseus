//! The task picker (theseus-rrkb7): ctrl-t opens the conversation's tasks as
//! a list with a cursor, in the dock in place of the input. ↑↓ move, Enter
//! inspects the task, `j` joins it, `c` cancels it (twice: the second `c`
//! confirms), `a` gives the keys to its question, Esc closes. The rows are
//! the board's views, then this conversation's ended tasks that the board no
//! longer holds, read once with `task.list` as the picker opens (never per
//! key, never per turn). Typing searches them (theseus-ypnxt.4): every word
//! of the query in a row's title or its report's first line, case blind. While
//! the query is empty `j`, `c` and `a` keep their keys; `/` starts a query
//! that begins with one of them, and Esc clears the query before it closes.

use serde_json::json;
use theseus_client::render::task_tree;
use theseus_protocol::work::kinds::Kind;
use theseus_protocol::work::panel;
use theseus_protocol::work::{joinable, WorkKind, WorkState, WorkView};
use theseus_protocol::{method, TaskInfo, TaskListResult};

use super::dock::DockCtx;
use super::keys::Action;
use super::state::{call, Chat, Effect, Purpose};
use super::style::{one, Line, Sty};
use super::task_view::TaskRef;

/// Rows the picker shows at once.
const SHOWN: usize = 8;

#[derive(Default)]
pub(super) struct Picker {
    cursor: usize,
    /// `c` was pressed on this task (its id): the next `c` cancels it.
    cancel: Option<String>,
    /// What is typed: the rows are the ones that hold every word of it.
    query: String,
    /// A query has begun (by `/` or by a letter that is no command): letters
    /// are text until it is cleared, even `j`, `c` and `a`.
    typing: bool,
    /// This conversation's ended tasks, from `task.list`, once it has answered.
    past: Vec<TaskInfo>,
    /// Those of them that are a panel's, as the group rule reads a task: a panel older than what the board holds is one group
    /// still, and one the board holds a part of is not split.
    past_roles: Vec<WorkView>,
    /// The ended panels whose roles show: enter on a heading opens it and closes it.
    open: std::collections::HashSet<String>,
    /// The board has no task, so the picker waits for `task.list`.
    loading: bool,
}

/// A row: a task on the board, or an ended one only `task.list` still has.
#[derive(Clone)]
enum Pick {
    Panel(Box<Head>),
    /// A role's earlier rounds, behind its newest: enter shows them and puts them back.
    Earlier {
        key: String,
        n: usize,
        open: bool,
    },
    /// A panel's round in a line, under its open heading.
    Round(panel::Round),
    Live(Box<WorkView>),
    Past(Box<TaskInfo>),
}

/// A panel's heading (`work::panel`): its roles are the rows under it, in the order they run.
#[derive(Clone)]
struct Head {
    id: String,
    words: String,
    state: panel::GroupState,
    /// Every task of it, the earlier rounds with them.
    tasks: Vec<String>,
    /// The failures in it that still ask for him.
    failed: usize,
}

impl Pick {
    fn title(&self) -> String {
        match self {
            Pick::Panel(h) => h.words.clone(),
            Pick::Earlier { n: 1, .. } => "1 earlier round".into(),
            Pick::Earlier { n, .. } => format!("{n} earlier rounds"),
            Pick::Round(r) => r.line(),
            Pick::Live(v) => task_tree::name(v),
            Pick::Past(i) => {
                panel::role_first(i.title.as_deref().unwrap_or("untitled")).into_owned()
            }
        }
    }

    /// The execution to dismiss, when it is a failure that still asks for the owner.
    fn to_dismiss(&self) -> Option<String> {
        match self {
            // A panel's failures go as one, by its own id.
            Pick::Panel(h) => (h.failed > 0).then(|| h.id.clone()),
            Pick::Earlier { .. } | Pick::Round(_) => None,
            Pick::Live(v) => theseus_protocol::is_failure(v).then(|| v.id.clone()),
            Pick::Past(i) => (i.attention.as_ref())
                .is_some_and(|a| a.level == theseus_protocol::Level::NeedsYou)
                .then_some(&i.execution_id)
                .filter(|_| ["failed", "blocked", "budget_exhausted"].contains(&i.state.as_str()))
                .cloned(),
        }
    }

    /// The executions `x` on this row clears: its own, or its panel's whole, or why not.
    fn to_clear(&self) -> Result<Vec<String>, String> {
        let v = match self {
            Pick::Panel(h) => {
                return match h.state {
                    panel::GroupState::NeedsYou => Err("its panel waits on you".into()),
                    panel::GroupState::Working => Err("its panel is working".into()),
                    // Between two waves the daemon says whether it is over (`task_panel::holds`).
                    _ => Ok(h.tasks.clone()),
                };
            }
            Pick::Earlier { .. } | Pick::Round(_) => {
                return Err("a panel is cleared as one, with x on its heading".into())
            }
            Pick::Past(i) if self.to_dismiss().is_none() => {
                return Ok(vec![i.execution_id.clone()])
            }
            Pick::Past(_) => {
                return Err("it failed and still asks for you: dismiss it first (d)".into())
            }
            Pick::Live(v) => v,
        };
        if v.panel.is_some() {
            return Err("a panel is cleared as one, with x on its heading".into());
        }
        match v.state {
            _ if self.to_dismiss().is_some() => {
                Err("it failed and still asks for you: dismiss it first (d)".into())
            }
            s if s.ended() => Ok(vec![v.id.clone()]),
            _ => Err("the task is not done".into()),
        }
    }

    /// What a query is matched against: the title and the report's first line.
    fn words(&self) -> String {
        let report = match self {
            Pick::Panel(_) | Pick::Earlier { .. } | Pick::Round(_) => None,
            Pick::Live(v) => came_of(v.card.as_ref(), v.report.as_ref()),
            Pick::Past(i) => came_of(i.card.as_ref(), None),
        };
        format!("{} {}", self.title(), report.unwrap_or("")).to_lowercase()
    }
}

fn cursor_query_len(chat: &Chat) -> usize {
    chat.task_picker
        .as_ref()
        .map_or(0, |p| p.query.chars().count())
}

fn came_of<'a>(
    card: Option<&'a theseus_protocol::work::card::TaskCard>,
    report: Option<&'a theseus_protocol::work::WorkReport>,
) -> Option<&'a str> {
    (card.map(|c| c.outcome.as_str())).or_else(|| report.and_then(|r| r.first_line.as_deref()))
}

/// An ended panel role only `task.list` still has, as the group rule and a row read it.
fn role_view(i: &TaskInfo) -> Option<WorkView> {
    let part = i.panel.as_ref()?;
    let state = match i.state.as_str() {
        "complete" => "done",
        "cancelled" => "cancelled",
        _ => "failed",
    };
    serde_json::from_value(json!({
        "id": i.execution_id, "kind": "task", "position": 0, "at_ms": i.updated_at_ms, "root": i.parent_execution_id,
        "parent": i.parent_execution_id, "session_id": i.task_id, "title": i.title.as_deref().unwrap_or("untitled"),
        "state": state, "started_at_ms": i.created_at_ms, "state_since_ms": i.updated_at_ms, "ended_at_ms": i.updated_at_ms,
        "attention": i.attention.clone().unwrap_or(theseus_protocol::Attention {
            level: theseus_protocol::Level::Idle,
            label: state.into(),
            since_ms: i.updated_at_ms,
        }),
        "cost": {"spent_usd": i.spent_usd, "limit_usd": i.limit_usd}, "panel": part, "card": i.card, "started": i.started,
        "cleared_at_ms": i.cleared_at_ms,
    }))
    .ok()
}

/// Whether a `task.list` row has ended.
fn ended(i: &TaskInfo) -> bool {
    crate::board::ended_state(&i.state)
}

impl Chat {
    /// The tasks of the board, what needs you first, then the longest waiting;
    /// then the ended ones `task.list` added, newest first; the ones that hold
    /// every word of the query.
    fn picker_rows(&self) -> Vec<Pick> {
        let on_board = |sid: Option<&str>| {
            (self.board.views.values())
                .any(|v| v.kind == WorkKind::Task && v.session_id.as_deref() == sid)
        };
        let past = self.task_picker.iter().flat_map(|p| &p.past_roles);
        let all: Vec<&WorkView> = (self.board.views.values())
            .chain(past.filter(|v| !on_board(v.session_id.as_deref())))
            .collect();
        let mut live: Vec<&WorkView> = all
            .iter()
            .copied()
            .filter(|v| v.kind == WorkKind::Task && v.session_id.is_some())
            // What he cleared is cleared here too (issue 156), unless it waits for him or works again.
            .filter(|v| v.cleared_at_ms.is_none())
            .collect();
        live.sort_by_key(|v| (v.attention.level.rank(), v.state_since_ms, v.id.clone()));
        let query = self
            .task_picker
            .as_ref()
            .map(|p| p.query.to_lowercase())
            .unwrap_or_default();
        let matches = |words: &str| query.split_whitespace().all(|w| words.contains(w));
        let groups = panel::groups(all.iter().copied());
        let mut told: Vec<&str> = Vec::new();
        let mut rows: Vec<Pick> = Vec::new();
        for v in live {
            let one = |v: &WorkView| Pick::Live(Box::new(v.clone()));
            let group = (v.panel.as_ref()).and_then(|p| groups.iter().find(|g| g.id == p.id));
            let Some(g) = group else {
                rows.extend(Some(one(v)).filter(|p| matches(&p.words())));
                continue;
            };
            if told.contains(&g.id.as_str()) {
                continue;
            }
            told.push(&g.id);
            // One role that matches shows its panel whole, and a search looks into a folded one.
            let head = g.heading();
            let found =
                matches(&head.to_lowercase()) || g.tasks().any(|t| matches(&one(t).words()));
            if !found {
                continue;
            }
            rows.push(Pick::Panel(Box::new(Head {
                id: g.id.clone(),
                words: head,
                state: g.state,
                tasks: g.tasks().map(|t| t.id.clone()).collect(),
                failed: g.failures(),
            })));
            let opened = self
                .task_picker
                .as_ref()
                .is_some_and(|p| p.open.contains(&g.id));
            if g.folds() && !opened && query.is_empty() {
                continue;
            }
            if query.is_empty() {
                rows.extend(g.rounds_told().into_iter().map(Pick::Round));
            }
            for r in &g.roles {
                rows.push(one(r.newest));
                // Behind it: the earlier rounds, those that wait for the owner always in sight, and in a search those it finds.
                let key = format!("{}/{}", g.id, r.role);
                let open = self
                    .task_picker
                    .as_ref()
                    .is_some_and(|p| p.open.contains(&key));
                let asks = |v: &WorkView| r.in_sight.iter().any(|a| a.id == v.id);
                let hit = |v: &WorkView| !query.is_empty() && matches(&one(v).words());
                let behind = r.earlier.iter().filter(|v| !asks(v)).count();
                rows.extend(
                    (r.earlier.iter())
                        .filter(|v| open || asks(v) || hit(v))
                        .map(|v| one(v)),
                );
                if behind > 0 {
                    rows.push(Pick::Earlier {
                        key,
                        n: behind,
                        open,
                    });
                }
            }
        }
        if let Some(p) = &self.task_picker {
            let past = (p.past.iter())
                .filter(|i| i.cleared_at_ms.is_none() && i.panel.is_none())
                .filter(|i| !on_board(Some(i.task_id.as_str())));
            let past = past.map(|i| Pick::Past(Box::new(i.clone())));
            rows.extend(past.filter(|p| matches(&p.words())));
        }
        rows
    }

    /// ctrl-t, and `/task` alone: the picker opens on the board's tasks and
    /// reads the ended ones once.
    pub(super) fn open_task_picker(&mut self) -> Vec<Effect> {
        let read = self.main_session().map(|sid| {
            call(
                method::TASK_LIST,
                json!({ "session_id": sid }),
                Purpose::PickerTasks,
            )
        });
        let live = self.picker_rows();
        if live.is_empty() && read.is_none() {
            self.show_tasks();
            return Vec::new();
        }
        let shown = self.view.as_ref().map(|v| v.task.session.as_str());
        let cursor = live
            .iter()
            .position(|r| matches!(r, Pick::Live(v) if v.session_id.as_deref() == shown))
            .unwrap_or(0);
        self.task_picker = Some(Picker {
            cursor,
            loading: live.is_empty(),
            ..Picker::default()
        });
        read.into_iter().collect()
    }

    /// Read the ended tasks again, the list as it stands: its search, what is open in it and the cursor are kept.
    pub(super) fn reread_ended(&self) -> Vec<Effect> {
        let read = self.main_session().filter(|_| self.task_picker.is_some());
        let ask = |sid: String| {
            call(
                method::TASK_LIST,
                json!({ "session_id": sid }),
                Purpose::PickerTasks,
            )
        };
        read.map(ask).into_iter().collect()
    }

    /// The ended tasks of this conversation, as `task.list` answers. A picker
    /// that waited for them and has none to show gives way to the tree.
    pub(super) fn picker_tasks(&mut self, v: serde_json::Value) -> Vec<Effect> {
        let tasks = serde_json::from_value::<TaskListResult>(v)
            .map(|l| l.tasks)
            .unwrap_or_default();
        let Some(p) = self.task_picker.as_mut() else {
            return Vec::new();
        };
        p.past = tasks.into_iter().filter(ended).collect();
        p.past_roles = p.past.iter().filter_map(role_view).collect();
        p.loading = false;
        if self.picker_rows().is_empty() {
            self.task_picker = None;
            self.show_tasks();
        }
        Vec::new()
    }

    /// An older daemon, or a refusal: the board's tasks are all there is.
    pub(super) fn picker_tasks_failed(&mut self) -> Vec<Effect> {
        if let Some(p) = self.task_picker.as_mut() {
            p.loading = false;
        }
        if self.task_picker.is_some() && self.picker_rows().is_empty() {
            self.task_picker = None;
            self.show_tasks();
        }
        Vec::new()
    }

    /// A key while the picker is open.
    pub(super) fn task_picker_key(&mut self, action: Action) -> Vec<Effect> {
        let Some(cursor) = self.task_picker.as_ref().map(|p| p.cursor) else {
            return Vec::new();
        };
        let rows = self.picker_rows();
        let n = rows.len();
        // The list may be shorter than when the cursor was set.
        let cursor = cursor.min(n.saturating_sub(1));
        let chosen = rows.get(cursor).cloned();
        let live = match chosen.clone() {
            Some(Pick::Live(v)) => Some(*v),
            _ => None,
        };
        let searching = self.task_picker.as_ref().is_some_and(|p| p.typing);
        let was_armed = self.task_picker.as_mut().and_then(|p| p.cancel.take());
        match action {
            Action::Up | Action::Down => {
                let to = if action == Action::Up {
                    cursor.saturating_sub(1)
                } else {
                    (cursor + 1).min(n.saturating_sub(1))
                };
                if let Some(p) = self.task_picker.as_mut() {
                    p.cursor = to;
                }
            }
            Action::Escape if searching => self.search(|q| q.clear(), false),
            Action::Escape | Action::Tasks | Action::Interrupt => self.task_picker = None,
            Action::Backspace if searching => {
                let last = cursor_query_len(self) <= 1;
                self.search(
                    |q| {
                        q.pop();
                    },
                    !last,
                )
            }
            Action::Submit => {
                let fold = match &chosen {
                    Some(Pick::Panel(h)) => Some(h.id.clone()),
                    Some(Pick::Earlier { key, .. }) => Some(key.clone()),
                    _ => None,
                };
                if let (Some(key), Some(p)) = (fold, self.task_picker.as_mut()) {
                    if !p.open.remove(&key) {
                        p.open.insert(key);
                    }
                    return Vec::new();
                }
                return self.picked(chosen, false);
            }
            Action::Insert('j') if !searching => return self.picked(chosen, true),
            Action::Insert('c') if !searching => {
                let Some(v) = live.filter(|v| !v.state.ended()) else {
                    self.flash("that task has ended");
                    return Vec::new();
                };
                let short = task_tree::short_id(v.session_id.as_deref().unwrap_or(&v.id));
                if was_armed.as_deref() == Some(v.id.as_str()) {
                    self.task_picker = None;
                    return self.cancel_task(&short);
                }
                if let Some(p) = self.task_picker.as_mut() {
                    p.cancel = Some(v.id);
                }
                self.flash(format!("c again cancels {short} · any other key keeps it"));
            }
            Action::Insert('a') if !searching => {
                let q = live.and_then(|v| v.question.map(|q| q.id));
                let Some(id) = q else {
                    self.flash("that task asks nothing");
                    return Vec::new();
                };
                self.task_picker = None;
                self.ask.focus = Some(id);
                self.ask.typing = false;
            }
            Action::Insert(k @ ('d' | 'x')) if !searching => {
                return chosen.map(|c| self.tidy(k, &c)).unwrap_or_default()
            }
            // `/` starts a query that begins with a key of its own.
            Action::Insert('/') if !searching => self.search(|_| {}, true),
            Action::Insert(c) if !c.is_control() => self.search(|q| q.push(c), true),
            _ => {}
        }
        Vec::new()
    }

    /// One act of the owner's, refused inside a job as each of them is.
    pub(super) fn owner_call(
        &mut self,
        m: &'static str,
        params: serde_json::Value,
        purpose: Purpose,
    ) -> Vec<Effect> {
        let refused = theseus_client::client::refuse_in_a_job(m, self.job_session.as_deref());
        if let Err(e) = refused {
            self.say_words(Sty::Red, &format!("✗ {e}"));
            return Vec::new();
        }
        vec![call(m, params, purpose)]
    }

    /// `d` dismisses the failure on the row; `x` clears it, the same key and the same mark as the main list's (`clear.rs`).
    fn tidy(&mut self, key: char, row: &Pick) -> Vec<Effect> {
        if key == 'd' {
            let Some(id) = row.to_dismiss() else {
                self.flash("only a failure that asks for you is dismissed");
                return Vec::new();
            };
            return self.owner_call(
                method::EXECUTION_DISMISS,
                json!({ "execution_id": id }),
                Purpose::TaskTidy("dismissed: it stops asking for you".into()),
            );
        }
        match row.to_clear() {
            Ok(ids) => self.owner_call(
                method::LIST_CLEAR,
                json!({ "executions": ids }),
                Purpose::TaskTidy("reviewed: cleared from every list".into()),
            ),
            Err(why) => {
                self.flash(format!("not cleared: {why}"));
                Vec::new()
            }
        }
    }

    /// Change the query; the cursor goes back to the first row it leaves.
    fn search(&mut self, edit: impl FnOnce(&mut String), typing: bool) {
        if let Some(p) = self.task_picker.as_mut() {
            edit(&mut p.query);
            p.typing = typing;
            p.cursor = 0;
            p.cancel = None;
        }
    }

    fn picked(&mut self, chosen: Option<Pick>, join: bool) -> Vec<Effect> {
        let (t, joins) = match chosen {
            None => return Vec::new(),
            Some(Pick::Panel(_) | Pick::Earlier { .. } | Pick::Round(_)) => {
                self.flash("choose one of its roles");
                return Vec::new();
            }
            Some(Pick::Live(v)) => {
                let Some(t) = TaskRef::of(&v) else {
                    return Vec::new();
                };
                (t, joinable(&v))
            }
            Some(Pick::Past(i)) => (
                TaskRef {
                    id: i.execution_id.clone(),
                    session: i.task_id.clone(),
                    title: i.title.clone().unwrap_or_default(),
                },
                false,
            ),
        };
        if join && !joins {
            self.flash(format!("{} has ended · enter shows it", t.short()));
            return Vec::new();
        }
        self.open_task(t, join)
    }
}

/// The picker's rows, with the cursor, and its keys under them.
pub fn rows(chat: &Chat, ctx: &DockCtx) -> Vec<Line> {
    let Some(p) = chat.task_picker.as_ref() else {
        return Vec::new();
    };
    let views = chat.picker_rows();
    let at = p.cursor.min(views.len().saturating_sub(1));
    let first = at
        .saturating_sub(SHOWN - 1)
        .min(views.len().saturating_sub(SHOWN));
    let head = if p.query.is_empty() {
        "tasks · type to search".to_string()
    } else {
        format!("tasks · search: {}", p.query)
    };
    let mut out = vec![one(Sty::Cyan, head)];
    if views.is_empty() {
        let note = if p.loading {
            "  reading the tasks…"
        } else {
            "  no task matches"
        };
        out.push(one(Sty::Dim, note));
    }
    for (i, r) in views.iter().enumerate().skip(first).take(SHOWN) {
        let tag = if i == at { "▸" } else { " " };
        let (text, sty) = match r {
            Pick::Panel(h) => head_row(h, tag, i == at),
            Pick::Earlier { open, .. } => {
                let mark = if *open { '▾' } else { '▸' };
                let sty = if i == at { Sty::Cyan } else { Sty::Dim };
                (format!("{tag}     {mark} {}", r.title()), sty)
            }
            Pick::Round(r) => {
                let sty = if i == at { Sty::Cyan } else { Sty::Dim };
                (format!("{tag}   {}", r.line()), sty)
            }
            Pick::Live(v) => live_row(v, tag, ctx.now_ms, i == at, ctx.width),
            Pick::Past(t) => past_row(t, tag, i == at, ctx.width),
        };
        out.push(one(
            sty,
            theseus_protocol::term::words::clip(&text, ctx.width),
        ));
    }
    out.push(one(
        Sty::Dim,
        "↑↓ · enter inspect · j join · c cancel · a answer · d dismiss · x reviewed · esc close",
    ));
    out
}

/// `text` cut to leave the id its place at the end of the row.
fn with_id(text: String, short: &str, width: usize) -> String {
    let room = width.saturating_sub(short.chars().count() + 2).max(8);
    format!(
        "{}  {short}",
        theseus_protocol::term::words::clip(&text, room)
    )
}

/// A panel's heading. One that ended and asks for nothing is this row alone until it is opened.
fn head_row(h: &Head, tag: &str, at: bool) -> (String, Sty) {
    let sty = match h.state {
        _ if at => Sty::Cyan,
        panel::GroupState::NeedsYou => Sty::Yellow,
        panel::GroupState::Ended => Sty::Dim,
        _ => Sty::Plain,
    };
    (format!("{tag} {}", h.words), sty)
}

fn live_row(v: &WorkView, tag: &str, now_ms: u64, at: bool, width: usize) -> (String, Sty) {
    let short = task_tree::short_id(v.session_id.as_deref().unwrap_or(&v.id));
    let end = v.ended_at_ms.unwrap_or(now_ms);
    // A role stands under its panel's heading, which names the panel.
    let (indent, name) = match &v.panel {
        Some(_) => ("  ", panel::named(v).0),
        None => ("", task_tree::name(v)),
    };
    let word = match v.state {
        s if v.dismissed => format!("{}, dismissed", s.as_str()),
        s if v.at_rest() && !s.ended() => "paused".into(),
        s => s.as_str().into(),
    };
    let mut text = format!(
        "{tag} {indent}{} {} {name} · {word} {}",
        task_tree::mark(v, v.question.is_some()),
        Kind::of(v).unwrap_or(Kind::Run).sign(),
        task_tree::coarse(end.saturating_sub(v.started_at_ms)),
    );
    if let Some(c) = &v.cost {
        text.push_str(&format!(" · {}", theseus_protocol::usd(c.spent_usd)));
    }
    if let Some(c) = &v.card {
        text.push_str(&format!(" · {}", c.outcome));
    }
    text = with_id(text, &short, width);
    let sty = match v.state {
        _ if at => Sty::Cyan,
        _ if v.question.is_some() => Sty::Yellow,
        _ if v.dismissed => Sty::Dim,
        WorkState::Failed => Sty::Red,
        WorkState::Done => Sty::Green,
        s if s.working() => Sty::Plain,
        _ => Sty::Dim,
    };
    (text, sty)
}

/// An ended task that only `task.list` still has: its title, how it ended and
/// what it cost.
fn past_row(t: &TaskInfo, tag: &str, at: bool, width: usize) -> (String, Sty) {
    let (mark, word, sty) = match t.state.as_str() {
        "complete" => ("✓", "done", Sty::Green),
        "cancelled" => ("–", "cancelled", Sty::Dim),
        _ => ("✗", "failed", Sty::Red),
    };
    let text = format!(
        "{tag} {mark} {} {} · {word} {} · {}",
        Kind::Run.sign(),
        panel::role_first(t.title.as_deref().unwrap_or("untitled")),
        task_tree::coarse(t.updated_at_ms.saturating_sub(t.created_at_ms)),
        theseus_protocol::usd(t.spent_usd),
    );
    (
        with_id(text, &t.short, width),
        if at { Sty::Cyan } else { sty },
    )
}

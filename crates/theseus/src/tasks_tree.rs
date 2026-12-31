//! `theseus tasks` (theseus-mnd9g): the daemon's work board as a list of tasks. One `work.watch` read draws the
//! tree (`render::task_tree`): a conversation, its tasks one line each with
//! what each is doing, the command that answers a task that asks, and a
//! footer of counts. `--watch` keeps the connection and prints a line for
//! each task event (started, asks, reported, failed) and each notice the
//! policy makes that is not one of those, driven by the push, and tells the
//! daemon a person is looking (`interactive`). `--graph` is every plan and
//! step as a tree and `--json` the task list, as before. `theseus work` is an alias of
//! `tasks --watch` (theseus-6kgp8); `board.rs` adds what the work board showed to the tree: threads, the
//! job ids `peek` and `attach` take, and the daemon's own work.

use anyhow::Result;
use clap::Args;
use serde_json::Value;
use theseus_client::render::task_history;
use theseus_client::render::task_tree;
use theseus_client::render::time::local_day_at;
use theseus_client::Conn;
use theseus_protocol::work::shelf::{self, Shelf};
use theseus_protocol::work::WorkView;
use theseus_protocol::TaskInfo;
use theseus_protocol::{
    method, notify, Message, TaskListParams, TaskListResult, WorkWatchParams, WorkWatchResult,
};

use crate::board::{self, Follow};
use crate::cmd;

/// How many of the conversations that need no one are listed besides those
/// that need you or work.
const LIMIT: u32 = 20;

#[derive(Args, Debug, Default)]
pub struct TasksArgs {
    /// Only this session's tasks (the tasks it started).
    #[arg(long, short)]
    pub session: Option<String>,
    /// Every plan and step as a tree, and each task's pieces, as `tasks` printed
    /// before the tree.
    #[arg(long)]
    pub graph: bool,
    /// Keep the connection: print a line for each task that starts, asks, reports or fails, and
    /// each other notice the notification policy makes, until Ctrl-C.
    #[arg(long)]
    pub watch: bool,
    /// How many of the conversations that need no one are listed besides those that need you or
    /// work (the most recent first). Default 20.
    #[arg(long)]
    pub limit: Option<u32>,
    /// The tasks that have ended, newest first, one line each with how each ended and the first
    /// line of its report (`theseus task show ID` has the rest).
    #[arg(long, conflicts_with_all = ["watch", "graph"])]
    pub ended: bool,
    /// With --ended or a search: only tasks that ended (or were updated) since then: `30m`, `12h`,
    /// `7d`, `2w`, or a date, `2026-10-15`.
    #[arg(long, value_name = "WHEN", conflicts_with_all = ["watch", "graph"])]
    pub since: Option<String>,
    /// Search every task, open or ended, for these words (all of them, any case) in its title,
    /// its brief or its report's first line.
    #[arg(value_name = "QUERY", conflicts_with_all = ["watch", "graph"])]
    pub query: Vec<String>,
    /// The drawers to list in place of what is shown now: `done`, `failed`, `dismissed`, `wont-do`, `agents`, several with
    /// commas.
    #[arg(long, value_name = "DRAWERS", value_delimiter = ',', value_parser = crate::pages::drawer, conflicts_with_all = ["watch", "graph", "ended"])]
    pub show: Vec<Shelf>,
    /// The drawers to keep open from now on, here, on the web, on Discord and in the full screen, and no other: named as for
    /// `--show`, or `none`.
    #[arg(long, value_name = "DRAWERS", value_delimiter = ',', value_parser = kept, conflicts_with_all = ["watch", "graph", "ended", "show", "query", "since"])]
    pub keep: Vec<Option<Shelf>>,
}

/// A drawer, or `none`.
fn kept(s: &str) -> Result<Option<Shelf>, String> {
    match s.trim() {
        "none" => Ok(None),
        s => crate::pages::drawer(s).map(Some),
    }
}

/// How many tasks the history list shows unless `--limit` says.
const HISTORY_LIMIT: u32 = 50;

impl TasksArgs {
    /// Whether this is a search of the store, not the board.
    fn history(&self) -> bool {
        self.ended || self.since.is_some() || !self.query.is_empty() || !self.show.is_empty()
    }
}

/// The search, or the ended list: one `task.list` with the filters, drawn by `render::task_history`.
async fn history(conn: &mut Conn, json: bool, a: &TasksArgs) -> Result<()> {
    let now = theseus_protocol::now_unix_ms();
    let session_id = match a.session.as_deref() {
        Some(s) => Some(theseus_client::resolve::session(conn, s).await?),
        None => None,
    };
    let p = TaskListParams {
        session_id,
        ended: a.ended.then_some(true),
        since_ms: a
            .since
            .as_deref()
            .map(|s| task_history::since_ms(s, now))
            .transpose()?,
        query: (!a.query.is_empty()).then(|| a.query.join(" ")),
        // A drawer is picked here, from every task.
        limit: (a.show.is_empty()).then(|| a.limit.unwrap_or(HISTORY_LIMIT)),
        ..Default::default()
    };
    let v = conn
        .call(method::TASK_LIST, serde_json::to_value(p)?, |_, _| {})
        .await?;
    if json {
        println!("{}", serde_json::json!({"result": v}));
        return Ok(());
    }
    let mut r: TaskListResult = serde_json::from_value(v)?;
    let mut what = if a.ended { "ended tasks" } else { "tasks" }.to_string();
    if !a.show.is_empty() {
        r.tasks = drawer_tasks(r.tasks, &a.show, a.limit.unwrap_or(HISTORY_LIMIT) as usize);
        what = match a.show[..] {
            [one] => format!("tasks in {} ({})", one.name(), one.says()),
            _ => {
                let names: Vec<&str> = a.show.iter().map(|s| s.name()).collect();
                format!("tasks in {}", names.join(", "))
            }
        };
    }
    let width = theseus_client::render::style::terminal_width();
    // A search looks in every drawer, and says which one each find is in; so do several drawers at once.
    let find = a.show.len() > 1 || (a.show.is_empty() && !a.query.is_empty());
    for l in task_history::lines(&r, now, width, &what, find) {
        println!("{l}");
    }
    // What was planned and that no run worked on, and the projects: the records.
    if !a.show.is_empty() || !a.query.is_empty() {
        let every = Shelf::ALL;
        let on = if a.show.is_empty() {
            &every[..]
        } else {
            &a.show[..]
        };
        for l in planned_lines(&r, on, now, find, usize::MAX) {
            println!("{l}");
        }
    }
    Ok(())
}

/// The runs a drawer lists: what needs the owner first and all of it, whatever is shown, then the newest `most` of its own.
fn drawer_tasks(all: Vec<TaskInfo>, show: &[Shelf], most: usize) -> Vec<TaskInfo> {
    let needs = |t: &TaskInfo| t.shelf == Some(Shelf::NeedsYou);
    let (mut first, mut rest): (Vec<_>, Vec<_>) = all.into_iter().partition(needs);
    rest.retain(|t| t.shelf.is_some_and(|s| show.contains(&s)));
    for of in [&mut first, &mut rest] {
        of.sort_by_key(|t| std::cmp::Reverse(t.updated_at_ms));
    }
    rest.truncate(most);
    first.extend(rest);
    first
}

/// The planned records on `show`, the newest `most` first, a line each: its title, what it is, how it stands, its day and its
/// id. What needs him comes before them, where it is asked for with the rest.
fn planned_lines(
    r: &TaskListResult,
    show: &[Shelf],
    now: u64,
    find: bool,
    most: usize,
) -> Vec<String> {
    use theseus_protocol::tasks::{TaskKind, TaskRecord};
    let mut on: Vec<(&TaskRecord, Shelf)> = (r.records.iter())
        .filter_map(|t| Some((t, *r.shelves.get(&t.id)?)))
        .filter(|(_, s)| (*s == Shelf::NeedsYou && most == usize::MAX) || show.contains(s))
        .collect();
    on.sort_by_key(|(t, s)| (*s != Shelf::NeedsYou, std::cmp::Reverse(t.updated_at_ms)));
    let mut out = Vec::new();
    if !on.is_empty() {
        let newest = match on.len() > most {
            true => format!(", the newest {most}"),
            false => String::new(),
        };
        let n = on.len();
        out.push(format!("── {n} tasks with no run of their own{newest}"));
    }
    out.extend(on.into_iter().take(most).map(|(t, s)| {
        let kind = match t.kind {
            TaskKind::Item => "task",
            k => k.as_str(),
        };
        let left = t.left().filter(|_| s.is_now());
        let days = now.saturating_sub(left.map_or(t.updated_at_ms, |(_, at)| at)) / 86_400_000;
        let since = match days {
            0 => "today".to_string(),
            1 => "yesterday".to_string(),
            n => format!("{n} days ago"),
        };
        let stage = r.stages.get(&t.id).map(|s| s.line.clone());
        let stands = match left.filter(|_| stage.is_none()) {
            Some((session, _)) => format!(
                "{} (session {} had it)",
                t.stands(s),
                theseus_protocol::tasks::short_session(session)
            ),
            None => stage.unwrap_or_else(|| t.stands(s)),
        };
        let place = task_history::in_drawer(find.then_some(s));
        format!(
            "  {} · {kind} · {stands}{place} · {since} · {}",
            t.title,
            t.short()
        )
    }));
    out
}

/// How many tasks ended since this machine's midnight, for the bare `tasks` that finds nothing open.
async fn ended_today(conn: &mut Conn, now: u64, early: &mut Early) -> usize {
    let p = TaskListParams {
        ended: Some(true),
        since_ms: local_day_at(now, 0, 0, 0),
        limit: Some(HISTORY_LIMIT),
        ..Default::default()
    };
    let Ok(v) = conn
        .call(
            method::TASK_LIST,
            serde_json::to_value(p).unwrap_or_default(),
            |m, p| early.push((m.to_string(), p.clone())),
        )
        .await
    else {
        return 0;
    };
    serde_json::from_value::<TaskListResult>(v).map_or(0, |r| r.tasks.len())
}

/// The params of the one read: only the session's own tree when one is named.
async fn params(conn: &mut Conn, a: &TasksArgs, interactive: bool) -> Result<Value> {
    let roots = match a.session.as_deref() {
        Some(s) => Some(vec![theseus_client::resolve::session(conn, s).await?]),
        None => None,
    };
    Ok(serde_json::to_value(WorkWatchParams {
        limit: Some(a.limit.unwrap_or(LIMIT)),
        roots,
        // A person is looking at it, but only while it watches.
        interactive: Some(interactive),
        ended: None,
    })?)
}

/// The notifications that came while another answer was waited for, in their order.
type Early = Vec<(String, Value)>;

/// Run `theseus tasks`.
pub async fn run(conn: &mut Conn, json: bool, a: TasksArgs) -> Result<()> {
    if !a.keep.is_empty() {
        return keep(conn, json, &a.keep).await;
    }
    if a.history() {
        return history(conn, json, &a).await;
    }
    if a.graph || (json && !a.watch) {
        return cmd::tasks(conn, json, a.session).await;
    }
    let mut early = Early::new();
    let p = params(conn, &a, a.watch).await?;
    let v = conn
        .call(method::WORK_WATCH, p, |m, p| {
            early.push((m.to_string(), p.clone()))
        })
        .await?;
    let snap: WorkWatchResult = serde_json::from_value(v.clone())?;
    if json {
        println!("{}", serde_json::json!({"result": v}));
    } else {
        print_board(conn, &snap, a.session.is_none(), &mut early).await;
    }
    if !a.watch {
        let _ = conn
            .call(method::WORK_UNWATCH, serde_json::json!({}), |_, _| {})
            .await;
        return Ok(());
    }
    eprintln!(
        "watching the work board: {} of {} roots at position {} (Ctrl-C to stop)",
        snap.views.iter().filter(|v| v.parent.is_none()).count(),
        snap.total,
        snap.position
    );
    let mut follow = Follow::new(&snap);
    for (m, p) in early {
        follow.show(&m, &p, json)?;
    }
    while let Some(msg) = conn.next().await? {
        let Message::Notification(n) = msg else {
            continue;
        };
        if n.method == notify::EVENTS_LOST {
            // Fell behind: the snapshot again, then on.
            let p = params(conn, &a, true).await?;
            let mut early = Early::new();
            let v = conn
                .call(method::WORK_WATCH, p, |m, p| {
                    early.push((m.to_string(), p.clone()));
                })
                .await?;
            let snap: WorkWatchResult = serde_json::from_value(v.clone())?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({"method": n.method, "params": n.params})
                );
                println!("{}", serde_json::json!({"result": v}));
            } else {
                println!(
                    "-- events were lost; the board again at position {} --",
                    snap.position
                );
                print_board(conn, &snap, a.session.is_none(), &mut early).await;
            }
            follow.reset(&snap);
            for (m, p) in early {
                follow.show(&m, &p, json)?;
            }
            continue;
        }
        follow.show(&n.method, &n.params, json)?;
    }
    Ok(())
}

/// The snapshot, drawn at the terminal's width; with `whole`, a board of everything, the drawers he keeps open under it.
/// A change that comes while a drawer is read is kept in `early`, for the watch to tell once the board is drawn.
async fn print_board(conn: &mut Conn, snap: &WorkWatchResult, whole: bool, early: &mut Early) {
    let now = theseus_protocol::now_unix_ms();
    // What is now, by the daemon's word on each view (issue 166); the rest is a drawer away.
    let mut now_only = snap.clone();
    now_only.views = shelf::drawn(&snap.views, &[]);
    let away = snap
        .views
        .iter()
        .filter(|v| v.parent.is_none() && !now_only.views.iter().any(|x| x.id == v.id));
    let away = away.filter(|v| v.shelf == Some(Shelf::Agents)).count();
    let width = theseus_client::render::style::terminal_width();
    let mut lines = board::lines(&now_only, now, width);
    // A board with nothing on it says what ended today, so a finished task is not lost, and what is in each drawer; one
    // with something on it asks nothing more.
    if lines == ["no tasks"] {
        lines = vec![task_history::nothing_open(
            ended_today(conn, now, early).await,
        )];
        lines.extend(
            every_task(conn, early)
                .await
                .as_ref()
                .and_then(drawers_line),
        );
    } else if away > 0 {
        lines.push(format!("{away} in Agents: theseus tasks --show agents"));
    }
    if whole {
        lines.extend(kept_lines(conn, now, width, early).await);
    }
    for l in lines {
        println!("{l}");
    }
}

/// `--keep`: one change for each drawer that differs.
async fn keep(conn: &mut Conn, json: bool, want: &[Option<Shelf>]) -> Result<()> {
    use theseus_protocol::list_clear::{ListKeepParams, ListKeptParams, ListKeptResult};
    let want: Vec<Shelf> = want.iter().flatten().copied().collect();
    let v = conn
        .request(method::LIST_KEPT, ListKeptParams::default())
        .await?;
    let mut now: ListKeptResult = serde_json::from_value(v)?;
    for drawer in Shelf::ALL.into_iter().filter(|s| !s.is_now()) {
        let keep = want.contains(&drawer);
        if keep != now.kept.contains(&drawer) {
            let p = ListKeepParams {
                drawer,
                keep,
                discord: None,
            };
            now = serde_json::from_value(conn.request(method::LIST_KEEP, p).await?)?;
        }
    }
    if json {
        println!("{}", serde_json::json!({"result": now}));
        return Ok(());
    }
    let names: Vec<&str> = now.kept.iter().map(|s| s.name()).collect();
    match names.is_empty() {
        true => println!("No drawer is kept open."),
        false => println!("Kept open on every surface: {}.", names.join(", ")),
    }
    Ok(())
}

/// The drawers he keeps open, under what is now: of each the newest few that ran, and the newest few that did not.
async fn kept_lines(conn: &mut Conn, now: u64, width: usize, early: &mut Early) -> Vec<String> {
    use theseus_protocol::list_clear::{ListKeptParams, ListKeptResult};
    const EACH: usize = 5;
    let p = serde_json::to_value(ListKeptParams::default()).unwrap_or_default();
    let Ok(v) = conn
        .call(method::LIST_KEPT, p, |m, p| {
            early.push((m.to_string(), p.clone()));
        })
        .await
    else {
        return Vec::new();
    };
    let kept = serde_json::from_value::<ListKeptResult>(v).map(|r| r.kept);
    let kept = kept.unwrap_or_default();
    if kept.is_empty() {
        return Vec::new();
    }
    let Some(all) = every_task(conn, early).await else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for d in kept {
        let mut here = all.clone();
        here.tasks.retain(|t| t.shelf == Some(d));
        here.tasks
            .sort_by_key(|t| std::cmp::Reverse(t.updated_at_ms));
        let n = here.tasks.len();
        here.tasks.truncate(EACH);
        let planned = planned_lines(&all, &[d], now, false, EACH);
        if n == 0 && planned.is_empty() {
            continue;
        }
        if n == 0 {
            out.push(format!("── {}", d.name()));
            out.extend(planned);
            continue;
        }
        let more = match n > EACH {
            true => format!(", of {n} the newest: theseus tasks --show {}", d.typed()),
            false => String::new(),
        };
        let what = format!("tasks in {}{more}", d.name());
        out.push(format!("── {what}"));
        out.extend(task_history::lines(&here, now, width, &what, false));
        out.extend(planned);
    }
    out
}

/// Every task and planned record, each with where it is listed.
async fn every_task(conn: &mut Conn, early: &mut Early) -> Option<TaskListResult> {
    let p = serde_json::to_value(TaskListParams::default()).ok()?;
    let v = conn.call(method::TASK_LIST, p, |m, p| {
        early.push((m.to_string(), p.clone()));
    });
    serde_json::from_value(v.await.ok()?).ok()
}

/// What is not shown, by drawer, each with how much is in it: `In drawers: Done 59 · Agents 12 (theseus tasks --show done)`.
fn drawers_line(l: &TaskListResult) -> Option<String> {
    let runs = l.tasks.iter().map(|t| t.shelf);
    let all = shelf::drawers(runs.chain(l.shelves.values().copied().map(Some)));
    let one = all.first()?.0.typed();
    let names: Vec<String> = (all.iter())
        .map(|(d, n)| format!("{} {n}", d.name()))
        .collect();
    Some(format!(
        "In drawers: {} (theseus tasks --show {one})",
        names.join(" · ")
    ))
}

/// The tree as text; `total` is how many roots the board holds.
pub fn tree_lines_at(views: &[WorkView], now_ms: u64, width: usize, total: u64) -> Vec<String> {
    let roots = views.iter().filter(|v| v.parent.is_none()).count() as u64;
    task_tree::tree(views, now_ms, width, total.saturating_sub(roots).min(total))
        .into_iter()
        .map(|l| l.text)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use theseus_protocol::notices::Notice;

    fn view(v: Value) -> WorkView {
        let mut base = json!({
            "id": "exe_1", "kind": "conversation", "position": 9, "at_ms": 9, "root": "exe_1",
            "title": "", "state": "running",
            "attention": {"level": "working", "label": "turn 3", "since_ms": 5},
            "started_at_ms": 1, "state_since_ms": 5
        });
        for (k, x) in v.as_object().unwrap() {
            base[k] = x.clone();
        }
        serde_json::from_value(base).unwrap()
    }

    /// A drawer holds what was planned and never had a run, and what needs the owner stands above it.
    #[test]
    fn a_drawer_lists_the_planned_records_in_it() {
        let t = |id: &str, title: &str, at: u64| {
            json!({"id": id, "version": 1, "title": title, "state": "done", "owner": "agent",
            "origin": {"session": "ses_1", "principal": "operator"}, "created_at_ms": 1, "updated_at_ms": at})
        };
        let day = 86_400_000u64;
        let r: TaskListResult = serde_json::from_value(json!({"tasks": [],
            "records": [t("tsk_aaaaaa", "Buy a chart", 9 * day), t("tsk_bbbbbb", "Paint the buoy", 7 * day), t("tsk_cccccc", "Still open", 9 * day), t("tsk_dddddd", "Matt or gloss?", day)],
            "shelves": {"tsk_aaaaaa": "done", "tsk_bbbbbb": "done", "tsk_cccccc": "open", "tsk_dddddd": "needs_you"}}))
        .unwrap();
        assert_eq!(
            planned_lines(&r, &[Shelf::Done], 9 * day, false, usize::MAX),
            [
                "── 3 tasks with no run of their own",
                "  Matt or gloss? · task · needs you · 8 days ago · dddddd",
                "  Buy a chart · task · done · today · aaaaaa",
                "  Paint the buoy · task · done · 2 days ago · bbbbbb",
            ]
        );
        // Under what is now, a drawer that is kept open shows its newest few, and not again what needs him.
        assert_eq!(
            planned_lines(&r, &[Shelf::Done], 9 * day, false, 1),
            [
                "── 2 tasks with no run of their own, the newest 1",
                "  Buy a chart · task · done · today · aaaaaa",
            ]
        );
        let found = planned_lines(&r, &Shelf::ALL, 9 * day, true, usize::MAX).join("\n");
        assert!(found.contains("Buy a chart · task · done · in Done · today"));
        assert_eq!(
            found.matches(" · in ").count(),
            2,
            "one that is open is in none: {found}"
        );
    }

    /// A drawer's limit is its own: what needs the owner is never cut by it.
    #[test]
    fn what_needs_him_is_all_there_whatever_a_drawers_limit() {
        let t = |id: &str, shelf: &str, at: u64| -> TaskInfo {
            serde_json::from_value(json!({"task_id": id, "short": id, "execution_id": id, "parent_session_id": "", "parent_execution_id": "",
                "state": "complete", "spent_usd": 0.0, "limit_usd": 1.0, "cost_usd": 0.0, "turns": 1, "pending_confirms": 0,
                "created_at_ms": 1, "updated_at_ms": at, "wake_parent": false, "depth": 1, "shelf": shelf}))
            .unwrap()
        };
        let all = vec![
            t("a1", "agents", 9),
            t("n1", "needs_you", 1),
            t("a2", "agents", 8),
            t("d1", "done", 7),
            t("n2", "needs_you", 2),
        ];
        let ids: Vec<String> = drawer_tasks(all, &[Shelf::Agents], 1)
            .into_iter()
            .map(|t| t.task_id)
            .collect();
        assert_eq!(ids, ["n2", "n1", "a1"]);
    }

    /// The tree: roots by what they need, children under their parents in the
    /// order they began, one indent a level.
    #[test]
    fn the_tree_indents_children_under_their_parents() {
        let views = vec![
            view(
                json!({"id": "exe_idle", "title": "Quiet one", "state": "ready",
                "attention": {"level": "ready", "label": "ready", "since_ms": 1}}),
            ),
            view(json!({"id": "exe_1", "title": "Beta summary",
                "progress": {"steps_done": 1, "steps_total": 3, "at_ms": 1},
                "below": {"needs_you": 1, "working": 1, "done": 0, "failed": 0, "total": 3}})),
            view(
                json!({"id": "act_job", "kind": "job", "parent": "exe_task", "root": "exe_1",
                "title": "cargo test -p core", "started_at_ms": 7,
                "eta": {"usual_ms": 94000, "runs": 5},
                "attention": {"level": "working", "label": "running", "since_ms": 7}}),
            ),
            view(
                json!({"id": "exe_task", "kind": "task", "parent": "exe_1", "root": "exe_1",
                "title": "Read the buoys", "started_at_ms": 3,
                "attention": {"level": "working", "label": "turn 1", "since_ms": 3}}),
            ),
            view(
                json!({"id": "act_ask", "kind": "question", "parent": "exe_1", "root": "exe_1",
                "title": "fs.write notes.txt", "state": "needs_you", "started_at_ms": 4,
                "question": {"id": "act_ask", "kind": "approval", "prompt": "fs.write notes.txt",
                    "asked_by": {"id": "exe_1", "kind": "conversation", "title": "Beta summary"},
                    "options": [
                        {"id": "approve", "label": "Approve", "style": "primary", "takes_note": false, "effect": "runs"},
                        {"id": "decline", "label": "Decline", "style": "plain", "takes_note": true, "effect": "does not"}],
                    "floor": false, "may_answer": true},
                "attention": {"level": "needs_you", "label": "confirm fs.write: notes.txt", "since_ms": 4}}),
            ),
        ];
        assert_eq!(
            tree_lines_at(&views, 61_000, 100, 0),
            vec![
                "● ❝ Beta summary  exe_1",
                "    theseus answer ct_ask approve · theseus answer ct_ask decline --note …",
                "  ◐ ▷ Read the buoys  1:00  job 1:00                  e_task",
                "1 needs you · 1 working",
            ]
        );
    }

    /// A task that waits on an `owner_ask` (a question with choices, as the daemon now sends it
    /// on the task's own view) is answered by its choices, never by approve and decline; and a
    /// question of that kind whose options did not come says its answer is a number.
    #[test]
    fn a_task_that_asks_with_choices_is_answered_by_its_choices() {
        let ask = |options: Value| {
            view(
                json!({"id": "exe_task", "kind": "task", "parent": "exe_1", "root": "exe_1",
                "title": "Pick a quay", "started_at_ms": 3, "state": "needs_you",
                "attention": {"level": "needs_you", "label": "confirm owner_ask", "since_ms": 4},
                "question": {"id": "act_ask", "kind": "ask", "prompt": "Which quay first?",
                    "asked_by": {"id": "exe_task", "kind": "task", "title": "Pick a quay"},
                    "options": options, "choices": ["North quay", "East quay"],
                    "floor": false, "may_answer": true}}),
            )
        };
        let option = |id: &str, label: &str| json!({"id": id, "label": label, "style": "plain", "takes_note": false, "effect": "x"});
        let lines = |task: WorkView| {
            let root = view(json!({"id": "exe_1", "title": "Harbour log"}));
            tree_lines_at(&[root, task], 61_000, 120, 0)
        };
        let said = lines(ask(json!([
            option("choice:0", "North quay"),
            option("choice:1", "East quay"),
            option("choice:other", "Something else")
        ])));
        assert!(
            said.iter()
                .any(|l| l.trim()
                    == "theseus answer ct_ask choice:0 · theseus answer ct_ask choice:1"),
            "{said:#?}"
        );
        let bare = lines(ask(json!([])));
        assert!(
            bare.iter()
                .any(|l| l.contains("theseus answer ct_ask <number>")),
            "{bare:#?}"
        );
        for l in said.iter().chain(&bare) {
            assert!(!l.contains("approve") && !l.contains("decline"), "{l}");
        }
    }

    /// A task that ended says so in words; a notice says how loud it is.
    #[test]
    fn a_change_and_a_notice_are_one_line_each() {
        let v = view(
            json!({"id": "exe_abcdef123456", "kind": "task", "title": "Buoys",
            "previous": "running", "state": "done",
            "attention": {"level": "idle", "label": "complete", "since_ms": 9}}),
        );
        assert_eq!(
            theseus_client::render::task_tree::event_line(
                &theseus_client::render::task_tree::events(None, &v)[0]
            )
            .text,
            "✓ Buoys finished"
        );
        let n: Notice = serde_json::from_value(json!({
            "urgency": "interrupt", "why": "asked",
            "work": {"id": "act_1", "kind": "question", "title": ""},
            "root": {"id": "exe_1", "kind": "conversation", "title": ""},
            "line": "● Beta summary asks: fs.write notes.txt?", "position": 1, "at_ms": 1
        }))
        .unwrap();
        assert_eq!(
            crate::work::notice_line(&n),
            "!! ● Beta summary asks: fs.write notes.txt?"
        );
    }
}

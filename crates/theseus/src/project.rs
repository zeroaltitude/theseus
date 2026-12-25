//! `theseus projects` and `theseus project …` (theseus-n5ui2): long-term work
//! on the task graph. `projects` lists them (a bar of milestones done, the next
//! milestone and its date, the weekly review's next run); `project show ID`
//! prints the tree with dates; `project attached` says which project each conversation files its work under, and bare
//! `project` lists the attached ones under the projects (issue 157); `inbox`, `task …`, `edit`, `close`, `changed` and
//! `undo` are `plan.rs`; `project new`, `attach` and `detach` are the
//! owner's acts (refused inside a job, `client::OPERATORS`), as are `trust` and
//! `untrust` (a repository's own instruction files, theseus-wadu); `trusted` lists them. The review's run
//! log is `theseus routine runs <review>`.

use anyhow::Result;
use clap::Subcommand;
use theseus_client::Conn;
use theseus_protocol::method;
use theseus_protocol::next::NextAsk;
use theseus_protocol::projects::{
    MilestoneSpec, ProjectAttachParams, ProjectAttachResult, ProjectAttachmentsParams,
    ProjectAttachmentsResult, ProjectCreateParams, ProjectCreateResult, ProjectGrant, ProjectInfo,
    ProjectItemAddParams, ProjectItemCloseParams, ProjectItemListParams, ProjectItemsResult,
    ProjectListParams, ProjectListResult, ProjectShowParams, ProjectShowResult, ProjectTrustParams,
    ProjectTrustedParams, ProjectTrustedResult,
};
use theseus_protocol::tasks::{TaskKind, TaskRecord};

use crate::cmd::output;
use crate::plan::{TaskCmd, Words};
use theseus_client::render::time::{fmt_date, fmt_starts};
use theseus_protocol::plan::OpenGoes;

const BAR: usize = 7;

#[derive(Subcommand, Debug)]
pub enum ProjectCmd {
    /// The open projects (`theseus projects`); `--all` adds the closed.
    List {
        #[arg(long)]
        all: bool,
    },
    /// A project and everything under it, with dates.
    Show { id: String },
    /// Your tasks that are in no project.
    Inbox,
    /// What is on today, and in the days after it: your calendar beside your tasks, with what Theseus does about each.
    Today {
        /// How many days, today the first.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=14))]
        days: u32,
    },
    /// What can be begun now, in the order it comes: your order, then priority, then dates.
    Next(Of),
    /// Everything that is open, in the same order.
    Open(Of),
    /// What is open though the day it was due on is over.
    Late(Of),
    /// What the last seven days of a project came to: what moved, what did not, what it cost, what comes next. From its
    /// records; it asks no model.
    Week {
        project: String,
        #[arg(long)]
        days: Option<u32>,
    },
    /// Have Theseus take the next task of a project by itself, one after another, for so much in all; or `--off`.
    Take(Take),
    /// What Theseus changed of your plan since you looked, each with the command that takes it back; then you have
    /// seen it. `--all` adds what you have seen.
    Changed {
        #[arg(long)]
        all: bool,
    },
    /// Your tasks: add, do (have Theseus do it), mine, keep, remind, look, answer, done, pause, resume, wont-do, reopen, edit, move.
    Task {
        #[command(subcommand)]
        cmd: TaskCmd,
    },
    /// Change a project's title, goal or date; what is not said stays.
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        words: Words,
    },
    /// What Theseus does without asking for each kind of thing you mention, and what you answered; with a kind, change it.
    Assumes {
        /// The kind, as the list names it.
        kind: Option<String>,
        /// `keep`, `remind`, `look`, or `ask` (the default): to be asked again.
        #[arg(requires = "kind")]
        how: Option<String>,
        /// For `remind`: `this_evening`, `tomorrow`, `weekend`, `next_week`, `hour_before`, `evening_before`, `then`.
        #[arg(long, requires = "how")]
        time: Option<String>,
    },
    /// Take an act back, by the id it was printed with.
    Undo { id: String },
    /// Make a project: its goal and dated milestones. It costs nothing and starts nothing; with `--review`, its week is
    /// written from its records and posted to your direct messages, which costs nothing either.
    New {
        title: String,
        /// What the project is for.
        #[arg(long)]
        objective: Option<String>,
        /// How to know it is done; repeat for more.
        #[arg(long = "accept")]
        accept: Vec<String>,
        /// A milestone, `TITLE@WHEN` (`Survey the moorings@2026-11-03`, `Chart@fri 09:00`); repeat.
        #[arg(long = "milestone")]
        milestone: Vec<String>,
        /// When it should be done.
        #[arg(long)]
        due: Option<String>,
        /// A weekly review, by its schedule (`mon 08:00`). None unless you say so.
        #[arg(long)]
        review: Option<String>,
    },
    /// Which project a conversation files its work under; without SESSION, every private conversation's.
    Attached { session: Option<String> },
    /// File a conversation's work under a project from now on (ID is its id, the end of it, or its title). Tasks
    /// already started and weekly reviews stay as they are. Yours alone, from your own terminal.
    Attach { session: String, id: String },
    /// Take a conversation out of its project. What is already filed stays.
    Detach { session: String },
    /// A project's own list of items: add one, close one, or list them.
    Item {
        #[command(subcommand)]
        cmd: ItemCmd,
    },
    /// End a project: it shows what ends, asks where its open tasks go and then once, and stops its weekly review and
    /// its reminders. Never while a run carries part of it.
    Close {
        project: String,
        /// End it as given up rather than finished.
        #[arg(long = "wont-do", visible_alias = "dropped")]
        dropped: bool,
        /// Where its open tasks go.
        #[arg(long, value_parser = open_goes)]
        open: Option<OpenGoes>,
        /// One line on why, kept with the project.
        #[arg(long)]
        reason: Option<String>,
        /// Do not ask first.
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Trust a repository: its own AGENTS.md and CLAUDE.md join the system block. Yours to give, from
    /// your own shell; the path defaults to the current directory.
    Trust { path: Option<String> },
    /// Take a repository's trust back; its files are named, not read.
    Untrust { path: Option<String> },
    /// The trusted repositories.
    Trusted,
}

/// That Theseus takes a project's next task by itself.
#[derive(clap::Args, Debug)]
pub struct Take {
    pub project: String,
    /// The most it may spend on all of them together, in dollars.
    #[arg(long, conflicts_with = "off")]
    pub budget: Option<f64>,
    /// How many at a time (one, unless you say).
    #[arg(long, conflicts_with = "off")]
    pub at_once: Option<u32>,
    /// Not any more. What it has begun goes on.
    #[arg(long)]
    pub off: bool,
    /// Ask nothing.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

/// Which tasks an answer is about.
#[derive(clap::Args, Debug, Default)]
pub struct Of {
    /// In this project alone (its id or title), or `inbox`.
    #[arg(long = "in", value_name = "PROJECT")]
    pub project: Option<String>,
    /// Up to two hundred of them, not the first twenty.
    #[arg(long)]
    pub all: bool,
}

/// `theseus project item …`: the project's items, each a title and a state.
#[derive(Subcommand, Debug)]
pub enum ItemCmd {
    /// Add an item to a project (its id, an end of it, or its title).
    Add { project: String, title: String },
    /// Close an item (its id, or an end of it).
    Close { item: String },
    /// A project's open items; `--all` adds the closed.
    List {
        project: String,
        #[arg(long)]
        all: bool,
    },
}

impl Default for ProjectCmd {
    fn default() -> Self {
        ProjectCmd::List { all: false }
    }
}

/// `Title@when` into a milestone; the last `@` splits, so a title may hold one.
pub fn milestone_of(s: &str) -> MilestoneSpec {
    match s.rsplit_once('@') {
        Some((t, w)) if !w.trim().is_empty() => MilestoneSpec {
            title: t.trim().to_string(),
            due: Some(w.trim().to_string()),
        },
        _ => MilestoneSpec {
            title: s.trim().to_string(),
            due: None,
        },
    }
}

pub async fn run(conn: &mut Conn, json: bool, cmd: ProjectCmd) -> Result<()> {
    match cmd {
        ProjectCmd::List { all } => list(conn, json, all).await,
        ProjectCmd::Show { id } => {
            let v = conn
                .request(method::PROJECT_SHOW, ProjectShowParams { id })
                .await?;
            output(json, v, |r: ProjectShowResult| {
                for l in show_lines(&r, theseus_protocol::now_unix_ms()) {
                    println!("{l}");
                }
                Ok(())
            })
        }
        ProjectCmd::New {
            title,
            objective,
            accept,
            milestone,
            due,
            review,
        } => {
            let p = ProjectCreateParams {
                due,
                title,
                objective,
                acceptance: accept,
                milestones: milestone.iter().map(|m| milestone_of(m)).collect(),
                review,
                ..Default::default()
            };
            let v = conn.request(method::PROJECT_CREATE, p).await?;
            output(json, v, |r: ProjectCreateResult| {
                let now = theseus_protocol::now_unix_ms();
                println!(
                    "project {} made: {}",
                    short(&r.project.id),
                    list_lines(std::slice::from_ref(&r.project), now)[0]
                );
                if let Some(rv) = &r.project.review {
                    println!(
                        "  weekly review: routine {} (`theseus routine runs {}` is its history)",
                        short(rv),
                        short(rv)
                    );
                }
                if let Some(u) = &r.undo {
                    println!("  undo: theseus project undo {u}");
                }
                Ok(())
            })
        }
        ProjectCmd::Close {
            project,
            dropped,
            open,
            reason,
            yes,
        } => crate::plan::close(conn, json, (project, dropped, open, reason), yes).await,
        ProjectCmd::Inbox => crate::plan::inbox(conn, json).await,
        ProjectCmd::Today { days } => crate::today::run(conn, json, days).await,
        ProjectCmd::Next(of) => crate::plan::next(conn, json, NextAsk::Next, of).await,
        ProjectCmd::Open(of) => crate::plan::next(conn, json, NextAsk::Open, of).await,
        ProjectCmd::Late(of) => crate::plan::next(conn, json, NextAsk::Late, of).await,
        ProjectCmd::Week { project, days } => crate::plan::week(conn, json, project, days).await,
        ProjectCmd::Take(t) => crate::plan::take(conn, json, t).await,
        ProjectCmd::Changed { all } => crate::plan::changed(conn, json, all).await,
        ProjectCmd::Task { cmd } => crate::plan::task(conn, json, cmd).await,
        ProjectCmd::Edit { id, title, words } => {
            crate::plan::edit(conn, json, (id, title, words)).await
        }
        ProjectCmd::Assumes { kind, how, time } => {
            crate::plan::assumes(conn, json, (kind, how, time)).await
        }
        ProjectCmd::Undo { id } => crate::plan::undo(conn, json, id).await,
        ProjectCmd::Item { cmd } => item(conn, json, cmd).await,
        ProjectCmd::Attached { session } => attached(conn, json, session).await,
        ProjectCmd::Attach { session, id } => attach(conn, json, session, Some(id)).await,
        ProjectCmd::Detach { session } => attach(conn, json, session, None).await,
        ProjectCmd::Trust { path } => trust(conn, json, method::PROJECT_TRUST, path).await,
        ProjectCmd::Untrust { path } => trust(conn, json, method::PROJECT_UNTRUST, path).await,
        ProjectCmd::Trusted => {
            let v = conn
                .request(method::PROJECT_TRUSTED, ProjectTrustedParams {})
                .await?;
            output(json, v, |r: ProjectTrustedResult| {
                if r.trusted.is_empty() {
                    println!("no repository is trusted");
                }
                for g in &r.trusted {
                    println!("{}  {}  (by {} via {})", short(&g.id), g.root, g.by, g.via);
                }
                Ok(())
            })
        }
    }
}

/// `theseus project item add|close|list`: the words are the core's own
/// (`project::items`), so the CLI and a chat say the same thing.
async fn item(conn: &mut Conn, json: bool, cmd: ItemCmd) -> Result<()> {
    let (name, params, closed) = match cmd {
        ItemCmd::Add { project, title } => (
            method::PROJECT_ITEM_ADD,
            serde_json::to_value(ProjectItemAddParams {
                project,
                title,
                ..Default::default()
            })?,
            false,
        ),
        ItemCmd::Close { item } => (
            method::PROJECT_ITEM_CLOSE,
            serde_json::to_value(ProjectItemCloseParams {
                item,
                ..Default::default()
            })?,
            true,
        ),
        ItemCmd::List { project, all } => (
            method::PROJECT_ITEM_LIST,
            serde_json::to_value(ProjectItemListParams { project, all })?,
            false,
        ),
    };
    let v = conn.request(name, params).await?;
    output(json, v, |r: ProjectItemsResult| {
        match (name, &r.changed) {
            (method::PROJECT_ITEM_ADD, Some(i)) => {
                println!(
                    "{}",
                    theseus_protocol::projects::item_added(&r.title, &i.title)
                );
            }
            (method::PROJECT_ITEM_CLOSE, Some(i)) if closed => {
                println!("{}", theseus_protocol::projects::item_closed(&i.title));
            }
            _ => println!(
                "{}",
                theseus_protocol::projects::item_list(&r.title, &r.items)
            ),
        }
        Ok(())
    })
}

/// `--open`'s two words.
fn open_goes(s: &str) -> Result<OpenGoes, String> {
    match s {
        "inbox" => Ok(OpenGoes::Inbox),
        "wont-do" | "drop" => Ok(OpenGoes::Drop),
        other => Err(format!("`inbox` or `wont-do`, not `{other}`")),
    }
}

/// `theseus project trust|untrust`: the path made absolute here, against the
/// CLI's own directory, since the daemon would read it against its own.
async fn trust(conn: &mut Conn, json: bool, name: &str, path: Option<String>) -> Result<()> {
    let path = match path {
        Some(p) => std::path::absolute(p)?,
        None => std::env::current_dir()?,
    };
    let params = ProjectTrustParams {
        path: path.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let v = conn.request(name, params).await?;
    output(json, v, |g: ProjectGrant| {
        let verb = if name == method::PROJECT_TRUST {
            "trusted"
        } else {
            "untrusted"
        };
        println!("{verb}: {} ({})", g.root, short(&g.id));
        Ok(())
    })
}

/// `theseus projects`: them, and the conversations that file their work under one.
pub async fn list(conn: &mut Conn, json: bool, all: bool) -> Result<()> {
    let v = conn
        .request(method::PROJECT_LIST, ProjectListParams { all })
        .await?;
    let mut filed = match json {
        true => ProjectAttachmentsResult::default(),
        false => serde_json::from_value(attachments(conn, None).await?)?,
    };
    let news = match json {
        true => vec![],
        false => crate::plan::news(conn).await?,
    };
    filed.conversations.retain(|a| a.project.is_some());
    filed.more = 0;
    output(json, v, |r: ProjectListResult| {
        for l in list_lines(&r.projects, theseus_protocol::now_unix_ms()) {
            println!("{l}");
        }
        if !filed.conversations.is_empty() {
            println!("\nConversations that file their work under one (`theseus project detach ID` takes one out):");
            for l in attached_lines(&filed) {
                println!("  {l}");
            }
        }
        if !news.is_empty() {
            println!("\nChanged since you looked (`theseus project changed` puts these away):");
            for l in &news {
                println!("  {l}");
            }
        }
        Ok(())
    })
}

/// `project.attachments`, for the conversation `session` names (its id, the end of it, or its title) or for them all.
async fn attachments(conn: &mut Conn, session: Option<String>) -> Result<serde_json::Value> {
    let named = session.map(|s| theseus_client::resolve::trimmed(&s).to_string());
    let p = ProjectAttachmentsParams { session: named };
    conn.request(method::PROJECT_ATTACHMENTS, p).await
}

/// `theseus project attached`: a read.
async fn attached(conn: &mut Conn, json: bool, session: Option<String>) -> Result<()> {
    let v = attachments(conn, session).await?;
    output(json, v, |r: ProjectAttachmentsResult| {
        for l in attached_lines(&r) {
            println!("{l}");
        }
        Ok(())
    })
}

/// `a1b2c3 Harbour notes · Project: “Harbour survey”`
pub fn attached_lines(r: &ProjectAttachmentsResult) -> Vec<String> {
    let mut lines: Vec<String> = (r.conversations.iter())
        .map(|a| format!("{} {} · {}", short(&a.session), a.named(), a.line()))
        .collect();
    if r.more > 0 {
        lines.push(format!("… and {} more, in no project", r.more));
    }
    if lines.is_empty() {
        lines.push("no private conversation yet".into());
    }
    lines
}

/// `project attach` and `detach`: the conversation is read, and the change names what it replaces, so one that moved
/// in between is refused and not written over.
async fn attach(conn: &mut Conn, json: bool, session: String, id: Option<String>) -> Result<()> {
    let r: ProjectAttachmentsResult =
        serde_json::from_value(attachments(conn, Some(session)).await?)?;
    let Some(seen) = r.conversations.first() else {
        anyhow::bail!("no such conversation");
    };
    let p = ProjectAttachParams {
        session: seen.session.clone(),
        project: id,
        was: Some(seen.seen()),
        ..Default::default()
    };
    let v = conn.request(method::PROJECT_ATTACH, p).await?;
    output(json, v, |r: ProjectAttachResult| {
        println!("{}", r.said);
        Ok(())
    })
}

pub(crate) fn short(id: &str) -> &str {
    &id[id.len().saturating_sub(6)..]
}

/// `▰▰▰▱▱▱▱ 3/7  a1b2c3 Harbour survey · next Chart the moorings Fri 09:00 · 1 overdue · review Mon 08:00`
pub fn list_lines(projects: &[ProjectInfo], now_ms: u64) -> Vec<String> {
    if projects.is_empty() {
        return vec!["no projects: `theseus project new TITLE --milestone TITLE@WHEN`".into()];
    }
    projects
        .iter()
        .map(|p| {
            let mut s = format!("{}  {} {}", p.progress.bar(BAR), short(&p.id), p.title);
            if p.state != "accepted" && p.state != "in_progress" {
                s.push_str(&format!(" [{}]", p.state));
            }
            if let (Some(t), Some(d)) = (&p.next_title, p.progress.next_due_ms) {
                s.push_str(&format!(" · next {t} {}", fmt_starts(d, now_ms)));
            } else if let Some(t) = &p.next_title {
                s.push_str(&format!(" · next {t}"));
            }
            if p.progress.overdue > 0 {
                s.push_str(&format!(" · {} overdue", p.progress.overdue));
            }
            if p.progress.steps_total > 0 {
                s.push_str(&format!(
                    " · steps {}/{}",
                    p.progress.steps_done, p.progress.steps_total
                ));
            }
            match p.review_next_ms {
                Some(at) => s.push_str(&format!(" · review {}", fmt_starts(at, now_ms))),
                None if p.review.is_some() => s.push_str(" · review paused"),
                None => s.push_str(" · no review"),
            }
            s
        })
        .collect()
}

/// The project's line, its goal, then the tree with dates.
pub fn show_lines(r: &ProjectShowResult, now_ms: u64) -> Vec<String> {
    let mut out = list_lines(std::slice::from_ref(&r.project), now_ms);
    if !r.project.objective.is_empty() {
        out.push(format!("  goal: {}", r.project.objective));
    }
    for a in &r.project.acceptance {
        out.push(format!("  done when: {a}"));
    }
    let by_parent = |id: &str| -> Vec<&TaskRecord> {
        let mut v: Vec<&TaskRecord> = r
            .records
            .iter()
            .filter(|t| t.parent.as_deref() == Some(id))
            .collect();
        v.sort_by_key(|t| (t.due_at_ms.unwrap_or(u64::MAX), t.created_at_ms));
        v
    };
    let mut stack: Vec<(&TaskRecord, usize)> = by_parent(&r.project.id)
        .into_iter()
        .rev()
        .map(|t| (t, 1))
        .collect();
    while let Some((t, depth)) = stack.pop() {
        let mark = match t.kind {
            TaskKind::Milestone => "⚑",
            _ => "·",
        };
        let state = match (r.stages.get(&t.id), t.due_at_ms) {
            (Some(s), _) => s.said(),
            (None, Some(d)) if d < now_ms && !t.state.is_closed() => "OVERDUE".into(),
            (None, _) => theseus_protocol::stage::Stage::ended(t.state)
                .map_or("open".into(), |s| s.word().to_lowercase()),
        };
        let due = t
            .due_at_ms
            .map_or(String::new(), |d| format!(" · due {}", fmt_date(d)));
        out.push(format!(
            "{}{mark} {} \"{}\" [{state}]{due}",
            "  ".repeat(depth),
            short(&t.id),
            t.title
        ));
        for c in by_parent(&t.id).into_iter().rev() {
            stack.push((c, depth + 1));
        }
    }
    out.extend(task_lines(r));
    out
}

/// The tasks involved in the project, those still going first: each its short id, title, state, when it
/// started and ended, and how it was involved; the rest counted.
fn task_lines(r: &ProjectShowResult) -> Vec<String> {
    if r.tasks.is_empty() {
        return vec![];
    }
    let p = &r.project;
    let mut out = vec![format!(
        "  tasks ({}, {} running):",
        p.tasks, p.tasks_running
    )];
    for t in &r.tasks {
        let ended = t
            .ended_at_ms
            .map_or(String::new(), |e| format!(" · ended {}", fmt_date(e)));
        out.push(format!(
            "    {} \"{}\" [{}] · started {}{ended} · {}",
            t.short,
            t.title,
            t.state,
            fmt_date(t.started_at_ms),
            t.how
        ));
    }
    if r.tasks_more > 0 {
        out.push(format!("    … and {} more", r.tasks_more));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{asks_nothing, said_yes};
    use theseus_protocol::projects::ProjectProgress;
    use theseus_protocol::tasks::TaskState;

    fn info() -> ProjectInfo {
        ProjectInfo {
            id: "tsk_00harbour".into(),
            title: "Harbour survey".into(),
            objective: "Chart every mooring".into(),
            acceptance: vec!["every mooring has a depth".into()],
            state: "accepted".into(),
            progress: ProjectProgress {
                milestones_done: 3,
                milestones_total: 7,
                steps_done: 1,
                steps_total: 4,
                next_due_ms: Some(1_790_000_000_000),
                overdue: 1,
            },
            next_title: Some("Chart the moorings".into()),
            review: Some("ses_review".into()),
            review_next_ms: Some(1_790_100_000_000),
            ..Default::default()
        }
    }

    /// The list line: the bar, the short id, the next milestone, what is late,
    /// and the review's time.
    #[test]
    fn a_list_line_carries_the_bar_the_next_milestone_and_the_review() {
        theseus_client::render::time::pin_for_tests();
        let l = list_lines(&[info()], 1_789_999_000_000);
        assert!(
            l[0].starts_with("▰▰▰▱▱▱▱ 3/7  arbour Harbour survey"),
            "{}",
            l[0]
        );
        assert!(l[0].contains("next Chart the moorings"), "{}", l[0]);
        assert!(l[0].contains("1 overdue"), "{}", l[0]);
        assert!(l[0].contains("steps 1/4"), "{}", l[0]);
        assert!(l[0].contains("review "), "{}", l[0]);
    }

    /// Each conversation's line: its id's end, its name, where it is, and its project, a closed one said so.
    #[test]
    fn an_attached_line_names_the_conversation_and_its_project() {
        use theseus_protocol::projects::{AttachedProject, Filed};
        let one = |project| Filed {
            session: "ses_00a1b2c3".into(),
            title: "Harbour notes".into(),
            place: "Discord, direct messages".into(),
            project,
            ..Default::default()
        };
        let old = AttachedProject {
            id: "tsk_1".into(),
            title: "Pier repairs".into(),
            closed: true,
        };
        let r = ProjectAttachmentsResult {
            conversations: vec![one(Some(old)), one(None)],
            more: 3,
        };
        assert_eq!(
            attached_lines(&r),
            [
                "a1b2c3 Harbour notes · Discord, direct messages · Project: “Pier repairs” (closed)",
                "a1b2c3 Harbour notes · Discord, direct messages · Project: none",
                "… and 3 more, in no project",
            ]
        );
        assert_eq!(
            attached_lines(&Default::default()),
            ["no private conversation yet"]
        );
    }

    /// A milestone is `Title@when`; the last `@` splits.
    #[test]
    fn a_milestone_reads_its_title_and_date() {
        let m = milestone_of("Survey@Harbour@fri 09:00");
        assert_eq!(
            (m.title.as_str(), m.due.as_deref()),
            ("Survey@Harbour", Some("fri 09:00"))
        );
        assert_eq!(milestone_of("No date").due, None);
    }

    /// The tree: milestones by date, overdue marked.
    #[test]
    fn show_prints_the_tree_with_dates() {
        theseus_client::render::time::pin_for_tests();
        let mut m = TaskRecord {
            id: "tsk_00m1".into(),
            title: "Chart the moorings".into(),
            parent: Some("tsk_00harbour".into()),
            kind: TaskKind::Milestone,
            due_at_ms: Some(1_789_000_000_000),
            state: TaskState::Accepted,
            ..Default::default()
        };
        let r = ProjectShowResult {
            stages: Default::default(),
            project: info(),
            records: vec![TaskRecord::default(), m.clone()],
            ..Default::default()
        };
        let lines = show_lines(&r, 1_790_000_000_000);
        assert!(lines
            .iter()
            .any(|l| l.contains("goal: Chart every mooring")));
        let ms = lines.iter().find(|l| l.contains("⚑")).unwrap();
        assert!(ms.contains("OVERDUE") && ms.contains("due 2026"), "{ms}");
        m.state = TaskState::Done;
        let r = ProjectShowResult {
            stages: Default::default(),
            project: info(),
            records: vec![m],
            ..Default::default()
        };
        assert!(!show_lines(&r, 1_790_000_000_000)
            .iter()
            .any(|l| l.contains("OVERDUE")));
    }

    /// `theseus project close`: its words parse (`plan.rs` holds what it asks).
    #[test]
    fn close_parses_its_words_and_asks_once() {
        use clap::Parser as _;
        let cli = crate::Cli::try_parse_from([
            "theseus",
            "project",
            "close",
            "tsk_00harbour",
            "--dropped",
            "--open",
            "inbox",
            "--reason",
            "moved",
            "-y",
        ])
        .unwrap();
        let Some(crate::Cmd::Project {
            cmd:
                Some(ProjectCmd::Close {
                    project,
                    dropped,
                    open,
                    reason,
                    yes,
                }),
        }) = Some(cli.cmd)
        else {
            panic!("not a project close");
        };
        assert_eq!(
            (project.as_str(), dropped, reason.as_deref(), yes),
            ("tsk_00harbour", true, Some("moved"), true)
        );
        assert_eq!(open, Some(OpenGoes::Inbox));
        assert!(asks_nothing(false, true).is_none());
        assert!(asks_nothing(true, true).unwrap().contains("--yes"));
        assert!(asks_nothing(false, false).unwrap().contains("terminal"));
        assert!(said_yes("y\n") && said_yes(" YES ") && !said_yes("\n") && !said_yes("no"));
    }

    /// `project show` lists the tasks involved: running first as the daemon sent them, with when they started
    /// and ended and how, and the rest counted.
    #[test]
    fn show_lists_the_tasks_involved_and_counts_the_rest() {
        use theseus_protocol::projects::ProjectTask;
        let mut project = info();
        project.tasks = 53;
        project.tasks_running = 1;
        let task = |short: &str, state: &str, ended: Option<u64>, how: &str| ProjectTask {
            task_id: format!("ses_{short}"),
            short: short.into(),
            title: "Sound the channel".into(),
            state: state.into(),
            ended: ended.is_some(),
            how: how.into(),
            started_at_ms: 1_789_000_000_000,
            ended_at_ms: ended,
        };
        let r = ProjectShowResult {
            stages: Default::default(),
            project,
            tasks: vec![
                task("run001", "running", None, "started for it"),
                task(
                    "end002",
                    "complete",
                    Some(1_789_000_600_000),
                    "weekly review",
                ),
            ],
            tasks_more: 51,
            ..Default::default()
        };
        let lines = show_lines(&r, 1_790_000_000_000);
        let at = lines
            .iter()
            .position(|l| l.contains("tasks (53, 1 running)"))
            .unwrap();
        assert!(
            lines[at + 1].contains("run001 \"Sound the channel\" [running] · started 2026"),
            "{lines:?}"
        );
        assert!(lines[at + 1].ends_with("· started for it") && !lines[at + 1].contains("ended"));
        assert!(
            lines[at + 2].contains("[complete]")
                && lines[at + 2].contains("· ended 2026")
                && lines[at + 2].ends_with("weekly review")
        );
        assert_eq!(lines[at + 3], "    … and 51 more");
        // A project nobody worked on prints no section.
        let none = ProjectShowResult {
            stages: Default::default(),
            project: info(),
            ..Default::default()
        };
        assert!(!show_lines(&none, 1_790_000_000_000)
            .iter()
            .any(|l| l.contains("tasks (")));
    }
}

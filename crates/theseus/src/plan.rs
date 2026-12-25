//! What the owner plans, from his terminal (issue 157, step 2): `theseus project inbox`, `task add|done|drop|reopen|edit|
//! move`, `edit`, `close`, `changed` and `undo`. Each change is one `project.act`, and what is printed is the daemon's own
//! sentence, with the command that takes it back.

use anyhow::Result;
use clap::Subcommand;
use theseus_client::Conn;
use theseus_protocol::help::{HabitsResult, HelpHow};
use theseus_protocol::next::{NextAsk, NextParams, NextResult, WeekParams, WeekResult};
use theseus_protocol::plan::{
    ends_lines, ChangesParams, ChangesResult, MorePatch, OpenGoes, PlanAct, PlanActParams,
    PlanActResult, PlanChange, PlanEnds, PlanLink, PlanPatch, PlanPlace, Plans, DROP, INBOX_NAME,
};
use theseus_protocol::plan_more::{
    LinkState, LinksParams, LinksResult, TakersParams, TakersResult,
};
use theseus_protocol::projects::ProjectEnd;
use theseus_protocol::stage::{HIS, THESEUS};
use theseus_protocol::tasks::TaskRecord;
use theseus_protocol::{method, TaskListParams, TaskListResult};

use crate::cmd::output;
use theseus_client::render::time::fmt_date;

/// `theseus project task …`: a task is named by its id, or the end of it.
#[derive(Subcommand, Debug)]
pub enum TaskCmd {
    /// Write a task down: in the Inbox, unless `--to` says where.
    Add {
        title: String,
        /// Where: a project (its id or title), a milestone or a task (its id).
        #[arg(long, default_value = INBOX_NAME)]
        to: String,
        #[command(flatten)]
        words: Words,
        #[command(flatten)]
        more: More,
        /// A milestone of the project, not a task.
        #[arg(long)]
        milestone: bool,
        /// It is yours to do. With neither this nor `--theseus`, you are asked whose it is, unless its project has Theseus take its tasks.
        #[arg(long, conflicts_with_all = ["theseus", "milestone"])]
        mine: bool,
        /// It is Theseus's to do.
        #[arg(long, conflicts_with = "milestone")]
        theseus: bool,
    },
    /// Have Theseus do them: shows what it will be told and the budget, and asks. A task that failed is tried again.
    Do {
        #[arg(required = true)]
        ids: Vec<String>,
        /// The budget of each, in dollars.
        #[arg(long)]
        budget: Option<f64>,
        /// A line to go with it: the answer to what it needed.
        #[arg(long)]
        say: Option<String>,
        /// Ask nothing.
        #[arg(long)]
        yes: bool,
    },
    /// You do them yourself.
    Mine {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Give a task to a running task or a panel, which does it beside its own work; without a name, those that are running.
    Give {
        id: Option<String>,
        /// The running task or panel: its title, its id, or the end of it.
        #[arg(requires = "id")]
        to: Option<String>,
    },
    /// Just keep a task: it is on your list, and nothing is said of it.
    Keep { id: String },
    /// Be reminded of a task: at its own date, or `--at` a time.
    Remind {
        id: String,
        /// When: `sat 9:00`, `tomorrow 18:00`, `in 3h`.
        #[arg(long)]
        at: Option<String>,
    },
    /// Answer what you were asked about a task you mentioned, by the number of the answer as `project changed` lists it.
    Answer {
        id: String,
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        choice: u32,
    },
    /// Have Theseus look into a task: it only reads, for $0.50 at most, and writes down on it what it found.
    Look { id: String },
    /// Hold tasks, with whatever works on them, until you resume them.
    Pause {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Let paused tasks go on.
    Resume {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Tasks are done.
    Done {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    #[command(name = "wont-do", visible_alias = "drop", about = format!("Tasks {}", DROP.past))]
    Drop {
        #[arg(required = true)]
        ids: Vec<String>,
        /// With what is open under them.
        #[arg(long)]
        with_parts: bool,
    },
    /// Open tasks again.
    Reopen {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Change a task's words, its date, its priority, when it may begin, what it waits for, its notes or its links; what is
    /// not said stays.
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        words: Words,
        #[command(flatten)]
        more: More,
    },
    /// Put a task right before or right after another in your order, in what that one is in; with neither, it goes by its
    /// priority and date again.
    Order {
        id: String,
        #[arg(long, conflicts_with = "after")]
        before: Option<String>,
        #[arg(long)]
        after: Option<String>,
    },
    /// How a task's links stand where they live: a GitHub issue or pull request is asked now.
    Links { id: String },
    /// Move tasks, each with what is under it.
    Move {
        #[arg(required = true)]
        ids: Vec<String>,
        /// Where: `inbox`, a project (its id or title), a milestone or a task (its id).
        #[arg(long)]
        to: String,
    },
}

/// What a task or a project says beside its title.
#[derive(clap::Args, Debug, Default)]
pub struct Words {
    /// What it is for.
    #[arg(long)]
    pub why: Option<String>,
    /// How to know it is done; repeat for more.
    #[arg(long = "accept")]
    pub accept: Vec<String>,
    /// Its date: `2026-11-03`, `fri 09:00`, `in 3d`, or `none`.
    #[arg(long)]
    pub due: Option<String>,
}

impl Words {
    fn patch(self, title: Option<String>, more: More) -> PlanPatch {
        PlanPatch {
            title,
            objective: self.why,
            acceptance: (!self.accept.is_empty()).then_some(self.accept),
            due: self.due,
            waits_for: more.waits_for(),
            more: more.patch(),
        }
    }
}

/// What a task has beside its words and its date.
#[derive(clap::Args, Debug, Default)]
pub struct More {
    /// `first`, `normal`, `later`, or `none`.
    #[arg(long)]
    pub priority: Option<String>,
    /// Not before: `2026-11-03`, `fri 09:00`, `in 3d`, or `none`.
    #[arg(long)]
    pub start: Option<String>,
    /// A task it waits for (its id); repeat for more, `none` for no task. It replaces the list.
    #[arg(long = "after-task", value_name = "ID")]
    pub after_task: Vec<String>,
    /// Its notes, whole; an empty text clears them.
    #[arg(long)]
    pub notes: Option<String>,
    /// A link, `ADDRESS` or `TITLE=ADDRESS`; repeat for more, `none` for no link. It replaces the list.
    #[arg(long = "link")]
    pub link: Vec<String>,
}

impl More {
    fn waits_for(&self) -> Option<Vec<String>> {
        let all = self.after_task.iter().filter(|s| *s != "none");
        (!self.after_task.is_empty()).then(|| all.cloned().collect())
    }

    fn patch(self) -> MorePatch {
        let links = self
            .link
            .iter()
            .filter(|s| *s != "none")
            .map(|s| link_of(s));
        MorePatch {
            priority: self.priority,
            start: self.start,
            notes: self.notes,
            links: (!self.link.is_empty()).then(|| links.collect()),
            help: None,
            remind: None,
        }
    }
}

/// `TITLE=ADDRESS`, or the address alone, whatever it holds: a title ends at the first `=` before the address begins.
fn link_of(s: &str) -> PlanLink {
    let whole = ["http://", "https://"]
        .iter()
        .any(|m| s.trim_start().starts_with(m));
    let at = ["=http://", "=https://"]
        .iter()
        .filter_map(|m| s.find(m).filter(|_| !whole))
        .min();
    match at {
        Some(i) => PlanLink {
            title: Some(s[..i].trim().to_string()),
            url: s[i + 1..].trim().to_string(),
        },
        None => PlanLink {
            title: None,
            url: s.trim().to_string(),
        },
    }
}

impl TaskCmd {
    fn act(self) -> PlanAct {
        match self {
            TaskCmd::Add {
                title,
                to,
                words,
                more,
                milestone,
                mine,
                theseus,
            } => PlanAct::Add {
                to,
                title,
                objective: words.why,
                acceptance: words.accept,
                due: words.due,
                milestone,
                waits_for: more.waits_for().unwrap_or_default(),
                more: more.patch(),
                owner: match (mine, theseus) {
                    (true, _) => Some(HIS.into()),
                    (_, true) => Some(THESEUS.into()),
                    _ => None,
                },
                budget_usd: None,
            },
            TaskCmd::Done { ids } => PlanAct::Done { ids, note: None },
            TaskCmd::Drop { ids, with_parts } => PlanAct::Drop { ids, with_parts },
            TaskCmd::Reopen { ids } => PlanAct::Reopen { ids },
            TaskCmd::Edit {
                id,
                title,
                words,
                more,
            } => PlanAct::Edit {
                id,
                patch: words.patch(title, more),
            },
            TaskCmd::Order { id, before, after } => PlanAct::Order { id, before, after },
            TaskCmd::Give { id, to } => PlanAct::Give {
                ids: id.into_iter().collect(),
                to: to.unwrap_or_default(),
            },
            TaskCmd::Links { .. } | TaskCmd::Answer { .. } => unreachable!("it reads first"),
            TaskCmd::Move { ids, to } => PlanAct::Move { ids, to },
            TaskCmd::Do {
                ids, budget, say, ..
            } => PlanAct::Start {
                ids,
                budget_usd: budget,
                say,
                without: None,
            },
            TaskCmd::Mine { ids } => PlanAct::Mine { ids },
            TaskCmd::Keep { id } => help(id, HelpHow::Keep, None),
            TaskCmd::Remind { id, at } => help(id, HelpHow::Remind, at),
            TaskCmd::Look { id } => help(id, HelpHow::Look, None),
            TaskCmd::Pause { ids } => PlanAct::Pause { ids },
            TaskCmd::Resume { ids } => PlanAct::Resume { ids },
        }
    }
}

/// What Theseus does about the task `id`.
fn help(id: String, how: HelpHow, remind: Option<String>) -> PlanAct {
    PlanAct::Edit {
        id,
        patch: PlanPatch {
            more: MorePatch {
                help: Some(how.word().into()),
                remind,
                ..MorePatch::default()
            },
            ..PlanPatch::default()
        },
    }
}

/// `theseus project assumes`: what is done without asking for each kind of thing you mention; with a kind, changed.
pub async fn assumes(
    conn: &mut Conn,
    json: bool,
    (kind, how, time): (Option<String>, Option<String>, Option<String>),
) -> Result<()> {
    if let Some(kind) = kind {
        let how = how.unwrap_or_else(|| "ask".into());
        let slot = time;
        return act(conn, json, PlanAct::Habit { kind, how, slot }).await;
    }
    let v = conn
        .request(method::PROJECT_HABITS, ChangesParams::default())
        .await?;
    output(json, v, |r: HabitsResult| {
        if r.habits.is_empty() {
            println!("nothing is assumed yet: after the same answer three times for a kind of thing, it is done without asking");
        }
        for h in &r.habits {
            println!("{}", h.line());
        }
        Ok(())
    })
}

pub async fn task(conn: &mut Conn, json: bool, cmd: TaskCmd) -> Result<()> {
    if let TaskCmd::Do { yes: false, .. } = &cmd {
        return start(conn, json, cmd.act()).await;
    }
    if let TaskCmd::Give { to: None, .. } = &cmd {
        return takers(conn, json).await;
    }
    if let TaskCmd::Links { id } = cmd {
        return links(conn, json, id).await;
    }
    if let TaskCmd::Answer { id, choice } = cmd {
        return answer(conn, json, (&id, choice)).await;
    }
    act(conn, json, cmd.act()).await
}

/// `theseus project task give`: the running tasks and panels a task can be given to.
async fn takers(conn: &mut Conn, json: bool) -> Result<()> {
    let v = conn
        .request(method::PROJECT_TAKERS, TakersParams::default())
        .await?;
    output(json, v, |r: TakersResult| {
        for t in &r.takers {
            println!("  {} {}", crate::project::short(&t.to), t.said());
        }
        match r.takers.is_empty() {
            true => println!("no task and no panel is running that a task can be given to"),
            false => println!("give one a task with `theseus project task give ID NAME`"),
        }
        Ok(())
    })
}

/// `theseus project task answer ID N`: the open question about that task, answered as its button would.
async fn answer(conn: &mut Conn, json: bool, (name, choice): (&str, u32)) -> Result<()> {
    let all = ChangesParams {
        all: true,
        session: None,
    };
    let v = conn.request(method::PROJECT_CHANGES, all).await?;
    let r: ChangesResult = serde_json::from_value(v)?;
    let want = name.trim().trim_start_matches('\u{2026}');
    let open = (r.changes.iter().filter(|c| !c.undone))
        .flat_map(|c| c.asks.iter().map(move |a| (c, a)))
        .filter(|(_, a)| !want.is_empty() && a.open() && a.task.ends_with(want));
    let found: Vec<(String, String)> = open.map(|(c, a)| (c.id.clone(), a.task.clone())).collect();
    let [(id, task)] = &found[..] else {
        match found.is_empty() {
            true => anyhow::bail!("you are asked nothing about `{name}` now: `theseus project changed --all` lists what you were asked"),
            false => anyhow::bail!("`{name}` is the end of more than one id: say more of it"),
        }
    };
    let (id, task) = (id.clone(), task.clone());
    let answer = PlanAct::Answer {
        id,
        task,
        choice: Some(choice.saturating_sub(1)),
        how: None,
        when: None,
    };
    act(conn, json, answer).await
}

/// `theseus project next|open|late`: the daemon's own answer, with each task's id before its line.
pub async fn next(conn: &mut Conn, json: bool, ask: NextAsk, of: crate::project::Of) -> Result<()> {
    let p = NextParams {
        ask,
        project: of.project,
        limit: of.all.then_some(200),
    };
    let v = conn.request(method::PROJECT_NEXT, p).await?;
    output(json, v, |r: NextResult| {
        println!("{}", r.head());
        for row in &r.rows {
            println!("  {} {}", crate::project::short(&row.id), row.line());
        }
        if r.more > 0 {
            let how = if of.all { "" } else { " (`--all`)" };
            println!("  and {} more{how}", r.more);
        }
        Ok(())
    })
}

/// `theseus project week`: what its last days came to, from its records.
pub async fn week(conn: &mut Conn, json: bool, id: String, days: Option<u32>) -> Result<()> {
    let v = conn
        .request(method::PROJECT_WEEK, WeekParams { id, days })
        .await?;
    output(json, v, |r: WeekResult| {
        println!("{}", r.text.replace("**", ""));
        Ok(())
    })
}

async fn links(conn: &mut Conn, json: bool, id: String) -> Result<()> {
    let v = conn
        .request(method::PROJECT_LINKS, LinksParams { id })
        .await?;
    output(json, v, |r: LinksResult| {
        for l in &r.links {
            println!("{}", link_line(l));
        }
        if r.links.is_empty() {
            println!("it has no links");
        }
        Ok(())
    })
}

/// `open  Chart the reef  https://…`
fn link_line(l: &LinkState) -> String {
    let state = match (&l.state, &l.why_not) {
        (Some(s), _) => s.clone(),
        (None, Some(why)) => format!("not known: {why}"),
        (None, None) => "-".into(),
    };
    let title = l.title.as_deref().unwrap_or_default();
    [state.as_str(), title, l.url.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ")
}

/// `theseus project take`: Theseus takes the next task of a project by itself, for this much in all; or not any more.
pub async fn take(conn: &mut Conn, json: bool, t: crate::project::Take) -> Result<()> {
    use std::io::IsTerminal as _;
    let (mut id, budget_usd, at_once) = (t.project, t.budget, t.at_once);
    anyhow::ensure!(
        t.off || budget_usd.is_some() || at_once.is_some(),
        "say `--budget 20` (in all, in dollars), or `--off`"
    );
    // So many at once as is said here, and none that was said another time.
    let at_once = at_once.or(budget_usd.map(|_| 1));
    let (mut tasks, mut versions) = (None, std::collections::BTreeMap::new());
    if let Some(b) = budget_usd.filter(|_| !t.yes) {
        anyhow::ensure!(
            !json && std::io::stdin().is_terminal(),
            "it costs money, so it is asked once at a terminal: run it from your own shell, or pass --yes"
        );
        let p = NextParams {
            ask: NextAsk::Open,
            project: Some(id.clone()),
            limit: Some(200),
        };
        let r: NextResult = serde_json::from_value(conn.request(method::PROJECT_NEXT, p).await?)?;
        let nobodys: Vec<_> = r.nobodys().collect();
        for row in &nobodys {
            println!("  {}", row.line());
        }
        if r.more > 0 {
            println!("  and {} more in it, which are not in this yes", r.more);
        }
        let said = ask(&format!(
            "Theseus takes {}, and what you add yourself, one after another, {} at a time, for up to ${b:.2} in all, until you \
             say `--off`. What needs your yes still asks. Go on? [y/N] ",
            match nobodys.len() {
                0 => "no task that is there now".to_string(),
                1 => "this task".to_string(),
                n => format!("these {n} tasks"),
            },
            at_once.unwrap_or(1)
        ))?;
        // What is shown is what he says yes to: one that changes before the answer is refused.
        tasks = Some(nobodys.iter().map(|r| r.id.clone()).collect());
        versions = nobodys.iter().map(|r| (r.id.clone(), r.version)).collect();
        if let Some(of) = &r.project {
            id.clone_from(&of.id);
            versions.insert(of.id.clone(), of.version);
        }
        if !said_yes(&said) {
            println!("left as it is");
            return Ok(());
        }
    }
    let mut p = PlanActParams::of(PlanAct::Take {
        id,
        budget_usd,
        at_once,
        tasks,
    });
    p.versions = versions;
    said_of(conn, json, p).await
}

/// "Have Theseus do it": what the run is told and its budget, then the question, then exactly that budget.
async fn start(conn: &mut Conn, json: bool, mut asked: PlanAct) -> Result<()> {
    use std::io::IsTerminal as _;
    anyhow::ensure!(
        !json && std::io::stdin().is_terminal(),
        "it costs money, so it is asked once at a terminal: run it from your own shell, or pass --yes"
    );
    let mut look = PlanActParams::of(asked.clone());
    look.look = true;
    let v = conn.request(method::PROJECT_ACT, look).await?;
    let r: PlanActResult = serde_json::from_value(v)?;
    let PlanAct::Start {
        ids,
        budget_usd,
        without,
        ..
    } = &mut asked
    else {
        unreachable!("asked for a start alone")
    };
    // Exactly what is shown now is what starts: one that changes before the answer is refused.
    *ids = r.changed.iter().map(|t| t.id.clone()).collect();
    let versions = r
        .changed
        .iter()
        .map(|t| (t.id.clone(), t.version))
        .collect();
    let l = conn
        .request(method::TASK_LIST, TaskListParams::default())
        .await?;
    let l: TaskListResult = serde_json::from_value(l)?;
    *budget_usd = budget_usd.or(l.start_usd);
    let stands = (r.changed.first()).and_then(|t| l.stages.get(&t.id));
    // One answer is for one task.
    let one = stands.filter(|_| ids.len() == 1);
    *without = one.and_then(|s| s.without.clone());
    let line = stands.map_or(String::new(), |s| format!("{}\n", s.line));
    let budget = budget_usd.map_or("what a run gets here".into(), |b| format!("${b:.2}"));
    let more = match ids.len() {
        1 => String::new(),
        n => format!(" (the first of {n}; each has that budget)"),
    };
    let told = r.brief.unwrap_or_default();
    let said = ask(&format!(
        "{line}Theseus is told{more}:\n\n{told}\n\nWith a budget of {budget}. Have it do that? [y/N] "
    ))?;
    if !said_yes(&said) {
        println!("left as it is");
        return Ok(());
    }
    let mut p = PlanActParams::of(asked);
    p.versions = versions;
    said_of(conn, json, p).await
}

pub async fn edit(
    conn: &mut Conn,
    json: bool,
    (id, title, words): (String, Option<String>, Words),
) -> Result<()> {
    let patch = words.patch(title, More::default());
    act(conn, json, PlanAct::Edit { id, patch }).await
}

pub async fn undo(conn: &mut Conn, json: bool, id: String) -> Result<()> {
    act(conn, json, PlanAct::Undo { id }).await
}

/// One act, and what came of it.
async fn act(conn: &mut Conn, json: bool, act: PlanAct) -> Result<()> {
    said_of(conn, json, PlanActParams::of(act)).await
}

async fn said_of(conn: &mut Conn, json: bool, p: PlanActParams) -> Result<()> {
    let v = conn.request(method::PROJECT_ACT, p).await?;
    output(json, v, |r: PlanActResult| {
        for l in act_lines(&r) {
            println!("{l}");
        }
        Ok(())
    })
}

/// What it came to, the id of what it made (nothing else tells it), and the way back.
fn act_lines(r: &PlanActResult) -> Vec<String> {
    let mut out = vec![r.said.clone()];
    if let [t] = r.changed.as_slice() {
        if t.version == 1 {
            out.push(format!("  its id: {}", t.short()));
        }
    }
    if let Some(u) = &r.undo {
        out.push(format!("  undo: theseus project undo {u}"));
    }
    out
}

/// `theseus project inbox`: the open tasks that are in no project, each with where it came from and how old it is, then
/// how many have ended.
pub async fn inbox(conn: &mut Conn, json: bool) -> Result<()> {
    let v = conn
        .request(method::TASK_LIST, TaskListParams::default())
        .await?;
    output(json, v, |l: TaskListResult| {
        let plans = Plans::from(l);
        for l in inbox_lines(&plans, theseus_protocol::now_unix_ms()) {
            println!("{l}");
        }
        Ok(())
    })
}

fn inbox_lines(plans: &Plans, now_ms: u64) -> Vec<String> {
    let open = plans.inbox();
    let mut out = vec![match open.len() {
        0 => "Inbox: nothing is waiting here.".to_string(),
        n => format!("Inbox ({n}): tasks that are in no project yet."),
    }];
    let line = |t: &TaskRecord| {
        // How it stands says its date where that is what it waits for.
        let stands = plans
            .stages
            .get(&t.id)
            .map_or(String::new(), |s| format!(" · {}", s.said()));
        let due = (t.due_at_ms.filter(|_| stands.is_empty()))
            .map_or(String::new(), |d| format!(" · due {}", fmt_date(d)));
        let days = now_ms.saturating_sub(t.created_at_ms) / 86_400_000;
        let old = match days {
            0 => "new today".to_string(),
            1 => "1 day old".to_string(),
            n => format!("{n} days old"),
        };
        format!("{} {}{stands} · {old}{due}", t.short(), t.title)
    };
    // A part stands under its whole.
    let here = |id: &str| open.iter().any(|t| t.id == id);
    let mut stack: Vec<(&TaskRecord, usize)> = (open.iter().rev())
        .filter(|t| !t.parent.as_deref().is_some_and(here))
        .map(|t| (*t, 1))
        .collect();
    while let Some((t, depth)) = stack.pop() {
        out.push(format!("{}{}", "  ".repeat(depth), line(t)));
        let parts = open.iter().filter(|c| c.parent.as_deref() == Some(&t.id));
        stack.extend(parts.map(|c| (*c, depth + 1)));
    }
    if !open.is_empty() {
        out.push(
            "`theseus project task do|mine|done|pause|wont-do|edit ID`, or `move ID --to PROJECT`."
                .to_string(),
        );
    }
    out
}

/// What was changed by another hand than his since he looked, for the foot of the list of projects.
pub async fn news(conn: &mut Conn) -> Result<Vec<String>> {
    let v = conn
        .request(method::PROJECT_CHANGES, ChangesParams::default())
        .await?;
    let r: ChangesResult = serde_json::from_value(v)?;
    Ok(change_lines(&r.changes))
}

/// `theseus project changed`: those, which he has seen then; with `--all`, also what he has seen, or was told as it was
/// done.
pub async fn changed(conn: &mut Conn, json: bool, all: bool) -> Result<()> {
    let p = ChangesParams { all, session: None };
    let v = conn.request(method::PROJECT_CHANGES, p).await?;
    let mut news: Vec<PlanChange> = vec![];
    output(json, v, |r: ChangesResult| {
        if r.changes.is_empty() {
            println!("nothing has changed since you looked");
        }
        for l in change_lines(&r.changes) {
            println!("{l}");
        }
        news = r.changes.into_iter().filter(PlanChange::news).collect();
        Ok(())
    })?;
    if json || news.is_empty() {
        return Ok(());
    }
    // As they were printed: one that has more to it by now is told again.
    let changes = news.into_iter().map(|c| (c.id, c.acts)).collect();
    conn.request(
        method::PROJECT_ACT,
        PlanActParams::of(PlanAct::Seen { changes }),
    )
    .await?;
    Ok(())
}

fn change_lines(changes: &[PlanChange]) -> Vec<String> {
    let mut out = Vec::new();
    for c in changes {
        let at: Vec<String> = c.places.iter().take(3).map(PlanPlace::said).collect();
        let at = match at.is_empty() {
            true => String::new(),
            false => format!(" ({})", at.join("; ")),
        };
        out.push(format!(
            "{} · {}: {}{at}",
            fmt_date(c.at_ms),
            c.by,
            c.said()
        ));
        out.push(match c.undone {
            true => "  undone".to_string(),
            false => format!("  undo: theseus project undo {}", c.undo()),
        });
        // The one question about each new task, with the commands that answer it.
        for a in c.asks.iter().filter(|a| a.open() && !c.undone) {
            let id = crate::project::short(&a.task);
            out.push(format!("  \u{201c}{}\u{201d}: {}", a.title, a.question()));
            for (n, c) in a.choices.iter().enumerate() {
                out.push(format!(
                    "    {}: theseus project task answer {id} {}",
                    c.label,
                    n + 1
                ));
            }
        }
    }
    out
}

/// `theseus project close`: what ends, by name; where its open tasks go, asked where it was not said; then exactly that.
/// With no terminal and no `--yes` it asks nothing and does nothing.
pub async fn close(
    conn: &mut Conn,
    json: bool,
    (project, dropped, open, reason): (String, bool, Option<OpenGoes>, Option<String>),
    yes: bool,
) -> Result<()> {
    let how = match dropped {
        true => ProjectEnd::Dropped,
        false => ProjectEnd::Done,
    };
    let of = |open, seen| PlanAct::Close {
        id: project.clone(),
        how,
        open,
        reason: reason.clone(),
        seen,
    };
    if yes {
        return act(conn, json, of(open, None)).await;
    }
    use std::io::IsTerminal as _;
    if let Some(why) = asks_nothing(json, std::io::stdin().is_terminal()) {
        anyhow::bail!(why);
    }
    let mut look = PlanActParams::of(of(None, None));
    look.look = true;
    let v = conn.request(method::PROJECT_ACT, look).await?;
    let r: PlanActResult = serde_json::from_value(v)?;
    let Some(e) = r.ends else {
        anyhow::bail!("there is nothing to close");
    };
    let Some(open) = asked(&e, how, open, &mut ask)? else {
        println!("left as it is");
        return Ok(());
    };
    act(conn, json, of(open, Some(e.seen))).await
}

/// The questions of a close, in order; none: he left it.
fn asked(
    e: &PlanEnds,
    how: ProjectEnd,
    mut open: Option<OpenGoes>,
    ask: &mut dyn FnMut(&str) -> Result<String>,
) -> Result<Option<Option<OpenGoes>>> {
    if !e.tasks.is_empty() && open.is_none() && how == ProjectEnd::Done {
        let named = ends_lines(e, how, None).remove(0);
        open = match ask(&format!(
            "{named}\n[i] To the Inbox, or [w] they {}? ",
            DROP.past
        ))?
        .as_str()
        {
            "i" | "inbox" => Some(OpenGoes::Inbox),
            "w" | "wont-do" | "won't do" | "d" | "drop" | "dropped" => Some(OpenGoes::Drop),
            _ => return Ok(None),
        };
    }
    let word = match how {
        ProjectEnd::Done => "done",
        ProjectEnd::Dropped => DROP.state,
    };
    let mut card = format!("Close “{}” as {word}:\n", e.title);
    for l in ends_lines(e, how, open) {
        card.push_str(&format!("  {l}\n"));
    }
    match said_yes(&ask(&format!("{card}Close it? [y/N] "))?) {
        true => Ok(Some(open)),
        false => Ok(None),
    }
}

/// A question at the terminal, and the answer in small letters.
fn ask(question: &str) -> Result<String> {
    use std::io::Write as _;
    eprint!("{question}");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_ascii_lowercase())
}

/// Why `close` cannot ask, when it cannot: machine output, or no terminal to answer at. With neither `--yes`
/// nor a question, it does nothing.
pub(crate) fn asks_nothing(json: bool, terminal: bool) -> Option<&'static str> {
    (json || !terminal).then_some(
        "closing a project asks once at a terminal: run it from your own shell, or pass --yes",
    )
}

/// Whether the line answers the question with a yes.
pub(crate) fn said_yes(line: &str) -> bool {
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::plan::{PlanLine, PlanName, INBOX};

    /// KEY (review 3): an address is taken whole, whatever stands in it.
    #[test]
    fn a_link_is_an_address_with_a_name_before_it() {
        let of = |s: &str| {
            let l = link_of(s);
            (l.title, l.url)
        };
        let nested = "https://harbour.example/guide?source=https://harbour.example/7";
        assert_eq!(of(nested), (None, nested.to_string()));
        let named = of(&format!("The guide={nested}"));
        assert_eq!(named, (Some("The guide".to_string()), nested.to_string()));
    }

    fn parsed(args: &[&str]) -> crate::project::ProjectCmd {
        use clap::Parser as _;
        let all = ["theseus", "project"]
            .into_iter()
            .chain(args.iter().copied());
        match crate::Cli::try_parse_from(all).unwrap().cmd {
            crate::Cmd::Project { cmd: Some(c) } => c,
            other => panic!("not a project command: {other:?}"),
        }
    }

    fn act_of(args: &[&str]) -> serde_json::Value {
        match parsed(args) {
            crate::project::ProjectCmd::Task { cmd } => serde_json::to_value(cmd.act()).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    /// The words a person types, and the one act each is. A new task needs a title and nothing else.
    #[test]
    fn each_command_is_one_act() {
        use serde_json::json;
        assert_eq!(
            act_of(&["task", "add", "Buy salt"]),
            json!({"do": "add", "to": "inbox", "title": "Buy salt"})
        );
        assert_eq!(
            act_of(&[
                "task",
                "add",
                "Lit",
                "--to",
                "Harbour",
                "--milestone",
                "--due",
                "fri"
            ]),
            json!({"do": "add", "to": "Harbour", "title": "Lit", "milestone": true, "due": "fri"})
        );
        assert_eq!(
            act_of(&["task", "done", "a1", "b2"]),
            json!({"do": "done", "ids": ["a1", "b2"]})
        );
        assert_eq!(
            act_of(&["task", "drop", "a1", "--with-parts"]),
            json!({"do": "drop", "ids": ["a1"], "with_parts": true})
        );
        assert_eq!(
            act_of(&["task", "move", "a1", "--to", "inbox"]),
            json!({"do": "move", "ids": ["a1"], "to": "inbox"})
        );
        assert_eq!(
            act_of(&["task", "add", "Buy salt", "--mine"])["owner"],
            json!("owner")
        );
        assert_eq!(
            act_of(&[
                "task",
                "do",
                "a1",
                "--budget",
                "2.5",
                "--say",
                "at Mole End"
            ]),
            json!({"do": "start", "ids": ["a1"], "budget_usd": 2.5, "say": "at Mole End"})
        );
        assert_eq!(
            act_of(&["task", "give", "a1", "Reef survey"]),
            json!({"do": "give", "ids": ["a1"], "to": "Reef survey"})
        );
        for word in ["mine", "pause", "resume"] {
            assert_eq!(
                act_of(&["task", word, "a1"]),
                json!({"do": word, "ids": ["a1"]})
            );
        }
        assert_eq!(
            act_of(&["task", "edit", "a1", "--due", "none"]),
            json!({"do": "edit", "id": "a1", "patch": {"due": "none"}})
        );
        for bad in [
            &["task", "add"][..],
            &["task", "done"],
            &["task", "move", "a1"],
            &["task", "add", "Salt", "--mine", "--theseus"],
        ] {
            use clap::Parser as _;
            let all = ["theseus", "project"]
                .into_iter()
                .chain(bad.iter().copied());
            assert!(crate::Cli::try_parse_from(all).is_err(), "{bad:?}");
        }
    }

    /// What came of an act, then the way back.
    #[test]
    fn an_act_prints_its_sentence_and_its_undo() {
        let made = TaskRecord {
            id: "tsk_00a1b2c3".into(),
            version: 1,
            ..Default::default()
        };
        let r = PlanActResult {
            said: "“Buy salt” is added to the Inbox.".into(),
            changed: vec![made],
            undo: Some("und_1".into()),
            ..Default::default()
        };
        assert_eq!(
            act_lines(&r),
            [
                "“Buy salt” is added to the Inbox.",
                "  its id: a1b2c3",
                "  undo: theseus project undo und_1",
            ]
        );
        let c = PlanChange {
            id: "und_2".into(),
            by: "Theseus".into(),
            acts: 3,
            lines: vec![PlanLine {
                what: "done".into(),
                titles: vec!["Buy salt".into()],
                ids: vec!["tsk_1".into()],
            }],
            ..Default::default()
        };
        let l = change_lines(std::slice::from_ref(&c));
        assert!(l[0].ends_with(" · Theseus: “Buy salt” is done."), "{l:?}");
        assert_eq!(l[1], "  undo: theseus project undo und_2:3");
        let gone = PlanChange { undone: true, ..c };
        assert_eq!(change_lines(&[gone])[1], "  undone");
    }

    /// The Inbox: what is in no project, a part under its whole, how old each is; a project's task is not in it.
    #[test]
    fn the_inbox_lists_what_is_in_no_project() {
        let day = 86_400_000;
        let task = |id: &str, parent: Option<&str>, age: u64| TaskRecord {
            id: format!("tsk_{id}"),
            title: id.into(),
            parent: parent.map(Into::into),
            state: theseus_protocol::tasks::TaskState::Accepted,
            created_at_ms: 100 * day - age * day,
            ..Default::default()
        };
        let mut project = task("000harbour", None, 9);
        project.kind = theseus_protocol::tasks::TaskKind::Project;
        let plans = Plans {
            records: vec![
                project,
                task("00chart", Some("tsk_000harbour"), 9),
                task("00bell0", Some(INBOX), 3),
                task("00part0", Some("tsk_00bell0"), 2),
                task("00salt0", None, 0),
            ],
            ..Default::default()
        };
        assert_eq!(
            inbox_lines(&plans, 0).len(),
            1,
            "what has no shelf is told by its run"
        );
        let mut plans = plans;
        plans.shelves = (plans.records.iter())
            .map(|t| (t.id.clone(), theseus_protocol::work::shelf::Shelf::Open))
            .collect();
        let l = inbox_lines(&plans, 100 * day);
        assert_eq!(l[0], "Inbox (3): tasks that are in no project yet.");
        assert_eq!(l[1], "  0salt0 00salt0 · new today");
        assert_eq!(l[2], "  0bell0 00bell0 · 3 days old");
        assert_eq!(l[3], "    0part0 00part0 · 2 days old");
        assert_eq!(
            inbox_lines(&Plans::default(), 0),
            ["Inbox: nothing is waiting here."]
        );
    }

    /// A close asks where open tasks go before it asks for the yes, and does nothing on any other answer.
    #[test]
    fn a_close_asks_where_open_tasks_go_and_then_once() {
        let e = PlanEnds {
            title: "Harbour".into(),
            tasks: vec![PlanName {
                id: "tsk_1".into(),
                title: "Chart".into(),
            }],
            ..Default::default()
        };
        let run = |how, open, answers: &[&str]| {
            let mut said = Vec::new();
            let mut left = answers.iter();
            let mut ask = |q: &str| {
                said.push(q.to_string());
                Ok(left.next().map_or(String::new(), |a| (*a).to_string()))
            };
            let got = asked(&e, how, open, &mut ask).unwrap();
            (got, said)
        };
        let (got, said) = run(ProjectEnd::Done, None, &["i", "y"]);
        assert_eq!(got, Some(Some(OpenGoes::Inbox)));
        assert!(said[0].contains("“Chart”") && said[1].contains("go to the Inbox: “Chart”"));
        assert_eq!(run(ProjectEnd::Done, None, &["", "y"]).0, None);
        assert_eq!(run(ProjectEnd::Done, Some(OpenGoes::Drop), &["n"]).0, None);
        let (got, said) = run(ProjectEnd::Dropped, None, &["yes"]);
        assert_eq!((got, said.len()), (Some(None), 1));
    }
}

//! What the owner plans, from his direct messages (issue 157, step 2): `/project inbox`, `today` (his calendar beside his
//! tasks), `task add|done|drop|reopen|edit|
//! move`, `new`, `edit` and `close`, and the message that tells him what Theseus changed. Each is one
//! `project.act` as the presser, which the core judges, and what came of it is the core's own sentence, with Undo where
//! an act can be taken back.
//!
//! Everything here names his plans, so it is answered to him alone, in his direct messages alone: anywhere else the
//! commands say so and ask nothing, their options complete to nothing, and the message is never posted.

use serde_json::{json, Value};
use theseus_protocol::help::{self, HabitsResult, HelpHow, PlanAsk, Slot};
use theseus_protocol::plan::{
    ends_lines, tasks_of, ChangesResult, MorePatch, OpenGoes, PlanAct, PlanActParams,
    PlanActResult, PlanChange, PlanEnds, PlanPatch, PlanPlace, Plans, DROP, INBOX_NAME,
};
use theseus_protocol::plan_more::{TakersParams, TakersResult};
use theseus_protocol::projects::ProjectEnd;
use theseus_protocol::stage::{TaskStage, HIS, THESEUS};
use theseus_protocol::tasks::{TaskKind, TaskRecord};
use theseus_protocol::today::{TodayParams, TodayResult};
use theseus_protocol::{method, DiscordOrigin, TaskListParams, TaskListResult};
use twilight_model::application::command::CommandOption;
use twilight_model::application::interaction::application_command::{
    CommandDataOption, CommandOptionValue,
};
use twilight_model::application::interaction::{Interaction, InteractionData};
use twilight_model::channel::message::component::{
    ActionRow, Button, ButtonStyle, Component, SelectMenu, SelectMenuOption, SelectMenuType,
};
use twilight_model::channel::message::{AllowedMentions, MessageFlags};
use twilight_model::http::interaction::{
    InteractionResponse, InteractionResponseData, InteractionResponseType,
};
use twilight_util::builder::command::{StringBuilder, SubCommandBuilder, SubCommandGroupBuilder};

use super::persona_soul::field_of;
use super::project_file::refused;
use super::{origin_of, Shared};
use crate::render::clip;
use crate::rpc_client::CallError;

/// Every custom id here: `plan:<what>:<…>`.
pub(super) const PREFIX: &str = "plan:";
const ONLY_HERE: &str =
    "What you plan is shown and changed in your direct messages with me, and nowhere else.";
/// The most a menu holds, and the most lines the Inbox shows.
const MENU: usize = 25;
pub(super) const SHOWN: usize = 20;
/// The components of a form, as Discord numbers them.
const TEXT_INPUT: u64 = 4;
const LABEL: u64 = 18;
const TEXT_SHOWN: u64 = 10;

pub(super) const PROJECT: &str = "The project: pick one, or its id or title";
pub(super) const TASK: &str = "The task: pick one, or its id";
const DATE: &str = "When: 2026-11-03, fri, in 3d";

/// An option that is picked as he types, and has to be there.
pub(super) fn pick(name: &str, what: &str) -> StringBuilder {
    text(name, what).required(true).autocomplete(true)
}

pub(super) fn text(name: &str, what: &str) -> StringBuilder {
    StringBuilder::new(name, what)
}

/// `/project inbox`, `new`, `edit`, `close`, the group `task`, and what `plan_next.rs` has.
pub(super) fn options() -> Vec<CommandOption> {
    let (project, date) = (|| pick("project", PROJECT), || text("date", DATE));
    vec![
        SubCommandBuilder::new(
            "inbox",
            "Your tasks that are in no project, and what changed since you looked",
        )
        .build(),
        SubCommandBuilder::new(
            "today",
            "What is on: your calendar beside your tasks, and what Theseus does about each",
        )
        .option(
            text("days", "Today alone, or the days after it too").choices([
                ("today", "1"),
                ("three days", "3"),
                ("a week", "7"),
            ]),
        )
        .build(),
        SubCommandBuilder::new("new", "Make a project; it costs nothing and starts nothing")
            .option(text("title", "Its name").required(true))
            .option(text("goal", "What it is for"))
            .option(date())
            .build(),
        SubCommandBuilder::new("edit", "Change a project's title, goal or date")
            .option(project())
            .build(),
        SubCommandBuilder::new("close", "End a project; it shows first what ends with it")
            .option(project())
            .build(),
        SubCommandBuilder::new(
            "assumes",
            "What Theseus does without asking for each kind of thing you mention; change one",
        )
        .option(text("kind", "The kind, as the list names it"))
        .option(
            text("does", "What is done with the next one of the kind").choices([
                ("ask me", "ask"),
                (HelpHow::Keep.act(), "keep"),
                (HelpHow::Remind.act(), "remind"),
                (HelpHow::Look.act(), "look"),
            ]),
        )
        .option(
            text("time", "For a reminder: which time")
                .choices(Slot::ALL.map(|s| (s.said(), s.word()))),
        )
        .build(),
        task_commands(),
    ]
    .into_iter()
    .chain(super::plan_next::options())
    .collect()
}

/// `/project task …`.
fn task_commands() -> CommandOption {
    let (task, date) = (|| pick("task", TASK), || text("date", DATE));
    SubCommandGroupBuilder::new(
        "task",
        "Your tasks: add, do, mine, give, done, pause, resume, reopen, edit, set, order, move, links",
    )
    .subcommands(
        super::plan_next::task_options().into_iter().chain([
            SubCommandBuilder::new(
                "add",
                "Write a task down, in the Inbox unless you say where",
            )
            .option(text("title", "The task, in a line").required(true))
            .option(
                text(
                    "to",
                    "A project, a milestone or a task (default: the Inbox)",
                )
                .autocomplete(true),
            )
            .option(date())
            .option(text("why", "What it is for"))
            .option(
                text("whose", "Whose it is to do; left out, you are asked, unless its project has Theseus take its tasks")
                    .choices([("mine", HIS), ("Theseus's", THESEUS)]),
            )
            .option(text("priority", "How soon").choices([
                ("first", "first"),
                ("normal", "normal"),
                ("later", "later"),
            ])),
            SubCommandBuilder::new("do", "Have Theseus do a task; it shows the budget first")
                .option(task())
                .option(text("budget", "Its budget in dollars, for all its tries")),
            SubCommandBuilder::new("mine", "You do a task yourself").option(task()),
            SubCommandBuilder::new(
                "give",
                "Give a task to a running task or a panel, which does it beside its own work",
            )
            .option(task())
            .option(pick("run", "The running task or panel: pick one, or its id")),
            SubCommandBuilder::new("keep", "Just keep a task: nothing is said of it")
                .option(task()),
            SubCommandBuilder::new("remind", "Be reminded of a task")
                .option(task())
                .option(text(
                    "when",
                    "When: sat 9:00, tomorrow 18:00, in 3h; empty: at its date",
                )),
            SubCommandBuilder::new(
                "look",
                "Have Theseus look into a task: it only reads, and writes down what it found",
            )
            .option(task()),
            SubCommandBuilder::new("pause", "Hold a task, with whatever works on it")
                .option(task()),
            SubCommandBuilder::new("resume", "Let a paused task go on").option(task()),
            SubCommandBuilder::new("done", "A task is done").option(task()),
            SubCommandBuilder::new("wont-do", format!("A task {}", DROP.past))
                .option(task())
                .option(text("parts", "What is open under it").choices([("goes with it", "yes")])),
            SubCommandBuilder::new("reopen", "Open a task again")
                .option(pick("ended", "The task that ended: pick one, or its id")),
            SubCommandBuilder::new(
                "edit",
                "Change a task's title, goal, what done means, or date",
            )
            .option(task()),
            SubCommandBuilder::new("move", "Move a task, with what is under it")
                .option(task())
                .option(pick("to", "The Inbox, a project, a milestone or a task")),
        ]),
    )
    .build()
}

pub(super) fn button(id: String, label: &str, style: ButtonStyle) -> Component {
    Component::Button(Button {
        id: None,
        custom_id: Some(id),
        disabled: false,
        emoji: None,
        label: Some(label.to_string()),
        style,
        url: None,
        sku_id: None,
    })
}

pub(super) fn row(components: Vec<Component>) -> Vec<Component> {
    vec![Component::ActionRow(ActionRow {
        id: None,
        components,
    })]
}

/// The one button under what was changed.
pub(crate) fn undo_button(id: &str) -> Vec<Component> {
    row(vec![button(
        format!("{PREFIX}undo:{id}"),
        "Undo",
        ButtonStyle::Secondary,
    )])
}

/// What is under the message that tells him: the answers to what he is asked about the new tasks of it, and Undo. One thing
/// has its answers as buttons beside Undo; several have a menu each. One that is answered has nothing any more.
pub(crate) fn told_buttons(undo: &str, asks: &[PlanAsk]) -> Vec<Component> {
    let back = || {
        button(
            format!("{PREFIX}undo:{undo}"),
            "Undo",
            ButtonStyle::Secondary,
        )
    };
    // With `:3` after it the undo names how much of the change he saw; an answer names the change.
    let change = undo.split(':').next().unwrap_or(undo);
    let open: Vec<&PlanAsk> = asks.iter().filter(|a| a.open()).take(help::ASKED).collect();
    if let ([a], 1) = (&open[..], asks.len()) {
        let mut all: Vec<Component> = (a.choices.iter().enumerate().take(4))
            .map(|(n, c)| {
                let id = format!("{PREFIX}answer:{n}:{}:{change}", a.task);
                let style = if n == 0 {
                    ButtonStyle::Primary
                } else {
                    ButtonStyle::Secondary
                };
                button(id, &clip(&c.label, 80), style)
            })
            .collect();
        all.push(back());
        return row(all);
    }
    let menu = |a: &&PlanAsk| {
        let options = (a.choices.iter().enumerate()).map(|(n, c)| SelectMenuOption {
            default: false,
            description: None,
            emoji: None,
            label: clip(&c.label, 100),
            value: n.to_string(),
        });
        Component::ActionRow(ActionRow {
            id: None,
            components: vec![Component::SelectMenu(SelectMenu {
                id: None,
                channel_types: None,
                custom_id: format!("{PREFIX}pick:{}:{change}", a.task),
                default_values: None,
                disabled: false,
                kind: SelectMenuType::Text,
                max_values: Some(1),
                min_values: Some(1),
                options: Some(options.collect()),
                placeholder: Some(format!("{}: {}", clip(&a.title, 100), a.question())),
                required: None,
            })],
        })
    };
    let mut out: Vec<Component> = open.iter().map(menu).collect();
    out.extend(row(vec![back()]));
    out
}

/// The core's `plan_told`: what a turn of Theseus's changed, one message for the turn however often it is told more, so
/// its key is the undo's.
pub(crate) fn told(body: &Value) -> (String, String, crate::render::Buttons) {
    let undo = body["undo"].as_str().unwrap_or("").to_string();
    (
        format!("✏️ {}", body["text"].as_str().unwrap_or("")),
        format!("plan:{undo}"),
        // Nothing is left to take back: no button.
        match body["back"].as_str() {
            Some(id) => {
                let asks = serde_json::from_value(body["asks"].clone()).unwrap_or_default();
                crate::render::Buttons::Plan(id.into(), asks)
            }
            None => crate::render::Buttons::Clear,
        },
    )
}

/// A press: the act its button stands for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Press {
    Act(Box<PlanAct>),
    /// "Have Theseus do it", of the task as it was shown, with the budget its button says.
    Start {
        id: String,
        version: u64,
        cents: u32,
        /// What it goes on without, where its card asked that.
        without: Option<String>,
    },
    /// "Theseus takes the next one by itself", for the project as its card showed it: the mark of the tasks it named.
    Take {
        id: String,
        cents: u32,
        at_once: u32,
        seen: String,
    },
    /// Nothing: what was asked is put away.
    Leave,
    /// The menu of `/project inbox`: what was chosen is dropped.
    Menu,
    /// An answer to what he was asked about a new task: the button's, or, with none, the menu's.
    Answer {
        change: String,
        task: String,
        choice: Option<u32>,
    },
}

pub(crate) fn parse(custom_id: &str) -> Option<Press> {
    let (what, rest) = custom_id.strip_prefix(PREFIX)?.split_once(':')?;
    Some(Press::Act(Box::new(match what {
        "undo" => PlanAct::Undo { id: rest.into() },
        "drop" => return Some(Press::Menu),
        "leave" => return Some(Press::Leave),
        "answer" => {
            let mut p = rest.splitn(3, ':');
            return Some(Press::Answer {
                choice: Some(p.next()?.parse().ok()?),
                task: p.next()?.into(),
                change: p.next()?.into(),
            });
        }
        "pick" => {
            let (task, change) = rest.split_once(':')?;
            return Some(Press::Answer {
                choice: None,
                task: task.into(),
                change: change.into(),
            });
        }
        "start" => {
            let mut p = rest.splitn(4, ':');
            return Some(Press::Start {
                cents: p.next()?.parse().ok()?,
                version: p.next()?.parse().ok()?,
                id: p.next()?.into(),
                without: p.next().map(Into::into),
            });
        }
        "take" => {
            let mut p = rest.splitn(4, ':');
            return Some(Press::Take {
                cents: p.next()?.parse().ok()?,
                at_once: p.next()?.parse().ok()?,
                seen: p.next()?.into(),
                id: p.next()?.into(),
            });
        }
        "close" => {
            let mut p = rest.splitn(4, ':');
            let (how, open, seen, id) = (p.next()?, p.next()?, p.next()?, p.next()?);
            PlanAct::Close {
                id: id.into(),
                how: match how {
                    "done" => ProjectEnd::Done,
                    _ => ProjectEnd::Dropped,
                },
                open: match open {
                    "inbox" => Some(OpenGoes::Inbox),
                    "drop" => Some(OpenGoes::Drop),
                    _ => None,
                },
                reason: None,
                seen: Some(seen.into()),
            }
        }
        _ => return None,
    })))
}

/// `/project task do`: what the run is told, what it may cost, and the button that says both.
fn start_card(
    t: &TaskRecord,
    stands: Option<&TaskStage>,
    brief: &str,
    usd: f64,
) -> (String, Vec<Component>) {
    let cents = (usd * 100.0).round().max(1.0) as u32;
    let budget = format!("${}.{:02}", cents / 100, cents % 100);
    let told = clip(brief, 1500).replace('`', "\'");
    let text = format!(
        "**{}**\n{}Theseus does it with a budget of {budget}, for all its tries; what spends, sends, publishes or deletes asks you \
         first, as always. It is told:\n```\n{told}\n```",
        clip(&t.title, 200),
        stands.map_or(String::new(), |s| format!("{}\n", s.line)),
    );
    let without = stands.and_then(|s| s.without.as_ref());
    let without = without.map_or(String::new(), |w| format!(":{w}"));
    let start = format!("{PREFIX}start:{cents}:{}:{}{without}", t.version, t.id);
    let buttons = row(vec![
        button(start, &format!("Start, {budget}"), ButtonStyle::Primary),
        button(
            format!("{PREFIX}leave:it"),
            "Leave it",
            ButtonStyle::Secondary,
        ),
    ]);
    (text, buttons)
}

/// The act of a command that needs nothing read first.
fn act_of(sub: &str, get: &dyn Fn(&str) -> Option<String>) -> PlanAct {
    let ids = |k: &str| get(k).into_iter().collect::<Vec<String>>();
    match sub {
        "task order" => PlanAct::Order {
            id: get("task").unwrap_or_default(),
            before: get("before"),
            after: get("after"),
        },
        "new" => PlanAct::New {
            title: get("title").unwrap_or_default(),
            objective: get("goal"),
            acceptance: vec![],
            due: get("date"),
            milestones: vec![],
        },
        "task add" => PlanAct::Add {
            to: get("to").unwrap_or_else(|| INBOX_NAME.into()),
            title: get("title").unwrap_or_default(),
            objective: get("why"),
            acceptance: vec![],
            due: get("date"),
            milestone: false,
            waits_for: vec![],
            owner: get("whose"),
            budget_usd: None,
            more: MorePatch {
                priority: get("priority"),
                ..MorePatch::default()
            },
        },
        "task mine" => PlanAct::Mine { ids: ids("task") },
        "task give" => PlanAct::Give {
            ids: ids("task"),
            to: get("run").unwrap_or_default(),
        },
        "task keep" | "task remind" | "task look" => PlanAct::Edit {
            id: get("task").unwrap_or_default(),
            patch: PlanPatch {
                more: MorePatch {
                    help: Some(sub.trim_start_matches("task ").to_string()),
                    remind: get("when"),
                    ..MorePatch::default()
                },
                ..PlanPatch::default()
            },
        },
        "task pause" => PlanAct::Pause { ids: ids("task") },
        "task resume" => PlanAct::Resume { ids: ids("task") },
        "task done" => PlanAct::Done {
            ids: ids("task"),
            note: None,
        },
        "task wont-do" => PlanAct::Drop {
            ids: ids("task"),
            with_parts: get("parts").is_some(),
        },
        "task reopen" => PlanAct::Reopen { ids: ids("ended") },
        _ => PlanAct::Move {
            ids: ids("task"),
            to: get("to").unwrap_or_default(),
        },
    }
}

/// The buttons a close is answered with: where its open tasks go is in the button, so the list and the press are one.
fn close_buttons(id: &str, e: &PlanEnds) -> Vec<Component> {
    let b = |how: &str, open: &str, label: &str, style| {
        let id = format!("{PREFIX}close:{how}:{open}:{}:{id}", e.seen);
        button(id, label, style)
    };
    match e.tasks.is_empty() {
        true => row(vec![
            b("done", "-", "Close as done", ButtonStyle::Primary),
            b(
                "dropped",
                "-",
                &format!("Close as {}", DROP.state),
                ButtonStyle::Secondary,
            ),
        ]),
        false => row(vec![
            b(
                "done",
                "inbox",
                "Done, tasks to the Inbox",
                ButtonStyle::Primary,
            ),
            b(
                "done",
                "drop",
                &format!("Done, tasks {}", DROP.past),
                ButtonStyle::Secondary,
            ),
            b(
                "dropped",
                "inbox",
                &format!("{}, tasks to the Inbox", DROP.name),
                ButtonStyle::Secondary,
            ),
            b(
                "dropped",
                "drop",
                &format!("{}, all of it", DROP.name),
                ButtonStyle::Secondary,
            ),
        ]),
    }
}

/// `/project inbox` as a message: what changed since he looked, then what is open and in no project, the newest first.
fn inbox(plans: &Plans, news: &[PlanChange]) -> (String, Vec<Component>) {
    let open = plans.inbox();
    // A part says what it is part of.
    let under = |t: &TaskRecord| Some(plans.place(t)).filter(|p| p != "Inbox");
    let mut out = match open.len() {
        0 => "**Inbox** · nothing is waiting here".to_string(),
        n => format!("**Inbox** · {n} · tasks that are in no project yet"),
    };
    for t in open.iter().take(SHOWN) {
        // How it stands, whole; its date where that says nothing of it.
        let stands = plans.stages.get(&t.id);
        let due = match (stands, t.due_at_ms) {
            (Some(s), _) => format!(" · {}", clip(&s.said(), 160)),
            (None, Some(d)) => format!(" · due <t:{}:d>", d / 1000),
            (None, None) => String::new(),
        };
        out.push_str(&format!(
            "\n• {}{} (`{}`) · <t:{}:R>{due}",
            clip(&t.title, 80),
            under(t).map_or(String::new(), |p| format!(" · {}", clip(&p, 80))),
            t.short(),
            t.created_at_ms / 1000
        ));
    }
    if open.len() > SHOWN {
        out.push_str(&format!(
            "\n-# and {} more, on the Work page",
            open.len() - SHOWN
        ));
    }
    if !news.is_empty() {
        out.push_str("\n\n**Changed since you looked** · undo it on the Work page");
        for c in news.iter().take(5) {
            let at: Vec<String> = c.places.iter().take(2).map(PlanPlace::said).collect();
            let (said, at) = (clip(&c.said(), 160), clip(&at.join(", "), 80));
            out.push_str(&format!("\n✏️ {}: {said} · {at}", c.by));
        }
        if news.len() > 5 {
            out.push_str(&format!("\n-# and {} more", news.len() - 5));
        }
    }
    let choices: Vec<SelectMenuOption> = (open.iter().take(MENU))
        .map(|t| SelectMenuOption {
            default: false,
            description: Some(match under(t) {
                Some(p) => format!("{} · {}", clip(&p, 80), t.short()),
                None => t.short().to_string(),
            }),
            emoji: None,
            label: clip(&t.title, 100),
            // As he is shown it: one that has changed by the time he picks is not dropped.
            value: format!("{}:{}", t.id, t.version),
        })
        .collect();
    let menu = match choices.len() {
        0 => vec![],
        n => row(vec![Component::SelectMenu(SelectMenu {
            id: None,
            channel_types: None,
            custom_id: format!("{PREFIX}drop:"),
            default_values: None,
            disabled: false,
            kind: SelectMenuType::Text,
            max_values: Some(n as u8),
            min_values: Some(1),
            options: Some(choices),
            placeholder: Some(format!("{}: pick one or several", DROP.act)),
            required: None,
        })]),
    };
    (out, menu)
}

/// `/project today` as a message: today whole, then the days that have something on them, as much as one message holds.
fn days(t: &TodayResult) -> String {
    const ROOM: usize = 1_900;
    let today = t.lines();
    let Some(first) = t.days.first() else {
        return "Nothing is on.".into();
    };
    let mut out = vec![format!("**Today, {}**", first.words)];
    match today.on.is_empty() && today.needs.is_empty() {
        true => out.push(t.nothing().into()),
        false => out.extend(today.on),
    }
    // Before the days after it: a long week does not cut it away.
    out.extend(today.unread.iter().map(|l| format!("-# {l}")));
    if !today.needs.is_empty() {
        out.push("**Theseus needs from you**".into());
        out.extend(today.needs);
    }
    for d in &t.days[1..] {
        let on = d.lines();
        if !on.is_empty() {
            out.push(format!("**{}**", d.words));
            out.extend(on);
        }
    }
    let mut said = String::new();
    for (n, l) in out.iter().enumerate() {
        let l = clip(l, 200);
        if said.encode_utf16().count() + l.encode_utf16().count() > ROOM {
            said.push_str(&format!(
                "\n-# and {} more lines, on the Work page",
                out.len() - n
            ));
            break;
        }
        if n > 0 {
            said.push('\n');
        }
        said.push_str(&l);
    }
    said
}

/// `/project assumes`: what is done without asking, and what he answered, a line for each kind.
fn assumes(r: &HabitsResult) -> String {
    let mut out = match r.habits.is_empty() {
        true => "**What Theseus assumes** · nothing yet: after the same answer three times for a kind of thing, it is done \
                 without asking you"
            .to_string(),
        false => "**What Theseus assumes** · change one with `/project assumes kind: … does: …`".into(),
    };
    for h in r.habits.iter().take(SHOWN) {
        out.push_str(&format!("\n• {}", clip(&h.line(), 200)));
    }
    out
}

/// The menu's picks as one drop, each at the version it was shown at.
fn dropped(picks: &[String]) -> PlanActParams {
    let shown = |v: &String| {
        let (id, version) = v.rsplit_once(':')?;
        Some((id.to_string(), version.parse::<u64>().ok()?))
    };
    let shown: Vec<(String, u64)> = picks.iter().filter_map(shown).collect();
    let mut p = PlanActParams::of(PlanAct::Drop {
        ids: shown.iter().map(|(id, _)| id.clone()).collect(),
        with_parts: false,
    });
    p.versions = shown.into_iter().collect();
    p
}

fn choice(plans: &Plans, t: &TaskRecord) -> (String, String) {
    let place = plans.place(t);
    (
        format!("{} · {}", clip(&t.title, 58), clip(&place, 38)),
        t.id.clone(),
    )
}

/// The words a form can carry whole: what it would cut, or what is masked on its way out, it does not show, and so does not
/// send back changed.
fn whole<'v>(exits: &theseus_core::exits::Exits, value: &'v str, long: bool) -> Option<&'v str> {
    let most = if long { 4000 } else { 200 };
    (value.chars().count() <= most && exits.text(value).0 == value).then_some(value)
}

/// A form for a task's or a project's words. Its id carries the version he is shown.
fn form(t: &TaskRecord, exits: &theseus_core::exits::Exits) -> Value {
    let goal = match t.objective.trim() == t.title.trim() {
        true => "",
        false => t.objective.as_str(),
    };
    let what = match t.kind {
        TaskKind::Project => "Edit the project",
        TaskKind::Milestone => "Edit the milestone",
        TaskKind::Item => "Edit the task",
    };
    let (means, date) = (
        t.acceptance.join("\n"),
        t.due_at_ms.map_or(String::new(), day),
    );
    let mut left = Vec::new();
    let mut fields: Vec<Value> = Vec::new();
    for (id, label, long, value, required) in [
        ("title", "Title", false, t.title.as_str(), true),
        ("goal", "What it is for", true, goal, false),
        (
            "means",
            "What done means, a line each",
            true,
            means.as_str(),
            false,
        ),
        (
            "date",
            "Date (2026-11-03), empty for none",
            false,
            date.as_str(),
            false,
        ),
    ] {
        match whole(exits, value, long) {
            Some(v) => fields.push(json!({
                "type": LABEL,
                "label": label,
                "component": {"type": TEXT_INPUT, "custom_id": id, "style": if long { 2 } else { 1 },
                              "required": required, "max_length": if long { 4000 } else { 200 },
                              "value": v},
            })),
            None => left.push(label.split(',').next().unwrap_or(label)),
        }
    }
    if !left.is_empty() {
        let said = format!(
            "Too long to show whole here: {}. Edit it on the Work page.",
            left.join(", ")
        );
        fields.push(json!({"type": TEXT_SHOWN, "content": said}));
    }
    json!({"type": 9, "data": {
        "custom_id": format!("{PREFIX}edit:{}:{}", t.version, t.id),
        "title": what,
        "components": fields,
    }})
}

fn day(ms: u64) -> String {
    let l = theseus_core::wake::local(ms);
    format!("{}-{:02}-{:02}", l.year, l.month, l.day)
}

/// What a submitted form changed of `t`, told from what the form showed; none when it changed nothing. A field the form did
/// not show is as it was.
fn patch_of(
    t: &TaskRecord,
    exits: &theseus_core::exits::Exits,
    get: &dyn Fn(&str) -> String,
) -> Option<PlanPatch> {
    let shown = form(t, exits);
    let shown = shown["data"]["components"].as_array();
    let new = |k: &str| {
        let field = shown?.iter().find(|c| c["component"]["custom_id"] == k)?;
        let was = field["component"]["value"].as_str().unwrap_or_default();
        let v = get(k).trim().to_string();
        (v != was.trim()).then_some(v)
    };
    let p = PlanPatch {
        title: new("title"),
        objective: new("goal"),
        acceptance: new("means").map(|m| m.lines().map(str::to_string).collect()),
        due: new("date").map(|d| if d.is_empty() { "none".into() } else { d }),
        waits_for: None,
        more: MorePatch::default(),
    };
    (!p.is_empty()).then_some(p)
}

impl Shared {
    pub(super) async fn plans(&self) -> Result<Plans, CallError> {
        let l: TaskListResult = (self.rpc)
            .call(method::TASK_LIST, TaskListParams::default())
            .await?;
        Ok(l.into())
    }

    /// The choices of `task`, `ended` and `to` (`project_file::project_choices` has judged the place).
    pub(super) async fn plan_choices(
        &self,
        name: &str,
    ) -> Result<Vec<(String, String)>, CallError> {
        let p = self.plans().await?;
        Ok(match name {
            "to" => p.places(),
            "in" => p.projects(),
            "ended" => {
                let mut over: Vec<&TaskRecord> = (tasks_of(&p.records, &p.apart).into_iter())
                    .filter(|t| t.state.is_closed())
                    .collect();
                over.sort_by_key(|t| std::cmp::Reverse(t.updated_at_ms));
                over.into_iter().map(|t| choice(&p, t)).collect()
            }
            _ => {
                let mut open = p.open();
                open.sort_by_key(|t| std::cmp::Reverse(t.updated_at_ms));
                open.into_iter().map(|t| choice(&p, t)).collect()
            }
        })
    }

    /// The choices of `run`: the running tasks and panels a task can be given to.
    pub(super) async fn plan_takers(
        &self,
        discord: Option<&DiscordOrigin>,
    ) -> Result<Vec<(String, String)>, CallError> {
        let p = TakersParams {
            discord: discord.cloned(),
        };
        let r: TakersResult = self.rpc.call(method::PROJECT_TAKERS, p).await?;
        let name = |g: &theseus_protocol::plan_more::Given| match g.panel {
            true => format!("the panel {}", clip(&g.name, 80)),
            false => clip(&g.name, 90),
        };
        Ok(r.takers.iter().map(|g| (name(g), g.to.clone())).collect())
    }

    /// `/project inbox`: what is in no project, and what changed, with the menu that drops.
    async fn plan_inbox(&self, i: &Interaction) {
        let read = async {
            let p = self.plans().await?;
            let c: ChangesResult = self.rpc.call(method::PROJECT_CHANGES, json!({})).await?;
            Ok::<_, CallError>(inbox(&p, &c.changes))
        };
        let (text, menu) = match read.await {
            Ok(said) => said,
            Err(e) => (refused(&e), vec![]),
        };
        self.plan_say(i, text, menu, false).await;
    }

    /// `/project today`. His calendars may take longer than Discord waits for an answer.
    async fn plan_today(&self, i: &Interaction, p: TodayParams) {
        self.defer(i, "today").await;
        let r: Result<TodayResult, CallError> = self.rpc.call(method::PROJECT_TODAY, p).await;
        let text = r.map_or_else(|e| refused(&e), |t| days(&t));
        self.finish_command(i, &clip(&text, 1950), "today").await;
    }

    /// One of this module's commands: true when it was, and answered.
    pub(super) async fn plan_command(
        &self,
        i: &Interaction,
        options: &[CommandDataOption],
        who: &str,
        discord: Option<DiscordOrigin>,
    ) -> bool {
        let Some(first) = options.first() else {
            return false;
        };
        let (sub, args) = match (&first.value, first.name.as_str()) {
            (CommandOptionValue::SubCommandGroup(inner), "task") => {
                match super::project_trust::parsed(inner) {
                    Some((sub, args)) => (format!("task {sub}"), args),
                    None => return false,
                }
            }
            (
                CommandOptionValue::SubCommand(_),
                "inbox" | "today" | "new" | "edit" | "close" | "next" | "week" | "take" | "assumes",
            ) => match super::project_trust::parsed(options) {
                Some((sub, args)) => (sub.to_string(), args),
                None => return false,
            },
            _ => return false,
        };
        if !self.in_his_dm(discord.as_ref()) {
            self.plan_say(i, ONLY_HERE.into(), vec![], false).await;
            return true;
        }
        let get = |k: &str| {
            (args.iter().find(|(n, _)| *n == k))
                .map(|(_, v)| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let act = match sub.as_str() {
            "inbox" => {
                self.plan_inbox(i).await;
                return true;
            }
            "today" => {
                let days = get("days").and_then(|d| d.parse().ok());
                self.plan_today(i, TodayParams { days, discord }).await;
                return true;
            }
            "edit" | "task edit" => {
                let name = get("project").or_else(|| get("task")).unwrap_or_default();
                self.plan_form(i, &name).await;
                return true;
            }
            "close" => {
                self.plan_close(i, &get("project").unwrap_or_default())
                    .await;
                return true;
            }
            "next" | "week" | "take" | "task links" => {
                let read = self.plan_read(&sub, &get).await;
                let (text, buttons) = read.unwrap_or_else(|e| (refused(&e), vec![]));
                self.plan_say(i, text, buttons, false).await;
                return true;
            }
            "task set" => {
                let (text, undo) = match self.plan_set(&get).await {
                    Ok(Ok(p)) => self.plan_do(p, who, discord).await,
                    Ok(Err(no)) => (no, vec![]),
                    Err(e) => (refused(&e), vec![]),
                };
                self.plan_say(i, text, undo, false).await;
                return true;
            }
            "task do" => {
                let task = get("task").unwrap_or_default();
                let (text, buttons) = self.plan_start_asked(&task, get("budget")).await;
                self.plan_say(i, text, buttons, false).await;
                return true;
            }
            "assumes" => match get("kind") {
                Some(kind) => PlanAct::Habit {
                    kind,
                    how: get("does").unwrap_or_else(|| "ask".into()),
                    slot: get("time"),
                },
                None => {
                    let read = self
                        .rpc
                        .call::<_, HabitsResult>(method::PROJECT_HABITS, json!({}));
                    let text = match read.await {
                        Ok(r) => assumes(&r),
                        Err(e) => refused(&e),
                    };
                    self.plan_say(i, text, vec![], false).await;
                    return true;
                }
            },
            other => act_of(other, &get),
        };
        let (text, undo) = self.plan_do(PlanActParams::of(act), who, discord).await;
        self.plan_say(i, text, undo, false).await;
        true
    }

    /// `/project task do`, answered: the card, or why there is none.
    async fn plan_start_asked(
        &self,
        name: &str,
        budget: Option<String>,
    ) -> (String, Vec<Component>) {
        let usd = budget.map(|b| b.trim_start_matches('$').parse::<f64>());
        match usd.transpose() {
            Err(_) => ("❌ The budget is a number of dollars: 2.50".into(), vec![]),
            Ok(usd) => {
                (self.plan_start_shown(name, usd).await).unwrap_or_else(|e| (refused(&e), vec![]))
            }
        }
    }

    /// What "Have Theseus do it" would come to for the task `name`: nothing starts by asking.
    async fn plan_start_shown(
        &self,
        name: &str,
        usd: Option<f64>,
    ) -> Result<(String, Vec<Component>), CallError> {
        let mut look = PlanActParams::of(PlanAct::Start {
            ids: vec![name.to_string()],
            budget_usd: None,
            say: None,
            without: None,
        });
        look.look = true;
        let r: PlanActResult = self.rpc.call(method::PROJECT_ACT, look).await?;
        let plans = self.plans().await?;
        let usd = usd.or(plans.start_usd).unwrap_or(1.0);
        let t = r.changed.first().cloned().unwrap_or_default();
        let stands = plans.stages.get(&t.id);
        Ok(start_card(&t, stands, &r.brief.unwrap_or_default(), usd))
    }

    /// One act as the presser: what is said of it, and its Undo.
    async fn plan_do(
        &self,
        mut p: PlanActParams,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) -> (String, Vec<Component>) {
        p.author = Some(who.to_string());
        p.discord = discord;
        match (self.rpc)
            .call::<_, PlanActResult>(method::PROJECT_ACT, p)
            .await
        {
            Ok(r) => {
                let undo = r.undo.map_or(vec![], |id| undo_button(&id));
                (format!("✅ {}", r.said), undo)
            }
            Err(e) => (refused(&e), vec![]),
        }
    }

    /// A button or the menu: the act, and its outcome in place of what was pressed (a card or a list that was answered is
    /// not asked twice). A refusal is told beside it, and what was asked stays.
    pub(super) async fn plan_press(
        &self,
        i: &Interaction,
        press: Press,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) {
        if !self.in_his_dm(discord.as_ref()) {
            return self.plan_say(i, ONLY_HERE.into(), vec![], false).await;
        }
        let p = match (press, &i.data) {
            (Press::Act(a), _) => PlanActParams::of(*a),
            (Press::Leave, _) => {
                return self
                    .plan_say(i, "Left as it is.".into(), vec![], true)
                    .await
            }
            (
                Press::Start {
                    id,
                    version,
                    cents,
                    without,
                },
                _,
            ) => {
                let mut p = PlanActParams::of(PlanAct::Start {
                    ids: vec![id.clone()],
                    budget_usd: Some(f64::from(cents) / 100.0),
                    say: None,
                    without,
                });
                p.versions = [(id, version)].into();
                p
            }
            (
                Press::Take {
                    id,
                    cents,
                    at_once,
                    seen,
                },
                _,
            ) => match self.plan_take(id, (cents, at_once), &seen).await {
                Ok(mut p) => {
                    // One card is one budget, however often its press comes.
                    p.key = i.message.as_ref().map(|m| format!("take:{}", m.id));
                    p
                }
                Err(text) => return self.plan_say(i, text, vec![], false).await,
            },
            (Press::Menu, Some(InteractionData::MessageComponent(c))) => dropped(&c.values),
            (
                Press::Answer {
                    change,
                    task,
                    choice,
                },
                Some(InteractionData::MessageComponent(c)),
            ) => {
                let picked = || c.values.first().and_then(|v| v.parse().ok());
                let act = PlanAct::Answer {
                    id: change,
                    task,
                    choice: choice.or_else(picked),
                    how: None,
                    when: None,
                };
                return self.plan_answered(i, act, who, discord).await;
            }
            _ => return,
        };
        let (text, undo) = self.plan_do(p, who, discord).await;
        let done = text.starts_with('✅');
        self.plan_say(i, text, undo, done).await;
    }

    /// His answer to the question under a message: that message says from then on what came of it.
    async fn plan_answered(
        &self,
        i: &Interaction,
        act: PlanAct,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) {
        let mut p = PlanActParams::of(act);
        p.author = Some(who.to_string());
        p.discord = discord;
        let r = self.rpc.call::<_, PlanActResult>(method::PROJECT_ACT, p);
        match r.await {
            Ok(PlanActResult { told: Some(c), .. }) => {
                let (text, _, buttons) = told(&theseus_core::project::asked::undo_body(&c));
                let buttons = match buttons {
                    crate::render::Buttons::Plan(id, asks) => told_buttons(&id, &asks),
                    _ => vec![],
                };
                self.plan_say(i, text, buttons, true).await;
            }
            Ok(r) => {
                self.plan_say(i, format!("✅ {}", r.said), vec![], false)
                    .await
            }
            Err(e) => self.plan_say(i, refused(&e), vec![], false).await,
        }
    }

    /// The form for the task or the project `name` names.
    async fn plan_form(&self, i: &Interaction, name: &str) {
        let found = match self.plans().await {
            Ok(p) => theseus_core::task_graph::resolve(&p.records, name).cloned(),
            Err(e) => return self.plan_say(i, refused(&e), vec![], false).await,
        };
        match found {
            Ok(t) if t.session.is_some() => {
                let text = "⚠️ That is a run, not a task. Nothing changed.".to_string();
                self.plan_say(i, text, vec![], false).await
            }
            Ok(t) => self.respond_modal(i, &form(&t, &self.core.exits)).await,
            Err(e) => {
                self.plan_say(i, format!("⚠️ {e}. Nothing changed."), vec![], false)
                    .await
            }
        }
    }

    /// A submitted form: what it changed, as one act on the version he was shown. True when it was this module's.
    pub(super) async fn plan_submitted(&self, i: &Interaction, who: &str) -> bool {
        let Some(InteractionData::ModalSubmit(m)) = &i.data else {
            return false;
        };
        let Some((version, id)) = (m.custom_id.strip_prefix(PREFIX))
            .and_then(|r| r.strip_prefix("edit:"))
            .and_then(|r| r.split_once(':'))
        else {
            return false;
        };
        let discord = origin_of(
            i.author().map(|u| u.id.get()),
            i.channel.as_ref().map(|c| c.id.get()),
            i.guild_id,
        );
        if !self.in_his_dm(discord.as_ref()) {
            self.plan_say(i, ONLY_HERE.into(), vec![], false).await;
            return true;
        }
        let now = self
            .plans()
            .await
            .map(|p| p.records.into_iter().find(|t| t.id == id));
        let (text, undo) = match now {
            Err(e) => (refused(&e), vec![]),
            Ok(None) => (
                "⚠️ It is not there any more. Nothing changed.".into(),
                vec![],
            ),
            Ok(Some(t)) => match patch_of(&t, &self.core.exits, &|k| field_of(m, k)) {
                None => ("It is as it was: nothing was changed.".into(), vec![]),
                Some(patch) => {
                    let mut p = PlanActParams::of(PlanAct::Edit {
                        id: id.to_string(),
                        patch,
                    });
                    p.versions
                        .insert(id.to_string(), version.parse().unwrap_or(0));
                    self.plan_do(p, who, discord).await
                }
            },
        };
        self.plan_say(i, text, undo, false).await;
        true
    }

    /// `/project close`: what ends, by name, and the buttons that end exactly that.
    async fn plan_close(&self, i: &Interaction, name: &str) {
        let mut p = PlanActParams::of(PlanAct::Close {
            id: name.to_string(),
            how: ProjectEnd::Done,
            open: None,
            reason: None,
            seen: None,
        });
        p.look = true;
        let looked = (self.rpc)
            .call::<_, PlanActResult>(method::PROJECT_ACT, p)
            .await;
        let (text, buttons) = match looked.map(|r| (r.ends, r.changed)) {
            Ok((Some(e), of)) => {
                let id = of.first().map_or(name, |t| t.id.as_str());
                let mut out = format!("**Close “{}”?**", e.title);
                for l in ends_lines(&e, ProjectEnd::Done, None) {
                    out.push_str(&format!("\n• {}", clip(&l, 380)));
                }
                (out, close_buttons(id, &e))
            }
            Ok((None, _)) => ("⚠️ There is nothing to close.".into(), vec![]),
            Err(e) => (refused(&e), vec![]),
        };
        self.plan_say(i, text, buttons, false).await;
    }

    /// The answer, to him alone; or, with `over`, in place of the message whose button was pressed.
    async fn plan_say(
        &self,
        i: &Interaction,
        text: String,
        components: Vec<Component>,
        over: bool,
    ) {
        let kind = match over {
            true => InteractionResponseType::UpdateMessage,
            false => InteractionResponseType::ChannelMessageWithSource,
        };
        let data = InteractionResponseData {
            content: Some(super::command_reply::leaving(
                &self.core.exits,
                &clip(&text, 1950),
            )),
            components: Some(components),
            flags: (!over).then_some(MessageFlags::EPHEMERAL),
            allowed_mentions: Some(AllowedMentions::default()),
            ..Default::default()
        };
        let resp = InteractionResponse {
            kind,
            data: Some(data),
        };
        if let Err(e) = (self.http.interaction(i.application_id))
            .create_response(i.id, &i.token, &resp)
            .await
        {
            self.board.error("plan response", None, e);
        }
    }
}

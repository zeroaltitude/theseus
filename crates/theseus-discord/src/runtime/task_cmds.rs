//! The task commands (theseus-a5uds): `/tasks`, `/task`, `/answer`, `/quiet`
//! and the message command "Make this a task", with autocomplete for `/task`,
//! `/answer` and `/cancel`. A child of `runtime`, apart from it for the shape
//! budget's file ceiling.
//!
//! - **Autocomplete is answered from memory** (`Tasks`, the task model, for
//!   `/task` and `/cancel`; a presser's question list at most every
//!   [`answer_cmd::TTL`] for `/answer`): no daemon call for a keystroke, and
//!   the answer goes out on the interaction client, which has no limiter.
//! - **A command is the place's** (`PlaceMsg::Cmd`) when it needs the place's
//!   session or target; the answer is ephemeral (the presser's alone) or an
//!   edit, so none of it adds noise.
//! - Everything that changes something is judged by the core as the presser
//!   (`DiscordOrigin`): a refusal is told to the presser alone.

use serde_json::{json, Value};
use theseus_protocol::list_clear::{ListKeepParams, ListKeptParams, ListKeptResult};
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::{method, LedgerKind};
use tokio::sync::mpsc;
use twilight_model::application::command::{
    Command, CommandOptionChoice, CommandOptionChoiceValue, CommandType,
};
use twilight_model::application::interaction::application_command::{
    CommandData, CommandOptionValue,
};
use twilight_model::application::interaction::{Interaction, InteractionData, InteractionType};
use twilight_model::channel::message::MessageFlags;
use twilight_model::http::interaction::{
    InteractionResponse, InteractionResponseData, InteractionResponseType,
};
use twilight_model::id::marker::UserMarker;
use twilight_model::id::Id;
use twilight_util::builder::command::{CommandBuilder, StringBuilder, UserBuilder};

use std::time::Duration;

use super::war_room::Guest;
use super::{answer_cmd, follow, start_task};
use super::{Place, PlaceMsg, Shared};
use crate::render::snapshot::{self, Drawers, Parts, Show};

/// What an interaction needs to have been read from the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Needs {
    Nothing,
    Tasks,
    /// The routines and wakes as last read (`horizon.rs`).
    Future,
}

fn needs(i: &Interaction) -> Needs {
    use crate::render::{board_v2, task_view};
    match &i.data {
        Some(InteractionData::ApplicationCommand(c)) => {
            let choices = i.kind == InteractionType::ApplicationCommandAutocomplete;
            // A form to fill in reads nothing.
            let adds = c.options.first().is_some_and(|o| o.name == "add");
            match c.name.as_str() {
                "tasks" | "task" | "digest" => Needs::Tasks,
                "agenda" => Needs::Future,
                "routine" | "watch" if !adds => Needs::Future,
                "cancel" | "snooze" if choices => Needs::Future,
                _ => Needs::Nothing,
            }
        }
        // "Stop it", said twice, needs no board either.
        Some(InteractionData::MessageComponent(c)) => match c.custom_id.as_str() {
            id if id.starts_with(task_view::STOP_YES) => Needs::Nothing,
            id if id.starts_with(board_v2::PREFIX) => Needs::Tasks,
            _ => Needs::Nothing,
        },
        _ => Needs::Nothing,
    }
}

/// What a command or a press about the tasks is answered while they are still
/// being read, just after a start (build 313).
pub(crate) const STILL_READING: &str =
    "I have just started and am still reading my tasks. Ask me again in a few seconds.";

/// What the task commands keep between interactions.
#[derive(Default)]
pub(crate) struct Cmds {
    pub(super) follows: follow::Follows,
    pub(super) questions: answer_cmd::Questions,
}

/// The message command's name (Discord shows it under Apps).
pub(super) const MAKE_TASK: &str = "Make this a task";

/// A command or a modal, handed to the place it happened in.
pub(crate) struct TaskCmd {
    pub(super) i: Interaction,
    pub(super) who: String,
    pub(super) what: What,
}

pub(super) enum What {
    Tasks(Show),
    Task(String),
    /// `share:` or `unshare:` (None: both were given).
    Share(String, Option<Guest>),
    Quiet(Option<String>),
    Answer(Option<String>),
    /// The message made a task: its text, and whether the presser wrote it
    /// themselves (theseus-nfhaf: only then is it their own words).
    NewTask(Option<(String, bool)>),
    NewTaskSubmit(start_task::Submit),
}

/// `/tasks [show:]`.
pub(super) fn tasks_command() -> Command {
    CommandBuilder::new(
        "tasks",
        "This place's background tasks: state, spend, and what each waits on",
        CommandType::ChatInput,
    )
    .option(
        StringBuilder::new("show", "Which tasks (default: open)")
            .required(false)
            .choices([
                ("Open: needs you, working, done since you looked", "open"),
                ("Needs you", "needs_you"),
                ("Working", "working"),
                ("Done, from the record", "done"),
                ("Failed", "failed"),
                ("Dismissed", "dismissed"),
                (theseus_protocol::plan::DROP.name, "dropped"),
                ("Agents: what no person takes part in", "agents"),
                ("All, with done from the record", "all"),
            ]),
    )
    .build()
}

/// The commands this row adds to the place's list.
pub(super) fn commands() -> Vec<Command> {
    vec![
        CommandBuilder::new(
            "task",
            "Open a task: its details, Stop, Follow. Or start one with new",
            CommandType::ChatInput,
        )
        .option(
            StringBuilder::new("name", "The task: its title or short id, or new")
                .required(true)
                .autocomplete(true),
        )
        .option(
            UserBuilder::new(
                "share",
                "Bring a guest in to watch and comment (owner only)",
            )
            .required(false),
        )
        .option(UserBuilder::new("unshare", "Take a guest out").required(false))
        .build(),
        CommandBuilder::new(
            "answer",
            "Answer a question that is waiting for you: buttons, a choice, a note, a file",
            CommandType::ChatInput,
        )
        .option(
            StringBuilder::new("question", "The question (default: the one waiting)")
                .required(false)
                .autocomplete(true),
        )
        .build(),
        CommandBuilder::new(
            "quiet",
            "Silence this place's task pings for a while",
            CommandType::ChatInput,
        )
        .option(
            StringBuilder::new("for", "How long (default: 1h)")
                .required(false)
                .choices([
                    ("30 minutes", "30m"),
                    ("1 hour", "1h"),
                    ("Until morning", "morning"),
                    ("End the quiet", "off"),
                ]),
        )
        .build(),
        CommandBuilder::new(MAKE_TASK, "", CommandType::Message).build(),
    ]
}

/// A string option's value.
fn opt(c: &CommandData, name: &str) -> Option<String> {
    c.options.iter().find_map(|o| match (&*o.name, &o.value) {
        (n, CommandOptionValue::String(s)) if n == name => Some(s.clone()),
        _ => None,
    })
}

/// A user option's id.
fn user_opt(c: &CommandData, name: &str) -> Option<Id<UserMarker>> {
    c.options.iter().find_map(|o| match (&*o.name, &o.value) {
        (n, CommandOptionValue::User(u)) if n == name => Some(*u),
        _ => None,
    })
}

/// What an autocomplete has typed so far, whichever option has the focus.
fn focused(c: &CommandData) -> String {
    c.options
        .iter()
        .find_map(|o| match &o.value {
            CommandOptionValue::Focused(t, _) => Some(t.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Autocomplete choices as Discord wants them.
pub(super) fn choice_list(pairs: Vec<(String, String)>) -> Vec<CommandOptionChoice> {
    pairs
        .into_iter()
        .map(|(name, value)| CommandOptionChoice {
            name: crate::render::clip(&name, 100),
            name_localizations: None,
            value: CommandOptionChoiceValue::String(value),
        })
        .collect()
}

/// A span of `/quiet for:` from `now_ms`, if `text` is one.
fn quiet_until_span(text: &str, now_ms: u64) -> Option<u64> {
    match text {
        "30m" => Some(now_ms + 30 * 60_000),
        "1h" => Some(now_ms + 3_600_000),
        _ => None,
    }
}

/// When `/quiet for:` ends, from `now_ms`: a span, or the next 8:00.
fn quiet_until(shared: &Shared, text: &str, now_ms: u64) -> Result<u64, String> {
    if let Some(t) = quiet_until_span(text, now_ms) {
        return Ok(t);
    }
    match text {
        "morning" => {
            let kc = shared.core.kernel.config();
            theseus_core::wake_when::parse_when("8:00", now_ms, &kc.zone, kc.wakes.max_ahead_ms)
        }
        other => Err(format!("`{other}` is not a time: say 30m, 1h or morning")),
    }
}

/// The META key of a place's quiet (the one thing `/quiet` stores).
fn quiet_key(target: &str) -> String {
    format!("discord.quiet:{target}")
}

impl Shared {
    /// An autocomplete of one of the task commands, a command of the place,
    /// or a modal of the task commands: true when it was one, handed on or
    /// answered.
    pub(super) async fn task_cmd_interaction(
        &self,
        i: &Interaction,
        tx: &mpsc::UnboundedSender<PlaceMsg>,
        who: &str,
    ) -> bool {
        let who = who.to_string();
        let send = |what: What| {
            let _ = tx.send(PlaceMsg::Cmd(Box::new(TaskCmd {
                i: i.clone(),
                who: who.clone(),
                what,
            })));
            true
        };
        match &i.data {
            Some(InteractionData::ApplicationCommand(c))
                if i.kind == InteractionType::ApplicationCommandAutocomplete =>
            {
                match c.name.as_str() {
                    "task" => self.task_choices(i, tx, &focused(c)).await,
                    "cancel" => self.cancel_choices(i, tx, &focused(c)).await,
                    "answer" => self.answer_choices(i, &focused(c)).await,
                    _ => return false,
                }
                true
            }
            Some(InteractionData::ApplicationCommand(c)) => match c.name.as_str() {
                "tasks" if self.v2_cards() => send(What::Tasks(
                    opt(c, "show")
                        .and_then(|s| Show::parse(&s))
                        .unwrap_or_default(),
                )),
                "task" => {
                    let name = opt(c, "name").unwrap_or_default();
                    match (user_opt(c, "share"), user_opt(c, "unshare")) {
                        (None, None) => send(What::Task(name)),
                        (Some(u), None) => send(What::Share(name, Some(Guest::Add(u)))),
                        (None, Some(u)) => send(What::Share(name, Some(Guest::Remove(u)))),
                        _ => send(What::Share(name, None)),
                    }
                }
                "quiet" => send(What::Quiet(opt(c, "for"))),
                "answer" => send(What::Answer(opt(c, "question"))),
                MAKE_TASK => {
                    let message = c.resolved.as_ref().and_then(|r| r.messages.values().next());
                    // Their own words only when the message's author is the
                    // presser; a missing author reads as another person's.
                    let own = message
                        .zip(i.author())
                        .is_some_and(|(m, u)| m.author.id == u.id);
                    send(What::NewTask(Some((
                        message.map(|m| m.content.clone()).unwrap_or_default(),
                        own,
                    ))))
                }
                _ => false,
            },
            Some(InteractionData::ModalSubmit(m)) if m.custom_id.starts_with(start_task::MODAL) => {
                send(What::NewTaskSubmit(start_task::Submit::of(m)))
            }
            Some(InteractionData::ModalSubmit(m))
                if m.custom_id.starts_with(super::persona_soul::MODAL) =>
            {
                self.persona_soul_modal(i, m, &who).await;
                true
            }
            // The address a sign-in's form took (issue 59): to the daemon, and nowhere else.
            Some(InteractionData::ModalSubmit(m))
                if m.custom_id.starts_with(super::mcp_sign_in::MODAL) =>
            {
                self.mcp_sign_in_modal(i, m, &who).await;
                true
            }
            // The address Google's consent form took (issue 59): to the daemon, and nowhere else.
            Some(InteractionData::ModalSubmit(m))
                if m.custom_id.starts_with(super::google_sign_in::MODAL) =>
            {
                self.google_sign_in_modal(i, m, &who).await;
                true
            }
            // The token the alerts' form took (issue 59): to the daemon, and nowhere else.
            Some(InteractionData::ModalSubmit(m))
                if m.custom_id.starts_with(super::aws_alerts::MODAL) =>
            {
                self.aws_alerts_modal(i, m, &who).await;
                true
            }
            Some(InteractionData::ModalSubmit(m))
                if m.custom_id.starts_with(super::card_question::MODAL) =>
            {
                self.card_question_modal(i, m, &who).await;
                true
            }
            Some(InteractionData::ModalSubmit(m))
                if m.custom_id.starts_with(super::proof_form::MODAL) =>
            {
                self.proof_form_submit(i, m, &who).await;
                true
            }
            Some(InteractionData::ModalSubmit(m))
                if m.custom_id.starts_with(crate::render::answer_v2::MODAL) =>
            {
                self.answer_modal(i, m, &who).await;
                true
            }
            _ => false,
        }
    }

    /// Whether the binding knows the tasks its places show. Just after a start
    /// it does not yet (`Tasks::loaded`): the board is being filled, and a task
    /// it has no view of is not a task that is gone. With no conversation at
    /// any place there is nothing to know.
    pub(super) fn tasks_known(&self) -> bool {
        self.tasks.loaded() || super::tasks::Tasks::roots(self).is_empty()
    }

    /// `tasks_known`, waited for as long as `within`.
    pub(super) async fn tasks_known_within(&self, within: Duration) -> bool {
        let known = async {
            while !self.tasks_known() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(within, known).await.is_ok()
    }

    /// The first two that an interaction may be, asked as one since
    /// `on_interaction` is at clippy's complexity limit.
    pub(super) async fn not_read_or_prompt(
        &self,
        i: &Interaction,
        tx: &mpsc::UnboundedSender<PlaceMsg>,
        who: &str,
    ) -> bool {
        self.not_read_yet(i).await || self.prompt_interaction(i, tx, who).await
    }

    /// A command, a press or a list of choices about what the board holds,
    /// before it is read: whether it was answered here, with that. A question's
    /// own buttons are the daemon's to judge, and need no board.
    async fn not_read_yet(&self, i: &Interaction) -> bool {
        let choices = i.kind == InteractionType::ApplicationCommandAutocomplete;
        // Within Discord's three seconds for a first answer.
        let read = async {
            match needs(i) {
                Needs::Nothing => return,
                Needs::Tasks => {}
                // The routines and the wakes are read once the board stands.
                Needs::Future => {
                    while !self.tasks.future.read() {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
            while !self.tasks_known() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let within = Duration::from_millis(1200);
        if tokio::time::timeout(within, read).await.is_ok() {
            return false;
        }
        if choices {
            // Picked, it names no task and no wake, and is answered so.
            let still = "Still reading my tasks: type again in a moment";
            self.autocomplete(i, vec![(still.into(), "not-read-yet".into())])
                .await;
            return true;
        }
        let kind = InteractionResponseType::ChannelMessageWithSource;
        self.respond(i, kind, Some(STILL_READING.into()), true)
            .await;
        true
    }

    /// The place's session, found from its mailbox.
    pub(super) fn session_of(&self, tx: &mpsc::UnboundedSender<PlaceMsg>) -> Option<String> {
        let r = self.routes.lock().unwrap();
        r.by_session
            .iter()
            .find(|(s, t)| !s.is_empty() && t.same_channel(tx))
            .map(|(s, _)| s.clone())
    }

    /// `/task name:` as it is typed: the place's tasks, needs-you first.
    async fn task_choices(
        &self,
        i: &Interaction,
        tx: &mpsc::UnboundedSender<PlaceMsg>,
        typed: &str,
    ) {
        let views = self
            .session_of(tx)
            .map(|s| self.tasks.in_place(&s))
            .unwrap_or_default();
        let views = crate::render::leaving::copy(&self.core.exits, &views).unwrap_or_default();
        self.autocomplete(i, snapshot::task_choices(&views, typed))
            .await;
    }

    /// `/cancel id:` as it is typed: the place's tasks and wakes that are
    /// still going, by their short ids.
    async fn cancel_choices(
        &self,
        i: &Interaction,
        tx: &mpsc::UnboundedSender<PlaceMsg>,
        typed: &str,
    ) {
        use theseus_protocol::work::WorkKind;
        let typed = typed.trim().to_lowercase();
        let views = self
            .session_of(tx)
            .map(|s| self.tasks.in_place(&s))
            .unwrap_or_default();
        let mut open: Vec<_> = views
            .into_iter()
            .filter(|v| matches!(v.kind, WorkKind::Task | WorkKind::Wake) && !v.state.ended())
            .filter(|v| {
                typed.is_empty()
                    || v.title.to_lowercase().contains(&typed)
                    || v.id.to_lowercase().ends_with(&typed)
            })
            .collect();
        open.sort_by_key(|v| (v.kind != WorkKind::Task, v.started_at_ms, v.id.clone()));
        let pairs = open
            .into_iter()
            .take(snapshot::MAX_CHOICES)
            .map(|v| {
                let mark = if v.kind == WorkKind::Wake {
                    "⏰"
                } else {
                    "⚙️"
                };
                let short = crate::render::board_v2::short(&v.id).to_string();
                (format!("{mark} {} …{short}", v.title.trim()), short)
            })
            .collect();
        self.autocomplete(i, pairs).await;
    }

    pub(super) async fn autocomplete(&self, i: &Interaction, pairs: Vec<(String, String)>) {
        let pairs = pairs
            .into_iter()
            .map(|(name, value)| (self.core.exits.text(&name).0.into_owned(), value))
            .collect();
        let data = InteractionResponseData {
            choices: Some(choice_list(pairs)),
            ..Default::default()
        };
        self.answer(
            i,
            InteractionResponseType::ApplicationCommandAutocompleteResult,
            Some(data),
        )
        .await;
    }

    /// A modal as the answer to an interaction (response type 9).
    pub(super) async fn respond_modal(&self, i: &Interaction, modal: &Value) {
        use twilight_http::request::Request;
        use twilight_http::routing::Route as HttpRoute;
        let req = Request::builder(&HttpRoute::InteractionCallback {
            interaction_id: i.id.get(),
            interaction_token: &i.token,
            with_response: false,
        })
        .use_authorization_token(false)
        .json(modal)
        .build();
        match req {
            Ok(req) => {
                if let Err(e) = self.interact.request::<Value>(req).await {
                    self.board.error("modal response", None, e);
                }
            }
            Err(e) => self.board.error("modal response", None, e),
        }
    }

    /// An ephemeral line, to the presser alone.
    pub(super) async fn tell(&self, i: &Interaction, text: String) {
        self.say_ephemeral(i, text).await;
    }

    /// The interaction's first response at once, private to the presser, for a handler that waits on the daemon
    /// (Discord refuses a first response after three seconds): its flag is what keeps what completes it private,
    /// and `finish_command` completes it.
    pub(super) async fn ack_ephemeral(&self, i: &Interaction) {
        let deferred = InteractionResponse {
            kind: InteractionResponseType::DeferredChannelMessageWithSource,
            data: Some(InteractionResponseData {
                flags: Some(MessageFlags::EPHEMERAL),
                ..Default::default()
            }),
        };
        if let Err(e) = self
            .interact
            .interaction(i.application_id)
            .create_response(i.id, &i.token, &deferred)
            .await
        {
            self.board.error("interaction response", None, e);
        }
    }
}

impl Place {
    /// A task command of this place (`PlaceMsg::Cmd`).
    pub(super) async fn task_cmd(&mut self, c: TaskCmd) {
        let TaskCmd { i, who, what } = c;
        let s = self.shared.clone();
        let name = match &what {
            What::Tasks(_) => "tasks",
            What::Task(_) => "task",
            What::Share(..) => "task share",
            What::Quiet(_) => "quiet",
            What::Answer(_) => "answer",
            What::NewTask(_) | What::NewTaskSubmit(_) => "task new",
        };
        match what {
            What::Tasks(show) => self.tasks_drawn(&i, show, 4).await,
            What::Task(name) => self.task_named(&i, &name).await,
            What::Share(name, g) => self.share_task(&i, &name, g).await,
            What::Quiet(arg) => self.quiet(&i, arg.as_deref().unwrap_or("1h")).await,
            What::Answer(q) => s.answer_view(&i, q.as_deref()).await,
            What::NewTask(quote) => {
                let m = start_task::modal(quote.as_ref().map(|(q, own)| (q.as_str(), *own)), None);
                s.respond_modal(&i, &m).await;
            }
            What::NewTaskSubmit(sub) => self.start_task(&i, &who, sub).await,
        }
        s.core.binding_ledger(
            LedgerKind::DiscordCommand,
            None,
            json!({"command": name, "by": who}),
        );
    }

    /// `/tasks`' message, new (`kind` 4) or drawn again in its place (7).
    async fn tasks_drawn(&self, i: &Interaction, show: Show, kind: u8) {
        let s = &self.shared;
        let kept = self.kept_open(i).await;
        let mut p = (s.tasks.project(&self.session_id)).shown(show, kept.unwrap_or_default());
        let exits = &s.core.exits;
        p.needs = crate::render::leaving::copy(exits, &p.needs).unwrap_or_default();
        p.working = crate::render::leaving::copy(exits, &p.working).unwrap_or_default();
        p.done = crate::render::leaving::copy(exits, &p.done).unwrap_or_default();
        p.panels = crate::render::leaving::copy(exits, &p.panels).unwrap_or_default();
        let (history, drawers) = self.history(show, kept.unwrap_or_default()).await;
        let places = s.task_places(p.views(), &self.target);
        let parts = Parts {
            needs: &p.needs,
            working: &p.working,
            done: &p.done,
            panels: &p.panels,
            history: &history,
            drawers: &drawers,
            kept,
            places: &places,
        };
        let comps = snapshot::render(show, &parts, theseus_protocol::now_unix_ms());
        s.respond_v2(i, kind, &comps, true).await;
    }

    /// The drawers he keeps open, where it is he who asks in a place of his own: the daemon tells nobody else.
    async fn kept_open(&self, i: &Interaction) -> Option<Drawers> {
        let p = ListKeptParams { discord: origin(i) };
        let r: Result<ListKeptResult, _> = self.shared.rpc.call(method::LIST_KEPT, p).await;
        r.ok().map(|r| Drawers::of(r.kept))
    }

    /// "Keep open": the drawers in `set` from now on, and no other, one change for each that differs.
    async fn keep_drawers(&self, i: &Interaction, set: Drawers) {
        let was = self.kept_open(i).await.unwrap_or_default();
        for drawer in Shelf::ALL
            .into_iter()
            .filter(|d| was.has(*d) != set.has(*d))
        {
            let p = ListKeepParams {
                drawer,
                keep: set.has(drawer),
                discord: origin(i),
            };
            let r: Result<ListKeptResult, _> = self.shared.rpc.call(method::LIST_KEEP, p).await;
            if let Err(e) = r {
                let why = e.data.get("why").and_then(serde_json::Value::as_str);
                let why = why.unwrap_or(&e.message).to_string();
                return (self.shared.tell(i, format!("Nothing was kept: {why}"))).await;
            }
        }
        self.tasks_drawn(i, Show::Open, 7).await;
    }

    /// The finished tasks the store has for this place, for the shows that
    /// read them (`done`, `all`), and how many are in each drawer.
    async fn history(
        &self,
        show: Show,
        kept: Drawers,
    ) -> (
        Vec<crate::render::history::Row>,
        Vec<(theseus_protocol::work::shelf::Shelf, usize)>,
    ) {
        let (mut rows, drawers) =
            super::tasks::finished(&self.shared, &self.target, show, kept).await;
        let exits = &self.shared.core.exits;
        for row in &mut rows {
            row.title = exits.text(&row.title).0.into_owned();
            row.said = row.said.as_ref().map(|s| exits.text(s).0.into_owned());
            if let crate::render::history::Ended::Failed(why)
            | crate::render::history::Ended::Stopped(why) = &mut row.ended
            {
                *why = why.as_ref().map(|s| exits.text(s).0.into_owned());
            }
        }
        (rows, drawers)
    }

    /// `/task name:`: Details, or the new-task modal.
    async fn task_named(&self, i: &Interaction, name: &str) {
        let s = &self.shared;
        if name.trim() == snapshot::NEW {
            s.respond_modal(i, &start_task::modal(None, None)).await;
            return;
        }
        match s.tasks.find_task(&self.session_id, name) {
            Some(v) => s.respond_v2(i, 4, &self.detail_of(&v), true).await,
            None => {
                s.tell(
                    i,
                    format!("No single task of this place matches `{name}`: pick one as you type."),
                )
                .await
            }
        }
    }

    /// `/quiet`.
    async fn quiet(&mut self, i: &Interaction, arg: &str) {
        let s = &self.shared;
        let now = theseus_protocol::now_unix_ms();
        let text = if arg == "off" {
            s.tasks.set_quiet(&self.target, None);
            self.remember_quiet(None);
            "🔔 The quiet is over: this place's task pings are back.".to_string()
        } else {
            match quiet_until(s, arg, now) {
                Ok(until) => {
                    s.tasks.set_quiet(&self.target, Some(until));
                    self.remember_quiet(Some(until));
                    format!(
                        "🔕 Quiet until <t:{}:t>: this place's task pings are silent. The board \
                         keeps up.",
                        until / 1000
                    )
                }
                Err(e) => format!("⚠️ {e}"),
            }
        };
        s.tell(i, text).await;
        // The board says it too.
        self.live_board();
    }

    fn remember_quiet(&self, until: Option<u64>) {
        if let Err(e) = self
            .shared
            .core
            .store
            .put_meta(&quiet_key(&self.target), &until.unwrap_or(0))
        {
            self.shared.board.error("quiet", None, e);
        }
    }

    /// A restart brings back a quiet still running.
    pub(super) fn restore_quiet(&self) {
        let until = self
            .shared
            .core
            .store
            .get_meta::<u64>(&quiet_key(&self.target))
            .ok()
            .flatten()
            .filter(|t| *t > theseus_protocol::now_unix_ms());
        if let Some(t) = until {
            self.shared.tasks.set_quiet(&self.target, Some(t));
        }
    }
}

impl Place {
    /// The presses of this row's controls: a select's answer, a note's modal,
    /// Follow, Retry, Dismiss, New task and the snapshot's refresh. True when
    /// the press was one of them.
    pub(super) async fn more_press(&self, p: &super::live_board::TaskPress, id: &str) -> bool {
        use crate::render::answer_v2 as av2;
        use crate::render::task_view::{DISMISS, FOLLOW, RETRY};
        let s = &self.shared;
        if let Some(q) = av2::parse_select(id) {
            match p.values.first().map(String::as_str) {
                Some(av2::OTHER) => s.open_answer_modal(&p.i, q, av2::OTHER).await,
                Some(option) => self.answer_press(p, q, option).await,
                None => {}
            }
            return true;
        }
        if let Some((q, option)) = av2::parse_pair(av2::NOTE, id) {
            s.open_answer_modal(&p.i, q, option).await;
            return true;
        }
        if let Some(turn) = id.strip_prefix(start_task::OFFER) {
            self.offer_press(&p.i, turn).await;
            return true;
        }
        if id == super::start_task::NEW_BUTTON {
            s.respond_modal(&p.i, &start_task::modal(None, None)).await;
            return true;
        }
        if let Some(show) = id.strip_prefix(snapshot::REFRESH) {
            let show = snapshot::Show::parse(show).unwrap_or_default();
            self.tasks_drawn(&p.i, show, 7).await;
            return true;
        }
        if let Some(set) = id.strip_prefix(snapshot::KEEP) {
            if let Some(set) = snapshot::Drawers::parse(set) {
                self.keep_drawers(&p.i, set).await;
            }
            return true;
        }
        if let Some(task) = id.strip_prefix(FOLLOW) {
            let line = match s.tasks.view_in_place(&self.session_id, task) {
                None => "That task is not on this board any more.".to_string(),
                Some(v) => {
                    let channel = p.i.channel.as_ref().map_or(0, |c| c.id.get());
                    match s.follow(&self.target, channel, &v) {
                        Ok(()) => format!(
                            "👁 Following **{}**: one silent message here mirrors it and ends \
                             with its report.",
                            crate::render::clip(&s.core.exits.text(v.title.trim()).0, 80)
                        ),
                        Err(why) => why,
                    }
                }
            };
            s.tell(&p.i, line).await;
            return true;
        }
        for (prefix, retry) in [(RETRY, true), (DISMISS, false)] {
            if let Some(task) = id.strip_prefix(prefix) {
                let line = self.failure_verb(&p.i, task, retry).await;
                s.tell(&p.i, line).await;
                return true;
            }
        }
        false
    }

    /// Retry or dismiss a failed task, as the presser; the core judges it.
    async fn failure_verb(&self, i: &Interaction, task: &str, retry: bool) -> String {
        let s = &self.shared;
        if s.tasks.view_in_place(&self.session_id, task).is_none() {
            return "That task is not on this board any more.".into();
        }
        if !retry {
            return self.dismiss(i, task).await;
        }
        let r = (s.rpc)
            .call::<_, theseus_protocol::TaskRetryResult>(
                theseus_protocol::method::TASK_RETRY,
                theseus_protocol::TaskRetryParams {
                    limit_usd: None,
                    execution_id: task.to_string(),
                    note: None,
                    discord: origin(i),
                },
            )
            .await
            .map(|r| {
                format!(
                    "↻ Tried again as `…{}` with ${:.2}; the failed one is dismissed.",
                    short_of(&r.task_id),
                    r.limit_usd
                )
            });
        judged(r)
    }

    /// Dismiss a failed task, or a panel's failures as one, as the presser; the core judges it.
    pub(super) async fn dismiss(&self, i: &Interaction, id: &str) -> String {
        let r = (self.shared.rpc)
            .call::<_, theseus_protocol::ExecutionDismissResult>(
                theseus_protocol::method::EXECUTION_DISMISS,
                theseus_protocol::ExecutionDismissParams {
                    execution_id: id.to_string(),
                    discord: origin(i),
                },
            )
            .await
            .map(|_| match crate::render::panel_card::is_panel(id) {
                true => {
                    "✓ Dismissed: its failures stop needing you, and their records stay.".into()
                }
                false => "✓ Dismissed: it stops needing you, and its record stays.".into(),
            });
        judged(r)
    }
}

/// The presser and his place, for the core to judge.
fn origin(i: &Interaction) -> Option<theseus_protocol::DiscordOrigin> {
    super::origin_of(
        i.author().map(|u| u.id.get()),
        i.channel.as_ref().map(|c| c.id.get()),
        i.guild_id,
    )
}

/// What the presser reads of a verb the core judged.
fn judged(r: Result<String, crate::rpc_client::CallError>) -> String {
    match r {
        Ok(line) => line,
        Err(e) if e.code == theseus_protocol::error_code::REFUSED => {
            format!("🔐 That did not count: {}.", e.message)
        }
        Err(e) => format!("⚠️ {e}"),
    }
}

fn short_of(id: &str) -> &str {
    crate::render::board_v2::short(id)
}

#[cfg(test)]
mod tests {

    #[tokio::test]
    async fn interaction_callbacks_go_out_on_a_client_with_no_rate_limiter() {
        let cfg = theseus_core::config::DiscordConfig::default();
        let lane = super::super::client_with("fake-token-not-a-secret", &cfg, true);
        let callbacks = super::super::client_with("fake-token-not-a-secret", &cfg, false);
        assert!(
            lane.ratelimiter().is_some(),
            "the lane's client waits its turn"
        );
        assert!(
            callbacks.ratelimiter().is_none(),
            "a busy lane never delays a callback's three-second deadline"
        );
    }

    #[test]
    fn a_quiet_ends_at_the_time_asked_for() {
        // The spans are plain arithmetic; "morning" is the zone's 8:00 (the daemon's parser).
        let now = 1_790_000_000_000;
        assert_eq!(super::quiet_until_span("30m", now), Some(now + 1_800_000));
        assert_eq!(super::quiet_until_span("1h", now), Some(now + 3_600_000));
        assert_eq!(super::quiet_until_span("tea", now), None);
    }
}

#[cfg(test)]
mod exit_tests {
    use crate::runtime::tests_exits_r3::*;
    #[tokio::test]
    async fn task_autocomplete_masks_before_choice_cut() {
        let (_dir, _core, fake, shared) = rig();
        shared
            .autocomplete(
                &interaction(),
                vec![(format!("{}{}", "x".repeat(90), VALUE), "task".into())],
            )
            .await;
        let replies = fake.replies();
        assert_eq!(replies.len(), 1);
        let name = &replies[0].choices[0].0;
        assert!(!name.contains("vault"), "{name}");
        assert!(name.contains("[redact"), "{name}");
    }
}

#[cfg(test)]
mod exit_tests_r4 {
    use super::*;
    use crate::runtime::tests_exits_r3::*;
    #[tokio::test]
    async fn task_choice_producer_masks_title_before_cut() {
        let (_dir, _core, fake, shared) = rig();
        let mut v = view();
        v.title = format!("{}{}", "x".repeat(55), VALUE);
        let root = v.root.clone();
        let mut parent = v.clone();
        parent.id = root;
        parent.kind = theseus_protocol::work::WorkKind::Conversation;
        parent.session_id = Some("ses_exit".into());
        let id = v.id.clone();
        shared.tasks.snapshot(
            1,
            theseus_protocol::WorkWatchResult {
                views: vec![parent, v],
                position: 1,
                total: 1,
            },
        );
        let (tx, _rx) = mpsc::unbounded_channel();
        shared
            .routes
            .lock()
            .unwrap()
            .by_session
            .insert("ses_exit".into(), tx.clone());
        shared.task_choices(&interaction(), &tx, "").await;
        let replies = fake.replies();
        let name = &replies[0]
            .choices
            .iter()
            .find(|(_, value)| value == &id)
            .unwrap()
            .0;
        assert!(!name.contains("vau"), "{name}");
        assert!(name.contains("[red"), "{name}");
    }
}

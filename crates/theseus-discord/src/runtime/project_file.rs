//! `/project show`, `attach` and `detach` (issue 157): which project a conversation files its work under, seen and
//! changed from the owner's direct messages. This conversation unless he picks another; both options complete as he
//! types. The core judges who changes it (`rpc::project_attach`: him, in person) and says what came of it, in the
//! words the web and the terminal show.
//!
//! What is read here is his alone: every answer is ephemeral, and anywhere but his own direct messages the commands
//! say so and ask nothing, and the options complete to nothing.

use theseus_protocol::projects::{
    Filed, ProjectAttachParams, ProjectAttachResult, ProjectAttachmentsParams,
    ProjectAttachmentsResult, ProjectListParams, ProjectListResult,
};
use theseus_protocol::{error_code, method, DiscordOrigin};
use twilight_model::application::command::CommandOption;
use twilight_model::application::interaction::application_command::{
    CommandDataOption, CommandOptionValue,
};
use twilight_model::application::interaction::Interaction;
use twilight_util::builder::command::{StringBuilder, SubCommandBuilder};

use super::Shared;
use crate::rpc_client::CallError;

/// The three subcommands.
pub(super) const SUBS: [&str; 3] = ["show", "attach", "detach"];

const ONLY_HERE: &str =
    "Which project a conversation belongs to is shown and changed in your direct messages with me.";
/// The most choices Discord shows.
const CHOICES: usize = 25;

pub(super) fn options() -> [CommandOption; 3] {
    let other = || {
        StringBuilder::new("conversation", "Another conversation (default: this one)")
            .autocomplete(true)
    };
    let project = StringBuilder::new("project", "The project: pick one, or its id or title")
        .required(true)
        .autocomplete(true);
    [
        SubCommandBuilder::new(
            "show",
            "Which project this conversation files its work under",
        )
        .option(other())
        .build(),
        SubCommandBuilder::new(
            "attach",
            "File this conversation's work under a project from now on",
        )
        .option(project)
        .option(other())
        .build(),
        SubCommandBuilder::new("detach", "Take this conversation out of its project")
            .option(other())
            .build(),
    ]
}

/// What has been typed so far of the option in focus: its name and its text, in a group's subcommand too.
fn focused(options: &[CommandDataOption]) -> Option<(&str, &str)> {
    let inner = match &options.first()?.value {
        CommandOptionValue::SubCommand(inner) => inner,
        CommandOptionValue::SubCommandGroup(subs) => match &subs.first()?.value {
            CommandOptionValue::SubCommand(inner) => inner,
            _ => return None,
        },
        _ => return None,
    };
    inner.iter().find_map(|o| match &o.value {
        CommandOptionValue::Focused(t, _) => Some((o.name.as_str(), t.as_str())),
        _ => None,
    })
}

/// The choices whose name holds what was typed, case aside.
pub(super) fn matching(all: Vec<(String, String)>, typed: &str) -> Vec<(String, String)> {
    let want = typed.trim().to_lowercase();
    all.into_iter()
        .filter(|(name, _)| name.to_lowercase().contains(&want))
        .take(CHOICES)
        .collect()
}

/// A conversation as a choice: its name first, then where it is and its project.
fn choice(a: &Filed) -> (String, String) {
    let under = (a.project.as_ref()).map_or(String::new(), |p| format!(" · {}", p.said()));
    let shown = Filed {
        title: crate::render::clip(&a.title, 48),
        ..a.clone()
    };
    (format!("{}{under}", shown.named()), a.session.clone())
}

/// A refusal as he reads it: the core's own reason, and that nothing changed.
pub(super) fn refused(e: &CallError) -> String {
    let why = e.data.get("why").and_then(serde_json::Value::as_str);
    match (e.code, why) {
        (error_code::REFUSED, Some(why)) => format!("🔐 {why}. Nothing changed."),
        (error_code::REFUSED, None) => format!("⚠️ {}", e.message),
        _ => format!("⚠️ {} Nothing changed.", sentence(&e.message)),
    }
}

fn sentence(s: &str) -> String {
    let s = s.trim_end();
    if s.ends_with(['.', '!', '?']) {
        s.to_string()
    } else {
        format!("{s}.")
    }
}

fn shown(a: &Filed) -> String {
    let next = match &a.project {
        Some(_) => "`/project detach` takes it out, `/project attach` moves it.",
        None => "`/project attach` files its work under a project.",
    };
    format!("**{}**\n{}\n-# {next}", a.title, a.line())
}

impl Shared {
    /// Whether `i` came from the owner's own direct messages.
    pub(super) fn in_his_dm(&self, d: Option<&DiscordOrigin>) -> bool {
        d.is_some_and(|d| {
            d.guild_id.is_none() && self.is_private(&super::project_trust::typed_in(d))
        })
    }

    async fn attachments(&self, session: Option<String>) -> Result<Vec<Filed>, CallError> {
        let p = ProjectAttachmentsParams { session };
        let r: ProjectAttachmentsResult = self.rpc.call(method::PROJECT_ATTACHMENTS, p).await?;
        Ok(r.conversations)
    }

    /// The choices of the option he is typing.
    pub(super) async fn project_choices(
        &self,
        i: &Interaction,
        options: &[CommandDataOption],
        discord: Option<&DiscordOrigin>,
    ) {
        let mut pairs = Vec::new();
        if let Some((name, typed)) = focused(options).filter(|_| self.in_his_dm(discord)) {
            let all: Result<Vec<_>, CallError> = match name {
                "project" => self
                    .rpc
                    .call::<_, ProjectListResult>(
                        method::PROJECT_LIST,
                        ProjectListParams::default(),
                    )
                    .await
                    .map(|r| r.projects.into_iter().map(|p| (p.title, p.id)).collect()),
                "task" | "ended" | "to" | "in" | "before" | "after" | "waits_for" => {
                    self.plan_choices(name).await
                }
                "run" => self.plan_takers(discord).await,
                _ => (self.attachments(None).await).map(|l| l.iter().map(choice).collect()),
            };
            match all {
                Ok(all) => pairs = matching(all, typed),
                Err(e) => self.board.error("project choices", None, e),
            }
        }
        self.autocomplete(i, pairs).await;
    }

    /// `/project show|attach|detach`: what he is told.
    pub(super) async fn project_file_said(
        &self,
        i: &Interaction,
        (sub, args): (&str, &[(&str, String)]),
        who: &str,
        discord: Option<DiscordOrigin>,
    ) -> String {
        if !self.in_his_dm(discord.as_ref()) {
            return ONLY_HERE.into();
        }
        let get = |k: &str| {
            (args.iter().find(|(n, _)| *n == k))
                .map(|(_, v)| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let Some(session) = get("conversation").or_else(|| self.place_session(i)) else {
            return "This conversation has not begun yet: say something first, or pick another with `conversation:`."
                .into();
        };
        let seen = match self.attachments(Some(session)).await {
            Ok(l) => l.into_iter().next(),
            Err(e) => return refused(&e),
        };
        let Some(seen) = seen else {
            return "⚠️ That conversation was not found.".into();
        };
        if sub == "show" {
            return shown(&seen);
        }
        let p = ProjectAttachParams {
            session: seen.session.clone(),
            turns: vec![],
            project: (sub == "attach").then(|| get("project").unwrap_or_default()),
            was: Some(seen.seen()),
            author: Some(who.to_string()),
            discord,
        };
        match self
            .rpc
            .call::<_, ProjectAttachResult>(method::PROJECT_ATTACH, p)
            .await
        {
            Ok(r) => format!("✅ {}", r.said),
            Err(e) => refused(&e),
        }
    }
}

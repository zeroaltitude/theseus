//! The buttons under a pursuit's lines and its budget's notice (issue 73, build 304): Pause, Go on and Stop. They hold the
//! task's execution id, so they work after a restart. A press is `task.pause` or `task.resume` as the presser, from where he
//! pressed, which the core judges; Stop asks once more first, as the board's Stop does. Every press is answered to the
//! presser in one line, a refused one and one that changed nothing too, and the buttons follow what the task does then.

use serde_json::Value;
use theseus_protocol::task_pause::{TaskPauseParams, TaskPauseResult};
use theseus_protocol::{method, DiscordOrigin};
use twilight_model::application::interaction::Interaction;
use twilight_model::channel::message::component::{ActionRow, Button, ButtonStyle, Component};
use twilight_model::http::interaction::InteractionResponseType;

use super::task_react::{unchanged, NOT_LISTED, NOT_READ, READ_WITHIN};
use super::Shared;

/// `pursuit:<control>:<execution>`.
const PREFIX: &str = "pursuit:";

/// The Go on that answers the question a line asks: pressed once, and the line's buttons go.
pub(crate) const ANSWER: &str = "answer";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    Pause,
    /// Go on from a pause.
    Go,
    /// Go on, as the answer to what it waits for.
    Answer,
    Stop,
}

/// Each control: its name in a post's body and an id, what it does, and its button.
const CONTROLS: [(&str, Verb, &str, ButtonStyle); 4] = [
    ("pause", Verb::Pause, "Pause", ButtonStyle::Secondary),
    ("go", Verb::Go, "Go on", ButtonStyle::Primary),
    (ANSWER, Verb::Answer, "Go on", ButtonStyle::Primary),
    ("stop", Verb::Stop, "Stop", ButtonStyle::Danger),
];

/// The controls a line's body names; none in one written before build 304.
pub(crate) fn shown(body: &Value) -> Vec<String> {
    (body["buttons"].as_array().into_iter().flatten())
        .filter_map(|b| b.as_str())
        .filter(|b| CONTROLS.iter().any(|(name, ..)| name == b))
        .map(str::to_string)
        .collect()
}

/// The row of `shown`'s controls for `execution`; none for a name that is no control.
pub(crate) fn buttons<S: AsRef<str>>(execution: &str, shown: &[S]) -> Vec<Component> {
    let components: Vec<Component> = shown
        .iter()
        .filter_map(|s| CONTROLS.iter().find(|(name, ..)| *name == s.as_ref()))
        .map(|(name, _, label, style)| {
            Component::Button(Button {
                id: None,
                custom_id: Some(format!("{PREFIX}{name}:{execution}")),
                disabled: false,
                emoji: None,
                label: Some((*label).into()),
                style: *style,
                url: None,
                sku_id: None,
            })
        })
        .collect();
    match components.is_empty() {
        true => vec![],
        false => vec![Component::ActionRow(ActionRow {
            id: None,
            components,
        })],
    }
}

/// The two answers of a budget question that a raise answers (build 306), in the words of its card: the ids are any
/// question's (`confirm:`), so a press is answered as any card's.
pub(crate) fn go_on_buttons(question: &str, task: bool) -> Vec<Component> {
    let no = if task { "Stop" } else { "Decline" };
    vec![Component::ActionRow(ActionRow {
        id: None,
        components: vec![
            super::confirm_button(question, "approve", "Go on", ButtonStyle::Primary),
            super::confirm_button(question, "decline", no, ButtonStyle::Danger),
        ],
    })]
}

pub(crate) fn parse(custom_id: &str) -> Option<(Verb, String)> {
    let (name, id) = custom_id.strip_prefix(PREFIX)?.split_once(':')?;
    let (_, verb, ..) = CONTROLS.iter().find(|(n, ..)| *n == name)?;
    let ok = id.starts_with("exe_")
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then(|| (*verb, id.to_string()))
}

impl Shared {
    pub(super) async fn pursuit_press(
        &self,
        i: &Interaction,
        verb: Verb,
        task: &str,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) {
        self.respond(
            i,
            InteractionResponseType::DeferredChannelMessageWithSource,
            None,
            true,
        )
        .await;
        let ended = (self.core.kernel.execution(task).ok().flatten())
            .is_some_and(|e| e.state.is_terminal());
        let line = match (ended, verb) {
            (true, _) => {
                self.with_buttons(i, &[]).await;
                "It has ended already, so nothing was done.".to_string()
            }
            (false, Verb::Stop) => self.stop_pressed(i, task).await,
            (false, _) => self.hold_pressed(i, verb, task, who, discord).await,
        };
        self.followup(i, &line).await;
    }

    /// Stop: the board's own question, under the line; its Yes stops the task.
    async fn stop_pressed(&self, i: &Interaction, task: &str) -> String {
        if !self.tasks_known_within(READ_WITHIN).await {
            return NOT_READ.into();
        }
        let Some(v) = self.tasks.view(task) else {
            return NOT_LISTED.into();
        };
        let Some(m) = &i.message else {
            return "⚠️ Discord did not say which message that was, so nothing was done.".into();
        };
        match self.ask_stop(m.channel_id.get(), m.id.get(), &v).await {
            Ok(_) => "Sure? Press Stop once more, just below.".into(),
            Err(words) => words,
        }
    }

    /// Pause and Go on.
    async fn hold_pressed(
        &self,
        i: &Interaction,
        verb: Verb,
        task: &str,
        who: &str,
        discord: Option<DiscordOrigin>,
    ) -> String {
        let pause = verb == Verb::Pause;
        let m = match pause {
            true => method::TASK_PAUSE,
            false => method::TASK_RESUME,
        };
        let p = TaskPauseParams {
            task: task.to_string(),
            author: Some(who.to_string()),
            discord,
        };
        let done = self.rpc.call::<_, TaskPauseResult>(m, p).await;
        let r = match done {
            Ok(r) => r,
            Err(e) if e.code == theseus_protocol::error_code::REFUSED => {
                let short = theseus_core::task::short(task);
                let verb = if pause { "pause" } else { "resume" };
                return format!(
                    "🔐 That did not count: {}. From your own terminal: `theseus task {verb} {short}`.",
                    e.message
                );
            }
            Err(e) => return format!("⚠️ {}", e.message),
        };
        let next: &[&str] = match verb {
            Verb::Pause => &["go", "stop"],
            Verb::Go => &["pause", "stop"],
            Verb::Answer | Verb::Stop => &[],
        };
        self.with_buttons(i, &buttons(task, next)).await;
        if !r.changed {
            return unchanged(pause);
        }
        self.flip_controls(task, r.paused).await;
        match pause {
            _ if r.said.is_some() => r.said.unwrap_or_default(),
            true => "Paused: it stops at its next step, until you let it go on.".into(),
            false => "It goes on.".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Every control the core names on a line has its button here, and each button's id reads back as its press.
    #[test]
    fn every_control_a_line_names_is_a_button_that_reads_back() {
        use theseus_core::pursuit::Line;
        for l in [Line::Opened { asks: false }, Line::Waits("Go on, or stop?")] {
            let named = l.controls();
            assert_eq!(shown(&json!({"buttons": named})), named);
            let row = buttons("exe_reef", named);
            let Component::ActionRow(r) = &row[0] else {
                panic!("a row")
            };
            assert_eq!(r.components.len(), named.len());
            for (c, name) in r.components.iter().zip(named) {
                let Component::Button(b) = c else {
                    panic!("a button")
                };
                let (verb, id) = parse(b.custom_id.as_deref().unwrap()).unwrap();
                assert_eq!(id, "exe_reef");
                assert!(CONTROLS.iter().any(|(n, v, ..)| n == name && *v == verb));
            }
        }
        assert!(shown(&json!({"kind": "notice"})).is_empty());
        assert!(buttons("exe_reef", &["dance"]).is_empty());
        for bad in [
            "pursuit:go:ses_a",
            "pursuit:dance:exe_a",
            "pursuit:go",
            "x:go:exe_a",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}

//! The buttons under a failed task's report (issue 163): **Try again**, with more money where its budget is what stopped it, and
//! **Let it go**. They carry the task's execution id, so they work after a restart; each press is one call as the presser, from
//! where he pressed (`task.retry`, `execution.dismiss`), which the core judges. A counted press takes the buttons away.

use serde_json::Value;
use theseus_protocol::{method, DiscordOrigin, TaskRetryParams, TaskRetryResult};
use twilight_model::application::interaction::Interaction;
use twilight_model::channel::message::component::{ActionRow, Button, ButtonStyle, Component};
use twilight_model::http::interaction::InteractionResponseType;

use super::Shared;

/// `ftask:again:<dollars, 0 for what it had>:<execution>`, `ftask:drop:<execution>`.
const PREFIX: &str = "ftask:";

/// What a report's body offers: the failed task's execution, and the dollars to try it again with (0: what it had).
pub(crate) fn offer(body: &Value) -> Option<(String, u64)> {
    let failed = body["kind"] == "report" && body["outcome"] == "failed";
    let id = body["execution_id"].as_str().filter(|id| ok(id))?;
    failed.then(|| (id.to_string(), body["more_usd"].as_u64().unwrap_or(0)))
}

pub(crate) fn buttons(execution: &str, more_usd: u64) -> Vec<Component> {
    let button = |id: String, label: String, style| {
        Component::Button(Button {
            id: None,
            custom_id: Some(id),
            disabled: false,
            emoji: None,
            label: Some(label),
            style,
            url: None,
            sku_id: None,
        })
    };
    let again = match more_usd {
        0 => "Try again".to_string(),
        n => format!("Try again with ${n}"),
    };
    vec![Component::ActionRow(ActionRow {
        id: None,
        components: vec![
            button(
                format!("{PREFIX}again:{more_usd}:{execution}"),
                again,
                ButtonStyle::Primary,
            ),
            button(
                format!("{PREFIX}drop:{execution}"),
                "Let it go".into(),
                ButtonStyle::Secondary,
            ),
        ],
    })]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Press {
    Again(String, u64),
    Drop(String),
}

fn ok(id: &str) -> bool {
    id.starts_with("exe_")
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) fn parse(custom_id: &str) -> Option<Press> {
    let rest = custom_id.strip_prefix(PREFIX)?;
    if let Some(id) = rest.strip_prefix("drop:").filter(|id| ok(id)) {
        return Some(Press::Drop(id.into()));
    }
    let (usd, id) = rest.strip_prefix("again:")?.split_once(':')?;
    ok(id).then_some(Press::Again(id.into(), usd.parse().ok()?))
}

impl Shared {
    pub(super) async fn failed_task_press(
        &self,
        i: &Interaction,
        press: Press,
        discord: Option<DiscordOrigin>,
    ) {
        self.respond(
            i,
            InteractionResponseType::DeferredChannelMessageWithSource,
            None,
            true,
        )
        .await;
        let done = match press {
            Press::Drop(id) => {
                let p = theseus_protocol::ExecutionDismissParams {
                    execution_id: id,
                    discord,
                };
                (self.rpc)
                    .call::<_, theseus_protocol::ExecutionDismissResult>(
                        method::EXECUTION_DISMISS,
                        p,
                    )
                    .await
                    .map(|_| "✓ Let go: it stops needing you, and its record stays.".to_string())
            }
            Press::Again(id, usd) => {
                let p = TaskRetryParams {
                    execution_id: id,
                    note: None,
                    limit_usd: (usd > 0).then_some(usd as f64),
                    discord,
                };
                (self.rpc)
                    .call::<_, TaskRetryResult>(method::TASK_RETRY, p)
                    .await
                    .map(|r| format!("↻ Started again with ${:.2}.", r.limit_usd))
            }
        };
        let line = match done {
            Ok(line) => {
                self.without_buttons(i).await;
                line
            }
            Err(e) if e.code == theseus_protocol::error_code::REFUSED => {
                format!("🔐 That did not count: {}.", e.message)
            }
            Err(e) => format!("⚠️ {}", e.message),
        };
        self.followup(i, &line).await;
    }

    /// The pressed message as it is, its buttons gone.
    async fn without_buttons(&self, i: &Interaction) {
        self.with_buttons(i, &[]).await;
    }

    /// The pressed message as it is, with `buttons` in the place of its own.
    pub(super) async fn with_buttons(&self, i: &Interaction, buttons: &[Component]) {
        let Some(m) = &i.message else { return };
        let edit = self
            .http
            .update_message(m.channel_id, m.id)
            .components(Some(buttons));
        if let Err(e) = edit.await {
            tracing::warn!(error = %e, "a pressed message's buttons were not changed");
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_failed_tasks_buttons_say_what_they_do_and_parse_back() {
        let body = json!({"kind": "report", "outcome": "failed", "execution_id": "exe_reef", "more_usd": 3});
        assert_eq!(offer(&body), Some(("exe_reef".into(), 3)));
        let done = json!({"kind": "report", "outcome": "complete", "execution_id": "exe_reef"});
        assert_eq!(offer(&done), None);
        let labels = |usd| -> Vec<(String, String)> {
            let Component::ActionRow(r) = &buttons("exe_reef", usd)[0] else {
                panic!("a row")
            };
            (r.components.iter())
                .map(|c| match c {
                    Component::Button(b) => {
                        (b.label.clone().unwrap(), b.custom_id.clone().unwrap())
                    }
                    _ => panic!("a button"),
                })
                .collect()
        };
        let three = labels(3);
        assert_eq!(three[0].0, "Try again with $3");
        assert_eq!(labels(0)[0].0, "Try again");
        assert_eq!(three[1].0, "Let it go");
        assert_eq!(parse(&three[0].1), Some(Press::Again("exe_reef".into(), 3)));
        assert_eq!(parse(&three[1].1), Some(Press::Drop("exe_reef".into())));
        for bad in [
            "ftask:again:3",
            "ftask:again:x:exe_a",
            "ftask:drop:ses_a",
            "ftask:",
            "x:drop:exe_a",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}

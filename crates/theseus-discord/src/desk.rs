//! A Theseus with no Discord, on purpose (`[discord] enabled = false`): what goes to the owner's direct messages elsewhere is told
//! here, in a conversation of its own, **Notices**, which the terminal and the page show ([`Core::tell_here`]), and each surface
//! that is open is told of it at once.
//!
//! It takes the same posts from the same outbox as the binding's operator lane, in order and each once, and words them with the
//! same words. What a button would do there is a command here, which the note names ([`how`]). A question needs no note: each
//! surface asks it itself, and so does what belongs to a conversation that shows it. Whatever it is, no post is left waiting for a
//! Discord that is not there.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_core::outbox::{announces, body_of, kind_of, target_of, KEPT_KEY, OPERATOR_TARGET};
use theseus_core::Core;
use theseus_kernel::{Action, Outcome};
use theseus_protocol::outbox::Receipt;

use crate::render;

/// Until the daemon stops.
pub(crate) async fn run(core: Arc<Core>) {
    let mut changed = core.outbox.subscribe();
    while !core.outbox.stopping() {
        changed.borrow_and_update();
        let c = core.clone();
        let told = tokio::task::spawn_blocking(move || pass(&c)).await;
        // Something waits for a turn of Notices to end, or could not be written.
        let waits = !matches!(told, Ok(true));
        tokio::select! {
            () = core.outbox.stopped() => return,
            _ = changed.changed() => {}
            () = tokio::time::sleep(Duration::from_secs(1)), if waits => {}
        }
    }
}

/// Every post that is open, told and settled. False when one still waits.
fn pass(core: &Core) -> bool {
    let targets = core.outbox.open_targets();
    for target in targets.iter().filter(|t| t.starts_with("discord:")) {
        for a in core.outbox.open_for(target) {
            match tell(core, &a) {
                Ok(true) => {}
                Ok(false) => return false,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), post = %a.correlation_id, "a notice was not told here; it is tried again");
                    return false;
                }
            }
        }
    }
    true
}

fn tell(core: &Core, a: &Action) -> anyhow::Result<bool> {
    let mut body = body_of(a).clone();
    render::leaving::json(&core.exits, &mut body);
    let id = &a.correlation_id;
    let (receipt, said) = match words(core, a, &body) {
        Some(text) => {
            // A reminder has pinged as itself when it fired.
            let quiet = body["silent"] == true
                || body["quiet"] == true
                || announces(&body)
                || kind_of(a) == "reminder";
            let kept = body[KEPT_KEY].as_str().unwrap_or(&text);
            if !core.tell_here_keeping(id, &text, kept, !quiet)? {
                return Ok(false);
            }
            (Receipt::Posted, json!({"place": "notices"}))
        }
        None => (
            Receipt::NeverPosted,
            json!({"nothing": "the terminal and the page show it themselves"}),
        ),
    };
    core.outbox.dispatch(id)?;
    (core.outbox).settle(id, Outcome::Succeeded, receipt, None, said, "notices")?;
    Ok(true)
}

/// What a post says here, with the command for what its buttons would do; None for one that every surface shows by itself.
fn words(core: &Core, a: &Action, body: &Value) -> Option<String> {
    let text = || body["text"].as_str().map(str::to_string);
    let said = match kind_of(a) {
        // Questions: asked on each surface (`confirm.list`), and how they closed is seen there.
        "card" | "settle" | "needs_you" | "jev_labeled" => None,
        // A conversation's own, which its transcript has.
        "reply" | "his_words" | "answer" | "subagent" | "offer" | "glide" | "hands"
        | "content_label" | "content_flag" | "refusal" => None,
        "restarted" => {
            let tables = body["tables"].as_array().into_iter().flatten();
            let tables: Vec<String> = tables
                .filter_map(|t| t.as_str().map(str::to_string))
                .collect();
            Some(render::restarted(
                body["at_unix_ms"].as_u64().unwrap_or(0),
                &tables,
            ))
        }
        "disk" => Some(crate::diskwords::disk_note(body)),
        "mcp_changed" | "mcp_prompt_changed" => Some(crate::courier::mcp_note(body)),
        "jev_notice" => Some(crate::runtime::jev_notice_text(body)),
        "failed" => Some(render::failed(
            body["class"].as_str().unwrap_or("error"),
            body["error"].as_str().unwrap_or(""),
            body["then"].as_str(),
            body["turns"].as_u64().unwrap_or(1),
        )),
        // A task's or a routine's report: whose it is and how it ended, its last words whole, which the post names, and its cost.
        "report" => {
            let said = (body["node"].as_str())
                .and_then(|n| core.outbox.said(n))
                .map(|s| core.exits.text(&s).0.into_owned())
                .or_else(text);
            let card = render::report(body, None, 0, None);
            let (head, facts) = card.rsplit_once('\n').unwrap_or((&card, ""));
            let said = said.unwrap_or_default();
            Some(format!("{head}\n\n{said}\n\n{facts}").replace("\n\n\n\n", "\n\n"))
        }
        // A card that is nothing but its button: the command is all there is to say.
        "mcp_sign_in" | "google_sign_in" | "aws_alerts" => Some(String::new()),
        // Of a place that is no more, and no word for him.
        _ if target_of(a) != OPERATOR_TARGET && body["reply_to"].is_string() => None,
        _ => text(),
    }?;
    // Discord's small print is a plain line here.
    let said = said.replace("\n-# ", "\n");
    let said = said.trim_start_matches("-# ").trim();
    let how = how(kind_of(a), body, &a.correlation_id).unwrap_or_default();
    let all = format!("{said}\n\n{how}").trim().to_string();
    (!all.is_empty()).then_some(all)
}

/// What a press would do there, as the owner does it in a terminal.
fn how(kind: &str, body: &Value, post: &str) -> Option<String> {
    let of = |v: &Value| v.as_str().unwrap_or_default().to_string();
    Some(match kind {
        "told" => format!("To undo it: `theseus told undo {post}`"),
        "reminder" if of(&body["purpose"]).starts_with("routine_") => {
            "`theseus routine` lists them, to run it again, to pause it or to change it".into()
        }
        "reminder" => {
            let id = of(&body["wake_id"]);
            format!("`theseus answer {id} done`, or `theseus answer {id} snooze`")
        }
        "jev_notice" => {
            let id = of(&body["judgment"]);
            format!("Right or wrong? `theseus judge label {id} right`, or `wrong`")
        }
        "card_question" => {
            let id = of(&body["card"]["id"]);
            format!("`theseus card keep {id}`, `edit` or `decline` answers it")
        }
        "proposal_card" => "`theseus ontology proposals` lists it, to accept or to reject".into(),
        "onto_card" => {
            let write = crate::runtime::onto_write(body)?;
            format!("To take it back: `theseus ontology undo {write}`")
        }
        "defcon" => "`theseus defcon ack` acknowledges it".into(),
        "persona_soul" => format!("`theseus persona soul {}`", of(&body["persona"])),
        "mcp_sign_in" => {
            let server = of(&body["server"]);
            format!("To sign in to the MCP server {server}: `theseus mcp login {server}`, in your own terminal")
        }
        "google_sign_in" => "To connect Google: `theseus google auth`, in your own terminal".into(),
        "aws_alerts" => {
            "To confirm the AWS alerts: `theseus aws confirm-alerts`, in your own terminal".into()
        }
        _ => return None,
    })
}

#[cfg(test)]
#[path = "tests_desk.rs"]
mod tests;

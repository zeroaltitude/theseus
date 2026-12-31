//! A subagent's answer in the place (issue 28): another profile's words, posted as Theseus (the
//! bot every reply comes from), with a footer that names the model that answered and says it is a
//! subagent's. A child of `courier`.
//!
//! It is an outbox post (`kind: "subagent"`), so it is delivered once, in order with the turn's
//! other posts: the turn staged it before its reply, and the lane sends a target's posts in the
//! order they were written. In a thread's turn spoken in the owner's DM it carries the thread's
//! tag, as the reply does.

use serde_json::{json, Value};
use theseus_protocol::beside::BesideFooter;
use theseus_protocol::SubagentAnswer;

use super::{render, Buttons, Event, Lane, Plan, SendErr, Write};

impl Lane {
    /// The post's writes: the answer's parts under the call's keys.
    async fn subagent_post(&mut self, body: &Value) -> Result<Plan, SendErr> {
        let channel = self.place_channel().await?;
        let answer: SubagentAnswer = serde_json::from_value(body["answer"].clone())
            .map_err(|e| SendErr::refused(format!("a subagent post without its answer: {e}")))?;
        let parts = render::subagent_parts_ended(&answer, body["turn_ended"].as_str());
        let ping = self.pings(Event::ReplyPart);
        let writes = parts
            .into_iter()
            .map(|(key, content)| {
                // The live message of the same key (made when the call settled) is final now.
                self.seal(&key);
                Write {
                    key,
                    channel,
                    content,
                    buttons: Buttons::Keep,
                    reply_to: None,
                    message: None,
                    mentions: vec![],
                    ping,
                }
            })
            .collect();
        Ok(Plan {
            writes,
            extra: json!({"subagent": answer.call}),
        })
    }

    /// A post beside a turn's reply, by its kind.
    pub(super) async fn beside_post(
        &mut self,
        kind: &str,
        body: &Value,
        corr: &str,
    ) -> Result<Plan, SendErr> {
        match kind {
            "answer" => self.answer_post(body, corr).await,
            _ => self.subagent_post(body).await,
        }
    }

    /// An answer to a message sent into a running turn (build 314, `kind: "answer"`): a reply of its own to that message,
    /// beside the turn's, with a footer of its own.
    async fn answer_post(&mut self, body: &Value, corr: &str) -> Result<Plan, SendErr> {
        let channel = self.place_channel().await?;
        // None from a daemon before it: the words alone, as they were.
        let footer: Option<BesideFooter> = serde_json::from_value(body["footer"].clone()).ok();
        let text = body["text"].as_str().unwrap_or("");
        let parts = render::beside_parts(&format!("answer:{corr}"), text, footer.as_ref());
        let ping = self.pings(Event::ReplyPart);
        let mut reply_to = body["reply_to"].as_str().and_then(|s| s.parse().ok());
        let writes = parts
            .into_iter()
            .map(|(key, content)| Write {
                key,
                channel,
                content,
                buttons: Buttons::Keep,
                reply_to: reply_to.take(),
                message: None,
                mentions: vec![],
                ping,
            })
            .collect();
        Ok(Plan {
            writes,
            extra: json!({}),
        })
    }
}

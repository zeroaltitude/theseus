//! A continuation's reply may be the first the lane hears of a job's end:
//! the live event was lost while Discord and its place were down. Repair only
//! an existing closed fold, on the lane that posted it. No create or re-open.

use std::collections::BTreeMap;

use theseus_core::fact::Fact;
use theseus_core::node::Body;
use theseus_core::outbox::{body_of, target_of};
use theseus_core::stub::Kind;
use theseus_kernel::Action;
use twilight_model::channel::message::Component;

use super::{Buttons, Id, Lane, SendErr};
use crate::bindings::Steps;
use crate::render::{fold, process::Shown, Renderer};

impl Lane {
    pub(super) async fn reply_in_place(
        &mut self,
        body: &serde_json::Value,
    ) -> Result<super::Plan, SendErr> {
        let channel = self.place_channel().await?;
        Ok(self.reply(body, channel))
    }

    fn shows_fold(&self, session: &str) -> bool {
        let Some(place) = self.target.strip_prefix("discord:") else {
            return false;
        };
        let bits = self.shared.place_bits.get(place);
        bits.steps == Steps::Folded
            && bits.show_tools
            && self
                .shared
                .core
                .outbox
                .place_session(place)
                .ok()
                .flatten()
                .as_deref()
                == Some(session)
    }

    /// Only correlated late ends *in this reply's own turn* may change a
    /// pre-restart turn's tally. Do not send any op the reconstruction made.
    fn fold_changes(&self, session: &str, turn: &str) -> Vec<(String, String, String)> {
        let Ok(history) = self.shared.core.store.transcript(session) else {
            return vec![];
        };
        let mut ends = Vec::new();
        for (i, (_, n)) in history
            .iter()
            .enumerate()
            .filter(|(_, (_, n))| n.turn_id.as_deref() == Some(turn) && n.kind == Kind::ToolResult)
        {
            if matches!(&n.body, Body::ToolResult {late: true, correlation_id: Some(c), ..} if !c.is_empty())
                && n.session_id == session
            {
                let fact = theseus_core::fact::tool::ToolEnded {
                    session_id: session,
                    turn_id: turn,
                    node: n,
                };
                if let Some(e) = fact.event() {
                    ends.push((i, e));
                }
            }
        }
        let Some((first, _)) = ends.first() else {
            return vec![];
        };
        // Budget hydration independently of how long the session has lived.
        // A truncated turn cannot certify the old tally: skip it entirely.
        let prefix = &history[..*first];
        let cut = prefix.len().saturating_sub(512);
        let older: std::collections::HashSet<_> = prefix[..cut]
            .iter()
            .filter_map(|(_, n)| n.turn_id.as_deref())
            .collect();
        let prior: Vec<_> = prefix[cut..]
            .iter()
            .filter(|(_, n)| {
                matches!(n.kind, Kind::ToolCall | Kind::ToolResult) && n.session_id == session
            })
            .map(|(p, n)| (*p, (**n).clone()))
            .collect();
        let mut r = Renderer::default().with_exits(self.shared.core.exits.clone());
        r.rebuild(&prior);
        let summary = |r: &Renderer, t: &str| {
            fold::line(
                r.tally(t).as_ref(),
                None,
                Shown {
                    tools: true,
                    thinking: false,
                },
            )
        };
        let before: BTreeMap<_, _> = prior
            .iter()
            .filter(|(_, n)| {
                n.created_at_ms < self.started_ms && matches!(n.body, Body::ToolCall { .. })
            })
            .filter_map(|(_, n)| n.turn_id.as_deref())
            .filter(|t| *t != turn && !older.contains(t))
            .map(|t| (t, summary(&r, t)))
            .collect();
        for (_, e) in ends {
            let _ = r.on_event(&e);
        }
        before
            .into_iter()
            .filter_map(|(t, old)| {
                let new = summary(&r, t);
                (old != new && old.contains(" in the background") && !new.is_empty())
                    .then(|| (t.to_owned(), old, new))
            })
            .collect()
    }

    /// Repair is optional: nobody's reply waits for a failed read or edit of
    /// an old message, even if only that one endpoint is down.
    pub(super) async fn try_original_fold(&mut self, a: &Action, channel: u64) {
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            self.repair_original_fold(a, channel),
        )
        .await;
    }

    async fn repair_original_fold(&mut self, a: &Action, channel: u64) -> Result<(), SendErr> {
        let body = body_of(a);
        let Some(turn) = body["turn_id"].as_str() else {
            return Ok(());
        };
        let session = &a.session_id;
        if body["result"]["continuation"] != true
            || target_of(a) != self.target
            || body["result"]["session_id"].as_str() != Some(session.as_str())
            || body["result"]["turn_id"].as_str() != Some(turn)
            || !self.shows_fold(session)
        {
            return Ok(());
        }
        for (origin, old, new) in self.fold_changes(session, turn) {
            let key = format!("{origin}{}", fold::SUFFIX);
            let at = match self.msgs.get(&key) {
                Some(at) => Some(*at),
                None => self.recall(&key).await,
            };
            let Some((c, m)) = at.filter(|(c, m)| *c == channel && *m != 0 && *c != 0) else {
                continue;
            };
            // GET and PATCH by id only. Never go through write's create-on-404.
            let read = self.shared.http.message(Id::new(c), Id::new(m)).await;
            let response = match read {
                Ok(r) => r,
                Err(e) => {
                    let err = SendErr::of(&e);
                    if err.away {
                        return Err(err);
                    }
                    continue;
                }
            };
            let Ok(msg) = response.model().await else {
                continue;
            };
            let show = format!("fold:o:0:{origin}");
            let closed = msg.components.iter().any(|row| matches!(row, Component::ActionRow(r) if r.components.iter().any(|b| matches!(b, Component::Button(b) if b.custom_id.as_deref() == Some(&show)))));
            if !closed
                || msg.content != old
                || !msg.author.bot
                || msg.webhook_id.is_some()
                || msg.id.get() != m
                || msg.channel_id.get() != c
            {
                continue;
            }
            // A lane can reach Discord before the gateway preamble learns our id.
            let bot = match self.shared.bot_id() {
                0 => match self.shared.http.current_user().await {
                    Ok(r) => r.model().await.ok().map_or(0, |me| me.id.get()),
                    Err(e) => {
                        let err = SendErr::of(&e);
                        if err.away {
                            return Err(err);
                        }
                        continue;
                    }
                },
                id => id,
            };
            if msg.author.id.get() != bot || !self.shows_fold(session) {
                continue;
            }
            let text = self.shared.core.exits.text(&new).0.into_owned();
            // Keep omits components entirely: no stale menu reconstructed, no
            // acting button lost, and no text from an argument or a result.
            if let Err(e) = self.edit(c, m, &text, &Buttons::Keep).await {
                if e.away {
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}

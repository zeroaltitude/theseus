//! The always-on channel (theseus-j7cje; §1.8.4): an open question reaches the
//! owner's phone. A question shows at once, silently, on every Theseus screen
//! and on the DM's board; if it is still open after `[notify]
//! escalate_after_secs` with no screen open (`Bus::interactive_watchers`), or
//! after `escalate_with_screen_secs` with one, the core posts one
//! **needs-you** to the owner's Home DM (outbox kind `needs_you`), which pings
//! while the pacer's window is open and is silent while it is closed: the
//! window paces the buzz, never the card, so a question always has its card
//! before it expires (theseus-27p6w).
//!
//! - **On the driver's tick, from the store's truth.** The questions are read
//!   as the expiry reads them (`Kernel::pending_confirms`, by the planned
//!   state), not from the push's board: the board is seeded by the first
//!   client that watches, and the case that matters most is the one with no
//!   client at all. A question is read whole (a transcript) only once it is
//!   due and has no post.
//! - **One post per question**, however long it waits, for any kind: an
//!   approval, a budget's, a layer-1 change, an `owner_ask`. The outbox index
//!   holds it (`Outbox::pinged`), rebuilt from the posts at a start, so a
//!   restart posts none again.
//! - **A card of Theseus's own is posted at once, screen or no screen**
//!   (`work::ask::card_at_once`: whether a change of its is published, what
//!   goes with that, and the install of its build), and always as a card by itself, whatever
//!   `dm_cards` says. A guarded one can be answered on that card and
//!   nowhere else, so no screen stands in for it; the others can be answered
//!   on a page too, and he looks for them on Discord all the same. All other
//!   questions have the wait above.
//! - **A question asked in a Discord place posts its card there at once**,
//!   pinging as it always has: it has a card (`Outbox::has_card`), and no
//!   second post is made for it.
//! - **Settled, no ping**: the post is indexed as the question's card, so
//!   whoever closes the question (`Core::card_closed`, or the heartbeat's
//!   `reconcile_cards` for a close no event said) writes the settle that
//!   edits it to how the question closed.
//! - **A question the owner prompted** (`Ask again` on an expired card,
//!   theseus-27p6w) is due at once and pings whatever the window says: the
//!   owner just asked for it.
//! - **Nothing without a DM**: with no DM bound for the owner there is no
//!   phone to ping, and nothing is written.

use serde_json::json;
use theseus_kernel::Action;
use theseus_protocol::term::words::cut_marked;
use theseus_protocol::work::ask::{card_at_once, held_tool};
use theseus_protocol::work::QuestionKind;
use theseus_protocol::ConfirmRequest;

use crate::rpc::Core;

mod plain;
mod words;

pub use plain::{card_clause, plain, rule_clause, what_of, Gloss};

/// The outbox post's kind.
pub const KIND: &str = "needs_you";

// Only the copy used for plain words is masked; the call remains executable.
fn mask_input(exits: &crate::exits::Exits, input: &mut serde_json::Value) {
    match input {
        serde_json::Value::String(s) => *s = exits.text(s).0.into_owned(),
        serde_json::Value::Array(a) => a.iter_mut().for_each(|v| mask_input(exits, v)),
        serde_json::Value::Object(o) => o.values_mut().for_each(|v| mask_input(exits, v)),
        _ => {}
    }
}

impl Core {
    /// Display words only. Never replace the stored or executable request.
    pub(crate) fn display_question(&self, req: &ConfirmRequest) -> ConfirmRequest {
        let mut display = req.clone();
        mask_input(&self.exits, &mut display.input);
        display.reason = self.exits.text(&display.reason).0.into_owned();
        display.resource = display
            .resource
            .as_ref()
            .map(|s| self.exits.text(s).0.into_owned());
        if let Some(c) = &mut display.change {
            for s in [&mut c.title, &mut c.field, &mut c.before, &mut c.after] {
                *s = self.exits.text(s).0.into_owned();
            }
        }
        if let Some(p) = &mut display.preview {
            p.body = self.exits.text(&p.body).0.into_owned();
        }
        display
    }

    /// The driver's tick for the questions that wait: escalate the ones that
    /// have waited long enough to the owner's DM, and remind those at half
    /// their life (the policy's rule 2). No timer, no read of history.
    pub fn tick_questions(&self) {
        let now = self.kernel.now_ms();
        self.escalate_questions(now);
        self.push.remind_questions(self, now);
    }

    /// Escalate at a given time (a test's). Returns how many questions it
    /// pinged for.
    pub fn escalate_questions(&self, now: u64) -> usize {
        let Ok(pending) = self.kernel.pending_confirms() else {
            return 0;
        };
        if pending.is_empty() || !self.runner.place_rule.owner_dm_bound() {
            return 0;
        }
        let wait = self.cfg.notify.wait_ms(self.bus.interactive_watchers() > 0);
        let ttl = self.kernel.config().confirm_ttl_ms;
        let due: Vec<Action> = pending
            .into_iter()
            .filter(|a| {
                // A question that expires now says so itself. A call's is
                // held past its life, never expired (theseus-v2dnc), so it
                // is carded however long it has waited: the daemon may have
                // been down, or the DM unbound, through its first life.
                let expires =
                    match a.tool == theseus_kernel::BUDGET_TOOL || crate::rpc::held_past_life(a) {
                        true => u64::MAX,
                        false => crate::ask::expiry_of(a, ttl),
                    };
                // A card of Theseus's own waits for no screen: a guarded one no screen could answer, and he looks for any of
                // them on Discord.
                (now >= a.planned_at_ms.saturating_add(wait)
                    || card_at_once(&a.tool)
                    || self.outbox.prompted.has(&a.session_id))
                    && now < expires
                    && !self.outbox.has_card(&a.correlation_id)
                    && !self.outbox.pinged(&a.correlation_id)
            })
            .collect();
        if due.is_empty() {
            return 0;
        }
        // The one pacing rule (`pacer.rs`) paces the buzz, never the card: a
        // due question posts on this tick, and the window decides only
        // whether the post pings (and takes the window) or is silent.
        let pace = 1000 * self.cfg.notify.unprompted_pace_secs;
        let prompted = due.iter().any(|a| self.outbox.prompted.has(&a.session_id));
        let loud = prompted || self.outbox.pacer.open(now, pace);
        let asks: Vec<(Action, ConfirmRequest)> = due
            .into_iter()
            .filter_map(|a| match self.whole_question(&a) {
                Ok(Some(req)) => Some((a, req)),
                Ok(None) => None,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), question = %a.correlation_id, "a question could not be read for its ping");
                    None
                }
            })
            .collect();
        if asks.is_empty() {
            return 0;
        }
        match self.post_needs_you(&asks, loud) {
            Ok(()) => {
                for (a, _) in &asks {
                    self.outbox.prompted.take(&a.session_id);
                }
                asks.len()
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "a ping for the questions that wait was not written");
                0
            }
        }
    }

    /// What a question wants, as its card says it (`words::words`): the line
    /// "Ask again" tells the session. None when its call is not in the record.
    pub(crate) fn what_of(&self, a: &Action) -> Option<String> {
        let rec = self
            .store
            .get_session::<crate::session::SessionRecord>(&a.session_id)
            .ok()??;
        let nodes = self.asking_nodes(&a.session_id, [a]).ok()?;
        let req = self.confirm_request(a, &rec, &nodes)?;
        let asked = crate::ask::input_of(a).map(|i| i.question);
        Some(words::words(asked, &req, &self.asker_name(&req)).1.what)
    }

    /// An approval's words, once, for every surface (theseus-cudar): who
    /// asks, what, the model's reason, the risk, and what Yes and No do. None
    /// for the other kinds, which have words of their own (`words::words`).
    pub(crate) fn plain_of(
        &self,
        req: &ConfirmRequest,
        nodes: &[(u64, crate::node::Node)],
    ) -> Option<theseus_protocol::PlainWords> {
        use crate::node::Body;
        if crate::rpc::answer::kind_of(req) != QuestionKind::Approval || req.tool.is_empty() {
            return None;
        }
        let model_why = nodes.iter().find_map(|(_, n)| match &n.body {
            Body::ToolCall {
                correlation_id: Some(c),
                assistant_node,
                ..
            } if *c == req.correlation_id => Some(assistant_node.clone()),
            _ => None,
        });
        let model_why = model_why.and_then(|id| {
            nodes.iter().find_map(|(_, n)| match &n.body {
                Body::AssistantMessage { blocks, .. } if n.id == id => {
                    plain::reason_line(&self.exits.text(&crate::provider::text_of(blocks)).0)
                }
                _ => None,
            })
        });
        let state = self.cfg.state_dir();
        let own_task = crate::rsi::own_tree::item_slug(&self.store, &req.session_id);
        Some(plain(
            req,
            &Gloss {
                state,
                who: self.asker_name(req),
                own_task,
                model_why,
            },
        ))
    }

    /// A question as the owner sees it; None when it closed meanwhile.
    fn whole_question(&self, a: &Action) -> anyhow::Result<Option<ConfirmRequest>> {
        Ok(self
            .pending_confirms(&a.session_id)?
            .into_iter()
            .find(|r| r.correlation_id == a.correlation_id))
    }

    /// The posts, each in a frame of its own (the tick's). With `[notify]
    /// dm_cards` on, every question is a card of its own (theseus-suvpe), and
    /// several that were due together are one header, which pings, and a card
    /// each, which post silently; off, one question's own post or the one
    /// post for the several, as before. With `loud` false (the pacer's window
    /// is closed) every post is silent, so none takes the window.
    fn post_needs_you(&self, asks: &[(Action, ConfirmRequest)], loud: bool) -> anyhow::Result<()> {
        let display: Vec<_> = asks
            .iter()
            .map(|(a, req)| {
                // Only this temporary display copy changes; never store or execute it.
                let mut display = a.clone();
                if let Some(p) = &mut display.proposal {
                    mask_input(&self.exits, &mut p.args);
                }
                (display, self.display_question(req))
            })
            .collect();
        let named: Vec<(&Action, &ConfirmRequest, String)> = display
            .iter()
            .map(|(a, req)| {
                (
                    a,
                    req,
                    self.exits.text(&self.asker_name(req)).0.into_owned(),
                )
            })
            .collect();
        // A card of Theseus's own is always that card, by itself: in a post for several it would have no button of its own, with
        // `dm_cards` off none at all, and a stop between the header and the cards would leave it told of and never posted.
        let (alone, named): (Vec<_>, Vec<_>) =
            (named.into_iter()).partition(|(a, _, _)| card_at_once(&a.tool));
        let mut bodies: Vec<_> = (alone.iter())
            .map(|(a, req, who)| card_body(a, req, who, None))
            .collect();
        bodies.extend(match (self.cfg.notify.dm_cards, named.as_slice()) {
            (_, []) => vec![],
            (true, [(a, req, who)]) => vec![card_body(a, req, who, None)],
            (true, many) => {
                let mut v = vec![header_body(many)];
                v.extend(many.iter().enumerate().map(|(i, (a, req, who))| {
                    let mut b = card_body(a, req, who, Some((i + 1, many.len())));
                    b["silent"] = json!(true);
                    b
                }));
                v
            }
            (false, [(a, req, who)]) => vec![body_of(a, req, who)],
            (false, many) => vec![batch_body_of(many)],
        });
        // One of them pings, as one post for the several did.
        if !alone.is_empty() {
            for body in bodies.iter_mut().skip(1) {
                body["silent"] = json!(true);
            }
        }
        for mut body in bodies {
            if !loud {
                body["silent"] = json!(true);
            }
            let (post, frame) = self.outbox.stage_to_operator(None, body)?;
            self.store.append(&frame)?;
            self.outbox.posted(&post);
        }
        Ok(())
    }

    /// Who asks: a self task as "Theseus's self-repair: <the backlog item's
    /// title>", any other task by its own record's title, else its short id,
    /// else the conversation's title (theseus-suvpe).
    pub(crate) fn asker_name(&self, req: &ConfirmRequest) -> String {
        if req.task.is_some() {
            let own = crate::task_graph::all(&self.store).ok().and_then(|all| {
                all.into_iter()
                    .find(|t| t.session.as_deref() == Some(req.session_id.as_str()))
            });
            if let Some(t) = own.filter(|t| !t.title.trim().is_empty()) {
                return match t.origin.principal == crate::rsi::SELF_PRINCIPAL {
                    true => format!(
                        "Theseus's self-repair: {}",
                        crate::rsi::backlog::plain_title(&t.title)
                    ),
                    false => t.title,
                };
            }
        }
        if let Some(t) = &req.task {
            return t
                .title
                .clone()
                .unwrap_or_else(|| format!("task {}", t.short));
        }
        self.store
            .get_session::<crate::session::SessionRecord>(&req.session_id)
            .ok()
            .flatten()
            .and_then(|r| r.title)
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "Theseus".to_string())
    }
}

/// The last eight characters of a question's id, which `theseus answer` takes.
fn short_id(corr: &str) -> String {
    // plain cut: a question id's last eight characters
    let mut tail: Vec<char> = corr.chars().rev().take(8).collect();
    tail.reverse();
    tail.into_iter().collect()
}

/// One question as its own card's post (theseus-suvpe): the words, from the
/// request's structured fields, under `card`; `text` is the same in plain
/// words for anything that shows the post as it is, with how to answer it.
pub fn card_body(
    a: &Action,
    req: &ConfirmRequest,
    who: &str,
    nth: Option<(usize, usize)>,
) -> serde_json::Value {
    let (kind, w) = words::words(crate::ask::input_of(a).map(|i| i.question), req, who);
    let choices = crate::ask::choices_in(a);
    let head = match nth {
        Some((n, of)) => format!("{n} of {of}"),
        None => "needs you".to_string(),
    };
    let mut text = match w.who.is_empty() {
        true => format!("● {head}: {}\n{}\n{}", w.what, w.why, w.yes),
        false => {
            let why = match w.why.is_empty() {
                true => String::new(),
                false => format!(" · why: {}", w.why),
            };
            format!(
                "● {head}: {} wants to {}\nrisk: {}{why}\n{} · {}",
                w.who, w.what, w.risk, w.yes, w.no
            )
        }
    };
    for (i, c) in choices.iter().enumerate() {
        text.push_str(&format!("\n{}. {c}", i + 1));
    }
    let short = short_id(&a.correlation_id);
    text.push_str(&match kind {
        QuestionKind::Ask => format!("\n-# answer with `theseus answer {short} <number>`"),
        _ if crate::config_change::vault_keep::is_keep(a) => {
            format!(
                "\n-# {}",
                crate::config_change::vault_keep::answer_line(&short)
            )
        }
        _ if press_alone(a) => "\n-# only your press here counts as a yes".to_string(),
        _ => format!("\n-# answer with `theseus answer {short} approve` or `decline`"),
    });
    let mut body = json!({
        "kind": KIND,
        "question": a.correlation_id,
        "text": text,
        "asked_by": who,
        "prompt": w.what,
        "choices": choices,
        "by_press": req.tool == theseus_protocol::work::ask::OWN_CARD,
        "press_alone": press_alone(a),
        "expires_at_ms": (req.expires_at_ms > 0).then_some(req.expires_at_ms),
        "held": is_held(req),
        "requested_at_ms": req.requested_at_ms,
        "card": words::card_of(kind, &w, nth),
        // A settings question: the daemon's own whole words, for the post that
        // draws them (the card's `what` is the change in one line).
        "settings": settings_of(a, req),
        "floor": req.floor,
        "post": post_of(req),
    });
    // A command, or the lines of a change: the card has a button that shows them.
    if (req.preview.as_ref()).is_some_and(theseus_protocol::ConfirmPreview::is_code) {
        body["code"] = json!(true);
    }
    body
}

/// Whether a yes to `a` counts only as his press on its card (`work::ask::press_alone`).
fn press_alone(a: &Action) -> bool {
    (a.proposal.as_ref())
        .is_some_and(|p| theseus_protocol::work::ask::press_alone(&a.tool, &p.args))
}

/// The words a GitHub act posts, whole, for the post that draws them (issue 93): the
/// question's `post` preview, or null for any other.
fn post_of(req: &ConfirmRequest) -> serde_json::Value {
    req.preview
        .as_ref()
        .filter(|p| p.kind == theseus_protocol::ConfirmPreview::POST)
        .map_or(serde_json::Value::Null, |p| json!(p.body))
}

/// A settings question's words for its needs-you post, or null for any other.
fn settings_of(a: &Action, req: &ConfirmRequest) -> serde_json::Value {
    // A card with answers of its own is drawn with those; its words go as a post's do (`post_of`).
    let yes_or_no = crate::ask::choices_in(a).is_empty();
    match (req.plain.as_ref()).filter(|p| yes_or_no && !p.detail.is_empty()) {
        Some(p) => {
            let mut s = json!({
                "detail": p.detail,
                "needs_proof": req.needs_proof,
                "needs_fresh_proof": req.needs_fresh_proof,
                "short": short_id(&a.correlation_id),
                // No yes is offered (a secret to keep takes a value no button carries): the post
                // says where the value is typed and offers a Decline alone.
                "no_yes": !req.options.is_empty()
                    && !req.options.iter().any(|o| theseus_protocol::answer::approves(&o.id)),
            });
            // A secret to keep: the owner's Discord direct messages may add a form (issue 29).
            // Marked only when it is one, so no other post's body changes.
            if crate::config_change::vault_keep::is_keep(a) {
                s["keep"] = json!(true);
            }
            // A merge or an install: the card keeps its code and a long list behind a button.
            let own = theseus_protocol::work::ask::OWN_CARD;
            if [own, crate::rsi::join::root_install::ACK].contains(&req.tool.as_str()) {
                s["folds"] = json!(true);
            }
            s
        }
        None => serde_json::Value::Null,
    }
}

/// Held, not expired, past its first life (theseus-v2dnc): the same
/// exclusion `render::heldquestion::is_held` makes (a budget question holds
/// in its own words with no time at all, and a task change really does
/// expire), duplicated here because this JSON body is where the discord
/// crate's footer renderer learns it (theseus-la5oc). Both the card's body and
/// the plain one (`[notify] dm_cards = false`) carry it, so neither post says
/// `expires` for a question that never does.
fn is_held(req: &ConfirmRequest) -> bool {
    req.budget.is_none() && req.change.is_none() && held_tool(&req.tool)
}

/// The header of several cards due together: it pings, and names every
/// question (`questions`, in the cards' order) so none pings again.
pub fn header_body(asks: &[(&Action, &ConfirmRequest, String)]) -> serde_json::Value {
    json!({
        "kind": KIND,
        "text": format!("🔔 **{} questions need you**", asks.len()),
        "questions": asks.iter().map(|(a, _, _)| a.correlation_id.clone()).collect::<Vec<_>>(),
        "choices": asks
            .iter()
            .map(|(a, _, _)| crate::ask::choices_in(a))
            .collect::<Vec<_>>(),
        "header": true,
    })
}

/// What the post says: structured for the binding to dress, and a plain
/// `text` for anything that shows it as it is.
pub fn body_of(a: &Action, req: &ConfirmRequest, who: &str) -> serde_json::Value {
    let ask = crate::ask::input_of(a);
    // A settings question's card is whole in its own places and is never cut
    // into this line: the line says what it changes and where the card is.
    let settings = req.plain.as_ref().filter(|p| !p.detail.is_empty());
    let prompt = match (&ask, settings) {
        (Some(i), _) => i.question.clone(),
        (None, Some(p)) => p.what.clone(),
        // plain cut: the display copy, which `display_question` has masked
        (None, None) => cut_marked(req.reason.trim(), 300),
    };
    let choices = crate::ask::choices_in(a);
    let kind = crate::rpc::answer::kind_of(req);
    let short: String = a
        .correlation_id
        .chars()
        .rev()
        // plain cut: a question id's last eight characters
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let how = match kind {
        QuestionKind::Ask => format!("answer with `theseus answer {short} <number>`"),
        _ if crate::config_change::vault_keep::is_keep(a) => {
            crate::config_change::vault_keep::answer_line(&short)
        }
        _ if press_alone(a) => "answer it on its card in your direct messages with Theseus on \
            Discord: a yes counts nowhere else"
            .to_string(),
        _ if settings.is_some() => "this changes Theseus's own text or settings: open Theseus to \
            read the whole card, and answer it there"
            .to_string(),
        _ => format!("answer with `theseus answer {short} approve` or `decline`, or open Theseus"),
    };
    let mut text = format!("● {who} needs you: {prompt}");
    for (i, c) in choices.iter().enumerate() {
        text.push_str(&format!("\n{}. {c}", i + 1));
    }
    text.push_str(&format!("\n-# {how}"));
    json!({
        "kind": KIND,
        "question": a.correlation_id,
        "text": text,
        "asked_by": who,
        "prompt": prompt,
        "choices": choices,
        "expires_at_ms": (req.expires_at_ms > 0).then_some(req.expires_at_ms),
        "held": is_held(req),
        "requested_at_ms": req.requested_at_ms,
        "post": post_of(req),
    })
}

/// One post for several questions that were due together (the pacer): who
/// asks what, and how to answer each. It names every question
/// (`questions`) so none pings again, and has no buttons and no settle: it is
/// a nudge to open Theseus, not a card.
pub fn batch_body_of(asks: &[(&Action, &ConfirmRequest, String)]) -> serde_json::Value {
    const LISTED: usize = 10;
    let mut text = format!("🔔 **{} questions need you**", asks.len());
    for (a, req, who) in asks.iter().take(LISTED) {
        let prompt = match crate::ask::input_of(a) {
            Some(i) => i.question,
            // plain cut: the display copy, which `display_question` has masked
            None => cut_marked(req.reason.trim(), 120),
        };
        let short: String = {
            // plain cut: a question id's last eight characters
            let mut tail: Vec<char> = a.correlation_id.chars().rev().take(8).collect();
            tail.reverse();
            tail.into_iter().collect()
        };
        text.push_str(&format!(
            "\n- **{who}**: {} (`{short}`)",
            // plain cut: the display copy, which `display_question` has masked
            cut_marked(prompt.trim(), 120)
        ));
    }
    if asks.len() > LISTED {
        text.push_str(&format!("\n- and {} more", asks.len() - LISTED));
    }
    text.push_str("\n-# answer with `theseus answer <id> <number or approve>`, or open Theseus");
    json!({
        "kind": KIND,
        "text": text,
        "questions": asks.iter().map(|(a, _, _)| a.correlation_id.clone()).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod exit_tests_r4 {
    use super::*;
    #[tokio::test]
    async fn needs_you_model_reason_masks_before_line_cut() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::Config::example();
        cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let core = Core::build(crate::rpc::Parts::for_tests(
            cfg,
            std::sync::Arc::new(crate::provider::FakeProvider::default()),
            store,
        ))
        .unwrap();
        let value = "vault token 4c8e1f7a92b3";
        core.secrets
            .hold("display_token", crate::secrets::Secret::new(value.into()));
        let session =
            crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
        core.store
            .put_session(&session.session_id, &session)
            .unwrap();
        let action = core
            .outbox
            .to_operator(
                Some(&session.session_id),
                json!({"kind":"notice", "text":"test"}),
            )
            .unwrap();
        let assistant = crate::node::Node::assistant(&session.session_id, "turn_exit", 0, serde_json::from_value(json!({"kind":"assistant_message", "blocks":[{"type":"text","text":format!("{}{}", "x".repeat(153), value)}], "model":"fake", "provider":"fake"})).unwrap());
        let call = crate::node::Node::tool_call(
            &session.session_id,
            Some("turn_exit"),
            Some(0),
            crate::node::Body::ToolCall {
                tool_use_id: "u_exit".into(),
                tool: "proc.run".into(),
                wire_name: "proc_run".into(),
                input: json!({"argv":["echo"]}),
                assistant_node: assistant.id.clone(),
                correlation_id: Some(action.correlation_id.clone()),
                gate: None,
            },
        );
        let mut req = ConfirmRequest {
            correlation_id: action.correlation_id.clone(),
            session_id: session.session_id,
            tool: "proc.run".into(),
            input: json!({"argv":["echo"]}),
            ..Default::default()
        };
        req.plain = core.plain_of(&req, &[(1, assistant), (2, call)]);
        core.post_needs_you(&[(action, req)], true).unwrap();
        let bodies: Vec<_> = core
            .kernel
            .outbox_actions()
            .unwrap()
            .iter()
            .map(|a| crate::outbox::body_of(a).clone())
            .filter(|b| b["kind"] == "needs_you")
            .collect();
        assert_eq!(bodies.len(), 1);
        let text = bodies[0].to_string();
        assert!(!text.contains("vault"), "{text}");
        assert!(text.contains("[red"), "{text}");
    }
    #[tokio::test]
    async fn needs_you_body_masks_input_before_plain_word_cut() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::Config::example();
        cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let core = Core::build(crate::rpc::Parts::for_tests(
            cfg,
            std::sync::Arc::new(crate::provider::FakeProvider::default()),
            store,
        ))
        .unwrap();
        let value = "vault token 4c8e1f7a92b3";
        core.secrets
            .hold("display_token", crate::secrets::Secret::new(value.into()));
        let session =
            crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
        core.store
            .put_session(&session.session_id, &session)
            .unwrap();
        let action = core
            .outbox
            .to_operator(
                Some(&session.session_id),
                json!({"kind":"notice", "text":"test"}),
            )
            .unwrap();
        let req = ConfirmRequest {
            correlation_id: action.correlation_id.clone(),
            session_id: session.session_id,
            tool: "proc.run".into(),
            input: json!({"argv":[format!("{}{}", "x".repeat(100), value)]}),
            reason: value.into(),
            resource: Some(value.into()),
            ..Default::default()
        };
        let display = core.display_question(&req);
        assert!(!display.reason.contains(value));
        assert!(!display.resource.as_deref().unwrap().contains(value));
        assert!(req.input.to_string().contains(value));
        assert_eq!(req.reason, value);
        assert_eq!(req.resource.as_deref(), Some(value));
        // A post of a command says that its card has the code behind a button; one of anything else does not.
        for (kind, says) in [("command", json!(true)), ("text", json!(null))] {
            let mut req = req.clone();
            req.preview = Some(theseus_protocol::ConfirmPreview {
                kind: kind.into(),
                body: "trim --all sails".into(),
            });
            assert_eq!(card_body(&action, &req, "harbour", None)["code"], says);
        }
        core.post_needs_you(&[(action, req)], true).unwrap();
        let bodies: Vec<_> = core
            .kernel
            .outbox_actions()
            .unwrap()
            .iter()
            .map(|a| crate::outbox::body_of(a).clone())
            .filter(|b| b["kind"] == "needs_you")
            .collect();
        assert_eq!(bodies.len(), 1);
        let text = bodies[0].to_string();
        assert!(!text.contains("vault"), "{text}");
        assert!(text.contains("[red"), "{text}");
    }
    #[tokio::test]
    async fn needs_you_batch_masks_action_question_before_cut() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = crate::Config::example();
        cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
        cfg.notify.dm_cards = false;
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let core = Core::build(crate::rpc::Parts::for_tests(
            cfg,
            std::sync::Arc::new(crate::provider::FakeProvider::default()),
            store,
        ))
        .unwrap();
        let value = "vault-token-4c8e1f7a92b3";
        core.secrets
            .hold("display_token", crate::secrets::Secret::new(value.into()));
        let mut action = core
            .outbox
            .to_operator(None, json!({"kind":"notice", "text":"test"}))
            .unwrap();
        action.tool = "owner_ask".into();
        let input = json!({"question":format!("{}{}", "x".repeat(115), value),"options":[{"label":"yes"},{"label":"no"}]});
        action.proposal = Some(theseus_protocol::Proposal {
            tool: action.tool.clone(),
            args: input.clone(),
            ..Default::default()
        });
        let req = ConfirmRequest {
            correlation_id: action.correlation_id.clone(),
            tool: action.tool.clone(),
            input,
            ..Default::default()
        };
        let raw = action.clone();
        core.post_needs_you(
            &[(action.clone(), req.clone()), (action.clone(), req)],
            true,
        )
        .unwrap();
        assert_eq!(action, raw);
        let bodies: Vec<_> = core
            .kernel
            .outbox_actions()
            .unwrap()
            .iter()
            .map(|a| crate::outbox::body_of(a).clone())
            .filter(|b| b["kind"] == "needs_you")
            .collect();
        let text = bodies[0].to_string();
        assert!(!text.contains("vau"), "{text}");
        assert!(text.contains("[red"), "{text}");
    }
}

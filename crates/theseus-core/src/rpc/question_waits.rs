//! A question that waited past its life is noticed, never cancelled
//! (theseus-v2dnc; the owner, 2026-10-25 13:58: "we've moved away from
//! approve most everywhere, and towards notify. i want there to be precious
//! few hard gates /anywhere/ in theseus", and 14:16: "A simple admission
//! timeout that halts so much is certainly too blunt."). A clock is never,
//! by itself, a reason to stop work: a call's question that nobody answered
//! in `[kernel] confirm_ttl_secs` stays pending, and one quiet notice (it
//! never pings, `quiet`) says who waits, for how long, and for what in a few
//! words, with a link to the card, which stays where it is.
//!
//! **Where and how often** (build 306): in the owner's notify place (his DM
//! when he has none), at one life, at two, and then once an hour. A question
//! has one such message, which each notice writes over (`waits`, the message
//! of the post before it), and which says when the question is over.
//!
//! What counts the notices is a META record per question
//! (`question.noticed.<correlation id>`, no store format change), written in
//! the notice's own frame: a restart does not tell a life twice, and a sweep
//! that finds several lives past (the daemon was down) tells the latest once.
//! Ended by what always ended a question: the owner's answer, a stop or
//! cancel of its execution, or its session's end. The record ends with it
//! (theseus-1kw2v): the sweep that reads the pending questions ends the count
//! of every question no longer among them, whichever way it ended.
//!
//! Not here, and as they were: a budget question holds until it is answered
//! (`expire_questions` never reads it); an `owner_ask` applies its default at
//! its own life (`expire_ask`); a proposed extension's ack and a pack's
//! promotion, which hold no running call, still expire declined.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_kernel::Action;
use theseus_store::{kinds, NewRecord, Store as _};

use super::Core;

/// The META key that counts a question's notices.
const NOTICED_PREFIX: &str = "question.noticed.";

/// The shortest life a notice repeats at: a configured life of zero must not
/// make the driver notice on every tick.
const MIN_LIFE_MS: u64 = 1_000;

#[derive(Serialize, Deserialize)]
struct Noticed {
    /// The latest life, counted from the question's plan, that was told.
    lives: u64,
    /// The post that told it last, whose message the next one writes over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<String>,
}

/// Whether a question past its life is told about and held, rather than
/// expired: a call's. The `owner_ask` applies its default, and an extension's
/// ack and a pack's promotion are declined as before.
pub(crate) fn held_past_life(a: &Action) -> bool {
    theseus_protocol::work::ask::held_tool(&a.tool)
}

/// How many notices a question has earned after `waited_ms`, and when the next is
/// due: one at a life, one at two, then one an hour (a life, when that is longer). A question
/// that waited less than a life counts as the first, as the plain count does.
fn paced(planned_ms: u64, waited_ms: u64, life: u64) -> (u64, u64) {
    let every = EVERY_MS.max(life);
    let two = 2 * life;
    if waited_ms < two {
        let lives = (waited_ms / life).max(1);
        return (lives, planned_ms.saturating_add((lives + 1) * life));
    }
    let lives = 2 + (waited_ms - two) / every;
    (lives, planned_ms.saturating_add(two + (lives - 1) * every))
}

/// Once a question has been told twice, this is how often it is told again.
const EVERY_MS: u64 = 3_600_000;

/// The longest a reminder says what is wanted, in characters.
const WANTS_CHARS: usize = 90;

/// What a question wants in a few words: its card's words without what comes after them (a message's text, a brief), and never
/// cut inside a command or a path.
fn few_words(what: &str) -> String {
    let head = match (what.find(": "), what.find('`')) {
        (Some(c), t) if t.is_none_or(|t| c < t) => &what[..c],
        _ => what,
    };
    if head.chars().count() <= WANTS_CHARS {
        return head.to_string();
    }
    let cut = crate::scrub::safe::head(head, WANTS_CHARS)
        .0
        .trim_end()
        .to_string();
    let open = cut.matches('`').count() % 2 == 1;
    format!("{cut}…{}", if open { "`" } else { "" })
}

/// A wait in words: `15 minutes`, `1 hour 30 minutes`, `2 hours`.
pub(crate) fn waited_words(ms: u64) -> String {
    let minutes = (ms / 60_000).max(1);
    let plural = |n: u64, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match (minutes / 60, minutes % 60) {
        (0, m) => plural(m, "minute"),
        (h, 0) => plural(h, "hour"),
        (h, m) => format!("{} {}", plural(h, "hour"), plural(m, "minute")),
    }
}

impl Core {
    /// End the notice count of every question that is not in `pending`
    /// (theseus-1kw2v): an answered, stopped, or cancelled question's, and a
    /// retired session's. A question's count is written only after it was
    /// pending, so one that is not pending now never needs it again.
    pub(crate) fn forget_noticed(&self, pending: &[Action]) {
        match self.end_noticed(pending) {
            Ok(0) => {}
            Ok(n) => tracing::debug!(
                ended = n,
                "question notice counts ended with their questions"
            ),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "question notice counts could not be ended")
            }
        }
    }

    fn end_noticed(&self, pending: &[Action]) -> Result<usize> {
        let live: std::collections::HashSet<&str> =
            pending.iter().map(|a| a.correlation_id.as_str()).collect();
        let ended: Vec<String> = self
            .store
            .inner()
            .latest_with_prefix(kinds::META, NOTICED_PREFIX)?
            .into_iter()
            .filter_map(|r| {
                let key = r.key.clone()?;
                let question = &key[NOTICED_PREFIX.len()..];
                if live.contains(question) {
                    return None;
                }
                // One whose reminder still stands says that it is over, which ends its count too: whatever closed it, a
                // cancel, a session's end, or an answer that a kill cut off from its card.
                let told = r.decode::<Noticed>().is_ok_and(|n| n.post.is_some());
                // Not written, it is kept for the next look.
                (!told || self.wait_over(question)).then_some(key)
            })
            .collect();
        self.store.delete_meta_keys(&ended)?;
        Ok(ended.len())
    }

    /// `question_waits`, or a minute from now when it could not be told.
    pub(crate) fn question_waits_or_soon(&self, a: &Action, ttl_ms: u64, now: u64) -> u64 {
        self.question_waits(a, ttl_ms, now).unwrap_or_else(|e| {
            tracing::warn!(error = %format!("{e:#}"), correlation_id = %a.correlation_id, "a question that waited could not be told");
            now + 60_000
        })
    }

    /// Who asks, as the owner knows it: a task by its title, a conversation by its place.
    fn who_waits(&self, session: &str) -> String {
        let rec = (self
            .store
            .get_session::<crate::session::SessionRecord>(session)
            .ok())
        .flatten();
        let task = rec.as_ref().is_some_and(|r| r.task.is_some());
        let place = self.outbox.target(session).filter(|_| !task);
        if let Some(p) = &place {
            if p.starts_with("discord:dm:") {
                return "Our DM".into();
            }
            if let Some(c) = p.strip_prefix("discord:channel:") {
                return format!("<#{c}>");
            }
        }
        rec.and_then(|r| {
            if task {
                r.title.or(r.label)
            } else {
                r.label.or(r.title)
            }
        })
        .map_or_else(|| "Theseus".to_string(), |t| format!("*{t}*"))
    }

    /// What `a` wants, in a few words: a message to a task names it by its title.
    pub(crate) fn wants(&self, a: &Action) -> String {
        let args = a.proposal.as_ref().map(|p| &p.args);
        if a.tool == crate::task::MESSAGE {
            let to = args.and_then(|i| i["to"].as_str()).unwrap_or_default();
            let named = crate::task_graph::all(&self.store).ok().and_then(|all| {
                (crate::task_graph::resolve(&all, to).ok()).map(|t| t.title.clone())
            });
            let whom = named.map_or_else(|| "a task".to_string(), |t| format!("\"{t}\""));
            return format!("send {} a message", few_words(&whom));
        }
        let what = self
            .what_of(a)
            .unwrap_or_else(|| format!("use `{}`", a.tool));
        few_words(&what)
    }

    /// The way to the card of `question`, when Discord has it: one tap. Of the messages its post made, the one that takes the
    /// answer: words that did not fit stand in others, and a place that is not private is told that the card is elsewhere.
    pub(super) fn card_link(&self, question: &str) -> Option<String> {
        let (target, detail) = self.outbox.card_posted(question)?;
        let key = format!("confirm:{question}");
        let m = (detail["messages"].as_array()?.iter()).find(|m| m["key"] == key.as_str())?;
        let (channel, id) = (m["channel"].as_str()?, m["id"].as_str()?);
        let in_dm = target.starts_with("discord:dm:") || detail["route"] == "dm";
        let guild = match in_dm {
            true => "@me".to_string(),
            false => self.runner.place_rule.find(&target)?.guild?,
        };
        Some(format!(
            "https://discord.com/channels/{guild}/{channel}/{id}"
        ))
    }

    /// A question's reminder (issue 163, build 306): who waits, for how long, for what in a few words, and the way to its card.
    fn question_wait_words(&self, a: &Action, waited_ms: u64, build: Option<&str>) -> String {
        let who = match build {
            Some(title) => format!("*{title}*, a change Theseus builds for itself,"),
            None => self.who_waits(&a.session_id),
        };
        let link = self
            .card_link(&a.correlation_id)
            .map(|l| format!(" [Answer it on its card]({l})."))
            .unwrap_or_default();
        let said = format!(
            "⏳ {who} has waited {} for your answer: may it {}?{link}",
            waited_words(waited_ms),
            self.wants(a),
        );
        let alone = (a.proposal.as_ref())
            .is_some_and(|p| theseus_protocol::work::ask::press_alone(&a.tool, &p.args));
        let how = match alone {
            true => "only your press on its card counts as a yes".to_string(),
            false => format!("`theseus answer {}`", crate::task::short(&a.correlation_id)),
        };
        crate::owner_note::detailed(&said, &[&how])
    }

    /// The question is over: its reminder, if one was posted, says so in its own message, once. False when that was not
    /// written, and its record is kept.
    pub(crate) fn wait_over(&self, question: &str) -> bool {
        let key = format!("{NOTICED_PREFIX}{question}");
        let told: Option<Noticed> = self.store.get_meta(&key).ok().flatten();
        let Some(before) = told.and_then(|t| t.post) else {
            return true;
        };
        let written = (|| -> Result<()> {
            let Some(a) = self.kernel.action(question)? else {
                return Ok(());
            };
            let who = self.who_waits(&a.session_id);
            let text = format!(
                "-# No longer waiting: {who} asked whether it may {}.",
                self.wants(&a)
            );
            let (post, mut records) = self.outbox.stage_to_operator(
                Some(&a.session_id),
                json!({"kind": "notice", "text": text, "quiet": true, "purpose": "question_over", "correlation_id": question, "waits": before, crate::outbox::ANNOUNCE_KEY: true}),
            )?;
            records.push(NewRecord::delete_meta(&key));
            self.store.append(&records)?;
            self.outbox.posted(&post);
            Ok(())
        })();
        if let Err(e) = written {
            tracing::warn!(error = %format!("{e:#}"), question, "a question's reminder was not closed");
            return false;
        }
        true
    }

    /// `a`, a question past its life, told once for the life it is in. Returns
    /// when the next life ends: where the driver reads the questions again.
    pub(crate) fn question_waits(&self, a: &Action, ttl_ms: u64, now: u64) -> Result<u64> {
        let life = ttl_ms.max(MIN_LIFE_MS);
        let waited = now.saturating_sub(a.planned_at_ms);
        // Twice a life apart and then once an hour: it can wait a night, and he is no clock.
        let build = self.self_build_title(&a.session_id);
        let (lives, next) = paced(a.planned_at_ms, waited, life);
        let key = format!("{NOTICED_PREFIX}{}", a.correlation_id);
        let told: Option<Noticed> = self.store.get_meta(&key)?;
        if told.as_ref().is_some_and(|t| t.lives >= lives) {
            return Ok(next);
        }
        let before = told.and_then(|t| t.post);
        let mut records = Vec::new();
        // A headless daemon has no DM to tell; the life still counts, so the
        // next sweep is a life away rather than this tick.
        let mut post = None;
        if self.runner.place_rule.owner_dm_bound() {
            let text = self.question_wait_words(a, waited, build.as_deref());
            let (staged, more) = self.outbox.stage_to_operator(
                Some(&a.session_id),
                json!({
                    "kind": "notice", "text": text, "quiet": true,
                    "purpose": "question_waiting", "correlation_id": a.correlation_id,
                    "waits": before, crate::outbox::ANNOUNCE_KEY: true,
                }),
            )?;
            records.extend(more);
            post = Some(staged);
        }
        let told = Noticed {
            lives,
            post: post.as_ref().map(|p| p.correlation_id.clone()),
        };
        records.push(NewRecord::json(kinds::META, Some(&key), &told)?);
        self.store.append(&records)?;
        if let Some(p) = &post {
            self.outbox.posted(p);
        }
        tracing::info!(correlation_id = %a.correlation_id, tool = %a.tool, waited_ms = waited,
            "a question waits past its life; told, not cancelled");
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::{few_words, paced};

    #[test]
    fn a_question_is_told_at_one_life_at_two_and_then_once_an_hour() {
        const M: u64 = 60_000;
        let life = 15 * M;
        assert_eq!(paced(0, life, life), (1, 2 * life));
        assert_eq!(paced(0, 2 * life, life), (2, 2 * life + 60 * M));
        assert_eq!(paced(0, 89 * M, life), (2, 90 * M));
        assert_eq!(paced(0, 90 * M, life), (3, 150 * M));
    }

    #[test]
    fn what_is_wanted_is_said_in_a_few_words() {
        assert_eq!(
            few_words("start a background task: Chart the reef, all of it"),
            "start a background task"
        );
        assert_eq!(
            few_words("run `grep: x`"),
            "run `grep: x`",
            "a command is whole"
        );
        let long = few_words(&format!("run `{}`", "x".repeat(200)));
        assert!(long.ends_with("…`") && long.chars().count() < 100, "{long}");
    }

    /// The board reminds a held question by the life it would have had, and
    /// that life is `[kernel] confirm_ttl_secs`'s *default*: one constant, in
    /// `theseus-protocol`, which the core's default derives from
    /// (theseus-lrc3m, review G's G6). Raising the default raises the other,
    /// so the doc comment on `Rules::held_life_ms` cannot go stale. A
    /// configured `confirm_ttl_secs` does not move the board's reminder
    /// life; `notices::Rules` is always its `Default`
    /// (theseus-prejoin-k, review K's K-1).
    #[test]
    fn a_held_questions_reminder_life_is_the_confirm_ttl_default() {
        assert_eq!(
            theseus_protocol::notices::Rules::default().held_life_ms,
            crate::config::KernelSection::default().confirm_ttl_secs * 1000,
            "the held reminder's life and the confirm TTL default are one constant"
        );
    }

    /// The clients' shared list of expiring tools is the core's own five: a
    /// new operator question kind that must expire is added to both, or this
    /// fails (theseus-lrc3m, review C's F3).
    #[test]
    fn the_protocols_expiring_tools_are_the_cores() {
        assert_eq!(
            theseus_protocol::work::ask::EXPIRING_TOOLS,
            [
                crate::ask::OWNER_ASK,
                crate::extend::ACK,
                super::super::packs::PROMOTE,
                crate::config_change::ACK,
                crate::rsi::join::root_install::ACK
            ]
        );
    }
}

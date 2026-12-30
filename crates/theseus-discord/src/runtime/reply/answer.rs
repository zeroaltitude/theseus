//! A reply in the DM that answers the question it replies to (theseus-suvpe).
//!
//! The courier tells `Asked` which questions a needs-you write holds when it
//! plans it, and which message Discord gave it when it lands. A message that
//! replies to one of those, and whose whole text is one of the short forms
//! (`yes`, `no`, `approve 2`, `no all`, an ask's number or its choice's text),
//! is `work.answer` as the replier, with their `DiscordOrigin`, so the core
//! judges it as it judges a press. Any other text is an ordinary message, a
//! turn as ever: `yes, but wait` is no answer. What a message holds is kept in
//! META `discord.asked.<message>` too, for the last [`KEPT`] of them, so a
//! reply counts after a restart, and one written while Theseus was away does.
//!
//! A counted answer is acknowledged by the card's settle and a ✅ on the
//! reply; a refused one tells the replier, in a reply to their message.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_core::store::Store;
use theseus_protocol::answer::{ConfirmListParams, WorkAnswerParams};
use theseus_protocol::{method, ConfirmListResult, DiscordOrigin};
use theseus_store::{kinds, NewRecord};
use tokio::sync::oneshot;
use twilight_http::request::channel::reaction::RequestReactionType;
use twilight_model::channel::message::AllowedMentions;
use twilight_model::channel::Message;

use super::super::missed::Receipt;
use super::super::{parse_confirm_id, Shared};

/// How many messages a reply can find.
const KEPT: usize = 256;

/// What each of several answers is told that speak against one another.
const CROSSED: &str = "You answered this in more than one way while I was away, so I counted \
                       none of these answers. Please answer it once more.";

/// How long an answer waits for Discord to take the words about the one
/// before it.
const TOLD_WITHIN: Duration = Duration::from_secs(10);

/// The messages kept, oldest first; each one's entries stand beside it.
const ALL_KEY: &str = "discord.asked";

fn key_of(message: u64) -> String {
    format!("{ALL_KEY}.{message}")
}

/// One question a message holds: its id, and its choices when it is an ask.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub question: String,
    pub choices: Vec<String>,
}

/// What a card with an Approve and a Decline holds: its one question.
pub(crate) fn one(question: &str) -> Vec<Entry> {
    vec![Entry {
        question: question.to_string(),
        choices: Vec::new(),
    }]
}

#[derive(Default)]
struct State {
    /// What a write holds, by its key, until it lands.
    planned: HashMap<String, Vec<Entry>>,
    /// The landed messages, oldest first, once read from the store.
    landed: Option<VecDeque<u64>>,
    /// What those of this process hold.
    held: HashMap<u64, Vec<Entry>>,
    /// The answers written while Theseus was away that another one of the same
    /// person speaks against: none of them counts.
    crossed: HashSet<u64>,
    /// Ends when the answer before has been made: they are made in the order
    /// they were heard.
    last: Option<oneshot::Receiver<()>>,
}

/// The needs-you messages a reply can answer.
#[derive(Default)]
pub(crate) struct Asked {
    state: Mutex<State>,
    /// Held while a record is written, so that they stand in their order.
    writing: Mutex<()>,
}

impl Asked {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The write under `key` holds `entries`: one for a card, the cards' in
    /// their numbers for a header.
    pub(crate) fn plan(&self, key: &str, entries: Vec<Entry>) {
        self.state().planned.insert(key.to_string(), entries);
    }

    /// A write landed as `message`: written down before its post settles, or a
    /// restart between the two would leave a card that no reply answers. One
    /// frame has the entries, the list and what falls off it.
    pub(crate) fn landed(&self, store: &Store, message: u64, key: &str) {
        theseus_store::blocking(|| self.write_down(store, message, key));
    }

    fn write_down(&self, store: &Store, message: u64, key: &str) {
        let _writing = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = self.state();
        let Some(entries) = s.planned.remove(key) else {
            return;
        };
        let all = s
            .landed
            .get_or_insert_with(|| store.get_meta(ALL_KEY).ok().flatten().unwrap_or_default());
        all.retain(|m| *m != message);
        all.push_back(message);
        let gone: Vec<u64> = all.drain(..all.len().saturating_sub(KEPT)).collect();
        let records = [
            NewRecord::json(kinds::META, Some(&key_of(message)), &entries),
            NewRecord::json(kinds::META, Some(ALL_KEY), &*all),
        ];
        s.held.insert(message, entries);
        for m in &gone {
            s.held.remove(m);
        }
        drop(s);
        let written =
            (records.into_iter().collect::<anyhow::Result<Vec<_>>>()).and_then(|mut frame| {
                frame.extend(gone.iter().map(|m| NewRecord::delete_meta(&key_of(*m))));
                store.append(&frame)
            });
        if let Err(e) = written {
            tracing::warn!(error = %format!("{e:#}"), "what a card asks was not written down");
        }
    }

    fn of(&self, store: &Store, message: u64) -> Option<Vec<Entry>> {
        let held = self.state().held.get(&message).cloned();
        held.or_else(|| store.get_meta(&key_of(message)).ok().flatten())
    }
}

/// The one approval the message `m` replies to asks for, as its own buttons
/// name it: for a card whose record is not there (a kill just after Discord
/// took it, a card older than the last [`KEPT`]).
fn by_its_buttons(m: &Message, bot: u64) -> Option<Vec<Entry>> {
    fn walk(v: &Value, out: &mut HashSet<String>) {
        match v {
            Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            Value::Object(o) => {
                let id = o.get("custom_id").and_then(Value::as_str);
                out.extend(id.and_then(parse_confirm_id).map(|p| p.corr));
                // A V2 card's Approve or Decline names its question's end.
                let v2 = id.and_then(crate::render::card_v2::parse);
                let of = v2.filter(|(_, o)| matches!(*o, "approve" | "decline"));
                out.extend(of.map(|(q, _)| q.to_string()));
                o.values().for_each(|v| walk(v, out));
            }
            _ => {}
        }
    }
    let card = m.referenced_message.as_ref()?;
    if card.author.id.get() != bot {
        return None;
    }
    let mut asked = HashSet::new();
    walk(&serde_json::to_value(&card.components).ok()?, &mut asked);
    if asked.len() != 1 {
        return None;
    }
    asked.into_iter().next().map(|q| one(&q))
}

/// The questions `said` may be about.
fn about(entries: &[Entry], said: &Said) -> HashSet<String> {
    let of = |i: usize| match said {
        Said::Ordinary => false,
        Said::Answer(_, at) => at.contains(&i),
        Said::All(_) => entries[i].choices.is_empty(),
        Said::Bare(_) => true,
    };
    let at = (0..entries.len()).filter(|i| of(*i));
    at.map(|i| entries[i].question.clone()).collect()
}

/// Whether two answers of one person may be about the same question, and are
/// not the same answer.
fn crosses(a: &(Vec<Entry>, Said), b: &(Vec<Entry>, Said)) -> bool {
    a != b && !about(&a.0, &a.1).is_disjoint(&about(&b.0, &b.1))
}

/// What a reply to a needs-you message says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// Not an answer: an ordinary message.
    Ordinary,
    /// This option for each of these questions (indexes into the entries).
    Answer(String, Vec<usize>),
    /// This option for every open question that is not an ask.
    All(String),
    /// A bare yes or no to a header: whichever is the one open question.
    Bare(String),
}

/// A short form's option: `yes y approve ok` and `no n decline`.
fn verb(word: &str) -> Option<&'static str> {
    match word {
        "yes" | "y" | "approve" | "ok" => Some("approve"),
        "no" | "n" | "decline" => Some("decline"),
        _ => None,
    }
}

/// Read a reply's whole text against what the message holds.
pub(crate) fn read(text: &str, entries: &[Entry]) -> Said {
    let t = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    let words: Vec<&str> = t.split_whitespace().collect();
    if let [one] = entries {
        if !one.choices.is_empty() {
            let n = words.first().and_then(|w| w.parse::<usize>().ok());
            let by_text = one
                .choices
                .iter()
                .position(|c| c.trim().to_lowercase() == t);
            return match (n.filter(|n| (1..=one.choices.len()).contains(n)), by_text) {
                (Some(n), _) if words.len() == 1 => Said::Answer(n.to_string(), vec![0]),
                (_, Some(i)) => Said::Answer((i + 1).to_string(), vec![0]),
                _ => Said::Ordinary,
            };
        }
        return match words.as_slice() {
            [w] => verb(w).map_or(Said::Ordinary, |o| Said::Answer(o.into(), vec![0])),
            _ => Said::Ordinary,
        };
    }
    match words.as_slice() {
        [w] => verb(w).map_or(Said::Ordinary, |o| Said::Bare(o.into())),
        [w, "all"] => verb(w).map_or(Said::Ordinary, |o| Said::All(o.into())),
        [w, n] => match (verb(w), n.parse::<usize>()) {
            (Some(o), Ok(n)) if (1..=entries.len()).contains(&n) => {
                Said::Answer(o.into(), vec![n - 1])
            }
            _ => Said::Ordinary,
        },
        _ => Said::Ordinary,
    }
}

impl Shared {
    /// What `m` says to the questions of the message it replies to.
    fn said_to(&self, m: &Message) -> Option<(Vec<Entry>, Said)> {
        let to = m
            .reference
            .as_ref()
            .and_then(|r| r.message_id)
            .or(m.referenced_message.as_ref().map(|r| r.id))?;
        let kept = self.replies.asked().of(&self.core.store, to.get());
        let entries = kept.or_else(|| by_its_buttons(m, self.bot_id()))?;
        let said = read(&m.content, &entries);
        (said != Said::Ordinary).then_some((entries, said))
    }

    /// `messages` were written while Theseus was away, and are run at once:
    /// where one person answered a question in two ways, no answer counts and
    /// each is told so. A `yes` that was taken back runs nothing, and nobody
    /// guesses which one was meant. Returns them, for `uncross`.
    pub(in super::super) fn cross<'a>(
        &self,
        messages: impl Iterator<Item = &'a Message>,
    ) -> Vec<u64> {
        let all: Vec<_> = messages
            .filter(|m| !m.author.bot)
            .filter_map(|m| Some((m.id.get(), m.author.id, self.said_to(m)?)))
            .collect();
        let against = |(id, by, said): &&(u64, _, _)| {
            all.iter()
                .any(|(i, b, s)| i != id && b == by && crosses(said, s))
        };
        let ids: Vec<u64> = all.iter().filter(against).map(|(id, ..)| *id).collect();
        self.replies.asked().state().crossed.extend(&ids);
        ids
    }

    /// The messages of `cross` were run.
    pub(in super::super) fn uncross(&self, ids: &[u64]) {
        let mut s = self.replies.asked().state();
        s.crossed.retain(|id| !ids.contains(id));
    }

    /// Whether `m` answers a question it replies to; the answer is made off
    /// the gateway's path, after those heard before it.
    pub(in super::super) fn answers_question(
        self: &Arc<Self>,
        m: &Message,
        receipt: &mut Receipt,
    ) -> bool {
        let Some((entries, said)) = self.said_to(m) else {
            return false;
        };
        let (shared, m) = (self.clone(), m.clone());
        let Some(receipt) = self.accept(std::mem::take(receipt)) else {
            return true;
        };
        let (made, next) = oneshot::channel::<()>();
        let (before, crossed) = {
            let mut s = self.replies.asked().state();
            (s.last.replace(next), s.crossed.contains(&m.id.get()))
        };
        tokio::spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            let r = match crossed {
                true => Err(CROSSED.to_string()),
                false => shared.answer_by_reply(&m, &entries, said).await,
            };
            // An answer that stands is written down before Discord is told; one
            // that does not is told first. The next is made after that: read
            // once more after a kill, this one must not come behind it.
            if let Err(why) = &r {
                let told = shared.tell_replier(&m, why);
                let _ = tokio::time::timeout(TOLD_WITHIN, told).await;
            }
            drop(receipt);
            shared.write_heard();
            drop(made);
            if r.is_ok() {
                let ok = RequestReactionType::Unicode { name: "\u{2705}" };
                let _ = shared.http.create_reaction(m.channel_id, m.id, &ok).await;
            }
        });
        true
    }

    /// The open questions among `entries`, as the core lists them for the
    /// replier.
    async fn open_among(&self, entries: &[Entry], who: &DiscordOrigin) -> Vec<usize> {
        let listed = self
            .rpc
            .call::<_, ConfirmListResult>(
                method::CONFIRM_LIST,
                ConfirmListParams {
                    discord: Some(who.clone()),
                },
            )
            .await;
        let open: Vec<String> = listed
            .map(|l| l.confirms.into_iter().map(|c| c.correlation_id).collect())
            .unwrap_or_default();
        (0..entries.len())
            .filter(|i| open.contains(&entries[*i].question))
            .collect()
    }

    /// Make the answer; else what the replier is told.
    async fn answer_by_reply(
        &self,
        m: &Message,
        entries: &[Entry],
        said: Said,
    ) -> Result<(), String> {
        let origin = DiscordOrigin {
            user_id: m.author.id.to_string(),
            channel_id: m.channel_id.to_string(),
            guild_id: m.guild_id.map(|g| g.to_string()),
        };
        let author = format!("discord:{}", m.author.name);
        let (option, targets) = match said {
            Said::Answer(o, t) => (o, t),
            Said::All(o) => {
                let open = self.open_among(entries, &origin).await;
                let t: Vec<usize> = open
                    .into_iter()
                    .filter(|i| entries[*i].choices.is_empty())
                    .collect();
                (o, t)
            }
            Said::Bare(o) => match self.open_among(entries, &origin).await.as_slice() {
                [one] => (o, vec![*one]),
                [] => return Err("None of these questions is open now.".into()),
                open => {
                    let list: Vec<String> = open.iter().map(|i| (i + 1).to_string()).collect();
                    return Err(format!(
                        "More than one is open ({}): reply `approve 2` or `no 1`, or `yes all`.",
                        list.join(", ")
                    ));
                }
            },
            Said::Ordinary => return Ok(()),
        };
        let mut refused = Vec::new();
        for i in &targets {
            let r = self
                .rpc
                .call::<_, Value>(
                    method::WORK_ANSWER,
                    WorkAnswerParams {
                        question_id: entries[*i].question.clone(),
                        option: option.clone(),
                        author: Some(author.clone()),
                        discord: Some(origin.clone()),
                        typed: true,
                        // A header holds several, and shows none whole.
                        on_card: entries.len() == 1,
                        ..Default::default()
                    },
                )
                .await;
            if let Err(e) = r {
                let why = e.data.get("why").and_then(Value::as_str);
                refused.push(why.unwrap_or(&e.message).to_string());
            }
        }
        match refused.first() {
            Some(why) => Err(format!("🔐 Your answer did not count: {why}")),
            None if targets.is_empty() => Err("Nothing there is open to answer.".into()),
            None => Ok(()),
        }
    }

    /// A line to the replier, as a reply to their message.
    async fn tell_replier(&self, m: &Message, text: &str) {
        let text = crate::runtime::command_reply::leaving(&self.core.exits, text);
        let none = AllowedMentions::default();
        let sent = self
            .http
            .create_message(m.channel_id)
            .reply(m.id)
            .content(&text)
            .allowed_mentions(Some(&none))
            .await;
        if let Err(e) = sent {
            self.board.error("reply to an answer", None, e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Vec<Entry> {
        vec![Entry {
            question: "act_a".into(),
            choices: vec![],
        }]
    }

    fn header() -> Vec<Entry> {
        (0..3)
            .map(|i| Entry {
                question: format!("act_{i}"),
                choices: vec![],
            })
            .collect()
    }

    /// The last ones are kept, over a restart too, and no more of them.
    #[test]
    fn the_last_cards_are_kept_and_the_others_go() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_unsynced(dir.path()).unwrap();
        let (n, half) = (KEPT as u64 + 3, 100);
        let land = |ids: std::ops::Range<u64>| {
            let asked = Asked::default();
            for m in ids {
                asked.plan("k", card());
                asked.landed(&store, m, "k");
            }
        };
        land(0..half);
        land(half..n);
        let next = Asked::default();
        let kept: Vec<u64> = (0..n).filter(|m| next.of(&store, *m).is_some()).collect();
        assert_eq!(kept, (3..n).collect::<Vec<_>>());
    }

    #[test]
    fn two_answers_to_one_question_cross_and_others_do_not() {
        let to = |entries: Vec<Entry>, text: &str| {
            let said = read(text, &entries);
            (entries, said)
        };
        let h = |text| to(header(), text);
        for (a, b) in [
            ("yes 1", "no 1"),
            ("yes all", "no 2"),
            ("yes 1", "no"),
            ("yes", "no"),
            ("no all", "yes all"),
        ] {
            assert!(crosses(&h(a), &h(b)), "{a}, {b}");
        }
        assert!(!crosses(&h("yes 1"), &h("no 2")));
        assert!(!crosses(&h("yes 1"), &h("yes 1")), "the same answer twice");
        let one = vec![header().remove(0)];
        assert!(crosses(&h("yes 1"), &to(one.clone(), "no")), "by its card");
        assert!(!crosses(&h("yes 2"), &to(one, "no")));
    }

    /// A card without a record is known by its buttons, if it is Theseus's
    /// own and asks for one approval.
    #[test]
    fn a_card_is_known_by_its_buttons() {
        let user = |id: &str| {
            serde_json::json!({"id": id, "username": "u", "discriminator": "0",
                "global_name": null, "avatar": null, "bot": false, "public_flags": 0})
        };
        let message = |author: &str, rows: Value, to: Value| {
            serde_json::json!({"id": "9", "channel_id": "5", "author": user(author),
                "content": "yes", "timestamp": "2026-01-01T00:00:00+00:00",
                "edited_timestamp": null, "tts": false, "mention_everyone": false,
                "mentions": [], "mention_roles": [], "attachments": [], "embeds": [],
                "pinned": false, "type": 0, "components": rows, "referenced_message": to})
        };
        let found = |author: &str, ids: &[&str]| {
            let button = |id: &&str| serde_json::json!({"type": 2, "style": 1, "label": "x", "custom_id": id});
            let row = serde_json::json!([{"type": 1,
                "components": ids.iter().map(button).collect::<Vec<_>>()}]);
            let to = message(author, row, Value::Null);
            let m = message("42", serde_json::json!([]), to);
            by_its_buttons(&serde_json::from_value(m).unwrap(), 7)
        };
        let both = ["confirm:approve:act_a", "confirm:decline:act_a"];
        assert_eq!(found("7", &both), Some(card()));
        assert_eq!(found("8", &both), None, "not Theseus's own message");
        assert_eq!(
            found("7", &["confirm:approve:a", "confirm:approve:b"]),
            None
        );
        assert_eq!(found("7", &["other"]), None);
        // A V2 card's buttons carry the question's end.
        let v2 = ["wa:00feed:approve", "wa:00feed:decline"];
        assert_eq!(found("7", &v2), Some(one("00feed")));
        assert_eq!(found("7", &["wa:00feed:choice:0"]), None);
    }

    #[test]
    fn a_card_takes_the_short_forms_whole_and_nothing_else() {
        for yes in ["yes", " Y ", "approve", "OK.", "ok!"] {
            assert_eq!(read(yes, &card()), Said::Answer("approve".into(), vec![0]));
        }
        for no in ["no", "n", "Decline"] {
            assert_eq!(read(no, &card()), Said::Answer("decline".into(), vec![0]));
        }
        // "trust" is no short form any more (R6, theseus-gyjyo.8).
        assert_eq!(read("trust", &card()), Said::Ordinary);
        for other in [
            "yes, but wait",
            "yes please do",
            "no way",
            "ok then",
            "maybe",
            "",
        ] {
            assert_eq!(read(other, &card()), Said::Ordinary, "{other}");
        }
    }

    #[test]
    fn an_ask_takes_its_number_or_its_choices_text() {
        let ask = vec![Entry {
            question: "act_q".into(),
            choices: vec!["Careful".into(), "Ship it".into()],
        }];
        assert_eq!(read("2", &ask), Said::Answer("2".into(), vec![0]));
        assert_eq!(read("ship it", &ask), Said::Answer("2".into(), vec![0]));
        assert_eq!(read("careful", &ask), Said::Answer("1".into(), vec![0]));
        assert_eq!(read("3", &ask), Said::Ordinary);
        assert_eq!(read("yes", &ask), Said::Ordinary);
    }

    #[test]
    fn a_header_takes_a_number_all_or_a_bare_verb() {
        assert_eq!(
            read("approve 2", &header()),
            Said::Answer("approve".into(), vec![1])
        );
        assert_eq!(
            read("no 1", &header()),
            Said::Answer("decline".into(), vec![0])
        );
        assert_eq!(read("yes all", &header()), Said::All("approve".into()));
        assert_eq!(read("no all", &header()), Said::All("decline".into()));
        assert_eq!(read("yes", &header()), Said::Bare("approve".into()));
        assert_eq!(read("approve 4", &header()), Said::Ordinary);
        assert_eq!(read("approve 2 and 3", &header()), Said::Ordinary);
    }
}

#[cfg(test)]
mod exit_tests_r4 {
    use crate::runtime::tests_exits_r3::*;
    #[tokio::test]
    async fn dm_refusal_masks_before_sending() {
        let (_dir, _core, fake, shared) = rig();
        let m = shared
            .http
            .create_message(twilight_model::id::Id::new(42))
            .content("answer")
            .await
            .unwrap()
            .model()
            .await
            .unwrap();
        shared
            .tell_replier(&m, &format!("Your answer did not count: {VALUE}"))
            .await;
        let text = &fake.messages(42).last().unwrap().content.clone();
        assert!(!text.contains(VALUE), "{text}");
        assert!(text.contains("[redacted:"), "{text}");
    }
}

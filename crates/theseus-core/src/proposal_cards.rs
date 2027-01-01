//! The owner's cards about the people Jev proposes (issue 68): what each says, in which order they come, and ten at a
//! time. `ontology.proposals_offer` posts the first ten, a press of **Ten more** the next; either posts to the owner's
//! direct messages alone and answers nothing. An answer is a press, judged as the cockpit's is
//! (`theseus-discord`'s `proposal_press`).
//!
//! - **The order.** First those he does not have who came up in two conversations or more, one card each, the most
//!   conversations first. Then those he has already, and last the names that came up once: both ten to a card, every
//!   name listed, with **Accept all** or **Reject all**, and **One by one** for a card each.
//! - **What is quoted** ([`quotes`]): up to two sentences that name the person, from the lines Jev kept with the
//!   proposal, else from the conversations themselves, where and when they were said. Masked first and cut by
//!   `scrub::safe`. Never from an erased conversation or a message Jev marked `secret`, and never a sentence that
//!   names, or is by, a person on the owner's never list. A place is told by its name or its kind, never by an id.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use theseus_protocol::OntologyPersonProposals as Person;

use crate::history_tool::{category, exclude};
use crate::judge::people::{self, Line};
use crate::proposals_offer::{card_text, target_of};
use crate::rpc::PersonProposal;
use crate::scrub::safe;
use crate::secrets::look::clean;
use crate::Core;

/// The cards one call, or one press of "Ten more", posts at most.
pub const BATCH: usize = 10;
/// The people one card lists at most, and the least it is worth one for.
const TOGETHER: usize = 10;
const TOGETHER_MIN: usize = 3;
/// A person's own card quotes this many sentences, each this long; a card of several one short one each.
const QUOTES: (usize, usize) = (2, 220);
const QUOTE_SHORT: (usize, usize) = (1, 90);

/// One posting at a time, so a button pressed twice posts the next ten once.
static POSTING: Mutex<()> = Mutex::new(());

/// What one posting did.
#[derive(Debug, Default)]
pub struct Posted {
    pub cards: usize,
    pub people: usize,
    /// People who have a card already, from this going-through.
    pub again: usize,
    /// People who wait beyond these cards.
    pub left: usize,
    /// Proposals of the owner's and his agents' names, never carded.
    pub hidden: u32,
}

/// One card: a person, or several answered as one (`true`: accepted, `false`: rejected).
enum Card<'a> {
    One(&'a Person),
    Many(bool, &'a [&'a Person]),
}

/// Post the next `limit` cards, of the people no card was posted about since `since`, and the button for more.
pub fn post(core: &Core, since: u64, limit: usize, min: f64) -> Result<Posted> {
    let _one = POSTING.lock().unwrap_or_else(PoisonError::into_inner);
    let w = core.people_waiting(min)?;
    let carded = |g: &Person| {
        let at = crate::mcp::offer::card_at(&core.store, &target_of(&g.key, &g.judgments));
        at.is_some_and(|at| at >= since)
    };
    let (again, due): (Vec<&Person>, Vec<&Person>) = w.people.iter().partition(|g| carded(g));
    let (have, new): (Vec<&Person>, Vec<&Person>) = due.iter().copied().partition(|g| !g.new);
    let (once, often): (Vec<&Person>, Vec<&Person>) = new.into_iter().partition(|g| g.sessions < 2);
    let mut cards: Vec<Card> = often.iter().map(|g| Card::One(g)).collect();
    for (accept, list) in [(true, &have), (false, &once)] {
        for some in list.chunks(TOGETHER) {
            match some.len() < TOGETHER_MIN {
                true => cards.extend(some.iter().map(|g| Card::One(g))),
                false => cards.push(Card::Many(accept, some)),
            }
        }
    }
    let mut done = Posted {
        again: again.len(),
        hidden: w.hidden,
        ..Default::default()
    };
    let q = Quoting::new(core, &w.kept)?;
    for c in cards.iter().take(limit) {
        done.people += put(core, c, &q)?;
        done.cards += 1;
    }
    done.left = due.len() - done.people;
    if done.left > 0 {
        let text = format!(
            "📇 {} posted. {} wait beyond them.",
            count(done.cards, "card"),
            people_words(done.left)
        );
        let more = format!("{since}:{}", (min * 100.0) as u32);
        stage(
            core,
            json!({"kind": "proposal_card", "text": text, "more": more}),
        )?;
    }
    Ok(done)
}

/// A press of "Ten more", which carries what its card was made with: the next ten.
pub fn more(core: &Core, was: &str) -> Result<Posted> {
    let (since, min) = was.split_once(':').ok_or_else(|| anyhow!("not a card"))?;
    post(core, since.parse()?, BATCH, min.parse::<f64>()? / 100.0)
}

/// The people of the card `id` whose proposals still are what it showed, and how many it listed.
pub fn members(core: &Core, id: &str) -> Result<(Vec<Person>, usize)> {
    let (now, _, listed) = still(core, id)?;
    Ok((now, listed))
}

/// A press of "One by one": a card for each person the card `id` lists who still waits.
pub fn each(core: &Core, id: &str) -> Result<usize> {
    let _one = POSTING.lock().unwrap_or_else(PoisonError::into_inner);
    let (now, kept, _) = still(core, id)?;
    let q = Quoting::new(core, &kept)?;
    for g in &now {
        put(core, &Card::One(g), &q)?;
    }
    Ok(now.len())
}

/// The people the card `id` listed who still wait as it showed them, what is kept of them, and how many it listed.
fn still(core: &Core, id: &str) -> Result<(Vec<Person>, HashMap<String, PersonProposal>, usize)> {
    let listed: HashSet<String> = core.store.get_meta(&card_key(id))?.unwrap_or_default();
    let mut w = core.people_waiting(0.0)?;
    (w.people).retain(|g| listed.contains(&target_of(&g.key, &g.judgments)));
    Ok((w.people, w.kept, listed.len()))
}

fn card_key(id: &str) -> String {
    format!("people.card.{id}")
}

pub(crate) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

pub fn people_words(n: usize) -> String {
    match n {
        1 => "1 person".into(),
        _ => format!("{n} people"),
    }
}

/// One card posted, and its people marked as carded: how many they are.
fn put(core: &Core, card: &Card, q: &Quoting) -> Result<usize> {
    let (people, body): (&[&Person], Value) = match card {
        Card::One(g) => (
            std::slice::from_ref(g),
            json!({"kind": "proposal_card", "key": g.key, "ambiguous": !g.ambiguous.is_empty(),
                   "judgments": g.judgments, "text": card_text(g, &q.of(g, QUOTES))}),
        ),
        Card::Many(accept, some) => {
            let listed: Vec<String> = (some.iter())
                .map(|g| target_of(&g.key, &g.judgments))
                .collect();
            let id = target_of("", &listed).replace("proposal::", "");
            core.store.put_meta(&card_key(&id), &listed)?;
            (
                some,
                json!({"kind": "proposal_card", "group": id, "accept": accept,
                       "text": many_text(*accept, some, q)}),
            )
        }
    };
    stage(core, body)?;
    for g in people {
        crate::mcp::offer::card_staged(&core.store, &target_of(&g.key, &g.judgments));
    }
    Ok(people.len())
}

fn stage(core: &Core, body: Value) -> Result<()> {
    let (post, frame) = core.outbox.stage_to_operator(None, body)?;
    core.store.append(&frame)?;
    core.outbox.posted(&post);
    Ok(())
}

/// The words of a card that lists several people.
fn many_text(accept: bool, some: &[&Person], q: &Quoting) -> String {
    let n = some.len();
    let mut out = match accept {
        true => format!("👥 **{n} people you have already**, in more conversations"),
        false => format!("👥 **{n} names that came up once**, of nobody you have"),
    };
    for g in some {
        out.push_str(&format!("\n- **{}**", clean(&g.name)));
        if g.sessions > 1 {
            out.push_str(&format!(" · {} conversations", g.sessions));
        }
        match q.of(g, QUOTE_SHORT).pop() {
            Some((words, _, day)) => out.push_str(&format!(" · {day} · “{words}”")),
            None => out.push_str(" · no sentence found"),
        }
    }
    out.push_str(match accept {
        true => "\n**Accept all** files those conversations under them.",
        false => {
            "\n**Reject all** records a no for these; a name that comes up again is asked again."
        }
    });
    out.push_str(" **One by one** gives each a card.");
    out
}

/// What the quotes are read with.
struct Quoting<'a> {
    core: &'a Core,
    kept: &'a HashMap<String, PersonProposal>,
    /// The names on the owner's never list, as [`spaced`] has them.
    never: Vec<String>,
    /// Leaves out what Jev marked as a secret.
    secret: exclude::Exclude,
}

/// A sentence, where it was said and on which day.
pub(crate) type Quote = (String, String, String);

impl<'a> Quoting<'a> {
    fn new(core: &'a Core, kept: &'a HashMap<String, PersonProposal>) -> Result<Self> {
        let o = core.runner.ontology.snapshot(&core.store)?;
        let held = (o.categories())
            .filter(|c| {
                c.kind() == theseus_ontology::person::KIND && category::on_never_list(core, c)
            })
            .flat_map(|c| {
                let aliases = theseus_ontology::handles_of(c).into_iter();
                let aliases = aliases.filter_map(|h| h.strip_prefix("name:").map(str::to_string));
                aliases.chain([c.name.clone()]).collect::<Vec<_>>()
            });
        let never = (core.never_people().into_iter().chain(held))
            .map(|n| spaced(&n))
            .filter(|n| !n.trim().is_empty())
            .collect();
        let secret = exclude::Terms::parse(Some("secret")).map_err(|e| anyhow!(e))?;
        Ok(Self {
            core,
            kept,
            never,
            secret: exclude::Exclude::new(secret),
        })
    }

    /// Up to `most` sentences of `chars` characters that name `g`: from the lines Jev kept, newest proposal first,
    /// else from the conversations. Those with the whole name come before those with a word of it.
    fn of(&self, g: &Person, (most, chars): (usize, usize)) -> Vec<Quote> {
        let store = &self.core.store;
        let kept = || g.judgments.iter().filter_map(|j| self.kept.get(j));
        let mut talks: Vec<&str> = Vec::new();
        for p in kept().filter(|p| !exclude::erased(store, &p.session)) {
            if !talks.contains(&p.session.as_str()) {
                talks.push(&p.session);
            }
        }
        let evidence = kept()
            .filter(|p| talks.contains(&p.session.as_str()))
            .flat_map(|p| p.evidence.iter().zip(&p.nodes).map(|(l, n)| line(l, n)))
            .collect::<Vec<Line>>();
        let found = self.naming(g, &evidence, most, chars);
        if !found.is_empty() {
            return found;
        }
        for sid in talks {
            let nodes = store.session_nodes(sid).unwrap_or_default();
            let nodes = crate::import::shown(store, nodes).unwrap_or_default();
            let mut lines = people::lines(&nodes);
            lines.reverse();
            let found = self.naming(g, &lines, most, chars);
            if !found.is_empty() {
                return found;
            }
        }
        Vec::new()
    }

    fn naming(&self, g: &Person, lines: &[Line], most: usize, chars: usize) -> Vec<Quote> {
        let whole = spaced(&g.name);
        let mut parts: Vec<String> = (whole.split(' ').filter(|w| w.chars().count() > 2))
            .map(spaced)
            .collect();
        let handles = g.handles.iter().filter_map(|h| h.split_once(':'));
        parts.extend(handles.map(|(_, v)| spaced(v)).filter(|v| v.len() > 4));
        let mut out: Vec<Quote> = Vec::new();
        for names in [std::slice::from_ref(&whole), &parts[..]] {
            for l in lines {
                if self.held_back(&spaced(&l.author)) || self.secret.node(&self.core.store, &l.node)
                {
                    continue;
                }
                let text = crate::scrub::leave_unmaskable_out(&self.core.scrubber.scrub(&l.text).0);
                for s in sentences(&text) {
                    let said = spaced(s);
                    let Some(name) = names.iter().find(|n| said.contains(n.as_str())) else {
                        continue;
                    };
                    let words = around(s, name, chars);
                    if self.held_back(&said) || out.iter().any(|q| q.0 == words) {
                        continue;
                    }
                    let Some((place, day)) = self.source(&l.node) else {
                        continue;
                    };
                    out.push((words, place, day));
                    if out.len() == most {
                        return out;
                    }
                }
            }
        }
        out
    }

    fn held_back(&self, said: &str) -> bool {
        self.never.iter().any(|n| said.contains(n.as_str()))
    }

    /// Where and when the message `node` was said; none when it is gone.
    fn source(&self, node: &str) -> Option<(String, String)> {
        let (_, n) = self.core.store.get_node(node).ok().flatten()?;
        if matches!(n.body, crate::node::Body::Erased { .. }) {
            return None;
        }
        let now = theseus_protocol::now_unix_ms();
        let day = crate::project::stage::day(n.created_at_ms, now);
        Some((self.place(&n.session_id), day))
    }

    /// A conversation's place as a person calls it: its name, or its kind when all there is for one is an id.
    fn place(&self, sid: &str) -> String {
        let r = self
            .core
            .store
            .get_session::<crate::session::SessionRecord>(sid);
        let Some(i) = r.ok().flatten().and_then(|r| r.imported) else {
            let name = self.core.runner.place_name(sid);
            return match name {
                n if n.ends_with("the CLI or the web UI") => "the terminal or the web page".into(),
                n if n.contains(':') || n.contains(sid) => "a place without a name".into(),
                n => clean(&n),
            };
        };
        let name = i.place.name.as_deref().unwrap_or_default();
        match (
            i.place.kind.as_str(),
            name.split_once('#'),
            name.strip_prefix("Cron: "),
        ) {
            (_, _, Some(job)) => format!("the job {}", clean(job)),
            ("slack-channel" | "discord-channel", Some((_, channel)), _) => {
                format!("#{}", clean(channel))
            }
            ("slack-channel", ..) => "a Slack channel".into(),
            ("discord-channel", ..) => "a Discord channel".into(),
            ("dm", ..) => "a direct message".into(),
            ("cron" | "heartbeat", ..) => "a job of an agent".into(),
            ("file", ..) => "a note of an agent".into(),
            _ => "the terminal".into(),
        }
    }
}

/// An evidence line (`author: text`) and its message's id, as a line.
fn line(said: &str, node: &str) -> Line {
    let (author, text) = said.split_once(": ").unwrap_or(("", said));
    Line {
        node: node.into(),
        author: author.into(),
        text: text.into(),
    }
}

/// `text`'s words folded, each between single spaces, so a name is found in it as whole words.
fn spaced(text: &str) -> String {
    let folded = people::fold(text);
    let words: Vec<&str> = people::name_words(&folded).collect();
    format!(" {} ", words.join(" "))
}

/// A text's sentences: its lines, each split after a stop, question or exclamation mark that a space follows.
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .flat_map(|l| {
            let mut stop = false;
            l.split_inclusive(move |c: char| {
                let end = stop && c == ' ';
                stop = matches!(c, '.' | '!' | '?');
                end
            })
        })
        .map(|s| s.trim_matches(|c: char| c.is_whitespace() || "-•#>*".contains(c)))
        .filter(|s| !s.is_empty())
}

/// At most about `max` characters of `s` around `name` (as [`spaced`] has it), on one line, without the marks that
/// would draw, link or mention anything.
fn around(s: &str, name: &str, max: usize) -> String {
    let first = name.split_whitespace().next().unwrap_or_default();
    let at = people::name_words(s).find(|w| w.to_lowercase() == first);
    let at = at.map_or(0, |w| w.as_ptr() as usize - s.as_ptr() as usize);
    let lead = safe::tail(&s[..at], max / 3);
    let mut out = match lead {
        (l, true) => format!("…{}", l.split_once(' ').map_or(l, |(_, l)| l)),
        (l, false) => l.to_string(),
    };
    let rest = max.saturating_sub(out.chars().count());
    out.push_str(&safe::head_marked(&s[at..], rest));
    for (mark, plain) in [("https://", ""), ("http://", ""), ("[", "("), ("]", ")")] {
        out = out.replace(mark, plain);
    }
    out.retain(|c| !matches!(c, '*' | '`' | '|' | '<' | '>' | '~'));
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_sentence_by_sentence() {
        let got: Vec<&str> = sentences("- Built v1.2. Wren Hale read it!\n\n> Lunch?").collect();
        assert_eq!(got, ["Built v1.2.", "Wren Hale read it!", "Lunch?"]);
    }

    #[test]
    fn a_long_sentence_is_cut_around_the_name_and_draws_nothing() {
        let s = format!(
            "{} **Wren** [said](https://x.example) <@1> {}",
            "before ".repeat(30),
            "after ".repeat(60)
        );
        let got = around(&s, &spaced("Wren"), 90);
        assert!(got.starts_with('…') && got.ends_with('…'), "{got}");
        assert!(got.contains("Wren (said)(x.example) @1"), "{got}");
        assert!(got.chars().count() <= 92, "{got}");
    }

    #[test]
    fn a_name_is_whole_words_in_any_case() {
        assert!(spaced("Ask WREN-Hale's team").contains(&spaced("Wren Hale")));
        assert!(!spaced("the Wrenley meter").contains(&spaced("Wren")));
    }
}

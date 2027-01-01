//! The owner's cards about the people Jev proposes (issue 68), ten at a time: `ontology.proposals_offer` posts the
//! first, a press of **Ten more** the next, to the owner's direct messages alone. They answer nothing: a press does,
//! judged as the cockpit's is (`theseus-discord`'s `proposal_press`).
//!
//! - **The order.** Those he does not have who came up more than once, a card each; then those he has already, and
//!   the names that came up once, ten to a card, each named, with one answer for all or **One by one**.
//! - **What a card stands for** ([`still`]): its people while their proposals are just those it showed.
//! - **The quotes** ([`Quoting`]): sentences that name the person, from the messages Jev kept with the proposal, else
//!   from the conversations, masked before they are cut. Never an erased message, one Jev marked `secret`, or a
//!   sentence by or about someone on the never list. A place is told by its name or kind, never by an id.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use theseus_protocol::OntologyPersonProposals as Person;

use crate::history_tool::{category, exclude};
use crate::judge::people;
use crate::mcp::offer::{card_at, card_staged};
use crate::proposals_offer::{card_text, target_of};
use crate::scrub::{safe, Cuts};
use crate::secrets::look::clean;
use crate::Core;

/// The cards one posting brings, and the people one card lists, at most.
pub const TEN: usize = 10;

/// One posting at a time, so a button pressed twice brings the next ten once.
static POSTING: Mutex<()> = Mutex::new(());

/// What one posting did: its cards, the people on them, those who had a card already and those who wait beyond.
#[derive(Debug, Default)]
pub struct Posted {
    pub cards: usize,
    pub people: usize,
    pub again: usize,
    pub left: usize,
    /// Proposals of the owner's and his agents' names, never carded.
    pub hidden: u32,
}

/// Each proposal's conversation and the messages Jev kept with it, by judgment.
pub type Kept = HashMap<String, (String, Vec<String>)>;

/// Post the next `limit` cards, of the people no card was posted about since `since`, and the button for more.
pub fn post(core: &Core, since: u64, limit: usize, min: f64) -> Result<Posted> {
    let _one = POSTING.lock().unwrap_or_else(PoisonError::into_inner);
    let (people, kept, hidden) = core.people_waiting(min)?;
    let carded = |g: &&Person| card_at(&core.store, &target(g)).is_some_and(|at| at >= since);
    let (again, due): (Vec<&Person>, Vec<&Person>) = people.iter().partition(carded);
    let (alone, rest): (Vec<&Person>, Vec<&Person>) =
        (due.iter().copied()).partition(|g| (g.new && g.sessions > 1) || !g.first_names.is_empty());
    let (have, once): (Vec<&Person>, Vec<&Person>) = rest.into_iter().partition(|g| !g.new);
    let cards = (alone
        .chunks(1)
        .chain(have.chunks(TEN))
        .chain(once.chunks(TEN)))
    .take(limit);
    let mut done = Posted {
        again: again.len(),
        hidden,
        ..Default::default()
    };
    let q = Quoting::new(core, &kept)?;
    for c in cards {
        put(core, c, &q)?;
        done.cards += 1;
        done.people += c.len();
    }
    done.left = due.len() - done.people;
    if done.left > 0 {
        let text = format!("📇 {} beyond these wait.", people_count(done.left));
        let more = format!("prop:M:{since}:{min}");
        stage(core, json!({"text": text, "row": [[more, "Ten more"]]}))?;
    }
    Ok(done)
}

/// A press of "Ten more", with what its button carries: `post`'s `since` and `min`.
pub fn more(core: &Core, was: &str) -> Result<Posted> {
    let (since, min) = was.split_once(':').ok_or_else(|| anyhow!("not a card"))?;
    post(core, since.parse()?, TEN, min.parse()?)
}

/// The people the card `id` listed who still wait with just the proposals it showed, and what is kept of them.
pub fn still(core: &Core, id: &str) -> Result<(Vec<Person>, Kept)> {
    let listed: HashSet<String> = (core.store.get_meta(&card_key(id))?).unwrap_or_default();
    let (mut people, kept, _) = core.people_waiting(0.0)?;
    people.retain(|g| listed.contains(&target(g)));
    Ok((people, kept))
}

/// A press of "One by one": a card for each of them.
pub fn each(core: &Core, id: &str) -> Result<usize> {
    let (people, kept) = still(core, id)?;
    let q = Quoting::new(core, &kept)?;
    people.iter().try_for_each(|g| put(core, &[g], &q))?;
    Ok(people.len())
}

fn card_key(id: &str) -> String {
    format!("people.card.{id}")
}

pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn people_count(n: usize) -> String {
    count(n, "person", "people")
}

fn target(g: &Person) -> String {
    target_of(&g.key, &g.judgments)
}

/// One card posted, about one person or several, and each marked as carded.
fn put(core: &Core, people: &[&Person], q: &Quoting) -> Result<()> {
    let id = uuid::Uuid::now_v7().simple().to_string();
    let listed: Vec<String> = people.iter().map(|g| target(g)).collect();
    core.store.put_meta(&card_key(&id), &listed)?;
    let (text, row) = match people {
        // A bare first name that several people hold is never accepted in bulk.
        [g] if !g.ambiguous.is_empty() => (card_text(g, &q.of(g, 2, 220)), vec!["Reject"]),
        [g] => (card_text(g, &q.of(g, 2, 220)), vec!["Accept", "Reject"]),
        _ => {
            let all = if people[0].new {
                "Reject all"
            } else {
                "Accept all"
            };
            (list_text(people, all, q), vec![all, "One by one"])
        }
    };
    let row: Vec<[String; 2]> = (row.iter())
        .map(|w| [format!("prop:{}:{id}", &w[..1]), w.to_string()])
        .collect();
    stage(core, json!({"text": text, "row": row}))?;
    listed.iter().for_each(|t| card_staged(&core.store, t));
    Ok(())
}

fn stage(core: &Core, mut body: Value) -> Result<()> {
    body["kind"] = json!("proposal_card");
    let (post, frame) = core.outbox.stage_to_operator(None, body)?;
    core.store.append(&frame)?;
    core.outbox.posted(&post);
    Ok(())
}

/// The words of a card that lists several people.
fn list_text(people: &[&Person], answer: &str, q: &Quoting) -> String {
    let (who, does) = match answer {
        "Accept all" => (
            "people you have already",
            "files these conversations under them",
        ),
        _ => (
            "names that came up once",
            "records a no; one that comes up again is asked again",
        ),
    };
    let mut out = format!("👥 **{} {who}**", people.len());
    for g in people {
        let times = match g.sessions {
            0 | 1 => String::new(),
            n => format!(", {n} conversations"),
        };
        let said = match q.of(g, 1, 90).pop() {
            Some((words, _, day)) => format!("{day} “{words}”"),
            None => "no sentence found".into(),
        };
        out.push_str(&format!("\n- **{}**{times}: {said}", clean(&g.name)));
    }
    out + &format!("\n**{answer}** {does}. **One by one** gives each a card.")
}

/// A sentence, where it was said and on which day.
pub(crate) type Quote = (String, String, String);

/// What quotes are read with: the never list's names as [`spaced`] has them, the filter of Jev's `secret` mark, and
/// the secrets known now.
struct Quoting<'a> {
    core: &'a Core,
    kept: &'a Kept,
    never: Vec<String>,
    secret: exclude::Exclude,
    cuts: Cuts,
}

impl<'a> Quoting<'a> {
    fn new(core: &'a Core, kept: &'a Kept) -> Result<Self> {
        let o = core.runner.ontology.snapshot(&core.store)?;
        let held = (o.categories()).filter(|c| {
            c.kind() == theseus_ontology::person::KIND && category::on_never_list(core, c)
        });
        let never = held.map(|c| c.name.clone()).chain(core.never_people());
        let secret = exclude::Terms::parse(Some("secret")).map_err(|e| anyhow!(e))?;
        Ok(Self {
            core,
            kept,
            never: never.map(|n| spaced(&n)).collect(),
            secret: exclude::Exclude::new(secret),
            cuts: Cuts::live(),
        })
    }

    /// Up to `most` sentences of about `chars` characters that name `g`, the newest proposal's first.
    fn of(&self, g: &Person, most: usize, chars: usize) -> Vec<Quote> {
        let store = &self.core.store;
        let mut out = Vec::new();
        let kept: Vec<_> = g
            .judgments
            .iter()
            .filter_map(|j| self.kept.get(j))
            .collect();
        for id in kept.iter().flat_map(|k| &k.1) {
            let node = store.get_node(id).ok().flatten();
            self.naming(g, node.as_slice(), (most, chars), &mut out);
        }
        for (sid, _) in kept {
            if out.is_empty() {
                let nodes = store.session_nodes(sid).unwrap_or_default();
                // Each by its newest record: an erased one is its tombstone.
                let newest =
                    |(_, n): (u64, crate::node::Node)| store.get_node(&n.id).ok().flatten();
                let nodes: Vec<_> = nodes.into_iter().filter_map(newest).collect();
                self.naming(g, &nodes, (most, chars), &mut out);
            }
        }
        out
    }

    /// The sentences of `nodes` that name `g` by the whole name or a word of it, added to `out` until it has `most`.
    fn naming(
        &self,
        g: &Person,
        nodes: &[(u64, crate::node::Node)],
        (most, chars): (usize, usize),
        out: &mut Vec<Quote>,
    ) {
        let whole = spaced(&g.name);
        let parts: Vec<String> = (whole.split(' '))
            .filter(|w| w.chars().count() > 2)
            .map(spaced)
            .collect();
        let never = |said: &str| self.never.iter().any(|n| said.contains(n.as_str()));
        for l in people::lines(nodes) {
            let Some((_, n)) = nodes.iter().find(|(_, n)| n.id == l.node) else {
                continue;
            };
            if never(&spaced(&l.author)) || self.secret.node(&self.core.store, &l.node) {
                continue;
            }
            let text = crate::scrub::leave_unmaskable_out(self.cuts.mask(&l.text).text());
            // A word of the name speaks for it only where the whole name is not said: two people share a first name.
            let names = match spaced(&text).contains(&whole) {
                true => std::slice::from_ref(&whole),
                false => &parts[..],
            };
            for s in sentences(&text) {
                let said = spaced(s);
                let name = names.iter().find(|n| said.contains(n.as_str()));
                let Some(name) = name.filter(|_| out.len() < most && !never(&said)) else {
                    continue;
                };
                let words = around(s, name, chars);
                if out.iter().all(|q| q.0 != words) {
                    let day = crate::project::stage::day(
                        n.created_at_ms,
                        theseus_protocol::now_unix_ms(),
                    );
                    out.push((words, self.place(&n.session_id), day));
                }
            }
        }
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
                n if n.contains(sid) => "the terminal or the web page".into(),
                n if n.contains(':') => "a place without a name".into(),
                n => clean(&n),
            };
        };
        let name = i.place.name.unwrap_or_default();
        match (
            i.place.kind.as_str(),
            name.split_once('#'),
            name.strip_prefix("Cron: "),
        ) {
            (_, _, Some(job)) => clean(job),
            ("slack-channel" | "discord-channel", Some((_, channel)), _) => {
                format!("#{}", clean(channel))
            }
            ("dm", ..) => "a direct message".into(),
            ("cli", ..) => "the terminal".into(),
            ("file", ..) => "an agent's note".into(),
            ("cron" | "heartbeat", ..) => "an agent's job".into(),
            (kind, ..) => format!("a {}", kind.replace('-', " ")),
        }
    }
}

/// `text`'s words folded, each between single spaces, so a name is found in it as whole words.
fn spaced(text: &str) -> String {
    let folded = people::fold(text);
    format!(
        " {} ",
        people::name_words(&folded).collect::<Vec<_>>().join(" ")
    )
}

/// A text's sentences: its lines, each split after a stop, a question or an exclamation mark and a space.
fn sentences(text: &str) -> Vec<&str> {
    let ends = [". ", "! ", "? "];
    let mut out: Vec<&str> = text.lines().collect();
    for end in ends {
        out = out
            .into_iter()
            .flat_map(|s| s.split_inclusive(end))
            .collect();
    }
    let edge = |c: char| c.is_whitespace() || "-•#>*".contains(c);
    out.into_iter().map(|s| s.trim_matches(edge)).collect()
}

/// About `max` characters of `s` around `name` (as [`spaced`] has it), without the marks that draw, link or mention.
fn around(s: &str, name: &str, max: usize) -> String {
    let at = people::name_words(s).find(|w| name.split(' ').nth(1) == Some(&people::fold(w)));
    let at = at.map_or(0, |w| w.as_ptr() as usize - s.as_ptr() as usize);
    let (lead, cut) = safe::tail(&s[..at], max / 3);
    let rest = safe::head_marked(&s[at..], max - lead.chars().count());
    let mut out = format!("{}{lead}{rest}", if cut { "…" } else { "" });
    out = out.replace("https://", "").replace("http://", "");
    out.retain(|c| !"*`|<>~[]".contains(c));
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_sentence_by_sentence() {
        let got = sentences("- Built v1.2. Wren Hale read it!\n> Lunch?");
        assert_eq!(got, ["Built v1.2.", "Wren Hale read it!", "Lunch?"]);
    }

    #[test]
    fn a_long_sentence_is_cut_around_the_name_and_draws_nothing() {
        let (a, b) = ("before ".repeat(30), "after ".repeat(60));
        let s = format!("{a} **Wren** [said](https://x.example) <@1> {b}");
        let got = around(&s, &spaced("Wren"), 90);
        assert!(got.starts_with('…') && got.ends_with('…'), "{got}");
        assert!(got.contains("Wren said(x.example) @1"), "{got}");
        assert!(got.chars().count() <= 92, "{got}");
    }

    #[test]
    fn a_name_is_whole_words_in_any_case() {
        assert!(spaced("Ask WREN-Hale's team").contains(&spaced("Wren Hale")));
        assert!(!spaced("the Wrenley meter").contains(&spaced("Wren")));
    }
}

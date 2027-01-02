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

/// One posting at a time.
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
    bring(core, since, limit, min)
}

/// A press that brings cards, once however often its button is pressed: none when they were brought before.
fn once<T>(core: &Core, press: &str, bring: impl FnOnce() -> Result<T>) -> Result<Option<T>> {
    let _one = POSTING.lock().unwrap_or_else(PoisonError::into_inner);
    let press = format!("people.press.{press}");
    if card_at(&core.store, &press).is_some() {
        return Ok(None);
    }
    let brought = bring()?;
    card_staged(&core.store, &press);
    Ok(Some(brought))
}

fn bring(core: &Core, since: u64, limit: usize, min: f64) -> Result<Posted> {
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
        let more = format!("prop:M:{since}:{min}:{}", uuid::Uuid::now_v7().simple());
        stage(core, text, json!([[more, "Ten more"]]))?;
    }
    Ok(done)
}

/// A press of "Ten more", with what its button carries: `post`'s `since` and `min`, and the button's own id.
pub fn more(core: &Core, was: &str) -> Result<Option<Posted>> {
    let [since, min, _] = was.split(':').collect::<Vec<_>>()[..] else {
        return Err(anyhow!("not a card"));
    };
    let (since, min) = (since.parse()?, min.parse()?);
    once(core, was, || bring(core, since, TEN, min))
}

/// The people the card `id` listed who still wait with just the proposals it showed, and what is kept of them.
pub fn still(core: &Core, id: &str) -> Result<(Vec<Person>, Kept)> {
    let listed: HashSet<String> = (core.store.get_meta(&card_key(id))?).unwrap_or_default();
    let (mut people, kept, _) = core.people_waiting(0.0)?;
    people.retain(|g| listed.contains(&target(g)));
    Ok((people, kept))
}

/// A press of "One by one": a card for each of them.
pub fn each(core: &Core, id: &str) -> Result<Option<usize>> {
    once(core, id, || {
        let (people, kept) = still(core, id)?;
        let q = Quoting::new(core, &kept)?;
        people.iter().try_for_each(|g| put(core, &[g], &q))?;
        Ok(people.len())
    })
}

/// Whether a message the card `id` quotes was erased since: the card is not to be answered with its words on it.
pub fn quote_gone(core: &Core, id: &str) -> Result<bool> {
    let key = format!("{}.quoted", card_key(id));
    let quoted: Vec<String> = core.store.get_meta(&key)?.unwrap_or_default();
    let gone = |id: &String| {
        let n = core.store.get_node(id)?;
        anyhow::Ok(n.is_none_or(|(_, n)| matches!(n.body, crate::node::Body::Erased { .. })))
    };
    Ok(quoted
        .iter()
        .map(gone)
        .collect::<Result<Vec<_>>>()?
        .contains(&true))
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
    (core.store).put_meta(&format!("{}.quoted", card_key(&id)), &q.quoted.take())?;
    let row: Vec<[String; 2]> = (row.iter())
        .map(|w| [format!("prop:{}:{id}", &w[..1]), w.to_string()])
        .collect();
    stage(core, text, json!(row))?;
    listed.iter().for_each(|t| card_staged(&core.store, t));
    Ok(())
}

fn stage(core: &Core, text: String, row: Value) -> Result<()> {
    let (post, frame) = core.outbox.stage_to_operator(
        None,
        json!({"kind": "proposal_card", "text": text, "row": row}),
    )?;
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
    /// The messages quoted since this was last taken.
    quoted: std::cell::RefCell<Vec<String>>,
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
            quoted: Default::default(),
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

    /// The sentences of `nodes` that name `g` ([`named`]), added to `out` until it has `most`.
    fn naming(
        &self,
        g: &Person,
        nodes: &[(u64, crate::node::Node)],
        (most, chars): (usize, usize),
        out: &mut Vec<Quote>,
    ) {
        let name: Vec<&str> = people::name_words(&g.name).collect();
        let never = |said: &str| self.never.iter().any(|n| said.contains(n.as_str()));
        for l in people::lines(&self.core.store, nodes) {
            let Some((_, n)) = nodes.iter().find(|(_, n)| n.id == l.node) else {
                continue;
            };
            if never(&spaced(&l.author)) || self.secret.node(&self.core.store, &l.node) {
                continue;
            }
            let text = crate::scrub::leave_unmaskable_out(self.cuts.mask(&l.text).text());
            let sentences = sentences(&text);
            // Where the message says the whole name, a word of it alone may be somebody else's; and so is a word that
            // it gives somebody else anywhere ("Pell Marsh").
            let whole =
                name.len() > 1 && (sentences.iter()).any(|s| named(s, &name, true, &[]).is_some());
            let shared: Vec<&str> = sentences.iter().flat_map(|s| theirs(s, &name)).collect();
            for s in sentences {
                let at = named(s, &name, whole, &shared)
                    .filter(|_| out.len() < most && !never(&spaced(s)));
                let Some(at) = at else {
                    continue;
                };
                let words = around(s, at, chars);
                if out.iter().all(|q| q.0 != words) {
                    let day = crate::project::stage::day(
                        n.created_at_ms,
                        theseus_protocol::now_unix_ms(),
                    );
                    out.push((words, self.place(&n.session_id), day));
                    self.quoted.borrow_mut().push(l.node.clone());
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

/// `text`'s words folded, each between single spaces, so a name of the never list is found in it however written.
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

/// Where `s` names the person, written as the name is: the `whole` name, or a word of it that can hardly be anything
/// else. He decides by it, so a doubtful one is none: the word has its capital, not merely as the first of the
/// sentence ("Will you come"), and the message gives it to nobody else (`shared`, as [`theirs`] finds them).
fn named(s: &str, name: &[&str], whole: bool, shared: &[&str]) -> Option<usize> {
    let said: Vec<&str> = people::name_words(s).collect();
    let alone = |i: usize| {
        let w = said[i];
        let sure = if capital(w) { i > 0 } else { name.len() == 1 };
        name.contains(&w) && w.len() > 2 && sure && !shared.contains(&w)
    };
    let at = match whole {
        true => said.windows(name.len()).position(|w| w == name),
        false => (0..said.len()).find(|i| alone(*i)),
    }?;
    Some(said[at].as_ptr() as usize - s.as_ptr() as usize)
}

fn capital(w: &str) -> bool {
    w.starts_with(char::is_uppercase)
}

/// The words of `name` that `s` has beside a capitalised word that is not of it: somebody else's there, or so they may be.
fn theirs<'s>(s: &'s str, name: &[&str]) -> Vec<&'s str> {
    let said: Vec<&str> = people::name_words(s).collect();
    let other = |w: Option<&&str>| w.is_some_and(|w| capital(w) && !name.contains(w));
    (0..said.len())
        .filter(|&i| name.contains(&said[i]))
        .filter(|&i| other(said.get(i + 1)) || i > 0 && other(said.get(i - 1)))
        .map(|i| said[i])
        .collect()
}

/// About `max` characters of `s` around `at`, without the marks that draw, link or mention.
fn around(s: &str, at: usize, max: usize) -> String {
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
        let got = around(&s, s.find("Wren").unwrap(), 90);
        assert!(got.starts_with('…') && got.ends_with('…'), "{got}");
        assert!(got.contains("Wren said(x.example) @1"), "{got}");
        assert!(got.chars().count() <= 92, "{got}");
    }

    /// The review's two examples and their like: nothing is quoted that may be of somebody, or something, else.
    #[test]
    fn a_word_of_the_name_alone_is_no_name_where_it_may_be_another() {
        fn at<'s>(s: &'s str, name: &str) -> Option<&'s str> {
            let name: Vec<&str> = people::name_words(name).collect();
            let shared: Vec<&str> = sentences(s)
                .into_iter()
                .flat_map(|s| theirs(s, &name))
                .collect();
            let found = |s: &&'s str| named(s, &name, false, &shared).is_some();
            sentences(s).into_iter().find(found)
        }
        for (said, name) in [
            ("Pell Marsh slept", "Pell Garrow"),
            ("They woke Pell Marsh", "Pell Garrow"),
            ("They woke Ivo Garrow", "Pell Garrow"),
            ("I will send it", "Will Stone"),
            ("Will you send it?", "Will Stone"),
            ("mark it as done", "Mark Long"),
            ("They met Rachel Marsh", "Rachel"),
            ("the van left", "Pell van Garrow"),
        ] {
            assert_eq!(at(said, name), None, "{said} for {name}");
        }
        for said in [
            "They met Pell Marsh. Later Pell signed.",
            "Later Pell signed. They met Pell Marsh.",
            "They met Pell Marsh. And then Pell signed.",
            "And then Pell signed. They met Pell Marsh.",
        ] {
            assert_eq!(at(said, "Pell Garrow"), None, "{said}");
        }
        let signed = "They met Ivo Marsh. And then Pell signed.";
        assert_eq!(at(signed, "Pell Garrow"), Some("And then Pell signed."));
        let crew = "they asked Will's crew";
        assert_eq!(at(crew, "Will Stone"), Some(crew));
        let login = "user pgarrow approved";
        assert_eq!(at(login, "pgarrow"), Some(login));
    }

    #[test]
    fn the_whole_name_is_its_words_in_a_row() {
        let whole = |s: &str| named(s, &["Wren", "Hale"], true, &[]).is_some();
        assert!(whole("Wren-Hale's team") && !whole("Hale met Wren") && !whole("Wrenley Hale"));
    }
}

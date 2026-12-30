//! What keeps a private matter out of what is sent (issue 160). A fault is found in somebody's private work, and a fork, a pull
//! request and an issue are public. So everything that would leave is looked at first ([`Core::contribute_private`]):
//!
//! 1. **the secrets**: a value the vault gave is never sent. That is the one check by code, and it is of the exact values.
//! 2. **Jev** is asked one question of all the rest: does it reveal something private about the owner, another person or an
//!    organization? Names, addresses, numbers and copied words decide nothing by themselves. The names this install knows that stand
//!    in the text are told him beside it ([`Known::in_text`]), and whether the project says them in public already.
//!
//! **Nothing goes unjudged.** Long text is asked about in pieces that overlap ([`pieces`]), and all of them must be clear. **Nothing
//! answers in Jev's place**: when he cannot be asked, is late, cannot be read or is not sure, it is not sent, and there is no other
//! rule to fall back on. **A verdict is for the exact text**, what Jev was told beside it, and the question ([`digest`]): the same is not asked twice,
//! and any other is.
//!
//! A refusal is told by its kind and its place, never by the words.

use std::cell::OnceCell;
use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::Digest as _;
use theseus_judge::builders::{PrivateInput, PrivateName, PrivatePart, PRIVATE_PIECE};
use theseus_store::{kinds, NewRecord};

use super::Kept;
use crate::judge::private::{Basis, Said, Silent};
use crate::rpc::Core;
use crate::rsi::join::blocking;
use crate::rsi::tree::Place;
use crate::store::Store;

/// The parts of what would leave, each with where it stands.
pub type Parts = Vec<(String, String)>;

/// The parts that are the names of files: all of them, and one by one.
pub const PATHS: &str = "the files' names";
pub const PATH: &str = "the name of a file";
/// How the part begins that holds what one file gains; its path follows.
pub const ADDED: &str = "what is added to ";

/// What stands at the end of one piece stands at the start of the next too, up to this many bytes: a sentence that a cut goes through
/// is whole in one of them.
const OVERLAP: usize = 600;
/// The most of a part's label, in characters.
const LABEL: usize = 300;
/// The room for the lines that a piece of a long part holds ([`pieces`]).
const LINES: usize = 60;
/// How many pieces are asked about at once.
const AT_ONCE: usize = 4;
/// The most parts of a piece that are asked about alone, to say where it is.
const ALONE: usize = 24;
/// The most places a refusal names.
const NAMED: usize = 4;
/// The most verdicts remembered, the newest.
const REMEMBERED: usize = 1_000;

/// The META record of the verdicts ([`Judged`]).
const JUDGED: &str = "self.contribute.judged";

/// What is about to be public, and what is known of the place it goes to.
#[derive(Clone, Default)]
pub struct Leaving {
    pub parts: Parts,
    /// What it is published as, for Jev.
    pub goes_as: &'static str,
    /// The project's own tree, as of a commit of its main: a name it holds is public.
    pub at: Option<(Place, String)>,
    /// What stands in public already where this goes.
    pub there: String,
    /// The item or the change it is of, for the record.
    pub of: String,
    /// What it is called when the owner is told that it waits for Jev; none where whoever asks is told at once.
    pub called: Option<String>,
}

/// What Jev is told a change is.
pub const CHANGE: &str = "a change to a public program: its source, its title and its text";
pub const ANSWER: &str = "a comment on a public pull request or issue";
pub const REPORT: &str = "a public report of a fault in a program";

/// Every name this install knows of somebody or something, and what it is.
#[derive(Debug, Clone, Default)]
pub struct Known {
    names: Vec<(&'static str, String)>,
}

impl Known {
    /// A name, unless it is too short to mean anybody.
    pub fn name(&mut self, is: &'static str, text: &str) {
        let text = text.trim();
        let long = text.chars().filter(|c| c.is_alphanumeric()).count() >= 3;
        if long && !self.names.iter().any(|(_, n)| n == text) {
            self.names.push((is, text.to_string()));
        }
    }

    /// The names that stand in `parts`, whole or by one word of a person's, as background for Jev; `public` answers whether one is
    /// public already. It only chooses what he is told: a name decides nothing, here or missing.
    pub fn in_text(
        &self,
        parts: &[PrivatePart],
        public: &dyn Fn(&str) -> bool,
    ) -> Vec<PrivateName> {
        let all: String = (parts.iter())
            .map(|p| format!("{}\n{}\n", p.of, p.text))
            .collect();
        let small = all.to_lowercase();
        let stands = |is: &str, name: &str| {
            let word = |w: &str| w.chars().count() >= 3 && holds(&all, w);
            holds(&small, &name.to_lowercase())
                || (is == SOMEBODY && name.split_whitespace().any(word))
        };
        (self.names.iter())
            .filter(|(is, name)| stands(is, name))
            .map(|(is, name)| PrivateName {
                name: name.clone(),
                is: (*is).to_string(),
                already_public: public(name),
            })
            .collect()
    }
}

/// What a person of the owner's is called to Jev.
const SOMEBODY: &str = "the name of somebody the owner knows";

/// Whether `text` holds `word` standing by itself: not inside a longer name.
fn holds(text: &str, word: &str) -> bool {
    let inside = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(word).any(|(i, w)| {
        let before = text[..i].chars().next_back();
        let after = text[i + w.len()..].chars().next();
        // A name that begins or ends with a sign (`/home/x`) has its own edge there.
        !(inside(before) && inside(word.chars().next()))
            && !(inside(after) && inside(word.chars().next_back()))
    })
}

/// `parts` in pieces that Jev is asked about one by one: all of it, in order, small parts together and a long one in several, each
/// with its lines, so that a refusal says where in a long file it is.
pub fn pieces(parts: &[(String, String)]) -> Vec<Vec<PrivatePart>> {
    let mut all: Vec<Vec<PrivatePart>> = vec![];
    let mut room = 0;
    let mut seen = std::collections::HashSet::new();
    for (of, text) in parts {
        // A branch's commits say much of it twice.
        if text.trim().is_empty() || !seen.insert((of, text)) {
            continue;
        }
        let of = crate::scrub::safe::head(of, LABEL).0.to_string();
        let part = |of: String, text: &str| PrivatePart {
            of,
            text: text.to_string(),
        };
        let label = part(of.clone(), "").json_len();
        let whole = part(of.clone(), text);
        let some = match whole.json_len() <= PRIVATE_PIECE {
            true => vec![whole],
            false => cuts(text, PRIVATE_PIECE.saturating_sub(label + LINES))
                .into_iter()
                .map(|(from, t)| {
                    // plain cut: `cuts` begins each at a character's edge
                    let first = 1 + text[..from].matches('\n').count();
                    let last = first + t.trim_end_matches('\n').matches('\n').count();
                    part(format!("{of}, lines {first} to {last} of it"), t)
                })
                .collect(),
        };
        for p in some {
            let len = p.json_len();
            match all.last_mut() {
                Some(last) if len <= room => last.push(p),
                _ => {
                    all.push(vec![p]);
                    room = PRIVATE_PIECE;
                }
            }
            room = room.saturating_sub(len);
        }
    }
    all
}

/// How long `c` is inside a string of JSON.
fn json_len(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{08}' | '\u{0C}' => 2,
        c if (c as u32) < 0x20 => 6,
        c => c.len_utf8(),
    }
}

/// `text` in stretches of at most `room` bytes as JSON writes them, each with the byte it begins at, none left out: each begins before the
/// one before it ends, at a line's start where there is one.
fn cuts(text: &str, room: usize) -> Vec<(usize, &str)> {
    let mut all = vec![];
    let mut from = 0;
    while let Some(rest) = text.get(from..) {
        let mut used = 0;
        let full = rest.char_indices().find(|(_, c)| {
            used += json_len(*c);
            used > room
        });
        let Some((end, _)) = full else {
            all.push((from, rest));
            break;
        };
        // One character at least, or it would never end.
        let end = end.max(rest.chars().next().map_or(1, char::len_utf8));
        // plain cut: at a character's edge, and what follows stands in the next stretch
        let head = &rest[..end];
        let head = match head.rfind('\n') {
            Some(n) if n > end / 2 => &head[..=n],
            _ => head,
        };
        all.push((from, head));
        let mut next = head.len() - OVERLAP.min(head.len() / 2);
        // plain cut: on to a character's edge; nothing is lost, for the stretch before holds it
        while !head.is_char_boundary(next) {
            next += 1;
        }
        if let Some(n) = head[next..]
            .find('\n')
            .filter(|n| next + n + 1 < head.len())
        {
            next += n + 1;
        }
        from += next;
    }
    all
}

/// One name for `parts`, to the letter and in their order.
fn digest(parts: &[&str]) -> String {
    let mut h = sha2::Sha256::new();
    for s in parts {
        h.update((s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    }
    hex::encode(&h.finalize()[..16])
}

/// What a verdict is of: a piece, to the letter, with all that Jev is told beside it, on what `basis` says was asked.
fn verdict_of(basis: &str, i: &PrivateInput) -> String {
    digest(&[basis, &serde_json::to_string(i).unwrap_or_default()])
}

/// The kind of private matter, for a person, by its id in the pack.
fn kind_words(kind: &str) -> &'static str {
    match kind {
        "health" => "about somebody's health",
        "family" => "about somebody's family or home life",
        "money" => "about somebody's money or legal trouble",
        "work" => "about how somebody does at work",
        "whereabouts" => "about where somebody is, or how to reach them",
        "organization" => "about the unpublished affairs of an organization",
        "confidence" => "that was said in confidence",
        _ => "of a kind he did not name",
    }
}

/// The parts that are not clear, and the kinds of matter in them.
#[derive(Default)]
struct Found {
    parts: Vec<PrivatePart>,
    kinds: Vec<&'static str>,
}

impl Found {
    /// Each place once, the first few.
    fn first(&self) -> (Vec<&str>, usize) {
        let mut all: Vec<&str> = vec![];
        for p in &self.parts {
            if !all.contains(&p.of.as_str()) {
                all.push(&p.of);
            }
        }
        let more = all.len().saturating_sub(NAMED);
        all.truncate(NAMED);
        (all, more)
    }

    /// The files that would be named.
    fn files(&self) -> Vec<&str> {
        let all = self.first().0.into_iter();
        all.filter_map(|of| of.strip_prefix(ADDED)).collect()
    }

    /// Where it is; the files by their names only when these are `clear`.
    fn places(&self, clear: bool) -> String {
        let (all, more) = self.first();
        let mut said: Vec<&str> = (all.iter())
            .map(|of| match of.starts_with(ADDED) && !clear {
                true => "what is added to one of its files",
                false => of,
            })
            .collect();
        said.dedup();
        let more = match more {
            0 => String::new(),
            n => format!(" or {n} more places"),
        };
        format!("{}{more}", said.join(" or "))
    }
}

/// What Jev cleared, the texts that wait for him, and those of them the owner was told of, newest last.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Judged {
    clear: Vec<String>,
    waits: Vec<String>,
    told: Vec<String>,
}

/// One writer of it at a time.
static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Judged {
    fn read(store: &Store) -> Result<Self> {
        Ok(store.get_meta::<Self>(JUDGED)?.unwrap_or_default())
    }

    fn update<T>(store: &Store, change: impl FnOnce(&mut Self) -> T) -> Result<T> {
        Self::update_with(store, vec![], change)
    }

    /// The same, in one frame with `more`.
    fn update_with<T>(
        store: &Store,
        mut more: Vec<NewRecord>,
        change: impl FnOnce(&mut Self) -> T,
    ) -> Result<T> {
        let _one = (WRITES.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut j = Self::read(store)?;
        let out = change(&mut j);
        for list in [&mut j.clear, &mut j.waits, &mut j.told] {
            let old = list.len().saturating_sub(REMEMBERED);
            list.drain(..old);
        }
        more.push(NewRecord::json(kinds::META, Some(JUDGED), &j)?);
        store.append(&more)?;
        Ok(out)
    }
}

/// The project's own tree and what stands where the text goes, read once and only when a name was found: what they hold is public.
struct Public<'a> {
    at: Option<&'a (Place, String)>,
    there: String,
    tree: OnceCell<String>,
}

impl Public<'_> {
    fn holds(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        let tree = || {
            let read = self.at.and_then(|(p, main)| {
                let all = ["grep", "-h", "-I", "--no-color", "-e", "", main.as_str()];
                p.git_ok(&p.repo, &all).ok()
            });
            read.unwrap_or_default().to_lowercase()
        };
        holds(&self.there, &name) || holds(self.tree.get_or_init(tree), &name)
    }
}

impl Core {
    /// Whether what is `leaving` may be public: it holds no secret, and Jev says of all of it that it reveals nothing private. `Err`
    /// is why not, and whether that is a refusal or something that passes.
    pub(in crate::rsi::join) async fn contribute_private(
        self: &Arc<Self>,
        l: Leaving,
    ) -> Result<Result<(), Kept>> {
        let (scrubber, parts) = (self.tools.scrubber.clone(), l.parts.clone());
        let secret = blocking(move || {
            let secret = |t: &str| scrubber.scrub(t).1 > 0;
            let found = parts.iter().find(|(at, t)| secret(at) || secret(t));
            // The place could be the secret.
            Ok(found.map(|(at, _)| match secret(at) {
                true => "a file's name".to_string(),
                false => at.clone(),
            }))
        });
        if let Some(at) = secret.await? {
            return Ok(Err(Kept::Holds(format!(
                "it holds a secret of yours, in {at}"
            ))));
        }
        let basis = match self.runner.judge.private_basis() {
            Ok(basis) => basis,
            Err(why) => return self.contribute_unjudged(&l, why),
        };
        let (core, asked) = (self.clone(), l.clone());
        let inputs = blocking(move || {
            let known = core.contribute_known()?;
            let public = Public {
                at: asked.at.as_ref(),
                there: asked.there.to_lowercase(),
                tree: OnceCell::new(),
            };
            let input = |leaving: Vec<PrivatePart>| PrivateInput {
                goes_as: asked.goes_as.into(),
                names: known.in_text(&leaving, &|n| public.holds(n)),
                leaving,
            };
            Ok(pieces(&asked.parts)
                .into_iter()
                .map(input)
                .collect::<Vec<_>>())
        })
        .await?;
        match self.contribute_judged((&basis, &l.of), inputs).await? {
            Ok(()) => {
                let text = waiting(&l.parts);
                if Judged::read(&self.store)?.waits.contains(&text) {
                    Judged::update(&self.store, |j| {
                        j.waits.retain(|w| *w != text);
                        j.told.retain(|w| *w != text);
                    })?;
                }
                Ok(Ok(()))
            }
            Err(Refused::Silent(why)) => self.contribute_unjudged(&l, why),
            Err(Refused::Kept(kept)) => Ok(Err(kept)),
        }
    }

    /// Whether `parts` wait for Jev.
    pub(super) fn contribute_waits(&self, parts: &[(String, String)]) -> Result<bool> {
        Ok((Judged::read(&self.store)?.waits).contains(&waiting(parts)))
    }

    /// Jev's word on every piece in `inputs`: `Ok` only when each of them is clear. A piece that he cleared is remembered at once, so
    /// a long text that he could not finish goes on where it was.
    async fn contribute_judged(
        &self,
        by: (&Basis, &str),
        mut inputs: Vec<PrivateInput>,
    ) -> Result<Result<(), Refused>> {
        let clear = Judged::read(&self.store)?.clear;
        inputs.retain(|i| !clear.contains(&verdict_of(&by.0.words, i)));
        let mut found = Found::default();
        let mut unsure = Found::default();
        for some in inputs.chunks(AT_ONCE) {
            let (mut private, mut silent, mut cleared) = (vec![], None, vec![]);
            for (i, said) in some.iter().zip(self.contribute_answered_of(by, some).await) {
                match said {
                    Ok(Said::Clear) => cleared.push(verdict_of(&by.0.words, i)),
                    Ok(Said::Private(kind)) => private.push((kind, i)),
                    Ok(Said::Unsure) => self.contribute_placed(by, i, &mut unsure).await,
                    Err(why) => silent = Some(why),
                }
            }
            if !cleared.is_empty() {
                Judged::update(&self.store, |j| j.clear.extend(cleared))?;
            }
            for (kind, i) in &private {
                let kind = kind_words(kind);
                if !found.kinds.contains(&kind) {
                    found.kinds.push(kind);
                }
                self.contribute_placed(by, i, &mut found).await;
            }
            if !private.is_empty() {
                return Ok(Err(Refused::Kept(Kept::Private(format!(
                    "Jev judged that it reveals something private, {}, in {}",
                    found.kinds.join(" and "),
                    self.contribute_places(by, &found).await
                )))));
            }
            if let Some(why) = silent {
                return Ok(Err(Refused::Silent(why)));
            }
        }
        if unsure.parts.is_empty() {
            return Ok(Ok(()));
        }
        Ok(Err(Refused::Kept(Kept::Unsure(format!(
            "Jev is not sure whether it reveals something private, in {}",
            self.contribute_places(by, &unsure).await
        )))))
    }

    /// The places in `found`, for a refusal. A file's name can be what is private, so each is said only when Jev clears it by itself.
    async fn contribute_places(&self, by: (&Basis, &str), found: &Found) -> String {
        let files: Vec<PrivateInput> = (found.files().into_iter())
            .map(|f| PrivateInput {
                goes_as: "the name of a file, in a note on what was refused".into(),
                leaving: vec![PrivatePart {
                    of: PATH.into(),
                    text: f.into(),
                }],
                names: vec![],
            })
            .collect();
        let said = self.contribute_answered_of(by, &files).await;
        found.places(!files.is_empty() && said.iter().all(|s| *s == Ok(Said::Clear)))
    }

    /// Jev's word on each of `inputs`, asked at once.
    async fn contribute_answered_of(
        &self,
        (basis, of): (&Basis, &str),
        inputs: &[PrivateInput],
    ) -> Vec<Result<Said, Silent>> {
        let judge = &self.runner.judge;
        let asked = (inputs.iter()).map(|i| judge.judge_private(basis, of, i.clone()));
        futures_util::future::join_all(asked).await
    }

    /// Where in `i`, which is not clear, that is: each of its parts is asked about alone. This only finds the place to tell; that the
    /// whole of it is not clear stands, whatever is said of the parts.
    async fn contribute_placed(&self, by: (&Basis, &str), i: &PrivateInput, found: &mut Found) {
        let mut parts = i.leaving.clone();
        if (2..=ALONE).contains(&parts.len()) {
            let alone: Vec<PrivateInput> = (parts.iter())
                .map(|p| PrivateInput {
                    leaving: vec![p.clone()],
                    ..i.clone()
                })
                .collect();
            let said = self.contribute_answered_of(by, &alone).await;
            let mut clear = said.iter().map(|s| *s == Ok(Said::Clear));
            // None of them by itself: it is what they say together.
            if !clear.clone().all(|c| c) {
                parts.retain(|_| !clear.next().unwrap_or(false));
            }
        }
        found.parts.extend(parts);
    }

    /// Jev has not judged what is `leaving`, `why`: it waits. The owner is told once of each text, by what it is called.
    fn contribute_unjudged(&self, l: &Leaving, why: Silent) -> Result<Result<(), Kept>> {
        let (text, now) = (waiting(&l.parts), Judged::read(&self.store)?);
        // A start passes in seconds, and is no news.
        let tells = why != Silent::Starting && !now.told.contains(&text);
        let told = l.called.as_ref().filter(|_| tells);
        let why = why.words();
        let new = !now.waits.contains(&text);
        let mark = |frame: Vec<NewRecord>| {
            Judged::update_with(&self.store, frame, |j| {
                j.waits.retain(|w| *w != text);
                j.waits.push(text.clone());
                j.told.extend(told.map(|_| text.clone()));
            })
        };
        // That he was told, and the telling, are one frame: a stop between the two would leave him without a word for good.
        let marked = match told {
            Some(called) => {
                let note = crate::owner_note::note(
                    crate::owner_note::Kind::Fyi,
                    &format!("It waits for Jev: {called}"),
                    why,
                    "Nothing is sent before Jev has judged whether it may be public. Theseus asks him again by itself.",
                );
                self.contribute_told(&note, mark)
            }
            None if new => mark(vec![]),
            None => Ok(()),
        };
        if let Err(e) = marked {
            tracing::warn!(error = %format!("{e:#}"), "self-contribute: that a text waits for Jev was not written; the next look does it");
        }
        Ok(Err(Kept::Waits(format!(
            "Jev has not judged whether it may be public: {why}"
        ))))
    }

    /// The names this install knows of its owner, of others and of what is theirs. What cannot be read is an error.
    fn contribute_known(&self) -> Result<Known> {
        let mut k = Known::default();
        for (is, name) in [
            ("the owner's user name", "USER"),
            ("the owner's home folder", "HOME"),
        ] {
            k.name(is, &std::env::var(name).unwrap_or_default());
        }
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
        k.name("the name of the owner's machine", &host);
        for id in self.cfg.places.owner.iter().flatten() {
            k.name(
                "the id of the owner's account",
                id.rsplit(':').next().unwrap_or(id),
            );
        }
        for n in &self.cfg.people.not_people {
            k.name("the owner's name, or a name of Theseus", n);
        }
        for n in &self.cfg.privacy.sensitive_names {
            k.name(
                "an organization, a client, a project or a person of the owner's work",
                n,
            );
        }
        let people = self.runner.ontology.snapshot(&self.store)?;
        for c in people.categories() {
            if let Some(handle) = c.id.to_string().strip_prefix("person:") {
                k.name(SOMEBODY, &c.name);
                k.name("a handle of somebody the owner knows", handle);
            }
        }
        for t in crate::task_graph::all(&self.store)? {
            if crate::project::is_project(&t) {
                k.name("the title of a project of the owner's", &t.title);
            }
        }
        Ok(k)
    }
}

/// Why not all of it is clear.
enum Refused {
    Kept(Kept),
    Silent(Silent),
}

/// What waits, by its text alone: whatever would be asked about it.
fn waiting(parts: &[(String, String)]) -> String {
    let all: Vec<&str> = (parts.iter()).flat_map(|(a, b)| [a.as_str(), b]).collect();
    digest(&all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(all: &[(&str, &str)]) -> Parts {
        (all.iter())
            .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
            .collect()
    }

    /// Every character of every part stands in a piece, none of which is too large, and what a cut goes through is whole in one.
    #[test]
    fn long_text_is_cut_into_pieces_that_leave_nothing_out() {
        let lines: String = (0..900)
            .map(|n| format!("let row_{n} = \"é\\t{n}\";\n"))
            .collect();
        let one_line = "wörd ".repeat(6_000);
        let control = "\u{1}\"".repeat(9_000);
        for long in [&lines, &one_line, &control] {
            let all = pieces(&parts(&[("the title", "short"), ("the text", long)]));
            assert!(all.len() > 3, "{}", all.len());
            let mut at = 0;
            for p in all.iter().flatten() {
                assert!(all.iter().all(|piece| {
                    piece.iter().map(PrivatePart::json_len).sum::<usize>() <= PRIVATE_PIECE
                }));
                if p.of == "the title" {
                    continue;
                }
                // It begins no later than the one before it ended.
                let from = (0..=at)
                    .rev()
                    .find(|n| long.is_char_boundary(*n) && long[*n..].starts_with(&p.text));
                at = from.expect("no gap") + p.text.len();
            }
            assert_eq!(at, long.len(), "to its end");
        }
        let cut: Vec<&str> = (cuts(&lines, 1_000).into_iter()).map(|(_, t)| t).collect();
        for w in cut.windows(2) {
            let first = w[1].lines().next().unwrap();
            assert!(w[0].contains(first), "the next begins inside this one");
            assert!(w[0].ends_with('\n') && first.starts_with("let row_"));
        }
    }

    /// A piece of a long part says which of its lines it holds; a part that is whole says nothing of lines.
    #[test]
    fn a_piece_of_a_long_part_says_which_lines_it_holds() {
        let lines: String = (1..=900).map(|n| format!("row {n}\n")).collect();
        let all = pieces(&parts(&[("the text", "short\n"), ("a", &lines)]));
        assert_eq!(all[0][0].of, "the text");
        let said: Vec<&PrivatePart> = all.iter().flatten().skip(1).collect();
        assert!(said.len() > 1);
        for p in &said {
            let row = |l: Option<&str>| l.unwrap().trim_start_matches("row ").to_string();
            let (first, last) = (row(p.text.lines().next()), row(p.text.lines().last()));
            assert_eq!(p.of, format!("a, lines {first} to {last} of it"));
        }
        assert!(said.last().unwrap().of.ends_with(" to 900 of it"));
    }

    #[test]
    fn small_parts_share_a_piece_and_the_same_part_is_asked_about_once() {
        let all = pieces(&parts(&[
            ("the title", "Trim the sails"),
            ("the text", "It hangs."),
            ("the text", "It hangs."),
            ("what is added to empty.rs", " \n"),
        ]));
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].len(), 2);
    }

    /// Another text, another place, another name beside it, another way out and another question: each is asked about anew.
    #[test]
    fn a_verdict_is_for_the_exact_text_and_the_exact_question() {
        let input = |text: &str| PrivateInput {
            goes_as: CHANGE.into(),
            leaving: vec![PrivatePart {
                of: "the title".into(),
                text: text.into(),
            }],
            names: vec![],
        };
        let was = verdict_of("q1", &input("x"));
        assert_eq!(was, verdict_of("q1", &input("x")));
        let (mut place, mut named, mut out) = (input("x"), input("x"), input("x"));
        place.leaving[0].of = "the text".into();
        named.names.push(PrivateName {
            name: "x".into(),
            is: SOMEBODY.into(),
            already_public: false,
        });
        out.goes_as = ANSWER.into();
        for other in [input("x "), place, named, out] {
            assert_ne!(was, verdict_of("q1", &other), "{other:?}");
        }
        assert_ne!(was, verdict_of("q2", &input("x")));
        assert_ne!(digest(&["ab", "c"]), digest(&["a", "bc"]));
    }

    /// Names are what Jev is told, never an answer: the ones that stand there, each with what it is and whether it is public.
    #[test]
    fn the_names_that_stand_in_a_text_are_told_beside_it() {
        let mut k = Known::default();
        k.name("the owner's user name", "marisol");
        k.name("the owner's home folder", "/home/marisol");
        k.name(SOMEBODY, "Bram Okonedo");
        k.name(SOMEBODY, "Mark Aldous");
        k.name(SOMEBODY, "Bo");
        k.name("the name of the owner's machine", "tidewater");
        let told = |text: &str| -> Vec<String> {
            let p = [PrivatePart {
                of: "the title".into(),
                text: text.into(),
            }];
            (k.in_text(&p, &|n| n == "marisol").iter())
                .map(|n| format!("{} {}", n.name, n.already_public))
                .collect()
        };
        assert_eq!(
            told("read /home/marisol/notes"),
            ["marisol true", "/home/marisol false"]
        );
        assert_eq!(told("Bram said so"), ["Bram Okonedo false"]);
        assert!(told("mark the marisolate row, Bo").is_empty());
    }

    /// A refusal says where, and a file by its name only when that name was cleared by itself.
    #[test]
    fn a_file_is_named_only_when_its_name_is_clear() {
        let found = |of: &[&str]| {
            let part = |of: &&str| PrivatePart {
                of: (*of).to_string(),
                text: "x".into(),
            };
            Found {
                parts: of.iter().map(part).collect(),
                kinds: vec![],
            }
        };
        let f = found(&[
            "the title",
            "what is added to a.txt",
            "what is added to b.txt",
        ]);
        assert_eq!(f.files(), ["a.txt", "b.txt"]);
        assert_eq!(
            f.places(true),
            "the title or what is added to a.txt or what is added to b.txt"
        );
        assert_eq!(
            f.places(false),
            "the title or what is added to one of its files"
        );
        assert_eq!(
            found(&["a", "b", "c", "d", "e", "f"]).places(true),
            "a or b or c or d or 2 more places"
        );
    }
}

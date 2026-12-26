//! What code can say of an offer, from GitHub's own answers and with nothing of it on this machine (issue 180): what it touches,
//! how its public checks came out, what does not show. It judges no words.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::rules::{Rules, Says, Touches};
use crate::rsi::join::contribute::github::{Entry, Failed, GitHub, Touched, Word};
use crate::rsi::join::keel::{self, Hit};

/// The workflow that is the public gate, and its jobs that are read by name.
pub const WORKFLOW: &str = ".github/workflows/ci.yml";
pub const FULL_GATE: &str = "full gate";
const PLANTED: &str = "the fix taken out";
/// The most issues that a card names as ones GitHub would close.
const CLOSES: usize = 10;
/// The most of a change that is given to its reader.
const READ_CHARS: usize = 60_000;

/// How the public gate stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    /// It has not run.
    #[default]
    None,
    /// GitHub waits for the maintainer's press before it runs: at this address.
    Waits(String),
    Running,
    Green,
    /// What was red in it.
    Red(Vec<String>),
}

/// What is known of an offer without asking anybody's judgement.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub gate: Gate,
    /// Whether a test of its own failed once the fix was taken out; none when the checks did not say.
    pub planted: Option<bool>,
    pub never: Vec<String>,
    pub ask_first: Vec<String>,
    pub look_twice: Vec<String>,
    pub files: usize,
    pub added: u64,
    pub removed: u64,
    /// Its reader was given all of it.
    pub whole: bool,
    /// Where characters stand in it that do not show.
    pub hidden: Vec<String>,
    pub thumbs: u64,
    /// How many comments are under it.
    #[serde(default)]
    pub said: usize,
    /// How many commits it comes in.
    #[serde(default)]
    pub commits: usize,
}

impl Facts {
    /// Why taking it is not offered; empty when it is.
    pub fn withheld(&self) -> Vec<String> {
        let mut why: Vec<String> = self.never.iter().chain(&self.ask_first).cloned().collect();
        match &self.gate {
            Gate::Green => {}
            Gate::Red(jobs) => why.push(format!("the public checks are red: {}", jobs.join(", "))),
            Gate::Running => why.push("the public checks still run".into()),
            Gate::Waits(at) => why.push(format!(
                "its checks wait for your press on GitHub, as those of everybody's first change do: {at}"
            )),
            Gate::None => why.push("the public checks have not run on it (GitHub runs none while it conflicts with main)".into()),
        }
        if !self.whole {
            why.push("it is too long to be read here whole".into());
        }
        if !self.hidden.is_empty() {
            why.push(format!(
                "characters stand in it that do not show: in {}",
                self.hidden.join(", ")
            ));
        }
        why
    }
}

/// All of an offer that a decision is about.
pub fn digest(e: &Entry) -> String {
    let pull = e.pull.as_ref();
    let all = serde_json::json!([
        e.number,
        e.by,
        e.title,
        e.text,
        pull.map(|p| (&p.head, &p.base, &p.from, p.draft, p.merged))
    ]);
    // plain cut: a digest's first digits
    hex::encode(Sha256::digest(all.to_string()))[..32].to_string()
}

/// How the public gate stands for the pull request at `head`, and what it says of the fix taken out.
pub async fn gate(hub: &GitHub, root: &str, head: &str) -> Result<(Gate, Option<bool>), Failed> {
    let Some(run) = hub
        .ran(root, (WORKFLOW, "pull_request", None), head)
        .await?
    else {
        return Ok((Gate::None, None));
    };
    let ended = match run.ended.as_deref() {
        None => return Ok((Gate::Running, None)),
        Some("action_required") => return Ok((Gate::Waits(run.url), None)),
        Some(ended) => ended,
    };
    let jobs = hub.jobs(root, run.id).await?;
    let came = |name: &str| {
        jobs.iter()
            .find(|(n, _)| n == name)
            .map(|(_, c)| c.as_str())
    };
    let red = || {
        let is = |c: &str| !matches!(c, "success" | "skipped" | "neutral");
        let mut red: Vec<String> = (jobs.iter())
            .filter(|(n, c)| is(c) && n != FULL_GATE && n != PLANTED)
            .map(|(n, _)| n.clone())
            .collect();
        if red.is_empty() {
            red.push(format!("it ended as {ended}"));
        }
        red
    };
    let gate = match came(FULL_GATE) {
        Some("success") => Gate::Green,
        _ => Gate::Red(red()),
    };
    let planted = match came(PLANTED) {
        Some("success") => Some(true),
        Some("failure") => Some(false),
        _ => None,
    };
    Ok((gate, planted))
}

/// An offer whole, as its reader is given it, and what code says of it.
pub struct Offer {
    pub entry: Entry,
    pub files: Vec<Touched>,
    pub messages: Vec<String>,
    pub said: Vec<Word>,
    pub facts: Facts,
}

/// Read the offer `entry` from GitHub.
pub async fn offer(hub: &GitHub, root: &str, rules: &Rules, entry: Entry) -> Result<Offer, Failed> {
    let mut facts = Facts {
        thumbs: entry.thumbs,
        whole: true,
        ..Facts::default()
    };
    let (mut files, mut messages, said) = match &entry.pull {
        Some(p) => {
            (facts.gate, facts.planted) = gate(hub, root, &p.head).await?;
            let (files, messages, all) = hub.change(root, &p.head).await?;
            facts.whole = all;
            // Three lists, each in its own order: a reader is given the last of all of them.
            let mut said = hub.words(root, entry.number).await?;
            said.sort_by(|a, b| a.at.cmp(&b.at));
            (files, messages, said)
        }
        None => (
            vec![],
            vec![],
            hub.said_under(root, entry.number, None).await?,
        ),
    };
    (facts.said, facts.commits) = (said.len(), messages.len());
    (facts.files, facts.added, facts.removed) = (
        files.len(),
        files.iter().map(|f| f.added).sum(),
        files.iter().map(|f| f.removed).sum(),
    );
    let t = touches(&files);
    Says {
        never: facts.never,
        ask_first: facts.ask_first,
        look_twice: facts.look_twice,
    } = rules.say(&t);
    // A file whose change GitHub does not show, and that has lines, is longer than it shows.
    facts.whole &= files
        .iter()
        .all(|f| f.patch.is_some() || f.added + f.removed == 0);
    // What GitHub itself would do with the words of it, once main holds them.
    let mut closes: Vec<String> = vec![];
    if entry.pull.is_some() {
        for text in [&entry.title, &entry.text].into_iter().chain(&messages) {
            closes.extend(named_to_close(text, root));
        }
        closes.sort_unstable();
        closes.dedup();
    }
    let more = closes.len().saturating_sub(CLOSES);
    closes.truncate(CLOSES);
    if more > 0 {
        closes.push(format!("{more} more"));
    }
    if !closes.is_empty() {
        facts.look_twice.push(format!(
            "GitHub may close {} when main holds it, because its text or a commit's message says so in the words GitHub acts on",
            closes.join(", ")
        ));
    }
    facts.whole &= entry.text.chars().count() <= super::reader::TEXT_CHARS;
    facts.hidden = hidden(&entry, &files, &messages);
    // What does not fit is left out whole, so that no half of a file is taken for the file.
    let mut left = READ_CHARS;
    for text in (files.iter_mut())
        .filter_map(|f| f.patch.as_mut())
        .chain(messages.iter_mut())
    {
        let n = text.chars().count();
        if n > left {
            *text = format!("[{n} characters, left out here]");
            facts.whole = false;
        } else {
            left -= n;
        }
    }
    Ok(Offer {
        entry,
        files,
        messages,
        said,
        facts,
    })
}

/// What the files touch, as far as GitHub shows it: the same classes that the join's card names.
fn touches(files: &[Touched]) -> Touches {
    let paths: Vec<String> = (files.iter())
        .flat_map(|f| [Some(f.path.clone()), f.was.clone()])
        .flatten()
        .collect();
    let mut diff = String::new();
    for f in files {
        diff.push_str(&format!("--- a/{0}\n+++ b/{0}\n", f.path));
        diff.push_str(f.patch.as_deref().unwrap_or_default());
        diff.push('\n');
    }
    let mut hits = keel::classify(&paths, &diff);
    // What a lock file says is read whole when the change is taken; here, that it changes is enough.
    let locks = [crate::rsi::deps::CARGO_LOCK, crate::rsi::deps::NPM_LOCK];
    hits.extend(
        paths
            .iter()
            .filter(|p| locks.contains(&p.as_str()))
            .map(|p| Hit {
                class: keel::DEPENDENCY.into(),
                at: p.clone(),
            }),
    );
    let not_text = (files.iter())
        .filter(|f| f.patch.is_none() && f.added + f.removed == 0 && f.was.is_none())
        .map(|f| f.path.clone())
        .collect();
    Touches {
        paths,
        hits,
        not_text,
    }
}

/// The issues that `text` names, where it holds one of the words by which GitHub closes an issue once such a text is on the main
/// branch (its page "Linking a pull request to an issue"): of `root` by its number, of another project with its name. Any that it names,
/// near that word or not: it is told, and he decides.
fn named_to_close(text: &str, root: &str) -> Vec<String> {
    const BY: [&str; 9] = [
        "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
    ];
    let low = text.to_lowercase();
    let mut words = low.split(|c: char| !c.is_alphanumeric());
    if !words.any(|w| BY.contains(&w)) {
        return vec![];
    }
    let mut named: Vec<String> = vec![];
    for lead in ["#", "gh-", "/issues/", "/pull/"] {
        for (at, _) in low.match_indices(lead) {
            let n: String = (low[at + lead.len()..].chars())
                .take_while(char::is_ascii_digit)
                .collect();
            if n.is_empty() {
                continue;
            }
            // What stands before it without a space: `owner/name`, or an address that ends so.
            let of = |c: char| c.is_ascii_alphanumeric() || "-_./:".contains(c);
            let start = (low[..at].char_indices().rev())
                .take_while(|(_, c)| of(*c))
                .last()
                .map_or(at, |(i, _)| i);
            let mut parts = low[start..at].rsplit('/');
            let (name, owner) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let place = format!("{owner}/{name}");
            let own = owner.is_empty() || name.is_empty() || place == root.to_lowercase();
            let one = format!("{}#{n}", if own { "" } else { &place });
            if !named.contains(&one) {
                named.push(one);
            }
        }
    }
    named
}

/// Whether `c` is a character that does not show, or turns the ones after it round. The two that join letters of some
/// scripts, and the pictures of some signs, are none.
pub fn shows_not(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e01ef}')
        || (c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
}

/// The parts of an offer that hold such characters.
fn hidden(e: &Entry, files: &[Touched], messages: &[String]) -> Vec<String> {
    let holds = |t: &str| t.chars().any(shows_not);
    let added = |f: &Touched| {
        let new = |l: &&str| l.starts_with('+');
        (f.patch.as_deref().unwrap_or_default().lines().filter(new)).any(holds)
    };
    let mut at = vec![];
    for (name, some) in [
        ("the title", holds(&e.title)),
        ("the text", holds(&e.text)),
        ("a commit's message", messages.iter().any(|m| holds(m))),
        ("a file's name", files.iter().any(|f| holds(&f.path))),
        ("the change", files.iter().any(added)),
    ] {
        if some {
            at.push(name.to_string());
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::named_to_close;

    #[test]
    fn what_github_would_close_is_found_in_every_form_it_reads() {
        for (text, named) in [
            ("Trim the sails\n\nFixes #123", vec!["#123"]),
            (
                "CLOSES: gh-7 and resolves https://github.com/ship/yard/issues/9",
                vec!["#7", "#9"],
            ),
            ("fixed Ship/Yard#4, #5", vec!["#4", "#5"]),
            ("fixes other/quay#5", vec!["other/quay#5"]),
            (
                "Resolves https://github.com/other/quay.two/issues/8.",
                vec!["other/quay.two#8"],
            ),
            ("As told in #123", vec![]),
            ("It fixes the sails", vec![]),
            ("The prefix is #12", vec![]),
        ] {
            assert_eq!(named_to_close(text, "ship/yard"), named, "{text}");
        }
    }
}

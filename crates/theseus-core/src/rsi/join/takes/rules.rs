//! What the project takes and what it does not (issue 180): the one list, in `CONTRIBUTING.md` between the words for people, and
//! read by the side that sends a change as by the side that is offered one.
//!
//! It is read from the root's main. The copy this build was made with counts beside it, so that a change of the list opens
//! nothing before the maintainer's own hand has installed it. A list that is there and cannot be read stops both
//! sides: nobody guesses what a project would have said.

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::rsi::join::keel::{self, Hit};
use crate::rsi::tree::Place;

const FILE: &str = "CONTRIBUTING.md";
const CARRIED: &str = include_str!("../../../../../../CONTRIBUTING.md");
/// Where the list begins and ends in that file.
const FENCE: (&str, &str) = ("\n```toml\n", "\n```");

/// The kinds of thing a line can name beside paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum What {
    /// What the join's classes and main's keel guard hold.
    Guarded,
    /// A file that cannot be read as text.
    NotText,
    /// A package added, taken out, or another version of one.
    Dependencies,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    what: Option<What>,
    #[serde(default)]
    paths: Vec<String>,
    why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    never: Vec<Line>,
    #[serde(default)]
    ask_first: Vec<Line>,
    #[serde(default)]
    look_twice: Vec<Line>,
}

fn read(text: &str) -> Result<List> {
    let at = text.find(FENCE.0).context("it holds no list")? + FENCE.0.len();
    let len = text[at..].find(FENCE.1).context("its list has no end")?;
    let list: List = toml::from_str(&text[at..at + len]).context("its list could not be read")?;
    if list.never.is_empty() {
        bail!("its list names nothing that is never taken");
    }
    Ok(list)
}

/// What a change touches, as the list asks for it.
#[derive(Debug, Clone, Default)]
pub struct Touches {
    /// Every path, and where a moved file was before.
    pub paths: Vec<String>,
    /// The protected things it touches (`keel`), and the packages.
    pub hits: Vec<Hit>,
    pub not_text: Vec<String>,
}

/// What the list says of a change: a line for each thing, with why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Says {
    pub never: Vec<String>,
    pub ask_first: Vec<String>,
    pub look_twice: Vec<String>,
}

/// The project's list.
#[derive(Debug, Clone)]
pub struct Rules(Vec<List>);

impl Rules {
    /// The one `main` holds, with the one this build carries.
    pub fn at(p: &Place, main: &str) -> Result<Self> {
        let mut all = vec![read(CARRIED).context(FILE)?];
        let found = p.git_ok(&p.repo, &["ls-tree", main, "--", FILE])?;
        if let Some(blob) = found.split_whitespace().nth(2) {
            let text = p.git_ok(&p.repo, &["cat-file", "blob", blob])?;
            all.push(read(&format!("\n{text}\n")).with_context(|| {
                format!("the project's {FILE} does not say what it takes in a way this Theseus can read")
            })?);
        }
        all.dedup();
        Ok(Self(all))
    }

    pub fn say(&self, t: &Touches) -> Says {
        let mut says = Says::default();
        for l in &self.0 {
            for (lines, out) in [
                (&l.never, &mut says.never),
                (&l.ask_first, &mut says.ask_first),
                (&l.look_twice, &mut says.look_twice),
            ] {
                for said in lines.iter().flat_map(|line| line.of(t)) {
                    if !out.contains(&said) {
                        out.push(said);
                    }
                }
            }
        }
        says
    }
}

impl Line {
    /// What of `t` this line is about, each with its why.
    fn of(&self, t: &Touches) -> Vec<String> {
        let named = |hits: &dyn Fn(&Hit) -> bool| -> Vec<String> {
            let some = t.hits.iter().filter(|h| hits(h));
            some.map(|h| h.at.clone()).collect()
        };
        let mut found: Vec<String> = match self.what {
            Some(What::Guarded) => named(&guarded),
            Some(What::Dependencies) => named(&|h| h.class == keel::DEPENDENCY),
            Some(What::NotText) => t.not_text.clone(),
            None => vec![],
        };
        let is = |path: &&String| self.paths.iter().any(|pat| keel::matches(pat, path));
        found.extend(t.paths.iter().filter(is).cloned());
        found.sort_unstable();
        found.dedup();
        match found.is_empty() {
            true => vec![],
            false => vec![format!("{}: {}", some_of(&found), self.why)],
        }
    }
}

/// Whether a hit is something guarded. A package has a kind of its own, and a line of the settings' code is only looked at.
fn guarded(h: &Hit) -> bool {
    h.class != keel::DEPENDENCY && h.class != keel::DEFAULT
}

/// The first few of `all`, as they are named in a line.
fn some_of(all: &[String]) -> String {
    const SHOWN: usize = 4;
    let shown: Vec<String> = all.iter().take(SHOWN).map(|s| super::quoted(s)).collect();
    match all.len().saturating_sub(SHOWN) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rsi::tests_tree::{fixture, git};

    fn touches(paths: &[&str]) -> Touches {
        let paths: Vec<String> = paths.iter().map(|p| (*p).to_string()).collect();
        Touches {
            hits: keel::classify(&paths, ""),
            paths,
            not_text: vec![],
        }
    }

    fn carried() -> Rules {
        Rules(vec![read(CARRIED).unwrap()])
    }

    #[test]
    fn the_projects_own_list_reads_and_holds_what_decides_what_is_taken() {
        let never = [
            ".github/workflows/ci.yml",
            "scripts/ci/ci.sh",
            "scripts/gate.sh",
            "scripts/keel-signers",
            "scripts/stats.py",
            "scripts/features.sh",
            "scripts/routine-test.sh",
            ".cargo/config.toml",
            "docs/.gitattributes",
            ".gitattributes",
            "CONTRIBUTING.md",
            "crates/theseus-core/src/rsi/signers.rs",
            "crates/theseus-core/src/rsi/join/takes/rules.rs",
            "crates/theseus-core/src/policy.rs",
        ];
        for p in never {
            assert!(!carried().say(&touches(&[p])).never.is_empty(), "{p}");
        }
        let fine = carried().say(&touches(&[
            "docs/status.md",
            "crates/theseus-core/src/wake.rs",
        ]));
        assert_eq!(fine, Says::default());
        let twice = carried().say(&touches(&["crates/theseusd/build.rs"]));
        assert_eq!((twice.never.len(), twice.look_twice.len()), (0, 1));
    }

    #[test]
    fn a_package_wants_a_word_first_and_what_is_no_text_is_never_taken() {
        let mut t = touches(&["Cargo.lock"]);
        t.hits.push(Hit {
            class: keel::DEPENDENCY.into(),
            at: "cargo: ropes 1.0 added".into(),
        });
        t.not_text = vec!["docs/x.png".into()];
        let says = carried().say(&t);
        assert_eq!((says.never.len(), says.ask_first.len()), (1, 1));
        assert!(says.ask_first[0].contains("ropes") && says.never[0].contains("x.png"));
    }

    /// Main's list counts beside the build's: it can hold back more, and never lets through what the build holds back. One that is
    /// there and cannot be read is no list that allows everything.
    #[test]
    fn mains_list_adds_to_the_builds_and_an_unreadable_one_stops() {
        let f = fixture();
        let repo = &f.place.repo;
        let main = |text: Option<&str>| {
            if let Some(text) = text {
                std::fs::write(repo.join(FILE), text).unwrap();
                git(repo, &["add", FILE]);
                git(repo, &["commit", "-q", "-m", "the list"]);
            }
            git(repo, &["rev-parse", "HEAD"])
        };
        let none = Rules::at(&f.place, &main(None)).unwrap();
        assert_eq!(none.0.len(), 1);
        let more = "words\n```toml\n[[never]]\npaths = [\"sails/**\"]\nwhy = \"the sails are ours\"\n```\n";
        let both = Rules::at(&f.place, &main(Some(more))).unwrap();
        let says = both.say(&touches(&["sails/x.rs", ".github/x.yml"]));
        assert_eq!(says.never.len(), 2, "{says:?}");
        for bad in [
            "no list here\n",
            "words\n```toml\n[[never]]\nwhat = \"ropes\"\nwhy = \"x\"\n```\n",
            "words\n```toml\nnever = []\n```\n",
        ] {
            assert!(Rules::at(&f.place, &main(Some(bad))).is_err(), "{bad}");
        }
    }
}

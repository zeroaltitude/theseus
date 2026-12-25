//! `[contribute]` (issue 160): what becomes of a fix Theseus made to itself, on every install by one path.
//!
//! Three choices: **keep** the change on the person's fork and **propose** it to the root, the shared repository, as
//! a pull request, each `ask`, `yes` or `no` here; and use it in their own Theseus, which is `[self] install` as it
//! always was (`ask`, `auto`, `off`). `fork` is what turns the path on: `theseus self setup` writes it for a person
//! who cannot push to the root. With no section at all, or a fork that is the root itself, this install is the root's
//! own: the loop merges the change into the root's main itself after his yes (`rsi::join`), and neither choice is read. A
//! section that names neither a fork nor `only_report` does not load, so nothing half set up is taken for the
//! root's own.
//!
//! A section of its own, beside `[self]`, for the reason `[self_issues]` gives: `[self]`'s type is a file the keel
//! guard holds.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, Result};
use serde::{Deserialize, Deserializer, Serialize};

/// One of the two choices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    /// A card for each change.
    #[default]
    Ask,
    /// The person's standing yes.
    Yes,
    /// Never, and never asked.
    No,
}

impl Choice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Yes => "yes",
            Self::No => "no",
        }
    }
}

/// `[contribute]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContributeConfig {
    /// The shared repository, `owner/name`. Unset: the one this build says it comes from ([`built_from`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// The person's fork of it, `owner/name`. Unset, or the root: today's join.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork: Option<String>,
    /// Push the change to the fork.
    #[serde(default)]
    pub keep: Choice,
    /// Open a pull request on the root.
    #[serde(default)]
    pub propose: Choice,
    /// Build nothing: only report a fault, each report read first. For a machine too small to build.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_report: bool,
    /// The `[secrets]` name of the GitHub key. Unset: [`KEY`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Loopback stand-ins for GitHub (tests and scratch daemons only): its API, and where git finds
    /// `<owner>/<name>`. Unset: `https://api.github.com` and `https://github.com`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_base: Option<String>,
}

/// The `[secrets]` name the setup keeps the GitHub key under.
pub const KEY: &str = "github_contribute";

/// The repository this build says it comes from: `Cargo.toml`'s `repository`, as `owner/name`.
pub fn built_from() -> Option<String> {
    slug_of(env!("CARGO_PKG_REPOSITORY"))
}

/// `owner/name` of a GitHub address, or none.
pub fn slug_of(url: &str) -> Option<String> {
    let path = url
        .trim()
        .trim_end_matches('/')
        .strip_prefix("https://github.com/")?;
    let slug = path.strip_suffix(".git").unwrap_or(path);
    super::github_acts::repo_ok(slug).then(|| slug.to_string())
}

/// `owner/name` of the GitHub repository a git remote's address names, in any of the ways git writes one; none for an
/// address that is on another host, or a folder. One that is GitHub's and cannot be read is an error.
pub fn remote_slug(url: &str) -> Result<Option<String>> {
    let url = url.trim();
    // `scheme://[who@]host[:port]/path`, or `[who@]host:path`.
    let (at, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/').unwrap_or((rest, "")),
        None => match url.split_once(':') {
            Some((at, path)) if !at.contains('/') => (at, path),
            _ => return Ok(None),
        },
    };
    let host = at.rsplit('@').next().unwrap_or(at);
    let host = host.split(':').next().unwrap_or(host);
    if !["github.com", "www.github.com"]
        .iter()
        .any(|h| host.eq_ignore_ascii_case(h))
    {
        return Ok(None);
    }
    let path = path.trim_start_matches('/');
    match slug_of(&format!("https://github.com/{path}")) {
        Some(s) => Ok(Some(s)),
        None => bail!(
            "the address main is pushed to is GitHub's, and names no repository that could be read"
        ),
    }
}

impl ContributeConfig {
    /// The key goes to the daemon alone: not in a variable, which every child inherits, and to no program the broker
    /// starts, by its name or by the reference it stands for.
    fn validate_key(&self, cfg: &super::Config) -> Result<()> {
        let (secrets, broker) = (&cfg.secrets, &cfg.broker);
        let key = self.key();
        let reference = secrets.get(key);
        if reference.is_some_and(|r| r.starts_with("env:")) {
            bail!(
                "[secrets] {key} is a variable, which every program Theseus starts would get: keep the GitHub key in \
                 1Password, or in a file only you can read (file:PATH)"
            );
        }
        // One secret by two names: the same reference, or the same file however it is written.
        let file = |r: &str| {
            use std::os::unix::fs::MetadataExt as _;
            let at = super::expand(r.strip_prefix("file:")?);
            let which = std::fs::metadata(&at).ok().map(|m| (m.dev(), m.ino()));
            Some((which, which.is_none().then_some(at)))
        };
        let same = |name: &String| {
            let (Some(a), Some(b)) = (reference, secrets.get(name)) else {
                return name == key;
            };
            name == key
                || a == b
                || in_one_note(a, b)
                || file(a).is_some_and(|a| Some(a) == file(b))
        };
        let handed = broker.secrets.keys().any(same)
            || (broker.programs.values()).any(|p| p.env.values().any(same));
        if handed {
            bail!(
                "[broker] hands out the GitHub key {key:?}: it is Theseus's own to use, so the grant is refused. Give \
                 [contribute] key another name, with a key of its own"
            );
        }
        // Nor does anything else in the settings read it: an attached server, a provider, the GitHub tools.
        use crate::config_change::vault_use::{certain_readers, CONTRIBUTE};
        for name in secrets.keys().filter(|n| same(n)) {
            if let Some(who) = certain_readers(cfg, name).iter().find(|w| *w != CONTRIBUTE) {
                bail!(
                    "{who} reads {name}, the GitHub key Theseus contributes with, which is Theseus's own to use: give \
                     [contribute] key another name, with a key of its own"
                );
            }
        }
        Ok(())
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The shared repository.
    pub fn root(&self) -> Option<String> {
        self.root.clone().or_else(built_from)
    }

    /// Whether this install joins its changes to the root's main itself.
    pub fn joins_the_root(&self) -> bool {
        !self.only_report && self.ladder().is_none()
    }

    /// The fork, when changes go there and not to the root's main.
    pub fn ladder(&self) -> Option<&str> {
        let fork = self.fork.as_deref()?;
        let same = self.root().is_some_and(|r| r.eq_ignore_ascii_case(fork));
        (!same).then_some(fork)
    }

    /// The key's name where this install contributes with one, and the other names of `secrets` that may read the same
    /// value: the board hands it out by the first alone (`secrets::apart`).
    pub fn key_apart(
        &self,
        secrets: &BTreeMap<String, String>,
    ) -> Option<(&str, BTreeSet<String>)> {
        if self.joins_the_root() {
            return None;
        }
        let key = self.key();
        let own = secrets.get(key)?;
        let alike = (secrets.iter())
            .filter(|(n, r)| *n != key && crate::secrets::apart::may_read_one(own, r))
            .map(|(n, _)| n.clone())
            .collect();
        Some((key, alike))
    }

    pub fn key(&self) -> &str {
        self.key.as_deref().unwrap_or(KEY)
    }

    /// A section that is there: one that names neither a fork nor `only_report` does not load, a bare header included, so
    /// that only an install with no section at all is the root's own without saying so.
    pub fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let c = Self::deserialize(d)?;
        match c.fork.is_some() || c.only_report {
            true => Ok(c),
            false => Err(serde::de::Error::custom(
                "[contribute] names no fork, so where a fix goes is not known: run `theseus self setup`, or take the \
                 section out (this install then joins its fixes to the root itself)",
            )),
        }
    }

    /// `cfg` is the config it is of: where the key is read from, and who else would be given it.
    pub fn validate(&self, cfg: &super::Config) -> Result<()> {
        for (name, repo) in [("root", &self.root), ("fork", &self.fork)] {
            if let Some(r) = repo.as_deref().filter(|r| !super::github_acts::repo_ok(r)) {
                bail!("contribute.{name} = {r:?} is not owner/name (letters, digits, '-', '_' and '.')");
            }
        }
        if self.fork.is_some() && self.root().is_none() {
            bail!("contribute.fork is set and contribute.root is not: name the shared repository");
        }
        if !self.joins_the_root() {
            self.validate_key(cfg)?;
        }
        if self.keep == Choice::No && self.propose != Choice::No {
            bail!(
                "contribute.keep = \"no\" leaves nothing to propose: a pull request comes from a branch of your fork. \
                 Set contribute.propose = \"no\" too, or let keep be \"ask\" or \"yes\""
            );
        }
        stand_ins_ok(self.endpoint.as_deref(), self.git_base.as_deref())
    }
}

/// Whether two `op://` references read one secret: the same field, by the same line of it or by the whole.
fn in_one_note(a: &str, b: &str) -> bool {
    let parts = |r: &str| {
        let (field, line) = r.split_once('#').unwrap_or((r, ""));
        (r.starts_with("op://"))
            .then(|| (field.trim().to_string(), line.trim().to_ascii_lowercase()))
    };
    let (Some((a, la)), Some((b, lb))) = (parts(a), parts(b)) else {
        return false;
    };
    a == b && (la == lb || la.is_empty() || lb.is_empty())
}

/// Stand-ins for GitHub are on this machine, or none: a key is never sent to an address somebody typed.
pub fn stand_ins_ok(endpoint: Option<&str>, git_base: Option<&str>) -> Result<()> {
    if let Some(e) = endpoint.filter(|e| !super::dev_origin_ok(e)) {
        bail!(
            "contribute.endpoint = {e:?} is not a stand-in on this machine: it must be http://, then localhost or a \
             loopback address, then a port"
        );
    }
    if let Some(b) = git_base.filter(|b| !b.starts_with("file:///")) {
        bail!(
            "contribute.git_base = {b:?} is not a stand-in on this machine: it must begin file:///"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn it_is_todays_join_until_a_fork_is_named() {
        let none = Config::from_toml("").unwrap().contribute;
        assert!(none.is_default() && none.ladder().is_none());
        assert_eq!(
            none.root(),
            built_from(),
            "the root is the build's own word"
        );
        assert!(built_from().is_some());
        let own = Config::from_toml("[contribute]\nroot = \"Ship/Yard\"\nfork = \"ship/yard\"\n")
            .unwrap()
            .contribute;
        assert_eq!(
            own.ladder(),
            None,
            "a fork that is the root is the root's own install"
        );
        assert!(own.joins_the_root() && none.joins_the_root());
        let other = Config::from_toml("[contribute]\nroot = \"ship/yard\"\nfork = \"me/yard\"\n")
            .unwrap()
            .contribute;
        assert_eq!(other.ladder(), Some("me/yard"));
        assert_eq!((other.keep, other.propose), (Choice::Ask, Choice::Ask));
    }

    #[test]
    fn what_cannot_work_is_refused_at_load() {
        let parse = |t: &str| {
            Config::parse(&format!(
                "{t}[secrets]\nanthropic_api_key = \"env:MODEL\"\n"
            ))
        };
        let e = |t: &str| format!("{:#}", parse(t).unwrap_err());
        assert!(e("[contribute]\nfork = \"me\"\n").contains("contribute.fork"));
        let f = "[contribute]\nfork = \"me/yard\"\n";
        assert!(e("[contribute]\nkeep = \"yes\"\n").contains("names no fork"));
        assert!(
            e("[contribute]\npropose = \"ask\"\n").contains("names no fork"),
            "a default said is said"
        );
        assert!(
            e("[contribute]\n").contains("names no fork"),
            "a bare header too"
        );
        assert!(e(&format!("{f}keep = \"no\"\n")).contains("leaves nothing to propose"));
        assert!(e(&format!("{f}endpoint = \"https://api.github.com\"\n")).contains("stand-in"));
        assert!(e(&format!("{f}git_base = \"https://github.com\"\n")).contains("stand-in"));
        assert!(parse("[contribute]\nonly_report = true\n").is_ok());
        assert!(Config::from_toml("[contribute]\npropose = \"always\"\n").is_err());
        assert!(parse(&format!("{f}keep = \"no\"\npropose = \"no\"\n")).is_ok());
        for k in ["root", "fork", "keep", "propose", "only_report"] {
            assert!(
                Config::EXAMPLE_TOML.contains(&format!("\n# {k} = ")),
                "the template names {k}"
            );
        }
    }

    /// The key is the daemon's alone: no program, server or variable is given it, by any name.
    #[test]
    fn a_key_that_something_else_would_be_given_is_refused_at_load() {
        let f = "[contribute]\nfork = \"me/yard\"\n";
        let env = "[secrets]\nanthropic_api_key = \"env:MODEL\"\ngithub_contribute = \"env:KEY\"\n";
        let refused = Config::parse(&format!("{f}{env}")).unwrap_err();
        assert!(format!("{refused:#}").contains("every program Theseus starts would get"));
        // A name that means nothing to an install that does not contribute is its own.
        assert!(Config::parse(env).is_ok());
        let grant = "[broker.programs.gh]\nenv = { GH_TOKEN = \"other\" }\n[secrets]\n\
                     anthropic_api_key = \"env:MODEL\"\nother = \"op://a/b/c\"\ngithub_contribute = \"op://a/b/c\"\n";
        let refused = Config::parse(&format!("{f}{grant}")).unwrap_err();
        assert!(format!("{refused:#}").contains("hands out the GitHub key"));
        assert!(Config::parse(grant).is_ok());
        // Nor does an attached server read it, by its own name or by another for the same reference.
        for name in ["other", "github_contribute"] {
            let server = format!(
                "[mcp.servers.pier]\ncommand = [\"pier\"]\nenv = {{ T = \"{name}\" }}\n[secrets]\n\
                 anthropic_api_key = \"env:MODEL\"\nother = \"op://a/b/c\"\ngithub_contribute = \"op://a/b/c\"\n"
            );
            Config::parse(&server).unwrap();
            let refused = format!("{:#}", Config::parse(&format!("{f}{server}")).unwrap_err());
            assert!(
                refused.contains("the attached server `pier`") && refused.contains(name),
                "{refused}"
            );
        }
        // A setting that only says the same word reads nothing.
        let word =
            "key = \"ask\"\n[secrets]\nanthropic_api_key = \"env:MODEL\"\nask = \"op://a/b/c\"\n";
        assert!(Config::parse(&format!("{f}{word}")).is_ok());
        let short = "[tools.shorts]\n\"mcp:desk/read_secret\" = \"ask\"\n";
        assert!(Config::parse(&format!("{f}{word}{short}")).is_ok());
        // The board is told the name, and which others may read the same value.
        let (c, _) = Config::parse(&format!(
            "{f}[secrets]\nanthropic_api_key = \"env:MODEL\"\nother = \"op://A/B/d\"\n\
             github_contribute = \"op://a/b/c\"\n"
        ))
        .unwrap();
        let (key, alike) = c.contribute.key_apart(&c.secrets).unwrap();
        assert_eq!((key, alike), (KEY, ["other".to_string()].into()));
        // One line of one note, however its label is written, and the note whole.
        assert!(in_one_note("op://a/b/note#GitHub", "op://a/b/note#github"));
        assert!(in_one_note("op://a/b/note#GitHub", "op://a/b/note"));
        assert!(!in_one_note("op://a/b/note#GitHub", "op://a/b/note#other"));
        assert!(!in_one_note("op://a/b/c", "op://a/b/d"));
        // One file by two names of its own.
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, "k").unwrap();
        std::fs::hard_link(&a, &b).unwrap();
        let by_file = grant
            .replacen("op://a/b/c", &format!("file:{}", a.display()), 1)
            .replacen("op://a/b/c", &format!("file:{}", b.display()), 1);
        let refused = Config::parse(&format!("{f}{by_file}")).unwrap_err();
        assert!(format!("{refused:#}").contains("hands out the GitHub key"));
    }

    #[test]
    fn a_slug_is_read_from_an_address() {
        assert_eq!(slug_of("https://github.com/a/b.git"), Some("a/b".into()));
        assert_eq!(slug_of("https://github.com/a/b/"), Some("a/b".into()));
        assert_eq!(slug_of("git@github.com:a/b"), None);
        assert_eq!(slug_of("https://github.com/a"), None);
        for u in [
            "https://github.com/a/b.git",
            "https://somebody@github.com/a/b",
            "git@github.com:a/b.git",
            "ssh://git@github.com/a/b.git",
            "https://GitHub.com/a/b",
        ] {
            assert_eq!(remote_slug(u).unwrap(), Some("a/b".into()), "{u}");
        }
        for u in [
            "/srv/yard.git",
            "https://example.org/a/b",
            "https://notgithub.com/a/b",
            "https://mirror.example.org/github.com/a/b.git",
            "git@example.org:github.com/a/b.git",
        ] {
            assert_eq!(remote_slug(u).unwrap(), None, "{u}");
        }
        assert!(remote_slug("https://github.com/a").is_err());
    }
}

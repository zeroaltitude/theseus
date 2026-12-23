//! `[contribute]` (issue 160): what becomes of a fix Theseus made to itself, on every install by one path.
//!
//! Three choices, each `ask`, `yes` or `no`: **keep** the change on the person's fork, **use** it in their own
//! Theseus, and **propose** it to the root, the shared repository, as a pull request. `fork` is what turns the path
//! on: `theseus self setup` writes it for a person who cannot push to the root. With no `fork`, or one that is the
//! root itself, the loop joins the change to the root's main as it always did (`rsi::join`), and none of the three
//! is read.
//!
//! A section of its own, beside `[self]`, for the reason `[self_issues]` gives: `[self]`'s type is a file the keel
//! guard holds.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use super::self_improve::SelfInstall;

/// One of the three choices.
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
    /// Install it in this Theseus. Unset: what `[self] install` says.
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    pub use_here: Option<Choice>,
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

impl ContributeConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The shared repository.
    pub fn root(&self) -> Option<String> {
        self.root.clone().or_else(built_from)
    }

    /// The fork, when changes go there and not to the root's main. None: today's join.
    pub fn ladder(&self) -> Option<&str> {
        let fork = self.fork.as_deref()?;
        let same = self.root().is_some_and(|r| r.eq_ignore_ascii_case(fork));
        (!same).then_some(fork)
    }

    /// Whether the change may be used here, from `[contribute] use`, else `[self] install`.
    pub fn use_here(&self, install: SelfInstall) -> Choice {
        self.use_here.unwrap_or(match install {
            SelfInstall::Off => Choice::No,
            SelfInstall::Ask => Choice::Ask,
            SelfInstall::Auto | SelfInstall::Legacy => Choice::Yes,
        })
    }

    pub fn key(&self) -> &str {
        self.key.as_deref().unwrap_or(KEY)
    }

    pub fn validate(&self) -> Result<()> {
        for (name, repo) in [("root", &self.root), ("fork", &self.fork)] {
            if let Some(r) = repo.as_deref().filter(|r| !super::github_acts::repo_ok(r)) {
                bail!("contribute.{name} = {r:?} is not owner/name (letters, digits, '-', '_' and '.')");
            }
        }
        if self.keep == Choice::No && self.propose != Choice::No {
            bail!(
                "contribute.keep = \"no\" leaves nothing to propose: a pull request comes from a branch of your fork. \
                 Set contribute.propose = \"no\" too, or let keep be \"ask\" or \"yes\""
            );
        }
        if let Some(e) = self.endpoint.as_ref().filter(|e| !super::dev_origin_ok(e)) {
            bail!(
                "contribute.endpoint = {e:?} is not a stand-in on this machine: it must be http://, then localhost or \
                 a loopback address, then a port"
            );
        }
        if let Some(b) = self.git_base.as_ref().filter(|b| !b.starts_with("file:///")) {
            bail!("contribute.git_base = {b:?} is not a stand-in on this machine: it must begin file:///");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn it_is_todays_join_until_a_fork_is_named() {
        let none = Config::from_toml("").unwrap().contribute;
        assert!(none.is_default() && none.ladder().is_none());
        assert_eq!(none.root(), built_from(), "the root is the build's own word");
        assert!(built_from().is_some());
        let own = Config::from_toml("[contribute]\nroot = \"Ship/Yard\"\nfork = \"ship/yard\"\n")
            .unwrap()
            .contribute;
        assert_eq!(own.ladder(), None, "a fork that is the root is the root's own person");
        let other = Config::from_toml("[contribute]\nroot = \"ship/yard\"\nfork = \"me/yard\"\n")
            .unwrap()
            .contribute;
        assert_eq!(other.ladder(), Some("me/yard"));
        assert_eq!((other.keep, other.propose), (Choice::Ask, Choice::Ask));
    }

    /// `use`, unset, is what `[self] install` has always said.
    #[test]
    fn use_reads_the_install_setting_until_it_is_set() {
        let of = |t: &str| {
            let c = Config::from_toml(t).unwrap();
            c.contribute.use_here(c.self_improve.install)
        };
        assert_eq!(of(""), Choice::Ask);
        assert_eq!(of("[self]\ninstall = \"auto\"\n"), Choice::Yes);
        assert_eq!(of("[self]\ninstall = \"off\"\n"), Choice::No);
        assert_eq!(
            of("[self]\ninstall = \"auto\"\n[contribute]\nuse = \"no\"\n"),
            Choice::No
        );
    }

    #[test]
    fn what_cannot_work_is_refused_at_load() {
        let e = |t: &str| format!("{:#}", Config::from_toml(t).unwrap_err());
        assert!(e("[contribute]\nfork = \"me\"\n").contains("contribute.fork"));
        assert!(e("[contribute]\nkeep = \"no\"\n").contains("leaves nothing to propose"));
        assert!(e("[contribute]\nendpoint = \"https://api.github.com\"\n").contains("stand-in"));
        assert!(e("[contribute]\ngit_base = \"https://github.com\"\n").contains("stand-in"));
        assert!(Config::from_toml("[contribute]\npropose = \"always\"\n").is_err());
        assert!(Config::from_toml("[contribute]\nkeep = \"no\"\npropose = \"no\"\n").is_ok());
        for k in ["root", "fork", "keep", "use", "propose", "only_report"] {
            assert!(
                Config::EXAMPLE_TOML.contains(&format!("\n# {k} = ")),
                "the template names {k}"
            );
        }
    }

    #[test]
    fn a_slug_is_read_from_an_address() {
        assert_eq!(slug_of("https://github.com/a/b.git"), Some("a/b".into()));
        assert_eq!(slug_of("https://github.com/a/b/"), Some("a/b".into()));
        assert_eq!(slug_of("git@github.com:a/b"), None);
        assert_eq!(slug_of("https://github.com/a"), None);
    }
}

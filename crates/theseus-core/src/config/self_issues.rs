//! `[self_issues]`: the repository's own open GitHub issues as a second
//! backlog source (theseus-dl4pu).
//!
//! **The owner's issues, and only his (issue 128).** The night reads the repository's open issues live, with the
//! daemon's own GitHub token (`[github] token_secret`), read only, and takes an issue only when the token's own
//! account wrote it AND it carries the `self-improvement` label (`crate::rsi::backlog::issues::Issue::taken`); only
//! its title and body are the work, and no comment is read.
//!
//! **It is on by default** (the owner, 2026-12-13), and it reads nothing until `repo` names a repository. What it
//! reads is the owner's own text, but agents write under his account too, so the label is the lock: no Theseus
//! session can put it on an issue (`issues::label_refusal`).

//! **Why this is a section of its own and not `[self]`.** The keys belong with
//! `[self]` by subject, and the card that asked for them said so. `[self]`'s
//! Rust type lives in `config/self_improve.rs`, which `scripts/keel-guard.py`
//! lists in `KEEL_FILES`: an edit to it is a `keel-file` finding that only a
//! commit signed by a key in `scripts/keel-signers` can clear, and a field on
//! `SelfImproveConfig` — or a `[self.issues]` subtable, which needs one — is
//! such an edit. So the section stands beside it, named for what it is. If
//! the owner would rather have `[self] issues_*`, the move is his signature
//! and three lines.

use serde::{Deserialize, Serialize};

/// `[self_issues]`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SelfIssuesConfig {
    /// Whether the source is read at all. **On by default** (issue 128); it reads nothing until `repo` is named.
    #[serde(default = "on")]
    pub enabled: bool,
    /// The repository to read, `owner/name`. Empty: the source is off
    /// whatever `enabled` says, and health and the night say so.
    #[serde(default)]
    pub repo: String,
    /// A file holding the issue JSON (a JSON array, or an object with an `items` array), which `self.open_work`
    /// lists in chat. The night does not read it: it reads live (issue 128).
    #[serde(default)]
    pub file: String,
    /// Read only the issues labelled with this version (the owner's rule of
    /// 2026-11-12: one issue per bucket, each tagged with the version it is
    /// planned for). Empty: every open issue.
    #[serde(default)]
    pub version_label: String,
    /// The most issues one night takes as candidates, newest first.
    #[serde(default = "default_max")]
    pub max: usize,
    /// GitHub's API at another address: a loopback stand-in for a test. Unset: `https://api.github.com`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

fn default_max() -> usize {
    20
}

fn on() -> bool {
    true
}

impl Default for SelfIssuesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            repo: String::new(),
            file: String::new(),
            version_label: String::new(),
            max: default_max(),
            endpoint: None,
        }
    }
}

impl SelfIssuesConfig {
    /// A config that says nothing serializes to nothing.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    /// Whether to read the source: switched on, with a repository named.
    pub fn reads(&self) -> bool {
        self.enabled && !self.repo.trim().is_empty()
    }

    /// Why the config refuses to read, in the operator's words, or `None`
    /// when it is readable. Plan-time validation, as the AWS surface does it:
    /// a misshapen repository is said once rather than failing a night.
    pub fn refusal(&self) -> Option<String> {
        if !self.enabled {
            return Some("[self_issues] enabled is false".into());
        }
        let repo = self.repo.trim();
        if repo.is_empty() {
            return Some("[self_issues] repo names no repository".into());
        }
        if crate::rsi::backlog::issues::repo_parts(repo).is_none() {
            return Some(format!(
                "[self_issues] repo must be owner/name, not {repo:?}"
            ));
        }
        if let Some(e) = self.endpoint.as_deref() {
            let loopback = ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"];
            if !(e.starts_with("https://") || loopback.iter().any(|l| e.starts_with(l))) {
                return Some(format!(
                    "[self_issues] endpoint must be https://, or a loopback stand-in, not {e:?}"
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::SelfIssuesConfig;

    #[test]
    fn it_is_on_by_default_and_reads_nothing_until_a_repository_is_named() {
        let c = SelfIssuesConfig::default();
        assert!(c.enabled, "on by default (issue 128)");
        assert!(!c.reads(), "no repository named: nothing is read");
        assert!(c.is_default());
        assert_eq!(
            c.refusal().as_deref(),
            Some("[self_issues] repo names no repository")
        );
        let off = SelfIssuesConfig {
            enabled: false,
            ..Default::default()
        };
        assert_eq!(
            off.refusal().as_deref(),
            Some("[self_issues] enabled is false")
        );
    }

    #[test]
    fn a_misshapen_repository_is_refused_at_plan_time_and_a_good_one_is_not() {
        let mut c = SelfIssuesConfig {
            repo: "not-a-repo".into(),
            ..Default::default()
        };
        assert!(c.refusal().unwrap().contains("owner/name"), "{c:?}");
        assert!(!c.reads() || c.refusal().is_some());
        c.repo = "harbourworks/lanterns".into();
        assert_eq!(c.refusal(), None, "no file is needed: the night reads live");
        assert!(c.reads());
    }

    #[test]
    fn an_endpoint_is_https_or_a_loopback_stand_in() {
        let mut c = SelfIssuesConfig {
            repo: "harbourworks/lanterns".into(),
            endpoint: Some("http://example.invalid".into()),
            ..Default::default()
        };
        assert!(c.refusal().unwrap().contains("endpoint"), "{c:?}");
        for ok in [
            "https://ghe.example.invalid/api/v3",
            "http://127.0.0.1:4242",
        ] {
            c.endpoint = Some(ok.into());
            assert_eq!(c.refusal(), None, "{ok}");
        }
    }
}

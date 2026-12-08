//! `[github.acts]` (issue 92): the repositories the typed GitHub acts work on. Empty, the
//! default: no act is offered. Only the owner writes it; a change Theseus proposes takes his card
//! and code (`config/sensitivity.rs`, `GITHUB_ACTS_REASON`).

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitHubActs {
    /// `owner/name` of each repository the acts may reply, resolve and comment in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<String>,
    /// A loopback stand-in for GitHub's API (`http://127.0.0.1:<port>`): tests and scratch
    /// daemons only. None: `https://api.github.com`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

impl GitHubActs {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Each repository is `owner/name`, and the stand-in is on this machine.
    pub fn validate(&self) -> Result<()> {
        for r in &self.repos {
            if !repo_ok(r) {
                anyhow::bail!(
                    "github.acts.repos has {r:?}, which is not owner/name (letters, digits, \
                     '-', '_' and '.')"
                );
            }
        }
        if let Some(e) = &self.endpoint {
            if !super::dev_origin_ok(e) {
                anyhow::bail!(
                    "github.acts.endpoint = {e:?} is not a stand-in on this machine: it must be \
                     http://, then localhost or a loopback address, then a port"
                );
            }
        }
        Ok(())
    }
}

/// Whether `r` is `owner/name` as GitHub spells one.
pub fn repo_ok(r: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    matches!(r.split_once('/'), Some((o, n)) if part(o) && part(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repo_is_owner_slash_name_and_the_endpoint_is_local() {
        for ok in ["example/repo", "a-b/c.d_e"] {
            assert!(repo_ok(ok), "{ok}");
        }
        for bad in ["example", "a/b/c", "/repo", "a/", "a b/c", "../x", "a/.."] {
            assert!(!repo_ok(bad), "{bad}");
        }
        let mut a = GitHubActs {
            repos: vec!["example/repo".into()],
            endpoint: Some("http://127.0.0.1:7498".into()),
        };
        a.validate().unwrap();
        a.endpoint = Some("https://api.github.com".into());
        assert!(a.validate().is_err());
        a.endpoint = None;
        a.repos.push("nope".into());
        assert!(a.validate().is_err());
    }
}

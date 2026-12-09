//! `[github.acts]` (issue 92): the repositories the typed GitHub acts work on. Empty, the
//! default: no act is offered. Only the owner writes it; a change Theseus proposes is his own
//! press of Approve, with no code (issue 94: `config_change::press`; `endpoint`, an address,
//! keeps the code beside it).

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

/// What `config.show` says of this setting (issue 94), after the setting's own line, so that "what
/// can you do on GitHub?" is answered by a read of it and "turn on the GitHub acts for this
/// repository" leads to a `config.propose` of `github.acts.repos` on the owner's turn. It is read
/// only from a tool result, so it costs no first request anything.
pub const SAYS: &str =
    "[github.acts] repos lists the repositories where the five GitHub acts work, as the \
     owner's account: reply in a review thread, resolve a thread, unresolve a thread, comment on a \
     pull request, and delete your own comment. Empty means none is switched on. To switch them on \
     or off for a repository, propose the new whole list with config.propose (path \
     github.acts.repos, a list of owner/name): the owner presses Approve himself, with no code";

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

//! Where an accepted change goes, and who merges it (issue 172). There is one road: a yes, a branch, a pull request, a
//! merge into the root's main. Two things on it are not the same for everybody, and both are here: whose repository the
//! branch is in, with which credential, and whether this Theseus merges it itself. An install of the root's own does
//! ([`Road::ours`]); one that contributes from a fork leaves that to the people who keep the root.

use anyhow::Result;

use super::github::{Account, GitHub};
use super::push::To;
use super::{github, KEY_WAIT};
use crate::config::contribute::{remote_slug, Choice};
use crate::rpc::Core;
use crate::rsi::tree::Place;
use crate::secrets::Waited;

/// The road of this install.
#[derive(Debug, Clone)]
pub struct Road {
    /// The shared repository on GitHub, `owner/name`. None where an install of the root's own keeps it elsewhere: there
    /// is no pull request there, and the rest of the road is the same.
    pub root: Option<String>,
    /// Where the branch goes, in words: the fork, the root itself, or the address of one that is not on GitHub.
    pub home: String,
    /// The address main is pushed to, where this Theseus merges its changes itself.
    pub own: Option<String>,
    pub keep: Choice,
    pub propose: Choice,
}

impl Road {
    /// The road of `cfg`; none where nothing is built (`only_report`). `remote` is what the clone calls the root. An
    /// address that is GitHub's and names no repository is an error: main would move and no pull request say so.
    pub fn of(cfg: &crate::Config, p: &Place, remote: &str) -> Result<Option<Self>> {
        let c = &cfg.contribute;
        if c.only_report {
            return Ok(None);
        }
        if let (Some(fork), Some(root)) = (c.ladder(), c.root()) {
            return Ok(Some(Self {
                root: Some(root),
                home: fork.to_string(),
                own: None,
                keep: c.keep,
                propose: c.propose,
            }));
        }
        // Read where main is pushed to, not from a setting: the branch, its pull request and main cannot part.
        let url = p.git_ok(&p.repo, &["remote", "get-url", "--push", "--all", remote])?;
        if url != p.git_ok(&p.repo, &["remote", "get-url", "--all", remote])? || url.contains('\n')
        {
            anyhow::bail!(
                "main is read from one address and pushed to another, or to several, so where a fix would go is not one \
                 place: give the clone's remote {remote} one address"
            );
        }
        // A folder named from the clone's own is that folder, wherever a git runs.
        let url = match url.contains(':') || url.starts_with('/') {
            true => url,
            false => std::fs::canonicalize(p.repo.join(&url))?
                .to_string_lossy()
                .into_owned(),
        };
        let root = match c.git_base.as_deref() {
            Some(base) => (url.strip_prefix(base))
                .map(|s| s.trim_matches('/').trim_end_matches(".git").to_string()),
            None => remote_slug(&url)?,
        };
        Ok(Some(Self {
            // The place itself, without anybody's name or key in it: a yes is for it, and not for a remote's name.
            home: match (&root, url.split_once('@')) {
                (Some(root), _) => root.clone(),
                (None, Some((_, at))) => at.to_string(),
                (None, None) => url.clone(),
            },
            root,
            own: Some(url),
            keep: Choice::Ask,
            propose: Choice::Ask,
        }))
    }

    pub fn ours(&self) -> bool {
        self.own.is_some()
    }

    /// Whether a pull request is opened when a change is sent.
    pub fn proposes(&self) -> bool {
        self.root.is_some() && self.propose != Choice::No
    }

    /// Whether the settings alone say yes to every step of sending.
    pub fn standing(&self) -> bool {
        !self.ours() && self.keep == Choice::Yes && self.propose != Choice::Ask
    }

    /// The account whose branch it is, as GitHub names one of its branches (`owner:branch`).
    pub fn owner(&self) -> &str {
        self.home.split_once('/').map_or("", |(o, _)| o)
    }
}

/// What a change is sent with: who it is by, where its branch goes, and GitHub, which answered.
#[derive(Clone)]
pub struct Way {
    /// Who the commit is by: a name and an address that may be public.
    pub by: (String, String),
    pub to: To,
    /// None where the root is not on GitHub.
    pub hub: Option<GitHub>,
}

/// Why nothing can be sent just now, in words that hold nothing of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoWay {
    pub why: String,
    /// It is the person's to mend: it does not pass by itself.
    pub his: bool,
}

impl NoWay {
    fn his(why: String) -> Self {
        Self { why, his: true }
    }

    /// GitHub did not answer, or was not well.
    pub fn passes(why: String) -> Self {
        Self { why, his: false }
    }
}

impl Core {
    /// What `l` is gone along with, asked of GitHub now; or why not.
    pub(in crate::rsi) async fn contribute_way(&self, l: &Road, p: &Place) -> Result<Way, NoWay> {
        let Some(url) = l.own.clone() else {
            let (hub, key, who) = self.contribute_key().await?;
            let site = self.cfg.contribute.git_base.clone();
            return Ok(Way {
                by: (who.login.clone(), who.no_reply()),
                to: To::Fork {
                    url: github::git_url(site.as_deref(), &l.home),
                    site,
                    key,
                },
                hub: Some(hub),
            });
        };
        let hub = match &l.root {
            Some(root) => Some(self.own_hub(root).await?),
            None => None,
        };
        Ok(Way {
            by: theseus_store::blocking(|| p.identity()),
            to: To::Own { url },
            hub,
        })
    }

    /// GitHub for the pull requests of a root that is this install's own, with the token the loop already reads that
    /// repository's issues with (`[github] token_secret`). It must be one that may write there.
    async fn own_hub(&self, root: &str) -> Result<GitHub, NoWay> {
        let name = &self.cfg.github.token_secret;
        let his = |what: &str| {
            NoWay::his(format!(
                "a pull request needs a GitHub key that may write to {root}, and the one Theseus reads its issues with {what}"
            ))
        };
        let Waited::Ready(key) = self.secrets.wait(name, KEY_WAIT).await else {
            return Err(his("could not be read"));
        };
        let hub = GitHub::new(key, self.cfg.contribute.endpoint.as_deref())
            .map_err(|e| NoWay::his(e.message))?;
        match hub.repo(root).await {
            Ok(Some(r)) if r.push => Ok(hub),
            Ok(_) => Err(his("may not")),
            Err(e) if e.status == Some(401) => Err(his("is not known to GitHub any more")),
            Err(e) => Err(NoWay::passes(self.tools.scrubber.scrub(&e.message).0)),
        }
    }

    /// GitHub with the key a contributor's Theseus is given, that key, and the account it is; or why not, in words that
    /// hold nothing of the key.
    pub(super) async fn contribute_key(
        &self,
    ) -> Result<(GitHub, crate::secrets::Secret, Account), NoWay> {
        let c = &self.cfg.contribute;
        let Some(key) = self.secrets.own_key(KEY_WAIT).await else {
            return Err(NoWay::his(format!(
                "the GitHub key ([secrets] {}) is not there: run `theseus self setup`",
                c.key()
            )));
        };
        let hub =
            GitHub::new(key.clone(), c.endpoint.as_deref()).map_err(|e| NoWay::his(e.message))?;
        let who = hub.account().await.map_err(|e| match e.status {
            Some(401) => {
                NoWay::his("GitHub does not know the key any more: run `theseus self setup`".into())
            }
            _ => NoWay::passes(self.tools.scrubber.scrub(&e.message).0),
        })?;
        Ok((hub, key, who))
    }
}

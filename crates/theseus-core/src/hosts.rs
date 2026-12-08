//! Work hosts, slice 2 (issue 87; `docs/design/work-hosts.md`, signed by the owner 2026-12-08):
//! the machines the owner owns that Theseus may later send typed jobs to. **No job is sent to a
//! host in this slice.** What it does:
//!
//! - **The key** ([`agent`]): each ssh host's `[secrets]` credential, resolved after serving and
//!   added from zeroizing memory to the daemon's private ssh-agent in `<state_dir>/hosts/`, which
//!   is on the floor. No key is in an argv, an environment, a file, a row or a log, and none is
//!   ever a file in the owner's ssh directory.
//! - **The reach probe** ([`probe`], [`ssh`]): the host's keys scanned and the pinned one kept, a
//!   host offering only others quarantined with no connection made; then the runner's `probe`
//!   verb, the only one `scripts/host/runner` serves as the key's forced command. This machine (a
//!   `local` host) is probed by the daemon running the same runner itself.
//! - **The tender** ([`tender`]): a probe of every host after serving, and on the owner's
//!   `theseus hosts probe`; rows `host.reached`, `host.unreachable`, `host.key_mismatch`.
//! - **Health** ([`health`]): the `hosts:` line and its warnings.
//!
//! The installation is the owner's: `theseus hosts install <name>`, in his own terminal with his
//! own access, copies the runner and writes the forced-command line (`ssh::authorized_line`).
//! Theseus's key cannot put itself anywhere.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use theseus_protocol::hosts::{HostEntry, HostProbe, HostsHealth, HostsListResult};
use zeroize::Zeroizing;

use crate::config::work_hosts::{Reach, WorkHostsConfig};
use crate::secrets::{SecretBoard, Waited};

pub mod agent;
pub mod health;
pub mod probe;
pub mod ssh;
mod tender;

#[cfg(test)]
mod tests;

/// The hosts' directory under the state directory: on the floor.
pub const DIR: &str = "hosts";

/// The runner, as this build carries it: what `theseus hosts install` copies and what the daemon
/// runs for a local host.
pub const RUNNER: &str = include_str!("../../../scripts/host/runner");

/// Where the runner lives on a host, under the login's home.
pub const RUNNER_HOME_PATH: &str = ".theseus-runner/runner";

/// The runner's sha256, as a probe reports it.
pub fn runner_digest() -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(RUNNER.as_bytes()))
}

/// The hosts' directory under `state`.
pub fn dir(state: &Path) -> PathBuf {
    state.join(DIR)
}

/// The board: the listed hosts, the secrets board their keys come from, the private agent, the
/// last probe of each, and the hosts quarantined this run.
#[derive(Default)]
pub struct Hosts {
    cfg: WorkHostsConfig,
    secrets: Option<Arc<SecretBoard>>,
    dir: PathBuf,
    bins: agent::Bins,
    agent: tokio::sync::Mutex<Option<agent::Agent>>,
    key_error: std::sync::Mutex<Option<String>>,
    probes: std::sync::Mutex<BTreeMap<String, HostProbe>>,
    quarantined: std::sync::Mutex<BTreeSet<String>>,
    /// Why the hosts' directory could not be made as the runtime was built: then no agent starts
    /// this run, since a directory made later would be outside the mask of every job already
    /// running (review r2's B1).
    early_failure: Option<String>,
}

impl Hosts {
    /// The board. The hosts' directory is made here, as the runtime is built and before any job
    /// starts, so the light mask covers it for every job from the first (a mask covers what is
    /// there when the job starts); the key loads into it only after serving.
    pub fn new(cfg: &crate::Config, secrets: Arc<SecretBoard>, state: &Path) -> Self {
        let dir = dir(state);
        let early = agent::private_dir(&dir).err();
        if let Some(why) = &early {
            tracing::warn!(%why, "the work hosts' directory was not made at the start");
        }
        Self {
            cfg: cfg.work_hosts.clone(),
            secrets: Some(secrets),
            dir,
            early_failure: early,
            ..Self::default()
        }
    }

    /// The board with stand-ins for the programs (a test's fake host).
    #[cfg(test)]
    pub(crate) fn with_bins(mut self, bins: agent::Bins) -> Self {
        self.bins = bins;
        self
    }

    /// The board as a start that could not make the hosts' directory leaves it (a test).
    #[cfg(test)]
    pub(crate) fn failed_early(mut self, why: &str) -> Self {
        self.early_failure = Some(why.into());
        self
    }

    /// Whether any host is listed.
    pub fn listed(&self) -> bool {
        !self.cfg.hosts.is_empty()
    }

    pub fn config(&self) -> &WorkHostsConfig {
        &self.cfg
    }

    /// The `[secrets]` names of the ssh hosts' keys, once each.
    fn credentials(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .cfg
            .hosts
            .values()
            .filter(|h| h.reach == Reach::Ssh)
            .filter_map(|h| h.credential.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The agent's socket and each key's public half, starting the agent when it is not running.
    async fn ensure_agent(&self) -> Result<(PathBuf, BTreeMap<String, (String, PathBuf)>), String> {
        if let Some(why) = &self.early_failure {
            return Err(format!(
                "the hosts' directory could not be made at the start ({why}), so no key is held \
                 this run: fix it and restart"
            ));
        }
        let mut held = self.agent.lock().await;
        if let Some(a) = held.as_mut() {
            if a.alive() {
                return Ok((a.socket.clone(), a.publics.clone()));
            }
        }
        *held = None;
        let mut keys = Vec::new();
        for name in self.credentials() {
            keys.push((name.clone(), self.key(&name).await?));
        }
        let started = agent::start(&self.bins, &self.dir, keys).await;
        let out = started.map(|a| {
            let out = (a.socket.clone(), a.publics.clone());
            *held = Some(a);
            out
        });
        *self.key_error.lock().unwrap_or_else(|e| e.into_inner()) = out.as_ref().err().cloned();
        out
    }

    /// One key's value, waited for as a turn waits for its secrets.
    async fn key(&self, name: &str) -> Result<Zeroizing<String>, String> {
        let board = self
            .secrets
            .as_ref()
            .ok_or_else(|| format!("no secrets board holds [secrets] {name}"))?;
        match board.wait(name, crate::turn::SECRET_WAIT).await {
            Waited::Ready(s) => Ok(Zeroizing::new(s.expose().to_string())),
            Waited::Failed(why) => Err(format!(
                "the work host key, [secrets] {name}, did not resolve ({why})"
            )),
            Waited::Resolving => Err(format!(
                "the work host key, [secrets] {name}, is still resolving"
            )),
            Waited::Absent => Err(format!(
                "the work host key names [secrets] {name}, which is not configured"
            )),
        }
    }

    /// Probe one host by name.
    pub async fn probe(&self, name: &str) -> Result<HostProbe, String> {
        let h = self
            .cfg
            .hosts
            .get(name)
            .ok_or_else(|| format!("no host {name:?} is listed in [work_hosts]"))?;
        let quarantined = self
            .quarantined
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(name);
        let p = match (h.reach, quarantined) {
            (Reach::Local, _) => probe::local(&self.bins, &self.dir, name).await,
            (Reach::Ssh, true) => probe::failed(
                probe::begun(name, "ssh"),
                "quarantined",
                "quarantined earlier this run: its host key was not the pinned one",
                std::time::Instant::now(),
            ),
            (Reach::Ssh, false) => self.probe_ssh(name, h).await,
        };
        if p.state == "quarantined" {
            self.quarantined
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(name.to_string());
        }
        self.probes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), p.clone());
        Ok(p)
    }

    async fn probe_ssh(&self, name: &str, h: &crate::config::work_hosts::WorkHost) -> HostProbe {
        let began = std::time::Instant::now();
        let (socket, publics) = match self.ensure_agent().await {
            Ok(a) => a,
            Err(why) => return probe::failed(probe::begun(name, "ssh"), "no_key", why, began),
        };
        let (Some(address), Some(user), Some(pin), Some(cred)) = (
            h.address.as_deref(),
            h.user.as_deref(),
            h.host_key.as_deref(),
            h.credential.as_deref(),
        ) else {
            let why = "the host's table lacks what an ssh host needs";
            return probe::failed(probe::begun(name, "ssh"), "error", why, began);
        };
        let Some((_, public)) = publics.get(cred) else {
            let why = format!("the agent holds no key for [secrets] {cred}");
            return probe::failed(probe::begun(name, "ssh"), "no_key", why, began);
        };
        let r = probe::Remote {
            name,
            address,
            user,
            pin,
            agent: &socket,
            public,
        };
        probe::remote(&self.bins, &self.dir, &r).await
    }

    /// Every listed host's last probe.
    pub fn probes(&self) -> BTreeMap<String, HostProbe> {
        self.probes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Health's `hosts:` line, or `None` when no host is listed.
    pub fn health(&self, now_ms: u64) -> Option<HostsHealth> {
        health::health(&self.cfg, &self.probes(), now_ms)
    }

    /// What `hosts.list` answers: the hosts, Theseus's public key, the runner.
    pub async fn list(&self) -> HostsListResult {
        let probes = self.probes();
        let (publics, key_error) = match self.credentials().is_empty() {
            true => (BTreeMap::new(), None),
            false => match self.ensure_agent().await {
                Ok((_, publics)) => (publics, None),
                Err(why) => (BTreeMap::new(), Some(why)),
            },
        };
        let hosts = health::in_order(&self.cfg)
            .into_iter()
            .map(|(name, h)| HostEntry {
                name: name.to_string(),
                label: h.label.clone(),
                reach: h.reach.as_str().into(),
                address: h.address.clone(),
                user: h.user.clone(),
                host_key: h.host_key.clone(),
                holds: h.holds.as_str().into(),
                kinds: h.kinds.clone(),
                public_key: h
                    .credential
                    .as_ref()
                    .and_then(|c| publics.get(c))
                    .map(|(line, _)| line.clone()),
                probe: probes.get(name).cloned(),
            })
            .collect();
        HostsListResult {
            hosts,
            order: self.cfg.order.clone(),
            key_error,
            runner: RUNNER.to_string(),
            runner_digest: runner_digest(),
        }
    }
}

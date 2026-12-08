//! Work hosts (issue 87, slice 2; `docs/design/work-hosts.md`): `hosts.list`, `hosts.probe`, and
//! health's `hosts:` line. No job is sent to a host in this slice: a probe is the runner's `probe`
//! verb, and nothing else.

use serde::{Deserialize, Serialize};

/// What one probe of a host found. Never a key, an agent socket's path or an address.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HostProbe {
    /// The host's name in `[work_hosts]`.
    pub host: String,
    /// `ssh` or `local`.
    pub reach: String,
    /// `up`; `down` (no answer); `quarantined` (its host key is not the pinned one);
    /// `not_installed` (it refused Theseus's key: `theseus hosts install`); `no_key` (the daemon
    /// holds no key yet); `error` (its answer could not be read).
    pub state: String,
    pub at_unix_ms: u64,
    pub took_ms: u64,
    /// Why, when it is not up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub cpus: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub mem_total_mb: Option<u64>,
    /// `MemAvailable`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub mem_available_mb: Option<u64>,
    /// Memory pressure, `some avg10`; none when the host cannot report it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub psi_some_avg10: Option<f64>,
    /// The five-minute load average.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub load5: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub disk_total_gb: Option<f64>,
    /// Free disk on the filesystem of the login's home, where lanes live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub disk_free_gb: Option<f64>,
    /// The controllers the login's user manager delegates (`memory`, `cpu`): what a job's unit
    /// could be capped with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional))]
    pub caps: Vec<String>,
    /// The sha256 of the runner the host ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub runner_digest: Option<String>,
    /// The credential-class files in the login's home, by name relative to it, never contents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional))]
    pub credential_files: Vec<String>,
}

/// Health's `hosts:` line, its warnings, and each host's last probe. None in health when no host
/// is listed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HostsHealth {
    pub line: String,
    /// A resource note that disagrees with the probe, credential-class files in a login, a runner
    /// that is not this build's, a host that cannot cap or measure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional))]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional))]
    pub probes: Vec<HostProbe>,
}

/// `hosts.list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HostsListParams {}

/// One listed host, as the owner's config says it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HostEntry {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub label: Option<String>,
    pub reach: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub user: Option<String>,
    /// The pinned host key's fingerprint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub host_key: Option<String>,
    pub holds: String,
    pub kinds: Vec<String>,
    /// The public half of the key Theseus offers this host, one OpenSSH line: what
    /// `theseus hosts install` places there with the forced command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub public_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub probe: Option<HostProbe>,
}

/// What `hosts.list` answers: the hosts with the public half of each one's key, the order, and the
/// runner `theseus hosts install` copies.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HostsListResult {
    pub hosts: Vec<HostEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional))]
    pub order: Vec<String>,
    /// Why the daemon holds no key yet, when an ssh host is listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub key_error: Option<String>,
    /// The runner's text, as this build carries it.
    pub runner: String,
    pub runner_digest: String,
}

/// `hosts.probe`: one host by name, or every listed host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HostsProbeParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub host: Option<String>,
}

/// What `hosts.probe` answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HostsProbeResult {
    pub probes: Vec<HostProbe>,
}

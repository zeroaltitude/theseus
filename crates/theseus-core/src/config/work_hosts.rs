//! `[work_hosts]` and `[policy.hosts]` (issue 87, slice 2; `docs/design/work-hosts.md`): the
//! machines the owner owns that Theseus may send typed work to, each with how it is reached, what
//! kinds of job it takes, what it holds besides work, its resource note and the owner's ceilings;
//! and the posture of a host job by its kind.
//!
//! Nothing here sends a job: slice 2 parses and checks the tables, reaches each host with the
//! runner's `probe` and nothing else, and says what it found in health. Empty by default, so a
//! config with no host listed behaves exactly as before.
//!
//! Who changes these tables: the owner, in his own file, freely; Theseus only through
//! `config.propose`, whose card for any of them is the owner's own press of Approve
//! (`config_change::press`, decision D-A). This file is on the keel list
//! (`scripts/keel-guard.py`), so a branch that loosens what it accepts stops at the owner.

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// The kinds of job a host may take, typed on a call and never read from a command line.
pub const KINDS: [&str; 5] = ["build", "test", "clippy", "gate", "run"];

/// The CPU architectures a host may declare.
pub const ARCHES: [&str; 2] = ["aarch64", "x86_64"];

/// The longest a host's name may be: it names a directory, a row's field and a posture key.
pub const MAX_NAME: usize = 32;

/// The longest a label may be.
pub const MAX_LABEL: usize = 80;

/// The longest `max_job_hours` may be: a week.
pub const MAX_JOB_HOURS_CEILING: f64 = 168.0;

/// `[work_hosts]`: the order a typed job is placed in when its call names no host, and the hosts,
/// each a `[work_hosts.<name>]` table beside `order`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkHostsConfig {
    /// Where a typed job goes when the call names no host, first to last. Each entry is a
    /// listed host, once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// The hosts, by name.
    #[serde(flatten)]
    pub hosts: BTreeMap<String, WorkHost>,
}

impl WorkHostsConfig {
    pub fn is_empty(&self) -> bool {
        self.order.is_empty() && self.hosts.is_empty()
    }
}

/// How a host is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Over OpenSSH, by the daemon alone, with a key it holds in memory and a forced command on
    /// the host.
    Ssh,
    /// This machine, the one that serves Theseus.
    Local,
}

impl Reach {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Local => "local",
        }
    }
}

/// What a host holds besides work: what a later sandbox exception may relax there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holds {
    /// Kept for builds, nothing else of the owner's: its loss costs a reinstall.
    Dedicated,
    /// Anything else, and always the machine that serves Theseus.
    Personal,
}

impl Holds {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dedicated => "dedicated",
            Self::Personal => "personal",
        }
    }
}

/// Where a job goes when its host is down or full.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    /// The next host in order, then this machine.
    #[default]
    Next,
    /// Queue until the host returns or the job's time is up.
    Wait,
    /// Return the reason.
    Refuse,
}

/// One `[work_hosts.<name>]` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkHost {
    /// How the host is named in words ("the M1 Max build box").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub reach: Reach,
    /// `ssh`: the host's name or address. Never in a row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// `ssh`: the login on the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// `ssh`: the host key's SHA-256 fingerprint, pinned. Any other key refuses the connection
    /// and quarantines the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_key: Option<String>,
    /// `ssh`: the `[secrets]` entry that holds the private key, a vault reference the daemon
    /// alone reads. Never a value, never a file in an ssh directory, never handed by `[broker]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    pub holds: Holds,
    /// The kinds of job it takes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub fallback: Fallback,
    // The resource note: the host's declaration of its capacity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_gb: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_gb: Option<f64>,
    // The owner's ceilings.
    /// The most of RAM and of CPU that may ever be planned (default 0.85 on a dedicated host,
    /// 0.6 on a personal one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_share: Option<f64>,
    /// Under it no job starts there (default 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_floor_gb: Option<f64>,
    /// The longest any job's time limit may be (default 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_job_hours: Option<f64>,
    /// A notice past it (default 12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_per_hour: Option<u32>,
    /// Used only when the host cannot report its load or cap a job (default 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<u32>,
    /// What an hour of it costs: 0 for a machine the owner owns, so the money lines are inert.
    #[serde(default)]
    pub cost_usd_per_hour: f64,
    // The AWS lines, with the same names. They bind through cost_usd_per_hour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_budget_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_warn_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hourly_alert_usd: Option<f64>,
    /// Also brakes starts: past `runaway_factor × starts_per_hour` (default 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runaway_factor: Option<f64>,
}

impl WorkHost {
    /// The plan share in force.
    pub fn plan_share(&self) -> f64 {
        self.plan_share.unwrap_or(match self.holds {
            Holds::Dedicated => 0.85,
            Holds::Personal => 0.6,
        })
    }

    pub fn disk_floor_gb(&self) -> f64 {
        self.disk_floor_gb.unwrap_or(50.0)
    }

    pub fn max_job_hours(&self) -> f64 {
        self.max_job_hours.unwrap_or(3.0)
    }

    pub fn starts_per_hour(&self) -> u32 {
        self.starts_per_hour.unwrap_or(12)
    }

    pub fn slots(&self) -> u32 {
        self.slots.unwrap_or(2)
    }

    pub fn runaway_factor(&self) -> f64 {
        self.runaway_factor.unwrap_or(10.0)
    }

    /// Whether the money lines can trip: never on a host that costs nothing.
    pub fn money_inert(&self) -> bool {
        self.cost_usd_per_hour == 0.0
    }

    /// How the host is named in words: its label, else its name.
    pub fn words<'a>(&'a self, name: &'a str) -> &'a str {
        self.label.as_deref().unwrap_or(name)
    }
}

/// Whether `name` may name a host: lower-case letters, digits, `-` and `_`, starting with a letter
/// or digit, at most [`MAX_NAME`], and not `order`.
pub fn is_host_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    first_ok
        && name.len() <= MAX_NAME
        && name != "order"
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Whether `s` is a host name or address OpenSSH is given as an argument: letters, digits, `.`,
/// `:` and `-`, never starting with `-` (it would read as an option), at most 253 bytes.
pub fn is_address(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-'))
}

/// Whether `s` is a login: letters, digits, `.`, `_` and `-`, never starting with `-`, at most 32.
pub fn is_login(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Whether `s` is an OpenSSH SHA-256 fingerprint: `SHA256:` and 43 characters of unpadded base64.
pub fn is_fingerprint(s: &str) -> bool {
    s.strip_prefix("SHA256:").is_some_and(|b| {
        b.len() == 43
            && b.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/')
    })
}

/// Whether a `[secrets]` source reads a file inside an ssh directory: a host's key is never a file
/// there (the light mask covers named classes of credential, not every file under home).
fn in_ssh_dir(source: &str) -> bool {
    source.strip_prefix("file:").is_some_and(|p| {
        std::path::Path::new(p)
            .components()
            .any(|c| c.as_os_str() == ".ssh")
    })
}

/// Whether `v` is a finite number of at least `min`.
fn at_least(v: f64, min: f64) -> bool {
    v.is_finite() && v >= min
}

impl crate::config::Config {
    /// `[work_hosts]` and `[policy.hosts]`, checked as the config loads.
    pub(crate) fn validate_work_hosts(&self) -> Result<()> {
        let w = &self.work_hosts;
        let mut locals = 0;
        for (name, h) in &w.hosts {
            if !is_host_name(name) {
                bail!(
                    "[work_hosts.{name}]: a host's name is lower-case letters, digits, - and _, \
                     at most {MAX_NAME}, and not \"order\""
                );
            }
            self.validate_work_host(name, h)?;
            locals += usize::from(h.reach == Reach::Local);
        }
        if locals > 1 {
            bail!("[work_hosts]: {locals} hosts say reach = \"local\": this machine is one host");
        }
        let mut seen = std::collections::BTreeSet::new();
        for name in &w.order {
            if !w.hosts.contains_key(name) {
                bail!("work_hosts.order names {name:?}, which is not a [work_hosts.<name>] table");
            }
            if !seen.insert(name) {
                bail!("work_hosts.order names {name:?} twice");
            }
        }
        for key in self.policy.hosts.keys() {
            let (host, kind) = match key.split_once(':') {
                Some((h, k)) => (Some(h), k),
                None => (None, key.as_str()),
            };
            if !KINDS.contains(&kind) {
                bail!(
                    "policy.hosts.{key:?}: {kind:?} is not a kind of job; the kinds are {}",
                    KINDS.join(", ")
                );
            }
            if let Some(h) = host.filter(|h| !w.hosts.contains_key(*h)) {
                bail!("policy.hosts.{key:?} names the host {h:?}, which is not listed in [work_hosts]");
            }
        }
        Ok(())
    }

    fn validate_work_host(&self, name: &str, h: &WorkHost) -> Result<()> {
        let at = format!("[work_hosts.{name}]");
        if let Some(l) = &h.label {
            if l.trim().is_empty() || l.chars().count() > MAX_LABEL || l.contains(char::is_control)
            {
                bail!("{at} label: one line of words, at most {MAX_LABEL} characters");
            }
        }
        match h.reach {
            Reach::Ssh => self.validate_ssh_host(&at, h)?,
            Reach::Local => {
                let named = [
                    ("address", h.address.is_some()),
                    ("user", h.user.is_some()),
                    ("host_key", h.host_key.is_some()),
                    ("credential", h.credential.is_some()),
                ];
                if let Some((k, _)) = named.iter().find(|(_, set)| *set) {
                    bail!("{at} reach = \"local\" is this machine: remove {k}, which only an ssh host has");
                }
                if h.holds != Holds::Personal {
                    bail!(
                        "{at} reach = \"local\" is the machine that serves Theseus, which is always \
                         holds = \"personal\""
                    );
                }
            }
        }
        if let Some(a) = h.arch.as_deref().filter(|a| !ARCHES.contains(a)) {
            bail!("{at} arch = {a:?}: one of {}", ARCHES.join(", "));
        }
        if h.kinds.is_empty() {
            bail!(
                "{at} kinds: name the kinds of job it takes, of {}",
                KINDS.join(", ")
            );
        }
        let mut kinds = std::collections::BTreeSet::new();
        for k in &h.kinds {
            if !KINDS.contains(&k.as_str()) {
                bail!(
                    "{at} kinds: {k:?} is not a kind of job; the kinds are {}",
                    KINDS.join(", ")
                );
            }
            if !kinds.insert(k) {
                bail!("{at} kinds names {k:?} twice");
            }
        }
        validate_numbers(&at, h)
    }

    fn validate_ssh_host(&self, at: &str, h: &WorkHost) -> Result<()> {
        let need = |v: &Option<String>, k: &str, what: &str| -> Result<String> {
            v.clone()
                .ok_or_else(|| anyhow::anyhow!("{at} reach = \"ssh\" needs {k}: {what}"))
        };
        let address = need(&h.address, "address", "the host's name or address")?;
        if !is_address(&address) {
            bail!("{at} address: a host name or an address (letters, digits, . : -), not starting with -");
        }
        let user = need(&h.user, "user", "the login on the host")?;
        if !is_login(&user) {
            bail!("{at} user: a login (letters, digits, . _ -), not starting with -");
        }
        let key = need(
            &h.host_key,
            "host_key",
            "the host key's fingerprint, as `theseus hosts install` prints it",
        )?;
        if !is_fingerprint(&key) {
            bail!("{at} host_key: \"SHA256:\" and the 43 characters ssh-keygen -l prints");
        }
        let cred = need(
            &h.credential,
            "credential",
            "a [secrets] entry that holds the private key, as a vault reference",
        )?;
        let Some(source) = self.secrets.get(&cred) else {
            bail!(
                "{at} credential = {cred:?} names no [secrets] entry: add one that holds the \
                 private key, such as {cred} = \"op://<vault>/<item>/private key\""
            );
        };
        if in_ssh_dir(source) {
            bail!(
                "{at} credential = {cred:?} is read from a file in an ssh directory: a work host's \
                 key is never a file there; keep it in the vault"
            );
        }
        let handed = self.broker.secrets.contains_key(&cred)
            || self
                .broker
                .programs
                .values()
                .any(|p| p.env.values().any(|s| *s == cred));
        if handed {
            bail!(
                "[broker] names the work host key {cred:?}: the daemon alone holds it, never a \
                 program's environment, so the grant is refused"
            );
        }
        Ok(())
    }
}

/// The resource note, the ceilings and the money lines: each a finite number in its range.
fn validate_numbers(at: &str, h: &WorkHost) -> Result<()> {
    if h.cpus == Some(0) {
        bail!("{at} cpus: at least 1");
    }
    for (k, v) in [("ram_gb", h.ram_gb), ("disk_gb", h.disk_gb)] {
        if let Some(v) = v.filter(|v| !(v.is_finite() && *v > 0.0)) {
            bail!("{at} {k} = {v}: more than 0");
        }
    }
    if let Some(s) = h
        .plan_share
        .filter(|s| !(s.is_finite() && *s > 0.0 && *s <= 1.0))
    {
        bail!("{at} plan_share = {s}: more than 0 and at most 1");
    }
    if let Some(v) = h.disk_floor_gb.filter(|v| !at_least(*v, 0.0)) {
        bail!("{at} disk_floor_gb = {v}: 0 or more");
    }
    if let Some(v) = h
        .max_job_hours
        .filter(|v| !(v.is_finite() && *v > 0.0 && *v <= MAX_JOB_HOURS_CEILING))
    {
        bail!("{at} max_job_hours = {v}: more than 0 and at most {MAX_JOB_HOURS_CEILING}");
    }
    if h.starts_per_hour == Some(0) || h.slots == Some(0) {
        bail!("{at} starts_per_hour and slots: at least 1");
    }
    let money = [
        ("cost_usd_per_hour", Some(h.cost_usd_per_hour)),
        ("monthly_budget_usd", h.monthly_budget_usd),
        ("monthly_warn_usd", h.monthly_warn_usd),
        ("hourly_alert_usd", h.hourly_alert_usd),
    ];
    for (k, v) in money {
        if let Some(v) = v.filter(|v| !at_least(*v, 0.0)) {
            bail!("{at} {k} = {v}: 0 or more");
        }
    }
    if let Some(v) = h.runaway_factor.filter(|v| !at_least(*v, 1.0)) {
        bail!("{at} runaway_factor = {v}: at least 1");
    }
    Ok(())
}

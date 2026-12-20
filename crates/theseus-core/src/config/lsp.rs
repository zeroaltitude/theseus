//! `[lsp]` (L2, theseus-n88g.8): the language-server board and its tools,
//! off by default. A server starts lazily, at the first call for a file of
//! its language under a root, never on the start path; it stops when idle
//! for `idle_stop_mins`, at the daemon's stop, or when it gives no answer
//! within `request_timeout_secs`, and the next call starts it again.
//!
//! The servers are the built-in presets (`theseus_lsp::servers`), each with
//! the extensions it serves and the markers its root is found by. A file's
//! server is the first, in `[lsp.servers]`'s order of names then the
//! presets', whose extensions name the file's and whose program is
//! installed. `[lsp.servers.<name>]` changes a preset's `command`,
//! `extensions`, `roots` (its markers), or `settings`, or, with a command
//! and extensions, adds a server.
//!
//! L3 (theseus-n88g.9): with `edit_diagnostics` (on), an edit's result
//! carries its files' errors, waiting up to `edit_wait_ms` for them, where
//! a server for the file's root is up; a server whose `start_on_edit` is on
//! is started for an edit too: on by default for ty, tsgo, and
//! rust-analyzer ([`crate::lsp::START_ON_EDIT`], theseus-ext.12), off for
//! the other presets and the operator's own servers unless set.

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LspConfig {
    /// The `lsp.*` tools, and the servers they start.
    #[serde(default)]
    pub enabled: bool,
    /// A server unused this long stops; the next call starts it again.
    #[serde(default = "default_idle_stop_mins")]
    pub idle_stop_mins: f64,
    /// A request to a ready server unanswered this long is cancelled; the
    /// server stays up if it answers a probe, and is stopped after
    /// `crate::lsp::TIMEOUTS_IN_A_ROW` timeouts in a row.
    #[serde(default = "default_request_timeout_secs")]
    pub request_timeout_secs: u64,
    /// The same bound for a server still loading its index (the first
    /// requests after a start): rust-analyzer took about 140 s on this
    /// repository.
    #[serde(default = "default_cold_timeout_secs")]
    pub cold_timeout_secs: u64,
    /// The most heavy servers up at once (rust-analyzer, and the operator's
    /// own unless they say `heavy = false`): a start past it stops the least
    /// recently used heavy one with no request in flight (`lsp.stopped`,
    /// `why=lru`). Light servers do not count here (issue 140).
    #[serde(default = "default_max_servers")]
    pub max_servers: usize,
    /// The most light servers up at once (ty, pyright, basedpyright, tsgo,
    /// typescript-language-server: tens of MB each), counted apart: a light
    /// start past it stops the least recently used light one, never a heavy
    /// one (issue 140).
    #[serde(default = "default_max_light_servers")]
    pub max_light_servers: usize,
    /// Each server process's memory cap, in MiB (RLIMIT_DATA: its heap and
    /// private writable mappings; `crate::lsp::confine`). Every program it
    /// runs (`cargo`, `rustc`, a proc-macro server) gets the same.
    #[serde(default = "default_memory_mb")]
    pub memory_mb: u64,
    /// The machine's floor for every server (issue 142): while any is up, the
    /// board reads `MemAvailable` every few seconds, and under this many MiB
    /// it stops the largest (by its processes' resident memory) with a plain
    /// line, and starts no heavy server. 0 turns the guard off.
    #[serde(default = "default_min_available_mb")]
    pub min_available_mb: u64,
    /// A self task's own tree gets a language server, inside the builder's
    /// own confinement (`crate::lsp::self_build`): where its `proc.run` of
    /// the server's command would run (L1 in its view, or on the machine
    /// under the mask, the umask and a cgroup of its own), never looser. Off:
    /// no server starts there, and an edit's result says why.
    #[serde(default = "yes")]
    pub self_builds: bool,
    /// In a self task's tree, rust-analyzer runs with proc macros, build
    /// scripts and its check after a save off: ready in seconds, about 7 GB on
    /// this repository against 9 and its checks' 16-19 (build 266's
    /// measurement); the builder's own build and the pre-gate check catch what
    /// it misses. Other servers are unchanged.
    #[serde(default = "yes")]
    pub self_light: bool,
    /// A self task's server keeps running while that task's own build or
    /// test `proc.run`, its pre-gate check or its gate runs. Off (the
    /// default): it is stopped first (`lsp.stopped`, why `compile`), and the
    /// next edit starts it again.
    #[serde(default)]
    pub self_during_compile: bool,
    /// Roots a server is started for after the daemon serves, each through
    /// the gate and confinement any start has: none by default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warm: Vec<String>,
    /// An edit's result carries the errors its files' servers report (L3).
    #[serde(default = "yes")]
    pub edit_diagnostics: bool,
    /// How long an edit waits for them; a file the bound beats is pending.
    #[serde(default = "default_edit_wait_ms")]
    pub edit_wait_ms: u64,
    /// Changes to the presets, and servers of the operator's own.
    #[serde(default)]
    pub servers: BTreeMap<String, LspServerConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LspServerConfig {
    /// Its argv; the preset's when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    /// The file extensions it serves, without the dot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<String>>,
    /// The files that mark a workspace root (`Cargo.toml`, `pyproject.toml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roots: Option<Vec<String>>,
    /// What `workspace/configuration` answers from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<toml::Value>,
    /// Off: this preset is never started.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// An edit of one of its files starts it, as a call would, when it is
    /// not up: judged at `proc.run`'s posture as any start is. Off: an edit
    /// carries diagnostics only from a server already up. Unset: on for the
    /// presets [`crate::lsp::START_ON_EDIT`] names, off for the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_on_edit: Option<bool>,
    /// Counted under `max_servers` (heavy) or `max_light_servers` (light).
    /// Unset: light for the presets [`crate::lsp::LIGHT`] names, heavy for
    /// rust-analyzer and the operator's own servers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavy: Option<bool>,
}

fn yes() -> bool {
    true
}

impl Default for LspServerConfig {
    fn default() -> Self {
        Self {
            command: None,
            extensions: None,
            roots: None,
            settings: None,
            enabled: true,
            start_on_edit: None,
            heavy: None,
        }
    }
}
fn default_idle_stop_mins() -> f64 {
    10.0
}
fn default_request_timeout_secs() -> u64 {
    30
}
fn default_edit_wait_ms() -> u64 {
    1500
}
fn default_cold_timeout_secs() -> u64 {
    120
}
fn default_max_servers() -> usize {
    4
}
fn default_max_light_servers() -> usize {
    4
}
/// rust-analyzer on this repository peaked at 9.1 GB of data (VmData, what
/// RLIMIT_DATA counts) and died at 8192 (builds 263 and 266, on the M1 Max);
/// 12288 survived every try with its checks on (build 266): about a third over
/// its need, so a server works here and a runaway one stops before the machine
/// swaps.
fn default_memory_mb() -> u64 {
    12288
}

/// A server on a machine with less memory available than this is stopped:
/// one rust-analyzer beside a self build's compile left the owner's 23 GB
/// machine about this much (build 266's measurement).
fn default_min_available_mb() -> u64 {
    4096
}

/// The least and the most `memory_mb` may be.
pub const MEMORY_MB: (u64, u64) = (256, 1 << 20);

/// The most servers `max_servers` (and `max_light_servers`) may allow.
pub const MAX_SERVERS: usize = 64;

/// The longest an edit may wait for its diagnostics.
pub const MAX_EDIT_WAIT_MS: u64 = 30_000;

/// The longest a request may wait.
pub const MAX_REQUEST_TIMEOUT_SECS: u64 = 600;

impl Default for LspConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            idle_stop_mins: default_idle_stop_mins(),
            request_timeout_secs: default_request_timeout_secs(),
            cold_timeout_secs: default_cold_timeout_secs(),
            max_servers: default_max_servers(),
            max_light_servers: default_max_light_servers(),
            memory_mb: default_memory_mb(),
            min_available_mb: default_min_available_mb(),
            self_builds: true,
            self_light: true,
            self_during_compile: false,
            warm: Vec::new(),
            edit_diagnostics: true,
            edit_wait_ms: default_edit_wait_ms(),
            servers: BTreeMap::new(),
        }
    }
}

impl LspConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !(self.idle_stop_mins > 0.0 && self.idle_stop_mins.is_finite()) {
            bail!(
                "lsp.idle_stop_mins = {} must be more than 0",
                self.idle_stop_mins
            );
        }
        if !(1..=MAX_REQUEST_TIMEOUT_SECS).contains(&self.request_timeout_secs) {
            bail!(
                "lsp.request_timeout_secs = {} is outside 1 to {MAX_REQUEST_TIMEOUT_SECS}",
                self.request_timeout_secs
            );
        }
        if !(1..=MAX_REQUEST_TIMEOUT_SECS).contains(&self.cold_timeout_secs) {
            bail!(
                "lsp.cold_timeout_secs = {} is outside 1 to {MAX_REQUEST_TIMEOUT_SECS}",
                self.cold_timeout_secs
            );
        }
        if !(1..=MAX_SERVERS).contains(&self.max_servers) {
            bail!(
                "lsp.max_servers = {} is outside 1 to {MAX_SERVERS}",
                self.max_servers
            );
        }
        if !(1..=MAX_SERVERS).contains(&self.max_light_servers) {
            bail!(
                "lsp.max_light_servers = {} is outside 1 to {MAX_SERVERS}",
                self.max_light_servers
            );
        }
        if !(MEMORY_MB.0..=MEMORY_MB.1).contains(&self.memory_mb) {
            bail!(
                "lsp.memory_mb = {} is outside {} to {}",
                self.memory_mb,
                MEMORY_MB.0,
                MEMORY_MB.1
            );
        }
        if self.min_available_mb > MEMORY_MB.1 {
            bail!(
                "lsp.min_available_mb = {} is outside 0 to {}",
                self.min_available_mb,
                MEMORY_MB.1
            );
        }
        if let Some(w) = self
            .warm
            .iter()
            .find(|w| !crate::config::expand(w).is_absolute())
        {
            bail!("lsp.warm: {w:?} must be an absolute path (or start with ~/)");
        }
        if !(1..=MAX_EDIT_WAIT_MS).contains(&self.edit_wait_ms) {
            bail!(
                "lsp.edit_wait_ms = {} is outside 1 to {MAX_EDIT_WAIT_MS}",
                self.edit_wait_ms
            );
        }
        for (name, s) in &self.servers {
            let preset = crate::lsp::preset(name).is_some();
            if !preset && (s.command.is_none() || s.extensions.is_none()) {
                bail!(
                    "lsp.servers.{name} is not a preset ({}), so it needs a command and extensions",
                    crate::lsp::PRESETS.join(", ")
                );
            }
            if s.command.as_ref().is_some_and(Vec::is_empty) {
                bail!("lsp.servers.{name}.command is empty");
            }
            if let Some(e) = s
                .extensions
                .iter()
                .flatten()
                .find(|e| e.is_empty() || e.starts_with('.'))
            {
                bail!("lsp.servers.{name}.extensions: {e:?} must be an extension without its dot");
            }
        }
        Ok(())
    }
}

/// The template's `[lsp]`, un-commented (`config.rs`'s
/// `example_template_uncommented_still_parses`): on, with the defaults, a
/// change to pyright's settings, and a server of the operator's own; as
/// written, with its lines commented, off.
#[cfg(test)]
pub(crate) fn the_templates_lsp_section(l: &LspConfig) {
    assert!(l.enabled);
    assert_eq!(l.idle_stop_mins, 10.0);
    assert_eq!(l.request_timeout_secs, 30);
    assert_eq!(l.cold_timeout_secs, 120);
    assert_eq!(l.max_servers, 4);
    assert_eq!(l.max_light_servers, 4);
    assert_eq!(l.memory_mb, 12288);
    assert_eq!(l.warm, ["~/projects/example"]);
    assert!(l.edit_diagnostics);
    assert_eq!(l.edit_wait_ms, 1500);
    assert!(l.servers["pyright"].settings.is_some());
    assert_eq!(l.servers["pyright"].start_on_edit, Some(true));
    assert_eq!(l.servers["rust-analyzer"].start_on_edit, Some(false));
    assert_eq!(l.servers["some-server"].heavy, Some(false));
    assert_eq!(
        l.servers["some-server"].extensions.as_deref(),
        Some(&["some".to_string()][..])
    );
    l.validate().unwrap();
    assert!(!crate::Config::example().lsp.enabled);
    assert!(crate::Config::example().lsp.is_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(toml: &str) -> Result<crate::Config> {
        let base = crate::Config::EXAMPLE_TOML;
        Ok(crate::Config::from_toml(&format!("{base}\n{toml}"))?)
    }

    /// Off by default, every key with its default, and the checks.
    #[test]
    fn lsp_is_off_by_default_and_its_keys_are_checked() {
        let d = crate::Config::example().lsp;
        assert!(!d.enabled);
        assert_eq!((d.idle_stop_mins, d.request_timeout_secs), (10.0, 30));
        assert_eq!((d.cold_timeout_secs, d.max_servers), (120, 4));
        assert_eq!(d.memory_mb, 12288, "a memory cap with no setting");
        assert!(
            d.warm.is_empty(),
            "no server is warmed unless the config names a root"
        );
        assert!(d.edit_diagnostics);
        assert_eq!(d.edit_wait_ms, 1500);
        // Unset: on for ty, tsgo, and rust-analyzer, off for the rest.
        let starts: Vec<(String, bool)> = crate::lsp::Spec::all(&d)
            .into_iter()
            .map(|s| (s.name, s.start_on_edit))
            .collect();
        let on: Vec<&str> = starts
            .iter()
            .filter(|(_, on)| *on)
            .map(|(n, _)| n.as_str())
            .collect();
        assert_eq!(on, ["rust-analyzer", "ty", "tsgo"], "{starts:?}");
        assert_eq!(starts.len(), crate::lsp::PRESETS.len());
        let off =
            parse("[lsp]\nenabled = true\n[lsp.servers.rust-analyzer]\nstart_on_edit = false\n")
                .unwrap()
                .lsp;
        assert!(crate::lsp::Spec::all(&off)
            .iter()
            .all(|s| s.start_on_edit == (s.name == "ty" || s.name == "tsgo")));
        let cfg = parse("[lsp]\nenabled = true\n").unwrap();
        cfg.validate().unwrap();
        assert!(parse("[lsp]\nidle_stop = 1\n").is_err());
        assert!(parse("[lsp.servers.ty]\nargs = []\n").is_err());
        for bad in [
            "idle_stop_mins = 0.0",
            "request_timeout_secs = 0",
            "request_timeout_secs = 601",
            "cold_timeout_secs = 0",
            "cold_timeout_secs = 601",
            "max_servers = 0",
            "max_servers = 65",
            "max_light_servers = 0",
            "max_light_servers = 65",
            "memory_mb = 255",
            "warm = [\"relative/root\"]",
            "edit_wait_ms = 0",
            "edit_wait_ms = 30001",
            "[lsp.servers.mine]\ncommand = [\"mine\"]",
            "[lsp.servers.ty]\ncommand = []",
            "[lsp.servers.ty]\nextensions = [\".py\"]",
        ] {
            let cfg = parse(&format!("[lsp]\nenabled = true\n{bad}\n")).unwrap();
            assert!(cfg.validate().is_err(), "{bad}");
        }
        let cfg = parse(
            "[lsp]\nenabled = true\n[lsp.servers.mine]\ncommand = [\"mine\", \"--stdio\"]\nextensions = [\"mn\"]\n",
        )
        .unwrap();
        cfg.validate().unwrap();
    }

    /// The machine's floor (issue 142): 4096 MiB available by default, 0 turns it off, and no
    /// more than `memory_mb`'s own bound.
    #[test]
    fn the_memory_floor_has_its_default_and_bounds() {
        let d = crate::Config::example().lsp;
        assert_eq!(d.min_available_mb, 4096);
        let set = parse("[lsp]\nenabled = true\nmin_available_mb = 0\n")
            .unwrap()
            .lsp;
        assert_eq!(set.min_available_mb, 0, "0 turns the guard off");
        set.validate().unwrap();
        let cfg = parse("[lsp]\nenabled = true\nmin_available_mb = 1048577\n").unwrap();
        assert!(cfg.validate().is_err());
    }

    /// A self task's tree gets its server by default (issue 142), and `self_builds = false`
    /// turns it off.
    #[test]
    fn a_self_tasks_tree_gets_its_server_unless_self_builds_is_off() {
        assert!(crate::Config::example().lsp.self_builds);
        let off = parse("[lsp]\nenabled = true\nself_builds = false\n")
            .unwrap()
            .lsp;
        assert!(!off.self_builds);
        off.validate().unwrap();
    }

    /// A self tree's rust-analyzer is light by default (issue 142), and `self_light = false`
    /// runs it with everything on.
    #[test]
    fn a_self_trees_server_is_light_unless_self_light_is_off() {
        assert!(crate::Config::example().lsp.self_light);
        let off = parse("[lsp]\nenabled = true\nself_light = false\n")
            .unwrap()
            .lsp;
        assert!(!off.self_light);
    }

    /// A self task's server stops while the task compiles by default (issue 142), and
    /// `self_during_compile = true` keeps it.
    #[test]
    fn a_self_tasks_server_stops_for_its_compile_unless_set() {
        assert!(!crate::Config::example().lsp.self_during_compile);
        let on = parse("[lsp]\nenabled = true\nself_during_compile = true\n")
            .unwrap()
            .lsp;
        assert!(on.self_during_compile);
    }

    /// Light and heavy servers (issue 140): rust-analyzer and the operator's own heavy, under
    /// `max_servers`; the other presets light, under `max_light_servers` (4); `heavy` sets it.
    #[test]
    fn servers_are_light_or_heavy_by_preset_unless_set() {
        let heavy = |l: &LspConfig| -> Vec<String> {
            crate::lsp::Spec::all(l)
                .into_iter()
                .filter(|s| s.heavy)
                .map(|s| s.name)
                .collect()
        };
        let d = crate::Config::example().lsp;
        assert_eq!(d.max_light_servers, 4);
        assert_eq!(heavy(&d), ["rust-analyzer"]);
        let set = parse(
            "[lsp]\nenabled = true\n[lsp.servers.ty]\nheavy = true\n\
             [lsp.servers.mine]\ncommand = [\"mine\"]\nextensions = [\"mn\"]\n\
             [lsp.servers.rust-analyzer]\nheavy = false\n",
        )
        .unwrap()
        .lsp;
        assert_eq!(heavy(&set), ["mine", "ty"]);
    }
}

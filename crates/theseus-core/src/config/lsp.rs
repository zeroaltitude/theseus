//! `[lsp]` (issue 143): the language servers the `lsp.*` and `code.*` tools
//! ask, off by default. Each `[lsp.servers.<name>]` names a project a service
//! of the machine's serves, and where it is reached: Theseus connects to it
//! and starts, stops and caps nothing (`crate::lsp`; `docs/lsp-service.md`
//! says how the service is run).
//!
//! A file is served by the entry whose `root` holds it, or one of whose
//! `mirrors` does, and whose `extensions` name it. The keys that told the
//! daemon how to run a server itself are retired (`retired_keys`): an entry
//! that has nothing else is read, said in a warning, and serves nothing.

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LspConfig {
    /// The `lsp.*` and `code.*` tools.
    #[serde(default)]
    pub enabled: bool,
    /// A request unanswered this long is cancelled at the server, which is
    /// otherwise left alone.
    #[serde(default = "default_request_timeout_secs")]
    pub request_timeout_secs: u64,
    /// An edit's result carries the errors its files' servers report (L3).
    #[serde(default = "yes")]
    pub edit_diagnostics: bool,
    /// How long an edit waits for them; a file the bound beats is pending.
    #[serde(default = "default_edit_wait_ms")]
    pub edit_wait_ms: u64,
    /// The servers, by the name each is told by.
    #[serde(default)]
    pub servers: BTreeMap<String, LspServerConfig>,
    /// The hub's socket (`theseus-lspd --hub`, issue 144): asked for a server for a workspace no entry covers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LspServerConfig {
    /// The file extensions it serves, without the dot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
    /// The project root the service was started on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// The socket it is reached at (its broker's, `theseus-lspd`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect: Option<String>,
    /// Other checkouts of the same repository it answers read-only questions
    /// about, where a file is the same in both: a directory, or a pattern of
    /// them, `*` standing for any part of one name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirrors: Vec<String>,
    /// The only settings accepted of the service, by the hash its status
    /// gives; any when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_hash: Option<String>,
}

fn yes() -> bool {
    true
}
fn default_request_timeout_secs() -> u64 {
    30
}
/// In a large crate a warm server's errors came 1.0 to 2.3 s after an edit
/// (issue 143's measurements): a second and a half missed most of them.
fn default_edit_wait_ms() -> u64 {
    2500
}

/// The longest an edit may wait for its diagnostics.
pub const MAX_EDIT_WAIT_MS: u64 = 30_000;

/// The longest a request may wait.
pub const MAX_REQUEST_TIMEOUT_SECS: u64 = 600;

impl Default for LspConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            request_timeout_secs: default_request_timeout_secs(),
            edit_diagnostics: true,
            edit_wait_ms: default_edit_wait_ms(),
            servers: BTreeMap::new(),
            hub: None,
        }
    }
}

/// Whether `p` is an absolute path once expanded.
fn absolute(p: &str) -> bool {
    crate::config::expand(p).is_absolute()
}

impl LspServerConfig {
    /// Neither a root nor an address: an entry of the time when Theseus
    /// started its servers, its other keys retired.
    fn unreached(&self) -> bool {
        self.root.is_none() && self.connect.is_none()
    }

    fn validate(&self, name: &str) -> Result<()> {
        if let Some(e) = self
            .extensions
            .iter()
            .find(|e| e.is_empty() || e.starts_with('.'))
        {
            bail!("lsp.servers.{name}.extensions: {e:?} must be an extension without its dot");
        }
        if self.unreached() {
            return Ok(());
        }
        let (Some(root), Some(connect)) = (&self.root, &self.connect) else {
            bail!(
                "lsp.servers.{name} needs both root (the project it serves) and connect (the socket \
                 it is reached at)"
            );
        };
        if self.extensions.is_empty() {
            bail!("lsp.servers.{name} needs extensions: the files it serves");
        }
        for (key, p) in [("root", root), ("connect", connect)] {
            if !absolute(p) {
                bail!(
                    "lsp.servers.{name}.{key}: {p:?} must be an absolute path (or start with ~/)"
                );
            }
        }
        let socket = crate::config::expand(connect);
        if let Some(why) = socket.parent().and_then(crate::rex::shared_dir) {
            bail!(
                "lsp.servers.{name}.connect: {connect:?} is in {why}: a socket's directory is covered whole from every \
                 shell command, so give it one of its own (/run/user/<uid>/theseus-lsp/)"
            );
        }
        for m in &self.mirrors {
            let stars = crate::config::expand(m)
                .components()
                .take(2)
                .any(|c| c.as_os_str().to_string_lossy().contains('*'));
            if !absolute(m) || stars || m.contains("**") {
                bail!(
                    "lsp.servers.{name}.mirrors: {m:?} must be an absolute path (or start with ~/) \
                     in which * stands for part of one name"
                );
            }
        }
        Ok(())
    }
}

impl LspConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// A line for each entry that names no server to reach, for the start's
    /// warnings.
    pub(crate) fn warnings(&self) -> Vec<String> {
        self.servers
            .iter()
            .filter(|(_, s)| s.unreached())
            .map(|(name, _)| {
                format!(
                    "[lsp.servers.{name}] names no server to reach, so it serves nothing: Theseus \
                     starts none itself any more (issue 143). Give it root and connect, the project \
                     and the socket of a language-server service (docs/lsp-service.md), or remove it"
                )
            })
            .collect()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !(1..=MAX_REQUEST_TIMEOUT_SECS).contains(&self.request_timeout_secs) {
            bail!(
                "lsp.request_timeout_secs = {} is outside 1 to {MAX_REQUEST_TIMEOUT_SECS}",
                self.request_timeout_secs
            );
        }
        if !(1..=MAX_EDIT_WAIT_MS).contains(&self.edit_wait_ms) {
            bail!(
                "lsp.edit_wait_ms = {} is outside 1 to {MAX_EDIT_WAIT_MS}",
                self.edit_wait_ms
            );
        }
        for (name, s) in &self.servers {
            s.validate(name)?;
        }
        if let Some(h) = &self.hub {
            if !absolute(h) {
                bail!("lsp.hub: {h:?} must be an absolute path (or start with ~/)");
            }
            if let Some(why) = crate::config::expand(h)
                .parent()
                .and_then(crate::rex::shared_dir)
            {
                bail!(
                    "lsp.hub: {h:?} is in {why}: a socket's directory is covered whole from every shell command, so \
                     give it one of its own (/run/user/<uid>/theseus-lsp/)"
                );
            }
        }
        Ok(())
    }
}

/// The template's `[lsp]`, un-commented (`config.rs`'s
/// `example_template_uncommented_still_parses`): on, with the defaults and
/// one server with a mirror; as written, with its lines commented, off.
#[cfg(test)]
pub(crate) fn the_templates_lsp_section(l: &LspConfig) {
    assert!(l.enabled);
    assert_eq!(l.request_timeout_secs, 30);
    assert!(l.edit_diagnostics);
    assert_eq!(l.edit_wait_ms, 2500);
    let s = &l.servers["rust-example"];
    assert_eq!(s.extensions, ["rs"]);
    assert!(s.root.is_some() && s.connect.is_some());
    assert_eq!(s.mirrors.len(), 2);
    assert!(s.settings_hash.is_some());
    assert_eq!(l.servers.len(), 1);
    assert!(l.hub.is_some());
    assert!(l.warnings().is_empty());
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
    fn lsp_is_off_by_default_and_an_entry_names_a_root_and_an_address() {
        let d = crate::Config::example().lsp;
        assert!(!d.enabled && d.edit_diagnostics && d.servers.is_empty());
        assert_eq!((d.request_timeout_secs, d.edit_wait_ms), (30, 2500));
        parse("[lsp]\nenabled = true\n")
            .unwrap()
            .validate()
            .unwrap();
        assert!(parse("[lsp]\nidle_stop = 1\n").is_err(), "an unknown key");
        assert!(parse("[lsp.servers.ty]\nargs = []\n").is_err());
        let whole = "extensions = [\"rs\"]\nroot = \"~/served\"\nconnect = \"$HOME/run/a.sock\"\n";
        let with = |more: &str| parse(&format!("[lsp]\n[lsp.servers.mine]\n{more}")).unwrap();
        with(&format!(
            "{whole}mirrors = [\"~/trees/*\", \"/srv/b-*/repo\"]\n"
        ))
        .validate()
        .unwrap();
        for bad in [
            "root = \"/a\"\nextensions = [\"rs\"]".to_string(),
            "connect = \"/a.sock\"\nextensions = [\"rs\"]".into(),
            "root = \"/a\"\nconnect = \"/a.sock\"".into(),
            "root = \"a\"\nconnect = \"/a.sock\"\nextensions = [\"rs\"]".into(),
            "root = \"/a\"\nconnect = \"a.sock\"\nextensions = [\"rs\"]".into(),
            "extensions = [\".rs\"]".into(),
            "root = \"/a\"\nconnect = \"/tmp/a.sock\"\nextensions = [\"rs\"]".into(),
            "root = \"/a\"\nconnect = \"~/a.sock\"\nextensions = [\"rs\"]".into(),
            format!("{whole}mirrors = [\"trees/*\"]"),
            format!("{whole}mirrors = [\"/*\"]"),
            format!("{whole}mirrors = [\"/srv/**\"]"),
        ] {
            assert!(with(&bad).validate().is_err(), "{bad}");
        }
        for bad in [
            "request_timeout_secs = 0",
            "request_timeout_secs = 601",
            "edit_wait_ms = 0",
            "edit_wait_ms = 30001",
        ] {
            let cfg = parse(&format!("[lsp]\n{bad}\n")).unwrap();
            assert!(cfg.validate().is_err(), "{bad}");
        }
    }

    /// A config of the time when Theseus ran its servers itself loads: each key that told it how is taken out and
    /// named, and an entry left with no address serves nothing and says so.
    #[test]
    fn the_keys_that_ran_servers_are_retired_and_an_old_config_loads() {
        let old = "[lsp]\nenabled = true\nidle_stop_mins = 10.0\ncold_timeout_secs = 300\nmax_servers = 1\n\
             max_light_servers = 4\nmemory_mb = 12288\nmin_available_mb = 4096\nself_builds = true\n\
             self_light = true\nself_during_compile = false\nwarm = [\"~/x\"]\n\
             [lsp.servers.rust-analyzer]\nstart_on_edit = true\nheavy = true\n\
             [lsp.servers.rust-analyzer.settings.rust-analyzer]\ncheckOnSave = false\n\
             [lsp.servers.tsgo]\ncommand = [\"tsc\", \"--lsp\"]\nroots = [\"tsconfig.json\"]\nenabled = true\n";
        let text = format!("{}\n{old}", crate::Config::EXAMPLE_TOML);
        let (cfg, warnings) = crate::Config::parse(&text).unwrap();
        assert_eq!(cfg.ignored_keys.len(), 16, "{:?}", cfg.ignored_keys);
        assert!(cfg.lsp.enabled);
        assert_eq!(cfg.lsp.servers.len(), 2);
        assert!(crate::lsp::Entry::all(&cfg.lsp).is_empty());
        for says in [
            "lsp.max_servers is retired",
            "lsp.servers.tsgo.command is retired",
            "lsp.servers.rust-analyzer.settings is retired",
            "[lsp.servers.tsgo] names no server to reach",
        ] {
            assert!(
                warnings.iter().any(|w| w.contains(says)),
                "{says}: {warnings:?}"
            );
        }
    }
}

//! `[rex]` (issue 83): the Rex servers Theseus may watch and drive. Rex is a terminal multiplexer
//! whose command line opens panes, types into them and reads their screens; `crate::rex` is what
//! Theseus does with it. Empty by default: with no server named, nothing is watched, the tools are
//! not registered, and Theseus never starts the `rex` program.
//!
//! ```toml
//! [rex]
//! program = "~/.local/bin/rex"      # optional: the rex program (default: `rex` on the daemon's PATH)
//!
//! [rex.servers.local]
//! server = "/run/user/1000/rex/server.sock"   # what `rex -S` is given: a socket, a host's label, an address
//! watch = true                                # follow its events and tell you of a stuck pane (default)
//! ```

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::policy::Posture;

/// `[rex]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RexConfig {
    /// The `rex` program, `~/` or absolute. Unset: `rex` on the daemon's PATH.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// The servers, by a name the owner chooses (lower case letters, digits, `-` and `_`). A tool
    /// call names one of these and nothing else, so Theseus reaches only a server named here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub servers: BTreeMap<String, RexServer>,
}

/// `[rex.servers.<name>]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RexServer {
    /// What `rex --server` is given: a socket's path (`~/` or absolute), a host's label from
    /// `rex hosts`, or an address. A socket's path is also hidden from every shell command
    /// (`crate::rex::mask_paths`).
    pub server: String,
    /// Follow the server's events and tell the owner once, in his DM, when a program in a pane
    /// reports that it is blocked, and again when it clears. Default true: naming a server is the
    /// owner's word that it is his.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub watch: bool,
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

impl RexConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether a server is named.
    pub fn any(&self) -> bool {
        !self.servers.is_empty()
    }
}

/// Whether `name` is a server's name: 1 to 32 of lower case letters, digits, `-` and `_`.
pub fn good_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

impl crate::config::Config {
    /// `[rex]`, and the acting Rex tools' lines in `[policy.tools]`: `rex.open`, `rex.type` and
    /// `rex.key` ask the owner before every call (`approve`, and no line), or, on his own `notify`
    /// line, run and tell him at once with the card's words (issue 138; `rex::told`). `open` would
    /// run with no notice, so it is refused: no setting lowers an act below a notice.
    pub(crate) fn validate_rex(&self) -> Result<()> {
        for tool in crate::rex::ACTS {
            if let Some(p) = self
                .policy
                .tools
                .get(tool)
                .filter(|p| !matches!(**p, Posture::Approve | Posture::Notify))
            {
                bail!(
                    "policy.tools.\"{tool}\" = \"{}\": {tool} would run with no notice. Its line may say \
                     \"approve\" (every call asks; the same as no line) or \"notify\" (it runs and you are told \
                     at once, with the card's words, while the conversation is clean); no setting lowers that",
                    p.as_str()
                );
            }
        }
        if let Some(p) = &self.rex.program {
            let p = p.trim();
            if !(p.starts_with('/') || p.starts_with("~/")) {
                bail!("rex.program = {p:?}: give the rex program's whole path, `~/` or absolute");
            }
        }
        for (name, s) in &self.rex.servers {
            if !good_name(name) {
                bail!(
                    "[rex.servers.{name}]: a server's name is 1 to 32 lower case letters, digits, `-` and `_`"
                );
            }
            let v = s.server.trim();
            if v.is_empty() || v.len() > 512 || v.chars().any(char::is_control) {
                bail!(
                    "rex.servers.{name}.server = {:?}: name the server as `rex --server` takes it: a \
                     socket's path, a host's label or an address",
                    s.server
                );
            }
            if v.starts_with('/') || v.starts_with("~/") {
                let path = crate::config::expand_home(v);
                let dir = path.parent().unwrap_or(std::path::Path::new("/"));
                if let Some(why) = crate::rex::shared_dir(dir) {
                    bail!(
                        "rex.servers.{name}.server = {v:?}: a socket's directory is hidden whole from every shell \
                         command, and {} is {why}: put the socket in a directory of its own, as Rex's own \
                         `rex/server.sock` is",
                        dir.display()
                    );
                }
            }
            if v.starts_with('-') {
                bail!(
                    "rex.servers.{name}.server = {v:?} begins with `-`, which rex would read as an option"
                );
            }
        }
        Ok(())
    }
}

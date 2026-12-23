//! The user's service manager, asked and told by its own program (issue 161).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

/// `systemctl --user` of this user.
pub struct Manager {
    runtime: PathBuf,
}

/// A unit as the manager has it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unit {
    pub active: bool,
    pub enabled: bool,
    /// The file it was read from; none for a unit the manager does not know.
    pub file: Option<PathBuf>,
    /// The files that change it.
    pub drop_ins: Vec<PathBuf>,
}

impl Manager {
    /// It, when it answers.
    pub fn here(runtime: &Path) -> Result<Self> {
        let m = Self {
            runtime: runtime.to_path_buf(),
        };
        m.call(&["show", "-p", "Version"]).context(
            "your user service manager does not answer (systemctl --user), and the language servers run under it. On WSL, \
             /etc/wsl.conf needs systemd=true under [boot]; over ssh or su, log in as this user itself",
        )?;
        Ok(m)
    }

    fn program(&self, name: &str) -> Command {
        let mut c = Command::new(name);
        c.arg("--user")
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .stdin(Stdio::null());
        c
    }

    /// `systemctl --user ARGS`; what it said, or its own words for why not.
    pub fn call(&self, args: &[&str]) -> Result<String> {
        let out = (self.program("systemctl").args(args).output()).context("systemctl")?;
        if !out.status.success() {
            bail!(
                "systemctl --user {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn unit(&self, name: &str) -> Result<Unit> {
        let keys = "ActiveState,UnitFileState,FragmentPath,DropInPaths";
        let text = self.call(&["show", "-p", keys, "--", name])?;
        let get = |k: &str| {
            let v = text
                .lines()
                .find_map(|l| l.strip_prefix(k)?.strip_prefix('='));
            v.unwrap_or("").to_string()
        };
        Ok(Unit {
            active: matches!(
                get("ActiveState").as_str(),
                "active" | "activating" | "reloading"
            ),
            enabled: get("UnitFileState") == "enabled",
            file: Some(get("FragmentPath"))
                .filter(|f| !f.is_empty())
                .map(PathBuf::from),
            drop_ins: get("DropInPaths")
                .split_whitespace()
                .map(PathBuf::from)
                .collect(),
        })
    }

    /// The last lines the journal has of `name`: why it did not start.
    pub fn last_words(&self, name: &str) -> String {
        let out = self
            .program("journalctl")
            .args(["--quiet", "--no-pager", "-o", "cat", "-n", "5", "-u", name])
            .output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        let text = text.unwrap_or_default();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        lines.join(" / ")
    }
}

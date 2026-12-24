//! The user's service manager, asked and told by its own program (issue 161).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use super::files::{placed, Sums, Whose};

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

/// A unit the setup makes: its name, the file it is read from, and the drop-ins that are the setup's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Own {
    pub name: String,
    pub file: PathBuf,
    pub drop_ins: Vec<PathBuf>,
}

/// The paths of a list as `systemctl show` prints it: with spaces between, one that has a space in quotes.
fn paths(s: &str) -> Vec<PathBuf> {
    let (mut out, mut one, mut quote) = (Vec::new(), String::new(), None);
    let mut all = s.chars();
    while let Some(c) = all.next() {
        match (c, quote) {
            ('\\', _) => one.extend(all.next()),
            ('"' | '\'', None) => quote = Some(c),
            (c, Some(q)) if c == q => quote = None,
            (' ', None) => out.push(std::mem::take(&mut one)),
            _ => one.push(c),
        }
    }
    out.push(one);
    out.into_iter()
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect()
}

impl Unit {
    /// The files that make it somebody else's: it is read from another file than the setup's, that file is not as the setup wrote
    /// it, or a drop-in that is not changes it. None for one the manager does not know.
    pub fn theirs(&self, sums: &Sums, own: &Own) -> Vec<PathBuf> {
        let same = |a: &Path, b: &Path| placed(a) == placed(b);
        // One that is gone since the manager read it is nobody's.
        let ours = |f: &Path| matches!(sums.whose(f), Whose::Ours | Whose::Nobody);
        // It runs, and from no file: nobody knows whose it is.
        if self.active && self.file.is_none() {
            return vec![PathBuf::from("no file it can be told by")];
        }
        let file = self.file.iter().filter(|f| !same(f, &own.file) || !ours(f));
        let more =
            (self.drop_ins.iter()).filter(|d| !own.drop_ins.iter().any(|o| same(o, d)) || !ours(d));
        file.chain(more).cloned().collect()
    }

    pub fn is_off(&self) -> bool {
        !self.active && !self.enabled
    }
}

/// What a run has done to the units, so that it can be undone.
pub struct Moves<'a> {
    manager: &'a Manager,
    /// Each unit as it was before the first thing that was done to it, and whether it was started again since.
    was: Vec<(String, Unit, bool)>,
}

impl<'a> Moves<'a> {
    pub fn new(manager: &'a Manager) -> Self {
        Self {
            manager,
            was: Vec::new(),
        }
    }

    /// Whether anything was done.
    pub fn any(&self) -> bool {
        !self.was.is_empty()
    }

    /// `systemctl --user ARGS UNIT`.
    pub fn call(&mut self, args: &[&str], unit: &str) -> Result<()> {
        let again = args[0] == "restart";
        match self.was.iter_mut().find(|(u, ..)| u == unit) {
            Some(w) => w.2 |= again,
            None => {
                let was = self.manager.unit(unit)?;
                self.was.push((unit.to_string(), was, again));
            }
        }
        self.manager.call(&[args, &[unit]].concat()).map(|_| ())
    }

    /// Before the files are put back: what this run started or enabled is off again. What did not work is said.
    pub fn stop_new(&self) -> Vec<String> {
        let mut said = Vec::new();
        for (unit, was, _) in self.was.iter().rev() {
            let now = self.manager.unit(unit).unwrap_or_default();
            let undo = [
                ("stop", now.active && !was.active),
                ("disable", now.enabled && !was.enabled),
            ];
            for (verb, _) in undo.iter().filter(|(_, on)| *on) {
                said.extend(
                    self.manager
                        .call(&[verb, unit])
                        .err()
                        .map(|e| format!("{e:#}")),
                );
            }
        }
        said
    }

    /// Once they are: what ran before runs again, as it did.
    pub fn start_old(&self) -> Vec<String> {
        let mut said = Vec::new();
        for (unit, was, again) in &self.was {
            let now = self.manager.unit(unit).unwrap_or_default();
            let undo = [
                ("enable", was.enabled && !now.enabled),
                ("restart", was.active && now.active && *again),
                ("start", was.active && !now.active),
            ];
            for (verb, _) in undo.iter().filter(|(_, on)| *on) {
                said.extend(
                    self.manager
                        .call(&[verb, unit])
                        .err()
                        .map(|e| format!("{e:#}")),
                );
            }
        }
        said
    }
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
            drop_ins: paths(&get("DropInPaths")),
        })
    }

    /// The instances of `template` (`name@`) and of `type` (`service`, `timer`) the manager knows or has enabled.
    pub fn instances(&self, template: &str, kind: &str) -> Result<Vec<String>> {
        let glob = format!("{template}*.{kind}");
        let ask = |list| self.call(&[list, "--all", "--plain", "--no-legend", "--no-pager", &glob]);
        let mut out = Vec::new();
        // The second fails where it finds none (systemd 255), which the first, asked before it, does not.
        for said in [
            ask("list-units")?,
            ask("list-unit-files").unwrap_or_default(),
        ] {
            let names = said.lines().filter_map(|l| l.split_whitespace().next());
            out.extend(
                names
                    .filter(|n| !n.starts_with(&format!("{template}.")))
                    .map(String::from),
            );
        }
        out.sort();
        out.dedup();
        Ok(out)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_paths_is_read_as_the_manager_prints_it() {
        let got = paths(r#"/a/b.conf "/home/some one/c.conf" /d\ e.conf"#);
        assert_eq!(
            got,
            ["/a/b.conf", "/home/some one/c.conf", "/d e.conf"].map(PathBuf::from)
        );
        assert!(paths("").is_empty());
    }
}

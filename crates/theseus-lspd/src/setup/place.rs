//! The setup's fixed places, and what Theseus's own settings say of language servers (issue 161).

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use super::hub_file::BROKER;

/// The hub's service.
pub const HUB_UNIT: &str = "theseus-lsp-hub.service";
/// Theseus's own service, as `theseus init` and `scripts/setup.sh` name it.
pub const THESEUS_UNIT: &str = "theseusd.service";

/// Where everything the setup writes goes. There are no others.
#[derive(Debug, Clone)]
pub struct Places {
    pub home: PathBuf,
    /// This user's runtime folder.
    pub runtime: PathBuf,
    /// The services' settings, `~/.config/theseus-lsp`.
    pub config: PathBuf,
    /// The user manager's units.
    pub units: PathBuf,
    /// The broker's copy.
    pub broker: PathBuf,
    /// The setup's folder in Theseus's state folder.
    pub own: PathBuf,
}

impl Places {
    pub fn here(home: &Path, settings: &Settings) -> Self {
        let var = |n: &str| {
            std::env::var_os(n)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        // SAFETY: getuid(2) takes nothing and cannot fail.
        let uid = unsafe { libc::getuid() };
        let xdg = var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        Self {
            runtime: var("XDG_RUNTIME_DIR").unwrap_or_else(|| format!("/run/user/{uid}").into()),
            config: home.join(".config/theseus-lsp"),
            units: xdg.join("systemd/user"),
            broker: home.join(BROKER),
            own: settings.state.join("lsp"),
            home: home.to_path_buf(),
        }
    }

    pub fn hub_file(&self) -> PathBuf {
        self.config.join("hub.toml")
    }

    pub fn hub_unit(&self) -> PathBuf {
        self.units.join(HUB_UNIT)
    }

    pub fn hub_socket(&self) -> PathBuf {
        self.runtime.join("theseus-lsp/hub.sock")
    }

    pub fn lsp_file(&self) -> PathBuf {
        self.own.join("lsp.toml")
    }

    /// Held by the one run that changes anything here, whichever state folder it is for.
    pub fn lock(&self) -> PathBuf {
        self.runtime.join("theseus-lsp-setup.lock")
    }

    pub fn sums(&self) -> PathBuf {
        self.own.join("setup.sums")
    }
}

/// Theseus's settings, as far as the setup goes by them: it never writes them.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// The file, when one was found.
    pub file: Option<PathBuf>,
    /// Its `[lsp]`, when it has one.
    pub lsp: Option<toml::Table>,
    pub state: PathBuf,
    pub projects: Option<PathBuf>,
}

/// The machine's settings file; in a debug build a test's own (as theseus-core's lookup has it).
fn system_file() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("THESEUS_TEST_SYSTEM_CONFIG") {
        return p.into();
    }
    "/etc/theseus/theseus.toml".into()
}

impl Settings {
    /// The file `theseusd` would read (`THESEUS_CONFIG`, then the two places it looks in), and the state folder it would use.
    /// Settings that are kept in a vault, or cannot be read, say nothing here.
    pub fn find(home: &Path) -> Result<Self> {
        let named = std::env::var("THESEUS_CONFIG")
            .ok()
            .filter(|c| !c.is_empty());
        let file = match named {
            Some(n) if n.starts_with("op://") => None,
            Some(n) => Some(under(home, &n)),
            None => [home.join(".theseus/theseus.toml"), system_file()]
                .into_iter()
                .find(|p| p.exists()),
        };
        let text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        let t: toml::Table = match text.as_deref().map(str::parse) {
            None => toml::Table::new(),
            Some(Ok(t)) => t,
            Some(Err(e)) => bail!(
                "Theseus's settings, {}, are not valid TOML: {:#}",
                file.unwrap_or_default().display(),
                crate::config::not_toml(text.as_deref().unwrap_or(""), &e)
            ),
        };
        let string = |table: &str, key: &str| {
            let s = t.get(table)?.get(key)?.as_str()?;
            Some(under(home, s))
        };
        let state = std::env::var("THESEUS_STATE_DIR")
            .ok()
            .filter(|d| !d.is_empty())
            .map(|d| under(home, &d))
            .or_else(|| string("server", "state_dir"))
            .unwrap_or_else(|| home.join(".theseus"));
        if !state.is_absolute() {
            bail!(
                "Theseus's state folder, {}, is not an absolute path",
                state.display()
            );
        }
        Ok(Self {
            lsp: t.get("lsp").and_then(|l| l.as_table()).cloned(),
            projects: string("tools", "projects_dir"),
            file,
            state,
        })
    }

    /// What of Theseus's own is not where a hub hides it by itself: its state folder and its settings file.
    pub fn elsewhere(&self, home: &Path) -> Vec<PathBuf> {
        let own = [home.join(".theseus"), "/etc/theseus".into()];
        let leads = self.file.as_ref().and_then(|f| f.canonicalize().ok());
        // The file by where it leads as well.
        let file = self.file.iter().chain(&leads);
        let all = std::iter::once(&self.state).chain(file);
        let mut out: Vec<PathBuf> = Vec::new();
        for p in all.filter(|p| p.is_absolute() && !own.iter().any(|o| p.starts_with(o))) {
            if !out.iter().any(|o| p.starts_with(o)) {
                out.push(p.clone());
            }
        }
        out
    }

    /// Whether `[lsp]` in the settings already has Theseus ask the hub at `socket`.
    pub fn asks(&self, home: &Path, socket: &Path) -> bool {
        let Some(l) = &self.lsp else { return false };
        let on = l.get("enabled").and_then(|e| e.as_bool()) == Some(true);
        let hub = l.get("hub").and_then(|h| h.as_str());
        on && hub.is_some_and(|h| under(home, h) == socket)
    }
}

/// `s` with a leading `~` as `home`, and `$HOME` and `$XDG_RUNTIME_DIR` as they are.
pub fn under(home: &Path, s: &str) -> PathBuf {
    let s = match std::env::var("XDG_RUNTIME_DIR") {
        Ok(r) if !r.is_empty() => s.replace("$XDG_RUNTIME_DIR", &r),
        _ => s.to_string(),
    };
    let s = match s.strip_prefix("$HOME") {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => s,
    };
    match s.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => s.into(),
    }
}

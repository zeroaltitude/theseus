//! The hub (issue 144): a server for a workspace that no configured service covers, from `theseus-lspd --hub`, a service
//! of the machine's that starts a broker at the first question and stops it when it idles. Theseus still starts nothing:
//! it asks the hub at `[lsp] hub` for (language, workspace root) and connects to the socket the hub answers with.
//!
//! - **Asked only when no configured server covers the file** ([`Board::by_hub`]): not a served root, a mirror, or a
//!   checkout git says is a served repository's.
//! - **The workspace root** is found as a build tool would: for Rust the outermost `Cargo.toml` with a `[workspace]`,
//!   else the nearest `Cargo.toml` (none: no server); for Python the nearest `pyproject.toml`, `setup.py` or `setup.cfg`;
//!   for TypeScript the nearest `tsconfig.json` or `package.json`; for those two, the file's own folder when there is
//!   none. Never above the home folder.
//! - **A refusal is kept**, as an absence is (`conn`): "not a folder this hub serves" is said once, and every later call
//!   about that root gets the same line until Theseus restarts. A broker the hub stopped for idling is asked for again
//!   at the next call, which the hub starts again.
//! - **A broker that did not start is that workspace's failure, not the hub's** (issue 145): the hub says so at once,
//!   with how it ended ([`HubNo::Failed`]); the call gets those words, health shows the workspace `failed` and the hub
//!   reachable, and the workspace is asked for again [`FAILED_AGAIN`] later. Only a hub that cannot be reached is absent.
//!   One that is slow to answer (another broker's start) is asked again at the next call.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{lock, Board, Entry, Serves};

/// How long a workspace whose broker did not start is not asked for again.
pub(super) const FAILED_AGAIN: Duration = Duration::from_secs(120);

/// Why the hub gave no broker's socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HubNo {
    /// The hub cannot be reached: kept until a restart, and the hub itself shown absent.
    Absent(String),
    /// It did not answer within its bound: asked again at the next call.
    Slow(String),
    /// It refused the workspace: kept until a restart.
    Refused(String),
    /// The broker it started did not come up: its words, which say how it ended.
    Failed(String),
}

/// The languages the hub may be asked for, by the extensions that name them.
const LANGUAGES: [(&str, &[&str]); 3] = [
    ("rust", &["rs"]),
    ("python", &["py", "pyi"]),
    (
        "typescript",
        &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"],
    ),
];

/// The most folders above a file that are looked at for a workspace's marker.
const MOST_UP: usize = 40;

/// The language of `path`, by its extension, with the extensions of that language.
fn language(path: &Path) -> Option<(&'static str, &'static [&'static str])> {
    let ext = path.extension()?.to_str()?;
    LANGUAGES.into_iter().find(|(_, exts)| exts.contains(&ext))
}

/// Whether a `Cargo.toml`'s text opens a `[workspace]` table.
fn is_workspace(manifest: &Path) -> bool {
    std::fs::read_to_string(manifest).is_ok_and(|t| t.lines().any(|l| l.trim() == "[workspace]"))
}

/// The workspace root of the file `at` (resolved) in `language`, as the module says; none above `home`.
pub(super) fn workspace_of(at: &Path, language: &str, home: Option<&Path>) -> Option<PathBuf> {
    let dir = at.parent()?;
    // Bounded by the home folder only for a file under it.
    let home = home.filter(|h| at.starts_with(h));
    let ups: Vec<&Path> = dir
        .ancestors()
        .take(MOST_UP)
        .take_while(|d| home.is_none_or(|h| d.starts_with(h) && *d != h))
        .collect();
    let has = |d: &Path, names: &[&str]| names.iter().any(|n| d.join(n).is_file());
    match language {
        "rust" => {
            let outer = ups
                .iter()
                .rev()
                .find(|d| d.join("Cargo.toml").is_file() && is_workspace(&d.join("Cargo.toml")));
            outer
                .or_else(|| ups.iter().find(|d| d.join("Cargo.toml").is_file()))
                .map(|d| d.to_path_buf())
        }
        "python" => ups
            .iter()
            .find(|d| has(d, &["pyproject.toml", "setup.py", "setup.cfg"]))
            .map(|d| d.to_path_buf())
            .or_else(|| Some(dir.to_path_buf())),
        _ => ups
            .iter()
            .find(|d| has(d, &["tsconfig.json", "package.json"]))
            .map(|d| d.to_path_buf())
            .or_else(|| Some(dir.to_path_buf())),
    }
}

impl Board {
    /// What the hub would serve `at` (a file no configured server covers) with: an entry of its own per language and
    /// workspace root, kept for the daemon's life, whose address the hub gives at each connection. None without a hub,
    /// for a language it is not asked about, or a Rust file in no Cargo project.
    pub(super) fn by_hub(&self, at: &Path) -> Option<Serves> {
        let hub = self.hub.as_ref().filter(|_| self.hub_off.get().is_none())?;
        let (lang, exts) = language(at)?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let root = workspace_of(at, lang, home.as_deref())?;
        let name = format!("hub:{lang}:{}", root.display());
        let mut all = lock(&self.hubbed);
        let server = all
            .entry(name.clone())
            .or_insert_with(|| {
                Arc::new(super::conn::Server::new(Entry {
                    name: name.clone(),
                    extensions: exts.iter().map(|e| e.to_string()).collect(),
                    root: root.clone(),
                    address: hub.clone(),
                    mirrors: Vec::new(),
                    settings_hash: None,
                    hub: Some(lang.to_string()),
                }))
            })
            .clone();
        Some(Serves {
            entry: server.entry.clone(),
            root,
            mirror: None,
            wt: None,
        })
    }

    /// The hub `entry` is asked of, for a hub's entry.
    pub(super) fn hub_of(entry: &Entry) -> Option<PathBuf> {
        entry.hub.as_ref().map(|_| entry.address.clone())
    }

    /// What the hub last answered: reached (when), or not there (when, and why). A broker's failure or a refusal is an
    /// answer, so the hub was reached; a slow answer says nothing new of it.
    pub(super) fn hub_said(&self, got: &Result<PathBuf, HubNo>) {
        let now = theseus_protocol::now_unix_ms();
        let seen = match got {
            Err(HubNo::Absent(why)) => (now, Some(why.clone())),
            Err(HubNo::Slow(_)) => return,
            _ => (now, None),
        };
        *lock(&self.hub_seen) = Some(seen);
    }

    /// Health's line for the hub itself.
    pub(super) fn hub_health(&self, hub: &Path) -> theseus_protocol::lsp::LspServerStatus {
        let base = theseus_protocol::lsp::LspServerStatus {
            server: "hub".into(),
            root: "any workspace no service covers".into(),
            address: hub.display().to_string(),
            ..Default::default()
        };
        match lock(&self.hub_seen).clone() {
            None => theseus_protocol::lsp::LspServerStatus {
                state: "not asked".into(),
                ..base
            },
            Some((at, None)) => theseus_protocol::lsp::LspServerStatus {
                state: "reachable".into(),
                since_ms: at,
                requests: self.hubbed().len() as u64,
                ..base
            },
            Some((at, Some(why))) => theseus_protocol::lsp::LspServerStatus {
                state: "absent".into(),
                since_ms: at,
                why: Some(why),
                ..base
            },
        }
    }

    /// The servers the hub was asked for, by name.
    pub(super) fn hubbed(&self) -> Vec<Arc<super::conn::Server>> {
        lock(&self.hubbed).values().cloned().collect()
    }
}

/// The broker's socket for `entry` (a hub's), as the hub at `hub` answers: started if it was not running. `Err` is
/// why not, in the words a call gets.
pub(super) async fn ask(hub: &Path, entry: &Entry) -> Result<PathBuf, HubNo> {
    let language = entry.hub.clone().unwrap_or_default();
    let params = serde_json::json!(theseus_lsp::broker::HubAsk {
        language,
        root: entry.root.clone(),
    });
    let got = theseus_lsp::broker::hub_request(
        hub,
        theseus_lsp::broker::HUB_SERVE,
        params,
        theseus_lsp::broker::HUB_WITHIN,
    )
    .await
    .map_err(|e| match e.starts_with("no answer within") {
        true => HubNo::Slow(format!("the hub at {} {e}", hub.display())),
        false => HubNo::Absent(format!("the hub at {} is not there ({e})", hub.display())),
    })?;
    match got {
        Ok(v) => serde_json::from_value::<theseus_lsp::broker::Served>(v)
            .map(|s| s.socket)
            .map_err(|e| HubNo::Absent(format!("the hub answered what is no socket: {e}"))),
        Err((theseus_lsp::broker::HUB_FAILED, why)) => Err(HubNo::Failed(why)),
        Err((_, why)) => Err(HubNo::Refused(why)),
    }
}

/// The hub's reason for `root`, without the root it starts with (health names the root already): "not a folder this
/// hub serves (…)" for "/p/x is not a folder this hub serves (…)".
pub(super) fn short(root: &Path, why: &str) -> String {
    let canon = theseus_tools::paths::canonical_best_effort(root);
    for r in [root, canon.as_path()] {
        if let Some(rest) = why.strip_prefix(&format!("{} ", r.display())) {
            return rest.strip_prefix("is ").unwrap_or(rest).to_string();
        }
    }
    why.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_is_found_as_its_build_tool_finds_it() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().canonicalize().unwrap();
        let w = h.join("projects");
        for p in [
            "game/crates/one/src",
            "solo/src",
            "py/pkg/sub",
            "web/src/deep",
            "bare",
        ] {
            std::fs::create_dir_all(w.join(p)).unwrap();
        }
        std::fs::write(
            w.join("game/Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n",
        )
        .unwrap();
        std::fs::write(
            w.join("game/crates/one/Cargo.toml"),
            "[package]\nname = \"one\"\n",
        )
        .unwrap();
        std::fs::write(w.join("solo/Cargo.toml"), "[package]\nname = \"solo\"\n").unwrap();
        std::fs::write(w.join("py/pyproject.toml"), "").unwrap();
        std::fs::write(w.join("web/package.json"), "{}").unwrap();
        let of = |f: &str, l: &str| workspace_of(&w.join(f), l, Some(&h));
        assert_eq!(
            of("game/crates/one/src/lib.rs", "rust"),
            Some(w.join("game"))
        );
        assert_eq!(of("solo/src/main.rs", "rust"), Some(w.join("solo")));
        assert_eq!(of("bare/x.rs", "rust"), None, "no Cargo project, no server");
        assert_eq!(of("py/pkg/sub/m.py", "python"), Some(w.join("py")));
        assert_eq!(of("bare/m.py", "python"), Some(w.join("bare")));
        assert_eq!(of("web/src/deep/a.ts", "typescript"), Some(w.join("web")));
        // Never above the home folder: a marker there is not this workspace's.
        std::fs::write(h.join("Cargo.toml"), "[workspace]\n").unwrap();
        assert_eq!(of("solo/src/main.rs", "rust"), Some(w.join("solo")));
        assert_eq!(
            language(Path::new("a.mjs")).map(|l| l.0),
            Some("typescript")
        );
        assert_eq!(language(Path::new("a.go")), None);
    }

    /// Health names the root once: the hub's reason is shown without it (issue 145).
    #[test]
    fn a_refusals_reason_is_shown_without_its_root() {
        let root = Path::new("/nowhere/x/itoa-1.0");
        assert_eq!(
            short(
                root,
                "/nowhere/x/itoa-1.0 is not a folder this hub serves (it serves what is under /p)"
            ),
            "not a folder this hub serves (it serves what is under /p)"
        );
        assert_eq!(
            short(root, "/nowhere/x/itoa-1.0 has /nowhere/x/itoa-1.0/rust-analyzer.toml, which can name programs"),
            "has /nowhere/x/itoa-1.0/rust-analyzer.toml, which can name programs"
        );
        assert_eq!(
            short(root, "the hub has no server for go"),
            "the hub has no server for go"
        );
    }
}

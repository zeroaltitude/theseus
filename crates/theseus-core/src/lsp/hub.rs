//! The hub (issue 144): a server for a workspace that no configured service covers, from `theseus-lspd --hub`, a service
//! of the machine's that starts a broker at the first question and stops it when it idles. Theseus still starts nothing:
//! it asks the hub at `[lsp] hub` for (language, workspace root) and connects to the socket the hub answers with.
//!
//! - **Asked only when no configured server covers the file** ([`Board::by_hub`]): not a served root, a mirror, or a
//!   checkout git says is a served repository's.
//! - **The workspace root** is found as a build tool would: for Rust the outermost `Cargo.toml` with a `[workspace]`,
//!   else the nearest `Cargo.toml` (none: no server); for Python the outermost `pyproject.toml` of a uv workspace, else the
//!   nearest `pyproject.toml`, `ty.toml`, `setup.py` or `setup.cfg`; for TypeScript the outermost folder of an npm, yarn or
//!   pnpm workspace, else the nearest `tsconfig.json` or `package.json` (one server reads each package by its own
//!   `tsconfig.json`, and a function's uses are in all of them, issue 154); for those two, with none of these, the file's
//!   git checkout, else its own folder; for a language a person added (issue 161), by the root files its entry names. Never
//!   above the home folder.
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

use theseus_lsp::known::Language;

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

/// The most folders above a file that are looked at for a workspace's marker.
const MOST_UP: usize = 40;

/// Whether the file `manifest` has the line `table`: it opens that TOML table.
fn opens(manifest: &Path, table: &str) -> bool {
    std::fs::read_to_string(manifest).is_ok_and(|t| t.lines().any(|l| l.trim() == table))
}

/// Whether the folder `d` is the root of a workspace of JavaScript packages.
fn of_packages(d: &Path) -> bool {
    d.join("pnpm-workspace.yaml").is_file()
        || std::fs::read_to_string(d.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .is_some_and(|v| v.get("workspaces").is_some())
}

/// The workspace root of the file `at` (resolved) in `language`, as the module says; none above `home`.
pub(super) fn workspace_of(at: &Path, language: &Language, home: Option<&Path>) -> Option<PathBuf> {
    let dir = at.parent()?;
    // Bounded by the home folder only for a file under it.
    let home = home.filter(|h| at.starts_with(h));
    let ups: Vec<&Path> = dir
        .ancestors()
        .take(MOST_UP)
        .take_while(|d| home.is_none_or(|h| d.starts_with(h) && *d != h))
        .collect();
    let has = |d: &Path, names: &[&str]| names.iter().any(|n| d.join(n).is_file());
    // The outermost folder that `is` one, else the nearest with a file of `names`.
    let found = |is: &dyn Fn(&Path) -> bool, names: &[&str]| {
        let outer = ups.iter().rev().find(|d| is(d));
        outer
            .or_else(|| ups.iter().find(|d| has(d, names)))
            .map(|d| d.to_path_buf())
    };
    // A project with no file that says it is one: its checkout, so that its folders import each other.
    let bare = || {
        let top = theseus_tools::worktree::checkout_of(dir);
        top.filter(|t| ups.contains(&t.as_path()))
            .or_else(|| Some(dir.to_path_buf()))
    };
    match language.name.as_str() {
        "rust" => found(
            &|d| opens(&d.join("Cargo.toml"), "[workspace]"),
            &["Cargo.toml"],
        ),
        "python" => found(
            &|d| opens(&d.join("pyproject.toml"), "[tool.uv.workspace]"),
            &["pyproject.toml", "ty.toml", "setup.py", "setup.cfg"],
        )
        .or_else(bare),
        "typescript" => found(&of_packages, &["tsconfig.json", "package.json"]).or_else(bare),
        // One a person added: the nearest folder with its first root file, else with its second, ...
        _ => (language.root_files.iter())
            .find_map(|f| ups.iter().find(|d| d.join(f).is_file()))
            .map(|d| d.to_path_buf())
            .or_else(bare),
    }
}

impl Board {
    /// What the hub would serve `at` (a file no configured server covers) with: an entry of its own per language and
    /// workspace root, kept for the daemon's life, whose address the hub gives at each connection. None without a hub,
    /// for a language it is not asked about, or a Rust file in no Cargo project.
    pub(super) fn by_hub(&self, at: &Path) -> Option<Serves> {
        let hub = self.hub.as_ref().filter(|_| self.hub_off.get().is_none())?;
        let lang = theseus_lsp::known::language_of(at, hub)?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let root = workspace_of(at, &lang, home.as_deref())?;
        let name = format!("hub:{}:{}", lang.name, root.display());
        let mut all = lock(&self.hubbed);
        let server = all
            .entry(name.clone())
            .or_insert_with(|| {
                Arc::new(super::conn::Server::new(Entry {
                    name: name.clone(),
                    extensions: lang.extensions,
                    root: root.clone(),
                    address: hub.clone(),
                    mirrors: Vec::new(),
                    settings_hash: None,
                    hub: Some(lang.name),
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
        let of = |f: &str, l: &str| {
            let l = theseus_lsp::known::known(l).unwrap().language();
            workspace_of(&w.join(f), &l, Some(&h))
        };
        assert_eq!(
            of("game/crates/one/src/lib.rs", "rust"),
            Some(w.join("game"))
        );
        assert_eq!(of("solo/src/main.rs", "rust"), Some(w.join("solo")));
        assert_eq!(of("bare/x.rs", "rust"), None, "no Cargo project, no server");
        assert_eq!(of("py/pkg/sub/m.py", "python"), Some(w.join("py")));
        assert_eq!(of("bare/m.py", "python"), Some(w.join("bare")));
        assert_eq!(of("web/src/deep/a.ts", "typescript"), Some(w.join("web")));
        // One server for a workspace's packages, and for a checkout with no project file at all (issue 154).
        for p in [
            "uv/libs/one/src",
            "npm/packages/a/src",
            "pn/apps/x",
            "loose/tools/deep",
        ] {
            std::fs::create_dir_all(w.join(p)).unwrap();
        }
        for (f, t) in [
            (
                "uv/pyproject.toml",
                "[tool.uv.workspace]\nmembers = [\"libs/*\"]\n",
            ),
            ("uv/libs/one/pyproject.toml", ""),
            ("npm/package.json", "{\"workspaces\": [\"packages/*\"]}"),
            ("npm/packages/a/tsconfig.json", "{}"),
            ("pn/pnpm-workspace.yaml", ""),
            ("pn/apps/x/package.json", "{}"),
        ] {
            std::fs::write(w.join(f), t).unwrap();
        }
        std::fs::create_dir(w.join("loose/.git")).unwrap();
        for (f, l, root) in [
            ("uv/libs/one/src/m.py", "python", "uv"),
            ("npm/packages/a/src/a.ts", "typescript", "npm"),
            ("pn/apps/x/a.tsx", "typescript", "pn"),
            ("loose/tools/deep/m.py", "python", "loose"),
            ("loose/tools/deep/m.ts", "typescript", "loose"),
        ] {
            assert_eq!(of(f, l), Some(w.join(root)), "{f}");
        }
        // Never above the home folder: a marker there is not this workspace's.
        std::fs::write(h.join("Cargo.toml"), "[workspace]\n").unwrap();
        assert_eq!(of("solo/src/main.rs", "rust"), Some(w.join("solo")));
        let of = |f: &str, hub: &Path| theseus_lsp::known::language_of(Path::new(f), hub);
        assert_eq!(
            of("a.mjs", &h).map(|l| l.name).as_deref(),
            Some("typescript")
        );
        assert_eq!(of("a.go", &h), None);
    }

    /// A language a person added to the hub's file (issue 161): its project is the nearest folder with the first of its root
    /// files that is found at all, then the checkout, then the file's own folder.
    #[test]
    fn a_language_of_the_persons_own_has_its_project_found_by_its_root_files() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path().canonicalize().unwrap();
        let w = h.join("projects");
        for p in ["mono/svc/api", "one/pkg", "loose/deep", "bare"] {
            std::fs::create_dir_all(w.join(p)).unwrap();
        }
        for f in ["mono/go.work", "mono/svc/go.mod", "one/go.mod"] {
            std::fs::write(w.join(f), "").unwrap();
        }
        std::fs::create_dir(w.join("loose/.git")).unwrap();
        let go = Language {
            name: "go".into(),
            extensions: vec!["go".into()],
            root_files: vec!["go.work".into(), "go.mod".into()],
        };
        for (f, root) in [
            ("mono/svc/api/a.go", "mono"),
            ("one/pkg/a.go", "one"),
            ("loose/deep/a.go", "loose"),
            ("bare/a.go", "bare"),
        ] {
            assert_eq!(
                workspace_of(&w.join(f), &go, Some(&h)),
                Some(w.join(root)),
                "{f}"
            );
        }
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

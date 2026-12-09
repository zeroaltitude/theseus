//! What a self build runs under (issue 96; the owner, 2026-12-09: "no more sandbox for self
//! improvement builds"). The branch's gate, its tests, the planted revert's runs, the merge's gate
//! with its benches, auto-revert's gate and the install's build run **on the machine, as the
//! daemon's user**, as any build of the repository does (`theseus_kernel::machine_run`): the
//! machine's own processes, devices, `/tmp`, network and files, no L1 view, no seccomp, no pid
//! namespace, no limits beyond the loop's own (its budget, its capacity guard, the kill switch, the
//! gate's silence limit). Until 2026-12-09 they ran in L1 (`self_build_view`, removed here), whose
//! user namespace showed root's files as the overflow uid and whose pid namespace hid the machine's
//! processes, so a dozen of main's tests failed there and nowhere else, and the loop spent its tries
//! on a picture of its own code that was not the machine's.
//!
//! **What stays hidden, and why it must** ([`Sandbox::self_build_mask`]): the same light mask every
//! shell command of the daemon's runs under (`theseus_kernel::mask`), so branch code reaches no more
//! of the machine than a `proc.run` of Theseus's own does. It covers Theseus's floor (the store,
//! spool and index, the bindings, the config and its token, the sealed sets), the daemon's socket,
//! the owner's multiplexers, the vault's daemon, the doors out (WSL's interop, docker) and the other
//! agents' credentials. Beyond what a `proc.run` command gets, a self build:
//!
//! - **gets no signing door**: a build signs nothing; the loop's commits are the daemon's own;
//! - **sees cargo's publish token and `~/.aws` covered** ([`CREDENTIALS`](super::CREDENTIALS)), as
//!   L1 hid them: nothing a build does needs them;
//! - **sees the loop's git directory and main's gate read-only** (`MaskSpec::read_only`): the daemon
//!   reads both after the build, outside every mask (`rsi::tree_git`, the door), so a build that
//!   could write the clone's config, hooks or refs, or the frozen copy of main's gate, would choose
//!   what the daemon's git runs and what the next gate judges with. L1 held this by overlaying the
//!   repo; this holds it on the machine;
//! - **sees the loop's own directory (`<state>/self`) as only its tree, its build tree and its
//!   packages** (nested veils): not another item's tree, the gates' logs, the reports, the review
//!   scratch or the install scripts, each of which the daemon reads after the build as evidence.
//!
//! This is the one thing on the machine that stays between branch code and the owner's authority:
//! the daemon's socket answers for the owner (`peer_proc`, "a light guard ... the boundary is the
//! DM's card and L1"), and the config file sets the budget and `[self] install`. Covering a path
//! needs a mount namespace, which an unprivileged daemon makes only inside a user namespace of its
//! own, where root's files show as the overflow uid. So a self build sees root's files as no one's,
//! as every shell command of the daemon's does; the tests that need root's own uid fail there as
//! they fail under any user namespace. That trade is the owner's to make (`docs/design/self-open-world.md`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use theseus_kernel::mask::{MaskSpec, Overlay, Veil};

use super::Sandbox;

/// The node release the cockpit phase of a self build's gate runs on, one exact
/// version as `rust-toolchain.toml` pins Rust's (theseus-selom). It is found at
/// `~/.nvm/versions/node/v<NODE_PIN>` (`nvm install <NODE_PIN>`), first on the build's `PATH`,
/// so the daemon's own `PATH` and the operator's other node versions never decide what a self
/// build's cockpit tests run on.
pub const NODE_PIN: &str = "24.18.0";

/// Where the pinned node lives under `home`.
pub fn node_home(home: &Path) -> PathBuf {
    home.join(".nvm/versions/node").join(format!("v{NODE_PIN}"))
}

/// Where a self build runs, and what it is shown of the loop's own directory.
#[derive(Debug, Clone)]
pub struct SelfBuild<'a> {
    /// The branch's worktree.
    pub tree: &'a Path,
    /// Its build tree (`CARGO_TARGET_DIR`).
    pub target: &'a Path,
    /// The loop's own clone the worktree was cut from: its git directory is shown read-only.
    pub repo: &'a Path,
    /// The daemon's state directory, whose `self` is the loop's own directory.
    pub state: &'a Path,
    /// More files shown read-only: main's copy of the gate.
    pub read_only: &'a [PathBuf],
    /// The package cache the pipeline fetched for this tree's lock files
    /// (`rsi::deps::Packages`), when they differ from main's.
    pub packages: Option<&'a Path>,
    /// An empty directory of this run's alone, in its build tree: the upper layers of its overlays.
    pub scratch: &'a Path,
}

impl Sandbox {
    /// The mask a self build of `b` runs under, its environment `env`: what any shell child of
    /// this daemon is masked from, and what this module's doc names beside it. Its writes to the
    /// caches it shares with later runs (cargo's home, npm's cache, the bench history, the packages
    /// the pipeline fetched) land in its own scratch and vanish with it, as L1's overlays did.
    pub fn self_build_mask(&self, b: &SelfBuild<'_>, env: &[(String, String)]) -> MaskSpec {
        let canon = theseus_tools::paths::canonical_best_effort;
        let mut shown: Vec<PathBuf> = vec![canon(b.tree), canon(b.target)];
        shown.extend(b.packages.map(canon));
        shown.extend(b.read_only.iter().map(|p| canon(p)));
        let mut spec = self.loop_mask(b.state, b.repo, shown, b.read_only, env);
        let caches = shared_caches().into_iter().chain(b.packages.map(canon));
        for (i, dir) in caches.enumerate() {
            spec.overlay.push(Overlay {
                dir,
                scratch: b.scratch.join(i.to_string()),
            });
        }
        spec
    }

    /// The mask a self session's own command runs under on the machine (issue 96: the builder's
    /// and the fixer's `cargo`, a review's commands): the same as a self build's, showing of the
    /// loop's own directory only `own` (the session's tree, its build tree, its build folder, its
    /// review scratch). Its cargo and npm use caches in its build folder, so the shared ones are
    /// read-only to it.
    pub fn self_command_mask(
        &self,
        state: &Path,
        repo: &Path,
        own: &[PathBuf],
        env: &[(String, String)],
    ) -> MaskSpec {
        let canon = theseus_tools::paths::canonical_best_effort;
        let shown = own.iter().map(|p| canon(p)).collect();
        let mut spec = self.loop_mask(state, repo, shown, &[], env);
        spec.read_only.extend(shared_caches());
        spec
    }

    fn loop_mask(
        &self,
        state: &Path,
        repo: &Path,
        mut shown: Vec<PathBuf>,
        read_only: &[PathBuf],
        env: &[(String, String)],
    ) -> MaskSpec {
        let canon = theseus_tools::paths::canonical_best_effort;
        let mut spec = self.mask_for(env);
        spec.doors.clear();
        for c in super::CREDENTIALS {
            let p = canon(&crate::config::expand(c));
            if !spec.hide.contains(&p) {
                spec.hide.push(p);
            }
        }
        let loop_dir = canon(&state.join("self"));
        let repo = canon(repo);
        if repo.starts_with(&loop_dir) {
            shown.push(repo.clone());
        }
        // A cover over a directory that holds what the run must see would cover it too, and the
        // build would find no tree: what such a directory holds that must stay hidden is named on
        // its own (the floor names the store, the spool and the sealed sets, never the state dir).
        spec.hide
            .retain(|h| !shown.iter().any(|s| s != h && s.starts_with(h)));
        spec.veil.extend(veils_down(&loop_dir, &shown));
        spec.read_only
            .extend(crate::rsi::tree_git::common_dir(&repo));
        spec.read_only.extend(read_only.iter().map(|p| canon(p)));
        spec.read_only.extend(trusted_inputs());
        spec
    }
}

/// The caches a run shares with every later one: cargo's home (its registry's sources, its tools,
/// its config), npm's cache, and the bench history. A self build writes them in an overlay of its
/// own; a self session's command, whose cargo and npm use its build folder, reads them.
pub fn shared_caches() -> Vec<PathBuf> {
    let canon = theseus_tools::paths::canonical_best_effort;
    ["~/.cargo", "~/.npm", "~/.cache/theseus"]
        .into_iter()
        .map(|p| canon(&crate::config::expand(p)))
        .collect()
}

/// What the daemon or a later run trusts and a run of branch code must not write (review r1's B1,
/// B2): the toolchains (`~/.rustup`, the pinned node), git's own configuration as the daemon's git
/// reads it (`git_config`), and the directory the daemon's own program is in, which the next start
/// runs.
pub fn trusted_inputs() -> Vec<PathBuf> {
    let canon = theseus_tools::paths::canonical_best_effort;
    let home = crate::config::expand("~");
    let mut out = vec![canon(&home.join(".rustup")), canon(&node_home(&home))];
    out.extend(git_config(&home));
    out.extend(
        std::env::current_exe()
            .ok()
            .map(|e| canon(&e))
            .and_then(|e| e.parent().map(Path::to_path_buf)),
    );
    out
}

/// Git's user-level configuration as the daemon's own git reads it (`rsi::tree_git`, which leaves
/// it as the owner set it for the push and the signature): `GIT_CONFIG_GLOBAL` when the daemon has
/// it, else `~/.gitconfig` and the XDG directory `git/` (its `config`, `attributes` and `ignore`),
/// and every file their `[include]` and `[includeIf]` sections name. A file of the first two that is
/// not there is made, empty (an empty file is no configuration), so a run cannot make one the
/// daemon's git would read next.
pub fn git_config(home: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = match std::env::var_os("GIT_CONFIG_GLOBAL") {
        Some(g) => vec![PathBuf::from(g)],
        None => {
            let xdg = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".config"));
            vec![home.join(".gitconfig"), xdg.join("git").join("config")]
        }
    };
    for f in &files {
        if std::fs::symlink_metadata(f).is_err() {
            let made = f
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(f, b""));
            if let Err(e) = made {
                tracing::warn!(path = %f.display(), error = %e, "git's user configuration could not be made empty");
            }
        }
    }
    let mut out = Vec::new();
    for f in std::mem::take(&mut files) {
        out.extend(includes_of(&f, home));
        // The XDG directory whole: its attributes and ignore files beside its config.
        match f
            .parent()
            .filter(|d| d.file_name() == Some(std::ffi::OsStr::new("git")))
        {
            Some(dir) => out.push(dir.to_path_buf()),
            None => out.push(f),
        }
    }
    let canon = theseus_tools::paths::canonical_best_effort;
    let mut seen = Vec::new();
    for p in out.into_iter().map(|p| canon(&p)) {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    seen
}

/// The files `file`'s `[include]` and `[includeIf "..."]` sections name by `path`, a `~/` one under
/// `home` and a relative one beside `file`, and theirs in turn, to three levels.
fn includes_of(file: &Path, home: &Path) -> Vec<PathBuf> {
    fn walk(file: &Path, home: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(text) = std::fs::read_to_string(file) else {
            return;
        };
        let mut inside = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                let head = line.to_ascii_lowercase();
                inside = head.starts_with("[include]") || head.starts_with("[includeif");
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if !inside || !key.trim().eq_ignore_ascii_case("path") {
                continue;
            }
            let value = value.trim().trim_matches('"');
            let path = match value.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None if Path::new(value).is_absolute() => PathBuf::from(value),
                None => file
                    .parent()
                    .map_or_else(|| PathBuf::from(value), |d| d.join(value)),
            };
            if !out.contains(&path) {
                out.push(path.clone());
                if depth < 3 {
                    walk(&path, home, depth + 1, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(file, home, 1, &mut out);
    out
}

/// The veils that show, of `root`, only the paths `shown` and the directories on the way to each:
/// one veil per directory, outermost first, each showing the one name on the way down. A path not
/// under `root` adds nothing.
pub fn veils_down(root: &Path, shown: &[PathBuf]) -> Vec<Veil> {
    let mut by_dir: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for s in shown {
        let Ok(rest) = s.strip_prefix(root) else {
            continue;
        };
        let mut dir = root.to_path_buf();
        for part in rest.components() {
            let name = PathBuf::from(part.as_os_str());
            let names = by_dir.entry(dir.clone()).or_default();
            if !names.contains(&name) {
                names.push(name.clone());
            }
            dir.push(name);
        }
    }
    // A shorter path sorts before every path below it, so each veil comes before the ones inside it.
    by_dir
        .into_iter()
        .map(|(dir, show)| Veil { dir, show })
        .collect()
}

/// The environment of a self build's command, the whole of it: the operator's `HOME`, a `PATH`
/// that finds the pinned node and cargo's shims first, the build tree, cargo told to build only
/// from what the lock files name and the pipeline fetched (`CARGO_NET_OFFLINE`: the supply chain's
/// rule, not a sandbox's), and the gate's line saying what this run was judged on. Nothing of the
/// daemon's own state and no credential, which `tests_jail` holds by an allowlist.
pub fn env(home: &Path, target: &Path) -> Vec<(String, String)> {
    let var = |k: &str, v: String| (k.to_string(), v);
    vec![
        var(
            "PATH",
            format!(
                "{}/bin:{}/.cargo/bin:/usr/local/bin:/usr/bin:/bin",
                node_home(home).display(),
                home.display()
            ),
        ),
        var("HOME", home.display().to_string()),
        var("LANG", "C.UTF-8".into()),
        var("CARGO_TARGET_DIR", target.display().to_string()),
        var("CARGO_NET_OFFLINE", "true".into()),
        var("RUSTC_WRAPPER", String::new()),
        var("CARGO_BUILD_RUSTC_WRAPPER", String::new()),
        var("GIT_TERMINAL_PROMPT", "0".into()),
        // The gate's honesty line (`gate.sh`'s summary): what a self run was judged on.
        var("THESEUS_VIEW_GRANTS", VIEW.into()),
    ]
}

/// What the gate prints as *the view this run had*.
pub const VIEW: &str = "the machine, as the daemon's user, under the light mask (no L1)";

/// The lines cargo and npm print when a build needed a package the lock files do not name or the
/// pipeline did not fetch.
const OFFLINE_SIGNS: [&str; 6] = [
    "offline mode (via `--offline`)",
    "attempting to make an HTTP request, but --offline was specified",
    "you're using offline mode",
    "failed to download from",
    "unable to update registry",
    "ENOTCACHED",
];

/// Why a red gate's `log` says the branch needed a crate or package the local cache lacks, or
/// `None`. A self branch that adds a dependency has its lock files' packages fetched for its gate;
/// one that does not name it in a lock file fails here, with how to.
pub fn supply_chain(log: &str) -> Option<&'static str> {
    OFFLINE_SIGNS.iter().any(|s| log.contains(s)).then_some(
        "supply chain: the branch needs a crate or package that the local cache does not hold, \
         and a self build builds only what its lock files name (cargo runs --offline). The \
         packages a changed lock file names are fetched for the gate before it runs, so make \
         the lock file name it (`cargo update -p <crate>`, `npm install`), or take it out of \
         the branch.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The loop's directory is shown as its tree, its build tree, its packages and main's gate,
    /// one veil per directory on the way, outermost first; a path outside it adds nothing.
    #[test]
    fn the_veils_show_each_path_and_the_way_down_to_it() {
        let root = Path::new("/s/self");
        let shown = [
            root.join("trees/t"),
            root.join("target/t"),
            root.join("gates/gate-1.sh"),
            PathBuf::from("/elsewhere/repo"),
        ];
        let v = veils_down(root, &shown);
        let got: Vec<(PathBuf, Vec<PathBuf>)> = v.into_iter().map(|v| (v.dir, v.show)).collect();
        assert_eq!(
            got,
            vec![
                (
                    root.to_path_buf(),
                    vec!["trees".into(), "target".into(), "gates".into()]
                ),
                (root.join("gates"), vec!["gate-1.sh".into()]),
                (root.join("target"), vec!["t".into()]),
                (root.join("trees"), vec!["t".into()]),
            ]
        );
    }
}

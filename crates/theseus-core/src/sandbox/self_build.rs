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
        make_shared_caches();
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
        make_shared_caches();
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
        // Nothing above a protected path may be moved away with it and another put in its place
        // (review r2's B1, B2): each directory between the home and one is held in place.
        let home = canon(&crate::config::expand("~"));
        let protected: Vec<PathBuf> = spec
            .read_only
            .iter()
            .cloned()
            .chain(shared_caches())
            .collect();
        for p in protected {
            for a in p.ancestors().skip(1) {
                if a == home || !a.starts_with(&home) {
                    break;
                }
                if !spec.pin.iter().any(|x| x == a) {
                    spec.pin.push(a.to_path_buf());
                }
            }
        }
        spec
    }
}

/// The paths a run of branch code is looked up by that the daemon or a later run trusts, as they
/// are named, before any link is followed: the shared caches, the toolchains, git's user
/// configuration, and the daemon's own program's directory.
fn lookup_paths() -> Vec<PathBuf> {
    let home = crate::config::expand("~");
    let mut out: Vec<PathBuf> = ["~/.cargo", "~/.npm", "~/.cache/theseus", "~/.rustup"]
        .into_iter()
        .map(crate::config::expand)
        .collect();
    out.push(node_home(&home));
    for f in git_lookup(&home) {
        out.extend(includes_of(&f, &home));
        out.push(f);
    }
    out.extend(
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf)),
    );
    out
}

/// The links among the paths a run is looked up by (`lookup_paths`) and the directories between the
/// home and each, with where each led when first asked: what [`keep_links`] holds them to.
static LINKS: std::sync::OnceLock<Vec<(PathBuf, PathBuf)>> = std::sync::OnceLock::new();

fn links_now() -> Vec<(PathBuf, PathBuf)> {
    let mut out: Vec<(PathBuf, PathBuf)> = Vec::new();
    for p in lookup_paths() {
        for (link, target) in link_chain(&p) {
            if !out.iter().any(|(l, _)| *l == link) {
                out.push((link, target));
            }
        }
    }
    out
}

/// Every link met while `p` is resolved, component by component as the kernel does, each with what
/// it reads (review r3's B2): a link's own target is resolved in turn, so a chain of links (a
/// toolchain at `~/.rustup -> toolchains/current -> rust-v1`) is held link by link, not only its
/// first. At most 40 links are followed, as the kernel's limit.
fn link_chain(p: &Path) -> Vec<(PathBuf, PathBuf)> {
    use std::collections::VecDeque;
    use std::path::Component;
    let mut found = Vec::new();
    let mut todo: VecDeque<std::ffi::OsString> = VecDeque::new();
    let push_front = |todo: &mut VecDeque<std::ffi::OsString>, path: &Path| {
        for c in path.components().rev() {
            todo.push_front(c.as_os_str().to_os_string());
        }
    };
    push_front(&mut todo, p);
    let mut at = PathBuf::from("/");
    let mut followed = 0;
    while let Some(c) = todo.pop_front() {
        match Path::new(&c).components().next() {
            Some(Component::RootDir) => at = PathBuf::from("/"),
            Some(Component::ParentDir) => {
                at.pop();
            }
            Some(Component::Normal(n)) => {
                let next = at.join(n);
                match std::fs::read_link(&next) {
                    Ok(target) if followed < 40 => {
                        followed += 1;
                        found.push((next, target.clone()));
                        // The target, resolved from the link's own directory, then the rest.
                        push_front(&mut todo, &at.join(&target));
                        at = PathBuf::from("/");
                    }
                    _ => at = next,
                }
            }
            _ => {}
        }
    }
    found
}

/// Hold every link a run is looked up by to where it led when first asked (review r2's B1, B2). A
/// mask protects what a link leads to and never the link, which a run of branch code could point
/// elsewhere for every later run and for the daemon's own git; so before and after each run, before
/// each self session's command and before each of the daemon's git calls in a self tree, each such
/// link is read, and one that changed is put back (what was put in its place is moved aside beside
/// it, `<name>.theseus-moved-<ms>`, never removed). Err names what was put back: the run that did
/// it fails, and the owner reads why. The first call records the links; it is made at the loop's
/// first run, before any branch code has run.
pub fn keep_links() -> Result<(), String> {
    let first = LINKS.get_or_init(links_now);
    let mut put_back = Vec::new();
    for (link, target) in first {
        if std::fs::read_link(link).ok().as_ref() == Some(target) {
            continue;
        }
        if std::fs::symlink_metadata(link).is_ok() {
            let aside = PathBuf::from(format!(
                "{}.theseus-moved-{}",
                link.display(),
                theseus_protocol::now_unix_ms()
            ));
            if let Err(e) = std::fs::rename(link, &aside) {
                return Err(format!(
                    "{} was changed and could not be moved aside: {e}",
                    link.display()
                ));
            }
        }
        if let Err(e) = std::os::unix::fs::symlink(target, link) {
            return Err(format!(
                "{} was changed and could not be put back to {}: {e}",
                link.display(),
                target.display()
            ));
        }
        put_back.push(link.display().to_string());
    }
    match put_back.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "a run changed what later runs are looked up by, and it was put back: {}",
            put_back.join(", ")
        )),
    }
}

/// The shared caches made if they are not there, so each is a run's overlay (or read-only) from the
/// first run, never a directory a run makes for the next (review r2's B2).
fn make_shared_caches() {
    for p in ["~/.cargo", "~/.npm", "~/.cache/theseus"] {
        let p = crate::config::expand(p);
        if let Err(e) = std::fs::create_dir_all(&p) {
            tracing::warn!(path = %p.display(), error = %e, "a shared cache could not be made");
        }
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
    let files = git_lookup(home);
    for f in &files {
        make_empty(f);
    }
    let mut out = Vec::new();
    for f in files {
        let includes = includes_of(&f, home);
        // An include that is not there is made empty, so a run cannot make it (review r2's B1).
        for i in &includes {
            make_empty(i);
        }
        out.extend(includes);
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

/// The files the daemon's git reads its user configuration from, as named: `GIT_CONFIG_GLOBAL`
/// when the daemon has it, else `~/.gitconfig` and the XDG `git/config`.
fn git_lookup(home: &Path) -> Vec<PathBuf> {
    match std::env::var_os("GIT_CONFIG_GLOBAL") {
        Some(g) => vec![PathBuf::from(g)],
        None => {
            let xdg = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".config"));
            vec![home.join(".gitconfig"), xdg.join("git").join("config")]
        }
    }
}

/// `f` made, empty, with the directories above it, when nothing is there: an empty configuration
/// file is no configuration.
fn make_empty(f: &Path) {
    if std::fs::symlink_metadata(f).is_ok() {
        return;
    }
    let made = f
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(f, b""));
    if let Err(e) = made {
        tracing::warn!(path = %f.display(), error = %e, "a git configuration file could not be made empty");
    }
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
            let line = match line.strip_prefix('[') {
                Some(_) => {
                    let Some((head, rest)) = line.split_once(']') else {
                        continue;
                    };
                    let head = head.to_ascii_lowercase();
                    inside = head == "[include" || head.starts_with("[includeif");
                    // A variable may follow its section's header on the same line.
                    rest.trim()
                }
                None => line,
            };
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if !inside || !key.trim().eq_ignore_ascii_case("path") {
                continue;
            }
            let value = git_value(value);
            if value.is_empty() {
                continue;
            }
            let path = match value.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None if Path::new(&value).is_absolute() => PathBuf::from(&value),
                None => file
                    .parent()
                    .map_or_else(|| PathBuf::from(&value), |d| d.join(&value)),
            };
            if !out.contains(&path) {
                out.push(path.clone());
                // Git follows includes ten deep.
                if depth < 10 {
                    walk(&path, home, depth + 1, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(file, home, 1, &mut out);
    out
}

/// A configuration value as git reads it (review r3's B1): double quotes group and are dropped, a
/// backslash takes the next character (`\n`, `\t` and `\b` as git names them), and an unquoted `#`
/// or `;` begins a comment; whitespace outside quotes at either end is dropped.
pub fn git_value(raw: &str) -> String {
    let mut out = String::new();
    let (mut quoted, mut kept) = (false, 0usize);
    let mut chars = raw.trim_start().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                kept = out.len();
            }
            '\\' => {
                let e = match chars.next() {
                    Some('n') => '\n',
                    Some('t') => '\t',
                    Some('b') => '\u{8}',
                    Some(other) => other,
                    None => break,
                };
                out.push(e);
                kept = out.len();
            }
            '#' | ';' if !quoted => break,
            c => {
                out.push(c);
                if quoted || !c.is_whitespace() {
                    kept = out.len();
                }
            }
        }
    }
    out.truncate(kept);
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

    /// Review r2's B1 and B2, KEY: a link later runs are looked up by is held to where it first led. A run that points
    /// it elsewhere is put back at the next check, what it put there is moved aside (never removed), and the check
    /// says so. A home of this test's own (nextest runs each test in a process of its own, so its `HOME` is this
    /// test's alone).
    #[test]
    fn a_link_a_run_repointed_is_put_back_and_said() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join("toolchains/rust")).unwrap();
        std::fs::create_dir_all(home.join("planted")).unwrap();
        std::os::unix::fs::symlink("toolchains/rust", home.join(".rustup")).unwrap();
        std::env::set_var("HOME", &home);
        assert_eq!(keep_links(), Ok(()), "the first check records the links");
        assert_eq!(keep_links(), Ok(()), "nothing changed");
        std::fs::remove_file(home.join(".rustup")).unwrap();
        std::os::unix::fs::symlink("planted", home.join(".rustup")).unwrap();
        let said = keep_links().unwrap_err();
        assert!(
            said.contains(".rustup") && said.contains("put back"),
            "{said}"
        );
        assert_eq!(
            std::fs::read_link(home.join(".rustup")).unwrap(),
            PathBuf::from("toolchains/rust")
        );
        let aside: Vec<_> = std::fs::read_dir(&home)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".rustup.theseus-moved-")
            })
            .collect();
        assert_eq!(aside.len(), 1, "what the run put there is kept aside");
        assert_eq!(keep_links(), Ok(()), "and it holds again");
    }

    /// Review r3's B1: an include path is read as git reads it, an inline comment dropped, quotes and escapes
    /// taken; and a variable on its section's header line counts.
    #[test]
    fn an_include_path_is_read_as_git_reads_it() {
        assert_eq!(git_value(" ~/git-extra # local settings"), "~/git-extra");
        assert_eq!(git_value(" \"~/a b\" ; why"), "~/a b");
        assert_eq!(git_value(" ~/a\\#b"), "~/a#b");
        assert_eq!(git_value(" \"~/x#y\""), "~/x#y");
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        std::fs::write(
            home.join(".gitconfig"),
            "[include]\n\tpath = ~/git-extra # local settings\n[includeIf \"gitdir:~/w/\"] path = w.inc\n",
        )
        .unwrap();
        std::fs::write(home.join("git-extra"), "[include]\npath = ~/deeper\n").unwrap();
        let got = includes_of(&home.join(".gitconfig"), &home);
        for want in ["git-extra", "w.inc", "deeper"] {
            assert!(got.contains(&home.join(want)), "{want}: {got:?}");
        }
    }

    /// Review r3's B2, KEY: a chain of links is held link by link: the second link of
    /// `.rustup -> toolchains/current -> rust-v1`, repointed, is put back.
    #[test]
    fn every_link_of_a_chain_is_held() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        std::fs::create_dir_all(home.join("toolchains/rust-v1")).unwrap();
        std::fs::create_dir_all(home.join("planted")).unwrap();
        std::os::unix::fs::symlink("rust-v1", home.join("toolchains/current")).unwrap();
        std::os::unix::fs::symlink("toolchains/current", home.join(".rustup")).unwrap();
        let chain = link_chain(&home.join(".rustup"));
        assert_eq!(chain.len(), 2, "{chain:?}");
        std::env::set_var("HOME", &home);
        assert_eq!(keep_links(), Ok(()));
        std::fs::remove_file(home.join("toolchains/current")).unwrap();
        std::os::unix::fs::symlink("../planted", home.join("toolchains/current")).unwrap();
        let said = keep_links().unwrap_err();
        assert!(said.contains("toolchains/current"), "{said}");
        assert_eq!(
            std::fs::read_link(home.join("toolchains/current")).unwrap(),
            PathBuf::from("rust-v1")
        );
    }
}

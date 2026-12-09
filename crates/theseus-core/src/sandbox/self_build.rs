//! What a self build runs under: nothing (issue 99; the owner, 2026-12-09: the loop "should have
//! full power", and he is comfortable with branch code holding his authority while it runs, "you
//! yourself act as me all the time and it has been awesome"). The branch's gate, its tests, the
//! planted revert's runs, the merge's gate with its benches, auto-revert's gate, the count and the
//! install's build run **on the machine, as the daemon's user, bare**, as any build of the
//! repository does (`theseus_kernel::machine_run`): no L1 view (gone with issue 96), and no mask
//! either. Root's files show as root's, so main's sudo tests pass in the loop's own gate as they do
//! in a lane's and on the machine.
//!
//! Until issue 99 a self build ran under the light mask with more beside it (no signing door, the
//! loop's git directory and main's gate read-only, the shared caches overlaid, the toolchains and
//! git's user configuration read-only, the links they are looked up by held). An unprivileged mask
//! needs a user namespace, where root's files are the overflow uid's, so nine of main's sudo tests
//! failed there and nowhere else. What is held now is what makes the loop's output trustworthy (the
//! independent review, the gate, signed commits, the keel at the join, the budget, the kill switch,
//! `[self] install`), and what a run does is watched (`rsi::watch`), not prevented. Putting the
//! mask back is one revert (`docs/design/self-open-world.md`).

use std::path::{Path, PathBuf};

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

/// The environment of a self build's command, the whole of it: the operator's `HOME`, a `PATH`
/// that finds the pinned node and cargo's shims first, the build tree, cargo told to build only
/// from what the lock files name and the pipeline fetched (`CARGO_NET_OFFLINE`: the supply chain's
/// rule, not a sandbox's), and the gate's line saying what this run was judged on. Nothing of the
/// daemon's own state and no credential, which `tests_launch` holds by an allowlist.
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
pub const VIEW: &str = "the machine, as the daemon's user, bare (no mask, no L1)";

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

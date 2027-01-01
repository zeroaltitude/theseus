//! What a landing's builds and its gate run under: the machine as the daemon's user, with this environment and no other. Nothing of
//! the daemon's own state is in it, and no credential.

use std::path::{Path, PathBuf};

/// The node release the gate's cockpit phase runs on, one exact
/// version as `rust-toolchain.toml` pins Rust's (theseus-selom). It is found at
/// `~/.nvm/versions/node/v<NODE_PIN>` (`nvm install <NODE_PIN>`), first on the build's `PATH`,
/// so the daemon's own `PATH` and the operator's other node versions never decide what those tests run on.
pub const NODE_PIN: &str = "24.18.0";

/// Where the pinned node lives under `home`.
pub fn node_home(home: &Path) -> PathBuf {
    home.join(".nvm/versions/node").join(format!("v{NODE_PIN}"))
}

/// The whole environment: the operator's `HOME`, a `PATH` that finds the pinned node and cargo's shims first, the build tree, and cargo
/// told to build only from what the lock files name and this machine has.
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
        // What the gate's summary says this run was judged on.
        var(
            "THESEUS_VIEW_GRANTS",
            "the machine, as the daemon's user".into(),
        ),
    ]
}

//! What a shell child must not reach beside Theseus's own state (2026-12-05): any socket that would have
//! something OUTSIDE the light mask run a program or read a file for it (Tabitha's ruling of 14:40 on
//! review r1's B2: a class, not one socket). The mask covers each when it is there as the child starts
//! ([`doors`], read-only) or gives the child an empty directory of its own in its place
//! ([`private_dirs`], writable). An abstract socket and a loopback port are the network's, which the mask
//! leaves as at L0 (`docs/design/shell-mask.md`, "What it does not do").

use std::path::{Path, PathBuf};

use super::{env_path, runtime_dir};

/// The doors covered read-only:
/// - Docker's socket: the owner is in the docker group, so it is root's power;
/// - WSL's interop sockets (`/run/WSL`): a Windows program starts outside the namespace and sees the
///   whole tree;
/// - an X server's sockets (`/tmp/.X11-unix`, and WSLg's): a client can type into another's window;
/// - the installer's socket (`/run/subiquity`), root's;
/// - in the temporary directory, the owner's ssh agents (`ssh-*`), a Codex daemon's
///   (`codex-daemon-<uid>`) and an OpenClaw browser's (`oc-br-*`) directories, each this user's own,
///   and the agent `SSH_AUTH_SOCK` names.
pub fn doors() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = [
        "/run/docker.sock",
        "/var/run/docker.sock",
        "/run/WSL",
        "/tmp/.X11-unix",
        "/mnt/wslg/.X11-unix",
        "/run/subiquity",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    out.extend(env_path("SSH_AUTH_SOCK"));
    let mut seen: Vec<PathBuf> = Vec::new();
    for dir in [Some(PathBuf::from("/tmp")), env_path("TMPDIR")]
        .into_iter()
        .flatten()
    {
        if !seen.contains(&dir) {
            out.extend(owned_in(&dir, &["ssh-", "codex-daemon-", "oc-br-"]));
            seen.push(dir);
        }
    }
    out.retain(|p| p.is_absolute());
    out
}

/// The directories a shell child gets empty and writable, of its own, in place of the owner's
/// (`MaskSpec::private`): the runtime directory (`$XDG_RUNTIME_DIR`, or `/run/user/<uid>`), where the
/// user manager and the session bus, gpg-agent, the keyring, Claude Code's and 1Password's sockets and
/// whatever else the owner's services keep are; and tmux's (`tmux-<uid>` in `$TMUX_TMPDIR`, or in
/// `/tmp`). A job may start a server of its own or keep a lock there, and nothing of the owner's is in
/// it.
pub fn private_dirs() -> Vec<PathBuf> {
    // SAFETY: geteuid cannot fail.
    let uid = unsafe { libc::geteuid() };
    let tmux = env_path("TMUX_TMPDIR").unwrap_or_else(|| PathBuf::from("/tmp"));
    let mut out = vec![runtime_dir(), tmux.join(format!("tmux-{uid}"))];
    out.retain(|p| p.is_absolute());
    out
}

/// The directories in `dir` whose name starts with one of `prefixes` and that this user owns.
fn owned_in(dir: &Path, prefixes: &[&str]) -> Vec<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid cannot fail.
    let uid = unsafe { libc::geteuid() };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            prefixes.iter().any(|p| name.starts_with(p))
        })
        .map(|e| e.path())
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.uid() == uid))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The doors are the class Tabitha named, by path, and the temporary directory's are this
    /// user's own directories alone: one of another name, or a file, is not one.
    #[test]
    fn the_doors_are_named_and_the_temporary_ones_are_this_users_own() {
        let d = doors();
        for p in [
            "/run/docker.sock",
            "/run/WSL",
            "/tmp/.X11-unix",
            "/run/subiquity",
        ] {
            assert!(d.contains(&PathBuf::from(p)), "{p}: {d:?}");
        }
        let t = tempfile::tempdir().unwrap();
        for dir in ["ssh-abc", "codex-daemon-1000", "oc-br-1f", "other"] {
            std::fs::create_dir(t.path().join(dir)).unwrap();
        }
        std::fs::write(t.path().join("ssh-file"), "").unwrap();
        let mut found = owned_in(t.path(), &["ssh-", "codex-daemon-", "oc-br-"]);
        found.sort();
        let want: Vec<PathBuf> = ["codex-daemon-1000", "oc-br-1f", "ssh-abc"]
            .iter()
            .map(|n| t.path().join(n))
            .collect();
        assert_eq!(found, want);
    }

    /// The runtime directory and tmux's are the child's own.
    #[test]
    fn the_runtime_and_tmux_directories_are_made_the_childs_own() {
        // SAFETY: geteuid cannot fail.
        let uid = unsafe { libc::geteuid() };
        let p = private_dirs();
        assert!(p.contains(&runtime_dir()), "{p:?}");
        assert!(
            p.iter().any(|d| d.ends_with(format!("tmux-{uid}"))),
            "{p:?}"
        );
    }
}

//! What a shell child must not reach beside Theseus's own state (2026-12-05): any socket that would have
//! something OUTSIDE the light mask run a program or read a file for it (Tabitha's ruling of 14:40 on
//! review r1's B2: a class, not one socket). The mask covers each when it is there as the child starts
//! ([`doors`], read-only) or gives the child an empty directory of its own in its place
//! ([`private_dirs`], writable). An abstract socket and a loopback port are the network's, which the mask
//! leaves as at L0 (`docs/design/shell-mask.md`, "What it does not do"); a credential or a control file
//! that lets the child drive something outside the mask over one is covered instead ([`agent_credentials`],
//! Tabitha's ruling of 16:45).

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
///   and the agent `SSH_AUTH_SOCK` names;
/// - in the home directory, the other agents' credentials and control files ([`agent_credentials`]).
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
    out.extend(
        env_path("HOME")
            .map(|h| agent_credentials(&h))
            .unwrap_or_default(),
    );
    out.retain(|p| p.is_absolute());
    out
}

/// What of `home` is another agent's credential or control file (Tabitha's ruling of 2026-12-05 16:45,
/// the 14:40 class carried to files): with one, a masked child could have something OUTSIDE the mask act
/// for it, as OpenClaw's gateway runs commands for whoever holds the token in its config (it listens on a
/// port, which the mask cannot cover), or act as another agent. Each is covered when it is there:
/// - OpenClaw's homes, `~/.openclaw` and every `~/.openclaw-*` (each agent's state, the gateway's config
///   and its tokens, a vault service token file), followed when one is a link, and its config and cache
///   (`~/.config/openclaw`, holding its auth profiles' key and a chat token; `~/.cache/openclaw`);
/// - Claude Code's credentials (`~/.claude/.credentials.json`) and its daemon's control key and dispatch
///   directory (`~/.claude/daemon`);
/// - Codex's credentials (`~/.codex/auth.json`) and its app server's control and daemon directories
///   (`~/.codex/app-server-control`, `~/.codex/app-server-daemon`: their sockets' links).
///
/// Nothing else of those homes is: their settings, transcripts and caches are as readable to a command
/// as the rest of the home. A write to one that an agent later acts on (a hook, a settings file) is a
/// write, which the mask leaves as at L0 (`docs/design/shell-mask.md`).
pub fn agent_credentials(home: &Path) -> Vec<PathBuf> {
    let mut out = agent_homes(home, ".openclaw");
    out.extend(AGENT_FILES.iter().map(|f| home.join(f)));
    out
}

/// The agents' credential and control files under the home, besides OpenClaw's homes.
const AGENT_FILES: [&str; 7] = [
    ".config/openclaw",
    ".cache/openclaw",
    ".claude/.credentials.json",
    ".claude/daemon",
    ".codex/auth.json",
    ".codex/app-server-control",
    ".codex/app-server-daemon",
];

/// The entries of `home` whose name starts with `prefix` that are there, a link followed, whoever owns
/// them (review addendum 2's B5): a credential another uid owns and this one may read is as much a door,
/// and only the home's owner can put an entry in it, so none is planted there by someone else (unlike
/// the temporary directory's, [`owned_in`]).
fn agent_homes(home: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .map(|e| e.path())
        .filter(|p| std::fs::metadata(p).is_ok())
        .collect();
    out.sort();
    out
}

/// The directories a shell child gets empty and writable, of its own, in place of the owner's
/// (`MaskSpec::private`): the runtime directory (`$XDG_RUNTIME_DIR`, or `/run/user/<uid>`), where the
/// user manager and the session bus, gpg-agent, the keyring, Claude Code's and 1Password's sockets and
/// whatever else the owner's services keep are; and tmux's (`tmux-<uid>` in `$TMUX_TMPDIR`, or in
/// `/tmp`). A job may start a server of its own or keep a lock there, and nothing of the owner's is in
/// it. And `/run/user/<uid>` too where `$XDG_RUNTIME_DIR` names another directory (issue 79): gpg
/// finds its agent there whatever the variable says, so the owner's gpg-agent is hidden, and the
/// signing door shown, wherever a job's gpg looks.
pub fn private_dirs() -> Vec<PathBuf> {
    // SAFETY: geteuid cannot fail.
    let uid = unsafe { libc::geteuid() };
    let tmux = env_path("TMUX_TMPDIR").unwrap_or_else(|| PathBuf::from("/tmp"));
    private_dirs_of(runtime_dir(), &tmux, uid)
}

/// [`private_dirs`] from what it reads: the runtime directory, tmux's temporary directory, the uid.
fn private_dirs_of(runtime: PathBuf, tmux: &Path, uid: libc::uid_t) -> Vec<PathBuf> {
    let mut out = vec![runtime, tmux.join(format!("tmux-{uid}"))];
    let run_user = PathBuf::from(format!("/run/user/{uid}"));
    if !out.contains(&run_user) {
        out.push(run_user);
    }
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

    /// A stand-in home: OpenClaw's homes and config, Claude Code's and Codex's credentials and control
    /// files, each holding a canary, and beside them what is not an agent's credential (their settings,
    /// a shell's rc file, a directory that only looks like one).
    fn home_of_agents() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        let files = [
            (".openclaw/openclaw.json", "GATEWAY-TOKEN-CANARY"),
            (".openclaw/workspace/notes.md", "WORKSPACE-CANARY"),
            (".openclaw-tank/openclaw.json", "TANK-CANARY"),
            (".openclaw-1password-service-token", "VAULT-TOKEN-CANARY"),
            (".openclaw.update-captures/x", "CAPTURE-CANARY"),
            (".config/openclaw/slack-token", "CHAT-TOKEN-CANARY"),
            (".claude/.credentials.json", "CLAUDE-CANARY"),
            (".claude/daemon/control.key", "CONTROL-KEY-CANARY"),
            (".codex/auth.json", "CODEX-CANARY"),
            (".claude/settings.json", "CLAUDE-SETTINGS-OPEN"),
            (".codex/config.toml", "CODEX-CONFIG-OPEN"),
            (".bashrc", "BASHRC-OPEN"),
            ("openclaw-notes/x", "LOOKALIKE-OPEN"),
        ];
        for (f, text) in files {
            let p = home.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        (d, home)
    }

    /// The agents' credentials and control files are named, OpenClaw's homes whole (a file among them
    /// too, and one another uid owns), and nothing else of the home is: Claude Code's and Codex's
    /// settings, a shell's rc file, a directory whose name only contains the word.
    #[test]
    fn the_agents_credentials_and_control_files_are_named_and_nothing_else() {
        let (_d, home) = home_of_agents();
        // One that another uid owns and this one can read (root's `/etc/passwd`, through a link: its
        // owner is read through the link), and a link to nothing, which has nothing to cover.
        std::os::unix::fs::symlink("/etc/passwd", home.join(".openclaw-root-owned")).unwrap();
        std::os::unix::fs::symlink(home.join("gone"), home.join(".openclaw-dangling")).unwrap();
        let named = agent_credentials(&home);
        assert!(
            named.contains(&home.join(".openclaw-root-owned")),
            "{named:?}"
        );
        assert!(
            !named.contains(&home.join(".openclaw-dangling")),
            "{named:?}"
        );
        for p in [
            ".openclaw",
            ".openclaw-tank",
            ".openclaw-1password-service-token",
            ".openclaw.update-captures",
            ".config/openclaw",
            ".claude/.credentials.json",
            ".claude/daemon",
            ".codex/auth.json",
        ] {
            assert!(named.contains(&home.join(p)), "{p}: {named:?}");
        }
        for p in [
            ".claude/settings.json",
            ".claude",
            ".codex",
            ".codex/config.toml",
            ".bashrc",
            "openclaw-notes",
        ] {
            assert!(!named.contains(&home.join(p)), "{p}: {named:?}");
        }
    }

    /// The runtime directory and tmux's are the child's own.
    #[test]
    fn the_runtime_and_tmux_directories_are_made_the_childs_own() {
        // SAFETY: geteuid cannot fail.
        let uid = unsafe { libc::geteuid() };
        let p = private_dirs();
        assert!(p.contains(&runtime_dir()), "{p:?}");
        assert!(
            p.contains(&PathBuf::from(format!("/run/user/{uid}"))),
            "{p:?}"
        );
        assert!(
            p.iter().any(|d| d.ends_with(format!("tmux-{uid}"))),
            "{p:?}"
        );
        // Where XDG_RUNTIME_DIR names another directory (the gate's, a container's), gpg's
        // `/run/user/<uid>` is the child's own too (issue 79); where it names that one, once.
        let other = private_dirs_of(PathBuf::from("/scratch/run"), Path::new("/tmp"), 1000);
        let want: Vec<PathBuf> = ["/scratch/run", "/tmp/tmux-1000", "/run/user/1000"]
            .iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(other, want);
        let same = private_dirs_of(PathBuf::from("/run/user/1000"), Path::new("/tmp"), 1000);
        assert_eq!(same.len(), 2, "{same:?}");
    }
}

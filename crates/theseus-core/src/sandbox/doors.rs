//! What a shell child must not reach beside Theseus's own state (2026-12-05): any socket that would have
//! something OUTSIDE the light mask run a program or read a file for it (Tabitha's ruling of 14:40 on
//! review r1's B2: a class, not one socket). The mask covers each when it is there as the child starts
//! ([`doors`], read-only) or gives the child an empty directory of its own in its place
//! ([`private_dirs`], writable). An abstract socket and a loopback port are the network's, which the mask
//! leaves as at L0 (`docs/design/shell-mask.md`, "What it does not do"); a credential or a control file
//! that lets the child drive something outside the mask over one is covered instead ([`agent_credentials`],
//! Tabitha's ruling of 16:45). OpenClaw's home is veiled rather than covered whole (issue 77, line 1): a
//! job may work in its workspaces, and nothing else of the home is shown ([`agent_credentials`]).

use std::path::{Path, PathBuf};

use theseus_kernel::mask::Veil;

use super::{env_path, runtime_dir};

/// The doors covered read-only:
/// - Docker's socket: the owner is in the docker group, so it is root's power;
/// - WSL's interop sockets (`/run/WSL`): a Windows program starts outside the namespace and sees the
///   whole tree;
/// - an X server's sockets (`/tmp/.X11-unix`, and WSLg's): a client can type into another's window;
/// - the installer's socket (`/run/subiquity`), root's;
/// - in the temporary directory, the owner's ssh agents (`ssh-*`), a Codex daemon's
///   (`codex-daemon-<uid>`), an OpenClaw browser's (`oc-br-*`) and the 1Password CLI's
///   (`com.agilebits.op.<uid>`, its session files, beside its credentials, which the floor holds)
///   directories, each this user's own, and the agent `SSH_AUTH_SOCK` names.
///
/// The other agents' credentials and control files in the home ([`agent_credentials`]) are not among them:
/// the mask takes those, covered and veiled, from [`home_covers`].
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
            out.extend(owned_in(
                &dir,
                &["ssh-", "codex-daemon-", "oc-br-", "com.agilebits.op."],
            ));
            seen.push(dir);
        }
    }
    out.retain(|p| p.is_absolute());
    out
}

/// The other agents' credentials and control files of this process's home ([`agent_credentials`]).
pub fn home_covers() -> AgentCovers {
    env_path("HOME")
        .map(|h| agent_credentials(&h))
        .unwrap_or_default()
}

/// What of a home is another agent's credential or control file: covered whole ([`AgentCovers::hide`]),
/// or, for OpenClaw's home, everything of it but those ([`AgentCovers::veils`]).
#[derive(Debug, Default)]
pub struct AgentCovers {
    /// Covered whole where they are.
    pub hide: Vec<PathBuf>,
    /// Shown but for some of their entries.
    pub veils: Vec<Veil>,
}

/// What of `home` is another agent's credential or control file (Tabitha's ruling of 2026-12-05 16:45,
/// the 14:40 class carried to files): with one, a masked child could have something OUTSIDE the mask act
/// for it, as OpenClaw's gateway runs commands for whoever holds the token in its config (it listens on a
/// port, which the mask cannot cover), or act as another agent. Each is covered when it is there:
/// - OpenClaw's home, `~/.openclaw`, veiled ([`openclaw_veil`], issue 77, line 1): its workspaces are
///   shown, so a job whose working directory is under one starts, and nothing else of it is, nor any
///   credential in them OpenClaw's names give away. The veil's cover is the directory's, so OpenClaw
///   rewriting its config by a rename does not lift it (a file's own cover goes with its path);
/// - every other of OpenClaw's homes, `~/.openclaw-*` (other agents' state and workspaces, copies of the
///   state, a vault service token file) and `~/.openclaw.*` (the update captures, copies of the config
///   and its databases), whole, followed when one is a link, and its config and cache
///   (`~/.config/openclaw`, holding its auth profiles' key and a chat token; `~/.cache/openclaw`);
/// - Claude Code's credentials (`~/.claude/.credentials.json`) and its daemon's control key and dispatch
///   directory (`~/.claude/daemon`);
/// - Codex's credentials (`~/.codex/auth.json`) and its app server's control and daemon directories
///   (`~/.codex/app-server-control`, `~/.codex/app-server-daemon`: their sockets' links).
///
/// Nothing else of those homes is: their settings, transcripts and caches are as readable to a command
/// as the rest of the home. A write to one that an agent later acts on (a hook, a settings file) is a
/// write, which the mask leaves as at L0 (`docs/design/shell-mask.md`).
pub fn agent_credentials(home: &Path) -> AgentCovers {
    let mut covers = AgentCovers::default();
    let main = home.join(".openclaw");
    for p in agent_homes(home, ".openclaw") {
        if p == main && p.is_dir() {
            let (veil, below) = openclaw_veil(&p);
            covers.veils.push(veil);
            covers.hide.extend(below);
        } else {
            covers.hide.push(p);
        }
    }
    covers.hide.extend(AGENT_FILES.iter().map(|f| home.join(f)));
    covers
}

/// OpenClaw's home `dir` as a shell child sees it (issue 77, line 1): its workspaces (`workspace`,
/// `workspace-<id>`, a directory or a link to one) and nothing else. OpenClaw keeps its credentials in
/// its config and its stores, and writes them into its history too: on the owner's host a cron run's
/// log holds the live chat bot's token, transcripts hold what passed through them, and copies of the
/// config lie in its backups (review round 1 of the line, B1). So the veil shows what a job works in,
/// and, covered below it, every entry at a workspace's top named as a credential ([`credential_name`]:
/// an old copy of the gateway's config lies at the top of the owner's), the workspace's own repository
/// (its `.git`: the owner's has those copies in its history, 67 objects holding a live value; review
/// round 2's B3), and every copy of one of OpenClaw's credential files at any depth ([`copies_below`]:
/// three in an archive of the owner's workspace hold the live gateway token).
fn openclaw_veil(dir: &Path) -> (Veil, Vec<PathBuf>) {
    let mut show = Vec::new();
    let mut below = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let n = name.to_string_lossy();
        let p = e.path();
        if !(n == "workspace" || n.starts_with("workspace-")) || !p.is_dir() {
            continue;
        }
        for w in std::fs::read_dir(&p).into_iter().flatten().flatten() {
            let n = w.file_name();
            if n == ".git" || credential_name(&n.to_string_lossy()) {
                below.push(w.path());
            }
        }
        show.push(PathBuf::from(name));
    }
    show.sort();
    for p in copies_below(dir, &show) {
        if !below.contains(&p) {
            below.push(p);
        }
    }
    below.sort();
    let veil = Veil {
        dir: dir.to_path_buf(),
        show,
    };
    (veil, below)
}

/// How long one walk for copies ([`copies_below`]) serves the spawns after it.
const COPIES_FRESH: std::time::Duration = std::time::Duration::from_secs(30);

/// The most entries one walk for copies visits: what it found by then is covered.
const COPIES_WALK_MAX: usize = 300_000;

/// The last walk for copies of each OpenClaw home: when, and what it found.
type CopiesWalked = Vec<(PathBuf, std::time::Instant, Vec<PathBuf>)>;
static COPIES: std::sync::Mutex<CopiesWalked> = std::sync::Mutex::new(Vec::new());

/// The copies of OpenClaw's credential files ([`credential_copy`]) at any depth below the entries of
/// `dir` that `shown` names (issue 77, line 1): a copy of its config, of its services' environment
/// files, of an auth profile or of its state database, which the veil would show; and the 1Password
/// CLI's session directories (`com.agilebits.op.*`) there. Found by a walk that passes over `.git`, `node_modules` and `target`, follows no link and
/// visits at most [`COPIES_WALK_MAX`] entries (about 25 ms over the owner's workspaces), run off the runtime's
/// workers and at most once every [`COPIES_FRESH`] for one home: a spawn in between takes the last
/// walk's, so a copy made since is not covered until the next walk.
fn copies_below(dir: &Path, shown: &[PathBuf]) -> Vec<PathBuf> {
    let now = std::time::Instant::now();
    {
        let walked = COPIES.lock().unwrap();
        if let Some((_, at, found)) = walked.iter().find(|(d, ..)| d == dir) {
            if now.duration_since(*at) < COPIES_FRESH {
                return found.clone();
            }
        }
    }
    let found = theseus_store::blocking(|| walk_copies(dir, shown));
    let mut walked = COPIES.lock().unwrap();
    walked.retain(|(d, ..)| d != dir);
    walked.push((dir.to_path_buf(), now, found.clone()));
    found
}

/// The walk of [`copies_below`].
fn walk_copies(dir: &Path, shown: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = shown
        .iter()
        .map(|n| dir.join(n))
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .collect();
    let mut seen = 0usize;
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            seen += 1;
            if seen > COPIES_WALK_MAX {
                return out;
            }
            let Ok(kind) = e.file_type() else {
                continue;
            };
            let name = e.file_name();
            let n = name.to_string_lossy();
            if kind.is_dir() {
                // A workspace may be a temporary directory's home (the owner's agents' is), where
                // the 1Password CLI keeps its session files.
                if n.starts_with("com.agilebits.op.") {
                    out.push(e.path());
                } else if !matches!(n.as_ref(), ".git" | "node_modules" | "target") {
                    stack.push(e.path());
                }
            } else if kind.is_file() && credential_copy(&n) {
                out.push(e.path());
            }
        }
    }
    out
}

/// Whether a file's name is one of OpenClaw's credential files' or a copy of one, wherever it lies: its
/// config (`openclaw.json*`, the old `clawdbot.json*`), its services' environment files
/// (`gateway.systemd.env*`, `node.systemd.env*`), an auth profile (`*auth-profiles*`), its state
/// database (`openclaw.sqlite*`) or its exec approvals (`exec-approvals.json*`).
pub fn credential_copy(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "openclaw.json",
        "clawdbot.json",
        "gateway.systemd.env",
        "node.systemd.env",
        "openclaw.sqlite",
        "exec-approvals.json",
    ]
    .iter()
    .any(|p| n.starts_with(p))
        || n.contains("auth-profiles")
}

/// Whether a name is a credential's own (issue 77, line 1): OpenClaw's config or a copy of it (every
/// name it starts, `openclaw.json.bak.1`, `.last-good`, `.clobbered.<when>`, `.pre-update`; the old
/// `clawdbot.json`; a write's staging, `.fs-safe-replace.*`, `openclaw-config-backup-*`), an environment
/// file (`.env`, `gateway.systemd.env` and its copies), a key or a certificate's key (`.key`, `.pem`,
/// `.p12`, `.pfx`), an auth profile, or a name that holds `token`, `secret`, `credential`, `password`,
/// `passwd` or `private-key`.
pub fn credential_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let starts = [
        "openclaw.json",
        "clawdbot.json",
        ".fs-safe-replace.",
        "openclaw-config-backup-",
        ".env",
        "auth-profiles",
        "auth.json",
        "oauth",
    ];
    let words = [
        "token",
        "secret",
        "credential",
        "password",
        "passwd",
        "private-key",
        "private_key",
    ];
    starts.iter().any(|p| n.starts_with(p))
        || [".env", ".key", ".pem", ".p12", ".pfx"]
            .iter()
            .any(|s| n.ends_with(s))
        || n.contains(".env.")
        || words.iter().any(|w| n.contains(w))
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
        for dir in [
            "ssh-abc",
            "codex-daemon-1000",
            "oc-br-1f",
            "com.agilebits.op.1000",
            "other",
        ] {
            std::fs::create_dir(t.path().join(dir)).unwrap();
        }
        std::fs::write(t.path().join("ssh-file"), "").unwrap();
        let prefixes = ["ssh-", "codex-daemon-", "oc-br-", "com.agilebits.op."];
        let mut found = owned_in(t.path(), &prefixes);
        found.sort();
        let want: Vec<PathBuf> = [
            "codex-daemon-1000",
            "com.agilebits.op.1000",
            "oc-br-1f",
            "ssh-abc",
        ]
        .iter()
        .map(|n| t.path().join(n))
        .collect();
        assert_eq!(found, want);
    }

    /// A stand-in home: OpenClaw's home (its config and copies of it, its credential stores, an agent's
    /// credentials, a socket, and beside them a workspace holding an old copy of the config, logs and
    /// transcripts), its other homes, Claude Code's and Codex's credentials and control files, each
    /// holding a canary, and what is not an agent's credential (their settings, a shell's rc file, a
    /// directory that only looks like one).
    fn home_of_agents() -> (tempfile::TempDir, PathBuf, std::os::unix::net::UnixListener) {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        let files = [
            (".openclaw/openclaw.json", "GATEWAY-TOKEN-CANARY"),
            (".openclaw/openclaw.json.bak.1", "GATEWAY-COPY-CANARY"),
            (".openclaw/.env", "ENV-CANARY"),
            (".openclaw/gateway.systemd.env.bak", "UNIT-ENV-CANARY"),
            (".openclaw/config-journal-fingerprint.key", "KEY-CANARY"),
            (".openclaw/credentials/github/hosts.yml", "GH-CANARY"),
            (".openclaw/state/openclaw.sqlite", "STATE-CANARY"),
            (
                ".openclaw/clobbered/openclaw.json.clobbered.1",
                "CLOBBERED-CANARY",
            ),
            (
                ".openclaw/agents/main/agent/auth-profiles.json",
                "AUTH-CANARY",
            ),
            (".openclaw/agents/main/sessions/s.jsonl", "TRANSCRIPT-OPEN"),
            (".openclaw/workspace/notes.md", "WORKSPACE-OPEN"),
            (
                ".openclaw/workspace/openclaw.json",
                "WORKSPACE-CONFIG-CANARY",
            ),
            (
                ".openclaw/workspace/archive/old/openclaw.json.bak",
                "ARCHIVED-CONFIG-CANARY",
            ),
            (".openclaw/workspace/archive/old/notes.md", "ARCHIVE-OPEN"),
            (
                ".openclaw/workspace/repo/.git/openclaw.json",
                "GIT-PASSED-OVER",
            ),
            (
                ".openclaw/workspace/.git/objects/9e/921b399d",
                "OBJECT-CANARY",
            ),
            (".openclaw/logs/gateway.log", "LOG-CANARY"),
            (".openclaw/cron/runs/r1.jsonl", "CRON-RUN-CANARY"),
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
        let sock =
            std::os::unix::net::UnixListener::bind(home.join(".openclaw/exec-approvals.sock"))
                .unwrap();
        (d, home, sock)
    }

    /// OpenClaw's home is veiled: its workspace is shown and nothing else of it is (the config and its
    /// copies, the environment files, a key, the credential stores, the agents' tree, its logs, its cron
    /// history, a socket), nor, below, a copy of the config at the workspace's top or deeper in it, nor
    /// the workspace's own repository; a nested repository's `.git` is passed over by the walk. Every other agent's credential and control file is covered whole, OpenClaw's
    /// other homes whole too (one another uid owns among them), and nothing else of the home is:
    /// Claude Code's and Codex's settings, a shell's rc file, a directory whose name only contains the
    /// word.
    #[test]
    fn the_agents_credentials_and_control_files_are_named_and_nothing_else() {
        let (_d, home, _sock) = home_of_agents();
        // One that another uid owns and this one can read (root's `/etc/passwd`, through a link: its
        // owner is read through the link), and a link to nothing, which has nothing to cover.
        std::os::unix::fs::symlink("/etc/passwd", home.join(".openclaw-root-owned")).unwrap();
        std::os::unix::fs::symlink(home.join("gone"), home.join(".openclaw-dangling")).unwrap();
        let AgentCovers { hide, veils } = agent_credentials(&home);
        assert!(
            hide.contains(&home.join(".openclaw-root-owned")),
            "{hide:?}"
        );
        assert!(!hide.contains(&home.join(".openclaw-dangling")), "{hide:?}");
        for p in [
            ".openclaw-tank",
            ".openclaw-1password-service-token",
            ".openclaw.update-captures",
            ".config/openclaw",
            ".claude/.credentials.json",
            ".claude/daemon",
            ".codex/auth.json",
            ".openclaw/workspace/openclaw.json",
            ".openclaw/workspace/archive/old/openclaw.json.bak",
            ".openclaw/workspace/.git",
        ] {
            assert!(hide.contains(&home.join(p)), "{p}: {hide:?}");
        }
        for p in [
            ".openclaw",
            ".openclaw/workspace",
            ".claude/settings.json",
            ".claude",
            ".codex",
            ".codex/config.toml",
            ".bashrc",
            "openclaw-notes",
            ".openclaw/workspace/archive/old/notes.md",
            ".openclaw/workspace/repo/.git/openclaw.json",
        ] {
            assert!(!hide.contains(&home.join(p)), "{p}: {hide:?}");
        }
        assert_eq!(veils.len(), 1, "{veils:?}");
        assert_eq!(veils[0].dir, home.join(".openclaw"));
        let shown: Vec<&str> = veils[0].show.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(shown, ["workspace"]);
    }

    /// The names a workspace keeps a credential under at its top, the names of OpenClaw's credential
    /// files and their copies wherever they lie, and what neither takes.
    #[test]
    fn a_credentials_name_and_a_copys_are_known_and_a_workspaces_is_not_taken_for_one() {
        for n in [
            "openclaw.json",
            "openclaw.json.bak.4",
            "openclaw.json.last-good",
            "openclaw.json.clobbered.2026-07-20T06-07-35-375Z",
            "openclaw.json.pre-update.5f1d.tmp",
            "clawdbot.json",
            ".fs-safe-replace.12.ab.tmp",
            ".env",
            ".env.local",
            "gateway.systemd.env",
            "gateway.systemd.env.bak.1777914740",
            "config-journal-fingerprint.key",
            "msteams-sso-tokens.json",
            ".token",
            "auth-profiles.json.sqlite-import.1.bak",
        ] {
            assert!(credential_name(n), "{n}");
        }
        for n in [
            "openclaw.json.bak",
            "openclaw.json-with-vestige",
            "clawdbot.json",
            "gateway.systemd.env.bak",
            "node.systemd.env",
            "anthropic-auth-profiles-20260930.json",
            "openclaw.sqlite.pre-startup-migration.bak",
            "exec-approvals.json",
        ] {
            assert!(credential_copy(n), "{n}");
        }
        for n in [
            "notes.md",
            "README.md",
            "AUTHORS.md",
            "scripts",
            "archive",
            "memory",
            ".env-example.md",
        ] {
            assert!(!credential_copy(n), "{n}");
        }
        for n in [
            "notes.md",
            "README.md",
            "AUTHORS.md",
            "scripts",
            "archive",
            "state",
            "client",
        ] {
            assert!(!credential_name(n), "{n}");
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

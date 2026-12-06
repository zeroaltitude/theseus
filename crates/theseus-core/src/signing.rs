//! The signing door (issue 79, line 4): the owner's decision of 2026-12-06 00:31 ("he should
//! generally be able to self unlock -- that's how openclaw works, why would it be different in
//! theseus?") and his ruling of 10:39, option (1): a SIGNING-ONLY door.
//!
//! Since build 231 every shell child at L0 runs under the light mask, whose private runtime
//! directory hides the owner's gpg-agent, so no job's `git commit -S` could sign, however the key
//! was unlocked. With `[signing] key` set, the daemon serves a door ([`door`]) that the mask binds
//! where a job's gpg looks for its agent (`theseus_kernel::mask::MaskDoor`): the job's gpg works
//! unchanged, and the door passes on only what signing with that key needs ([`filter`]). No request
//! that reads a passphrase back, presets or clears one, exports, imports or changes a key, decrypts
//! or reaches a smartcard gets through, so neither the passphrase nor the key can reach a job, and
//! so neither can reach a turn. What a job can do is have that key, and no other, sign while it is
//! unlocked: each signature is a `signing.signed` row, each refusal a `signing.refused` row.
//!
//! With `[signing] passphrase` set too, the daemon unlocks the key itself, as the owner's other
//! agents do (`unlock-gpg.sh`): once it serves, and again whenever a signature through the door
//! finds the key locked, it presets the passphrase into gpg-agent for each part of the key that may
//! sign. The preset is the request `gpg-preset-passphrase` sends (`PRESET_PASSPHRASE <keygrip> -1
//! <hex>`), on the daemon's own connection to the agent: no program is started, and the passphrase
//! goes from the secrets board to the agent and nowhere else (no argv, environment, file, row, log
//! or result; the scrubber knows it besides, as every `[secrets]` value). The agent must allow
//! presets (`allow-preset-passphrase` in its gpg-agent.conf): the daemon never changes the agent's
//! configuration, and its `signing.preset` row says so when the agent refuses.
//!
//! How it is set up, after serving ([`crate::Core::signing_after_serving`]): the daemon asks gpg,
//! with a job's environment (`ToolRuntime::job_base_env`), where a job's gpg finds its agent and
//! its home (`gpgconf --list-dirs agent-socket homedir`) and what the key's parts are (`gpg
//! --list-secret-keys --with-colons --with-keygrip`); binds the door at
//! `<state_dir>/signing/door.sock`; and gives the mask the door, with the socket file's device and
//! inode, when the agent's socket is inside a directory a job gets of its own
//! (`sandbox::private_dirs`, the runtime directory). A child binds the door only when what is at its
//! path is that very socket (`theseus_kernel::mask`), so no job can swap another in. The startup
//! phase `signing` and the `signing.ready` row say what was found, or why there is no door.
//!
//! What the setup covers is covered before it runs too, from the daemon's first job on
//! ([`covers_from_the_start`], review r1's B1): the door's directory, made when the runtime is
//! built; and in the GnuPG home each masked child's own environment names (`Sandbox::mask_for`,
//! review r2's B1: its login shell's, or one its call sets), the agent's key files
//! (`private-keys-v1.d`: the agent does every secret-key operation, so a job's gpg never needs
//! them) and the sockets the agent keeps there, or the whole home where gpg keeps the agent's
//! sockets in it for want of a usable runtime directory (review r2's B2: a socket made after a
//! child started would be outside a cover of its name). When the agent's socket is not inside a
//! directory a job gets of its own, there is no door and the daemon presets nothing (review r1's
//! B2); nor does it preset while a job a restart left running still runs, under the view the build
//! that started it gave it (review r2's B1): it never unlocks an agent a job could reach.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use serde_json::json;
use zeroize::Zeroizing;

use crate::fact::signing::{SigningPreset, SigningReady, SigningRefused, SigningSigned};
use crate::secrets::{SecretBoard, Waited};

pub mod door;
pub mod filter;

#[cfg(test)]
mod tests;

/// A key's parts, by keygrip (40 hex digits, upper case).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parts {
    /// Every part: the primary key and each subkey.
    pub all: Vec<String>,
    /// Those that may sign (their own usage holds `s`).
    pub sign: Vec<String>,
}

/// How long gpg and gpgconf have, each run.
const GPG_WAIT: Duration = Duration::from_secs(10);

/// The door's directory under the state directory, and its socket's name in it.
pub const DIR: &str = "signing";
pub const SOCKET: &str = "door.sock";

/// What the runtime holds for the door: the configured key (upper case) and its passphrase's
/// `[secrets]` name, the board that resolves it, and one preset at a time.
#[derive(Default)]
pub struct Signing {
    key: Option<String>,
    passphrase: Option<String>,
    secrets: Option<Arc<SecretBoard>>,
    presetting: tokio::sync::Mutex<()>,
    /// When the runtime was built, in clock ticks since boot: a job wrapper of this daemon's spool
    /// started before it is a job a restart left running ([`jobs_from_before`]).
    since: Option<u64>,
}

impl Signing {
    pub fn new(cfg: &crate::Config, secrets: Arc<SecretBoard>) -> Self {
        Self {
            key: cfg.signing.key.as_ref().map(|k| k.to_ascii_uppercase()),
            passphrase: cfg.signing.passphrase.clone(),
            secrets: Some(secrets),
            presetting: tokio::sync::Mutex::default(),
            since: now_ticks(),
        }
    }

    /// The key's id as the rows name it: the fingerprint's last 16 digits.
    pub fn key_id(&self) -> String {
        self.key
            .as_deref()
            .map(|k| k[k.len().saturating_sub(16)..].to_string())
            .unwrap_or_default()
    }

    /// Preset the passphrase into the agent at `agent` for each part of `parts` that may sign, and
    /// record it (`because`: `start` or `locked`). One at a time, and never while a job of this
    /// daemon's spool that started before it still runs ([`jobs_from_before`]). True when it was
    /// set.
    async fn preset(&self, core: &crate::Core, agent: &Path, parts: &Parts, because: &str) -> bool {
        let Some(name) = &self.passphrase else {
            return false;
        };
        let _one = self.presetting.lock().await;
        let spool = core.tools.spool.as_ref().map(|s| s.dir().to_path_buf());
        let since = self.since;
        let before = theseus_store::blocking(|| jobs_from_before(spool.as_deref(), since));
        let outcome = match before {
            0 => self.preset_now(name, agent, parts).await,
            n => Err(format!(
                "{n} job(s) a restart left running are still running, each with the view of the \
                 agent the build that started it gave it: the daemon presets nothing until they end"
            )),
        };
        core.signing_row(&SigningPreset {
            key: &self.key_id(),
            parts: parts.sign.len(),
            because,
            error: outcome.as_ref().err().map(String::as_str),
        });
        outcome.is_ok()
    }

    async fn preset_now(&self, name: &str, agent: &Path, parts: &Parts) -> Result<(), String> {
        let value = self.passphrase_value(name).await?;
        let hex = Zeroizing::new(hex::encode_upper(value.as_bytes()));
        for part in &parts.sign {
            let line = Zeroizing::new(format!("PRESET_PASSPHRASE {part} -1 {}", hex.as_str()));
            if line.len() > filter::LINE_MAX {
                return Err("the passphrase is too long for the agent's protocol".into());
            }
            let mut a = door::Agent::open(agent)
                .await
                .map_err(|e| format!("the agent did not answer: {e}"))?;
            match a.ask(line.as_bytes(), None::<&mut Vec<u8>>).await {
                Ok(door::Ended::Ok) => {}
                Ok(door::Ended::Err(words)) => {
                    return Err(format!(
                        "the agent refused the preset ({words}): it takes one only with \
                         allow-preset-passphrase in its gpg-agent.conf"
                    ))
                }
                Err(e) => return Err(format!("the agent did not answer: {e}")),
            }
        }
        Ok(())
    }

    /// The passphrase, waited for as a turn waits for its secrets; refused when it did not
    /// resolve, is too short for the scrubber to keep out of what Theseus shows, or is not one line.
    async fn passphrase_value(&self, name: &str) -> Result<Zeroizing<String>, String> {
        let board = self
            .secrets
            .as_ref()
            .ok_or_else(|| format!("no secrets board holds [secrets] {name}"))?;
        let value = match board.wait(name, crate::turn::SECRET_WAIT).await {
            Waited::Ready(s) => Zeroizing::new(s.expose().to_string()),
            Waited::Failed(why) => {
                return Err(format!(
                    "the passphrase, the [secrets] entry {name}, did not resolve ({why})"
                ))
            }
            Waited::Resolving => {
                return Err(format!(
                    "the passphrase, the [secrets] entry {name}, is still resolving"
                ))
            }
            Waited::Absent => {
                return Err(format!(
                    "the passphrase names [secrets] {name}, which is not configured"
                ))
            }
        };
        if !crate::scrub::protectable(&value) {
            return Err(format!(
                "the passphrase, the [secrets] entry {name}, is shorter than {} characters, too \
                 short for Theseus to keep out of what it shows, so it is not used",
                crate::scrub::MIN_VALUE
            ));
        }
        if value.contains(['\n', '\r', '\0']) {
            return Err(format!(
                "the passphrase, the [secrets] entry {name}, holds a line break, which ends a \
                 preset; it is not used"
            ));
        }
        Ok(value)
    }
}

/// A program run as a job would run it: `env` alone (the job's environment), no input, its output
/// read, under [`GPG_WAIT`], registered with the daemon's children before anything waits for it.
async fn run(program: &str, args: &[&str], env: &[(String, String)]) -> Result<String, String> {
    use theseus_kernel::children::{self, Kind};
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let child = children::spawn(Kind::Owned, || cmd.spawn(), tokio::process::Child::id)
        .map_err(|e| format!("{program} did not start: {e}"))?;
    match tokio::time::timeout(GPG_WAIT, child.wait_with_output()).await {
        Err(_) => Err(format!("{program} took over {GPG_WAIT:?}")),
        Ok(Err(e)) => Err(format!("{program} could not be waited for: {e}")),
        Ok(Ok(o)) if !o.status.success() => Err(format!("{program} exited {}", o.status)),
        Ok(Ok(o)) => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
    }
}

/// Whether `g` is a keygrip: 40 hex digits.
fn is_keygrip(g: &str) -> bool {
    g.len() == 40 && g.chars().all(|c| c.is_ascii_hexdigit())
}

/// The parts of the key whose primary fingerprint is `key`, from `gpg --with-colons --with-keygrip
/// --list-secret-keys`: each `sec` and `ssb` record's own usage (field 12, its lower-case letters)
/// and the keygrip on the `grp` line after it. None when that key is not listed.
pub fn parts_of(listing: &str, key: &str) -> Option<Parts> {
    let mut parts = Parts::default();
    let (mut in_key, mut primary_fpr, mut found) = (false, false, false);
    let mut usage: Option<String> = None;
    for line in listing.lines() {
        let f: Vec<&str> = line.split(':').collect();
        match f.first().copied() {
            Some("sec") => {
                in_key = false;
                primary_fpr = true;
                usage = f.get(11).map(|u| (*u).to_string());
            }
            Some("ssb") => usage = f.get(11).filter(|_| in_key).map(|u| (*u).to_string()),
            Some("fpr") if primary_fpr => {
                primary_fpr = false;
                in_key = f.get(9).is_some_and(|x| x.eq_ignore_ascii_case(key));
                found |= in_key;
                if !in_key {
                    usage = None;
                }
            }
            Some("grp") => {
                if let (true, Some(u), Some(g)) = (in_key, usage.take(), f.get(9)) {
                    if is_keygrip(g) {
                        let g = g.to_ascii_uppercase();
                        if u.contains('s') && !parts.sign.contains(&g) {
                            parts.sign.push(g.clone());
                        }
                        if !parts.all.contains(&g) {
                            parts.all.push(g);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    found.then_some(parts)
}

/// What the setup found: where a job's gpg finds its agent, its GnuPG home, the key's parts, and
/// every socket `gpgconf --list-dirs` lists.
struct Found {
    agent: PathBuf,
    home: PathBuf,
    parts: Parts,
    sockets: Vec<PathBuf>,
}

/// A path as `gpgconf --list-dirs` prints it, its `%XX` escapes (a colon, a percent sign) read back.
fn unescaped(s: &str) -> PathBuf {
    let b = s.trim().as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| {
            std::str::from_utf8(h)
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        });
        match (b[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

/// Ask gpg, with a job's environment, where the agent listens, where its home is, and what the
/// key's parts are.
async fn find(key: &str, env: &[(String, String)]) -> Result<Found, String> {
    let dirs = run("gpgconf", &["--list-dirs"], env).await?;
    let entry = |name: &str| {
        dirs.lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':').map(unescaped))
    };
    let (Some(agent), Some(home)) = (entry("agent-socket"), entry("homedir")) else {
        return Err(format!("gpgconf named no agent socket and home ({dirs:?})"));
    };
    if !agent.is_absolute() || !home.is_absolute() {
        return Err(format!(
            "gpgconf named no agent socket and home ({} and {})",
            agent.display(),
            home.display()
        ));
    }
    let listing = run(
        "gpg",
        &[
            "--batch",
            "--no-tty",
            "--with-colons",
            "--with-keygrip",
            "--list-secret-keys",
            key,
        ],
        env,
    )
    .await?;
    let parts = parts_of(&listing, key)
        .ok_or_else(|| format!("gpg lists no secret key whose fingerprint is {key}"))?;
    if parts.sign.is_empty() {
        return Err(format!("the key {key} has no part that may sign"));
    }
    let sockets = listed_sockets(&dirs);
    Ok(Found {
        agent,
        home,
        parts,
        sockets,
    })
}

/// Every socket `gpgconf --list-dirs`, asked for all of it, lists: its `*-socket` entries (the
/// agent's own four and dirmngr's, wherever this gpg puts them), absolute paths alone.
pub fn listed_sockets(dirs: &str) -> Vec<PathBuf> {
    dirs.lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(name, _)| name.ends_with("-socket"))
        .map(|(_, v)| unescaped(v))
        .filter(|p| p.is_absolute())
        .collect()
}

/// The sockets a `gpg-agent.conf` names for the agent (`extra-socket`, `browser-socket`, and any
/// other `*-socket` option), which no `gpgconf --list-dirs` reports (review r3's B3). A relative
/// name is the agent's, which runs from `/`.
pub fn configured_sockets(conf: &str) -> Vec<PathBuf> {
    conf.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(|c: char| c.is_ascii_whitespace()))
        .filter(|(name, _)| name.ends_with("-socket"))
        .map(|(_, v)| v.trim().trim_matches('"'))
        .filter(|v| !v.is_empty())
        .map(|v| Path::new("/").join(v))
        .collect()
}

/// The paths of the Unix sockets process `pid` holds (`/proc/<pid>/fd` read against
/// `/proc/net/unix`): an agent's own listening sockets, whatever named them (review r3's B3).
pub fn sockets_of(pid: u32) -> Vec<PathBuf> {
    let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return Vec::new();
    };
    let inodes: std::collections::HashSet<String> = fds
        .flatten()
        .filter_map(|e| std::fs::read_link(e.path()).ok())
        .filter_map(|l| {
            let l = l.to_str()?;
            Some(l.strip_prefix("socket:[")?.strip_suffix(']')?.to_string())
        })
        .collect();
    let table = std::fs::read_to_string("/proc/net/unix").unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for line in table.lines().skip(1) {
        // Num RefCount Protocol Flags Type St Inode Path
        let f: Vec<&str> = line.splitn(8, ' ').filter(|s| !s.is_empty()).collect();
        let (Some(inode), Some(path)) = (f.get(6), f.get(7)) else {
            continue;
        };
        let path = PathBuf::from(path.trim_end());
        if inodes.contains(*inode) && path.is_absolute() && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// What covers the sockets `sockets` for every job: none for a socket inside one of `private` (a
/// directory each job gets of its own, covered whole), the whole home `home` for one inside it, its
/// own name for any other; and the sockets of that last kind, in a directory every job shares,
/// where a cover of a name holds only while the socket is there (an agent that makes it again
/// unlinks the covered one) and so is no boundary: with one, there is no door and no preset.
pub fn socket_covers(
    sockets: &[PathBuf],
    home: &Path,
    private: &[PathBuf],
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut covers, mut shared) = (Vec::new(), Vec::new());
    for s in sockets {
        let cover = if private.iter().any(|p| s.starts_with(p) && s != p) {
            continue;
        } else if s.starts_with(home) {
            home.to_path_buf()
        } else {
            shared.push(s.clone());
            s.clone()
        };
        if !covers.contains(&cover) {
            covers.push(cover);
        }
    }
    (covers, shared)
}

/// The sockets of the agent of the GnuPG home `home` known before it runs, for the daemon's first
/// job: what `gpgconf --list-dirs` lists with the job environment `env`, and what the home's
/// `gpg-agent.conf` names.
fn sockets_before(home: &Path, env: &[(String, String)]) -> Vec<PathBuf> {
    let mut out = run_now("gpgconf", &["--list-dirs"], env)
        .map(|d| listed_sockets(&d))
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "signing: gpgconf's sockets");
            Vec::new()
        });
    if let Ok(conf) = std::fs::read_to_string(home.join("gpg-agent.conf")) {
        out.extend(configured_sockets(&conf));
    }
    out
}

/// [`run`], waited for here: at the daemon's start, before any job.
fn run_now(program: &str, args: &[&str], env: &[(String, String)]) -> Result<String, String> {
    use std::io::Read;
    use theseus_kernel::children::{self, Kind};
    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = children::spawn(Kind::Owned, || cmd.spawn(), |c| Some(c.id()))
        .map_err(|e| format!("{program} did not start: {e}"))?;
    let until = Instant::now() + GPG_WAIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} took over {GPG_WAIT:?}"));
            }
            Err(e) => return Err(format!("{program} could not be waited for: {e}")),
        }
    };
    if !status.success() {
        return Err(format!("{program} exited {status}"));
    }
    let mut out = String::new();
    if let Some(mut o) = child.stdout.take() {
        o.read_to_string(&mut out)
            .map_err(|e| format!("{program}'s output: {e}"))?;
    }
    Ok(out)
}

/// Make what [`home_covers`] covers of `home` that is a directory and not there yet, this user's
/// alone (0700) as gpg makes it: the whole home where it is covered whole (`runtime` false), the
/// home and its key files' directory otherwise. A cover of a path not there when a child starts
/// holds nothing, and the path, made later, would show in that child (review r3's B2); so these are
/// made before a child starts. What this user cannot make, this user's agent cannot make either.
pub fn make_covered_dirs(home: &Path, runtime: bool) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    let dirs = if runtime {
        vec![home.to_path_buf(), home.join(KEYS)]
    } else {
        vec![home.to_path_buf()]
    };
    for d in dirs {
        if std::fs::symlink_metadata(&d).is_ok() {
            continue;
        }
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&d)
            .map_err(|e| format!("{}: {e}", d.display()))?;
    }
    Ok(())
}

/// [`make_covered_dirs`] for the GnuPG home `env` names, where gpg would put the agent's sockets
/// on this host.
pub fn make_env_dirs(env: &[(String, String)]) {
    if let Some(h) = gnupg_home(env) {
        if let Err(e) = make_covered_dirs(&h, runtime_dir_usable()) {
            tracing::warn!(error = %e, "signing: a covered GnuPG directory");
        }
    }
}

/// The agent's key files, in its GnuPG home.
const KEYS: &str = "private-keys-v1.d";

/// The agent's sockets, as gpg names them in the directory it puts them in.
const AGENT_SOCKETS: [&str; 4] = [
    "S.gpg-agent",
    "S.gpg-agent.extra",
    "S.gpg-agent.browser",
    "S.gpg-agent.ssh",
];

/// What the mask covers from the daemon's first job on when `[signing]` names a key, before the
/// door's setup has asked gpg anything (review r1's B1: a job started before the setup kept its
/// view of all of it): the door's own directory, made now so its cover holds from the start, and
/// what [`env_covers`] names for the daemon's job environment. Each child's own environment adds its
/// own home's (`Sandbox::mask_for`), and the setup what gpg itself names (`open_door`).
pub fn covers_from_the_start(state: &Path, env: &[(String, String)]) -> Vec<PathBuf> {
    let dir = state.join(DIR);
    if let Err(e) = make_dir(&dir) {
        tracing::warn!(error = %e, "signing door: its directory");
    }
    let mut out = vec![dir];
    out.extend(env_covers(env));
    out
}

/// [`covers_from_the_start`] given to `sandbox`, and every child's own GnuPG home covered from now
/// on (`Sandbox::cover_gnupg_homes`), when `[signing]` names a key; nothing otherwise.
pub(crate) fn cover_from_the_start(
    cfg: &crate::Config,
    env: &[(String, String)],
    sandbox: &crate::sandbox::Sandbox,
) {
    if cfg.signing.key.is_none() {
        return;
    }
    make_env_dirs(env);
    for p in covers_from_the_start(&cfg.state_dir(), env) {
        sandbox.hide(p);
    }
    if let Some(home) = gnupg_home(env) {
        let private = crate::sandbox::private_dirs();
        let (covers, _) = socket_covers(&sockets_before(&home, env), &home, &private);
        for p in covers {
            sandbox.hide(p);
        }
    }
    sandbox.cover_gnupg_homes();
}

/// The GnuPG home an environment names: `GNUPGHOME`, else `$HOME/.gnupg`; absolute paths alone.
fn gnupg_home(env: &[(String, String)]) -> Option<PathBuf> {
    let var = |k: &str| {
        env.iter()
            .rev()
            .find(|(n, _)| n == k)
            .map(|(_, v)| PathBuf::from(v))
            .filter(|p| p.is_absolute())
    };
    var("GNUPGHOME").or_else(|| var("HOME").map(|h| h.join(".gnupg")))
}

/// What is covered of the GnuPG home `env` names ([`home_covers`]), where gpg would put the agent's
/// sockets on this host ([`runtime_dir_usable`]).
pub fn env_covers(env: &[(String, String)]) -> Vec<PathBuf> {
    gnupg_home(env)
        .map(|h| home_covers(&h, runtime_dir_usable()))
        .unwrap_or_default()
}

/// What is covered of the GnuPG home `home`: the agent's key files and the sockets it keeps there,
/// none of which a job's gpg needs (the agent does every secret-key operation); or, where gpg keeps
/// the agent's sockets in the home itself (`runtime` false: no usable runtime directory), the whole
/// home, since a socket the agent makes there after a job has started would be outside a cover of
/// its name (review r2's B2). A job's gpg is then of no use, and there is no door either.
pub fn home_covers(home: &Path, runtime: bool) -> Vec<PathBuf> {
    if !runtime {
        return vec![home.to_path_buf()];
    }
    let mut out = vec![home.join(KEYS)];
    out.extend(AGENT_SOCKETS.iter().map(|s| home.join(s)));
    out
}

/// Whether gpg puts this user's agent sockets in `/run/user/<uid>`, a directory every masked child
/// gets of its own (`sandbox::private_dirs`): gpg's own test, a directory this user owns that no one
/// else may enter. Where it does not, gpg keeps them in its home.
fn runtime_dir_usable() -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // SAFETY: geteuid cannot fail.
    let uid = unsafe { libc::geteuid() };
    std::fs::metadata(format!("/run/user/{uid}"))
        .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.permissions().mode() & 0o077 == 0)
}

/// How many job wrappers of this daemon's spool run that started before `since`, when the runtime
/// was built: jobs a restart left running (an exec onto a new image included, which keeps the pid),
/// each with the view of the agent the build that started it gave it, or none (review r2's B1).
/// The daemon presets nothing while one runs.
fn jobs_from_before(spool: Option<&Path>, since: Option<u64>) -> usize {
    let (Some(spool), Some(since)) = (spool, since) else {
        return 0;
    };
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return 0;
    };
    rd.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&pid| started(pid).is_some_and(|s| s < since))
        .filter(|&pid| {
            std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| wrapper_of(&c, spool))
        })
        .count()
}

/// Whether `cmdline` (NUL-separated, as `/proc` gives it) is a job wrapper's whose `--spool`, among
/// the wrapper's own arguments (those before `--`), is `spool`.
pub fn wrapper_of(cmdline: &[u8], spool: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    use theseus_kernel::job::{job_in_cmdline, WrapperIdentity};
    if !matches!(job_in_cmdline(cmdline), WrapperIdentity::Job(_)) {
        return false;
    }
    let whole = cmdline.strip_suffix(&[0]).unwrap_or(cmdline);
    let own: Vec<&[u8]> = whole
        .split(|&b| b == 0)
        .take_while(|a| *a != b"--")
        .collect();
    own.windows(2)
        .any(|w| w[0] == b"--spool" && Path::new(std::ffi::OsStr::from_bytes(w[1])) == spool)
}

/// Now, in clock ticks since boot, as `/proc/<pid>/stat` counts a process's start.
fn now_ticks() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/uptime").ok()?;
    let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
    // SAFETY: sysconf has no preconditions.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    (hz > 0).then_some((secs * hz as f64) as u64)
}

/// When `pid` started, in clock ticks since boot (`/proc/<pid>/stat`'s 22nd field).
fn started(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    text.get(text.rfind(')')? + 1..)?
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

/// The agent's own answer to where it listens: its pid (`GETINFO pid`), then the sockets that
/// process holds ([`sockets_of`]); refused when its main socket, `agent`, is not among them.
async fn agent_sockets(agent: &Path) -> Result<Vec<PathBuf>, String> {
    let mut a = door::Agent::open(agent)
        .await
        .map_err(|e| format!("the agent did not answer: {e}"))?;
    let mut lines: Vec<u8> = Vec::new();
    let ended = a
        .ask(b"GETINFO pid", Some(&mut lines))
        .await
        .map_err(|e| format!("the agent did not answer: {e}"))?;
    let pid = String::from_utf8_lossy(&lines)
        .lines()
        .find_map(|l| l.strip_prefix("D ")?.trim().parse::<u32>().ok());
    let (door::Ended::Ok, Some(pid)) = (ended, pid) else {
        return Err("the agent did not say its pid".into());
    };
    let found = sockets_of(pid);
    if !found.iter().any(|s| s == agent) {
        return Err(format!(
            "the agent's sockets could not be read (pid {pid} holds no {})",
            agent.display()
        ));
    }
    Ok(found)
}

/// The door's directory, this user's alone (0700), made when it is not there; refused when what is
/// there is a link or not a directory.
fn make_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::symlink_metadata(dir) {
        Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
            return Err(format!(
                "{} is not a directory of its own (a link, or something else): it is left alone, \
                 and there is no door",
                dir.display()
            ))
        }
        Ok(_) => {}
        Err(_) => std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?,
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("{}: {e}", dir.display()))
}

/// The door's socket as bound: its directory and path, the socket file's device and inode (what a
/// child checks before it binds it), and the listener.
struct Bound {
    dir: PathBuf,
    sock: PathBuf,
    dev: u64,
    ino: u64,
    listener: tokio::net::UnixListener,
}

/// The door's socket, bound at `<state>/signing/door.sock`: its directory this user's alone (0700,
/// never through a link), and a socket an earlier run left there removed first.
fn bind(state: &Path) -> Result<Bound, String> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let dir = state.join(DIR);
    let sock = dir.join(SOCKET);
    theseus_store::blocking(|| -> Result<(), String> {
        make_dir(&dir)?;
        match std::fs::symlink_metadata(&sock) {
            Ok(m) if m.file_type().is_socket() => {
                std::fs::remove_file(&sock).map_err(|e| format!("{}: {e}", sock.display()))
            }
            Ok(_) => Err(format!(
                "{} is there and is not a socket: it is left alone, and there is no door",
                sock.display()
            )),
            Err(_) => Ok(()),
        }
    })?;
    let listener = tokio::net::UnixListener::bind(&sock)
        .map_err(|e| format!("the door's socket {}: {e}", sock.display()))?;
    let m = std::fs::symlink_metadata(&sock)
        .ok()
        .filter(|m| m.file_type().is_socket())
        .ok_or_else(|| {
            format!(
                "the door's socket {} is not there once bound",
                sock.display()
            )
        })?;
    Ok(Bound {
        dir,
        sock,
        dev: m.dev(),
        ino: m.ino(),
        listener,
    })
}

/// The door's desk: the core, a job's environment, the agent's socket and the key's parts.
struct Desk {
    core: Arc<crate::Core>,
    env: Vec<(String, String)>,
    agent: PathBuf,
    parts: Parts,
}

impl door::Desk for Desk {
    fn unlock<'a>(&'a self, part: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let signing = &self.core.tools.signing;
            if signing.passphrase.is_none() {
                return;
            }
            let cached = match door::Agent::open(&self.agent).await {
                Ok(mut a) => a.cached(part).await.unwrap_or(false),
                Err(_) => false,
            };
            if !cached {
                signing
                    .preset(&self.core, &self.agent, &self.parts, "locked")
                    .await;
            }
        })
    }

    fn launch(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Err(e) = run("gpgconf", &["--launch", "gpg-agent"], &self.env).await {
                tracing::warn!(error = %e, "signing door: gpg-agent could not be started");
            }
        })
    }

    fn signed(&self, part: &str, pid: Option<u32>, error: Option<&str>) {
        self.core.signing_row(&SigningSigned {
            key: &self.core.tools.signing.key_id(),
            part,
            pid,
            error,
        });
    }

    fn refused(&self, request: &str, pid: Option<u32>) {
        self.core.signing_row(&SigningRefused { request, pid });
    }
}

impl crate::Core {
    /// After serving: the signing door set up in the background, when `[signing] key` is set.
    pub fn signing_after_serving(self: &Arc<Self>) {
        if self.tools.signing.key.is_none() {
            return;
        }
        let core = self.clone();
        let env = self.tools.job_base_env();
        let private = crate::sandbox::private_dirs();
        tokio::spawn(async move { core.set_up_signing(env, private).await });
    }

    /// A signing fact's row, written now, unless the stop's last checkpoint is written
    /// (`ledger_unless_closed`): a door's rows come at any time, a stop's included.
    pub(crate) fn signing_row<F: crate::fact::Fact>(&self, f: &F) {
        if let Some(kind) = F::KIND {
            self.ledger_unless_closed(&crate::ledger::LedgerRow::new(kind, None, None, f.row()));
        }
    }

    /// Find the agent and the key as a job with the environment `env` would, bind the door, give
    /// it to the mask when the agent's socket is inside one of `private` (the directories a job gets
    /// of its own), say so, and preset. With no door, nothing is preset: an agent a job could reach
    /// is never unlocked by the daemon (review r1's B2).
    pub(crate) async fn set_up_signing(
        self: Arc<Self>,
        env: Vec<(String, String)>,
        private: Vec<PathBuf>,
    ) {
        let Some(key) = self.tools.signing.key.clone() else {
            return;
        };
        let phase = self.startup_log.begin("signing", true, Instant::now());
        let key_id = self.tools.signing.key_id();
        let set = self.open_door(&key, &env, &private).await;
        let (door, at, parts, why) = match &set {
            Ok((found, None)) => (
                true,
                Some(found.agent.display().to_string()),
                found.parts.sign.len(),
                None,
            ),
            Ok((found, Some(why))) => (
                false,
                Some(found.agent.display().to_string()),
                found.parts.sign.len(),
                Some(why.clone()),
            ),
            Err(why) => (false, None, 0, Some(why.clone())),
        };
        if let Some(w) = &why {
            tracing::warn!(why = %w, "signing door: masked jobs get no door");
        }
        self.startup_log.end(
            phase,
            json!({"key": key_id, "door": door, "at": at, "signing_parts": parts, "why": why}),
        );
        self.signing_row(&SigningReady {
            key: &key_id,
            door,
            at: at.as_deref(),
            signing_parts: parts,
            why: why.as_deref(),
        });
        if let Ok((found, None)) = set {
            self.tools
                .signing
                .preset(&self, &found.agent, &found.parts, "start")
                .await;
        }
    }

    /// What `find` found, and the door bound and given to the mask; with why the mask got no door
    /// when the agent's socket is not inside one of `private`. Either way the agent's key files are
    /// covered for every job from here on, and with no door so are its sockets (review r1's B2).
    async fn open_door(
        self: &Arc<Self>,
        key: &str,
        env: &[(String, String)],
        private: &[PathBuf],
    ) -> Result<(Found, Option<String>), String> {
        let found = find(key, env).await?;
        // The agent's own key files: a job's gpg never needs them (the agent does every secret-key
        // operation), and a job that read one would carry the key, if protected, into a turn.
        if let Err(e) = make_covered_dirs(&found.home, true) {
            tracing::warn!(error = %e, "signing: a covered GnuPG directory");
        }
        self.tools.sandbox.hide(found.home.join(KEYS));
        // Every socket the agent has, by what gpgconf lists, what its gpg-agent.conf names and
        // where the running agent itself listens, not the names gpg uses by default (review r3's
        // B3). One whose listening could not be read leaves every listed socket covered, no door.
        let mut sockets = vec![found.agent.clone()];
        sockets.extend(found.sockets.iter().cloned());
        if let Ok(conf) = std::fs::read_to_string(found.home.join("gpg-agent.conf")) {
            sockets.extend(configured_sockets(&conf));
        }
        let heard = agent_sockets(&found.agent).await;
        if let Ok(own) = &heard {
            sockets.extend(own.iter().cloned());
        }
        let (covers, shared) = socket_covers(&sockets, &found.home, private);
        for c in covers {
            self.tools.sandbox.hide(c);
        }
        let inside = private
            .iter()
            .any(|p| found.agent.starts_with(p) && found.agent != *p);
        let why = if !inside {
            Some(format!(
                "gpg's agent socket {} is not inside a directory a job gets of its own",
                found.agent.display()
            ))
        } else if !shared.is_empty() {
            Some(format!(
                "the agent also listens at {}, in a directory every job shares",
                shared
                    .iter()
                    .map(|s| s.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        } else {
            heard.err()
        };
        if let Some(why) = why {
            let why = format!(
                "{why}: so there is no door, the agent's sockets are covered for every job, and \
                 nothing is preset"
            );
            return Ok((found, Some(why)));
        }
        let Bound {
            dir,
            sock,
            dev,
            ino,
            listener,
        } = bind(&self.cfg.state_dir())?;
        let desk = Arc::new(Desk {
            core: self.clone(),
            env: env.to_vec(),
            agent: found.agent.clone(),
            parts: found.parts.clone(),
        });
        let served = Arc::new(door::Door {
            agent: found.agent.clone(),
            parts: found.parts.clone(),
            desk,
        });
        tokio::spawn(door::serve(served, listener));
        self.tools.sandbox.open_door(
            theseus_kernel::mask::MaskDoor {
                from: sock,
                at: found.agent.clone(),
                dev,
                ino,
            },
            dir,
        );
        Ok((found, None))
    }
}

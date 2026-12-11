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
    /// Those of `sign` the agent holds, each with a key file in the home it reads (field 15 of the
    /// record is not `#`: `+` a key of its own, a card's serial number a card's stub). Not one
    /// whose secret is kept elsewhere (`sec#`, the offline primary): no home holds a file for it.
    pub held: Vec<String>,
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
    /// The agent the setup vetted, when it gave a door: the only one the daemon presets into.
    vetted: std::sync::Mutex<Option<Vetted>>,
}

impl Signing {
    pub fn new(cfg: &crate::Config, secrets: Arc<SecretBoard>) -> Self {
        Self {
            key: cfg.signing.key.as_ref().map(|k| k.to_ascii_uppercase()),
            passphrase: cfg.signing.passphrase.clone(),
            secrets: Some(secrets),
            presetting: tokio::sync::Mutex::default(),
            since: now_ticks(),
            vetted: std::sync::Mutex::default(),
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

    /// The preset, on one connection to the agent at `agent`, and only when the agent that answers
    /// on it is the one the setup vetted ([`Vetted::check`], by the pid it says on that very
    /// connection): the final read's B1.
    async fn preset_now(&self, name: &str, agent: &Path, parts: &Parts) -> Result<(), String> {
        let mut a = door::Agent::open(agent)
            .await
            .map_err(|e| format!("the agent did not answer: {e}"))?;
        let pid = a
            .pid()
            .await
            .map_err(|e| format!("the agent did not answer: {e}"))?
            .ok_or("the agent did not say its pid")?;
        let vetted = self
            .vetted
            .lock()
            .unwrap()
            .clone()
            .ok_or("no agent was vetted when the door was set up")?;
        let checked = theseus_store::blocking(move || {
            let mut v = vetted;
            v.check(pid).map(|()| v)
        })?;
        *self.vetted.lock().unwrap() = Some(checked);
        let value = self.passphrase_value(name).await?;
        let hex = Zeroizing::new(hex::encode_upper(value.as_bytes()));
        for part in &parts.sign {
            let line = Zeroizing::new(format!("PRESET_PASSPHRASE {part} -1 {}", hex.as_str()));
            if line.len() > filter::LINE_MAX {
                return Err("the passphrase is too long for the agent's protocol".into());
            }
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
/// and whether the agent holds it (field 15), and the keygrip on the `grp` line after it. None
/// when that key is not listed.
pub fn parts_of(listing: &str, key: &str) -> Option<Parts> {
    let mut parts = Parts::default();
    let (mut in_key, mut primary_fpr, mut found) = (false, false, false);
    let mut usage: Option<String> = None;
    let mut held = false;
    for line in listing.lines() {
        let f: Vec<&str> = line.split(':').collect();
        match f.first().copied() {
            Some("sec") => {
                in_key = false;
                primary_fpr = true;
                usage = f.get(11).map(|u| (*u).to_string());
                held = f.get(14) != Some(&"#");
            }
            Some("ssb") => {
                usage = f.get(11).filter(|_| in_key).map(|u| (*u).to_string());
                held = f.get(14) != Some(&"#");
            }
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
                            if held {
                                parts.held.push(g.clone());
                            }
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

/// A path as gpg-agent reads one of its options' values: a leading `~` (alone, or before a `/`)
/// is the user's home `home`, put in front of the rest as written, as gnupg's `make_filename`
/// expands it (the final read's B2: joined onto `/` it named a place that is not there; and review
/// l9fix r1's B3: `~//d/x` is `$HOME//d/x`, never `/d/x`, which a path join would make of it).
/// Anything still not absolute (a relative name, `~` with no home given, `~user`) is unknown: where
/// the agent puts it depends on its working directory, or on its own `HOME`. The error says so; the
/// caller then gives no door. The door asks with no home at all (`open_door`): the agent reads `~`
/// as its own `HOME`, which its `/proc/<pid>/environ`, closed to its own user, does not show.
pub fn agent_path(value: &std::ffi::OsStr, home: Option<&Path>) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStrExt;
    let b = value.as_bytes();
    let tilde = b.first() == Some(&b'~') && matches!(b.get(1), None | Some(b'/'));
    let path = match (tilde, home) {
        (true, Some(h)) => {
            let mut s = h.as_os_str().to_os_string();
            s.push(std::ffi::OsStr::from_bytes(&b[1..]));
            PathBuf::from(s)
        }
        _ => PathBuf::from(value),
    };
    if path.is_absolute() {
        Ok(path)
    } else if tilde {
        Err(format!(
            "gpg-agent names {}, which begins with a ~ the agent reads as its own HOME, and that \
             HOME cannot be known from outside it: where it is cannot be known",
            Path::new(value).display()
        ))
    } else {
        Err(format!(
            "gpg-agent names {}, which is not an absolute path: where it is cannot be known",
            Path::new(value).display()
        ))
    }
}

/// The user's home, as the environment `env` names it, when absolute: what gpg-agent reads a
/// leading `~` as ([`agent_path`]).
fn env_home(env: &[(String, String)]) -> Option<PathBuf> {
    env.iter()
        .rev()
        .find(|(n, _)| n == "HOME")
        .map(|(_, v)| PathBuf::from(v))
        .filter(|p| p.is_absolute())
}

/// The sockets a `gpg-agent.conf` names for the agent (`extra-socket`, `browser-socket`, and any
/// other `*-socket` option), which no `gpgconf --list-dirs` reports (review r3's B3), each read as
/// [`agent_path`] reads it with the user's home `home`: an error for one whose place is unknown.
pub fn configured_sockets(conf: &str, home: Option<&Path>) -> Vec<Result<PathBuf, String>> {
    conf.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(|c: char| c.is_ascii_whitespace()))
        .filter(|(name, _)| name.ends_with("-socket"))
        .map(|(_, v)| v.trim().trim_matches('"'))
        .filter(|v| !v.is_empty())
        .map(|v| agent_path(std::ffi::OsStr::new(v), home))
        .collect()
}

/// What an agent's command line (`/proc/<pid>/cmdline`, NUL-separated) names: every
/// `--*-socket` option's value, and its `--options` and `--homedir`, as `--opt value` or
/// `--opt=value`, each read as [`agent_path`] reads it with the user's home `home`.
struct CommandLine {
    sockets: Vec<Result<PathBuf, String>>,
    options: Option<Result<PathBuf, String>>,
    homedir: Option<Result<PathBuf, String>>,
}

fn command_line(cmdline: &[u8], home: Option<&Path>) -> CommandLine {
    use std::os::unix::ffi::OsStrExt;
    let args: Vec<&[u8]> = cmdline
        .strip_suffix(&[0])
        .unwrap_or(cmdline)
        .split(|&b| b == 0)
        .collect();
    let path = |v: &[u8]| agent_path(std::ffi::OsStr::from_bytes(v), home);
    let mut line = CommandLine {
        sockets: Vec::new(),
        options: None,
        homedir: None,
    };
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        i += 1;
        let Some(opt) = a.strip_prefix(b"--") else {
            continue;
        };
        let (name, value) = match opt.iter().position(|&b| b == b'=') {
            Some(at) => (&opt[..at], Some(&opt[at + 1..])),
            None => (opt, None),
        };
        // `--use-standard-socket` and its `--no-` form are switches, not sockets.
        let switch = name.ends_with(b"use-standard-socket");
        let wants =
            (name.ends_with(b"-socket") && !switch) || name == b"options" || name == b"homedir";
        if !wants {
            continue;
        }
        let value = match value {
            Some(v) => v,
            None if i < args.len() => {
                i += 1;
                args[i - 1]
            }
            None => continue,
        };
        match name {
            b"options" => line.options = Some(path(value)),
            b"homedir" => line.homedir = Some(path(value)),
            _ => line.sockets.push(path(value)),
        }
    }
    line
}

/// The sockets an agent's command line names ([`command_line`]), and what the options file it
/// names (`--options`), else its `--homedir`'s `gpg-agent.conf`, names (review r4's B4: a running
/// agent's `/proc/<pid>/fd` is closed to its own user, its command line is not); each read with
/// the user's home `home` ([`agent_path`]), an error for one whose place is unknown, an options
/// file or home whose place is unknown included.
pub fn command_line_sockets(cmdline: &[u8], home: Option<&Path>) -> Vec<Result<PathBuf, String>> {
    let line = command_line(cmdline, home);
    let mut out = line.sockets;
    let conf = match (line.options, line.homedir) {
        (Some(o), _) => Some(o),
        (None, Some(h)) => Some(h.map(|h| h.join("gpg-agent.conf"))),
        (None, None) => None,
    };
    match conf {
        Some(Ok(c)) => {
            if let Ok(text) = std::fs::read_to_string(c) {
                out.extend(configured_sockets(&text, home));
            }
        }
        Some(Err(e)) => out.push(Err(e)),
        None => {}
    }
    out
}

/// `p` as the kernel will find it: the longest part of it that is there, its links and `..` read
/// through (`canonicalize`), then the rest, which is not there, read as written (review r4's B3: a
/// path is judged by where it leads, not how it is spelled).
pub fn resolved(p: &Path) -> PathBuf {
    use std::path::Component;
    let parts: Vec<Component> = p.components().collect();
    for k in (1..=parts.len()).rev() {
        let head: PathBuf = parts[..k].iter().collect();
        let Ok(mut out) = std::fs::canonicalize(&head) else {
            continue;
        };
        for c in &parts[k..] {
            match c {
                Component::ParentDir => {
                    out.pop();
                }
                Component::Normal(n) => out.push(n),
                _ => {}
            }
        }
        return out;
    }
    p.to_path_buf()
}

/// Where `p` leads when its last part is a link, followed (at most 40 deep) even when what it
/// names is not there yet.
fn followed(p: &Path) -> PathBuf {
    let mut p = p.to_path_buf();
    for _ in 0..40 {
        let Ok(to) = std::fs::read_link(&p) else {
            break;
        };
        p = match p.parent() {
            Some(dir) if to.is_relative() => dir.join(to),
            _ => to,
        };
    }
    p
}

/// Whether `p` leads inside one of `covers` (each read through as [`resolved`]).
fn under(p: &Path, covers: &[PathBuf]) -> bool {
    let p = resolved(p);
    covers.iter().any(|c| p.starts_with(resolved(c)))
}

/// What covers the directory `target` from a child's first moment: `target` itself once it is a
/// directory, made this user's alone (0700, as gpg makes it) when it is not there, and, where it is
/// a link, the directory the link leads to made, so that the cover the kernel reads through the
/// link holds that directory itself and no later one appears in its place (review r3's B2, review
/// r4's B1). Nothing is made inside what `covered` already covers. Where it cannot be made, the
/// nearest directory above it that is there, so a cover still holds; `/` is never that (only root
/// makes a directory there).
pub fn settle_dir(target: &Path, covered: &[PathBuf]) -> PathBuf {
    use std::os::unix::fs::DirBuilderExt;
    let to = followed(target);
    if std::fs::metadata(target).is_ok() || under(&to, covered) {
        return target.to_path_buf();
    }
    let made = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(resolved(&to));
    if made.is_ok() && std::fs::metadata(target).is_ok_and(|m| m.is_dir()) {
        return target.to_path_buf();
    }
    let mut up = target.parent();
    while let Some(a) = up {
        if a.parent().is_none() {
            break;
        }
        if std::fs::metadata(a).is_ok_and(|m| m.is_dir()) {
            tracing::warn!(dir = %target.display(), cover = %a.display(),
                "signing: a covered directory could not be made; the one above it is covered");
            return a.to_path_buf();
        }
        up = a.parent();
    }
    target.to_path_buf()
}

/// What covers the agent's sockets `sockets` for every job: nothing for a socket inside one of
/// `private` (a directory each job gets of its own); the whole GnuPG home `home` for one inside it;
/// for any other, the directory it is in, made 0700 first when it is not there ([`settle_dir`]).
/// Never the socket's own name: such a cover holds only while that socket is there, and an agent
/// that makes it again unlinks the covered one (review r4's B2). Each is judged by where its
/// directory leads ([`resolved`]), not how its name is spelled (review r4's B3). A directory every
/// job needs that holds such a socket is covered all the same: the agent's sockets go in the
/// runtime directory or the GnuPG home.
pub fn socket_covers(sockets: &[PathBuf], home: &Path, private: &[PathBuf]) -> Vec<PathBuf> {
    let home_r = resolved(home);
    let private_r: Vec<PathBuf> = private.iter().map(|p| resolved(p)).collect();
    let mut covers = Vec::new();
    for s in sockets {
        let Some(dir) = s.parent() else {
            continue;
        };
        let dir = resolved(dir);
        let cover = if private_r.iter().any(|p| dir.starts_with(p)) {
            continue;
        } else if dir.starts_with(&home_r) {
            settle_dir(home, &[])
        } else if dir.parent().is_none() {
            s.clone()
        } else {
            settle_dir(&dir, &[])
        };
        if !covers.contains(&cover) {
            covers.push(cover);
        }
    }
    covers
}

/// The sockets of the agent of the GnuPG home `home` known before any job, at the daemon's start:
/// what `gpgconf --list-dirs` lists with the job environment `env`, what the home's
/// `gpg-agent.conf` names, and, when an agent already runs at gpgconf's agent socket, what its own
/// command line names ([`command_line_sockets`]); with that command line, whose `--homedir` and
/// `--options` the caller holds in place ([`pin_agent`]).
fn sockets_before(home: &Path, env: &[(String, String)]) -> (Vec<PathBuf>, Option<Vec<u8>>) {
    let dirs = run_now("gpgconf", &["--list-dirs"], env).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "signing: gpgconf's sockets");
        String::new()
    });
    let user = env_home(env);
    let mut named = Vec::new();
    if let Ok(conf) = std::fs::read_to_string(home.join("gpg-agent.conf")) {
        named.extend(configured_sockets(&conf, user.as_deref()));
    }
    let agent = dirs
        .lines()
        .find_map(|l| l.strip_prefix("agent-socket:").map(unescaped));
    let mut cmdline = None;
    if let Some(pid) = agent.as_deref().and_then(agent_pid_now) {
        match std::fs::read(format!("/proc/{pid}/cmdline")) {
            Ok(c) => {
                named.extend(command_line_sockets(&c, user.as_deref()));
                cmdline = Some(c);
            }
            Err(e) => tracing::warn!(error = %e, pid, "signing: the running agent's command line"),
        }
    }
    let mut out = listed_sockets(&dirs);
    for s in named {
        match s {
            Ok(p) => out.push(p),
            // Nothing can cover it; the setup then gives no door, and presets nothing.
            Err(why) => {
                tracing::warn!(why = %why, "signing: an agent socket whose place is unknown")
            }
        }
    }
    (out, cmdline)
}

/// The pid of the agent listening at `agent`, asked (`GETINFO pid`) on a connection of the
/// daemon's own, at its start; none when no agent answers there.
fn agent_pid_now(agent: &Path) -> Option<u32> {
    use std::io::{BufRead, Write};
    let s = std::os::unix::net::UnixStream::connect(agent).ok()?;
    let wait = Some(std::time::Duration::from_secs(2));
    s.set_read_timeout(wait).ok()?;
    s.set_write_timeout(wait).ok()?;
    let mut r = std::io::BufReader::new(s.try_clone().ok()?);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    if !line.starts_with("OK") {
        return None;
    }
    (&s).write_all(b"GETINFO pid\nBYE\n").ok()?;
    let mut pid = None;
    for _ in 0..8 {
        line.clear();
        if r.read_line(&mut line).ok()? == 0 {
            break;
        }
        if let Some(p) = line.strip_prefix("D ") {
            pid = p.trim().parse().ok();
        }
        if line.starts_with("OK") || line.starts_with("ERR") {
            break;
        }
    }
    pid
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

/// The agent's key files, in its GnuPG home.
const KEYS: &str = "private-keys-v1.d";

/// The agent's sockets, as gpg names them in the directory it puts them in.
const AGENT_SOCKETS: [&str; 4] = [
    "S.gpg-agent",
    "S.gpg-agent.extra",
    "S.gpg-agent.browser",
    "S.gpg-agent.ssh",
];

/// The files of a GnuPG home the agent, the programs it starts (scdaemon) or an unmasked gpg read
/// their configuration from, or run (`scd-event`): a job that wrote one could have a program of
/// its own run outside the mask (a `pinentry-program`, an `scdaemon-program`, a `pcsc-driver`), or
/// the agent listen where no cover is (an `extra-socket`). The final read's B1: each is held in
/// place for every masked child, read-only ([`agent_pins`]).
pub const AGENT_FILES: [&str; 9] = [
    "gpg-agent.conf",
    "common.conf",
    "scdaemon.conf",
    "sshcontrol",
    "trustlist.txt",
    "gpg.conf",
    "dirmngr.conf",
    "gpgsm.conf",
    "scd-event",
];

/// What a file of [`AGENT_FILES`] that is not there is made with ([`agent_pins`]): a comment where
/// the file takes one, so the owner sees why it is there; `trustlist.txt` keeps gpg-agent's
/// system-wide list, as no file would; `scd-event` stays empty and is not executable.
fn placeholder(name: &str) -> &'static str {
    match name {
        "scd-event" => "",
        "trustlist.txt" => {
            "# Made by Theseus (issue 79) so that no masked job can make it.\ninclude-default\n"
        }
        _ => "# Made by Theseus (issue 79) so that no masked job can make it.\n",
    }
}

/// Whether this user may make and rename entries in `dir`.
fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: a NUL-ended path.
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

/// The first link on the way to `p` (`p` itself included) that this user could replace (the
/// directory it is in is writable to it): a pin holds what a link leads to, not the link, so a job
/// could point the link elsewhere. None when there is none.
pub fn replaceable_link(p: &Path) -> Option<PathBuf> {
    let mut at = PathBuf::new();
    for part in p.components() {
        at.push(part);
        let is_link = std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink());
        if is_link && at.parent().is_some_and(writable) {
            return Some(at);
        }
    }
    None
}

/// What is held in place for every masked child of gpg-agent's GnuPG home `home` (the final read's
/// B1): each of [`AGENT_FILES`], made first when it is not there (this user's alone, 0600, never
/// through a link: a pin of a file not there holds nothing), so no job can write one or put
/// another in its place; the home itself, so no job can move it away and put another in its place;
/// and every directory above it that this user could rename, for the same reason. Nothing is made
/// when the home is not a directory.
pub fn agent_pins(home: &Path) -> Vec<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut out = movable_above(home);
    out.push(home.to_path_buf());
    let home_is_dir = std::fs::symlink_metadata(home).is_ok_and(|m| m.is_dir())
        || std::fs::metadata(home).is_ok_and(|m| m.is_dir());
    for name in AGENT_FILES {
        let f = home.join(name);
        if home_is_dir && std::fs::symlink_metadata(&f).is_err() {
            let made = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&f)
                .and_then(|mut w| w.write_all(placeholder(name).as_bytes()));
            if let Err(e) = made {
                tracing::warn!(error = %e, file = %f.display(),
                    "signing: an agent file could not be made, so it cannot be held in place");
            }
        }
        out.push(f);
    }
    out
}

/// Every directory above `p` this user could rename (the one it is in is writable to it), the
/// highest first: each is held in place with `p`, so no job can move it away and put another there.
fn movable_above(p: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = p
        .ancestors()
        .skip(1)
        .filter(|a| a.parent().is_some_and(writable))
        .map(Path::to_path_buf)
        .collect();
    out.reverse();
    out
}

/// Why the agent whose command line is `cmdline` reads a configuration the pins cannot hold for
/// certain, its GnuPG home as gpg names it `home` (review l9fix r1's B1 and B2); None when they
/// can. A configuration is held only when the agent reads it from that home: its `--homedir`, if
/// any, is that home; its `--options`, if any, is that home's `gpg-agent.conf` (one elsewhere, or
/// reached through a link, a job could swap, HUP the agent, and swap back); and no file it reads
/// has a second hard link (a job could write the file through it: a pin holds a path, not the
/// file). Each read with no home for a leading `~` (the agent's own `HOME` is not known).
pub fn unheld_layout(cmdline: &[u8], home: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let line = command_line(cmdline, None);
    let home_now = resolved(home);
    match line.homedir {
        Some(Err(e)) => return Some(e),
        Some(Ok(h)) if resolved(&h) != home_now || replaceable_link(&h).is_some() => {
            return Some(format!(
                "the agent's --homedir {} is not the GnuPG home gpg names, {}, whose files are \
                 held in place",
                h.display(),
                home.display()
            ))
        }
        _ => {}
    }
    let conf = home.join("gpg-agent.conf");
    let mut files: Vec<PathBuf> = AGENT_FILES.iter().map(|f| home.join(f)).collect();
    match line.options {
        Some(Err(e)) => return Some(e),
        Some(Ok(o)) if resolved(&o) != resolved(&conf) || replaceable_link(&o).is_some() => {
            return Some(format!(
                "the agent reads its options from {}, not from its GnuPG home's gpg-agent.conf: \
                 a job could change what it runs there",
                o.display()
            ))
        }
        Some(Ok(o)) => files.push(o),
        None => {}
    }
    files.iter().find_map(|f| {
        let m = std::fs::symlink_metadata(f).ok()?;
        (m.is_file() && m.nlink() > 1).then(|| {
            format!(
                "{} has {} hard links: a job could write it through another one",
                f.display(),
                m.nlink()
            )
        })
    })
}

/// Why the GnuPG home gpg names, `home`, is not shown to be the one the agent reads (review l9fix
/// r2's B1); None when it is. An agent that names no `--homedir` (systemd's `--supervised` one,
/// the packaged default) reads the home of its own `GNUPGHOME`, which its /proc environ does not
/// show, and answers on the same socket whichever home that is. The agent holds every signing part
/// `grips` (gpg listed them through it), so the home it reads holds a key file of its own for each;
/// a home without one is not that home, and the pins and the vetting would hold the wrong files.
/// `grips` is [`Parts::held`]: a part whose secret is kept elsewhere has a file in no home, and
/// none held at all gives no door. The proof is needed, not sufficient: an owner who keeps a copy
/// of the secret keys in a home other than the agent's (a job could then write that one's
/// configuration and the agent would not read it) is outside what it shows (review l9fix r3).
pub fn unproven_home(home: &Path, grips: &[String]) -> Option<String> {
    if grips.is_empty() {
        return Some(
            "the agent holds no signing part of the key (each is kept elsewhere), so its home is \
             not shown"
                .into(),
        );
    }
    grips.iter().find_map(|g| {
        let f = home.join(KEYS).join(format!("{g}.key"));
        match std::fs::symlink_metadata(&f) {
            Ok(m) if m.is_file() => None,
            _ => Some(format!(
                "the signing part's key file {} is not in the GnuPG home gpg names: the agent \
                 may read another home, whose configuration is not held in place",
                f.display()
            )),
        }
    })
}

/// The agent as the setup vetted it: its pid and start, and what it reads its configuration from
/// as it was then ([`Reads`]). The daemon presets only into it (the final read's B1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vetted {
    pub pid: u32,
    pub start: u64,
    pub reads: Reads,
    /// The agent's GnuPG home as gpg names it, and the user's home (for a leading `~`).
    pub home: PathBuf,
    pub user: Option<PathBuf>,
    /// The key's signing parts, whose key files show `home` is the agent's ([`unproven_home`]).
    pub grips: Vec<String>,
}

/// What an agent reads its configuration from: its command line, and each file of
/// [`AGENT_FILES`] in its home (its `--homedir`, else the one gpg names) and its `--options` file,
/// with their bytes (None: not there or unreadable).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reads {
    pub cmdline: Vec<u8>,
    pub files: Vec<(PathBuf, Option<Vec<u8>>)>,
}

/// [`Reads`] of an agent whose command line is `cmdline`, whose home gpg names `home`, with the
/// user's home `user`; an error when its `--homedir` or `--options` is somewhere unknown.
pub fn reads_of(cmdline: &[u8], home: &Path, user: Option<&Path>) -> Result<Reads, String> {
    let line = command_line(cmdline, user);
    let home = line
        .homedir
        .transpose()?
        .unwrap_or_else(|| home.to_path_buf());
    let mut paths: Vec<PathBuf> = AGENT_FILES.iter().map(|f| home.join(f)).collect();
    if let Some(o) = line.options.transpose()? {
        paths.push(o);
    }
    Ok(Reads {
        cmdline: cmdline.to_vec(),
        files: paths
            .into_iter()
            .map(|p| {
                let bytes = std::fs::read(&p).ok();
                (p, bytes)
            })
            .collect(),
    })
}

impl Vetted {
    /// Whether the agent whose pid is `pid` is this one, or one started since with the very same
    /// command line and files (a restart: systemd's, the door's `launch`): Ok, and the restarted
    /// agent is the one vetted from now on. Otherwise why not: the daemon then presets nothing
    /// (the final read's B1: a job that killed or HUPed the agent cannot have it unlock one that
    /// reads a configuration no one vetted).
    pub fn check(&mut self, pid: u32) -> Result<(), String> {
        let start = started(pid).ok_or_else(|| format!("the agent (pid {pid}) is gone"))?;
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline"))
            .map_err(|e| format!("the agent's command line (pid {pid}) could not be read: {e}"))?;
        let now = reads_of(&cmdline, &self.home, self.user.as_deref())?;
        if let Some(why) =
            unheld_layout(&cmdline, &self.home).or_else(|| unproven_home(&self.home, &self.grips))
        {
            return Err(format!(
                "{why}: nothing is preset until the daemon starts again"
            ));
        }
        if now.cmdline != self.reads.cmdline {
            return Err(
                "the agent runs with another command line than the one vetted when the door was \
                 set up: nothing is preset until the daemon starts again"
                    .into(),
            );
        }
        if let Some((p, _)) = now
            .files
            .iter()
            .zip(&self.reads.files)
            .find(|(a, b)| a != b)
            .map(|(a, _)| a)
        {
            return Err(format!(
                "{} is not what it was when the door was set up: the agent may read a \
                 configuration no one vetted, so nothing is preset until the daemon starts again",
                p.display()
            ));
        }
        if now.files.len() != self.reads.files.len() {
            return Err("the agent reads other files than the ones vetted".into());
        }
        if (pid, start) != (self.pid, self.start) {
            tracing::info!(
                was = self.pid,
                now = pid,
                "signing: the agent restarted with the vetted command line and files"
            );
            self.pid = pid;
            self.start = start;
        }
        Ok(())
    }
}

/// The agent whose pid is `pid` and command line `cmdline`, as vetted now: its start, and what it
/// reads its configuration from ([`Reads`]), its home as gpg names it `home`, shown to be the
/// agent's by the key files of its signing parts `grips`.
fn vet(
    pid: u32,
    cmdline: &[u8],
    home: &Path,
    user: Option<&Path>,
    grips: &[String],
) -> Result<Vetted, String> {
    let start = started(pid).ok_or_else(|| format!("the agent (pid {pid}) is gone"))?;
    if let Some(why) = unheld_layout(cmdline, home).or_else(|| unproven_home(home, grips)) {
        return Err(why);
    }
    Ok(Vetted {
        pid,
        start,
        reads: reads_of(cmdline, home, user)?,
        home: home.to_path_buf(),
        user: user.map(Path::to_path_buf),
        grips: grips.to_vec(),
    })
}

/// Everything [`agent_pins`] holds in place of the agent's home `home`, and of the `--homedir` and
/// `--options` its command line `cmdline` names (read with the user's home `user`), given to
/// `sandbox`: from here on in every masked child (the final read's B1).
fn pin_agent(
    sandbox: &crate::sandbox::Sandbox,
    home: &Path,
    cmdline: Option<&[u8]>,
    user: Option<&Path>,
) {
    for p in agent_pins(home) {
        sandbox.pin(p);
    }
    let Some(line) = cmdline.map(|c| command_line(c, user)) else {
        return;
    };
    if let Some(Ok(h)) = line
        .homedir
        .filter(|h| h.as_ref() != Ok(&home.to_path_buf()))
    {
        for p in agent_pins(&h) {
            sandbox.pin(p);
        }
    }
    // One read from elsewhere gives no door ([`unheld_layout`]); it is held in place all the same,
    // with every directory above it a job could rename, so that what can be held is.
    if let Some(Ok(o)) = line.options {
        for p in movable_above(&o) {
            sandbox.pin(p);
        }
        sandbox.pin(o);
    }
}

/// The first link a job could point elsewhere on the way to the agent's home `home` or a file of
/// [`AGENT_FILES`] in it ([`replaceable_link`]): a pin holds what a link leads to, not the link.
fn linked_agent(home: &Path) -> Option<PathBuf> {
    std::iter::once(home.to_path_buf())
        .chain(AGENT_FILES.iter().map(|f| home.join(f)))
        .find_map(|p| replaceable_link(&p))
}

/// What covers the GnuPG home `home` ([`home_covers`]) with its directories settled
/// ([`settle_dir`]: made 0700 when not there, a link's directory made, nothing inside `covered`),
/// before a child starts: a cover of a path not there when a child starts holds nothing, and the
/// path, made later, would show in that child (review r3's B2).
pub fn settled_covers(home: &Path, runtime: bool, covered: &[PathBuf]) -> Vec<PathBuf> {
    let dir = if runtime {
        home.join(KEYS)
    } else {
        home.to_path_buf()
    };
    home_covers(home, runtime)
        .into_iter()
        .map(|c| if c == dir { settle_dir(&c, covered) } else { c })
        .collect()
}

/// [`settled_covers`] for the GnuPG home `env` names, where gpg would put the agent's sockets on
/// this host: what `Sandbox::mask_for` covers of each child's own home, and the daemon's start of
/// its job environment's.
pub fn settled_env_covers(env: &[(String, String)], covered: &[PathBuf]) -> Vec<PathBuf> {
    gnupg_home(env)
        .map(|h| settled_covers(&h, runtime_dir_usable(), covered))
        .unwrap_or_default()
}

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
    for p in settled_env_covers(env, &sandbox.mask().hide) {
        sandbox.hide(p);
    }
    for p in covers_from_the_start(&cfg.state_dir(), env) {
        sandbox.hide(p);
    }
    if let Some(home) = gnupg_home(env) {
        let private = crate::sandbox::private_dirs();
        let (sockets, cmdline) = sockets_before(&home, env);
        for p in socket_covers(&sockets, &home, &private) {
            sandbox.hide(p);
        }
        // The agent's own configuration, held in place from the first job on (the final read's
        // B1), what a running agent's command line names (`--homedir`, `--options`) included
        // (review l9fix r1's B1: a job started before the setup kept its write to that).
        pin_agent(sandbox, &home, cmdline.as_deref(), env_home(env).as_deref());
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

/// The running agent's own command line: its pid asked at `agent` (`GETINFO pid`), then
/// `/proc/<pid>/cmdline`, which its user may read (its `/proc/<pid>/fd` it may not: review r4's B4).
async fn agent_command_line(agent: &Path) -> Result<(u32, Vec<u8>), String> {
    let mut a = door::Agent::open(agent)
        .await
        .map_err(|e| format!("the agent did not answer: {e}"))?;
    let pid = a
        .pid()
        .await
        .map_err(|e| format!("the agent did not answer: {e}"))?
        .ok_or("the agent did not say its pid")?;
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|c| (pid, c))
        .map_err(|e| format!("the agent's command line (pid {pid}) could not be read: {e}"))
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

    fn refused(&self, refused: &filter::Refused, pid: Option<u32>) {
        let job = pid
            .zip(self.core.tools.spool.as_ref())
            .and_then(|(p, s)| job_of(p, s));
        self.core.signing_row(&SigningRefused {
            request: &refused.request,
            arg: refused.arg,
            pid,
            job: job.as_deref(),
        });
    }
}

/// How many of a process's ancestors [`job_of`] reads at most: a job's gpg is a few below its
/// wrapper (wrapper, shell, git, gpg), and a nested build or test runner a few more.
const ANCESTORS: usize = 32;

/// The job `pid` runs under: the nearest of its ancestors (itself included) that is one of this
/// daemon's running job wrappers, by the daemon's own record (`Spool::running`, the pid files the
/// daemon writes as it spawns each wrapper, in its state directory, which the mask hides from every
/// job). The id is the daemon's own file name, never a process's argv: a process can call itself a
/// wrapper of any job (review r1's B1). A recorded pid counts only for the process born by the time
/// its record was written ([`born_by`]: the daemon writes the file just after the spawn, so a pid a
/// dead wrapper left and another process took later is younger than its file), whose command line
/// is that job's wrapper's (`job::holder`, `Holder::Wrapper` alone: a process in its exec proves
/// nothing) (review r2's B1). None when no running wrapper is
/// among the ancestors, or a process exited before it was read. One directory read and a few
/// small reads of `/proc/<pid>/stat`, once per refusal.
fn job_of(pid: u32, spool: &theseus_kernel::spool::Spool) -> Option<String> {
    let running: std::collections::HashMap<u32, String> = spool
        .running()
        .into_iter()
        .filter(|(id, _)| {
            !id.is_empty()
                && id.len() <= 64
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .map(|(id, p)| (p, id))
        .collect();
    if running.is_empty() {
        return None;
    }
    let mut at = pid;
    for _ in 0..ANCESTORS {
        if at <= 1 {
            return None;
        }
        if let Some(id) = running.get(&at) {
            let wrapper = matches!(
                theseus_kernel::job::holder(at, id),
                theseus_kernel::job::Holder::Wrapper
            );
            if wrapper && born_by(at, &spool.pid_path(id)) {
                return Some(id.clone());
            }
        }
        at = parent_of(at)?;
    }
    None
}

/// How much later than its record a recorded wrapper may seem to have started: the process's start is
/// counted in clock ticks (10 ms) and its age read from `/proc/uptime` (10 ms).
const BORN_SLACK_MS: u64 = 50;

/// Whether `pid` was born by the time `record` (its pid file) was last written: its age is at least
/// the file's, less [`BORN_SLACK_MS`]. Both ages are read now, so no boot time is needed. False when
/// either cannot be read.
fn born_by(pid: u32, record: &Path) -> bool {
    let Ok(written) = std::fs::metadata(record).and_then(|m| m.modified()) else {
        return false;
    };
    let file_ms = std::time::SystemTime::now()
        .duration_since(written)
        .map_or(0, |d| d.as_millis() as u64);
    let (Some(now), Some(start)) = (now_ticks(), started(pid)) else {
        return false;
    };
    // SAFETY: sysconf has no preconditions.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz <= 0 {
        return false;
    }
    let proc_ms = now.saturating_sub(start) * 1000 / hz as u64;
    proc_ms + BORN_SLACK_MS >= file_ms
}

/// `pid`'s parent, as `/proc/<pid>/stat` gives it (the field after the state, counted from the
/// command name's last `)`, which may hold spaces and parentheses).
fn parent_of(pid: u32) -> Option<u32> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    text.get(text.rfind(')')? + 1..)?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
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
    /// when the agent's socket is not inside one of `private`, or its command line cannot be read.
    /// Either way the agent's key files and every socket of its outside `private` are covered for
    /// every job from here on (reviews r1's B2, r3's B3, r4's B2).
    async fn open_door(
        self: &Arc<Self>,
        key: &str,
        env: &[(String, String)],
        private: &[PathBuf],
    ) -> Result<(Found, Option<String>), String> {
        let found = find(key, env).await?;
        // The agent's own key files: a job's gpg never needs them (the agent does every secret-key
        // operation), and a job that read one would carry the key, if protected, into a turn.
        self.tools.sandbox.hide(settle_dir(
            &found.home.join(KEYS),
            &self.tools.sandbox.mask().hide,
        ));
        // Every socket the agent has, by what gpgconf lists, what its gpg-agent.conf names and
        // what the running agent's own command line names, not the names gpg uses by default
        // (review r3's B3); each covered by the directory it is in (review r4's B2). A command
        // line that cannot be read leaves what is known covered, and no door.
        // A socket named with a leading `~` is covered as the job environment's home's, the best
        // guess there is; but the agent reads `~` as its own `HOME`, which cannot be known from
        // outside it, so such a socket, like one whose place is unknown (a relative name), gives
        // no door (the final read's B2, review l9fix r1's B3).
        let user = env_home(env);
        let mut sockets = vec![found.agent.clone()];
        sockets.extend(found.sockets.iter().cloned());
        let mut named = Vec::new();
        let mut known = Vec::new();
        if let Ok(conf) = std::fs::read_to_string(found.home.join("gpg-agent.conf")) {
            named.extend(configured_sockets(&conf, user.as_deref()));
            known.extend(configured_sockets(&conf, None));
        }
        let heard = agent_command_line(&found.agent).await;
        if let Ok((_, cmdline)) = &heard {
            named.extend(command_line_sockets(cmdline, user.as_deref()));
            known.extend(command_line_sockets(cmdline, None));
        }
        let unknown = known
            .iter()
            .chain(&named)
            .find_map(|s| s.as_ref().err().cloned());
        sockets.extend(named.into_iter().flatten());
        for c in socket_covers(&sockets, &found.home, private) {
            self.tools.sandbox.hide(c);
        }
        // What the agent reads its configuration from, held in place for every job from here on
        // (the final read's B1), and the agent itself as it is now: the one vetted, the only one
        // the daemon presets into.
        let cmdline = heard.as_ref().ok().map(|(_, c)| c.as_slice());
        pin_agent(&self.tools.sandbox, &found.home, cmdline, user.as_deref());
        // Vetted with no home for a leading `~` ([`agent_path`]): an agent whose `--homedir` or
        // `--options` begins with one is not vetted, and gives no door.
        let vetted = match &heard {
            Ok((pid, cmdline)) => vet(*pid, cmdline, &found.home, None, &found.parts.held),
            Err(e) => Err(e.clone()),
        };
        let agent = resolved(&found.agent);
        let inside = private
            .iter()
            .map(|p| resolved(p))
            .any(|p| agent.starts_with(&p) && agent != p);
        let linked = linked_agent(&found.home);
        let why = if !inside {
            Some(format!(
                "gpg's agent socket {} is not inside a directory a job gets of its own",
                found.agent.display()
            ))
        } else if let Some(why) = unknown {
            Some(why)
        } else if let Some(link) = linked {
            Some(format!(
                "the agent's GnuPG home or a file it reads is reached through the link {}, which \
                 a job could point elsewhere",
                link.display()
            ))
        } else {
            vetted.as_ref().err().cloned()
        };
        if let Some(why) = why {
            let why = format!(
                "{why}: so there is no door, the agent's sockets are covered for every job, and \
                 nothing is preset"
            );
            return Ok((found, Some(why)));
        }
        if let Ok(v) = vetted {
            *self.tools.signing.vetted.lock().unwrap() = Some(v);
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

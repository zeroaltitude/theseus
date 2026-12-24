//! Secrets. The recommended source is 1Password, read through a service
//! account: a `[secrets]` entry is then an `op://` reference. An entry may
//! instead be `env:NAME`, the daemon's own environment variable, or
//! `file:PATH`, a file only its owner can read (theseus-n88g.1, the owner's D6:
//! a container, CI, or anyone without a vault). Those resolve locally,
//! before any `op` call, and `theseusd check` and health name each one with
//! its source. Values live in zeroizing memory and are never logged, stored,
//! or written anywhere but the header they belong in. A resolved secret is
//! trimmed wherever it comes from (a variable, a file, `op read`, an `op inject`
//! slice, a fetched note's line), because it rides unmodified in a request
//! header and a header refuses a newline (theseus-h66v4.5). A document is not a
//! secret: the config note is read whole through `read_document`, byte for byte,
//! because its copy is compared against what was written.
//!
//! Serve first (FAST, §2; theseus-qa0). The daemon answers its socket before
//! any secret resolves: `resolve_into` fills a `SecretBoard` in the
//! background, and each consumer waits for its own secret there. Fail closed
//! still holds, one consumer at a time: a consumer never runs without its
//! secret, and a failure names the secret and why. A secret that failed is
//! fetched again after 5 s, then at the pace of `pace::LADDER` (to a minute,
//! then ten minutes, then every hour), since the process no longer exits and
//! waits to be restarted; past the day's ceiling of vault reads it waits for
//! the next day, or the next start (issue 44, `pace`).

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use futures_util::future::BoxFuture;
use theseus_protocol::{SecretFailed, SecretSource, SecretsStatus};
use tokio::io::AsyncWriteExt;
use tokio::sync::watch;
use zeroize::Zeroizing;

pub mod apart;
pub mod look;
pub mod pace;
pub mod write;

use pace::{Pace, Refused, VaultReads};

pub const TOKEN_ENV: &str = "OP_SERVICE_ACCOUNT_TOKEN";

/// The longest one `op` process may take. An `op read` that outlasts it has
/// failed its reference; an `op inject` that does has failed none: each of
/// its references is then read on its own (`Fetch for OpReader`).
pub const OP_TIMEOUT: Duration = Duration::from_secs(10);
/// A secret value. Debug and Display never print it.
#[derive(Clone)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(s: String) -> Self {
        Self(Zeroizing::new(s))
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret(<{} bytes>)", self.0.len())
    }
}

/// `op://vault/item/field` or `op://vault/item/section/field`, optionally
/// followed by `#label` to select one `label: value` line out of a multi-line
/// note (many hand-written Secure Notes look like `api key value: …`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretRef {
    pub vault: String,
    pub item: String,
    pub path: String,
    pub line_label: Option<String>,
    raw: String,
    op_ref: String,
}

impl SecretRef {
    pub fn parse(s: &str) -> Result<Self> {
        let (op_ref, line_label) = match s.split_once('#') {
            Some((r, l)) if !l.trim().is_empty() => (r, Some(l.trim().to_string())),
            _ => (s, None),
        };
        let rest = op_ref
            .strip_prefix("op://")
            .with_context(|| format!("not an op:// reference: {s:?}"))?;
        let mut parts = rest.splitn(3, '/');
        let vault = parts.next().unwrap_or_default().to_string();
        let item = parts.next().unwrap_or_default().to_string();
        let path = parts.next().unwrap_or_default().to_string();
        if vault.is_empty() || item.is_empty() || path.is_empty() {
            bail!("op:// reference needs vault/item/field: {s:?}");
        }
        Ok(Self {
            vault,
            item,
            path,
            line_label,
            raw: s.to_string(),
            op_ref: op_ref.to_string(),
        })
    }
    /// The full reference as written, including any `#label`.
    pub fn as_str(&self) -> &str {
        &self.raw
    }
    /// What `op read` receives (no fragment).
    pub fn op_ref(&self) -> &str {
        &self.op_ref
    }

    /// Apply the `#label` selection, if any, to a fetched value; the result is trimmed.
    pub fn select(&self, value: String) -> Result<String> {
        let Some(label) = &self.line_label else {
            return Ok(value.trim().to_string());
        };
        let want = label.to_ascii_lowercase();
        for line in value.lines() {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().to_ascii_lowercase() == want {
                    let v = v.trim();
                    if v.is_empty() {
                        bail!("{}: line {label:?} is empty", self.raw);
                    }
                    return Ok(v.to_string());
                }
            }
        }
        let labels: Vec<String> = value
            .lines()
            .filter_map(|l| l.split_once(':').map(|(k, _)| k.trim().to_string()))
            .collect();
        bail!(
            "{}: no line labelled {label:?} (labels present: {})",
            self.raw,
            labels.join(", ")
        )
    }
}

/// Where the values of `op://` references come from. The daemon's is
/// `OpReader`; tests use fakes that stall, hang, or fail.
pub trait Fetch: Send + Sync {
    /// One result per reference (no `#label`), in order: the raw value, or
    /// why it could not be read.
    fn fetch<'a>(&'a self, refs: &'a [String]) -> BoxFuture<'a, Fetched>;
}

pub struct Fetched {
    pub values: Vec<Result<Zeroizing<String>, String>>,
    /// How: `inject`, `read` for one reference, or `inject, then read` after
    /// a failed injection.
    pub method: String,
    /// The vault's own refusal (a rate limit, the token), when it refused:
    /// the longest of the round's, which the next round waits for (issue 44).
    pub refused: Option<Refused>,
    /// Each entry's own refusal, by position (round 3): a refused entry's
    /// failure is its fixed sentence alone. Empty when none was refused.
    pub refused_each: Vec<Option<Refused>>,
}

/// The name the 1Password service-account token is held under on the secrets board (issue 116):
/// what a `request.redacted` row and health name it by.
pub const OP_TOKEN_HANDLE: &str = "1password-service-account-token";

/// The name the token file's own value is held under when it is not the token in use.
pub const OP_TOKEN_FILE_HANDLE: &str = "1password-service-account-token-file";

/// [`OpReader::hold_token_on`], for a token at hand: an empty one is not held.
pub(crate) fn hold_token(board: &SecretBoard, token: &Secret) {
    if !token.expose().trim().is_empty() {
        board.hold(OP_TOKEN_HANDLE, token.clone());
    }
}

/// The longest token file whose value is held: a token is short, and a file past this is no token.
const TOKEN_FILE_MAX: u64 = 64 * 1024;

/// The token file's value, held when it is not `in_use`, whatever the file's mode: holding a value
/// hands it to no one, and a call that may read the file must not send its value out as written
/// (review r2 of issue 116: a world-readable file the reader would refuse is still readable by a
/// call). A file that cannot be read, an empty one, or one longer than a token is not held.
pub(crate) fn hold_token_file(board: &SecretBoard, path: &std::path::Path, in_use: &Secret) {
    let small = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= TOKEN_FILE_MAX);
    let Some(v) = small
        .then(|| std::fs::read_to_string(path).ok())
        .flatten()
        .map(|t| t.trim().to_string())
    else {
        return;
    };
    if !v.is_empty() && v != in_use.expose().trim() {
        board.hold(OP_TOKEN_FILE_HANDLE, Secret::new(v));
    }
}

/// Reads secrets by shelling out to the `op` CLI under the service-account
/// token. 1Password publishes no first-party Rust SDK; the community FFI
/// wrappers are the later candidate for removing this dependency.
#[derive(Clone)]
pub struct OpReader {
    token: Secret,
    op_bin: PathBuf,
    /// The token file it was pointed at, expanded; read only when
    /// `OP_SERVICE_ACCOUNT_TOKEN` is unset.
    token_file: Option<PathBuf>,
    /// No vault at all (a container with no 1Password, theseus-n88g.1): why.
    /// Every `op://` reference fails with it; `env:` and `file:` entries
    /// never reach the reader.
    absent: Option<String>,
    /// The count each `op` it starts is added to (issue 44): the process's,
    /// or a test's.
    reads: Arc<VaultReads>,
    /// The longest one `op` of `run_read` or `inject` may take: `OP_TIMEOUT`,
    /// or a test's shorter one.
    timeout: Duration,
}

/// Where a `[secrets]` entry's value comes from (theseus-n88g.1): the vault,
/// the recommended source, or, outside it, the daemon's own environment
/// (`env:NAME`) or a file only its owner can read (`file:PATH`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Vault,
    Env,
    File,
}

impl Source {
    /// An entry's source, by its prefix. Anything else is the vault's, and
    /// `SecretRef::parse` judges it.
    pub fn of(reference: &str) -> Self {
        if reference.starts_with("env:") {
            Self::Env
        } else if reference.starts_with("file:") {
            Self::File
        } else {
            Self::Vault
        }
    }

    /// `vault`, `env`, or `file`: what health and `theseusd check` say.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vault => "vault",
            Self::Env => "env",
            Self::File => "file",
        }
    }
}

/// Whether an entry's value comes from outside the vault (`env:` or `file:`).
pub fn is_local(reference: &str) -> bool {
    Source::of(reference) != Source::Vault
}

/// A local entry's form, as `Config::validate` checks it: `env:` names a
/// variable (letters, digits, and `_`, not starting with a digit), and
/// `file:` an absolute path, or one under `~` or a variable. A relative path
/// would be read from wherever the daemon was started.
pub fn check_local(reference: &str) -> Result<()> {
    if let Some(var) = reference.strip_prefix("env:") {
        let named = var.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !named {
            bail!("{reference:?}: env: takes a variable's name (letters, digits, and _)");
        }
    } else if let Some(path) = reference.strip_prefix("file:") {
        if !path.starts_with(['/', '~', '$']) {
            bail!("{reference:?}: file: takes an absolute path, or one under ~ or a $VARIABLE");
        }
    }
    Ok(())
}

/// The value of a local entry (`is_local`), or why it has none; `None` for an
/// `op://` reference. A variable's value and a file's text are trimmed, as
/// every secret the vault gives is (`read_raw`, `split_injected`, `select`).
pub fn local_value(reference: &str) -> Option<Result<Secret, String>> {
    if let Some(var) = reference.strip_prefix("env:") {
        return Some(match std::env::var(var) {
            Ok(v) if !v.trim().is_empty() => Ok(Secret::new(v.trim().to_string())),
            _ => Err(format!("{reference}: the variable is unset or empty")),
        });
    }
    let path = reference.strip_prefix("file:")?;
    Some(
        read_private(&crate::config::expand(path))
            .map(Secret::new)
            .map_err(|e| format!("{reference}: {e:#}")),
    )
}

/// A file's trimmed text, refused when its group or others may read it: the
/// service-account token file's rule, and a `file:` entry's.
fn read_private(path: &std::path::Path) -> Result<String> {
    let meta =
        std::fs::metadata(path).with_context(|| format!("{} is not readable", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            bail!(
                "{} has mode {:o}; it must not be group- or world-readable (chmod 600)",
                path.display(),
                mode
            );
        }
    }
    let _ = meta;
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("{} is not readable", path.display()))?
        .trim()
        .to_string();
    if text.is_empty() {
        bail!("{} is empty", path.display());
    }
    Ok(text)
}

/// Why an `op inject` gave no values.
enum InjectFailed {
    /// It did not finish within the reader's timeout: the batch said nothing
    /// about any one reference, so each is read on its own.
    TimedOut,
    /// It exited with an error, which names an item but not a config entry.
    Error(String),
}

impl OpReader {
    /// Token from `OP_SERVICE_ACCOUNT_TOKEN`, or from `token_file` if given.
    /// Without either, or without `op`, there is no vault: a config in the
    /// vault cannot start, and a file config starts on `absent`.
    pub fn from_env(token_file: Option<&str>) -> Result<Self> {
        let token_file = token_file.map(crate::config::expand);
        let token = match std::env::var(TOKEN_ENV) {
            Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
            _ => {
                let path = token_file.as_deref().with_context(|| {
                    format!("{TOKEN_ENV} is not set and no --op-token-file was given")
                })?;
                read_private(path).context("the service-account token file")?
            }
        };
        if token.is_empty() {
            bail!("empty 1Password service-account token");
        }
        let op_bin = which("op").context("the `op` CLI (1Password) is not on PATH")?;
        Ok(Self {
            token: Secret::new(token),
            op_bin,
            token_file,
            absent: None,
            reads: VaultReads::process(),
            timeout: OP_TIMEOUT,
        })
    }

    /// A reader with no vault behind it (theseus-n88g.1): a file config
    /// whose secrets are `env:` or `file:` entries needs none, and any
    /// `op://` entry fails with `why`, one consumer at a time.
    pub fn absent(why: String) -> Self {
        Self {
            token: Secret::new(String::new()),
            op_bin: PathBuf::from("op"),
            token_file: None,
            absent: Some(why),
            reads: VaultReads::process(),
            timeout: OP_TIMEOUT,
        }
    }

    /// The count every `op` this reader starts is added to: health's
    /// `vault_today` when `SecretBoard::count_from` is given it.
    pub fn reads(&self) -> Arc<VaultReads> {
        self.reads.clone()
    }

    /// This reader, counting into `reads` (a test's own count).
    #[cfg(test)]
    pub(crate) fn counting_into(mut self, reads: Arc<VaultReads>) -> Self {
        self.reads = reads;
        self
    }

    /// Put the service-account token on `board` under [`OP_TOKEN_HANDLE`], as a runtime secret is
    /// held (issue 116): the exits substitute it on every copy that leaves the machine and the
    /// scrubber masks it in what a look shows, as they do every value the vault gave. Until then
    /// they knew only the `[secrets]` entries' values, and the token, which is no entry, went out as
    /// written. A reader with no vault holds nothing.
    ///
    /// The token file's own value is held too when it is not the token in use (the environment's
    /// token won, and the file holds another): a call may read the file, and its value must not
    /// leave as written either.
    pub fn hold_token_on(&self, board: &SecretBoard) {
        if self.absent.is_none() {
            hold_token(board, &self.token);
        }
        if let Some(path) = &self.token_file {
            hold_token_file(board, path, &self.token);
        }
    }

    /// This reader, giving each `op` `timeout` (a test's own, short one).
    #[cfg(test)]
    pub(crate) fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The token file this reader was pointed at (`--op-token-file` or
    /// `THESEUS_OP_TOKEN_FILE`), whether or not the environment's token made
    /// reading it unnecessary.
    pub fn token_file(&self) -> Option<&std::path::Path> {
        self.token_file.as_deref()
    }

    /// Start `op`, asking for `references` entries, registered as a child
    /// that tokio waits for, so the daemon's reaper leaves it to tokio
    /// (theseus-z4b). This is the only place the daemon starts a child that it
    /// waits for itself, and so the one place a vault read is counted (issue
    /// 44): once the process started.
    fn start(
        &self,
        cmd: &mut tokio::process::Command,
        references: usize,
    ) -> std::io::Result<tokio::process::Child> {
        use theseus_kernel::children::{self, Kind};
        let child = children::spawn(Kind::Owned, || cmd.spawn(), tokio::process::Child::id)?;
        self.reads.note(references);
        Ok(child)
    }

    /// `op`, under the token and nothing else from our environment.
    fn op(&self) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(&self.op_bin);
        c.env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", std::env::var("HOME").unwrap_or_default())
            .env(TOKEN_ENV, self.token.expose())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        c
    }

    /// One secret, `#label` applied, trimmed (theseus-h66v4.5). A document, the
    /// config note, is not a secret: it is read by `read_document`.
    pub async fn read(&self, r: &SecretRef) -> Result<Secret> {
        let raw = self
            .read_raw(r.op_ref())
            .await
            .map_err(|e| anyhow::anyhow!("op read {} failed: {e}", r.as_str()))?;
        Ok(Secret::new(r.select(raw.to_string())?))
    }

    /// One document, such as the config note, exactly as stored: no trim, so a
    /// trailing newline and a leading blank line survive. It is a `String`, not a
    /// `Secret`, so a document cannot be passed where a resolved secret is wanted.
    /// A `#label` still selects a field, and a field is a value, so it is trimmed.
    pub async fn read_document(&self, r: &SecretRef) -> Result<String> {
        let text = self
            .run_read(r.op_ref())
            .await
            .map_err(|e| anyhow::anyhow!("op read {} failed: {e}", r.as_str()))?;
        if r.line_label.is_some() {
            return r.select(text.to_string());
        }
        Ok(text.to_string())
    }

    /// A secret's value from `op read`, trimmed: a stored value may end in a newline
    /// of its own, with or without `--no-newline`, and the emptiness check is on what
    /// is kept.
    async fn read_raw(&self, op_ref: &str) -> Result<Zeroizing<String>, String> {
        let text = self.run_read(op_ref).await?;
        let value = Zeroizing::new(text.trim().to_string());
        if value.is_empty() {
            return Err("op returned an empty value".into());
        }
        Ok(value)
    }

    /// What `op read` printed, untouched; empty is an error. The one place `op read`
    /// runs: whoever calls it chooses whether the text is a secret (`read_raw`, which
    /// trims) or a document (`read_document`, which does not).
    async fn run_read(&self, op_ref: &str) -> Result<Zeroizing<String>, String> {
        if let Some(why) = &self.absent {
            return Err(format!("no 1Password access: {why}"));
        }
        let mut cmd = self.op();
        cmd.arg("read").arg("--no-newline").arg(op_ref);
        let child = self
            .start(&mut cmd, 1)
            .map_err(|e| format!("spawning op: {e}"))?;
        let out = match tokio::time::timeout(self.timeout, child.wait_with_output()).await {
            Err(_) => {
                return Err(self.timed_out("op read"));
            }
            Ok(Err(e)) => return Err(format!("running op read: {e}")),
            Ok(Ok(o)) => o,
        };
        if !out.status.success() {
            // op's stderr describes the failure; it does not echo values.
            return Err(op_error(&out.stderr));
        }
        let text = Zeroizing::new(
            String::from_utf8(out.stdout).map_err(|_| "op returned non-UTF-8".to_string())?,
        );
        if text.is_empty() {
            return Err("op returned an empty value".into());
        }
        Ok(text)
    }

    /// The words for an `op` of `what` that outlasted this reader's timeout.
    fn timed_out(&self, what: &str) -> String {
        format!("{what} did not answer within {} s", self.timeout.as_secs())
    }

    /// Every reference through one `op inject`: one process and one vault
    /// session, where concurrent `op read`s start one each (theseus-qa0
    /// measured 1 s either way, and a sixth of the CPU for the injection).
    /// Each reference gets its own slot between random boundary lines.
    async fn inject(&self, refs: &[String]) -> Result<Vec<Zeroizing<String>>, InjectFailed> {
        if let Some(why) = &self.absent {
            return Err(InjectFailed::Error(format!("no 1Password access: {why}")));
        }
        let boundary = format!("--theseus-{}-", uuid::Uuid::now_v7().simple());
        let mut template = String::new();
        for (i, r) in refs.iter().enumerate() {
            template.push_str(&format!("{boundary}{i}\n{{{{ {r} }}}}\n"));
        }
        template.push_str(&format!("{boundary}end\n"));
        let mut cmd = self.op();
        cmd.arg("inject").stdin(Stdio::piped());
        let mut child = self
            .start(&mut cmd, refs.len())
            .map_err(|e| InjectFailed::Error(format!("spawning op: {e}")))?;
        let run = async {
            if let Some(mut stdin) = child.stdin.take() {
                // An `op` that exits before it reads the template (one that
                // refuses at once) closes the pipe first: its status and its
                // stderr say why, so the broken pipe is not the error
                // (theseus-f6f5).
                match stdin.write_all(template.as_bytes()).await {
                    Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
                    r => r?,
                }
            }
            child.wait_with_output().await
        };
        let out = match tokio::time::timeout(self.timeout, run).await {
            Err(_) => return Err(InjectFailed::TimedOut),
            Ok(Err(e)) => return Err(InjectFailed::Error(format!("running op inject: {e}"))),
            Ok(Ok(o)) => o,
        };
        if !out.status.success() {
            return Err(InjectFailed::Error(op_error(&out.stderr)));
        }
        let text = Zeroizing::new(
            String::from_utf8(out.stdout)
                .map_err(|_| InjectFailed::Error("op returned non-UTF-8".into()))?,
        );
        split_injected(&text, &boundary, refs.len())
            .ok_or_else(|| InjectFailed::Error("op inject returned an unexpected shape".into()))
    }
}

impl Fetch for OpReader {
    /// One reference: one `op read` (issue 44: a retry of a single failing
    /// entry was an `op inject` and then an `op read`). More: one `op inject`
    /// for every reference. If it fails, or does not answer in time, one
    /// `op read` per reference, concurrently, so each bad one is named with
    /// its own error and the good ones still resolve; this costs about a
    /// second more, and only when something is already wrong. A stall of the
    /// whole batch is not a verdict on its entries: on 2026-12-10 an
    /// injection of twenty gave no answer in 10 s, and a second injection of
    /// the same twenty, 4 s later, answered in 3.3 s with none failed. That
    /// the reads answer where an injection stalls is expected, not measured.
    /// No reference is read on its own when the vault itself refused (a rate
    /// limit, the token): no entry is bad, and reading each would only ask it
    /// again.
    fn fetch<'a>(&'a self, refs: &'a [String]) -> BoxFuture<'a, Fetched> {
        Box::pin(async move {
            if let [one] = refs {
                let (value, refused) = said_if_refused(self.read_raw(one).await);
                return Fetched {
                    values: vec![value],
                    method: "read".into(),
                    refused,
                    refused_each: vec![refused],
                };
            }
            match self.inject(refs).await {
                Ok(values) => Fetched {
                    values: values.into_iter().map(Ok).collect(),
                    method: "inject".into(),
                    refused: None,
                    refused_each: Vec::new(),
                },
                Err(failed) => {
                    let why = match failed {
                        InjectFailed::TimedOut => self.timed_out("op inject"),
                        InjectFailed::Error(why) => why,
                    };
                    self.after_failed_inject(refs, why).await
                }
            }
        })
    }
}

impl OpReader {
    /// What a failed `op inject` (`why`) leaves to do: nothing when the vault
    /// refused, else each reference read on its own.
    async fn after_failed_inject(&self, refs: &[String], why: String) -> Fetched {
        if let Some(r) = Refused::of(&why) {
            tracing::warn!(
                refusal = r.word(),
                "op inject was refused by the vault; no entry is read one by one"
            );
            return Fetched {
                values: refs.iter().map(|_| Err(r.said())).collect(),
                method: "inject".into(),
                refused: Some(r),
                refused_each: vec![Some(r); refs.len()],
            };
        }
        tracing::info!(error = %why, "op inject failed; reading each reference to name what failed");
        let reads = refs.iter().map(|r| self.read_raw(r));
        let (values, refused_each): (Vec<_>, Vec<_>) = futures_util::future::join_all(reads)
            .await
            .into_iter()
            .map(said_if_refused)
            .unzip();
        // The longest of the refusals is the round's (round 3).
        let refused = refused_each.iter().copied().fold(None, Refused::longer);
        Fetched {
            values,
            method: "inject, then read".into(),
            refused,
            refused_each,
        }
    }
}

/// A read's result, with a refusal of the vault's own (`Refused::of`) said in
/// its fixed words: `op`'s own words for it go no further.
fn said_if_refused(
    v: Result<Zeroizing<String>, String>,
) -> (Result<Zeroizing<String>, String>, Option<Refused>) {
    match v.as_ref().err().and_then(|e| Refused::of(e)) {
        Some(r) => (Err(r.said()), Some(r)),
        None => (v, None),
    }
}

/// The values between `op inject`'s boundary lines, in order, each trimmed (the
/// template's own newline is not in a slice, a value's own is), or `None` if
/// the output is not the template's shape.
fn split_injected(text: &str, boundary: &str, n: usize) -> Option<Vec<Zeroizing<String>>> {
    let mut rest = text.strip_prefix(&format!("{boundary}0\n"))?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let next = if i + 1 < n {
            format!("\n{boundary}{}\n", i + 1)
        } else {
            format!("\n{boundary}end\n")
        };
        let at = rest.find(&next)?;
        out.push(Zeroizing::new(rest[..at].trim().to_string()));
        rest = &rest[at + next.len()..];
    }
    Some(out)
}

/// op's error line without its `[ERROR] <date> <time>` prefix.
fn op_error(stderr: &[u8]) -> String {
    let s = String::from_utf8_lossy(stderr);
    let s = s.trim();
    match s.strip_prefix("[ERROR] ") {
        Some(rest) => rest.splitn(3, ' ').nth(2).unwrap_or(rest).to_string(),
        None => s.to_string(),
    }
}

/// Where one secret stands.
#[derive(Clone, Debug)]
pub enum SecretState {
    Resolving,
    Ready(Secret),
    /// Why it did not resolve; never a value.
    Failed(String),
    /// Read, and handed to nothing (`apart`): why, or none while that is not known yet. What masks values masks it.
    Withheld {
        value: Secret,
        why: Option<&'static str>,
    },
}

impl SecretState {
    /// The value, where it was read: for what masks values, not for what uses one.
    pub fn value(&self) -> Option<&Secret> {
        match self {
            Self::Ready(value) | Self::Withheld { value, .. } => Some(value),
            Self::Resolving | Self::Failed(_) => None,
        }
    }

    /// The state as a reader that uses the value sees it: what is withheld did not resolve, for it.
    pub fn handed(&self) -> Self {
        match self {
            Self::Withheld { why: Some(why), .. } => Self::Failed(why.to_string()),
            Self::Withheld { why: None, .. } => Self::Resolving,
            other => other.clone(),
        }
    }

    /// Whether it may still come to be handed out by itself.
    pub fn resolving(&self) -> bool {
        matches!(self, Self::Resolving | Self::Withheld { why: None, .. })
    }
}

/// What a bounded wait for one secret found.
#[derive(Debug)]
pub enum Waited {
    Ready(Secret),
    Failed(String),
    /// Still resolving when the wait ran out.
    Resolving,
    /// Not a configured secret (tests; config validation keeps it out of a daemon).
    Absent,
}

#[derive(Default)]
struct Progress {
    started: Option<Instant>,
    settled: Option<Instant>,
    method: Option<String>,
    rounds: u32,
    retry_at: Option<Instant>,
    /// The day's ceiling the retries keep (`pace`), once they run.
    ceiling: Option<u32>,
    /// Why the retries stopped, while they are stopped.
    stopped: Option<String>,
}

/// Every board made in the process, held weakly so one that drops is
/// forgotten: what `Cuts::live` reads.
static LIVE: Mutex<Vec<Weak<SecretBoard>>> = Mutex::new(Vec::new());

/// Each secret's state, published as it changes, so a consumer waits for
/// its own secret alone (FAST, §2). The daemon serves while this fills.
pub struct SecretBoard {
    tx: watch::Sender<BTreeMap<String, SecretState>>,
    /// Process start, for the timings health reports.
    origin: Instant,
    progress: Mutex<Progress>,
    /// The entries whose values come from outside the vault, by name, with
    /// their source (theseus-n88g.1). Empty for `new`'s board.
    outside: Vec<(String, Source)>,
    /// The daemon's vault reads, once `count_from` is given them: health's
    /// `vault_today`, and the day's ceiling the retries keep (issue 44).
    reads: OnceLock<Arc<VaultReads>>,
    /// The one secret that is read by its own name alone (issue 160).
    apart: OnceLock<apart::Apart>,
}

impl SecretBoard {
    /// Every named secret resolving, each counted as the vault's.
    pub fn new(names: impl IntoIterator<Item = String>, origin: Instant) -> Arc<Self> {
        Self::with_outside(names, Vec::new(), origin)
    }

    /// The board of a config's secrets, with the key Theseus contributes with kept apart (issue 160).
    pub fn for_settings(cfg: &crate::Config, origin: Instant) -> Arc<Self> {
        let board = Self::for_config(&cfg.secrets, origin);
        if let Some((name, alike)) = cfg.contribute.key_apart(&cfg.secrets) {
            board.keep_apart(name, alike);
        }
        board
    }

    /// Keep the secret `name` apart: no other name reads its value. `alike` are those whose reference may be the same.
    pub fn keep_apart(&self, name: &str, alike: std::collections::BTreeSet<String>) {
        let _ = self.apart.set(apart::Apart::new(name, alike));
    }

    /// Why `v`, read for one use, is not used: it is or holds the secret that is kept apart, or nobody can say.
    pub fn apart_refuses(&self, v: &Secret) -> Option<&'static str> {
        self.apart.get()?.refuses(&self.tx.borrow(), v)
    }

    /// The secret that is kept apart, for the one use it has: the wait is [`Self::wait`]'s.
    pub async fn own_key(&self, max: Duration) -> Option<Secret> {
        let name = self.apart.get()?.name.clone();
        let _ = self.wait(&name, max).await;
        self.own_key_now()
    }

    fn own_key_now(&self) -> Option<Secret> {
        let name = &self.apart.get()?.name;
        self.tx.borrow().get(name)?.value().cloned()
    }

    /// Every change of the board: `f` makes it, what is kept apart is withheld, and `then` reads the outcome.
    fn change(
        &self,
        f: impl FnOnce(&mut BTreeMap<String, SecretState>),
        then: impl FnOnce(&BTreeMap<String, SecretState>),
    ) {
        self.tx.send_modify(|m| {
            f(m);
            if let Some(a) = self.apart.get() {
                a.judge(m);
            }
            then(m);
        });
    }

    /// The config's `[secrets]` (name → entry), every one resolving, with
    /// the ones from outside the vault noted for health (theseus-n88g.1).
    pub fn for_config(refs: &BTreeMap<String, String>, origin: Instant) -> Arc<Self> {
        let outside = refs
            .iter()
            .map(|(n, r)| (n.clone(), Source::of(r)))
            .filter(|(_, s)| *s != Source::Vault)
            .collect();
        Self::with_outside(refs.keys().cloned(), outside, origin)
    }

    fn with_outside(
        names: impl IntoIterator<Item = String>,
        outside: Vec<(String, Source)>,
        origin: Instant,
    ) -> Arc<Self> {
        let map = names
            .into_iter()
            .map(|n| (n, SecretState::Resolving))
            .collect();
        let board = Arc::new(Self {
            tx: watch::Sender::new(map),
            origin,
            progress: Mutex::default(),
            outside,
            reads: OnceLock::new(),
            apart: OnceLock::new(),
        });
        let mut live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
        live.retain(|b| b.strong_count() > 0);
        live.push(Arc::downgrade(&board));
        board
    }

    /// Every board alive in the process now, for a cut with none at hand
    /// (`Cuts::live`). The list's lock is let go before any board is read.
    pub(crate) fn live() -> Vec<Arc<Self>> {
        let mut live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
        live.retain(|b| b.strong_count() > 0);
        live.iter().filter_map(Weak::upgrade).collect()
    }

    /// No secrets at all: nothing to wait for.
    pub fn empty() -> Arc<Self> {
        Self::new([], Instant::now())
    }

    /// The value, if it is ready now.
    pub fn get(&self, name: &str) -> Option<Secret> {
        match self.tx.borrow().get(name) {
            Some(SecretState::Ready(s)) => Some(s.clone()),
            _ => None,
        }
    }

    /// Every state, for a reader that must not hold it across an await
    /// (the scrubber).
    pub fn states(&self) -> watch::Ref<'_, BTreeMap<String, SecretState>> {
        self.tx.borrow()
    }

    /// A receiver that wakes on every change (a consumer that waits through
    /// failures and retries, such as the Discord binding).
    pub fn subscribe(&self) -> watch::Receiver<BTreeMap<String, SecretState>> {
        self.tx.subscribe()
    }

    /// Wait for one secret to settle (ready or failed).
    pub async fn settle(&self, name: &str) -> Waited {
        let mut rx = self.tx.subscribe();
        let settled = rx
            .wait_for(|m| !m.get(name).is_some_and(SecretState::resolving))
            .await;
        match settled {
            Ok(m) => match m.get(name) {
                Some(SecretState::Ready(s)) => Waited::Ready(s.clone()),
                Some(SecretState::Failed(e)) => Waited::Failed(e.clone()),
                Some(SecretState::Withheld { why: Some(e), .. }) => Waited::Failed(e.to_string()),
                Some(SecretState::Resolving | SecretState::Withheld { .. }) => Waited::Resolving,
                None => Waited::Absent,
            },
            Err(_) => Waited::Resolving,
        }
    }

    /// `settle`, for at most `max`.
    pub async fn wait(&self, name: &str, max: Duration) -> Waited {
        tokio::time::timeout(max, self.settle(name))
            .await
            .unwrap_or(Waited::Resolving)
    }

    /// Wait until no secret is resolving: the first round has settled.
    pub async fn settle_all(&self) {
        let mut rx = self.tx.subscribe();
        let _ = rx
            .wait_for(|m| !m.values().any(|s| matches!(s, SecretState::Resolving)))
            .await;
    }

    /// `settle_all`, for at most `max`. `Err` names those still resolving.
    pub async fn wait_settled(&self, max: Duration) -> Result<(), Vec<String>> {
        match tokio::time::timeout(max, self.settle_all()).await {
            Ok(()) => Ok(()),
            Err(_) => Err(self.names_in(|s| matches!(s, SecretState::Resolving))),
        }
    }

    fn names_in(&self, pick: impl Fn(&SecretState) -> bool) -> Vec<String> {
        self.tx
            .borrow()
            .iter()
            .filter(|(_, s)| pick(s))
            .map(|(n, _)| n.clone())
            .collect()
    }

    /// Whether the first round has settled: no secret is resolving.
    pub fn is_settled(&self) -> bool {
        !self
            .tx
            .borrow()
            .values()
            .any(|s| matches!(s, SecretState::Resolving))
    }

    /// The names whose values are ready.
    pub fn ready_names(&self) -> Vec<String> {
        self.names_in(|s| matches!(s, SecretState::Ready(_)))
    }

    /// When resolution began, if it has.
    pub fn started_at(&self) -> Option<Instant> {
        self.progress.lock().unwrap().started
    }

    fn begin_round(&self) {
        let mut p = self.progress.lock().unwrap();
        p.started.get_or_insert_with(Instant::now);
        p.retry_at = None;
    }

    /// One round's results; a secret the round did not fetch keeps its state.
    /// The round's progress (its count, its method, the settle's time) is
    /// recorded inside the send, before any waiter wakes, so no reader sees
    /// a settled board without its method and time (theseus-5ihy): `status`
    /// reads the states, then the progress.
    pub fn publish(&self, results: BTreeMap<String, Result<Secret, String>>, method: &str) {
        self.change(
            |m| {
                for (name, r) in results {
                    let state = match r {
                        Ok(s) => {
                            warn_if_short(&name, &s);
                            SecretState::Ready(s)
                        }
                        Err(e) => SecretState::Failed(e),
                    };
                    m.insert(name, state);
                }
            },
            |m| {
                let mut p = self.progress.lock().unwrap();
                p.rounds += 1;
                p.method = Some(method.to_string());
                if !m.values().any(|s| matches!(s, SecretState::Resolving)) {
                    p.settled.get_or_insert_with(Instant::now);
                }
            },
        );
        #[cfg(test)]
        tests::published(self);
    }

    /// A runtime secret (AWS design §3.5): a value a call returned, such as
    /// a Secrets Manager secret, held under its handle (`aws-secret:…`) in
    /// zeroizing memory and never written. The scrubber knows it from now
    /// on. It is not a round of the vault's: health's method and timings
    /// stay the vault's.
    pub fn hold(&self, name: &str, value: Secret) {
        warn_if_short(name, &value);
        self.change(
            |m| {
                m.insert(name.to_string(), SecretState::Ready(value));
            },
            |_| {},
        );
    }

    /// A runtime secret that is being read (issue 64): `name` is resolving until it is held or
    /// forgotten, so a turn waits for it as it waits for the vault's own first round. A name the
    /// board has is left as it is.
    pub fn pending(&self, name: &str) {
        self.change(
            |m| {
                m.entry(name.to_string()).or_insert(SecretState::Resolving);
            },
            |_| {},
        );
    }

    /// Take `name` off the board altogether: a runtime secret that could not be read, which is
    /// not one Theseus has, and not a failure of the vault's.
    pub fn forget(&self, name: &str) {
        self.change(
            |m| {
                m.remove(name);
            },
            |_| {},
        );
    }

    /// Take a held value off the board: it is no longer a secret Theseus has
    /// (a revoked token), and says why. The scrubber forgets it with the rest.
    pub fn withdraw(&self, name: &str, why: &str) {
        self.change(
            |m| {
                m.insert(name.to_string(), SecretState::Failed(why.to_string()));
            },
            |_| {},
        );
    }

    fn retry_at(&self, at: Instant) {
        self.progress.lock().unwrap().retry_at = Some(at);
    }

    /// Count the vault's reads from `reads` (the daemon's reader's): health
    /// says them, and the retries keep the day's ceiling over them.
    pub fn count_from(&self, reads: Arc<VaultReads>) {
        let _ = self.reads.set(reads);
    }

    fn reads(&self) -> Option<Arc<VaultReads>> {
        self.reads.get().cloned()
    }

    /// The clock the rounds read: the count's, else the
    /// system's.
    pub fn clock(&self) -> Arc<dyn pace::Clock> {
        match self.reads.get() {
            Some(r) => r.clock(),
            None => Arc::new(pace::SystemClock),
        }
    }

    fn stop(&self, why: String) {
        self.progress.lock().unwrap().stopped = Some(why);
    }

    fn go_on(&self) {
        self.progress.lock().unwrap().stopped = None;
    }

    /// For health: `resolving` until every secret has settled, then `ready`,
    /// or `failed` naming each one that did not resolve and why.
    pub fn status(&self) -> SecretsStatus {
        let (mut ready, mut resolving, mut failed) = (vec![], vec![], vec![]);
        let mut unprotected = Vec::new();
        for (name, s) in self.tx.borrow().iter() {
            match s {
                SecretState::Ready(value) => {
                    ready.push(name.clone());
                    if !crate::scrub::protectable(value.expose()) {
                        unprotected.push(name.clone());
                    }
                }
                SecretState::Resolving | SecretState::Withheld { why: None, .. } => {
                    resolving.push(name.clone());
                }
                // Its own name is not at fault: the key is there, for the one use it has.
                SecretState::Withheld { .. }
                    if self.apart.get().is_some_and(|a| a.name == *name) =>
                {
                    ready.push(name.clone());
                }
                SecretState::Withheld { why: Some(e), .. } => failed.push(SecretFailed {
                    name: name.clone(),
                    error: e.to_string(),
                }),
                SecretState::Failed(e) => failed.push(SecretFailed {
                    name: name.clone(),
                    error: e.clone(),
                }),
            }
        }
        let p = self.progress.lock().unwrap();
        let ms = |t: Instant| t.saturating_duration_since(self.origin).as_millis() as u64;
        let state = if !resolving.is_empty() {
            "resolving"
        } else if !failed.is_empty() {
            "failed"
        } else {
            "ready"
        };
        SecretsStatus {
            state: state.into(),
            ready,
            unprotected,
            resolving,
            failed,
            method: p.method.clone(),
            rounds: p.rounds,
            started_ms: p.started.map(ms),
            settled_ms: p.settled.map(ms),
            retry_in_ms: p
                .retry_at
                .map(|t| t.saturating_duration_since(Instant::now()).as_millis() as u64),
            vault_today: self.reads().and_then(|r| {
                let (processes, references) = r.today();
                (processes > 0 || p.stopped.is_some()).then(|| theseus_protocol::VaultToday {
                    processes,
                    references,
                    ceiling: p.ceiling.unwrap_or_else(pace::default_vault_reads_per_day),
                    stopped: p.stopped.clone(),
                })
            }),
            outside_vault: self
                .outside
                .iter()
                .map(|(name, s)| SecretSource {
                    name: name.clone(),
                    kind: s.as_str().into(),
                })
                .collect(),
        }
    }
}

impl fmt::Debug for SecretBoard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretBoard")
            .field("status", &self.status().summary())
            .finish()
    }
}

/// Fetch `names` from `refs` (config name → reference) once: each distinct
/// reference is fetched once, and each name takes its `#label` line. An
/// `env:` or `file:` entry is read here first, with no `op` call. The method
/// is the vault's (`inject`, …), `local` when every entry was read here, or
/// the vault's with ` + local` when some were. The vault's refusal, when it
/// refused.
async fn round_of(
    refs: &BTreeMap<String, String>,
    names: &[String],
    fetch: &dyn Fetch,
) -> (
    BTreeMap<String, Result<Secret, String>>,
    String,
    Option<Refused>,
) {
    let mut out = BTreeMap::new();
    let mut parsed = Vec::new();
    let mut distinct: Vec<String> = Vec::new();
    let mut local = false;
    for name in names {
        if let Some(v) = refs.get(name).and_then(|raw| local_value(raw)) {
            out.insert(name.clone(), v);
            local = true;
            continue;
        }
        match refs.get(name).map(|raw| SecretRef::parse(raw)) {
            Some(Ok(r)) => {
                let i = match distinct.iter().position(|d| d == r.op_ref()) {
                    Some(i) => i,
                    None => {
                        distinct.push(r.op_ref().to_string());
                        distinct.len() - 1
                    }
                };
                parsed.push((name.clone(), r, i));
            }
            Some(Err(e)) => {
                out.insert(name.clone(), Err(format!("{e:#}")));
            }
            None => {
                out.insert(name.clone(), Err("no such [secrets] entry".into()));
            }
        }
    }
    if distinct.is_empty() {
        return (out, if local { "local" } else { "" }.to_string(), None);
    }
    let mut fetched = fetch.fetch(&distinct).await;
    if local {
        fetched.method.push_str(" + local");
    }
    for (name, r, i) in parsed {
        let v = match fetched.values.get(i) {
            Some(Ok(raw)) => r
                .select(raw.to_string())
                .map(Secret::new)
                .map_err(|e| format!("{e:#}")),
            // A refusal's fixed words stand alone (round 2): no `op` word and
            // nothing else rides with them.
            Some(Err(e)) if fetched.refused_each.get(i).copied().flatten().is_some() => {
                Err(e.clone())
            }
            Some(Err(e)) => Err(format!("{}: {e}", r.as_str())),
            None => Err(format!("{}: no value returned", r.as_str())),
        };
        out.insert(name, v);
    }
    (out, fetched.method, fetched.refused)
}

/// [`round_of`] without the refusal, for the tests that read a round's values.
#[cfg(test)]
async fn round(
    refs: &BTreeMap<String, String>,
    names: &[String],
    fetch: &dyn Fetch,
) -> (BTreeMap<String, Result<Secret, String>>, String) {
    let (out, method, _) = round_of(refs, names, fetch).await;
    (out, method)
}

/// Resolve every entry of `refs` (config name → reference) into `board`:
/// one round for all of them, then, for any that failed, another at the
/// pace of [`pace::LADDER`] until each resolves. Runs in the background;
/// nothing on the path to serving waits for it.
pub async fn resolve_into(
    board: Arc<SecretBoard>,
    refs: BTreeMap<String, String>,
    fetch: Arc<dyn Fetch>,
) {
    let pace = Pace::daemon(board.clock());
    resolve_with(board, refs, fetch, pace).await;
}

/// [`resolve_into`] at `pace`: the daemon's, or a test's.
pub(crate) async fn resolve_with(
    board: Arc<SecretBoard>,
    refs: BTreeMap<String, String>,
    fetch: Arc<dyn Fetch>,
    pace: Pace,
) {
    board.progress.lock().unwrap().ceiling = Some(pace.ceiling);
    let mut pending: Vec<String> = refs.keys().cloned().collect();
    let mut step = 0;
    loop {
        // Nothing pending ends at once, as on the base (round 3).
        if pending.is_empty() {
            return;
        }
        let n = vault_refs(&refs, &pending);
        let worst = pace::worst_case(n);
        if board.reads().is_some() && worst > pace.ceiling {
            fail_too_many(&board, &refs, &mut pending, n, pace.ceiling);
            continue;
        }
        // A round that asks the vault for nothing needs no room in it.
        if worst > 0 {
            wait_for_room(&board, worst, &pace).await;
        }
        let refused = one_round(&board, &refs, &mut pending, fetch.as_ref()).await;
        if pending.is_empty() {
            return;
        }
        let wait = refused.map_or_else(|| pace.wait(step), Refused::wait);
        step += 1;
        if let Some(r) = refused {
            tracing::warn!(
                refusal = r.word(),
                wait_s = wait.as_secs(),
                "the vault refused; it is asked again after the wait"
            );
        }
        board.retry_at(Instant::now() + wait);
        tracing::warn!(secrets = ?pending, retry_in_s = wait.as_secs(), "secrets failed; their consumers wait, and they are fetched again");
        pace.clock.sleep(wait).await;
    }
}

/// One round over `pending`, published; `pending` becomes what failed. The
/// vault's refusal, when it refused.
async fn one_round(
    board: &SecretBoard,
    refs: &BTreeMap<String, String>,
    pending: &mut Vec<String>,
    fetch: &dyn Fetch,
) -> Option<Refused> {
    board.go_on();
    board.begin_round();
    let t0 = Instant::now();
    let (results, method, refused) = round_of(refs, pending, fetch).await;
    let failed: Vec<String> = results
        .iter()
        .filter(|(_, r)| r.is_err())
        .map(|(n, _)| n.clone())
        .collect();
    for (name, r) in &results {
        match r {
            Ok(v) => tracing::info!(secret = %name, bytes = v.len(), "resolved"),
            Err(e) => tracing::warn!(secret = %name, error = %e, "did not resolve"),
        }
    }
    tracing::info!(
        ms = t0.elapsed().as_millis() as u64,
        method = %method,
        fetched = results.len(),
        failed = failed.len(),
        "secrets round"
    );
    board.publish(results, &method);
    *pending = failed;
    refused
}

/// Before every round, the first included (round 2): room in the day's
/// ceiling for this round's worst case (`pace::worst_case`), so the daemon's
/// automatic reads never pass it. Without room, the rounds wait for the next
/// civil midnight, and look again on every wake, at least
/// `pace::DAY_WAKE_FLOOR` apart. The refusal's or the ladder's wait has
/// already been slept when this runs, so of the two deadlines the later wins.
async fn wait_for_room(board: &SecretBoard, worst: u32, pace: &Pace) {
    let Some(reads) = board.reads() else {
        return;
    };
    loop {
        let entries = reads.today().1;
        if entries.saturating_add(worst) <= pace.ceiling {
            return;
        }
        let now = pace.clock.now_ms();
        let clock = pace.clock.clone();
        let midnight = pace::next_civil_midnight(now, &|ms| clock.offset_secs(ms));
        let wait = Duration::from_millis(midnight.saturating_sub(now)).max(pace::DAY_WAKE_FLOOR);
        board.stop(format!(
            "retries stopped: the daemon read {entries} vault entries today, and the next round could read \
             {worst} more, past the day's {}; what failed is fetched again after midnight, or when Theseus \
             is next started",
            pace.ceiling
        ));
        board.retry_at(Instant::now() + wait);
        pace.clock.sleep(wait).await;
    }
}

/// A round that can never fit the day's ceiling, its worst case past the
/// whole of it (round 3: 1,001 distinct references would be 2,002 entries):
/// its vault entries fail at once in fixed words and are not fetched again in
/// this process, so health and `theseusd check` settle instead of waiting for
/// a midnight that never makes room. The batch is not split and the ceiling
/// is not relaxed; the entries from outside the vault stay pending and resolve.
fn fail_too_many(
    board: &SecretBoard,
    refs: &BTreeMap<String, String>,
    pending: &mut Vec<String>,
    n: usize,
    ceiling: u32,
) {
    let why = format!(
        "more vault entries than the daemon reads in a day: {n} distinct references, the day's \
         ceiling is {ceiling}"
    );
    let (vault, local): (Vec<String>, Vec<String>) = pending
        .drain(..)
        .partition(|name| refs.get(name).is_some_and(|r| !is_local(r)));
    tracing::warn!(
        entries = vault.len(),
        references = n,
        ceiling,
        "more vault entries than the daemon reads in a day; they are not fetched"
    );
    let failed = vault.into_iter().map(|name| (name, Err(why.clone())));
    board.publish(failed.collect(), "none: too many vault entries");
    *pending = local;
}

/// The distinct vault references among `pending`: what one round asks `op`
/// for (an entry from outside the vault costs no read).
fn vault_refs(refs: &BTreeMap<String, String>, pending: &[String]) -> usize {
    let mut seen: Vec<String> = Vec::new();
    for name in pending {
        let parsed = refs
            .get(name)
            .filter(|raw| !is_local(raw))
            .map(|raw| SecretRef::parse(raw));
        if let Some(Ok(r)) = parsed {
            if !seen.iter().any(|s| s == r.op_ref()) {
                seen.push(r.op_ref().to_string());
            }
        }
    }
    seen.len()
}

fn which(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(bin))
        .find(|p| p.is_file())
}

/// Fetchers for tests: a scripted vault whose answers can wait on a gate.
#[cfg(test)]
pub mod fake {
    use super::*;

    /// Answers each reference from `values` (a missing one fails), after
    /// `gate` opens if there is one; counts its fetches.
    pub struct FakeVault {
        pub values: BTreeMap<String, String>,
        pub gate: Option<tokio::sync::watch::Receiver<bool>>,
        pub fetches: std::sync::atomic::AtomicU32,
    }

    impl FakeVault {
        pub fn new(values: &[(&str, &str)]) -> Self {
            Self {
                values: values
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                gate: None,
                fetches: Default::default(),
            }
        }
        /// Answers only once the returned sender sends `true`; never, if it never does.
        pub fn gated(values: &[(&str, &str)]) -> (Self, tokio::sync::watch::Sender<bool>) {
            let (tx, rx) = tokio::sync::watch::channel(false);
            let mut v = Self::new(values);
            v.gate = Some(rx);
            (v, tx)
        }
    }

    impl Fetch for FakeVault {
        fn fetch<'a>(&'a self, refs: &'a [String]) -> BoxFuture<'a, Fetched> {
            Box::pin(async move {
                self.fetches
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if let Some(mut g) = self.gate.clone() {
                    let _ = g.wait_for(|open| *open).await;
                }
                Fetched {
                    values: refs
                        .iter()
                        .map(|r| {
                            self.values
                                .get(r)
                                .map(|v| Zeroizing::new(v.clone()))
                                .ok_or_else(|| format!("no item at {r}"))
                        })
                        .collect(),
                    method: "fake".into(),
                    refused: None,
                    refused_each: Vec::new(),
                }
            })
        }
    }
}

fn warn_if_short(name: &str, value: &Secret) {
    if !crate::scrub::protectable(value.expose()) {
        tracing::warn!(secret = %name, "resolved secret is shorter than eight bytes and is not redacted at exits");
    }
}

#[cfg(test)]
mod tests_pace;
#[cfg(test)]
mod tests_token;

#[cfg(test)]
mod tests_stall;

#[cfg(test)]
mod tests {
    use super::fake::FakeVault;
    use super::*;

    #[test]
    fn parses_refs_with_spaces() {
        let r = SecretRef::parse("op://Harbor Team/model api key/notesPlain").unwrap();
        assert_eq!(r.vault, "Harbor Team");
        assert_eq!(r.item, "model api key");
        assert_eq!(r.path, "notesPlain");
    }

    #[test]
    fn line_label_selects_one_line_of_a_note() {
        let r = SecretRef::parse("op://V/second model key/notesPlain#api key value").unwrap();
        assert_eq!(r.op_ref(), "op://V/second model key/notesPlain");
        let note = "name: zai\napi key id: abc\nApi Key Value:  id.secret \n".to_string();
        assert_eq!(r.select(note).unwrap(), "id.secret");
        let missing = SecretRef::parse("op://V/i/notesPlain#nope").unwrap();
        let e = missing.select("a: 1\nb: 2".into()).unwrap_err().to_string();
        assert!(e.contains("labels present: a, b"));
        let plain = SecretRef::parse("op://V/i/notesPlain").unwrap();
        assert_eq!(plain.select("raw".into()).unwrap(), "raw");
    }

    #[tokio::test]
    async fn env_and_file_entries_resolve_without_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("key");
        std::fs::write(&file, "tv-file-7f3a9c\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let open = dir.path().join("open");
        std::fs::write(&open, "x").unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o644)).unwrap();
        // A variable every test process has, so the test changes no one's
        // environment.
        let path_var = std::env::var("PATH").unwrap();
        let refs: BTreeMap<String, String> = [
            ("a", "env:PATH".to_string()),
            ("b", format!("file:{}", file.display())),
            ("c", format!("file:{}", open.display())),
            ("d", "env:THESEUS_N88G_UNSET".to_string()),
            ("e", "op://v/i/f".to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let names: Vec<String> = refs.keys().cloned().collect();
        let reader = OpReader::absent("a container with no vault".into());
        let (out, method) = round(&refs, &names, &reader).await;
        assert_eq!(out["a"].as_ref().unwrap().expose(), path_var.trim());
        assert_eq!(out["b"].as_ref().unwrap().expose(), "tv-file-7f3a9c");
        let c = out["c"].as_ref().unwrap_err();
        assert!(c.contains("has mode 644") && !c.contains("token"), "{c}");
        assert!(out["d"].as_ref().unwrap_err().contains("unset or empty"));
        assert!(out["e"]
            .as_ref()
            .unwrap_err()
            .contains("no 1Password access"));
        assert!(method.ends_with(" + local"), "{method}");
        // Only local entries: the method says so, and no fetch is made.
        let local: BTreeMap<String, String> = refs.clone().into_iter().take(2).collect();
        let vault = fake::FakeVault::new(&[]);
        let names: Vec<String> = local.keys().cloned().collect();
        let (out, method) = round(&local, &names, &vault).await;
        assert_eq!((out.len(), method.as_str()), (2, "local"));
        assert_eq!(vault.fetches.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// theseus-n88g.1: health names each secret from outside the vault with
    /// its source, never its value, and `new`'s board names none.
    #[tokio::test]
    async fn the_board_names_the_secrets_from_outside_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("db");
        std::fs::write(&file, "tv-db-7f3a9c").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let refs: BTreeMap<String, String> = [
            ("anthropic_api_key", "env:PATH".to_string()),
            ("db", format!("file:{}", file.display())),
            ("zai_api_key", "op://Test/zai/credential".to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let board = SecretBoard::for_config(&refs, Instant::now());
        let outside: Vec<(String, String)> = board
            .status()
            .outside_vault
            .into_iter()
            .map(|s| (s.name, s.kind))
            .collect();
        assert_eq!(
            outside,
            [
                ("anthropic_api_key".to_string(), "env".to_string()),
                ("db".to_string(), "file".to_string())
            ]
        );
        let vault = fake::FakeVault::new(&[("op://Test/zai/credential", "tv-zai-7f3a9c")]);
        // Every entry resolves, so this is one round.
        resolve_into(board.clone(), refs, Arc::new(vault)).await;
        let st = board.status();
        assert_eq!((st.state.as_str(), st.ready.len()), ("ready", 3), "{st:?}");
        assert_eq!(st.method.as_deref(), Some("fake + local"));
        let json = serde_json::to_string(&st).unwrap();
        for value in [
            "tv-db-7f3a9c",
            "tv-zai-7f3a9c",
            std::env::var("PATH").unwrap().trim(),
        ] {
            assert!(!json.contains(value), "a value in health: {json}");
        }
        let plain = SecretBoard::new(["k".to_string()], Instant::now());
        assert!(plain.status().outside_vault.is_empty());
    }

    /// theseus-n88g.1: an `env:` entry names a variable, and a `file:` entry
    /// a path that does not depend on where the daemon was started.
    #[test]
    fn a_local_entry_is_checked_for_its_form() {
        for good in [
            "env:ANTHROPIC_API_KEY",
            "env:_k1",
            "file:/run/secrets/key",
            "file:~/.config/theseus/key",
            "file:$CREDENTIALS_DIRECTORY/key",
            "op://v/i/f",
        ] {
            check_local(good).unwrap_or_else(|e| panic!("{good}: {e:#}"));
        }
        for bad in [
            "env:",
            "env:1KEY",
            "env:A-B",
            "env:A B",
            "file:",
            "file:key.txt",
        ] {
            assert!(check_local(bad).is_err(), "{bad}");
        }
        assert_eq!(Source::of("env:X"), Source::Env);
        assert_eq!(Source::of("file:/x"), Source::File);
        assert_eq!(Source::of("op://v/i/f"), Source::Vault);
        assert!(is_local("file:/x") && !is_local("op://v/i/f"));
    }

    #[test]
    fn rejects_short_refs() {
        assert!(SecretRef::parse("op://vault/item").is_err());
        assert!(SecretRef::parse("vault/item/field").is_err());
    }

    #[test]
    fn secret_debug_hides_value() {
        let s = Secret::new("sk-ant-very-secret".into());
        assert!(!format!("{s:?}").contains("secret"));
    }

    /// `op inject`'s output splits back into one value per reference, a
    /// multi-line note included, and anything else is refused.
    #[test]
    fn injected_output_splits_at_its_boundaries() {
        let b = "--theseus-x-";
        let text = format!("{b}0\nfirst\n{b}1\nline one\nline two\n{b}2\n\n{b}end\n");
        let v = split_injected(&text, b, 3).unwrap();
        let v: Vec<&str> = v.iter().map(|s| s.as_str()).collect();
        assert_eq!(v, ["first", "line one\nline two", ""]);
        assert!(split_injected("garbage", b, 1).is_none());
        assert!(split_injected(&format!("{b}0\nno end"), b, 1).is_none());
    }

    /// theseus-h66v4.5: a resolved value is trimmed however it was obtained, because
    /// it rides unmodified in a request header, and a header refuses a newline. The
    /// expected values are literals typed here, never read from a vault.
    fn padded_op(dir: &std::path::Path) -> OpReader {
        use std::os::unix::fs::PermissionsExt;
        let op_bin = dir.join("op");
        // A stored value that ends in a newline of its own, as a note's field does,
        // whether or not `op` adds one.
        std::fs::write(
            &op_bin,
            r#"#!/bin/sh
case "$1" in
  read) printf 'made-up-read-value\n' ;;
  inject) awk '/^\{\{ .* \}\}$/ { n++; printf "made-up-inject-%d\n\n", n; next } { print }' ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        std::fs::set_permissions(&op_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        OpReader {
            token: Secret::new("test-not-a-token".into()),
            op_bin,
            token_file: None,
            absent: None,
            reads: VaultReads::new(Arc::new(pace::SystemClock)),
            timeout: OP_TIMEOUT,
        }
    }

    #[test]
    fn a_variable_and_a_file_resolve_trimmed() {
        use std::os::unix::fs::PermissionsExt;
        std::env::set_var("THESEUS_H66V45_PADDED", "  made-up-env-value \n");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("key");
        std::fs::write(&file, "\n  made-up-file-value\t\n\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let env = local_value("env:THESEUS_H66V45_PADDED").unwrap().unwrap();
        assert_eq!(env.expose(), "made-up-env-value");
        let got = local_value(&format!("file:{}", file.display()))
            .unwrap()
            .unwrap();
        assert_eq!(got.expose(), "made-up-file-value");
    }

    #[tokio::test]
    async fn an_op_read_resolves_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        let reader = padded_op(dir.path());
        let r = SecretRef::parse("op://V/item/notesPlain").unwrap();
        let got = reader.read(&r).await.unwrap();
        assert_eq!(got.expose(), "made-up-read-value");
        let raw = reader.read_raw(r.op_ref()).await.unwrap();
        assert_eq!(raw.as_str(), "made-up-read-value");
    }

    #[tokio::test]
    async fn an_op_read_of_only_whitespace_is_an_empty_value() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let reader = padded_op(dir.path());
        std::fs::write(&reader.op_bin, "#!/bin/sh\nprintf ' \\n'\n").unwrap();
        std::fs::set_permissions(&reader.op_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = reader.read_raw("op://V/item/notesPlain").await.unwrap_err();
        assert_eq!(e, "op returned an empty value");
    }

    #[tokio::test]
    async fn an_op_inject_resolves_each_value_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        let reader = padded_op(dir.path());
        let refs = vec![
            "op://V/one/notesPlain".to_string(),
            "op://V/two/notesPlain".to_string(),
        ];
        let Ok(got) = reader.inject(&refs).await else {
            panic!("op inject failed");
        };
        let got: Vec<&str> = got.iter().map(|s| s.as_str()).collect();
        assert_eq!(got, ["made-up-inject-1", "made-up-inject-2"]);
    }

    /// The template's own newline is not in a slice (the boundary search starts at
    /// it); a value's own trailing newline is, until the slice is trimmed.
    #[test]
    fn a_slice_keeps_no_trailing_whitespace_of_the_value() {
        let b = "--theseus-x-";
        let text = format!("{b}0\nmade-up-a\n\n{b}1\n  made-up-b \n\n\n{b}end\n");
        let v = split_injected(&text, b, 2).unwrap();
        let v: Vec<&str> = v.iter().map(|s| s.as_str()).collect();
        assert_eq!(v, ["made-up-a", "made-up-b"]);
    }

    #[tokio::test]
    async fn a_round_resolves_a_fetched_value_trimmed() {
        let refs = refs(&[
            ("plain", "op://V/plain/notesPlain"),
            ("line", "op://V/note/notesPlain#key"),
        ]);
        let vault = fake::FakeVault::new(&[
            ("op://V/plain/notesPlain", "made-up-plain\n"),
            ("op://V/note/notesPlain", "title: x\nkey: made-up-line \n"),
        ]);
        let names: Vec<String> = refs.keys().cloned().collect();
        let (out, _) = round(&refs, &names, &vault).await;
        assert_eq!(out["plain"].as_ref().unwrap().expose(), "made-up-plain");
        assert_eq!(out["line"].as_ref().unwrap().expose(), "made-up-line");
    }

    /// A trim takes the ends of a value and nothing else: a secret that holds
    /// spaces, tabs or newlines inside (a passphrase, a multi-line key) comes out
    /// whole on every path an `op` value takes, with its padding gone. The value
    /// is a literal typed here, and every other test's is a single token, which a
    /// trim that also ate the inside would pass.
    #[tokio::test]
    async fn a_trim_takes_the_ends_of_a_value_and_keeps_the_whitespace_inside_it() {
        use std::os::unix::fs::PermissionsExt;
        let inside = "made-up first  line\n\tmade-up second line\nmade-up last line";
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("value.txt"), format!("\n  {inside}\t\n\n")).unwrap();
        let reader = padded_op(dir.path());
        std::fs::write(
            &reader.op_bin,
            "#!/bin/sh\ncat \"$(dirname \"$0\")/value.txt\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&reader.op_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let r = SecretRef::parse("op://V/item/notesPlain").unwrap();
        assert_eq!(reader.read(&r).await.unwrap().expose(), inside);
        assert_eq!(reader.read_raw(r.op_ref()).await.unwrap().as_str(), inside);

        let b = "--theseus-x-";
        let text = format!("{b}0\n  {inside}\t\n\n{b}end\n");
        let v = split_injected(&text, b, 1).unwrap();
        assert_eq!(v[0].as_str(), inside);

        let refs = refs(&[
            ("plain", "op://V/plain/notesPlain"),
            ("line", "op://V/note/notesPlain#key"),
        ]);
        let padded = format!("\n  {inside}\t\n");
        let vault = fake::FakeVault::new(&[
            ("op://V/plain/notesPlain", padded.as_str()),
            (
                "op://V/note/notesPlain",
                "title: x\nkey:  made-up  spaced\tvalue \n",
            ),
        ]);
        let names: Vec<String> = refs.keys().cloned().collect();
        let (out, _) = round(&refs, &names, &vault).await;
        assert_eq!(out["plain"].as_ref().unwrap().expose(), inside);
        assert_eq!(
            out["line"].as_ref().unwrap().expose(),
            "made-up  spaced\tvalue"
        );
    }

    /// theseus-h66v4.5: the trim belongs to a resolved secret, not to everything the
    /// reader returns. The config note is a document, compared byte for byte against
    /// what was written, so the doorway the daemon reads it through keeps every byte,
    /// a trailing newline included. The note is a literal typed here.
    #[tokio::test]
    async fn the_config_note_read_through_the_reader_keeps_its_bytes() {
        use crate::config_gate::ReadNote;
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let note = "\n[made_up]\nkey = 1\n\n# a made-up comment\n";
        std::fs::write(dir.path().join("note.txt"), note).unwrap();
        let mut reader = padded_op(dir.path());
        std::fs::write(
            &reader.op_bin,
            "#!/bin/sh\ncat \"$(dirname \"$0\")/note.txt\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&reader.op_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        reader.absent = None;
        let reference = "op://V/note/notesPlain";
        let got = reader.read_note(reference).await.unwrap();
        assert!(
            got.ends_with('\n'),
            "the stored note ends in a newline: {got:?}"
        );
        assert_eq!(got, note);
        // The same reference as a secret is trimmed: both halves of the boundary.
        let r = SecretRef::parse(reference).unwrap();
        assert_eq!(reader.read(&r).await.unwrap().expose(), note.trim());
    }

    #[tokio::test]
    async fn a_document_read_is_whole_and_a_field_of_it_is_a_trimmed_value() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let note = "title: x\nkey: made-up-line \n\n";
        std::fs::write(dir.path().join("note.txt"), note).unwrap();
        let reader = padded_op(dir.path());
        std::fs::write(
            &reader.op_bin,
            "#!/bin/sh\ncat \"$(dirname \"$0\")/note.txt\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&reader.op_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let whole = SecretRef::parse("op://V/note/notesPlain").unwrap();
        assert_eq!(reader.read_document(&whole).await.unwrap(), note);
        let field = SecretRef::parse("op://V/note/notesPlain#key").unwrap();
        assert_eq!(reader.read_document(&field).await.unwrap(), "made-up-line");
    }

    #[test]
    fn op_errors_lose_their_timestamp_prefix() {
        let e = op_error(b"[ERROR] 2026/09/29 08:58:19 could not find item x\n");
        assert_eq!(e, "could not find item x");
        assert_eq!(op_error(b"plain"), "plain");
    }

    /// An `op` that refuses at once, before it reads the template, is
    /// named by its own words, not by the pipe it closed (theseus-f6f5). The
    /// template here is past a pipe's 64 KiB, so its write always meets the
    /// closed pipe, however the two processes are scheduled.
    #[tokio::test]
    async fn an_op_that_refuses_before_reading_its_template_is_named_by_its_stderr() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let op_bin = dir.path().join("op");
        std::fs::write(
            &op_bin,
            "#!/bin/sh\necho '[ERROR] 2026/10/03 12:00:00 the vault is sealed' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&op_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let reader = OpReader {
            token: Secret::new("test-not-a-token".into()),
            op_bin,
            token_file: None,
            absent: None,
            reads: VaultReads::new(Arc::new(pace::SystemClock)),
            timeout: OP_TIMEOUT,
        };
        let refs: Vec<String> = (0..2000)
            .map(|i| format!("op://Harbor/item-{i:04}/notesPlain"))
            .collect();
        match reader.inject(&refs).await {
            Err(InjectFailed::Error(why)) => assert_eq!(why, "the vault is sealed"),
            Err(InjectFailed::TimedOut) => panic!("timed out"),
            Ok(_) => panic!("op refused, yet values came back"),
        }
    }

    fn refs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// The board starts resolving, settles each secret as its round ends,
    /// names a failure, and fetches a reference two names share only once.
    #[tokio::test]
    async fn the_board_resolves_in_the_background_and_names_a_failure() {
        let refs = refs(&[
            ("key", "op://V/key/notesPlain"),
            ("id", "op://V/aws/notesPlain#id"),
            ("secret", "op://V/aws/notesPlain#secret"),
            ("gone", "op://V/nothing/notesPlain"),
        ]);
        let (vault, open) = FakeVault::gated(&[
            ("op://V/key/notesPlain", "k-123456789"),
            ("op://V/aws/notesPlain", "id: AKIA0000\nsecret: s3cr3tvalue"),
        ]);
        let vault = Arc::new(vault);
        let board = SecretBoard::new(refs.keys().cloned(), Instant::now());
        assert_eq!(board.status().state, "resolving");
        tokio::spawn(resolve_into(board.clone(), refs, vault.clone()));
        assert!(matches!(
            board.wait("key", Duration::from_millis(50)).await,
            Waited::Resolving
        ));
        open.send(true).unwrap();
        match board.wait("key", Duration::from_secs(5)).await {
            Waited::Ready(s) => assert_eq!(s.expose(), "k-123456789"),
            w => panic!("{w:?}"),
        }
        board.wait_settled(Duration::from_secs(5)).await.unwrap();
        assert_eq!(board.get("secret").unwrap().expose(), "s3cr3tvalue");
        let st = board.status();
        assert_eq!(st.state, "failed");
        assert_eq!(st.summary(), "failed gone");
        assert!(
            st.failed[0].error.contains("no item at op://V/nothing"),
            "{st:?}"
        );
        assert_eq!(st.ready, ["id", "key", "secret"]);
        assert!(st.retry_in_ms.is_some(), "a failure is retried");
        assert_eq!(
            vault.fetches.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "one fetch for the round"
        );
        assert!(matches!(
            board.wait("gone", Duration::from_secs(1)).await,
            Waited::Failed(_)
        ));
        assert!(matches!(
            board.wait("unknown", Duration::from_secs(1)).await,
            Waited::Absent
        ));
    }

    /// A secret that failed is fetched again, and resolves when the vault
    /// has it.
    #[tokio::test]
    async fn a_failed_secret_is_fetched_again() {
        struct Flaky(std::sync::atomic::AtomicU32);
        impl Fetch for Flaky {
            fn fetch<'a>(&'a self, refs: &'a [String]) -> BoxFuture<'a, Fetched> {
                let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Box::pin(async move {
                    Fetched {
                        values: refs
                            .iter()
                            .map(|_| {
                                if n == 0 {
                                    Err("network down".to_string())
                                } else {
                                    Ok(Zeroizing::new("v-123456789".to_string()))
                                }
                            })
                            .collect(),
                        method: "fake".into(),
                        refused: None,
                        refused_each: Vec::new(),
                    }
                })
            }
        }
        let board = SecretBoard::new(["k".to_string()], Instant::now());
        let flaky = Arc::new(Flaky(Default::default()));
        tokio::spawn(resolve_with(
            board.clone(),
            refs(&[("k", "op://V/k/f")]),
            flaky.clone(),
            Pace {
                ladder: vec![Duration::from_millis(20)],
                jitter: false,
                ceiling: u32::MAX,
                clock: Arc::new(pace::SystemClock),
            },
        ));
        assert!(matches!(
            board.wait("k", Duration::from_secs(1)).await,
            Waited::Failed(_)
        ));
        let mut rx = board.subscribe();
        rx.wait_for(|m| matches!(m.get("k"), Some(SecretState::Ready(_))))
            .await
            .unwrap();
        assert_eq!(board.status().state, "ready");
        assert_eq!(board.status().rounds, 2);
    }

    /// A test's reader between a publish's send and its return.
    type Hook = Box<dyn Fn(&SecretBoard)>;

    thread_local! {
        /// The hook, on the publishing thread (theseus-5ihy's forced
        /// interleaving).
        static AFTER_SEND: std::cell::RefCell<Option<Hook>> =
            const { std::cell::RefCell::new(None) };
    }

    /// Called by `publish` once its states are sent.
    pub(super) fn published(board: &SecretBoard) {
        AFTER_SEND.with(|h| {
            if let Some(f) = h.borrow().as_ref() {
                f(board);
            }
        });
    }

    /// A waiter on another thread, woken by the round's send, reads the board
    /// before the publish returns: it sees the round's method, count, and
    /// settle time with the settled states, never a settled board without
    /// them (theseus-5ihy: `check` once said "8 secret(s) resolved in 0 ms
    /// (nothing to fetch)"). The publish holds until the waiter has read.
    #[test]
    fn a_waiter_woken_by_a_publish_reads_its_method_and_time() {
        let board = SecretBoard::new(["a".to_string(), "b".to_string()], Instant::now());
        let (tx, rx) = std::sync::mpsc::channel();
        let w = board.clone();
        let waiter = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(w.settle_all());
            tx.send(w.status()).unwrap();
        });
        let seen = Arc::new(Mutex::new(None));
        let into = seen.clone();
        AFTER_SEND.with(|h| {
            *h.borrow_mut() = Some(Box::new(move |_| {
                let st = rx
                    .recv_timeout(Duration::from_secs(30))
                    .expect("the waiter read");
                *into.lock().unwrap() = Some(st);
            }));
        });
        let results = ["a", "b"]
            .into_iter()
            .map(|n| (n.to_string(), Ok(Secret::new(format!("v-{n}-5ihy")))))
            .collect();
        board.publish(results, "inject");
        AFTER_SEND.with(|h| h.borrow_mut().take());
        waiter.join().unwrap();
        let st = seen.lock().unwrap().take().expect("the hook ran");
        assert_eq!(st.state, "ready", "{st:?}");
        assert_eq!(st.ready, ["a", "b"]);
        assert_eq!(st.method.as_deref(), Some("inject"), "{st:?}");
        assert_eq!(st.rounds, 1, "{st:?}");
        assert!(st.settled_ms.is_some(), "{st:?}");
    }

    #[test]
    fn short_resolved_values_are_named_in_health_without_their_values() {
        let board = SecretBoard::empty();
        board.publish(
            BTreeMap::from([("pin".into(), Ok(Secret::new("123456".into())))]),
            "test",
        );
        let status = board.status();
        assert_eq!(status.unprotected, ["pin"]);
        assert!(!serde_json::to_string(&status).unwrap().contains("123456"));
        assert!(board.get("pin").is_some());
        board.hold("pin", Secret::new("long-enough-value".into()));
        assert!(board.status().unprotected.is_empty());
    }
}

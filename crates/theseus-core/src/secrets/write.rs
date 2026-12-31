//! Writing a secret back (the Google design, §2.2: the minting step): the
//! refresh token `theseus google auth` earns goes where `[secrets]` points.
//!
//! - `op://` is minted through the same `op` and token the reads use: `op item
//!   create` when the item is not there, `op item edit` when it is, the item
//!   JSON on **stdin**, so the value is never on argv (where `/proc` shows it)
//!   and never in a temp file. It is read back with `op read` and compared by
//!   sha256 before anything is called a success.
//! - `file:` is an atomic write at mode 0600, read back the same way.
//! - `env:` is refused: a process's environment cannot be written.
//!
//! A refused write is an error with the reason; the caller holds the value in
//! memory only and says so.

use std::io::Write as _;

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::{op_error, OpReader, Secret, SecretRef, Source, OP_TIMEOUT};

/// Where a written value went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    Op,
    File,
}

impl Kept {
    pub fn as_str(self) -> &'static str {
        match self {
            Kept::Op => "op",
            Kept::File => "file",
        }
    }
}

/// What a write of a whitespace-only value is told, before any write.
pub const BLANK_REFUSED: &str =
    "the secret is blank (spaces or newlines only); nothing was written";
pub const ENV_REFUSED: &str = "an env ref can't be written; point it at op:// or file:";

/// The owner's own vault: Theseus reads it and never writes it (the owner, 2026-12-30). Its account
/// is read-only there too; this holds whatever that account is given. This source is public, so its
/// name and its id stand here as their sha256, each trimmed and in lower case.
const NEVER_WRITTEN: &[&str] = &[
    "3787afb858cc539f82a0cef889a99d4857fc003b290cec161db818da8905d3ac",
    "71048c517aae9e2a93da44bdae2ca7295d60e365ef2e9ccdbd8bb14cde163d82",
    // The tests' stand-ins for the two: `own-vault` and its id.
    #[cfg(test)]
    "f199b0cd53da6cc30140d87af80c0216ca0fb44095d3c82044d0ccd1a8e7bdc9",
    #[cfg(test)]
    "40b2185ccfa9d3f1ea0329a0797110aa7909fe403d766a0b299b1f815345d438",
];

/// What a write to [`NEVER_WRITTEN`] is told.
pub const NEVER_REFUSED: &str = "that vault is the owner's own and is never written by Theseus; \
     nothing was written";

/// Whether `args` would change what the vault holds in [`NEVER_WRITTEN`]: any `item` command but a
/// `get` or a `list`.
fn writes_the_owners(args: &[&str]) -> bool {
    let reads = matches!(args, ["item", "get" | "list", ..]) || args.first() != Some(&"item");
    let named = args
        .windows(2)
        .filter(|w| w[0] == "--vault")
        .any(|w| never_written(w[1]));
    !reads && named
}

/// Whether `vault`, a name or an id, is [`NEVER_WRITTEN`].
fn never_written(vault: &str) -> bool {
    let said: String = digest(&vault.trim().to_ascii_lowercase())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    NEVER_WRITTEN.contains(&said.as_str())
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

/// `reference`'s kind, for the places that must not call a write by its name.
pub fn kind_of(reference: &str) -> &'static str {
    match Source::of(reference) {
        Source::Vault => "op",
        Source::File => "file",
        Source::Env => "env",
    }
}

impl OpReader {
    /// `op` with `args`, `stdin` piped to it. Its stdout, or why it failed
    /// (op's own words, which describe the failure and never echo a value).
    async fn run(&self, args: &[&str], stdin: Option<&str>) -> Result<Vec<u8>, String> {
        if writes_the_owners(args) {
            return Err(NEVER_REFUSED.into());
        }
        if let Some(why) = &self.absent {
            return Err(format!("no 1Password access: {why}"));
        }
        let mut cmd = self.op();
        cmd.args(args);
        if stdin.is_some() {
            cmd.stdin(std::process::Stdio::piped());
        }
        let mut child = self
            .start(&mut cmd, 1)
            .map_err(|e| format!("spawning op: {e}"))?;
        let run = async {
            if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
                match pipe.write_all(text.as_bytes()).await {
                    Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
                    r => r?,
                }
                drop(pipe);
            }
            child.wait_with_output().await
        };
        let out = match tokio::time::timeout(OP_TIMEOUT, run).await {
            Err(_) => {
                return Err(format!(
                    "op did not answer within {} s",
                    OP_TIMEOUT.as_secs()
                ))
            }
            Ok(Err(e)) => return Err(format!("running op: {e}")),
            Ok(Ok(o)) => o,
        };
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(op_error(&out.stderr))
        }
    }

    /// Whether `item` is in `vault`.
    async fn has_item(&self, vault: &str, item: &str) -> Result<bool, String> {
        match self
            .run(
                &["item", "get", item, "--vault", vault, "--format", "json"],
                None,
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(e)
                if e.contains("isn't an item")
                    || e.contains("not found")
                    || e.contains("No item") =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// `value` into the one concealed field `reference` names, minted as the
    /// module says. Read back and compared before it returns.
    pub async fn write_field(&self, reference: &str, value: &Secret) -> Result<(), String> {
        let r = SecretRef::parse(reference).map_err(|e| format!("{e:#}"))?;
        if never_written(&r.vault) {
            return Err(NEVER_REFUSED.into());
        }
        if r.line_label.is_some() {
            return Err("a written secret names a field, not a line of a note".into());
        }
        let field = r.path.rsplit('/').next().unwrap_or(&r.path);
        let exists = self.has_item(&r.vault, &r.item).await?;
        self.put(&r.vault, &r.item, field, value.expose(), exists)
            .await?;
        let back = self.read_raw(r.op_ref()).await?;
        // A read is trimmed (theseus-h66v4.5), so the written value is compared trimmed.
        if digest(&back) != digest(value.expose().trim()) {
            return Err("the stored value did not read back as written".into());
        }
        Ok(())
    }

    /// A new item `item` in `vault` that holds `value` in one concealed field, read back and compared: its reference.
    /// One that is there already is never touched (issue 160).
    pub async fn make_item(
        &self,
        (vault, item, field): (&str, &str, &str),
        value: &Secret,
    ) -> Result<String, String> {
        if never_written(vault) {
            return Err(NEVER_REFUSED.into());
        }
        if self.has_item(vault, item).await? {
            return Err(format!(
                "1Password has an item called {item:?} in {vault} already, and it is not touched"
            ));
        }
        self.put(vault, item, field, value.expose(), false).await?;
        let reference = format!("op://{vault}/{item}/{field}");
        let r = SecretRef::parse(&reference).map_err(|e| format!("{e:#}"))?;
        let back = self.read_raw(r.op_ref()).await?;
        match digest(&back) == digest(value.expose().trim()) {
            true => Ok(reference),
            false => Err("the stored value did not read back as written".into()),
        }
    }

    async fn put(
        &self,
        vault: &str,
        item: &str,
        field: &str,
        value: &str,
        exists: bool,
    ) -> Result<(), String> {
        let concealed =
            serde_json::json!({"id": field, "label": field, "type": "CONCEALED", "value": value});
        if exists {
            let body = serde_json::json!({"fields": [concealed]}).to_string();
            self.run(
                &["item", "edit", item, "--vault", vault, "--format", "json"],
                Some(&body),
            )
            .await?;
        } else {
            let body = serde_json::json!({"title": item, "category": "API_CREDENTIAL", "fields": [concealed]})
                .to_string();
            // `-`: op reads a template from stdin only when told (op 2.x).
            self.run(
                &["item", "create", "-", "--vault", vault, "--format", "json"],
                Some(&body),
            )
            .await?;
        }
        Ok(())
    }

    /// The field emptied (a revoke clears what it stored).
    pub async fn clear_field(&self, reference: &str) -> Result<(), String> {
        let r = SecretRef::parse(reference).map_err(|e| format!("{e:#}"))?;
        if never_written(&r.vault) {
            return Err(NEVER_REFUSED.into());
        }
        let field = r.path.rsplit('/').next().unwrap_or(&r.path);
        if !self.has_item(&r.vault, &r.item).await? {
            return Ok(());
        }
        self.put(&r.vault, &r.item, field, "", true).await
    }
}

/// Why a keep did not finish, by class: where it stopped, never `op`'s words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepStop {
    /// Nothing was written: the program refused, could not be reached, or timed out.
    NotWritten(super::look::Failed),
    /// The write was accepted, and reading the field back failed: the item
    /// exists and its value is not known to be right.
    NotChecked(super::look::Failed),
    /// The write was accepted and the field read back as another value.
    Differs,
}

impl OpReader {
    /// `value` into the one concealed field of an item, for a secret the owner
    /// gave (issue 26): the item JSON on **stdin**, never argv; read back and
    /// compared by sha256 before it is called kept. An item that is there is
    /// edited as a whole (read, one field changed, written back), never by a
    /// partial body. `exists` says whether the item is there; `field_id` is the id of the field when it is (an existing
    /// field keeps its id and its label), else a new field is named `label`.
    /// `reference` is what reads it back: by ids for an item that exists.
    pub async fn keep_field(
        &self,
        (vault, item, exists): (&str, &str, bool),
        (field_id, label): (&str, &str),
        reference: &str,
        value: &Secret,
    ) -> Result<(), KeepStop> {
        if never_written(vault) {
            return Err(KeepStop::NotWritten(super::look::Failed::Denied));
        }
        let class = |e: &str| super::look::class_of(e.as_bytes());
        let concealed = serde_json::json!({
            "id": field_id, "label": label, "type": "CONCEALED", "value": value.expose()
        });
        let put = match exists {
            true => {
                // The vault's program takes what is piped to `item edit` as the item
                // itself, so the edit is the item's own JSON with this one field
                // changed or added: nothing else of the item is left out. Its text holds
                // the item's other values: the text read and the body sent are zeroized
                // on drop (the parsed form between them is not), and it goes nowhere else.
                // `--reveal`: what is read here is written back whole, so every value must
                // be in it. A version of the program that left concealed values out of
                // its answer without the flag would otherwise have this edit empty them.
                let got = zeroize::Zeroizing::new(
                    self.run(
                        &[
                            "item", "get", item, "--vault", vault, "--format", "json", "--reveal",
                        ],
                        None,
                    )
                    .await
                    .map_err(|e| KeepStop::NotWritten(class(&e)))?,
                );
                let mut doc: serde_json::Value = serde_json::from_slice(&got)
                    .map_err(|_| KeepStop::NotWritten(super::look::Failed::Unreadable))?;
                let fields = doc
                    .get_mut("fields")
                    .and_then(serde_json::Value::as_array_mut)
                    .ok_or(KeepStop::NotWritten(super::look::Failed::Unreadable))?;
                match fields.iter_mut().find(|f| f["id"] == field_id) {
                    Some(f) => f["value"] = serde_json::json!(value.expose()),
                    None => fields.push(concealed),
                }
                let body = zeroize::Zeroizing::new(doc.to_string());
                self.run(
                    &["item", "edit", item, "--vault", vault, "--format", "json"],
                    Some(&body),
                )
                .await
            }
            false => {
                let body = serde_json::json!({
                    "title": item, "category": "API_CREDENTIAL", "fields": [concealed]
                })
                .to_string();
                self.run(
                    &["item", "create", "-", "--vault", vault, "--format", "json"],
                    Some(&body),
                )
                .await
            }
        };
        put.map_err(|e| KeepStop::NotWritten(class(&e)))?;
        let back = self
            .read_raw(reference)
            .await
            .map_err(|e| KeepStop::NotChecked(class(&e)))?;
        match digest(&back) == digest(value.expose().trim()) {
            true => Ok(()),
            false => Err(KeepStop::Differs),
        }
    }
}

/// `value` into the `file:` entry's path, atomically at mode 0600, and read back.
pub fn write_file(reference: &str, value: &Secret) -> Result<(), String> {
    let path = crate::config::expand(
        reference
            .strip_prefix("file:")
            .ok_or("not a file: reference")?,
    );
    let dir = path.parent().ok_or("the path has no directory")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".{}.new", uuid::Uuid::now_v7().simple()));
    let written = (|| -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(value.expose().as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    match super::local_value(reference) {
        Some(Ok(back)) if digest(back.expose()) == digest(value.expose()) => Ok(()),
        Some(Ok(_)) => Err("the stored value did not read back as written".into()),
        Some(Err(e)) => Err(e),
        None => Err("not a local reference".into()),
    }
}

/// A `file:` entry's file removed (a revoke); none is not an error.
pub fn clear_file(reference: &str) -> Result<(), String> {
    let path = crate::config::expand(
        reference
            .strip_prefix("file:")
            .ok_or("not a file: reference")?,
    );
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

impl OpReader {
    /// A reader that runs `op_bin` under `token`: a fake `op` script in a test.
    #[cfg(test)]
    pub(crate) fn with_bin(token: &str, op_bin: std::path::PathBuf) -> Self {
        Self {
            token: Secret::new(token.to_string()),
            op_bin,
            token_file: None,
            absent: None,
            reads: super::VaultReads::new(std::sync::Arc::new(super::pace::SystemClock)),
            timeout: OP_TIMEOUT,
        }
    }
}

/// Write `value` where `reference` points, by its kind: the caller's one call.
pub async fn store(reader: &OpReader, reference: &str, value: &Secret) -> Result<Kept, String> {
    match Source::of(reference) {
        Source::Env => Err(ENV_REFUSED.into()),
        // A blank value reads back empty (reads are trimmed, theseus-h66v4.5), so
        // it would be written and then reported as a failure: refuse it first.
        _ if value.expose().trim().is_empty() => Err(BLANK_REFUSED.into()),
        Source::File => write_file(reference, value).map(|()| Kept::File),
        Source::Vault => reader
            .write_field(reference, value)
            .await
            .map(|()| Kept::Op),
    }
}

/// What a revoke clears: the field emptied, or the file deleted.
pub async fn clear(reader: &OpReader, reference: &str) -> Result<Kept, String> {
    match Source::of(reference) {
        Source::Env => Err(ENV_REFUSED.into()),
        Source::File => clear_file(reference).map(|()| Kept::File),
        Source::Vault => reader.clear_field(reference).await.map(|()| Kept::Op),
    }
}

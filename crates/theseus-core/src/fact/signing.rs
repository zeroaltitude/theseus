//! The signing door's facts (issue 79, line 4; `crate::signing`): `signing.ready` once the daemon
//! has set the door up, or why it could not; `signing.preset` each time it presets the key's
//! passphrase into gpg-agent; `signing.signed` each signature a job had made through the door;
//! `signing.refused` each request the door refused. No row holds the passphrase, a hash, a
//! signature or a key's description: the key's id, counts, the asking process and the outcome.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;

use super::Fact;

/// The door is set up, or could not be (`signing.ready`): the key's id, whether masked jobs get the
/// door and where they find it, how many of the key's parts may sign, and why not when it is not.
pub struct SigningReady<'a> {
    pub key: &'a str,
    pub door: bool,
    pub at: Option<&'a str>,
    pub signing_parts: usize,
    pub why: Option<&'a str>,
}

impl Fact for SigningReady<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SigningReady);

    fn row(&self) -> Value {
        json!({"key": self.key, "door": self.door, "at": self.at,
            "signing_parts": self.signing_parts, "why": self.why})
    }
}

/// The daemon preset the key's passphrase into gpg-agent, or tried (`signing.preset`): why now
/// (`start`, once it serves; `locked`, a signature found the key locked), for how many of the key's
/// parts, and the agent's refusal when there was one.
pub struct SigningPreset<'a> {
    pub key: &'a str,
    pub parts: usize,
    pub because: &'a str,
    pub error: Option<&'a str>,
}

impl Fact for SigningPreset<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SigningPreset);

    fn row(&self) -> Value {
        json!({"key": self.key, "parts": self.parts, "because": self.because,
            "ok": self.error.is_none(), "error": self.error})
    }
}

/// A job had the key sign through the door (`signing.signed`): which part (its keygrip's first
/// eight digits), the asking process, and the agent's refusal when it refused.
pub struct SigningSigned<'a> {
    pub key: &'a str,
    pub part: &'a str,
    pub pid: Option<u32>,
    pub error: Option<&'a str>,
}

impl Fact for SigningSigned<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SigningSigned);

    fn row(&self) -> Value {
        json!({"key": self.key, "part": self.part, "pid": self.pid,
            "ok": self.error.is_none(), "error": self.error})
    }
}

/// The door refused a request (`signing.refused`): its command word, its first argument only when
/// that is a word of the protocol's own (`signing::filter::Refused`: a `GETINFO` or `SCD`
/// subcommand, never a keygrip, a cache id or data), the asking process, and the job it runs under
/// when one of this daemon's live job wrappers is among its ancestors (by the daemon's own registry
/// of the wrappers it spawned: the correlation id, which `tool.job_started` names with its session). Issue 102: the 05:33 refusals kept only
/// `GETINFO`, and which `GETINFO` could not be told.
pub struct SigningRefused<'a> {
    pub request: &'a str,
    pub arg: Option<&'a str>,
    pub pid: Option<u32>,
    pub job: Option<&'a str>,
}

impl Fact for SigningRefused<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SigningRefused);

    fn row(&self) -> Value {
        json!({"request": self.request, "arg": self.arg, "pid": self.pid, "job": self.job})
    }
}

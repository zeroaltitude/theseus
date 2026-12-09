//! How the daemon reaches a work host (issue 87; `docs/design/work-hosts.md` §2.3): the OpenSSH
//! client with no configuration file of anyone's and an explicit option set, the host's key
//! pinned by its fingerprint, the daemon's own key offered from its private agent and from
//! nowhere else. Pure: the argv and the parsing, so a test reads every option.
//!
//! - **The key** never appears here: the client is told the agent's socket and the PUBLIC half's
//!   file, which selects that key in the agent (`IdentityFile` with `IdentityAgent`), and
//!   `IdentitiesOnly` keeps every other identity (the login's own `~/.ssh` files) out.
//! - **The host key**: `ssh-keyscan` asks the host what keys it has, the daemon computes each
//!   one's SHA-256 fingerprint itself and keeps only the one that equals the pin ([`pick`]); the
//!   known-hosts file the client is given holds that key alone, under an alias, with
//!   `StrictHostKeyChecking=yes`, so the connection fails unless the host proves it holds the
//!   pinned key. A host whose keys are all different is quarantined, and no connection is made.
//! - **No forwarding of any kind**, no local command, no terminal, no password or keyboard
//!   prompt, a ten-second connect timeout, and `--` before the address, which [`is_address`]
//!   already keeps from reading as an option.
//!
//! The ControlMaster of the design's §2.3 comes with slice 3's transport: a probe every few
//! minutes needs none, and a lingering master would be a child nobody waits for.
//!
//! This file is on the keel list (`scripts/keel-guard.py`).
//!
//! [`is_address`]: crate::config::work_hosts::is_address

use std::path::Path;

use base64::Engine;
use sha2::{Digest, Sha256};

/// The connect timeout, in seconds, for the client and for `ssh-keyscan`.
pub const CONNECT_SECS: u64 = 10;

/// The key types asked of a host, best first.
pub const KEY_TYPES: &str = "ed25519,ecdsa,rsa";

/// The alias the known-hosts file names a host by, so the file holds no address.
pub fn alias(name: &str) -> String {
    format!("work-host-{name}")
}

/// What the client needs besides the verb: never a key.
pub struct Target<'a> {
    pub name: &'a str,
    pub address: &'a str,
    pub user: &'a str,
    /// The daemon's private agent's socket.
    pub agent: &'a Path,
    /// The public half of the key to offer, which selects it in the agent.
    pub public: &'a Path,
    /// The known-hosts file holding the pinned key alone, under [`alias`].
    pub known_hosts: &'a Path,
    /// The pinned key's type, as the host named it (`ssh-ed25519`).
    pub key_type: &'a str,
}

/// The algorithms that verify a host key of `key_type`: an RSA key is verified with SHA-2.
pub fn host_key_algorithms(key_type: &str) -> String {
    match key_type {
        "ssh-rsa" => "rsa-sha2-512,rsa-sha2-256".into(),
        other => other.into(),
    }
}

/// The client's arguments after the program's name, for `verb`.
pub fn argv(t: &Target<'_>, verb: &str) -> Vec<String> {
    let path = |p: &Path| p.display().to_string();
    let opts = [
        "BatchMode=yes".to_string(),
        "IdentitiesOnly=yes".into(),
        format!("IdentityAgent={}", path(t.agent)),
        format!("IdentityFile={}", path(t.public)),
        "PubkeyAuthentication=yes".into(),
        "PasswordAuthentication=no".into(),
        "KbdInteractiveAuthentication=no".into(),
        "HostbasedAuthentication=no".into(),
        format!("UserKnownHostsFile={}", path(t.known_hosts)),
        "GlobalKnownHostsFile=/dev/null".into(),
        "StrictHostKeyChecking=yes".into(),
        format!("HostKeyAlias={}", alias(t.name)),
        format!("HostKeyAlgorithms={}", host_key_algorithms(t.key_type)),
        "CheckHostIP=no".into(),
        "UpdateHostKeys=no".into(),
        "ForwardAgent=no".into(),
        "ForwardX11=no".into(),
        "ClearAllForwardings=yes".into(),
        "PermitLocalCommand=no".into(),
        "ControlMaster=no".into(),
        "ControlPath=none".into(),
        format!("ConnectTimeout={CONNECT_SECS}"),
        "ServerAliveInterval=15".into(),
        "ServerAliveCountMax=2".into(),
    ];
    let mut out = vec![
        "-F".to_string(),
        "/dev/null".into(),
        "-T".into(),
        "-n".into(),
    ];
    for o in opts {
        out.push("-o".into());
        out.push(o);
    }
    out.extend([
        "-l".to_string(),
        t.user.to_string(),
        "--".into(),
        t.address.to_string(),
        verb.to_string(),
    ]);
    out
}

/// `ssh-keyscan`'s arguments for `address`.
pub fn keyscan_argv(address: &str) -> Vec<String> {
    vec![
        "-T".into(),
        CONNECT_SECS.to_string(),
        "-t".into(),
        KEY_TYPES.into(),
        "--".into(),
        address.into(),
    ]
}

/// The OpenSSH fingerprint of a key blob given in base64: `SHA256:` and the unpadded base64 of the
/// blob's SHA-256. None when the blob is not base64.
pub fn fingerprint(blob_b64: &str) -> Option<String> {
    let blob = base64::engine::general_purpose::STANDARD
        .decode(blob_b64.trim())
        .ok()?;
    let digest = Sha256::digest(&blob);
    Some(format!(
        "SHA256:{}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(digest)
    ))
}

/// What a scan of a host's keys says against the pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// The host has the pinned key: its type and blob.
    Pinned { key_type: String, blob: String },
    /// The host answered with keys, none of them the pinned one: their fingerprints.
    Other(Vec<String>),
    /// The host named no key.
    Nothing,
}

/// The pinned key among `ssh-keyscan`'s lines (`<host> <type> <base64>`), by fingerprint.
pub fn pick(scan: &str, pin: &str) -> Pick {
    let mut others = Vec::new();
    for line in scan.lines().filter(|l| !l.trim_start().starts_with('#')) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [_, key_type, blob, ..] = f.as_slice() else {
            continue;
        };
        let Some(fp) = fingerprint(blob) else {
            continue;
        };
        if fp == pin {
            return Pick::Pinned {
                key_type: (*key_type).to_string(),
                blob: (*blob).to_string(),
            };
        }
        others.push(fp);
    }
    match others.is_empty() {
        true => Pick::Nothing,
        false => Pick::Other(others),
    }
}

/// The known-hosts line for the pinned key, under the host's [`alias`].
pub fn known_line(name: &str, key_type: &str, blob: &str) -> String {
    format!("{} {key_type} {blob}\n", alias(name))
}

/// The line `theseus hosts install` writes into the host's `authorized_keys`: the forced command
/// and every restriction, Theseus's public key, and a marker naming the host, by which a second
/// install replaces the first.
pub fn authorized_line(runner: &str, public_key: &str, name: &str) -> String {
    let mut words = public_key.split_whitespace();
    let (kind, blob) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    format!(
        "restrict,command=\"{runner} serve\" {kind} {blob} {}",
        marker(name)
    )
}

/// The comment that marks Theseus's line for the host `name` in an `authorized_keys` file.
pub fn marker(name: &str) -> String {
    format!("theseus-work-host:{name}")
}

//! Whether an item is a key Theseus itself runs on, and whether it is one of the few that may be
//! lent to one run of one program with only the owner's notice.
//!
//! - **What may be lent is a POSITIVE list of settings** ([`lent_as`]): the main model's key, a
//!   `[providers]` entry's and the judge's. Such a key buys model calls and does nothing in the
//!   owner's name. Every other setting is off it, a new one too until someone adds it here.
//! - **The kind comes from what reads the secret**, never from the item's title. EVERY setting
//!   that reads the item, or its value, must be on the list: in the settings running and in the
//!   file as written, a program's standing grant and an attached server's variable among them.
//! - **Only the very value such a setting reads now is lent**, never another field of its item.
//! - **Anything else keeps the card**: a value held at run time under a name no setting has (a
//!   signed-in server's token, the vault's own session), the settings note's item, a `[secrets]`
//!   name nothing reads.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use super::check::Read;
use crate::secrets::{SecretRef, SecretState};
use crate::toolrun::ToolRuntime;
use crate::Config;

/// What an item is to Theseus.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Service {
    /// Not a key Theseus runs on.
    Not,
    /// A key Theseus runs on that may be lent to one run: what reads it, in words.
    Lent(Vec<String>),
    /// Any other key Theseus runs on: it goes by the card.
    Card,
}

/// The answer for a listed key and a program that starts others.
pub(super) const STARTS_OTHERS: &str =
    "this is a key Theseus itself runs on, so it is not lent to \
     a shell, an interpreter or a program that starts others: name the script or the program that \
     reads the variable, by its own path";

/// The list: what a setting's key is called when it may be lent for one run, by the shape of the
/// setting's path (a provider's own name decides nothing).
fn lent_as(path: &[String]) -> Option<String> {
    let p: Vec<&str> = path.iter().map(String::as_str).collect();
    match p.as_slice() {
        ["model", "api_key_secret"] => Some("the main model".into()),
        ["providers", name, "api_key_secret"] => Some(format!(
            "the provider `{}`",
            crate::secrets::look::clean(name)
        )),
        ["judge", "key_secret"] => Some("the judge".into()),
        _ => None,
    }
}

/// Whether a program's file, or the name it was called by, is a shell, an interpreter or a
/// program that starts others. This keeps the run form's rule for a listed key whose program is
/// named as one; it is no wall, since a script may start what it likes.
pub(super) fn starts_others(called: &str, file: &Path) -> bool {
    const THEM: &[&str] = &[
        "ash",
        "awk",
        "bash",
        "bun",
        "busybox",
        "coreutils",
        "csh",
        "dash",
        "deno",
        "doas",
        "env",
        "fish",
        "gawk",
        "ksh",
        "lua",
        "mawk",
        "nice",
        "node",
        "nodejs",
        "nohup",
        "perl",
        "php",
        "pwsh",
        "python",
        "ruby",
        "setsid",
        "sh",
        "ssh",
        "stdbuf",
        "su",
        "sudo",
        "tcsh",
        "timeout",
        "toybox",
        "xargs",
        "zsh",
    ];
    let one = |name: Option<&std::ffi::OsStr>| {
        let name = name.and_then(|n| n.to_str()).unwrap_or_default();
        // `python3.12` is `python`.
        let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
        THEM.contains(&bare)
    };
    one(Path::new(called).file_name()) || one(file.file_name())
}

/// What the item read is to Theseus. It is a key Theseus runs on when its reference is one a name
/// Theseus reads is read from (in the settings running or as written, or the settings note's), or
/// its value is one the board holds for Theseus now (such a name's, or any value held at run
/// time). A name only a program's grant or an attached server's variable reads is not Theseus's
/// own.
pub(super) fn of(rt: &ToolRuntime, read: &Read) -> Result<Service, String> {
    let Some(core) = rt.jobs.core() else {
        return Err(
            "Theseus cannot read its own settings now, so it cannot tell whether \
                    this item is a key it runs on"
                .into(),
        );
    };
    let written = core
        .tools
        .config_change
        .file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| Config::parse(&t).ok())
        .map(|(c, _)| c);
    if let Some(why) = core.secrets.apart_refuses(&read.value) {
        return Err(why.into());
    }
    let c = &read.checked;
    let same = |a: &str, b: &str, id: &str| a.eq_ignore_ascii_case(b) || a == id;
    let is_item = |r: &str| {
        SecretRef::parse(r).is_ok_and(|r| {
            same(&r.vault, &c.vault, &read.vault_id) && same(&r.item, &c.item, &read.item_id)
        })
    };
    let board = core.secrets.states();
    let is_value = |name: &str| matches!(board.get(name), Some(SecretState::Ready(v)) if v.expose() == read.value.expose());

    // By name: every `[secrets]` entry that reads this item or this value, and what reads it.
    let (mut own, mut listed) = (false, true);
    let mut lent = BTreeSet::new();
    let mut configured = BTreeSet::new();
    for cfg in std::iter::once(&*core.cfg).chain(written.as_ref()) {
        for (name, reference) in &cfg.secrets {
            configured.insert(name.as_str());
            if !(is_item(reference) || is_value(name)) {
                continue;
            }
            let readers = readers(cfg, name);
            own |= readers.iter().any(|p| !a_programs(p));
            let kinds: Vec<Option<String>> = readers.iter().map(|p| lent_as(p)).collect();
            // A name nothing reads is unknown, not listed.
            listed &= !kinds.is_empty() && kinds.iter().all(Option::is_some);
            if is_value(name) {
                lent.extend(kinds.into_iter().flatten());
            }
        }
    }
    // By value, under a name no setting has: every value held at run time (a signed-in server's
    // token, a consent's, a value a call returned), but not the run form's own holds. And the
    // settings note's item.
    let unknown = board.keys().any(|name| {
        !configured.contains(name.as_str())
            && !name.starts_with(crate::broker::ONCE_HANDLE)
            && !name.starts_with(super::used::HANDLE)
            && is_value(name)
    }) || is_item(&core.config_gate.reference());
    Ok(match (own, unknown) {
        (false, false) => Service::Not,
        (true, false) if listed && !lent.is_empty() => Service::Lent(lent.into_iter().collect()),
        _ => Service::Card,
    })
}

/// Every setting of `cfg` that reads the secret `name`, by its path: a reader that names it by
/// default, or any setting set to it. Settings that cannot be read are one reader of no known kind.
fn readers(cfg: &Config, name: &str) -> BTreeSet<Vec<String>> {
    let mut out: BTreeSet<Vec<String>> = super::default_readers(cfg)
        .into_iter()
        .filter(|r| r.secret == name)
        .map(|r| r.path)
        .collect();
    let Ok(v) = serde_json::to_value(cfg) else {
        out.insert(Vec::new());
        return out;
    };
    let mut leaves = BTreeMap::new();
    crate::config_change::diff::flatten(&v, &mut Vec::new(), &mut leaves);
    let reads = |value: &Value| match value {
        Value::String(s) => s == name,
        Value::Array(a) => a.iter().any(|x| x.as_str() == Some(name)),
        _ => false,
    };
    out.extend(
        leaves
            .into_iter()
            .filter(|(p, v)| p.first().map(String::as_str) != Some("secrets") && reads(v))
            .map(|(p, _)| p),
    );
    out
}

/// Whether a setting is a program's variable or an attached server's: what it reads is that
/// program's key, not Theseus's own.
fn a_programs(path: &[String]) -> bool {
    let p: Vec<&str> = path.iter().map(String::as_str).collect();
    matches!(
        p.as_slice(),
        ["broker", "programs", _, "env", _] | ["mcp", "servers", _, "env", _]
    )
}

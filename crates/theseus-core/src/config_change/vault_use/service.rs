//! Whether an item is a key Theseus itself runs on. `http.request` sends none; the run form lends
//! any and its note says so.
//!
//! - **By what reads it**, never by the item's title: a setting that reads the item, or its value,
//!   in the settings running or in the file as written. A program's standing grant and an attached
//!   server's variable are that program's key, not Theseus's own.
//! - **By value**, under a name no setting has: anything held at run time (a signed-in server's
//!   token, the vault's own session), but not the run form's own holds.
//! - **Unsure is not no**: a settings file that cannot be read may give the key to anything.

use std::collections::{BTreeMap, BTreeSet};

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
    /// A key Theseus runs on: what reads it, in words.
    Own(Vec<String>),
    /// It may be one: a value held at run time, or settings that cannot be read.
    Unsure,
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
    // The file as it is written now: none when the daemon has none, an error when it cannot be read.
    let written = core.tools.config_change.file.as_deref().map(|f| {
        let text = std::fs::read_to_string(f).map_err(drop)?;
        Config::parse(&text).map(|(c, _)| c).map_err(drop)
    });
    let as_written = written.as_ref().and_then(|w| w.as_ref().ok());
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
    let holds = |name: &str| matches!(board.get(name), Some(SecretState::Ready(v)) if v.expose() == read.value.expose());
    // By name: every `[secrets]` entry that reads this item or this value, and what reads it.
    let mut own = BTreeSet::new();
    for cfg in std::iter::once(&*core.cfg).chain(as_written) {
        for (name, reference) in &cfg.secrets {
            if is_item(reference) || holds(name) {
                let readers = readers(cfg, name);
                let of = readers.iter().filter(|p| !a_programs(p));
                own.extend(of.map(|p| super::describe(cfg, p)));
            }
        }
    }
    // By value, under a name no setting has, but not the run form's own holds. A setting's name
    // that looks like one of those holds is not told from it, so nothing is known by value then.
    let form = |name: &str| {
        name.starts_with(crate::broker::ONCE_HANDLE) || name.starts_with(super::used::HANDLE)
    };
    let set = |name: &str| core.cfg.secrets.contains_key(name);
    let unknown = board.keys().any(|n| !set(n) && !form(n) && holds(n))
        || core.cfg.secrets.keys().any(|n| form(n))
        || is_item(&core.config_gate.reference())
        || matches!(written, Some(Err(())));
    Ok(match (own.is_empty(), unknown) {
        (false, _) => Service::Own(own.into_iter().collect()),
        (true, true) => Service::Unsure,
        (true, false) => Service::Not,
    })
}

/// Every setting of `cfg` that reads the secret `name`, by its path: a reader that names it by
/// default, or any setting set to it but the few that name a provider or a model ([`names_none`]).
/// Any other counts, unsure as it is. Settings that cannot be read are one reader of no known kind.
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
            .filter(|(p, v)| !names_none(p) && reads(v))
            .map(|(p, _)| p),
    );
    out
}

/// Whether a setting never holds a secret's name, though it may say the same word: the `[secrets]`
/// table itself, and a provider's or a model's name.
fn names_none(path: &[String]) -> bool {
    let p: Vec<&str> = path.iter().map(String::as_str).collect();
    matches!(
        p.as_slice(),
        ["secrets", ..] | ["model", "provider" | "model"] | ["profiles", _, "provider" | "model"]
    )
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

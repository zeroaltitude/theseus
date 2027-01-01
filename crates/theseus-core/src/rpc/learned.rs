//! `learned.log`: what Theseus changed about himself by learning, newest first: a pack's move on the ladder, the learning loop's
//! proposal, an extension's proposal, trial, answer, load and revoke, the owner's routing correction, consolidation's synthesis and its
//! check. It reads the ledger's pages by kind (`theseus_store::pages`), never a scan. A change of his code is work like any other, and is
//! among the tasks.

use anyhow::Result;
use serde_json::Value;
use theseus_protocol::learned::{LearnedLogParams, LearnedLogResult, LearnedRow};
use theseus_protocol::method;
use theseus_store::pages::ledger_kind;
use theseus_store::{kinds, Page};

use super::server::{or_empty, route, RpcFailure};
use super::Core;
use crate::ledger::LedgerRow;

/// The methods routed here.
pub(super) const OWN: &[&str] = &[method::LEARNED_LOG];

/// The kinds he changes himself through.
const KINDS: &[&str] = &[
    "pack.mode",
    "judge.proposal",
    "extend.proposed",
    "extend.tested",
    "extend.acked",
    "extend.declined",
    "extend.loaded",
    "extend.revoked",
    "route.corrected",
    "synthesis.proposed",
    "synthesis.checked",
];

/// The default page, and the most one call returns.
const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 500;

impl Core {
    pub(super) fn rpc_learned(&self, params: Value) -> Result<Value, RpcFailure> {
        route(or_empty(params), |p: LearnedLogParams| {
            Ok(self.learned_log(&p)?)
        })
    }

    /// The rows at or after `since_ms`, newest first, at most `limit`.
    pub(crate) fn learned_log(&self, p: &LearnedLogParams) -> Result<LearnedLogResult> {
        let limit = p.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
        let (rows, more, building) = read(&self.store, p.since_ms, limit)?;
        Ok(LearnedLogResult {
            rows,
            more,
            building,
        })
    }
}

/// The log's rows from `since_ms` on, newest first, at most `limit`;
/// whether more matched; and whether the index's shape is still built (and
/// nothing could be read).
fn read(
    store: &crate::store::Store,
    since_ms: Option<u64>,
    limit: usize,
) -> Result<(Vec<LearnedRow>, bool, bool)> {
    let tags: Vec<String> = KINDS.iter().map(|k| ledger_kind(k)).collect();
    let mut out = Vec::new();
    let mut before = None;
    loop {
        let page = Page {
            kind: kinds::LEDGER,
            tags: tags.clone(),
            after: None,
            before,
            since_ms,
            until_ms: None,
            limit: 256,
        };
        let Some(got) = store.ledger_page(&page)? else {
            return Ok((Vec::new(), false, true));
        };
        for r in got.records.iter().rev() {
            let Ok(row) = r.decode::<LedgerRow>() else {
                continue;
            };
            // The kind's clock may hold a row a minute early: its own time decides.
            if since_ms.is_some_and(|s| row.at_unix_ms < s) {
                continue;
            }
            let Some(e) = entry_of(r.position, &row) else {
                continue;
            };
            if out.len() == limit {
                return Ok((out, true, false));
            }
            out.push(e);
        }
        match (got.more, got.first) {
            (true, Some(first)) => before = Some(first),
            _ => return Ok((out, false, false)),
        }
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("?")
}

fn opt(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// The first characters of a digest.
fn short(d: &str) -> &str {
    &d[..d.len().min(6)]
}

/// Only the fields of `v` named, those present.
fn pick(v: &Value, keys: &[&str]) -> Value {
    let m: serde_json::Map<String, Value> = keys
        .iter()
        .filter(|k| !v[**k].is_null())
        .map(|k| ((*k).to_string(), v[*k].clone()))
        .collect();
    if m.is_empty() {
        Value::Null
    } else {
        Value::Object(m)
    }
}

/// One ledger row as the log shows it.
fn entry_of(position: u64, row: &LedgerRow) -> Option<LearnedRow> {
    let d = &row.data;
    let mut e = LearnedRow {
        position,
        at_unix_ms: row.at_unix_ms,
        kind: row.kind.clone(),
        what: String::new(),
        why: opt(d, "why"),
        numbers: Value::Null,
        undo: None,
        session_id: row.session_id.clone(),
    };
    match row.kind.as_str() {
        "pack.mode" => pack_moved(&mut e, d),
        "judge.proposal" => pack_learned(&mut e, d),
        "extend.proposed" | "extend.tested" | "extend.acked" | "extend.declined"
        | "extend.loaded" | "extend.revoked" => {
            let (name, digest) = (s(d, "name"), short(s(d, "digest")));
            let verb = row.kind.trim_start_matches("extend.");
            e.what = format!("extension {name} {digest} {verb}");
            e.numbers = pick(d, &["files", "bytes", "passed", "tests", "tools"]);
            e.undo =
                matches!(verb, "acked" | "loaded").then(|| format!("theseus extend revoke {name}"));
        }
        "route.corrected" => {
            e.what = format!(
                "routing corrected by {}: {} to {}",
                s(d, "who"),
                d["turn"].as_str().unwrap_or("a turn"),
                s(d, "to")
            );
            e.numbers = pick(d, &["pack", "mode", "profile"]);
        }
        "synthesis.proposed" => {
            let id = s(d, "synthesis_id");
            e.what = format!(
                "consolidation wrote synthesis {id} from {} sources",
                d["sources"].as_array().map_or(0, Vec::len)
            );
            e.numbers = pick(d, &["cost_usd", "model", "trigger"]);
            e.undo = Some(format!("theseus memory label {id} wrong"));
        }
        "synthesis.checked" => {
            e.what = format!(
                "synthesis {} checked: {}",
                s(d, "synthesis_id"),
                s(d, "verdict")
            );
            e.numbers = pick(d, &["least", "unsupported", "mode"]);
        }
        _ => return None,
    }
    Some(e)
}

/// A pack's move on the ladder (`pack.mode`).
fn pack_moved(e: &mut LearnedRow, d: &Value) {
    let (pack, mode) = (s(d, "pack"), s(d, "mode"));
    e.what = match d["declined"].as_bool() {
        Some(true) => format!("{pack}: the owner declined its move to {mode}"),
        _ => format!(
            "{pack} moved from {} to {mode} by {}",
            s(d, "from"),
            s(d, "who")
        ),
    };
    e.numbers = pick(d, &["share", "numbers", "report", "forced"]);
    e.undo = match mode {
        "live" | "canary" | "shadow" => Some(format!("theseus packs rollback {pack}")),
        _ => None,
    };
}

/// The learning loop's proposal (`judge.proposal`).
fn pack_learned(e: &mut LearnedRow, d: &Value) {
    let version = d["version"].as_str();
    e.what = format!(
        "the learning loop rewrote {}'s wording{}: {}",
        s(d, "parent"),
        version.map(|v| format!(" as {v}")).unwrap_or_default(),
        s(d, "decision")
    );
    e.numbers = pick(
        d,
        &[
            "fixed",
            "broken",
            "train",
            "holdout",
            "new_errors",
            "writer_usd",
        ],
    );
    e.undo = match (s(d, "decision"), version) {
        ("live" | "canary", Some(v)) => Some(format!("theseus packs rollback {v}")),
        _ => None,
    };
}

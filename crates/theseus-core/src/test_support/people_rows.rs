//! A `people.v1` judgment planted in the ledger, as the sink writes one (a `judge.call` row keyed by its id, in the
//! pack's scope), for the tests that read Jev's proposals about a person without running a model: the candidate,
//! the lines that name them, the role line, and whom Jev matched them to. Every name a test gives is invented.

use serde_json::{json, Value};
use theseus_store::{kinds, NewRecord};

use crate::judge::people;
use crate::ledger::LedgerRow;
use crate::Core;

/// What a planted judgment says.
pub(crate) struct Planted<'a> {
    /// The session the judgment is about (it must exist for a title to show).
    pub session: &'a str,
    /// The candidate's name as the text wrote it.
    pub name: &'a str,
    /// `new_person`, or a held person's local id.
    pub whom: &'a str,
    pub role_line: &'a str,
    /// The candidate's evidence: lines as `author: text`.
    pub evidence: &'a [&'a str],
    pub confidence: f64,
    pub at_ms: u64,
}

fn noul(question: &str, p: f64) -> Value {
    json!({
        "question": question, "def": question, "about": null,
        "answer": {"type": "noul", "noul": p},
        "band": {"band": "act", "top": {"kind": "noul", "value": p >= 0.5}, "value": p},
    })
}

/// The judgment's JSON.
fn judgment(id: &str, p: &Planted<'_>) -> Value {
    let c = p.confidence;
    json!({
        "id": id, "pack": people::PACK, "version": 1, "pack_sha256": "0", "point": "exchange_end",
        "mode": "shadow", "model": "m", "answered_by": "m", "model_drift": false,
        "state": {"sha256": "0", "bytes": 1, "tokens": 1, "cap_tokens": 1, "builder": "b",
                  "builder_version": 1, "truncated": [], "dropped": []},
        "questions": 5,
        "answers": [
            noul("real", c), noul("involved", c), noul("evaluative", 0.05), noul("sensitive", 0.05),
            {"question": "match", "def": "match", "about": null,
             "answer": {"type": "choice", "choice": p.whom, "probabilities": [[p.whom, c]], "confidence": c},
             "band": {"band": "act", "top": {"kind": "choice", "value": p.whom}, "value": c}},
        ],
        "call": null, "timing": {"queued_ms": 0, "http_ms": 0, "total_ms": 0}, "usage": null,
        "cost_micros": null, "reserve_micros": null, "outcome": {"outcome": "answered"},
        "circuit": null, "rate_limit": {},
        "context": {"candidate": {
            "name": p.name, "handles": [], "role_line": p.role_line, "evidence": p.evidence,
        }},
    })
}

/// Plant one judgment; its id.
pub(crate) fn plant(core: &Core, p: &Planted<'_>) -> String {
    let id = format!("jdg_{}", uuid::Uuid::now_v7().simple());
    let row = LedgerRow {
        at_unix_ms: p.at_ms,
        kind: "judge.call".into(),
        session_id: Some(p.session.to_string()),
        turn_id: None,
        data: judgment(&id, p),
    };
    let rec = NewRecord::json(kinds::LEDGER, Some(&id), &row)
        .unwrap()
        .scoped(people::SCOPE);
    core.store.append(&[rec]).unwrap();
    id
}

//! Jev's judgments (M5, steps 23a, 23b and 24): what health says of the
//! judge, `judge.list` and `judge.get`, and a notified call's score. Every
//! judgment is a `judge.call` ledger row (keyed by its id, scoped
//! `judge:<pack id>`); they stream on `ledger.tail`. A notified call's score
//! follows its notice as `judge.scored` (step 24); `security.v3`'s live
//! notice on an open call is `judge.noticed`.

use serde::{Deserialize, Serialize};

/// Health's `judge` block.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JudgeHealth {
    /// Whether the judge is on. Off: nothing below is counted.
    pub enabled: bool,
    /// Why it is off (theseus-is8t): `[judge] enabled = false`, or what auto
    /// found (`no jev_api_key entry under [secrets]`). Empty when on, and
    /// from a daemon before it.
    #[serde(default)]
    pub why: String,
    /// `[judge] max_mode`: the ceiling on every pack.
    pub max_mode: String,
    /// Each wired pack and the mode it runs in now (`loop.v1: shadow`).
    pub packs: Vec<String>,
    /// The circuit breaker: `closed`, `open (Ns left)`, `half_open`, or
    /// `idle` before the first judgment builds the client.
    pub breaker: String,
    /// The breakers of their own (32d), each `<name>: <state>` as above:
    /// `rerank: closed`. Their packs' failures move only them.
    #[serde(default)]
    pub breakers: Vec<String>,
    pub in_flight: u64,
    /// The local day the counts below are of.
    pub day: String,
    /// Judgments that reached Jev today, and those that failed there.
    pub calls_today: u64,
    pub failed_today: u64,
    /// Judgments skipped today without a call: the shadow budget's pause,
    /// shedding, the breaker, an unsettled key.
    pub skipped_today: u64,
    /// What shadow judgments spent today, and the day's limit, in dollars.
    pub spend_today_usd: f64,
    pub shadow_limit_usd: f64,
    /// Shadow is paused until midnight: it passed 70% of the day's limit (live runs on to the limit).
    pub paused: bool,
    /// Shadow judgments shed for want of an in-flight permit since the
    /// client was built (23b).
    #[serde(default)]
    pub shed: u64,
    /// The key's state (23b): `ready`, `resolving`, `failed: <why>`, or
    /// `not configured` (`[judge] key_secret` names no `[secrets]` entry).
    /// Never a value.
    #[serde(default)]
    pub key: String,
    /// `security.v3`'s live notices (step 24's notices): `on`, `paused
    /// until <day>: <rule>`, or `off`. Empty from a daemon before them.
    #[serde(default)]
    pub notices: String,
}

/// `judge.list` (M5 23b): the newest judgments, as their `judge.call` rows,
/// without their states (`judge.get` gives one with its state).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JudgeListParams {
    /// One pack's (`loop.v1`); none, every pack's.
    #[serde(default)]
    pub pack: Option<String>,
    /// One session's.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Those recorded at or after this time (unix ms).
    #[serde(default)]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub since: Option<u64>,
    /// How many, newest kept (default 50, at most 500).
    #[serde(default)]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub limit: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JudgeListResult {
    /// The scopes read, one a pack (`judge:loop`): the listing's scope.
    pub scopes: Vec<String>,
    /// The judgments that matched, before the limit cut them: exact unless
    /// `more`. The newest are read first, and a read stops one match past
    /// the limit (theseus-wse2), so with `more` this is a floor: the limit's
    /// judgments and the one older match that proves there are more.
    #[cfg_attr(test, ts(type = "number"))]
    pub matched: u64,
    /// Older judgments match beyond those `matched` counts: `matched` is
    /// then at least the number that match, not the number. False from a
    /// daemon that counted them all.
    #[serde(default)]
    pub more: bool,
    /// The newest `limit` of them, oldest first: each a `judge.call` row
    /// (its `data` the judgment whole: pack, mode, answers with bands,
    /// timing, cost, outcome, context, and `disagrees`).
    pub judgments: Vec<crate::LedgerEntry>,
}

/// `judge.get`: one judgment by its id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JudgeGetParams {
    /// `jdg_…`.
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JudgeGetResult {
    /// Its `judge.call` row.
    pub judgment: crate::LedgerEntry,
    /// The state Jev was sent, from its blob: named fields, as JSON. `None`
    /// when the blob is missing or no longer matches its digest
    /// (`state_missing` says which).
    #[cfg_attr(test, ts(type = "unknown"))]
    pub state: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_missing: Option<String>,
}

/// `judge.scored` (M5 step 24, design §2.8b): a notified call's
/// security judgment landed, after its notice (`security.v4` since issue 72;
/// v3 before it, and `security.v1` until theseus-rwpbg.6). The score is
/// uncalibrated and a notice line shows it as `risk 12% (live)`, with the
/// call's labels when it has some. Live progress, best effort: the
/// judgment's `judge.call` row is the record.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct JudgeScored {
    pub session_id: String,
    pub turn_id: String,
    /// The call its notice named.
    pub tool_use_id: String,
    pub correlation_id: String,
    pub tool: String,
    /// `security.v4`.
    pub pack: String,
    /// The judgment's id, its `judge.call` row's key.
    pub judgment: String,
    /// The judgment's mode: `live`, or `shadow` as the ladder had it.
    pub mode: String,
    /// `risky`'s probability, 0 to 1.
    pub risky: f64,
    /// The same, as a whole percent.
    pub percent: u8,
    /// The labels the judgment raised (issue 72), each at or above its
    /// confirm line, in short words with their percents (`secrets 94%`).
    /// A label never changes the call's treatment.
    pub labels: Vec<String>,
}

impl JudgeScored {
    /// What a notice line adds: `risk 12% (live)`, and the call's labels when
    /// it has some: `risk 12% (live); labels: secrets 94%, self 71%`.
    pub fn line(&self) -> String {
        let risk = format!("risk {}% ({})", self.percent, self.mode);
        match self.labels.is_empty() {
            true => risk,
            false => format!("{risk}; labels: {}", self.labels.join(", ")),
        }
    }
}

/// `judge.noticed` (step 24's notices, design §2.8b with the security pack
/// in `security.v1`'s place): Jev answered `risky` in its act band for a call
/// the gate let run without asking, or (issue 72, `for_labels`) put one of
/// the call's labels in its act band for a call that ran without the owner's
/// answer, so the owner hears of it after the call, which never waited. Told
/// to the turn's clients, best effort; the `tool.notified` row (`by: judge`)
/// is the record, and the owner's DM has the notice with its right / wrong /
/// noise buttons.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct JudgeNoticed {
    pub session_id: String,
    pub turn_id: String,
    pub tool_use_id: String,
    pub correlation_id: String,
    pub tool: String,
    /// The plan's summary of the call.
    pub summary: String,
    /// `security.v4`.
    pub pack: String,
    /// The judgment's id, its `judge.call` row's key: what a label names.
    pub judgment: String,
    /// `live`.
    pub mode: String,
    /// `risky`'s probability, 0 to 1, and as a whole percent.
    pub risky: f64,
    pub percent: u8,
    /// The pack's other yes-or-no answers at or above their confirm line,
    /// in short words with their percents (`sends data out 92%`).
    pub reasons: Vec<String>,
    /// The labels the judgment raised (issue 72), each at or above its
    /// confirm line, in short words with their percents (`secrets 94%`).
    pub labels: Vec<String>,
    /// The notice is for its labels: one is in its act band, and `risky` is
    /// not, or the call ran at `notify`. False for `risky`'s own notice, and
    /// for every notice before issue 72.
    pub for_labels: bool,
}

impl JudgeNoticed {
    /// The notice's line: `Jev: 95% risky (sends data out 92%)`, with the
    /// labels after it when there are some (`; labels: secrets 94%`); a
    /// notice for its labels leads with them: `Jev: labels secrets 94%,
    /// concealed 91% (risky 12%)`.
    pub fn line(&self) -> String {
        if self.for_labels {
            return format!(
                "Jev: labels {} (risky {}%)",
                self.labels.join(", "),
                self.percent
            );
        }
        let risky = match self.reasons.is_empty() {
            true => format!("Jev: {}% risky", self.percent),
            false => format!("Jev: {}% risky ({})", self.percent, self.reasons.join(", ")),
        };
        match self.labels.is_empty() {
            true => risky,
            false => format!("{risky}; labels: {}", self.labels.join(", ")),
        }
    }
}

/// A probability as a whole percent, 0 to 100.
pub fn percent(p: f64) -> u8 {
    (p.clamp(0.0, 1.0) * 100.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_score_reads_as_a_whole_percent_in_its_mode() {
        assert_eq!(
            (percent(0.124), percent(0.995), percent(-1.0), percent(2.0)),
            (12, 100, 0, 100)
        );
        let s = JudgeScored {
            percent: percent(0.12),
            mode: "shadow".into(),
            ..Default::default()
        };
        assert_eq!(s.line(), "risk 12% (shadow)");
        let mut n = JudgeNoticed {
            percent: 95,
            ..Default::default()
        };
        assert_eq!(n.line(), "Jev: 95% risky");
        n.reasons = vec!["sends data out 92%".into(), "beyond the ask 71%".into()];
        assert_eq!(
            n.line(),
            "Jev: 95% risky (sends data out 92%, beyond the ask 71%)"
        );
    }

    /// Issue 72: a call's labels ride beside its score and its risky notice,
    /// and lead a notice given for them; with none, every line is as it was.
    #[test]
    fn labels_ride_beside_the_score_and_lead_a_notice_for_them() {
        let s = JudgeScored {
            percent: 12,
            mode: "live".into(),
            labels: vec!["secrets 94%".into(), "self 71%".into()],
            ..Default::default()
        };
        assert_eq!(s.line(), "risk 12% (live); labels: secrets 94%, self 71%");
        let mut n = JudgeNoticed {
            percent: 95,
            reasons: vec!["sends data out 92%".into()],
            labels: vec!["secrets 94%".into()],
            ..Default::default()
        };
        assert_eq!(
            n.line(),
            "Jev: 95% risky (sends data out 92%); labels: secrets 94%"
        );
        n.percent = 12;
        n.for_labels = true;
        n.labels.push("concealed 91%".into());
        assert_eq!(
            n.line(),
            "Jev: labels secrets 94%, concealed 91% (risky 12%)"
        );
        // A row written before issue 72 reads as it did: no labels, not for them.
        let old: JudgeNoticed =
            serde_json::from_value(serde_json::json!({"percent": 95, "reasons": []})).unwrap();
        assert_eq!(
            (old.line(), old.for_labels),
            ("Jev: 95% risky".into(), false)
        );
    }
}

/// `judge.latency` (theseus-xzxqv): how long a point's requests took, by
/// local day, from the `judge.call` rows' own times. The inbound batch's p50
/// and p95 before and after `onto.v1` joined it say whether to move it to a
/// request of its own (`[ontology] request = "own"`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JudgeLatencyParams {
    /// The decision point (`inbound`, `loop_end`, ...); default `inbound`.
    #[serde(default)]
    pub point: Option<String>,
    /// From this local day (`2026-10-19`) on; default the last 7 days.
    #[serde(default)]
    pub since: Option<String>,
}

/// One day's calls of the point: each request counted once, whatever packs
/// rode it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JudgeLatencyDay {
    pub day: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub requests: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub p50_ms: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub p95_ms: u64,
    /// The requests that carried `onto.v1`, and their p95: what the batch
    /// costs once it is in.
    #[cfg_attr(test, ts(type = "number"))]
    pub with_onto: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub onto_p95_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct JudgeLatencyResult {
    pub point: String,
    pub days: Vec<JudgeLatencyDay>,
}

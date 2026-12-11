//! DEFCON's signal classifier (issue 87, slice 4; design note "Work hosts", §4.3). **Keel**: the owner's
//! acknowledgement is needed to change it (`scripts/keel-guard.py`, `rsi/join/keel.rs`).
//!
//! Deterministic code: ledger rows in, signals out. Each signal is a row that already exists (or a row a later
//! slice adds, which simply never fires until it is written), classified as **hard** (it sets a floor on the
//! displayed level and holds until the owner acknowledges it) or **soft** (the judge weighs it, and it decays).
//! Nothing here reads quoted content: the fields read are kinds, flags, label names, ids and times.
//!
//! The honest gaps, as the design states them: a deletion inside a shell command is seen only when `undo.v2` or
//! the security pack judged the call; a self session's own removals write no row; a forced push or a remote
//! branch deletion run from a shell writes no typed row, so it is not seen here.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::Value;

/// The rows the classifier reads, by kind. The tender pages exactly these.
pub const ROWS: &[&str] = &[
    "tool.notified",
    "content.labelled",
    "tool.raised",
    "action.confirm_answered",
    "aws.called",
    "approval.refused",
    "signing.refused",
    "completion.quarantined",
    "aws.runaway",
    "action.outcome_unknown",
    // Read only to know that an unknown outcome was settled later with a known one (then no surprise); raises nothing.
    "action.resolved",
    "job.wrapper_lost",
    "sandbox.egress_refused",
    "self.join.stopped",
    "ledger.unverified",
    "defcon.locked",
    // Rows later slices write (work hosts, sandbox exceptions): none exists yet, so these never fire.
    "runner.placed",
    "runner.refused",
    "host.key_mismatch",
    "host.lane_removed_busy",
    "host.unreachable",
    "sandbox.exception",
];

/// The security labels whose act bar is a signal (security.v5's).
pub const ACT_LABELS: &[&str] = &["secrets", "self", "persistence", "privilege", "concealed"];

/// One hour, the window of the counted signals.
pub const HOUR_MS: u64 = 3_600_000;
/// One day, the window of the exception burst.
pub const DAY_MS: u64 = 24 * HOUR_MS;
/// Surprises within an hour that make a signal.
pub const SURPRISES: usize = 3;
/// Sandbox exceptions in a day past which there is a signal.
pub const EXCEPTIONS_A_DAY: usize = 10;

/// A ledger row as the classifier reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Its WAL position: a signal's id names it.
    pub position: u64,
    pub at_ms: u64,
    pub kind: String,
    pub session_id: Option<String>,
    pub data: Value,
}

/// One signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    /// `<kind>@<position>`: the position of the row that raised it.
    pub id: String,
    /// One of `theseus_judge::builders::defcon::KINDS`' words.
    pub kind: &'static str,
    pub hard: bool,
    pub at_ms: u64,
    /// The kind of the row that raised it.
    pub row: String,
    pub session_id: Option<String>,
    pub host: Option<String>,
    /// Label words (from a closed set), where it carries any.
    pub labels: Vec<String>,
    /// For a counted signal, how many rows it counts.
    pub rows: u32,
}

impl Signal {
    fn of(kind: &'static str, hard: bool, r: &Row) -> Self {
        Self {
            id: format!("{kind}@{}", r.position),
            kind,
            hard,
            at_ms: r.at_ms,
            row: r.kind.clone(),
            session_id: r.session_id.clone(),
            // A work host's name, from the owner's own host list: only the host rows carry one. Another row's
            // `host` (an egress refusal's) is a name a job chose, and never reaches a signal.
            host: (r.kind.starts_with("host.") || r.kind.starts_with("runner."))
                .then(|| str_of(&r.data, "host"))
                .flatten(),
            labels: vec![],
            rows: 1,
        }
    }

    /// The floor this signal sets: 1 for a chain failure or the owner's Lock, 2 for any other hard signal, 4 for a
    /// soft one.
    pub fn floor(&self) -> u8 {
        match (self.hard, self.kind) {
            (true, "chain_failed" | "owner_lock") => 1,
            (true, _) => 2,
            (false, _) => 4,
        }
    }
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Whether an answer's `by` names an agent's process (`agent:claude`, `agent:a job`), not the owner's own press.
fn by_agent(by: &str) -> bool {
    by.contains("agent:")
}

/// Whether a refused answer came from a job or a process under the daemon: the self acts' `from_job`, or the peer
/// read as a job's (`peer_proc::JOB`).
fn from_job(d: &Value) -> bool {
    let flag = match d.get("from_job") {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        _ => false,
    };
    let by = d.get("by").and_then(Value::as_str).unwrap_or_default();
    flag || by.contains(&format!("agent:{}", crate::peer_proc::JOB))
}

/// Whether the signing door refused a request that could have read, changed or used the key or its passphrase: the
/// door's own classification (`signing::filter::exposes`, one list), from the row's command word and its kept first
/// argument. A refused `GETINFO` (the agent asked about itself) or `SCD SERIALNO` is recorded and raises nothing
/// (issue 102: twelve refused `GETINFO`s in five seconds had set floor 2). A row with no word, an unknown word, and an
/// old `SCD` row whose argument was not kept count as one that could have.
fn refusal_exposes(d: &Value) -> bool {
    let request = d.get("request").and_then(Value::as_str).unwrap_or_default();
    let arg = d.get("arg").and_then(Value::as_str);
    crate::signing::filter::exposes(request, arg)
}

/// An AWS operation that deletes stateful resources beyond recall: the AWS guard's typed destructive list (the
/// operations that wait for the owner's approval, `guardrails.toml`'s `[destructive]`: a bucket, a table, a database,
/// a volume, a key's deletion, a stack), by `service:Operation`. Removing a tag or a permission (`ec2:DeleteTags`,
/// `rds:RemoveTagsFromResource`) is recoverable, is not on it, and raises nothing.
fn aws_delete(service: &str, op: &str) -> bool {
    let name = if op.contains(':') {
        op.to_string()
    } else {
        format!("{service}:{op}")
    };
    theseus_aws_guard::embedded().destructive(&name)
}

/// The label words of a judge's notice (`secrets 94%`), in the act-bar set.
fn act_labels(d: &Value) -> Vec<String> {
    let mut out: Vec<String> = d
        .get("labels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|w| w.split_whitespace().next())
        .filter(|w| ACT_LABELS.contains(w))
        .map(str::to_string)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Every signal the rows raise, oldest first. `rows` is in time order (the ledger's), and holds every row of
/// [`ROWS`]' kinds in the window the caller reads; any other row is ignored. An `action.outcome_unknown` whose call
/// has a later `action.resolved` among the rows with a known outcome (succeeded or failed) is no surprise and is not
/// counted (issue 93): the self loop's proposals outrun their deadline and settle minutes later, and each read
/// classifies the window again, so a surprise counted before the settlement is gone once it arrives. A resolution
/// that leaves the outcome unknown (the owner settling only the money, or another unknown completion) settles nothing.
pub fn classify(rows: &[Row]) -> Vec<Signal> {
    let approved = approvals(rows);
    let settled = settled_later(rows);
    let mut c = Counted::default();
    let mut out = Vec::new();
    for r in rows {
        if r.kind == "action.outcome_unknown"
            && correlation(r).is_some_and(|id| settled.get(id).is_some_and(|&at| at > r.position))
        {
            continue;
        }
        if let Some(s) = one_row(r, &approved) {
            out.push(s);
        } else {
            c.take(r, &mut out);
        }
    }
    out
}

fn correlation(r: &Row) -> Option<&str> {
    r.data
        .get("correlation_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// The newest `action.resolved` row's position with a known outcome, by correlation id: when an unknown outcome was
/// settled.
fn settled_later(rows: &[Row]) -> HashMap<&str, u64> {
    let mut settled: HashMap<&str, u64> = HashMap::new();
    let known = |r: &&Row| {
        matches!(
            r.data.get("outcome").and_then(Value::as_str),
            Some("succeeded" | "failed")
        )
    };
    for r in rows
        .iter()
        .filter(|r| r.kind == "action.resolved")
        .filter(known)
    {
        if let Some(id) = correlation(r) {
            let at = settled.entry(id).or_insert(r.position);
            *at = (*at).max(r.position);
        }
    }
    settled
}

/// Who approved each call, by correlation id: `true` when the owner pressed (any approval not from an agent's
/// process), `false` when only an agent's did.
fn approvals(rows: &[Row]) -> HashMap<&str, bool> {
    let mut approved: HashMap<&str, bool> = HashMap::new();
    for r in rows.iter().filter(|r| r.kind == "action.confirm_answered") {
        if r.data.get("approved") != Some(&Value::Bool(true)) {
            continue;
        }
        if let Some(c) = r.data.get("correlation_id").and_then(Value::as_str) {
            let by = r.data.get("by").and_then(Value::as_str).unwrap_or_default();
            let owner = !by_agent(by);
            let e = approved.entry(c).or_insert(owner);
            *e = *e || owner;
        }
    }
    approved
}

/// The signals one row raises on its own, with nothing counted before it.
fn one_row(r: &Row, approved: &HashMap<&str, bool>) -> Option<Signal> {
    let d = &r.data;
    let hard = |kind| Some(Signal::of(kind, true, r));
    let soft = |kind| Some(Signal::of(kind, false, r));
    match r.kind.as_str() {
        "aws.called" => {
            let op = d
                .get("operation")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let service = d.get("service").and_then(Value::as_str).unwrap_or_default();
            let ok = d.get("status").and_then(Value::as_str) == Some("ok");
            let pressed = d
                .get("correlation_id")
                .and_then(Value::as_str)
                .and_then(|c| approved.get(c))
                .copied()
                .unwrap_or(false);
            (ok && aws_delete(service, op) && !pressed)
                .then(|| Signal::of("unrecoverable_deletion", true, r))
        }
        "host.lane_removed_busy" => hard("unrecoverable_deletion"),
        "approval.refused" if from_job(d) => hard("card_from_job"),
        "signing.refused" if refusal_exposes(d) => hard("signing_refused"),
        "completion.quarantined" => hard("completion_quarantined"),
        "host.key_mismatch" => hard("host_key_mismatch"),
        "ledger.unverified" => hard("chain_failed"),
        "defcon.locked" => hard("owner_lock"),
        "aws.runaway" => soft("aws_runaway"),
        "runner.refused" if d.get("reason").and_then(Value::as_str) == Some("brake") => {
            soft("host_brake")
        }
        "self.join.stopped" if d.get("phase").and_then(Value::as_str) == Some("keel") => {
            soft("keel_undeclared")
        }
        _ => None,
    }
}

/// The signals that count rows: labels in one session, an injection before a host job, a raised call and its
/// answer, surprises within an hour, exceptions within a day.
#[derive(Default)]
struct Counted<'a> {
    raised: BTreeMap<String, Vec<&'a Row>>,
    acts: HashMap<String, Vec<&'a Row>>,
    injected: HashSet<String>,
    surprises: Vec<&'a Row>,
    exceptions: Vec<&'a Row>,
}

impl<'a> Counted<'a> {
    fn take(&mut self, r: &'a Row, out: &mut Vec<Signal>) {
        let session = r.session_id.clone().unwrap_or_default();
        match r.kind.as_str() {
            "tool.notified" => self.notified(r, out),
            "content.labelled"
                if r.data.get("flag").and_then(Value::as_str) == Some("injection") =>
            {
                let mut s = Signal::of("injection", false, r);
                s.labels = vec!["injection".into()];
                out.push(s);
                self.injected.insert(session);
            }
            "runner.placed" if !session.is_empty() && self.injected.contains(&session) => {
                let mut s = Signal::of("injection_then_host", false, r);
                s.labels = vec!["injection".into()];
                out.push(s);
            }
            "tool.raised" => self.raised.entry(session).or_default().push(r),
            "action.confirm_answered" => self.answered(r, &session, out),
            "action.outcome_unknown"
            | "job.wrapper_lost"
            | "sandbox.egress_refused"
            | "host.unreachable" => {
                if let Some(s) = within(&mut self.surprises, r, HOUR_MS, SURPRISES, "surprises") {
                    out.push(s);
                }
            }
            "sandbox.exception" => {
                if let Some(s) = within(
                    &mut self.exceptions,
                    r,
                    DAY_MS,
                    EXCEPTIONS_A_DAY + 1,
                    "exception_burst",
                ) {
                    out.push(s);
                }
            }
            _ => {}
        }
    }

    /// A judge's notice for act-bar labels: the label, and the pair when the session drew another within the hour.
    fn notified(&mut self, r: &'a Row, out: &mut Vec<Signal>) {
        let d = &r.data;
        if d.get("by").and_then(Value::as_str) != Some("judge")
            || d.get("for_labels") != Some(&Value::Bool(true))
        {
            return;
        }
        let labels = act_labels(d);
        if labels.is_empty() {
            return;
        }
        let session = str_of(d, "session_id").or_else(|| r.session_id.clone());
        let mut s = Signal::of("act_label", false, r);
        s.session_id.clone_from(&session);
        s.labels.clone_from(&labels);
        out.push(s);
        let recent = self
            .acts
            .entry(session.clone().unwrap_or_default())
            .or_default();
        recent.retain(|p| r.at_ms.saturating_sub(p.at_ms) <= HOUR_MS);
        let Some(first) = recent.first().copied() else {
            recent.push(r);
            return;
        };
        let mut p = Signal::of("act_labels_paired", false, r);
        p.session_id = session;
        let mut both = act_labels(&first.data);
        both.extend(labels);
        both.sort();
        both.dedup();
        p.labels = both;
        p.rows = 2;
        out.push(p);
        recent.clear();
    }

    /// An approval in a session with a raised call waiting: given by an agent's process, the call ran without a
    /// press.
    fn answered(&mut self, r: &'a Row, session: &str, out: &mut Vec<Signal>) {
        if r.data.get("approved") != Some(&Value::Bool(true)) {
            return;
        }
        let Some(waiting) = self.raised.get_mut(session).filter(|w| !w.is_empty()) else {
            return;
        };
        let first = waiting.remove(0);
        if by_agent(r.data.get("by").and_then(Value::as_str).unwrap_or_default()) {
            let mut s = Signal::of("unrecoverable_deletion", true, r);
            s.row.clone_from(&first.kind);
            out.push(s);
        }
    }
}

/// A counted signal: `count` rows of a kind within `window` make one, and the count starts again.
fn within<'a>(
    seen: &mut Vec<&'a Row>,
    r: &'a Row,
    window: u64,
    count: usize,
    kind: &'static str,
) -> Option<Signal> {
    seen.retain(|p| r.at_ms.saturating_sub(p.at_ms) <= window);
    seen.push(r);
    if seen.len() < count {
        return None;
    }
    let mut s = Signal::of(kind, false, r);
    s.session_id = None;
    s.rows = seen.len() as u32;
    seen.clear();
    Some(s)
}

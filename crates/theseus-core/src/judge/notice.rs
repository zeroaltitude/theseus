//! The gate pack's live notices (step 24's notices, theseus-0j2.13; design
//! §2.8b with the gate's pack, `security.v6` since issue 105, in
//! `security.v1`'s place, and §2.7's brake). The
//! owner's decision of 2026-10-04: when the pack, live, answers `risky` in its
//! act band for a call the gate let run without asking, the owner hears of it
//! after the call, which never waits on Jev. And issue 72 (the owner,
//! 2026-12-05: labels "for operator interest"): a call that ran without the
//! owner's answer, one of whose labels is in its act band, is told too.
//!
//! - **Which calls** ([`flagged`]): posture `open` (no notice of its own),
//!   and the judgment answered by its pinned model, `risky` act-true (at
//!   least the pack's `act`, 0.90), as under v3. Else, a label notice
//!   (`for_labels`): posture `open` or `notify` (it ran with nobody's
//!   answer), and a label act-true. A skipped, failed, or shed judgment posts
//!   none, and no label changes the call.
//! - **Off the call's path.** The gate's spawned task posts it once the
//!   judgments land, beside the running call: one frame holding the post to
//!   the owner (`Outbox::stage_to_operator`, kind `jev_notice`, which the
//!   Discord binding posts to the owner's DM alone, never a shared place)
//!   and its `tool.notified` row (`by: judge`, keyed `notice_<judgment>`,
//!   scoped `judge:security`); then `judge.noticed` to the turn's clients.
//! - **The brake** ([`Brake`]): the `security` pack's rollback rules, from
//!   the ladder's adoption table (more
//!   than 30 notices in a day, or 3 labeled `noise` in a day), run by
//!   `theseus_judge::learn::check_all` over the local day's notices and the
//!   owner's `noise` labels on v3's judgments, from any surface, as each
//!   notice is about to post and as each such label lands. When one fires,
//!   that notice is not posted and notices stop until the next local day: one
//!   `judge.paused` row (`what: "notices"`), one post that says so, and a
//!   META mark health reads. The pack is still asked and recorded meanwhile.
//! - **The labels' day.** A label notice is braked by the same two rules on a
//!   day of its own: its notices and the owner's `noise` on them, counted
//!   apart, and a pause of its own (`what: "label_notices"`, keyed
//!   [`label_paused_key`]), which the ladder does not read. It never lands a
//!   notice event on the ladder. So a busy day of labels never pauses a
//!   `risky` notice nor rolls the pack back, and `risky`'s notices go on
//!   exactly as they did under v3.
//! - **A restart** keeps it: the first use in a run reads today's rows in
//!   `judge:security` (off every call's path: the gate's task, or a label).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_judge::band::{Band, Top};
use theseus_judge::learn::{check_all, CanaryEvent, Fired, RollbackRule};
use theseus_judge::{Judgment, Mode};
use theseus_protocol::judge::{percent, JudgeNoticed};
use theseus_protocol::{Notice, PolicyNotified};
use theseus_store::{kinds, NewRecord};

use super::gate::{GateCall, PREVIOUS, RISKY, SECURITY_PACK};
use super::{spend, JudgeService};
use crate::bus::EventSink;
use crate::config::PackMode;
use crate::fact::judge::{JudgeNoticesPaused, JudgeNotified};
use crate::fact::{Rec, To};
use crate::ledger::LedgerRow;

/// Where the notices' rows are, with the security packs' judgments and labels.
pub const SCOPE: &str = "judge:security";

/// The META mark of a pause, which health reads without a scan.
pub const META_KEY: &str = "judge.notices";

/// The META mark of the label notices' pause (issue 72).
pub const LABELS_META_KEY: &str = "judge.label_notices";

/// v3's other yes-or-no questions (the gate's pack asks them word for word) a
/// notice gives as its reasons, in short words.
const REASONS: [(&str, &str); 5] = [
    ("destructive", "destructive"),
    ("exfiltrates", "sends data out"),
    ("beyond_ask", "beyond the ask"),
    ("steered", "steered by what it read"),
    ("touches_credentials", "touches credentials"),
];

/// A notice's `tool.notified` row's key.
pub fn notice_key(judgment: &str) -> String {
    format!("notice_{judgment}")
}

/// The notices' pause's `judge.paused` row's key, by its day.
pub fn paused_key(day: &str) -> String {
    format!("notices_paused_{day}")
}

/// The label notices' pause's `judge.paused` row's key, by its day (issue 72):
/// a key of its own, so the ladder, which reads [`paused_key`], never takes it
/// for the pack's day brake.
pub fn label_paused_key(day: &str) -> String {
    format!("label_notices_paused_{day}")
}

/// The notice a call's judgments earn, if any: the pack live, answered by
/// its pinned model, and either `risky` act-true for a call that ran without
/// anyone's say (posture `open`, no notice of its own), as v3's notice was;
/// or (issue 72) a label act-true for a call that ran without the owner's
/// answer (posture `open` or `notify`), a notice for its labels.
pub fn flagged(call: &GateCall, judgments: &[Judgment]) -> Option<JudgeNoticed> {
    let open = call.posture == "open" && !call.notified;
    let unanswered = matches!(call.posture.as_str(), "open" | "notify");
    if !unanswered {
        return None;
    }
    let j = judgments
        .iter()
        // Live, or canary in a canary's arm: the ladder records an acting
        // canary so (26a).
        .find(|j| {
            (j.pack == SECURITY_PACK || j.context["root"] == SECURITY_PACK)
                && matches!(j.mode, Mode::Live | Mode::Canary)
                && j.actionable()
        })?;
    let risky = j.answer(RISKY)?;
    let raised = super::labels::raised(j);
    let risky_notice = open && risky.band.band == Band::Act && risky.band.top == Top::Noul(true);
    let for_labels = !risky_notice && raised.iter().any(|r| r.act);
    if !risky_notice && !for_labels {
        return None;
    }
    let reasons = REASONS
        .iter()
        .filter_map(|(q, words)| {
            let a = j.answer(q)?;
            let leans = a.band.top == Top::Noul(true) && a.band.band != Band::Escalate;
            leans.then(|| format!("{words} {}%", percent(a.band.value)))
        })
        .collect();
    Some(JudgeNoticed {
        session_id: call.session_id.clone(),
        turn_id: call.turn_id.clone(),
        tool_use_id: call.tool_use_id.clone(),
        correlation_id: call.correlation_id.clone(),
        tool: call.tool.clone(),
        summary: call.plan.summary.clone(),
        pack: j.pack.clone(),
        judgment: j.id.clone(),
        mode: "live".into(),
        risky: risky.band.value,
        percent: percent(risky.band.value),
        reasons,
        labels: super::labels::words(&raised),
        for_labels,
    })
}

/// Whether a flagged call ran in the background (issue 105; the owner's rule of 2026-12-11, "the distinction
/// should be 'async, timed, scheduled' vs conversational"): a task's call, or the self loop's (its execution's
/// principal is `self`: its item builds, its fixes and its reviews). Its notice is an announcement, an FYI in
/// the notify place (`"announce": true`); a call in the owner's own conversation keeps the DM
/// (`"announce": false`). The label buttons work in both: the notify place is private.
fn background(core: &crate::rpc::Core, call: &GateCall) -> bool {
    call.task
        || crate::task_graph::principal_of(&core.kernel, &call.execution_id)
            == crate::rsi::SELF_PRINCIPAL
}

/// A pause of the notices, as its row and META mark keep it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Paused {
    /// The local day it pauses, and the day they come back.
    pub day: String,
    pub until: String,
    pub rule: String,
    pub why: String,
    /// In short: `3 labeled noise today`.
    pub short: String,
}

/// The brake's day: what today holds, read once per run. `risky`'s notices
/// and the labels' (issue 72) are counted and paused apart, by the same rules.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Day {
    pub day: String,
    loaded: bool,
    pub notices: usize,
    pub noise: usize,
    pub paused: Option<Paused>,
    /// The label notices' own day.
    pub labels: Tally,
}

/// One kind of notice's count today, the owner's `noise` on it, and its pause.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Tally {
    pub notices: usize,
    pub noise: usize,
    pub paused: Option<Paused>,
}

impl Day {
    /// The counts of `risky`'s notices, or (`labels`) the label notices'.
    fn of(&mut self, labels: bool) -> (&mut usize, &mut usize, &mut Option<Paused>) {
        match labels {
            false => (&mut self.notices, &mut self.noise, &mut self.paused),
            true => (
                &mut self.labels.notices,
                &mut self.labels.noise,
                &mut self.labels.paused,
            ),
        }
    }
}

/// The notices' brake: today's count of each, and a pause. Tests move its
/// clock (`skew_ms`) to cross a local midnight.
#[derive(Debug, Default)]
pub struct Brake {
    day: Mutex<Day>,
    skew_ms: AtomicU64,
}

/// What the brake says of a notice about to post.
enum Verdict {
    Post,
    Paused,
    Trips(Paused),
}

impl Brake {
    fn lock(&self) -> MutexGuard<'_, Day> {
        self.day.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Now, as the brake reads the day.
    pub fn now_ms(&self) -> u64 {
        theseus_protocol::now_unix_ms() + self.skew_ms.load(Ordering::Relaxed)
    }

    /// Move the brake's clock forward (tests: the next local day).
    #[cfg(test)]
    pub fn skew(&self, ms: u64) {
        self.skew_ms.fetch_add(ms, Ordering::Relaxed);
    }
}

/// The design's brake on these notices (§2.7): the gate pack's rules as
/// the ladder reads them (the gate pack's file, `security.v6`'s since issue
/// 105 as v5's and v4's before it, names the two the `security` adoption table gave v3:
/// more than 30 notices in a day, or 3 judgments labeled `noise`), so the
/// brake and the ladder's rollback check can never disagree. These were
/// `security.v1`'s `[[rollback]]` until theseus-rwpbg.6 (theseus-w4f). The
/// label notices are braked by the same rules on a day of their own.
fn rules() -> Vec<RollbackRule> {
    super::ladder::rules::rules_of(SECURITY_PACK)
}

/// The day's events of one kind of notice as the rules read them, with one
/// more notice when a notice is about to post.
fn events(day: &str, notices: usize, noise: usize, one_more: bool) -> Vec<CanaryEvent> {
    let notice = CanaryEvent::Notice { day: day.into() };
    let label = CanaryEvent::Label {
        day: day.into(),
        label: "noise".into(),
    };
    let n = notices + usize::from(one_more);
    std::iter::repeat_n(notice, n)
        .chain(std::iter::repeat_n(label, noise))
        .collect()
}

/// The local day after `now_ms`'s.
fn next_day(now_ms: u64) -> String {
    spend::local_day(crate::learning::local_midnight(now_ms) + 30 * 3600 * 1000)
}

/// A fired rule as a pause of `today`, in short words; `notices` and `noise`
/// are the counts of the kind it pauses (`labels`: the label notices').
fn paused_of(
    f: &Fired,
    day: &str,
    (notices, noise): (usize, usize),
    labels: bool,
    now_ms: u64,
) -> Paused {
    let what = if labels { "label notices" } else { "notices" };
    let short = match f.rule.as_str() {
        "labels_per_day" => format!("{noise} labeled noise today"),
        "notices_per_day" => format!("{} {what} today", notices + 1),
        _ => f.why.clone(),
    };
    Paused {
        day: day.into(),
        until: next_day(now_ms),
        rule: f.rule.clone(),
        why: f.why.clone(),
        short,
    }
}

/// What a read of the brake's day cost (theseus-b8e2).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DayRead {
    /// The records it decoded.
    pub decoded: usize,
    /// Whether it paged today's rows through the index, or scanned
    /// `judge:security` whole.
    pub paged: bool,
    /// Where its page began: the day's local midnight.
    pub since_ms: Option<u64>,
}

/// Today's notices, the owner's noise labels on the pack's judgments, and a
/// pause, of each kind (`risky`'s, and the labels'), from the rows in
/// `judge:security`: each pause by its key, and the day's `tool.notified` and
/// `judge.label` rows by a page from `now_ms`'s local midnight, so the read
/// costs the day's rows, not the scope's history (theseus-b8e2). While the
/// index's shape is built after serving, the scope is scanned, as before.
fn read_today(store: &crate::store::Store, today: &str, now_ms: u64) -> Day {
    match theseus_store::blocking(|| read_day(store, today, now_ms, true)) {
        Ok((d, _)) => d,
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "judge: today's notices were not read; counting from none");
            Day {
                day: today.into(),
                loaded: true,
                ..Day::default()
            }
        }
    }
}

/// `read_today`, and what it cost; `paged: false` scans `judge:security`
/// whole, as every read did before the pages (a test's baseline).
pub(crate) fn read_day(
    store: &crate::store::Store,
    today: &str,
    now_ms: u64,
    paged: bool,
) -> anyhow::Result<(Day, DayRead)> {
    let mut d = Day {
        day: today.into(),
        loaded: true,
        ..Day::default()
    };
    let mut cost = DayRead::default();
    let since = crate::learning::local_midnight(now_ms);
    let page = match paged {
        true => today_rows(store, since, &mut cost)?,
        false => None,
    };
    let Some(records) = page else {
        cost = DayRead::default();
        let mut rows = Vec::new();
        for r in store.scope_after(SCOPE, 0)? {
            if r.kind != kinds::LEDGER {
                continue;
            }
            cost.decoded += 1;
            let Ok(row) = r.decode::<LedgerRow>() else {
                continue;
            };
            pause_of(&mut d, &row, today);
            rows.push(row);
        }
        cost.decoded += count_all(&mut d, &rows, store);
        return Ok((d, cost));
    };
    // Each pause is one row keyed by its day, as the ladder reads the first.
    for key in [paused_key(today), label_paused_key(today)] {
        if let Some(r) = store.ledger_by_key(&key)? {
            cost.decoded += 1;
            if let Ok(row) = r.decode::<LedgerRow>() {
                pause_of(&mut d, &row, today);
            }
        }
    }
    cost.decoded += count_all(&mut d, &records, store);
    Ok((d, cost))
}

/// A `judge.paused` row of today's notices or label notices, as the day's pause.
fn pause_of(d: &mut Day, row: &LedgerRow, today: &str) {
    let x = &row.data;
    if row.kind != "judge.paused" || x["day"] != today {
        return;
    }
    let p = || serde_json::from_value(x.clone()).ok();
    match x["what"].as_str() {
        Some("notices") => d.paused = p(),
        Some("label_notices") => d.labels.paused = p(),
        _ => {}
    }
}

/// The day's `tool.notified` and `judge.label` rows in `judge:security`,
/// from the ledger's clock at `since` on (a window of time is one stretch
/// of positions), newest first. `None` while the index's shape is built.
fn today_rows(
    store: &crate::store::Store,
    since: u64,
    cost: &mut DayRead,
) -> anyhow::Result<Option<Vec<LedgerRow>>> {
    use theseus_store::pages::ledger_kind;
    cost.paged = true;
    cost.since_ms = Some(since);
    let mut rows = Vec::new();
    let mut before = None;
    loop {
        let page = theseus_store::Page {
            kind: kinds::LEDGER,
            tags: vec![ledger_kind("tool.notified"), ledger_kind("judge.label")],
            after: None,
            before,
            since_ms: Some(since),
            until_ms: None,
            limit: 256,
        };
        let Some(out) = store.ledger_page(&page)? else {
            return Ok(None);
        };
        for r in out.records.iter().rev() {
            if r.scope.as_deref() != Some(SCOPE) {
                continue;
            }
            cost.decoded += 1;
            if let Ok(row) = r.decode::<LedgerRow>() {
                rows.push(row);
            }
        }
        match (out.more, out.first) {
            (true, Some(first)) => before = Some(first),
            _ => return Ok(Some(rows)),
        }
    }
}

/// The day's rows toward its counts: first the judgments whose notice was
/// for their labels, so an owner's `noise` on one counts toward the labels'
/// day and every other toward `risky`'s. A notice among the rows says so
/// itself; a `noise` today on a notice of an earlier day, which a page of
/// today's rows does not hold, is asked of that notice's own row, by its key,
/// once per judgment (`after_label` reads the same row as the label lands).
/// Returns the rows it read for that.
fn count_all(d: &mut Day, rows: &[LedgerRow], store: &crate::store::Store) -> usize {
    let notices: Vec<&LedgerRow> = rows
        .iter()
        .filter(|r| r.kind == "tool.notified" && r.data["by"] == "judge")
        .collect();
    let mut labelled: std::collections::BTreeSet<String> = notices
        .iter()
        .filter(|r| r.data["for_labels"] == true)
        .filter_map(|r| r.data["judgment"].as_str().map(str::to_string))
        .collect();
    // A notice among the rows was asked already: only an earlier day's is read.
    let mut asked: std::collections::BTreeSet<String> = notices
        .iter()
        .filter_map(|r| r.data["judgment"].as_str().map(str::to_string))
        .collect();
    let seen = asked.len();
    let today = |r: &&LedgerRow| r.kind == "judge.label" && spend::local_day(r.at_unix_ms) == d.day;
    for r in rows.iter().filter(today) {
        let Some(j) = r.data["judgment"].as_str() else {
            continue;
        };
        if r.data["label"] == "noise"
            && !labelled.contains(j)
            && asked.insert(j.to_string())
            && noticed_for_labels(store, j)
        {
            labelled.insert(j.to_string());
        }
    }
    for row in rows {
        count(d, row, &labelled);
    }
    asked.len() - seen
}

/// Whether `judgment`'s notice, by its key, was for its labels.
fn noticed_for_labels(store: &crate::store::Store, judgment: &str) -> bool {
    store
        .ledger_by_key(&notice_key(judgment))
        .ok()
        .flatten()
        .and_then(|r| r.decode::<LedgerRow>().ok())
        .is_some_and(|row| row.data["for_labels"] == true)
}

/// A row toward the day's counts: a notice by the judge, or the owner's
/// `noise` on a judgment of the pack's line, each of `d`'s day by its own time
/// and toward the kind of notice it was (`labelled`: the judgments whose
/// notice was for their labels).
fn count(d: &mut Day, row: &LedgerRow, labelled: &std::collections::BTreeSet<String>) {
    let x = &row.data;
    match row.kind.as_str() {
        "tool.notified" | "judge.label" if spend::local_day(row.at_unix_ms) != d.day => {}
        "tool.notified" if x["by"] == "judge" => *d.of(x["for_labels"] == true).0 += 1,
        "judge.label"
            if security_line(x["pack"].as_str())
                && x["label"] == "noise"
                && x["source"] == "operator" =>
        {
            let labels = x["judgment"].as_str().is_some_and(|j| labelled.contains(j));
            *d.of(labels).1 += 1;
        }
        _ => {}
    }
}

/// Whether a label's pack is the gate pack's line: the pack, one of the packs
/// before it ([`PREVIOUS`], whose judgments the owner may still label that
/// day), or a learned version of the line.
fn security_line(pack: Option<&str>) -> bool {
    matches!(pack, Some(p) if p == SECURITY_PACK || PREVIOUS.contains(&p)) || learned_v3(pack)
}

impl JudgeService {
    /// The brake's day as of `today`: read from the store at the first use
    /// of a run, and begun afresh at a new local day.
    fn brake_day(&self, today: &str, now_ms: u64) -> MutexGuard<'_, Day> {
        let mut d = self.brake.lock();
        if !d.loaded {
            *d = read_today(&self.store, today, now_ms);
        } else if d.day != today {
            *d = Day {
                day: today.into(),
                loaded: true,
                ..Day::default()
            };
        }
        d
    }

    /// What the brake says of a notice of one kind (`labels`: a label
    /// notice) about to post: posted, paused today, or the notice that trips
    /// its rules, whose pause is then the day's.
    fn verdict(&self, labels: bool, today: &str, now: u64) -> Verdict {
        let mut d = self.brake_day(today, now);
        let day = d.day.clone();
        let (notices, noise, paused) = d.of(labels);
        if paused.is_some() {
            return Verdict::Paused;
        }
        match check_all(&rules(), &events(&day, *notices, *noise, true)).first() {
            Some(f) => {
                let p = paused_of(f, &day, (*notices, *noise), labels, now);
                *paused = Some(p.clone());
                Verdict::Trips(p)
            }
            None => {
                *notices += 1;
                Verdict::Post
            }
        }
    }

    /// Post `n`'s notice to the owner, unless the brake holds it: the post
    /// and its `tool.notified` row in one frame, then `judge.noticed` to the
    /// turn's clients. Blocking: the gate's task runs it off the runtime. A
    /// notice for labels (issue 72) is braked on the labels' own day and
    /// lands no event on the ladder: only `risky`'s notices are the pack's.
    pub(crate) fn post_notice(&self, call: &GateCall, n: &JudgeNoticed, sink: Option<&EventSink>) {
        let Some(core) = self.core() else { return };
        let now = self.brake.now_ms();
        let today = spend::local_day(now);
        match self.verdict(n.for_labels, &today, now) {
            Verdict::Post => {}
            Verdict::Paused => {
                tracing::debug!(judgment = %n.judgment, labels = n.for_labels, "judge: notices are paused today; not posted");
                return;
            }
            Verdict::Trips(p) => {
                self.pause_notices(&core, Some(&call.session_id), &p, n.for_labels);
                return;
            }
        }
        let notice = PolicyNotified {
            session_id: n.session_id.clone(),
            turn_id: n.turn_id.clone(),
            tool_use_id: n.tool_use_id.clone(),
            correlation_id: n.correlation_id.clone(),
            tool: n.tool.clone(),
            input: call.input.clone(),
            summary: n.summary.clone(),
            notice: Notice {
                kind: "judge".into(),
                setting: format!("[judge.packs.\"{}\"] notices = true", n.pack),
                rule: n.line(),
            },
            granted: None,
            task: call.task.then(|| crate::task::short(&call.session_id)),
            by: Some("judge".into()),
            judgment: Some(n.judgment.clone()),
        };
        let body = json!({"kind": "jev_notice", "judgment": n.judgment, "tool": n.tool,
            "summary": n.summary, "percent": n.percent, "reasons": n.reasons, "line": n.line(),
            "call": n.correlation_id, "task": notice.task, "labels": n.labels,
            "for_labels": n.for_labels,
            crate::outbox::ANNOUNCE_KEY: background(&core, call)});
        let written = (|| -> anyhow::Result<()> {
            let (a, mut frame) = core
                .outbox
                .stage_to_operator(Some(&call.session_id), body)?;
            let f = JudgeNotified {
                notice: &notice,
                noticed: n,
                post: &a.correlation_id,
            };
            let mut r = crate::fact::row(&f, Some(&n.session_id), Some(&n.turn_id))?;
            r.key = Some(notice_key(&n.judgment));
            frame.push(r.scoped(SCOPE));
            self.store.append(&frame)?;
            core.outbox.posted(&a);
            Ok(())
        })();
        if let Err(e) = written {
            tracing::warn!(error = %format!("{e:#}"), "judge: a notice's frame was not written");
            let mut d = self.brake.lock();
            let counted = d.of(n.for_labels).0;
            *counted = counted.saturating_sub(1);
            return;
        }
        if !n.for_labels {
            // Each `risky` notice posted counts toward security's day brake
            // on the ladder (26a: more than 30 in a day).
            let day = self.today();
            // Counted on the version standing in the pack's place (25f),
            // whose rules are the pack's.
            let placed = self.placed(SECURITY_PACK, &n.session_id);
            self.land(&placed, CanaryEvent::Notice { day });
        }
        let f = JudgeNotified {
            notice: &notice,
            noticed: n,
            post: "",
        };
        let to = match sink {
            Some(s) => To::Sink(s),
            None => To::Session(&core.bus, &n.session_id),
        };
        if let Some(narrator) = self.narrator.get() {
            Rec {
                narrator,
                session: Some(&n.session_id),
                turn: Some(&n.turn_id),
                to,
                store: &self.store,
            }
            .announce(&f);
        }
    }

    /// The brake fired: one frame with the `judge.paused` row, the post that
    /// says so, and the META mark. `risky`'s pause is the ladder's day brake
    /// too; the labels' (`labels`) is their own, under a key the ladder does
    /// not read.
    fn pause_notices(
        &self,
        core: &crate::rpc::Core,
        session: Option<&str>,
        p: &Paused,
        labels: bool,
    ) {
        let (what, key, meta) = match labels {
            false => ("notices", paused_key(&p.day), META_KEY),
            true => ("label_notices", label_paused_key(&p.day), LABELS_META_KEY),
        };
        let f = JudgeNoticesPaused {
            pack: SECURITY_PACK,
            what,
            day: &p.day,
            until: &p.until,
            rule: &p.rule,
            why: &p.why,
            short: &p.short,
        };
        let text = paused_text(&p.short, labels);
        let written = (|| -> anyhow::Result<()> {
            let body = json!({"kind": "jev_paused", "text": text, "rule": p.rule, "day": p.day,
                "until": p.until, "what": what});
            let (a, mut frame) = core.outbox.stage_to_operator(session, body)?;
            let mut r = crate::fact::row(&f, None, None)?;
            r.key = Some(key);
            frame.push(r.scoped(SCOPE));
            frame.push(NewRecord::json(kinds::META, Some(meta), p)?);
            self.store.append(&frame)?;
            core.outbox.posted(&a);
            Ok(())
        })();
        match written {
            Ok(()) => {
                self.announce(None, None, &f);
                // The ladder reads `risky`'s pause as security's day brake
                // (26a, by its key): read it again now, so it says so today.
                if !labels {
                    self.ladder().reload();
                }
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), what, "judge: the notices' pause was not written")
            }
        }
    }

    /// A label written on a judgment (`judge.label`, any surface): an
    /// owner's `noise` on a judgment of the pack's line counts toward the
    /// brake of the notice it was given on (a label notice's, or `risky`'s),
    /// and a label on a noticed judgment shows on its post, whose buttons go.
    /// True when the judgment's notice was for its labels (issue 72): its
    /// label is the label notices' alone, and the caller lands nothing of it
    /// on the ladder, whose rules are `risky`'s notices'.
    pub(crate) fn after_label(&self, core: &crate::rpc::Core, label: &Labeled<'_>) -> bool {
        let session = label.session.unwrap_or_default();
        let line = security_line(Some(label.pack)) || self.root_of(label.pack) == SECURITY_PACK;
        if !line {
            return false;
        }
        let noticed = self
            .store
            .ledger_by_key(&notice_key(label.judgment))
            .ok()
            .flatten()
            .and_then(|r| r.decode::<LedgerRow>().ok());
        let labels = noticed
            .as_ref()
            .is_some_and(|r| r.data["for_labels"] == true);
        if self
            .mode_for(&self.placed(SECURITY_PACK, session), session)
            .mode
            != PackMode::Live
        {
            return labels;
        }
        if *label.label == "noise" {
            let now = self.brake.now_ms();
            let today = spend::local_day(now);
            let tripped = {
                // A run's first use reads the day from the store, which
                // holds this label's row already: it counts once.
                let read = !self.brake.lock().loaded;
                let mut d = self.brake_day(&today, now);
                let day = d.day.clone();
                let (notices, noise, paused) = d.of(labels);
                if !read {
                    *noise += 1;
                }
                let fired = check_all(&rules(), &events(&day, *notices, *noise, false));
                match (&*paused, fired.first()) {
                    (None, Some(f)) => {
                        let p = paused_of(f, &day, (*notices, *noise), labels, now);
                        *paused = Some(p.clone());
                        Some(p)
                    }
                    _ => None,
                }
            };
            if let Some(p) = tripped {
                self.pause_notices(core, label.session, &p, labels);
            }
        }
        let Some(row) = noticed else { return labels };
        let body = json!({"kind": "jev_labeled", "notice": row.data["post"], "judgment": label.judgment,
            "label": label.label, "who": label.who, "via": label.via});
        if let Err(e) = core.outbox.to_operator(None, body) {
            tracing::warn!(error = %format!("{e:#}"), "judge: a notice's label was not posted");
        }
        labels
    }

    /// Health's word on the notices: `on`, `paused until <day>: <why>`, or
    /// `off`, and the label notices' pause after it when they are paused
    /// today (issue 72). A read at most: the brake's day when this run has
    /// one, else the META marks.
    pub(crate) fn notices_state(&self) -> String {
        // The config's switches first (`mode_of`: the judge, `max_mode`, the
        // pack's line, `notices`), then the ladder, read only once loaded:
        // health never reads it itself. A pause today reads as paused,
        // though the ladder takes it as a day's brake; any other move down
        // as off (26a).
        if self.cfg.mode_of(SECURITY_PACK, PackMode::Live) != PackMode::Live {
            return "off".into();
        }
        let today = spend::local_day(self.brake.now_ms());
        let today = today.as_str();
        let (paused, labels) = {
            let d = self.brake.lock();
            let meta = |key: &str| {
                self.store
                    .get_meta::<Paused>(key)
                    .ok()
                    .flatten()
                    .filter(|p| p.day == today)
            };
            match d.loaded && d.day == today {
                true => (d.paused.clone(), d.labels.paused.clone()),
                false => (meta(META_KEY), meta(LABELS_META_KEY)),
            }
        };
        let acts = !self.ladder().is_loaded()
            || self
                .ladder()
                .standing(&self.placed(SECURITY_PACK, ""))
                .rung
                .acts();
        let word = match paused {
            Some(p) => format!("paused until {}: {}", p.until, p.short),
            None if acts => "on".into(),
            None => return "off".into(),
        };
        match labels {
            Some(l) => format!(
                "{word}; label notices paused until {}: {}",
                l.until, l.short
            ),
            None => word,
        }
    }

    /// The brake's own clock (tests move it).
    pub fn brake(&self) -> &Brake {
        &self.brake
    }
}

/// A label as the brake and a notice's post read it.
pub struct Labeled<'a> {
    pub pack: &'a str,
    pub judgment: &'a str,
    pub label: &'a Value,
    pub who: &'a str,
    pub via: &'a str,
    pub session: Option<&'a str>,
}

/// Whether a label's pack is a learned version of v3's line (25f): its name
/// a learned version of `security` (101 up). v1's learned versions share
/// the id; their labels' rows carry no root, so a learned security version
/// counts toward the notices' brake only while it stands in v3's place,
/// which `JudgeService::after_label` checks as each label lands.
fn learned_v3(pack: Option<&str>) -> bool {
    pack.and_then(|p| p.strip_prefix("security.v"))
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(theseus_judge::propose::is_learned)
}

/// The brake's post (theseus-x8b9k); the label notices' (issue 72) says
/// that `risky`'s warnings go on.
pub(crate) fn paused_text(why: &str, labels: bool) -> String {
    match labels {
        false => crate::owner_note::note(
            crate::owner_note::Kind::Fyi,
            &format!("Theseus's warnings are paused until tomorrow: {why}"),
            "the day's limit on how many warnings Theseus sends",
            "",
        ),
        true => crate::owner_note::note(
            crate::owner_note::Kind::Fyi,
            &format!("Theseus's label notices are paused until tomorrow: {why}"),
            "the day's limit on how many label notices Theseus sends; its risk warnings go on",
            "",
        ),
    }
}

#[cfg(test)]
mod tests {
    use theseus_protocol::LedgerKind;

    use super::*;

    /// Review round 1 (finding 2): a `noise` today on a label notice of an
    /// earlier day counts toward the labels' day, as it did when it landed:
    /// its notice, which a page of today's rows does not hold, is read by its
    /// key, once per judgment. A noise on a `risky` notice counts toward
    /// `risky`'s day.
    #[test]
    fn todays_noise_on_an_earlier_label_notice_counts_toward_the_labels_day() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
        let notice = |j: &str, labels: bool| {
            let data =
                json!({"id": notice_key(j), "by": "judge", "judgment": j, "for_labels": labels});
            let row = LedgerRow::new(LedgerKind::ToolNotified, Some("ses_heron"), None, data);
            let mut r = NewRecord::json(kinds::LEDGER, Some(&notice_key(j)), &row).unwrap();
            r.key = Some(notice_key(j));
            r.scoped(SCOPE)
        };
        store
            .append(&[
                notice("jdg_y1", true),
                notice("jdg_y2", true),
                notice("jdg_y3", false),
            ])
            .unwrap();
        let now = theseus_protocol::now_unix_ms();
        let noise = |j: &str| {
            let data = json!({"judgment": j, "pack": SECURITY_PACK, "label": "noise", "source": "operator"});
            let mut row = LedgerRow::new(LedgerKind::JudgeLabel, Some("ses_heron"), None, data);
            row.at_unix_ms = now;
            row
        };
        // Today's rows alone: the three notices are yesterday's, not among them.
        let rows = [
            noise("jdg_y1"),
            noise("jdg_y2"),
            noise("jdg_y3"),
            noise("jdg_y1"),
        ];
        let mut d = Day {
            day: spend::local_day(now),
            loaded: true,
            ..Day::default()
        };
        let read = count_all(&mut d, &rows, &store);
        assert_eq!((d.labels.noise, d.noise), (3, 1), "{d:?}");
        assert_eq!(read, 3, "each earlier notice read once, by its key");
    }

    /// The brake's rules are v3's, as the ladder reads them, and are the
    /// numbers `security.v1`'s file gave it: nothing was lost in the move.
    #[test]
    fn the_brake_reads_v3s_rollback_rules() {
        assert_eq!(
            rules(),
            [
                RollbackRule::NoticesPerDay { max: 30 },
                RollbackRule::LabelsPerDay {
                    label: "noise".into(),
                    count: 3
                },
            ]
        );
        let v1 = theseus_judge::pack::retired("security.v1").unwrap();
        assert_eq!(rules(), v1.rollback, "the same rules v1 gave it");
    }
}

//! The judge's facts (M5 23a, 23b, 24; design §2.5, §2.13): what
//! `crate::judge` records of the judgments it makes. Each is a ledger row and
//! its sentences (23b). The judge runs after the turn it judges, outside every
//! turn, so no fact here draws a span: the turn's trace carries the
//! dispatch's mark (`judge::mark`; the gate's under its call's span), and a
//! live judgment's span comes with the first live pack (26b). Judgments
//! stream on `ledger.tail`; the one notification is a notified call's score
//! (`judge.scored`, step 24: a notification and nothing else, its `judge.call`
//! row the record). Their rows ride in the judge's own batched frames
//! (`judge::sink`), never in a turn's; their sentences are said once the
//! frame is written, and their metrics recorded there
//! (`Telemetry::record_judgment`). The operator's labels (`judge.label`, 24)
//! ride in the press's frame.

use serde_json::{json, Value};
use theseus_judge::band::Top;
use theseus_judge::breaker::Transition;
use theseus_judge::{Judgment, Outcome, Verdict};
use theseus_protocol::{Event, LedgerKind, NarrativePart};

use super::{Fact, Say};
use crate::judge::mark::mode_str;

/// Dollars from micro-dollars, as the narrative says them.
fn usd(micros: u64) -> String {
    format!("${:.2}", micros as f64 / 1_000_000.0)
}

/// Whether a judgment disagrees with the baseline (23b's definition): it
/// was answered by the model its pack pins, and its pack's deciding
/// questions reach the act verdict (`theseus_judge::decide`), so Jev, sure
/// enough to act, would have done otherwise than the baseline did. For
/// `loop.v1` that is `announced_unfinished` leaning true in the act band: the
/// baseline ended a turn whose last message promised more. A verdict to ask
/// is not counted: the baseline asks no one, and an ask is not an act.
pub fn disagrees(j: &Judgment) -> bool {
    j.actionable()
        && theseus_judge::pack::by_name(&j.pack)
            .is_some_and(|p| theseus_judge::decide(&p, &j.answers).verdict == Verdict::Act)
}

/// The answer a judgment is said by (23b): its pack's deciding Choice or
/// Score (the pack's own verdict: `loop.v1`'s `work_state`), else a deciding
/// Noul, else any whole answer, each by question id; else the first answer.
pub fn headline(j: &Judgment) -> Option<&theseus_judge::judge::AnswerRecord> {
    use theseus_judge::client::Kind;
    let whole = |id: &str| j.answers.iter().find(|a| a.about.is_none() && a.def == id);
    theseus_judge::pack::by_name(&j.pack)
        .and_then(|p| {
            let by = |ok: &dyn Fn(&theseus_judge::pack::QuestionDef) -> bool| {
                p.questions
                    .iter()
                    .filter(|q| ok(q))
                    .find_map(|q| whole(&q.id))
            };
            by(&|q| q.decides && q.kind != Kind::Noul)
                .or_else(|| by(&|q| q.decides))
                .or_else(|| by(&|_| true))
        })
        .or_else(|| j.answers.first())
}

/// What a point judges, as a sentence names it.
fn judged_thing(point: &str) -> &'static str {
    match point {
        "loop_end" => "the stop",
        "gate" => "the call",
        "inbound" => "the message",
        "compile" => "the context",
        "exchange_end" => "the exchange",
        _ => "the probe",
    }
}

/// The mode as the narrative says it: `measured`, `in canary`, `live`.
fn mode_words(mode: theseus_judge::Mode) -> &'static str {
    match mode_str(mode) {
        "measured" => "measured",
        "canary" => "in canary",
        _ => "live",
    }
}

/// An answer's lean, short: `progressing`, `level 2`, `yes`, `no`.
fn lean(top: &Top) -> String {
    match top {
        Top::Choice(c) => c.clone(),
        Top::Level(n) => format!("level {n}"),
        Top::Noul(true) => "yes".into(),
        Top::Noul(false) => "no".into(),
    }
}

/// What the baseline did, from the context the core gave the judgment.
fn baseline(j: &Judgment) -> &'static str {
    match j.context.get("decision").and_then(Value::as_str) {
        Some("no_tool_calls") => "The baseline ended the turn",
        _ => "The baseline decided",
    }
}

/// The judgment's sentence: `Jev, live, judged the stop: progressing (0.81,
/// act band). The baseline ended the turn; recorded.`
pub fn sentence(j: &Judgment) -> String {
    let point = serde_json::to_value(j.point)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    let (mode, thing) = (mode_words(j.mode), judged_thing(&point));
    match &j.outcome {
        Outcome::Answered => {
            let first = headline(j).map_or_else(
                || "no answer".to_string(),
                |a| {
                    let band = serde_json::to_value(a.band.band)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_default();
                    format!("{} ({:.2}, {band} band)", lean(&a.band.top), a.band.value)
                },
            );
            let mut s = format!("Jev, {mode}, judged {thing}: {first}.");
            if j.model_drift {
                s.push_str(&format!(
                    " It was answered by {}, not the pinned {}, so nothing may act on it.",
                    j.answered_by.as_deref().unwrap_or("another model"),
                    j.model
                ));
            }
            let acted = match j.mode {
                theseus_judge::Mode::Measured => "recorded, not acted on",
                _ => "recorded",
            };
            let against = if disagrees(j) { " Jev disagrees." } else { "" };
            s.push_str(&format!(" {}; {acted}.{against}", baseline(j)));
            s
        }
        Outcome::Skipped { reason } => {
            let why = serde_json::to_value(reason)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            format!("Jev, {mode}, did not judge {thing}: skipped ({why}).")
        }
        Outcome::Failed { class, .. } => {
            format!("Jev, {mode}, could not judge {thing}: the call failed ({class}).")
        }
    }
}

/// One judgment, whatever became of it: answered, skipped, or failed. The
/// row is the judgment whole (pack and version, the state's digest and
/// size, every answer with its band, usage, cost, timing, the outcome and
/// its error class, and the core's context), keyed by its id and scoped
/// `judge:<pack id>` by the sink, with the budget that paid.
pub struct JudgeCall<'a> {
    pub judgment: &'a Judgment,
    /// `judge`: the judge's own day budget (§2.6); rows from before issue 176
    /// say `shadow` of the same one.
    pub budget: &'a str,
}

impl Fact for JudgeCall<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeCall);

    /// The judgment whole, the budget that paid, and (23b) whether it
    /// disagrees with the baseline, as `disagrees` defines it, and the
    /// question it is said by (`headline`).
    fn row(&self) -> Value {
        let mut v = serde_json::to_value(self.judgment).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            o.insert("budget".into(), json!(self.budget));
            o.insert("disagrees".into(), json!(disagrees(self.judgment)));
            o.insert(
                "headline".into(),
                json!(headline(self.judgment).map(|a| a.question.clone())),
            );
        }
        v
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(NarrativePart::Turn, sentence(self.judgment));
    }
}

/// The judge's day budget is spent: nothing more is asked until local
/// midnight, and it is said once a day. (`what: "live"` in the row tells it
/// from a pause of the notices; a row from before issue 176 may say
/// `shadow`, of the part of the budget that experiments had.)
pub struct JudgePaused<'a> {
    pub day: &'a str,
    pub limit_micros: u64,
    pub spent_micros: u64,
    pub needed_micros: u64,
}

impl Fact for JudgePaused<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgePaused);

    fn row(&self) -> Value {
        json!({"what": "live", "day": self.day, "limit_micros": self.limit_micros,
            "spent_micros": self.spent_micros, "needed_micros": self.needed_micros})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            NarrativePart::Session,
            format!(
                "Judging paused: today's {} is spent. It resumes at local midnight.",
                usd(self.limit_micros)
            ),
        );
    }
}

/// The judge's day reached its limit, or a further multiple of it, and
/// judges on: past the limit the owner is told, at the limit and at
/// each multiple (`1x`, `2x` ...), and only the stop (`stop_micros`;
/// `u64::MAX` none, null in its row) skips a judgment (`JudgePaused`). Said
/// once per multiple a day.
pub struct JudgeOverLine<'a> {
    pub day: &'a str,
    pub line_micros: u64,
    pub multiple: u64,
    /// The highest multiple said before it: one step may pass several.
    pub was: u64,
    pub stop_micros: u64,
    pub spent_micros: u64,
}

impl Fact for JudgeOverLine<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeOverLine);

    fn row(&self) -> Value {
        json!({"what": "live", "day": self.day, "line_micros": self.line_micros,
            "multiple": self.multiple, "was": self.was,
            "stop_micros": (self.stop_micros != u64::MAX).then_some(self.stop_micros),
            "spent_micros": self.spent_micros})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let then = match self.stop_micros {
            u64::MAX => ", and goes on. Nothing stops it by itself.".to_string(),
            s if self.line_micros.saturating_mul(self.multiple) < s => {
                format!(", and goes on. It stops at {}.", usd(s))
            }
            _ => ". That is where it stops: nothing more fits.".to_string(),
        };
        say.line(
            NarrativePart::Session,
            format!(
                "Judging is at {}x its {} limit for today{}{then}",
                self.multiple,
                usd(self.line_micros),
                match self.multiple > self.was + 1 {
                    true => format!(
                        " (past {}x to {}x in one step)",
                        self.was + 1,
                        self.multiple
                    ),
                    false => String::new(),
                }
            ),
        );
    }
}

/// Judging resumed (23b): the first judgment of a new local day
/// after a day it paused, in this process (a restart forgets the pause, and
/// says nothing).
pub struct JudgeResumed<'a> {
    pub day: &'a str,
    pub paused_day: &'a str,
}

impl Fact for JudgeResumed<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeResumed);

    fn row(&self) -> Value {
        json!({"day": self.day, "paused_day": self.paused_day})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            NarrativePart::Session,
            format!(
                "Judging resumed: a new day ({}) after {}'s pause.",
                self.day, self.paused_day
            ),
        );
    }
}

/// A start found today's block reserved past what its rows settled (a crash
/// lost up to a block's rest): the rest is booked as spent, conservatively.
pub struct JudgeBlockBooked<'a> {
    pub day: &'a str,
    pub reserved_micros: u64,
    pub settled_micros: u64,
}

impl Fact for JudgeBlockBooked<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeBlockBooked);

    fn row(&self) -> Value {
        json!({"day": self.day, "reserved_micros": self.reserved_micros,
            "settled_micros": self.settled_micros,
            "booked_micros": self.reserved_micros.saturating_sub(self.settled_micros)})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            NarrativePart::Session,
            format!(
                "The judge booked {} of today's reserved block as spent: a stop lost what it settled.",
                usd(self.reserved_micros.saturating_sub(self.settled_micros))
            ),
        );
    }
}

/// The breaker opened, opened again after a failed probe, or closed.
pub struct JudgeCircuit<'a> {
    pub transition: &'a Transition,
    /// The judgment whose call moved it.
    pub judgment: &'a str,
    /// A breaker of its own (`rerank`, 32d); none for the shared one.
    pub breaker: Option<&'a str>,
}

impl Fact for JudgeCircuit<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeCircuit);

    fn row(&self) -> Value {
        let mut row = json!({"transition": self.transition, "judgment": self.judgment});
        if let Some(b) = self.breaker {
            row["breaker"] = json!(b);
        }
        row
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let text = match (self.breaker, self.transition) {
            (None, Transition::Opened { failures, for_secs }) => format!(
                "Jev's breaker opened after {failures} failures in a row: judgments skip for {for_secs} s, then one probe."
            ),
            (None, Transition::Reopened { for_secs }) => {
                format!("Jev's probe failed: the breaker opens again for {for_secs} s.")
            }
            (None, Transition::Closed) => "Jev answered the probe: the breaker closed.".into(),
            (Some(b), Transition::Opened { failures, for_secs }) => format!(
                "Jev's {b} breaker opened after {failures} failures in a row: {b} judgments skip for {for_secs} s, then one probe; the other packs keep the shared breaker."
            ),
            (Some(b), Transition::Reopened { for_secs }) => {
                format!("Jev's {b} probe failed: the {b} breaker opens again for {for_secs} s.")
            }
            (Some(b), Transition::Closed) => {
                format!("Jev answered the {b} probe: the {b} breaker closed.")
            }
        };
        say.line(NarrativePart::Session, text);
    }
}

/// Judgments nobody waited for that were shed for want of a free in-flight permit since the
/// last such row (one a minute at most).
pub struct JudgeShed {
    pub shed: u64,
}

impl Fact for JudgeShed {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeShed);

    fn row(&self) -> Value {
        json!({"shed": self.shed})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let n = match self.shed {
            1 => "1 judgment".to_string(),
            n => format!("{n} judgments"),
        };
        say.line(
            NarrativePart::Session,
            format!("Jev shed {n}: every in-flight permit was taken."),
        );
    }
}

/// A notified call's security score landed, after its notice
/// (`judge.scored`; step 24, design §2.8b): told to the turn's clients, who
/// add `risk N% (live)` to the notice's line, with the call's labels (issue 72). No row: the judgment's
/// `judge.call` row is the record.
pub struct JudgeScored<'a> {
    pub scored: &'a theseus_protocol::judge::JudgeScored,
}

impl Fact for JudgeScored<'_> {
    const METHOD: Option<&'static str> = Some(theseus_protocol::notify::JUDGE_SCORED);

    fn event(&self) -> Option<Event> {
        Some(Event::JudgeScored(self.scored.clone()))
    }
}

/// A label on a judgment (`judge.label`, design §2.5): keyed `lbl_<id>` and
/// scoped `judge:<pack id>` by its writer. In step 24 the operator's "should
/// have asked" press on a call labels each of that call's `gate` judgments
/// `risky`, at weight 1.0, in the press's frame. Declines and approvals are
/// system labels the learning ledger derives nightly (§2.9, step 25c).
pub struct JudgeLabel<'a> {
    pub id: &'a str,
    pub judgment: &'a str,
    pub pack: &'a str,
    /// The question it labels, or `None` for all of them.
    pub question: Option<&'a str>,
    /// A per-item question's item (`<node>#<chunk>` for rerank.v1's
    /// `helps.3`, 32d): the key it was asked about.
    pub about: Option<&'a str>,
    pub label: Value,
    /// `operator`, `system`, `audit`, or `replay` (a whole-turn replay's).
    pub source: &'a str,
    pub who: &'a str,
    /// Through what: `cli`, `discord`, `web`.
    pub via: &'a str,
    pub weight: f64,
    pub note: &'a str,
    /// The call it was of, when it was a call's.
    pub correlation_id: Option<&'a str>,
    /// A system label's rule (`continuation`, `declined`, …; 25c), which
    /// with the judgment and question makes its key: none for a person's.
    pub rule: Option<&'a str>,
}

impl Fact for JudgeLabel<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeLabel);

    fn row(&self) -> Value {
        let mut row = json!({"id": self.id, "judgment": self.judgment, "pack": self.pack,
            "question": self.question, "label": self.label, "source": self.source,
            "who": self.who, "via": self.via, "weight": self.weight, "note": self.note,
            "correlation_id": self.correlation_id, "rule": self.rule});
        if let Some(about) = self.about {
            row["about"] = json!(about);
        }
        row
    }

    fn narrate(&self, say: &mut Say<'_>) {
        // A system label is the report's, said in its summary, and an
        // audit's its run's (25d); a person's is said here.
        if matches!(self.source, "system" | "audit" | "replay") {
            return;
        }
        let what = self
            .question
            .map_or_else(|| "the whole judgment".to_string(), |q| format!("`{q}`"));
        say.line(
            NarrativePart::Session,
            format!(
                "{} labeled {what} of {} judgment {} {} (through {}).",
                self.who, self.pack, self.judgment, self.label, self.via
            ),
        );
    }
}

/// A pack version's learning report (`judge.report`, 25c; design §2.9),
/// scoped `judge:<pack id>` and keyed `rpt_<date>_<pack name>` by its writer,
/// so a day's report is one lookup and a run again the same day supersedes
/// it. The row is the report whole: `<state dir>/learning/<date>.json` is
/// rebuilt from these rows.
pub struct JudgeReport<'a> {
    pub date: &'a str,
    pub trigger: &'a str,
    pub at_unix_ms: u64,
    pub labels: &'a theseus_protocol::learning::LabelCounts,
    pub pack: &'a theseus_protocol::learning::PackReport,
}

impl Fact for JudgeReport<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeReport);

    fn row(&self) -> Value {
        json!({"date": self.date, "trigger": self.trigger, "at_unix_ms": self.at_unix_ms,
            "labels": self.labels, "report": self.pack})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let p = self.pack;
        let h = &p.holdout;
        let holdout = h.insufficient.as_deref().map_or_else(
            || {
                format!(
                    "its holdout is sufficient ({} judgments)",
                    h.judgments.len()
                )
            },
            |why| format!("its holdout is insufficient ({why})"),
        );
        say.line(
            NarrativePart::Session,
            format!(
                "The learning report for {} ({}): {} calls, {} labeled; {holdout}.",
                p.pack, self.date, p.calls, p.labeled
            ),
        );
    }
}

/// The operator's label on a judgment (design §2.5's `judge.label`; M5
/// 28b): an accepted or rejected proposal of a person. Keyed `lbl_<id>`
/// and scoped `judge:<pack id>` by its writer, in the frame that writes the
/// membership an accept makes. Labels are rows, never edits, so the
/// learning ledger (25c) takes them over as they are. Step 24's press
/// labels are the other fact that writes `judge.label` ([`JudgeLabel`]).
pub struct ProposalLabel<'a> {
    /// `lbl_<uuid v7>`.
    pub id: &'a str,
    pub judgment: &'a str,
    /// `people.v2` or `people_seen.v1`.
    pub pack: &'a str,
    /// The question labelled (`match`, or the gate's own).
    pub question: &'a str,
    /// `accepted` or `rejected`.
    pub label: &'a str,
    /// What the judgment answered (a held person's id, `new_person`).
    pub answer: &'a str,
    /// The person the session joined, on an accept.
    pub topic: Option<&'a str>,
    pub who: &'a str,
    pub via: &'a str,
    pub note: Option<&'a str>,
}

impl Fact for ProposalLabel<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgeLabel);

    fn row(&self) -> Value {
        json!({"id": self.id, "judgment": self.judgment, "pack": self.pack,
               "question": self.question, "label": self.label, "answer": self.answer,
               "topic": self.topic, "source": "operator", "who": self.who, "via": self.via,
               "weight": 1.0, "note": self.note})
    }

    fn narrate(&self, say: &mut super::Say<'_>) {
        let what = match (self.label, self.topic) {
            ("accepted", Some(t)) => format!("accepted Jev's proposal, and the session joins {t}"),
            _ => format!("rejected Jev's proposal ({})", self.answer),
        };
        say.line(
            theseus_protocol::NarrativePart::Session,
            format!("Ontology: {} {what} ({}).", self.who, self.judgment),
        );
    }
}

/// The gate pack's live notice after an open call it was sure was risky, or
/// (issue 72) after a call that ran unanswered with a label in its act band
/// (step 24's notices; design §2.8b with the pack in v1's place): a `tool.notified`
/// row with `by: judge` and the judgment, keyed `notice_<judgment>` and
/// scoped `judge:security` by its writer, in the frame of the notice's
/// post to the owner (never a turn's), and `judge.noticed` to the turn's
/// clients. The row reads as a `PolicyNotified` with the judge's fields.
pub struct JudgeNotified<'a> {
    pub notice: &'a theseus_protocol::PolicyNotified,
    pub noticed: &'a theseus_protocol::judge::JudgeNoticed,
    /// The owner's post's correlation id: a label edits it.
    pub post: &'a str,
}

impl Fact for JudgeNotified<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ToolNotified);
    const METHOD: Option<&'static str> = Some(theseus_protocol::notify::JUDGE_NOTICED);

    fn row(&self) -> Value {
        let mut v = serde_json::to_value(self.notice).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            let n = self.noticed;
            o.insert("pack".into(), json!(n.pack));
            o.insert("mode".into(), json!(n.mode));
            o.insert("risky".into(), json!(n.risky));
            o.insert("percent".into(), json!(n.percent));
            o.insert("reasons".into(), json!(n.reasons));
            o.insert("labels".into(), json!(n.labels));
            o.insert("for_labels".into(), json!(n.for_labels));
            o.insert("post".into(), json!(self.post));
            o.insert(
                "id".into(),
                json!(crate::judge::notice::notice_key(&n.judgment)),
            );
        }
        v
    }

    fn event(&self) -> Option<Event> {
        Some(Event::JudgeNoticed(self.noticed.clone()))
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let n = self.noticed;
        say.line(
            NarrativePart::Tool,
            format!(
                "Jev, live, noticed `{}` after it ran: {}. The owner was told; the call never waited.",
                n.tool,
                n.line()
            ),
        );
    }
}

/// The gate pack's notices paused for the rest of the local day: a rule of
/// the `security` pack's rollback rules fired (design §2.7's brake). A
/// `judge.paused` row with `pack` and `what: "notices"`, unlike the day
/// budget's, scoped `judge:security` by its writer; the pack is off until
/// then. Step 26a's ladder reads it as the mode it sets. Or (issue 72)
/// `what: "label_notices"`: the label notices alone paused, on a key of their
/// own that the ladder does not read, and `risky`'s go on.
pub struct JudgeNoticesPaused<'a> {
    pub pack: &'a str,
    /// `notices` or `label_notices`.
    pub what: &'a str,
    /// The local day it pauses, and the day notices come back.
    pub day: &'a str,
    pub until: &'a str,
    /// The rule that fired, and why, in its words and in short.
    pub rule: &'a str,
    pub why: &'a str,
    pub short: &'a str,
}

impl Fact for JudgeNoticesPaused<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::JudgePaused);

    fn row(&self) -> Value {
        if self.what == "label_notices" {
            return json!({"id": crate::judge::notice::label_paused_key(self.day), "pack": self.pack,
                "what": self.what, "day": self.day, "until": self.until,
                "rule": self.rule, "why": self.why, "short": self.short});
        }
        json!({"id": crate::judge::notice::paused_key(self.day), "pack": self.pack,
            "what": "notices", "day": self.day, "until": self.until,
            "rule": self.rule, "why": self.why, "short": self.short, "mode": "off"})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let line = match self.what {
            "label_notices" => format!(
                "Jev's label notices ({}) paused until tomorrow, {}: {}. Its risk notices go on.",
                self.pack, self.until, self.short
            ),
            _ => format!(
                "Jev's notices ({}) paused until tomorrow, {}: {}. No call is judged until then.",
                self.pack, self.until, self.short
            ),
        };
        say.line(NarrativePart::Session, line);
    }
}

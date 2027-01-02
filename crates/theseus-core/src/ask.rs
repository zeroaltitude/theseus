//! `owner_ask` (theseus-j7cje; the owner's target of 2026-10-08: "you'll
//! always be kept in the loop on status, and when your feedback is needed").
//! A task, or a conversation, asks the owner a question with 2 to 6 options
//! and a default it expires to (30 minutes unless it says otherwise, 24 hours
//! at most), instead of guessing or stopping.
//!
//! - **It is a call that waits for the owner, as an approval does.** The gate
//!   asks at every posture (`Plan::authority`), so the execution parks
//!   `Waiting{Confirm}` and the question is an `Ask` (`QuestionKind`) with its
//!   `choices`. The floor never applies: the call acts on nothing.
//! - **An answer is not an approval of a run.** `work.answer` with `choice:<i>`
//!   (or a number from 1, or `other` with a note) binds the confirm as an
//!   approval does, in the same frame as the answer's row and a META record,
//!   `ask.answer.<id>`, holding the choice. The continuation then "runs" the
//!   call, which only reads that record back as its result (`result`):
//!   `The owner chose 2, "Ship it behind the flag"; note: …`.
//! - **One who has others at work goes on** (build 325, `goes_on`): while tasks of the asker run, or a report of theirs is
//!   unread, or a wake of a task's is set, the call is answered at once with [`WENT_ON`], so the reports that come before
//!   the owner's answer are read when they come. The question stands as before, on its card. Its answer, or its expiry,
//!   comes as a wake ([`reaches`]): set with the question for after its expiry, so the asker does not end meanwhile, and
//!   brought to now by the answer.
//! - **Expiry is the driver's tick, not a timer.** A question's life is its
//!   plan's time plus its own (`expiry_of`), read by the same tick that
//!   expires approvals (`expire_questions`); the default applies, or the
//!   result says no one answered (`expire_ask`).
//! - **Private places only**, like the wake tools (`places::public_tool`
//!   does not list it), and answers count from the owner in a private place,
//!   as approvals do (`judge_act`).
//!
//! The pure parts, the input's limits and the words the model reads, are
//! `theseus_protocol::work::ask`.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::{wake_id, Action, Completion, Kernel, NewWake, Outcome};
use theseus_protocol::work::ask::{self as words, AskInput, Choice};
use theseus_store::{kinds, NewRecord};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::exchange::cause;
use crate::toolrun::TurnCtx;

pub use theseus_protocol::work::ask::OWNER_ASK;

/// The META record that holds an `owner_ask`'s answer, by the call's
/// correlation id.
pub const ANSWER_PREFIX: &str = "ask.answer.";

/// What the asker reads who goes on without the answer.
pub const WENT_ON: &str = "Asked; he has not answered yet. His answer comes to you by itself, in this turn or in one it \
                           starts. Until then do only what does not depend on it, and do not ask again.";

/// Ask the question `a` and go on, when others are at work for the asker: the words its call is answered with. None: the
/// turn waits for the owner, who is all it waits for.
pub fn goes_on(tc: &TurnCtx<'_>, a: &Action) -> Result<Option<&'static str>> {
    let Some(e) = tc.kernel.execution(tc.execution_id)? else {
        return Ok(None);
    };
    let others = !e.reports.is_empty()
        || (tc.task.is_some() && !e.wakes.is_empty())
        || (tc.kernel.tasks(Some(tc.execution_id))?.iter()).any(|t| !t.state.is_terminal());
    let Some(ask) = input_of(a).filter(|_| others) else {
        return Ok(None);
    };
    let wake = NewWake {
        due_at_ms: expiry_of(a, tc.confirm_ttl_ms) + 300_000,
        note: format!(
            "no answer came to your question \"{}\"",
            ask.question.trim()
        ),
        ..NewWake::default()
    };
    let cause = cause::Cause::Call(a.correlation_id.clone());
    match cause::set_wake(tc, &a.correlation_id, wake, cause) {
        Ok(_) => Ok(Some(WENT_ON)),
        // It holds as many wakes as it may: the question is waited for, as any other.
        Err(_) => Ok(None),
    }
}

/// In the frame of an answer to `a`, whose record is `answer`: bring it to an asker who went on. False for one who waits for it.
pub fn reaches(k: &Kernel, a: &Action, answer: &NewRecord) -> Result<bool> {
    let Some(ask) = input_of(a) else {
        return Ok(false);
    };
    let answer: AskAnswer = serde_json::from_slice(&answer.payload)?;
    let note = format!(
        "about your question \"{}\": {}",
        ask.question.trim(),
        read_back(&ask, Some(&answer)).0
    );
    let wake = wake_id(&a.correlation_id);
    k.word_wake(&a.execution_id, &wake, &note, &answer.by)
}

/// The question `a` of an asker who went on is answered: no call of its turn is left to settle it, so this does, or else the
/// asker's end.
pub fn settled(k: &Kernel, a: &Action, proposal: &theseus_kernel::Proposal) {
    let (now, by) = (k.now_ms(), Some(crate::turn::OPERATOR));
    let c = Completion {
        correlation_id: a.correlation_id.clone(),
        outcome: Outcome::Succeeded,
        result_ref: None,
        external_op_id: None,
        started_at_ms: now,
        finished_at_ms: now,
        producer: "harness:owner_ask".into(),
        signature: None,
        cost_micros: None,
        detail: None,
    };
    let run = k.authorize_and_dispatch(&a.correlation_id, proposal, by, None);
    let done = run.and_then(|r| r.and_then(|_| k.accept_completion_with(&c, vec![])));
    if let Err(e) = done {
        tracing::warn!(error = %format!("{e:#}"), question = %a.correlation_id, "an answered question was not settled");
    }
}

/// How an `owner_ask` was answered: by the owner, or by its life running out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskAnswer {
    /// The answer's id: `choice:<i>` or `choice:other`; empty when it expired.
    pub option: String,
    /// The owner's words with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Who answered, as the answer's label says; `expiry` for the clock.
    pub by: String,
    pub at_ms: u64,
    /// No one answered in time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expired: bool,
}

impl AskAnswer {
    /// The record, for the frame that binds the confirm.
    pub fn record(&self, correlation_id: &str) -> Result<NewRecord> {
        NewRecord::json(
            kinds::META,
            Some(&format!("{ANSWER_PREFIX}{correlation_id}")),
            self,
        )
    }
}

pub struct OwnerAsk;

impl Tool for OwnerAsk {
    fn name(&self) -> &str {
        OWNER_ASK
    }

    fn description(&self) -> &str {
        "Ask the owner to choose when a decision is truly theirs; otherwise decide and say what \
         you decided. 2 to 6 options; `default` is the number (from 1) that applies if no one \
         answers within `expires_in` minutes (30; at most 1440)."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "question": {"type": "string"},
                "options": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {"label": {"type": "string"}, "detail": {"type": "string"}},
                        "required": ["label"]
                    }
                },
                "default": {"type": "integer"},
                "expires_in": {"type": "integer"}
            },
            "required": ["question", "options"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        // Run again after a restart, it reads the same answer back.
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let a = AskInput::parse(input)?;
        let asked = match ctx.cut.get().head(a.question.trim(), 80) {
            (q, true) => format!("{q}…"),
            (q, false) => q.to_string(),
        };
        Ok(Plan {
            summary: format!("ask the owner: {asked}"),
            // Asking acts on nothing, but only the owner answers it: the
            // gate waits at every posture, as it does for a layer-1 change.
            authority: Some("the owner's decision".into()),
            ..Default::default()
        })
    }
}

/// When a question of `a` expires: its plan's time plus its own life for an
/// `owner_ask`, else plus `ttl_ms` (`[kernel] confirm_ttl_secs`).
pub fn expiry_of(a: &Action, ttl_ms: u64) -> u64 {
    a.planned_at_ms + life_of(a).unwrap_or(ttl_ms)
}

/// An `owner_ask`'s life, in milliseconds.
pub fn life_of(a: &Action) -> Option<u64> {
    input_of(a).map(|i| i.life_ms())
}

/// An `owner_ask` action's input, as asked.
pub fn input_of(a: &Action) -> Option<AskInput> {
    if a.tool != OWNER_ASK {
        return None;
    }
    AskInput::parse(&a.proposal.as_ref()?.args).ok()
}

/// The numbered answers of the question `a`, whoever asks it: none for a yes or a no.
pub fn choices_in(a: &Action) -> Vec<String> {
    a.proposal
        .as_ref()
        .map_or_else(Vec::new, |p| words::choices_on(&a.tool, &p.args))
}

/// Every answer on record, each with the id of its question.
pub fn answers(store: &crate::store::Store) -> Result<Vec<(String, AskAnswer)>> {
    use theseus_store::Store as _;
    let found = || (store.inner()).latest_with_prefix(theseus_store::kinds::META, ANSWER_PREFIX);
    let of = |r: theseus_store::Record| {
        let id = r.key.as_deref()?.strip_prefix(ANSWER_PREFIX)?.to_string();
        Some((id, r.decode().ok()?))
    };
    Ok(theseus_store::blocking(found)?
        .into_iter()
        .filter_map(of)
        .collect())
}

/// Which of its choices the question `id` was answered with, from 0.
pub fn chosen(store: &crate::store::Store, id: &str) -> Result<Option<usize>> {
    let answer = store.get_meta::<AskAnswer>(&format!("{ANSWER_PREFIX}{id}"))?;
    Ok(
        answer.and_then(|a| match words::choice_of(&a.option, words::MAX_OPTIONS) {
            Some(Choice::Pick(i)) => Some(i),
            _ => None,
        }),
    )
}

/// The call's result, run once the confirm is bound: the answer's record read
/// back as the words the model reads. A confirm bound without an answer (the
/// older verb) says so.
pub fn result(
    tc: &TurnCtx<'_>,
    input: &Value,
    correlation_id: &str,
) -> Result<(String, Value), String> {
    let ask: AskInput = parse(input)?;
    let key = format!("{ANSWER_PREFIX}{correlation_id}");
    let answer: Option<AskAnswer> = tc
        .store
        .get_meta(&key)
        .map_err(|e| format!("The owner's answer could not be read: {e:#}"))?;
    Ok(read_back(&ask, answer.as_ref()))
}

/// How a settled card says the owner answered: `2. Ship it behind the flag`,
/// or `in their words: …`.
pub fn answered_line(a: &Action, option: &str, note: Option<&str>) -> String {
    let n = input_of(a).map_or(0, |i| i.options.len());
    match (words::choice_of(option, n), input_of(a)) {
        (Some(Choice::Pick(i)), Some(ask)) => format!("{}. {}", i + 1, ask.options[i].label),
        _ => format!("in their words: {}", note.unwrap_or("").trim()),
    }
}

/// The words and the meta for `answer` to `ask`.
pub fn read_back(ask: &AskInput, answer: Option<&AskAnswer>) -> (String, Value) {
    let n = ask.options.len();
    let Some(ans) = answer else {
        return (
            "The owner's confirmation came without a choice. Ask again, or decide and say what \
             you decided."
                .to_string(),
            json!({"ask": {"answered": false}}),
        );
    };
    if ans.expired {
        let default = ask.default_index();
        return (
            words::expired(ask),
            json!({"ask": {"expired": true, "default": default.map(|i| i + 1)}}),
        );
    }
    let note = ans.note.as_deref();
    match words::choice_of(&ans.option, n) {
        Some(Choice::Pick(i)) => (
            words::chose(ask, i, note),
            json!({"ask": {"chosen": i + 1, "label": ask.options[i].label, "note": note}}),
        ),
        Some(Choice::Other) => (
            words::said_instead(note.unwrap_or("")),
            json!({"ask": {"other": true, "note": note}}),
        ),
        None => (
            "The owner answered with an option this question does not have. Ask again.".to_string(),
            json!({"ask": {"answered": false}}),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask() -> AskInput {
        AskInput::parse(&json!({
            "question": "Ship?",
            "options": [{"label": "Hold"}, {"label": "Ship it behind the flag"}],
            "default": 1
        }))
        .unwrap()
    }

    fn answer(option: &str, note: Option<&str>, expired: bool) -> AskAnswer {
        AskAnswer {
            option: option.into(),
            note: note.map(str::to_string),
            by: "the CLI".into(),
            at_ms: 1,
            expired,
        }
    }

    #[test]
    fn the_model_reads_what_the_owner_chose() {
        let (t, m) = read_back(&ask(), Some(&answer("choice:1", Some("monday"), false)));
        assert_eq!(
            t,
            "The owner chose 2, \"Ship it behind the flag\"; note: monday."
        );
        assert_eq!(m["ask"]["chosen"], 2);
        let (t, _) = read_back(
            &ask(),
            Some(&answer("choice:other", Some("neither"), false)),
        );
        assert!(t.ends_with("their own words: neither"), "{t}");
    }

    #[test]
    fn an_expired_question_says_what_applied() {
        let (t, m) = read_back(&ask(), Some(&answer("", None, true)));
        assert!(t.contains("the default applied: option 1, \"Hold\""), "{t}");
        assert_eq!(m["ask"]["default"], 1);
    }

    /// The plan's summary cuts the question where the call's cut says: a
    /// value it knows across eighty characters is left out whole.
    #[test]
    fn an_asks_summary_stops_before_a_known_value() {
        use crate::tests_cut_sites::{whole_or_absent, V};
        let mut ctx = ToolCtx::default();
        let known = crate::scrub::Scrubber::with_values(vec![(V.into(), "cut_test".into())]);
        ctx.cut = theseus_tools::Cutter::new(std::sync::Arc::new(known.cuts()));
        let input = json!({
            "question": format!("{}{V} ok?", "x".repeat(70)),
            "options": [{"label": "Yes"}, {"label": "No"}]
        });
        let plan = OwnerAsk.plan(&input, &ctx).unwrap();
        whole_or_absent("the summary", &plan.summary, V);
        assert_eq!(plan.summary, format!("ask the owner: {}…", "x".repeat(70)));
    }

    #[test]
    fn a_confirm_without_a_choice_is_not_taken_for_one() {
        let (t, m) = read_back(&ask(), None);
        assert!(t.contains("without a choice"), "{t}");
        assert_eq!(m["ask"]["answered"], false);
    }
}

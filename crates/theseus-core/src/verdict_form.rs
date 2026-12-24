//! `verdict.give`: the form a model answers one of Theseus's own questions with (issue 174, 15). A reviewer of a
//! self branch, the approver of a fix, the fixer, and a panel's blinded reviewer each used to end their reply with a
//! line of set words (`VERDICT: accept`, `FIX: done`) that code looked for. They fill in this form instead.
//!
//! - **Offered to a session that owes one, and to no other** ([`owes`]): put in the turn's request as the chat acts
//!   are (`turn::defer_step`), with the answers that session may give, and in no place's catalog.
//! - **Read from the record.** [`given`] reads the session's newest `verdict.give` call that was taken: the call and
//!   its result are nodes, so a restart loses nothing. What the model writes beside it is not read.
//! - **A missing or a refused form counts as no**, as a missing line did: every reader says which "no" is its own.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::rsi::roles::Role;
use crate::toolrun::{ToolRuntime, TurnCtx};

pub const TOOL: &str = "verdict.give";
/// The tools this module adds, for `[policy.tools]`.
pub const NAMES: [&str; 1] = [TOOL];

/// The most reasons, and answers about tests, a form keeps, and the most characters of each.
const REASONS: usize = 20;
const ANSWERS: usize = 200;
const REASON_CHARS: usize = 1_000;

/// What a reviewer says of one test the change removed or weakened (issue 174, 14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestAnswer {
    /// The finding, as the instructions list it.
    pub finding: String,
    /// The change of this test is right: what it held is still held, or need not be.
    pub right: bool,
    pub why: String,
}

/// How a reviewer checked a proof that was only a broken build (`rsi::join::proof_check`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Checked {
    Running,
    Reading,
}

/// The form, filled in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub verdict: String,
    #[serde(default)]
    pub reasons: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<Checked>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<TestAnswer>,
}

/// Who owes a form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owed {
    Review,
    Approval,
    Fix,
    /// A panel's blinded reviewer (`task_panel`).
    PanelCheck,
}

impl Owed {
    /// The answers it may give.
    pub fn verdicts(self) -> &'static [&'static str] {
        match self {
            Owed::Review => &["accept", "reject", "fix"],
            Owed::Approval => &["accept", "reject"],
            Owed::Fix => &["done", "none"],
            Owed::PanelCheck => &["pass", "fail"],
        }
    }
}

/// The form `tc`'s session owes, if it owes one.
pub fn owes(tools: &ToolRuntime, tc: &TurnCtx<'_>) -> Option<Owed> {
    match tools.self_pr.role_in(tc.store, tc.session_id) {
        Ok(Some(Role::Reviewer)) => return Some(Owed::Review),
        Ok(Some(Role::Approver)) => return Some(Owed::Approval),
        Ok(Some(Role::Fixer)) => return Some(Owed::Fix),
        _ => {}
    }
    tc.task.filter(|t| t.check.is_some())?;
    crate::task_panel::membership(tc.store, tc.session_id).map(|_| Owed::PanelCheck)
}

/// The tool's definition for a session that owes `o`.
pub fn definition(o: Owed) -> Value {
    json!({
        "name": theseus_tools::wire_name(TOOL),
        "description": GiveVerdict.description(),
        "input_schema": schema(o.verdicts(), o == Owed::Review),
    })
}

fn schema(verdicts: &[&str], review: bool) -> Value {
    let mut p = json!({
        "verdict": {"type": "string", "enum": verdicts},
        "reasons": {
            "type": "array",
            "items": {"type": "string"},
            "description": "One reason each, in plain words."
        }
    });
    if review {
        p["checked"] = json!({
            "type": "string",
            "enum": ["running", "reading"],
            "description": "How you checked the proof, where your instructions ask for it."
        });
        p["tests"] = json!({
            "type": "array",
            "description": "One answer for each changed test your instructions list.",
            "items": {
                "type": "object",
                "properties": {
                    "finding": {"type": "string", "description": "The finding, as it is listed."},
                    "right": {"type": "boolean", "description": "What this test held is still held, or need not be."},
                    "why": {"type": "string"}
                },
                "required": ["finding", "right", "why"],
                "additionalProperties": false
            }
        });
    }
    json!({
        "type": "object",
        "properties": p,
        "required": ["verdict", "reasons"],
        "additionalProperties": false
    })
}

/// The form in `input`, checked against what `o` may answer: cut to its bounds, or why it is not taken.
fn read(input: &Value, o: Owed) -> Result<Form, String> {
    let mut f: Form = parse(input)?;
    let may = o.verdicts();
    if !may.contains(&f.verdict.as_str()) {
        return Err(format!(
            "`verdict` is one of {}, not {:?}. Nothing was taken: fill the form in again.",
            may.join(", "),
            crate::scrub::safe::head(&f.verdict, 80).0
        ));
    }
    let cut = |s: &str| {
        crate::scrub::safe::head(s.trim(), REASON_CHARS)
            .0
            .to_string()
    };
    f.reasons = (f.reasons.iter().map(|r| cut(r)))
        .filter(|r| !r.is_empty())
        .take(REASONS)
        .collect();
    f.tests.truncate(ANSWERS);
    for t in &mut f.tests {
        t.why = cut(&t.why);
    }
    Ok(f)
}

/// Take the form (the harness's side): checked, and kept as the call and this result are.
pub fn take(
    tools: &ToolRuntime,
    tc: &TurnCtx<'_>,
    input: &Value,
) -> Result<(String, Value), String> {
    let o = owes(tools, tc).ok_or("Refused: nothing asks this conversation for a verdict.")?;
    let f = read(input, o)?;
    let owed = tools.self_pr.answers_owed(tc.session_id);
    let missing: Vec<&str> = (owed.iter().map(String::as_str))
        .filter(|w| !f.tests.iter().any(|t| t.finding.trim() == *w))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "`tests` answers for none of these, each of which wants its own answer. Nothing was taken: fill the \
             form in again with all of them.\n{}",
            missing.join("\n")
        ));
    }
    let said = f.verdict.clone();
    Ok((
        format!("Taken: {said}. This is your answer; end your turn, or fill the form in again to change it."),
        json!({ "verdict": said }),
    ))
}

/// The newest form `session` gave that was taken; none when it gave none.
pub fn given(store: &crate::store::Store, session: &str, o: Owed) -> Option<Form> {
    use crate::node::{Body, ResultStatus};
    let nodes = store.transcript(session).ok()?;
    let taken = |id: &str| {
        nodes.iter().rev().any(|(_, n)| {
            matches!(&n.body, Body::ToolResult { tool_use_id, status: ResultStatus::Ok, .. } if tool_use_id == id)
        })
    };
    nodes.iter().rev().find_map(|(_, n)| match &n.body {
        Body::ToolCall {
            tool_use_id,
            tool,
            input,
            ..
        } if (*tool == TOOL || *tool == theseus_tools::wire_name(TOOL)) && taken(tool_use_id) => {
            read(input, o).ok()
        }
        _ => None,
    })
}

/// The toollet's side: the harness runs it ([`take`]).
pub struct GiveVerdict;

impl Tool for GiveVerdict {
    fn name(&self) -> &str {
        TOOL
    }

    fn description(&self) -> &str {
        "Give your verdict on what you were asked to judge or do: the one answer that is read. Fill it in once, \
         when you are done; without it your work counts as a no."
    }

    fn input_schema(&self) -> Value {
        schema(
            &["accept", "reject", "fix", "done", "none", "pass", "fail"],
            true,
        )
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn plan(&self, _input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        Ok(Plan {
            summary: "give its verdict".into(),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_asker_takes_its_own_answers_and_no_other() {
        for (o, yes, no) in [
            (Owed::Review, "fix", "pass"),
            (Owed::Approval, "accept", "fix"),
            (Owed::Fix, "done", "accept"),
            (Owed::PanelCheck, "pass", "accept"),
        ] {
            let form = |v: &str| json!({"verdict": v, "reasons": ["the test fails without it"]});
            assert_eq!(read(&form(yes), o).unwrap().verdict, yes);
            let why = read(&form(no), o).unwrap_err();
            assert!(why.contains("Nothing was taken"), "{why}");
            assert!(read(&json!({"reasons": []}), o).is_err(), "no verdict");
        }
        for near in ["accept? no", "Accept", "accepted after a fix", ""] {
            assert!(
                read(&json!({"verdict": near}), Owed::Review).is_err(),
                "{near}"
            );
        }
    }

    #[test]
    fn only_a_review_is_asked_about_tests_and_the_proof() {
        let has = |o, k: &str| !definition(o)["input_schema"]["properties"][k].is_null();
        for k in ["tests", "checked"] {
            assert!(has(Owed::Review, k) && !has(Owed::Approval, k) && !has(Owed::PanelCheck, k));
        }
        let d = definition(Owed::Fix);
        assert_eq!(d["name"], "verdict_give");
        assert_eq!(
            d["input_schema"]["properties"]["verdict"]["enum"],
            json!(["done", "none"])
        );
    }

    #[test]
    fn reasons_are_kept_to_their_bounds() {
        let many: Vec<String> = (0..40).map(|n| format!("  reason {n} ")).collect();
        let f = read(&json!({"verdict": "reject", "reasons": many}), Owed::Review).unwrap();
        assert_eq!(
            (f.reasons.len(), f.reasons[0].as_str()),
            (REASONS, "reason 0")
        );
    }
}

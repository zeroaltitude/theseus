//! `verdict.give`: the form in which a review gives its verdict (issue 174), in place of a line of set words that code looked for:
//! every task that checks another or names what it reviews (`task_review`), a panel's blinded reviewer among them.
//!
//! - **Offered to a session that owes one, and to no other** ([`owes`]): put in the turn's request as the chat acts
//!   are (`turn::defer_step`), and in no place's catalog.
//! - **Read from the record.** [`given`] reads the session's newest `verdict.give` call that was taken: the call and
//!   its result are nodes, so a restart loses nothing. What the model writes beside it is not read.
//! - **A missing or a refused form counts as no**, as a missing line did: every reader says which "no" is its own.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::toolrun::TurnCtx;

pub const TOOL: &str = "verdict.give";
/// The tools this module adds, for `[policy.tools]`.
pub const NAMES: [&str; 1] = [TOOL];

/// The answers it takes.
const VERDICTS: [&str; 2] = ["pass", "fail"];
/// The most reasons a form keeps, and the most characters of each.
const REASONS: usize = 20;
const REASON_CHARS: usize = 1_000;

/// The form, filled in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub verdict: String,
    pub reasons: Vec<String>,
    /// For a fail: what would earn a pass, one each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to_pass: Vec<String>,
}

/// Whether `tc`'s session owes a form.
pub fn owes(tc: &TurnCtx<'_>) -> bool {
    tc.task
        .is_some_and(|t| t.check.is_some() || crate::task_review::named(tc.store, tc.session_id))
}

/// The tool's definition, for a session that owes one.
pub fn definition() -> Value {
    json!({
        "name": theseus_tools::wire_name(TOOL),
        "description": GiveVerdict.description(),
        "input_schema": GiveVerdict.input_schema(),
    })
}

/// The form in `input`, cut to its bounds, or why it is not taken.
fn read(input: &Value) -> Result<Form, String> {
    // What parses is wider than what was offered: a list in an object's place.
    let mut f: Form =
        match input.is_object() {
            true => parse(input)?,
            false => return Err(
                "The form is not filled in as it was given. Nothing was taken: fill it in again."
                    .into(),
            ),
        };
    if !VERDICTS.contains(&f.verdict.as_str()) {
        return Err(format!(
            "`verdict` is one of {}, not {:?}. Nothing was taken: fill the form in again.",
            VERDICTS.join(", "),
            crate::scrub::safe::head(&f.verdict, 80).0
        ));
    }
    let cut = |s: &String| {
        crate::scrub::safe::head(s.trim(), REASON_CHARS)
            .0
            .to_string()
    };
    for list in [&mut f.reasons, &mut f.to_pass] {
        *list = (list.iter().map(cut))
            .filter(|r| !r.is_empty())
            .take(REASONS)
            .collect();
    }
    Ok(f)
}

/// Take the form (the harness's side): checked, and kept as the call and this result are.
pub fn take(tc: &TurnCtx<'_>, input: &Value) -> Result<(String, Value), String> {
    if !owes(tc) {
        return Err("Refused: nothing asks this conversation for a verdict.".into());
    }
    let form = read(input)?;
    if form.verdict == "fail" && form.to_pass.is_empty() {
        return Err("A fail says in `to_pass` what would earn a pass: the file, the change, and the test that shows it. \
             Nothing was taken: fill the form in again."
            .into());
    }
    let said = form.verdict;
    Ok((
        format!("Taken: {said}. This is your answer; end your turn, or fill the form in again to change it."),
        json!({ "verdict": said }),
    ))
}

/// The newest form `session` gave that was taken; none when it gave none. A call's id is the provider's, which may use
/// one again, so a result is its own tool's and the newest call's.
pub fn given(store: &crate::store::Store, session: &str) -> Option<Form> {
    let nodes = store.transcript(session).ok()?;
    read(newest(nodes.iter().map(|(_, n)| &n.body))?).ok()
}

/// What the newest form that was taken says, of a conversation's `bodies` in their order.
fn newest<'a>(bodies: impl Iterator<Item = &'a crate::node::Body>) -> Option<&'a Value> {
    use crate::node::{Body, ResultStatus};
    let ours = |tool: &str| tool == TOOL || tool == theseus_tools::wire_name(TOOL);
    let (mut asked, mut taken) = (None, None);
    for body in bodies {
        match body {
            Body::ToolCall {
                tool_use_id,
                tool,
                input,
                ..
            } if ours(tool) => asked = Some((tool_use_id, input)),
            Body::ToolResult {
                tool_use_id,
                tool,
                status,
                ..
            } if ours(tool) && asked.is_some_and(|(id, _)| id == tool_use_id) => {
                let form = asked.take().filter(|_| *status == ResultStatus::Ok);
                taken = form.map(|(_, said)| said).or(taken);
            }
            _ => {}
        }
    }
    taken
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
        json!({
            "type": "object",
            "properties": {
                "verdict": {"type": "string", "enum": VERDICTS},
                "reasons": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "One reason each, in plain words."
                },
                "to_pass": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "For a fail, what would earn a pass, one each: the file, the change you propose, and the test that shows it."
                }
            },
            "required": ["verdict", "reasons"],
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

    /// A form with a field left out, one it never had, or another asker's answer is no form: `pass` alone is no yes.
    #[test]
    fn a_form_that_is_not_whole_is_not_taken() {
        let ok = json!({"verdict": "pass", "reasons": ["the figures hold"]});
        assert_eq!(read(&ok).unwrap().verdict, "pass");
        for odd in [
            json!({"verdict": "pass"}),
            json!({"reasons": []}),
            json!({"verdict": "accept", "reasons": []}),
            json!({"verdict": "Pass", "reasons": []}),
            json!({"verdict": "pass", "reasons": ["x"], "other": 1}),
            json!(["pass", ["x"]]),
        ] {
            assert!(read(&odd).is_err(), "{odd}");
        }
    }

    #[test]
    fn reasons_are_kept_to_their_bounds() {
        let many: Vec<String> = (0..40).map(|n| format!("  reason {n} ")).collect();
        let f = read(&json!({"verdict": "fail", "reasons": many})).unwrap();
        assert_eq!(
            (f.reasons.len(), f.reasons[0].as_str()),
            (REASONS, "reason 0")
        );
    }

    /// The last form taken is the answer: a later no wins over a yes, a form that was refused changes nothing, and a
    /// result of another tool that used the same id is none of its own.
    #[test]
    fn the_newest_form_that_was_taken_is_the_answer() {
        use crate::node::Body;
        let of = |v: Value| serde_json::from_value::<Body>(v).unwrap();
        let call = |id: &str, verdict: &str| {
            of(
                json!({"kind": "tool_call", "tool_use_id": id, "tool": TOOL, "wire_name": "verdict_give",
                      "input": {"verdict": verdict, "reasons": [format!("so I say {verdict}"), "and the tide is out"]},
                      "assistant_node": "n"}),
            )
        };
        let result = |id: &str, tool: &str, status: &str| {
            of(
                json!({"kind": "tool_result", "tool_use_id": id, "tool": tool, "status": status,
                      "is_error": status != "ok", "content": ""}),
            )
        };
        let says = |bodies: &[Body]| {
            let f = read(newest(bodies.iter())?).unwrap();
            Some((f.verdict, f.reasons))
        };
        let why = |v: &str| vec![format!("so I say {v}"), "and the tide is out".to_string()];
        let took = |v: &str| Some((v.to_string(), why(v)));
        let yes_no = [
            call("a", "pass"),
            result("a", TOOL, "ok"),
            call("b", "fail"),
            result("b", TOOL, "ok"),
        ];
        assert_eq!(says(&yes_no), took("fail"));
        // The same id again, as a provider may give it.
        let same = [
            call("a", "pass"),
            result("a", TOOL, "ok"),
            call("a", "fail"),
            result("a", TOOL, "ok"),
        ];
        assert_eq!(says(&same), took("fail"));
        let refused = [
            call("a", "fail"),
            result("a", TOOL, "ok"),
            call("a", "pass"),
            result("a", TOOL, "error"),
        ];
        assert_eq!(says(&refused), took("fail"));
        let anothers = [
            result("a", "fs.read", "ok"),
            call("a", "pass"),
            result("a", "fs.read", "ok"),
        ];
        assert_eq!(says(&anothers), None);
    }
}

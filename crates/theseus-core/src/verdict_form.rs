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

use crate::rsi::join::contribute::report;
use crate::rsi::join::takes::reader as takes;
use crate::rsi::roles::Role;
use crate::rsi::what_why::Said;
use crate::toolrun::{ToolRuntime, TurnCtx};

pub const TOOL: &str = "verdict.give";
/// The tools this module adds, for `[policy.tools]`.
pub const NAMES: [&str; 1] = [TOOL];

/// The most reasons a form keeps, and the most characters of each and of an answer about a test.
const REASONS: usize = 20;
const REASON_CHARS: usize = 1_000;
/// The most characters of an answer on a pull request.
const ANSWER_CHARS: usize = 6_000;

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
    pub reasons: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<Checked>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<TestAnswer>,
    /// A reviewer's word on the two lines the owner's card opens with (`rsi::what_why`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Said>,
}

/// Who owes a form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owed {
    Review,
    Approval,
    Fix,
    /// A panel's blinded reviewer (`task_panel`).
    PanelCheck,
    /// Who reads what was said on a pull request (`rsi::join::contribute::talk`). Its form has other fields: the two of
    /// [`Form::reasons`] are what was said, in a sentence, and the text that goes with the verdict.
    Answer,
    /// Who reads what somebody offered to the project (`rsi::join::takes::reader`). Its fields are its own: [`given_input`].
    Theirs,
    /// Who makes a case up for a report (`rsi::join::contribute::report`): the same.
    Case,
}

impl Owed {
    /// The answers it may give.
    pub fn verdicts(self) -> &'static [&'static str] {
        match self {
            Owed::Review => &["accept", "reject", "fix"],
            Owed::Approval => &["accept", "reject"],
            Owed::Fix => &["done", "none"],
            Owed::PanelCheck => &["pass", "fail"],
            Owed::Answer => &["nothing", "answer", "change", "person"],
            Owed::Theirs => takes::VERDICTS,
            Owed::Case => &["made", "none"],
        }
    }
}

/// The form `tc`'s session owes, if it owes one.
pub fn owes(tools: &ToolRuntime, tc: &TurnCtx<'_>) -> Option<Owed> {
    match tools.self_pr.role_in(tc.store, tc.session_id) {
        Ok(Some(Role::Reviewer)) => return Some(Owed::Review),
        Ok(Some(Role::Approver)) => return Some(Owed::Approval),
        Ok(Some(Role::Fixer)) => return Some(Owed::Fix),
        Ok(Some(Role::Answerer)) => return Some(Owed::Answer),
        Ok(Some(Role::Taker)) => return Some(Owed::Theirs),
        Ok(Some(Role::Teller)) => return Some(Owed::Case),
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
        "input_schema": match o {
            Owed::Answer => answer_schema(),
            Owed::Theirs => takes::schema(),
            Owed::Case => report::schema(),
            _ => schema(o.verdicts(), o == Owed::Review),
        },
    })
}

fn answer_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "said": {"type": "string", "description": "What was said and by whom, in one plain sentence."},
            "verdict": {"type": "string", "enum": Owed::Answer.verdicts()},
            "text": {"type": "string", "description": "The answer, whole, or what is to be changed; else empty."}
        },
        "required": ["said", "verdict", "text"],
        "additionalProperties": false
    })
}

/// An answerer's form, as [`Form`] has it.
fn read_answer(input: &Value) -> Result<Form, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Said {
        said: String,
        verdict: String,
        text: String,
    }
    let f: Said = parse(input)?;
    let cut = |s: &str, n| crate::scrub::safe::head(s.trim(), n).0.to_string();
    // One line, wherever it is shown.
    let said = f.said.split_whitespace().collect::<Vec<_>>().join(" ");
    let (said, text) = (cut(&said, REASON_CHARS), cut(&f.text, ANSWER_CHARS));
    let wants = matches!(f.verdict.as_str(), "answer" | "change");
    let may = Owed::Answer.verdicts();
    if !may.contains(&f.verdict.as_str()) || said.is_empty() || (wants && text.is_empty()) {
        return Err(format!(
            "`verdict` is one of {}; `said` is never empty, and neither is `text` for `answer` and `change`. Nothing was taken: \
             fill the form in again.",
            may.join(", ")
        ));
    }
    Ok(Form {
        verdict: f.verdict,
        reasons: vec![said, if wants { text } else { String::new() }],
        checked: None,
        tests: vec![],
        lines: None,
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
            "description": "One answer, and only one, for each changed test your instructions list. An accept needs them all.",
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
        p["lines"] = json!({
            "type": "object",
            "description": "Whether each of the two lines the owner's card opens with is true of the diff, where your instructions give them.",
            "properties": {
                "what": {"type": "boolean"},
                "why": {"type": "boolean"},
                "note": {"type": "string", "description": "What is not true, in one plain sentence; empty when both are."}
            },
            "required": ["what", "why", "note"],
            "additionalProperties": false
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
    // Those with fields of their own are read by who asked, whole: here it is enough that they can be.
    let own = |verdict: String| Form {
        verdict,
        reasons: vec![],
        checked: None,
        tests: vec![],
        lines: None,
    };
    match o {
        Owed::Answer => return read_answer(input),
        Owed::Theirs => return takes::read(input).map(|m| own(m.verdict)),
        Owed::Case => return report::read(input).map(|c| own(c.verdict)),
        _ => {}
    }
    if let Some(k) = ["checked", "tests", "lines"]
        .iter()
        .find(|k| o != Owed::Review && input.get(**k).is_some())
    {
        return Err(format!(
            "This form has no `{k}`. Nothing was taken: fill the form in again."
        ));
    }
    // What parses is wider than what was offered: a null, and a list in an object's place.
    let answers = input.get("tests").and_then(Value::as_array);
    let shaped = input.is_object()
        && input.get("checked").is_none_or(Value::is_string)
        && input.get("lines").is_none_or(Value::is_object)
        && answers.is_none_or(|a| a.iter().all(Value::is_object));
    if !shaped {
        return Err(
            "The form is not filled in as it was given. Nothing was taken: fill it in again."
                .into(),
        );
    }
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
    for t in &mut f.tests {
        t.why = cut(&t.why);
    }
    f.lines = f
        .lines
        .map(Said::read)
        .transpose()
        .map_err(|e| format!("{e}. Nothing was taken: fill the form in again."))?;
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
    if f.verdict == "accept" {
        let (tests, lines) = tools.self_pr.answers_owed(tc.session_id);
        let silent = (lines && f.lines.is_none()).then(|| {
            "`lines` says whether each of the card's two lines is true of the diff".to_string()
        });
        if let Some(why) = unanswered(&tests, &f.tests).or(silent) {
            return Err(format!("{why}. Nothing was taken: fill the form in again."));
        }
    }
    let said = f.verdict;
    Ok((
        format!("Taken: {said}. This is your answer; end your turn, or fill the form in again to change it."),
        json!({ "verdict": said }),
    ))
}

/// What `said` leaves open of the tests `owed`: each wants one answer with its reason, and nothing else is one.
pub fn unanswered(owed: &[String], said: &[TestAnswer]) -> Option<String> {
    let of = |w: &str| {
        said.iter()
            .filter(|t| t.finding.trim() == w)
            .collect::<Vec<_>>()
    };
    let open: Vec<&str> = (owed.iter().map(String::as_str))
        .filter(|w| !matches!(of(w).as_slice(), [t] if !t.why.trim().is_empty()))
        .collect();
    if !open.is_empty() {
        return Some(format!(
            "`tests` wants one answer, with why, for each of {}",
            open.join(", ")
        ));
    }
    let other = said
        .iter()
        .find(|t| !owed.iter().any(|w| w == t.finding.trim()));
    other.map(|t| {
        let named = crate::scrub::safe::head(&t.finding, 80).0;
        format!("`tests` answers for {named:?}, which nobody asked about")
    })
}

/// The newest form `session` gave that was taken; none when it gave none. A call's id is the provider's, which may use
/// one again, so a result is its own tool's and the newest call's.
pub fn given(store: &crate::store::Store, session: &str, o: Owed) -> Option<Form> {
    let nodes = store.transcript(session).ok()?;
    read(newest(nodes.iter().map(|(_, n)| &n.body))?.0, o).ok()
}

/// The same as it was filled in, for a form with fields of its own.
pub fn given_input(store: &crate::store::Store, session: &str, o: Owed) -> Option<Value> {
    let nodes = store.transcript(session).ok()?;
    let input = newest(nodes.iter().map(|(_, n)| &n.body))?.0;
    read(input, o).ok().map(|_| input.clone())
}

/// The model that filled that form in. It need not be the one that ended the turn: a refused call goes to another model,
/// and the turn may come back to its own after it.
pub fn given_by(store: &crate::store::Store, session: &str) -> Option<String> {
    let nodes = store.transcript(session).ok()?;
    let (_, answer) = newest(nodes.iter().map(|(_, n)| &n.body))?;
    nodes.iter().find_map(|(_, n)| match &n.body {
        crate::node::Body::AssistantMessage { model, .. } if n.id == answer => Some(model.clone()),
        _ => None,
    })
}

/// What the newest form that was taken says, of a conversation's `bodies` in their order, and the node of the answer
/// that filled it in.
fn newest<'a>(bodies: impl Iterator<Item = &'a crate::node::Body>) -> Option<(&'a Value, &'a str)> {
    use crate::node::{Body, ResultStatus};
    let ours = |tool: &str| tool == TOOL || tool == theseus_tools::wire_name(TOOL);
    let (mut asked, mut taken) = (None, None);
    for body in bodies {
        match body {
            Body::ToolCall {
                tool_use_id,
                tool,
                input,
                assistant_node,
                ..
            } if ours(tool) => asked = Some((tool_use_id, (input, assistant_node.as_str()))),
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
        let mut s = schema(
            &[
                "accept", "reject", "fix", "done", "none", "pass", "fail", "nothing", "answer",
                "change", "person", "take", "ask", "decline", "made",
            ],
            true,
        );
        for more in [answer_schema(), takes::schema(), report::schema()] {
            for (k, v) in more["properties"].as_object().into_iter().flatten() {
                if s["properties"][k].is_null() {
                    s["properties"][k] = v.clone();
                }
            }
        }
        s["required"] = json!(["verdict"]);
        s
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
                read(&json!({"verdict": near, "reasons": []}), Owed::Review).is_err(),
                "{near}"
            );
        }
    }

    #[test]
    fn only_a_review_is_asked_about_tests_and_the_proof() {
        let has = |o, k: &str| !definition(o)["input_schema"]["properties"][k].is_null();
        for k in ["tests", "checked", "lines"] {
            assert!(has(Owed::Review, k) && !has(Owed::Approval, k) && !has(Owed::PanelCheck, k));
        }
        let d = definition(Owed::Fix);
        assert_eq!(d["name"], "verdict_give");
        assert_eq!(
            d["input_schema"]["properties"]["verdict"]["enum"],
            json!(["done", "none"])
        );
    }

    /// Who reads a pull request's comments says what was said, and has a text for an answer and a change alone.
    #[test]
    fn an_answerers_form_has_a_text_where_one_goes_out() {
        let read = |verdict: &str, said: &str, text: &str| {
            let f = json!({"verdict": verdict, "said": said, "text": text});
            read(&f, Owed::Answer).map(|f| f.reasons)
        };
        assert_eq!(
            read("answer", "They ask.", " Yes. ").unwrap(),
            ["They ask.", "Yes."]
        );
        assert_eq!(
            read("person", "They ask.", "I would say no.").unwrap()[1],
            ""
        );
        for (v, said, text) in [
            ("answer", "They ask.", " "),
            ("change", "", "Oil it."),
            ("accept", "They ask.", "x"),
        ] {
            assert!(read(v, said, text).is_err(), "{v}");
        }
        let more = json!({"verdict": "nothing", "said": "Thanks.", "text": "", "reasons": ["x"]});
        assert!(super::read(&more, Owed::Answer).is_err());
        assert_eq!(definition(Owed::Answer)["input_schema"], answer_schema());
    }

    /// A form with a field left out, or one its asker never offered, is no form: `pass` alone is no yes.
    #[test]
    fn a_form_that_is_not_whole_is_not_taken() {
        for o in [Owed::Review, Owed::Approval, Owed::Fix, Owed::PanelCheck] {
            assert!(
                read(&json!({"verdict": o.verdicts()[0]}), o).is_err(),
                "{o:?}"
            );
        }
        let more = |k: &str, v: Value| {
            let mut f = json!({"verdict": "pass", "reasons": ["the figures hold"]});
            f[k] = v;
            read(&f, Owed::PanelCheck)
        };
        assert!(
            more("checked", json!("reading")).is_err() && more("checked", Value::Null).is_err()
        );
        assert!(more("tests", json!([])).is_err());
        let answer = json!([{"finding": "T1", "right": true, "why": "held"}]);
        assert!(more("tests", answer).is_err());
        assert!(more("other", json!(1)).is_err());
        for odd in [
            json!({"verdict": "accept", "reasons": ["checked"], "checked": null}),
            json!({"verdict": "accept", "reasons": ["checked"], "tests": [["T1", true, "still covered"]]}),
            json!(["accept", ["checked"], null, []]),
        ] {
            assert!(read(&odd, Owed::Review).is_err(), "{odd}");
        }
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
            let f = read(newest(bodies.iter())?.0, Owed::Review).unwrap();
            Some((f.verdict, f.reasons))
        };
        let why = |v: &str| vec![format!("so I say {v}"), "and the tide is out".to_string()];
        let took = |v: &str| Some((v.to_string(), why(v)));
        let yes_no = [
            call("a", "accept"),
            result("a", TOOL, "ok"),
            call("b", "reject"),
            result("b", TOOL, "ok"),
        ];
        assert_eq!(says(&yes_no), took("reject"));
        // The same id again, as a provider may give it.
        let same = [
            call("a", "accept"),
            result("a", TOOL, "ok"),
            call("a", "fix"),
            result("a", TOOL, "ok"),
        ];
        assert_eq!(says(&same), took("fix"));
        let refused = [
            call("a", "reject"),
            result("a", TOOL, "ok"),
            call("a", "accept"),
            result("a", TOOL, "error"),
        ];
        assert_eq!(says(&refused), took("reject"));
        let anothers = [
            result("a", "fs.read", "ok"),
            call("a", "accept"),
            result("a", "fs.read", "ok"),
        ];
        assert_eq!(says(&anothers), None);
    }

    #[test]
    fn each_test_asked_about_wants_one_answer_with_its_reason_and_nothing_else_is_one() {
        let owed = ["T1".to_string(), "T2".to_string()];
        let say = |said: &[(&str, &str)]| {
            let of = |(f, why): &(&str, &str)| TestAnswer {
                finding: (*f).into(),
                right: true,
                why: (*why).into(),
            };
            unanswered(&owed, &said.iter().map(of).collect::<Vec<_>>())
        };
        assert_eq!(say(&[("T1", "a"), ("T2", "b")]), None);
        assert!(say(&[("T1", "a")]).unwrap().contains("T2"));
        assert!(say(&[("T1", " "), ("T2", "b")]).unwrap().contains("T1"));
        assert!(say(&[("T1", "a"), ("T1", "no"), ("T2", "b")])
            .unwrap()
            .contains("T1"));
        assert!(say(&[("T1", "a"), ("T2", "b"), ("T9", "c")])
            .unwrap()
            .contains("T9"));
    }

    #[test]
    fn a_line_that_is_not_true_says_what_is_wrong_with_it() {
        let form = |lines: Value| {
            read(
                &json!({"verdict": "accept", "reasons": [], "lines": lines}),
                Owed::Review,
            )
        };
        let ok = form(json!({"what": true, "why": true, "note": ""})).unwrap();
        assert_eq!(ok.lines.map(|l| (l.what, l.why)), Some((true, true)));
        assert!(form(json!({"what": false, "why": true, "note": ""})).is_err());
        assert!(
            form(json!({"what": false, "why": true, "note": "It trims the jib alone."})).is_ok()
        );
        for bad in [json!(null), json!([true, true, ""]), json!({"what": true})] {
            assert!(form(bad).is_err());
        }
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

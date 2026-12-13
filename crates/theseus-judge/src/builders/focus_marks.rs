//! The focus marks (issue 115; the owner, 2026-12-12: the route judgment knows what is in focus given the last thing
//! said, and judges the difficulty of that work). The focus judgment (`focus.v1`) says where a person's new message
//! puts the conversation's focus; this turns its answer, and the topics the view files each exchange under, into one
//! mark per earlier exchange the route state shows: `in focus` or `background`.
//!
//! - **`new`**: none is in focus. A light new message never inherits a hard subject left behind.
//! - **`maintain`**: the current subject's exchanges are in focus. The current subject is the topics HERE's newest
//!   exchange was filed under. A HERE exchange is in focus when it shares one of them, or when either side has no
//!   topic (an unfiled exchange of this conversation stays its work, as today); another place's line only when it
//!   plainly shares one.
//! - **`resume`** of a listed topic: that topic's exchanges are in focus, wherever they were said, `everywhere`
//!   included, and nothing else is.
//! - **Anything else is today's behaviour, with no marks**: no earlier exchange at all to mark, an answer under its
//!   question's confirm bar, `unclear`, a
//!   `resume` that names no listed topic (or one no shown exchange holds), a `maintain` with no HERE exchange, a late
//!   or missing answer. The route state is then exactly what it was without this.
//!
//! The function is pure, so the daemon and the replay that measured it run the same rule.

use serde::{Deserialize, Serialize};

/// An exchange's mark when it belongs to what the message is about now.
pub const IN_FOCUS: &str = "in focus";
/// An exchange's mark when it is not this message's work.
pub const BACKGROUND: &str = "background";

/// One mark per earlier exchange the route state may show, in the order of `here`'s and `everywhere`'s lines, and
/// what the focus judgment found, in words for the route state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusMarks {
    /// What the focus judgment found, said in the route state as `focus`.
    pub said: String,
    /// One per `here` line, oldest first: true is in focus.
    #[serde(default)]
    pub here: Vec<bool>,
    /// One per `everywhere` line, oldest first: true is in focus.
    #[serde(default)]
    pub everywhere: Vec<bool>,
}

/// The focus judgment's answer, as the marks read it: its `focus` choice, whether that answer reached the
/// question's confirm bar, and the topic id `resumed` named at its own bar (none for `none_listed`, an answer under
/// the bar, or a question not asked).
#[derive(Debug, Clone, Copy)]
pub struct FocusAnswer<'a> {
    pub focus: &'a str,
    pub sure: bool,
    pub resumed: Option<&'a str>,
}

/// What `focus` says for a new subject.
pub const SAID_NEW: &str =
    "new: the message starts a subject none of the earlier exchanges holds, so none of them is its work";
/// What `focus` says for a continuation.
pub const SAID_MAINTAIN: &str =
    "maintain: the message continues this conversation's current subject; its exchanges are marked in focus";
/// What `focus` says for a return to an earlier subject.
pub const SAID_RESUME: &str =
    "resume: the message returns to an earlier subject; that subject's exchanges are marked in focus, wherever they were";

/// The marks for `a`, given the topics of each `here` line and each `everywhere` line (oldest first, as the state
/// shows them). `None` means today's behaviour: no marks at all.
pub fn focus_marks(
    a: &FocusAnswer<'_>,
    here: &[Vec<String>],
    everywhere: &[Vec<String>],
) -> Option<FocusMarks> {
    // Unsure, or nothing earlier to mark (a place's first message with no other place's line): today's state.
    if !a.sure || (here.is_empty() && everywhere.is_empty()) {
        return None;
    }
    let shares = |t: &[String], s: &[String]| t.iter().any(|x| s.contains(x));
    match a.focus {
        "new" => Some(FocusMarks {
            said: SAID_NEW.into(),
            here: vec![false; here.len()],
            everywhere: vec![false; everywhere.len()],
        }),
        "maintain" => {
            let current = here.last()?;
            Some(FocusMarks {
                said: SAID_MAINTAIN.into(),
                here: here
                    .iter()
                    .map(|t| t.is_empty() || current.is_empty() || shares(t, current))
                    .collect(),
                everywhere: everywhere
                    .iter()
                    .map(|t| !current.is_empty() && shares(t, current))
                    .collect(),
            })
        }
        "resume" => {
            let topic = a.resumed?.to_string();
            let held = |t: &Vec<String>| t.contains(&topic);
            let marks = FocusMarks {
                said: SAID_RESUME.into(),
                here: here.iter().map(held).collect(),
                everywhere: everywhere.iter().map(held).collect(),
            };
            (marks.here.iter().chain(&marks.everywhere).any(|m| *m)).then_some(marks)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| (*s).to_string()).collect()
    }

    fn sure<'a>(focus: &'a str, resumed: Option<&'a str>) -> FocusAnswer<'a> {
        FocusAnswer {
            focus,
            sure: true,
            resumed,
        }
    }

    #[test]
    fn a_new_subject_marks_none_in_focus() {
        let m = focus_marks(&sure("new", None), &[t(&["a"]), t(&[])], &[t(&["b"])]).unwrap();
        assert_eq!((m.here, m.everywhere), (vec![false, false], vec![false]));
        assert_eq!(m.said, SAID_NEW);
    }

    #[test]
    fn a_continuation_marks_the_current_subjects_exchanges() {
        // The newest HERE exchange is on topic a: an older one on b is background, an unfiled one stays in focus,
        // and another place's line is in focus only when it plainly shares a.
        let here = [t(&["b"]), t(&[]), t(&["a", "c"]), t(&["a"])];
        let m = focus_marks(
            &sure("maintain", None),
            &here,
            &[t(&["a"]), t(&["b"]), t(&[])],
        )
        .unwrap();
        assert_eq!(m.here, vec![false, true, true, true]);
        assert_eq!(m.everywhere, vec![true, false, false]);
    }

    #[test]
    fn a_continuation_with_no_filed_subject_keeps_all_of_here_and_none_of_everywhere() {
        let m = focus_marks(&sure("maintain", None), &[t(&["b"]), t(&[])], &[t(&["b"])]).unwrap();
        assert_eq!((m.here, m.everywhere), (vec![true, true], vec![false]));
    }

    #[test]
    fn a_return_marks_that_subjects_exchanges_wherever_they_were() {
        let m = focus_marks(
            &sure("resume", Some("topic:x")),
            &[t(&["topic:x"]), t(&["topic:y"])],
            &[t(&["topic:y"]), t(&["topic:x", "topic:z"])],
        )
        .unwrap();
        assert_eq!(
            (m.here, m.everywhere),
            (vec![true, false], vec![false, true])
        );
        assert_eq!(m.said, SAID_RESUME);
    }

    #[test]
    fn an_unclear_unsure_or_unplaceable_answer_is_todays_behaviour() {
        let here = [t(&["a"])];
        assert_eq!(focus_marks(&sure("unclear", None), &here, &[]), None);
        let unsure = FocusAnswer {
            focus: "new",
            sure: false,
            resumed: None,
        };
        assert_eq!(focus_marks(&unsure, &here, &[]), None);
        // A return that names no listed topic, or one no shown exchange holds.
        assert_eq!(focus_marks(&sure("resume", None), &here, &[]), None);
        assert_eq!(
            focus_marks(&sure("resume", Some("topic:q")), &here, &[]),
            None
        );
        // A continuation of nothing: no HERE exchange.
        assert_eq!(
            focus_marks(&sure("maintain", None), &[], &[t(&["a"])]),
            None
        );
        // Nothing earlier at all to mark: a new subject leaves the state as it was.
        assert_eq!(focus_marks(&sure("new", None), &[], &[]), None);
    }
}

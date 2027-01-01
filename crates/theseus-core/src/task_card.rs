//! A finished task's card (issue 156, `theseus_protocol::work::card`): made once from what the store holds of the task
//! (its record's objective, its report, its calls, the files its own edits left changed) and kept in memory. No model is
//! called, and nothing is written.

use crate::verdict_form::given;
use std::collections::{BTreeMap, HashMap};

use serde_json::Value;
use theseus_kernel::{ExecState, Execution};
use theseus_protocol::work::card::{asked_of, changed_of, left_of, outcome_of, Changed, TaskCard};
use theseus_tools::ToolClass;

use crate::node::{Body, Node, ResultStatus};
use crate::rewind::Before;
use crate::session::SessionRecord;
use crate::Core;

/// The cards kept in memory; past it they are made again as they are asked for.
const KEPT: usize = 4_096;

/// The tools that keep the harness's own books: what they write is no change of the owner's things.
const BOOKS: [&str; 6] = ["task.", "plan", "wake.", "tools.", "owner", "time."];

impl Core {
    /// The card of the task `e`, once it has ended. Blocking: its session is read the first time.
    pub(crate) fn task_card(&self, e: &Execution) -> Option<TaskCard> {
        if e.parent.is_none() || !e.state.is_terminal() {
            return None;
        }
        if let Some(c) = self.push.cards.lock().unwrap().get(&e.id) {
            return Some(c.clone());
        }
        let card = self.make_card(e);
        let mut kept = self.push.cards.lock().unwrap();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(e.id.clone(), card.clone());
        Some(card)
    }

    /// The card's outcome for a page of many tasks: the kept card's, else from the task's last reply alone, its talk unread.
    pub(crate) fn outcome_line(&self, e: &Execution) -> String {
        if let Some(c) = self.push.cards.lock().unwrap().get(&e.id) {
            return c.outcome.clone();
        }
        let report = || {
            let rec = self.store.get_session::<SessionRecord>(&e.session_id);
            let rec = rec.ok().flatten()?;
            let x = crate::exchange::exchange(&self.store, rec.last_turn_id.as_deref()?);
            let (_, n) = self
                .store
                .get_node(&x.ok().flatten()?.reply?)
                .ok()
                .flatten()?;
            let said = crate::ladder::did::words(&n).filter(|t| !t.is_empty())?;
            let title = rec.title.unwrap_or_default();
            let said = crate::improve::in_words(&title, said);
            Some(self.tools.scrubber.scrub(&said).0)
        };
        let report = (e.state == ExecState::Complete).then(report).flatten();
        self.outcome(e, report.as_deref())
    }

    fn make_card(&self, e: &Execution) -> TaskCard {
        let nodes: Vec<Node> = (self.store.session_nodes_once(&e.session_id))
            .map(|all| all.into_iter().map(|(_, n)| n).collect())
            .unwrap_or_default();
        // A known value goes before anything is cut, so no line ends inside one.
        let clean = |s: &str| self.tools.scrubber.scrub(s).0;
        let graph =
            crate::task_graph::get(&self.store, &crate::task_graph::of_session(&e.session_id));
        let graph = graph.ok().flatten();
        let title = graph.as_ref().map_or("", |t| &t.title);
        let report = (e.state == ExecState::Complete)
            .then(|| crate::task::last_message(nodes.iter()))
            .flatten()
            .map(|(_, text)| clean(&crate::improve::in_words(title, text)));
        TaskCard {
            asked: graph.as_ref().and_then(|t| asked_of(&clean(&t.objective))),
            outcome: self.outcome(e, report.as_deref()),
            left: (report.as_deref().and_then(left_of))
                .or_else(|| self.steps_left(e).map(|l| clean(&l))),
            changed: self.changed(e, &nodes).words(),
            after_review: report.as_deref().and_then(changed_of).filter(|_| {
                let part = crate::task_panel::part_of(&self.store, &e.session_id);
                part.is_some_and(|p| p.round > 1 && p.check_of.is_none())
            }),
        }
    }

    /// The steps the run listed for itself and left open (issue 164), when its report says nothing of what is left.
    fn steps_left(&self, e: &Execution) -> Option<String> {
        use crate::task_graph::steps::{left_of, LEFT_OPEN};
        let named = left_of(&self.store, &e.session_id);
        (!named.is_empty()).then(|| format!("{LEFT_OPEN}: {}", named.join("; ")))
    }

    fn outcome(&self, e: &Execution, report: Option<&str>) -> String {
        let why = (e.ended_reason.as_deref()).map(|r| self.tools.scrubber.scrub(r).0);
        let with = |word: &str| match why.as_deref().and_then(asked_of) {
            Some(w) => format!("{word}: {w}"),
            None => word.to_string(),
        };
        match e.state {
            ExecState::Complete => {}
            ExecState::Cancelled => return with("Stopped before it reported"),
            ExecState::BudgetExhausted => return "Ran out of its budget before it reported".into(),
            _ => return with("Failed"),
        }
        let rec: Option<SessionRecord> = self.store.get_session(&e.session_id).ok().flatten();
        let check = rec.is_some_and(|r| r.task.is_some_and(|t| t.check.is_some()));
        let part = crate::task_panel::part_of(&self.store, &e.session_id).filter(|_| check);
        if let Some(part) = part {
            let form = given(&self.store, &e.session_id);
            // One from before the form is told as its panel kept it.
            let (pass, line) = match (form, part.passed, part.verdict) {
                (None, Some(pass), Some(line)) => (pass, line),
                (form, ..) => crate::task_panel::verdict_of(form.as_ref()),
            };
            return verdict_words(pass, &self.tools.scrubber.scrub(&line).0);
        }
        if let Some(back) = why.filter(|w| theseus_protocol::sent_back(Some(w))) {
            return back;
        }
        let Some(report) = report else {
            return "Ended without a report".into();
        };
        outcome_of(report)
            .unwrap_or_else(|| "Its report has no line that says what came of it".into())
    }

    /// What the task's own calls changed. A call whose tool this build does not know is named, never passed over.
    fn changed(&self, e: &Execution, nodes: &[Node]) -> Changed {
        let mut out = Changed {
            files: self.files_changed(&e.session_id),
            ..Default::default()
        };
        let calls: HashMap<&str, &Value> = (nodes.iter())
            .filter_map(|n| match &n.body {
                Body::ToolCall {
                    tool_use_id, input, ..
                } => Some((tool_use_id.as_str(), input)),
                _ => None,
            })
            .collect();
        for n in nodes {
            let Body::ToolResult {
                tool_use_id,
                tool,
                status,
                content,
                ..
            } = &n.body
            else {
                continue;
            };
            // A call that failed or never answered may have acted all the same: only a refused one surely did not.
            if matches!(status, ResultStatus::Declined) {
                continue;
            }
            let ok = matches!(status, ResultStatus::Ok);
            let input = calls.get(tool_use_id.as_str()).copied();
            match tool.as_str() {
                t if crate::rewind::keeps(t) => {}
                "proc.run" => match ok && commits(input, content) {
                    true => out.commits += 1,
                    false => out.commands += 1,
                },
                "term.open" | "term.write" => out.commands += 1,
                t if t == crate::github_acts::COMMENT || t == crate::github_acts::REPLY => {
                    out.posts += u32::from(ok);
                }
                t if BOOKS.iter().any(|b| t.starts_with(b)) => {}
                t => {
                    let reads = self
                        .tools
                        .tool(t)
                        .is_some_and(|x| x.class() == ToolClass::Read);
                    if !reads && !out.acts.iter().any(|a| a == t) {
                        out.acts.push(t.to_string());
                    }
                }
            }
        }
        out
    }

    /// The files the session's edits left other than they were, by path: one put back as it was is not among them.
    fn files_changed(&self, session: &str) -> Vec<String> {
        let mut by: BTreeMap<String, (Option<Before>, Option<String>)> = BTreeMap::new();
        for (_, p) in crate::rewind::rows(&self.store, session).unwrap_or_default() {
            let at = by.entry(p.path).or_default();
            at.0.get_or_insert(p.before);
            at.1 = p.after;
        }
        (by.into_iter())
            .filter(|(_, (before, after))| match (before, after) {
                (Some(Before::Kept { digest, .. }), Some(a)) => digest != a,
                (Some(Before::Absent), None) => false,
                _ => true,
            })
            .map(|(path, _)| path)
            .collect()
    }
}

/// `Passed the review`, or `Did not pass: a crash loses the set`.
fn verdict_words(pass: bool, line: &str) -> String {
    let said = crate::task_panel::finding_of(line);
    match (
        pass,
        line.to_ascii_uppercase()
            .starts_with(crate::task_panel::VERDICT),
        said,
    ) {
        (true, _, Some(s)) => format!("Passed the review: {s}"),
        (true, _, None) => "Passed the review".into(),
        (false, true, Some(s)) => format!("Did not pass: {s}"),
        (false, true, None) => "Did not pass the review".into(),
        (false, false, _) => "Reviewed, and gave no verdict: counted as not passed".into(),
    }
}

/// Whether a command made a commit, by git's own word: the command names `git` and `commit`, and its output has the two
/// lines git prints for one (`[main 1a2b3c4] the subject`, then ` 2 files changed, ...`). A command that prints neither
/// (`-q`, a dry run, `git --version commit`) is counted as a command: what it did is not known.
fn commits(input: Option<&Value>, output: &str) -> bool {
    let argv = input.and_then(|i| i["argv"].as_array());
    let words: Vec<&str> = (argv.into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    let program = words
        .first()
        .and_then(|p| p.rsplit('/').next())
        .unwrap_or_default();
    let line = words.get(1..).unwrap_or_default().join(" ");
    let asked = match program {
        "git" => line.contains("commit"),
        "sh" | "bash" | "zsh" => line.contains("git") && line.contains("commit"),
        _ => false,
    };
    let lines: Vec<&str> = output.lines().collect();
    asked
        && lines.windows(2).any(|w| {
            let head = (w[0].strip_prefix('[')).and_then(|l| l.split_once("] "));
            let hash = head
                .and_then(|(h, _)| h.rsplit(' ').next())
                .unwrap_or_default();
            let hex = hash.len() >= 7 && hash.chars().all(|c| c.is_ascii_hexdigit());
            let stat = w[1].trim_start();
            hex && stat.starts_with(|c: char| c.is_ascii_digit()) && stat.contains(" changed")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_commit_is_counted_only_on_gits_own_word() {
        const MADE: &str = "[main 1a2b3c4] tides: December\n 2 files changed, 9 insertions(+)";
        let is = |argv: &[&str], out: &str| commits(Some(&json!({ "argv": argv })), out);
        assert!(is(&["git", "-C", "/x", "commit", "-m", "a"], MADE));
        assert!(is(&["bash", "-lc", "git add . && git commit -m a"], MADE));
        for (argv, out) in [
            (&["git", "--version", "commit"][..], "git version 2.34.1"),
            (&["git", "commit", "--short"], "A  tides.md"),
            (&["git", "commit", "-qm", "a"], ""),
            (
                &["bash", "-c", "git commit -m a || true"],
                "nothing to commit, working tree clean",
            ),
            (&["printf", "%s\n", "git commit"], MADE),
            (
                &["git", "commit", "-m", "a"],
                "[main 1a2b3c4] a subject alone",
            ),
        ] {
            assert!(!is(argv, out), "{argv:?}");
        }
        assert!(!commits(None, MADE));
    }

    #[test]
    fn a_verdict_reads_as_an_outcome() {
        assert_eq!(verdict_words(true, "VERDICT: pass"), "Passed the review");
        assert_eq!(
            verdict_words(false, "VERDICT: fail, a crash loses the set"),
            "Did not pass: a crash loses the set"
        );
        assert_eq!(
            verdict_words(false, "VERDICT: fail"),
            "Did not pass the review"
        );
        assert!(
            verdict_words(false, "no verdict given: counted as not passed")
                .contains("gave no verdict")
        );
    }
}

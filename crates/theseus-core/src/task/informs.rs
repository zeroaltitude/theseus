//! Whether a finished task's report only informs the owner, so that it may stand beside his conversation and not in it
//! (`docs/design/notify-channel.md`). A run that ended well may still have left him something: the task it worked on can
//! name what only he can give, and its report says `complete` all the same. So the records are asked, in the frame that
//! ends the run, and **what cannot be told is a no**: a record that is missing, or a read that failed.

use anyhow::Result;
use theseus_kernel::{ExecState, Execution, Kernel};
use theseus_protocol::plan::INBOX;
use theseus_protocol::stage::ToDo;
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};

use crate::project::doing::{self, Verdict};
use crate::store::Store;
use crate::task_graph as graph;

/// Whether `e`, a task that has just ended with `said` as its last words, succeeded and leaves the owner nothing to do.
pub fn only(store: &Store, kernel: &Kernel, e: &Execution, said: Option<&str>) -> bool {
    e.state == ExecState::Complete
        && !theseus_protocol::sent_back(e.ended_reason.as_deref())
        && !said.is_some_and(asks)
        && leaves_nothing(store, kernel, &e.session_id).unwrap_or_else(|err| {
            tracing::warn!(error = %format!("{err:#}"), task = %e.session_id, "what a task leaves was not read: its report stays in its place");
            false
        })
}

/// The words that speak to him, or of what is still to be done or decided. No list of them is whole: this one is wide,
/// since a report that stays for a word of it is only where every report was.
const ASKING: &[&str] = &[
    "you",
    "your",
    "yours",
    "please",
    "approve",
    "approval",
    "permission",
    "decide",
    "decision",
    "recommend",
    "owner",
    "awaiting",
    "waiting",
    "blocked",
    "needs",
    "sign-off",
    "must",
    "manually",
    "pending",
    "todo",
    "unresolved",
];

/// The same, of two words.
const ASKING_PAIRS: &[(&str, &str)] = &[
    ("need", "to"),
    ("has", "to"),
    ("have", "to"),
    ("should", "i"),
    ("should", "we"),
    ("shall", "i"),
    ("sign", "off"),
    ("action", "needed"),
    ("action", "required"),
    ("next", "step"),
    ("next", "steps"),
    ("let", "me"),
    ("before", "merging"),
    ("ready", "to"),
    ("ready", "for"),
    ("should", "be"),
    ("could", "not"),
    ("can", "not"),
    ("not", "yet"),
];

/// Work that did not succeed, though the run that says so ended well. After a word of [`NONE`] it is no failure.
const FAILED: &[&str] = &[
    "fail",
    "fails",
    "failed",
    "failing",
    "failure",
    "failures",
    "error",
    "errors",
    "errored",
    "crashed",
    "aborted",
    "broken",
    "stuck",
    "denied",
    "refused",
    "rejected",
    "incomplete",
    "unfinished",
];

/// The same, of a word that nothing before it makes good.
const UNABLE: &[&str] = &[
    "unable",
    "unsuccessful",
    "unsuccessfully",
    "cannot",
    "can't",
    "couldn't",
];

const NONE: &[&str] = &["0", "no", "zero", "none", "nothing", "without", "never"];

/// What did not happen, after "not" or a word that ends in "n't".
const NOT_DONE: &[&str] = &[
    "able",
    "answer",
    "be",
    "been",
    "build",
    "compile",
    "complete",
    "completed",
    "done",
    "finish",
    "finished",
    "fixed",
    "found",
    "land",
    "pass",
    "possible",
    "run",
    "start",
    "succeed",
    "successful",
    "work",
    "working",
];

/// A request, where a sentence or a part of one begins with it: "Sign in again and retry."
const DO_THIS: &[&str] = &[
    "accept", "add", "answer", "ask", "change", "check", "choose", "click", "confirm", "delete",
    "enable", "fix", "give", "grant", "install", "log", "make", "merge", "open", "pick", "press",
    "remove", "reply", "rerun", "restart", "retry", "review", "run", "send", "set", "sign", "tell",
    "try", "update", "use", "verify",
];

/// `line` with each address in it taken out, and what stands round it left: `[this](https://reef.example/?q=1)?` is
/// `[this]( )?`. An address ends at a space, a quote, a bracket it did not open, and before the points that end a sentence.
fn no_addresses(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let scheme = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
        out.push_str(rest[..at].trim_end_matches(scheme));
        out.push(' ');
        let after = &rest[at + 3..];
        let mut open = 0;
        let end = after.find(|c: char| match c {
            '(' => {
                open += 1;
                false
            }
            ')' => {
                open -= 1;
                open < 0
            }
            _ => c.is_whitespace() || "<>[]\"`|".contains(c),
        });
        let address = &after[..end.unwrap_or(after.len())];
        let ends = |c: char| ".,;:!?*_'\u{ff1f}\u{2019}\u{201d}".contains(c);
        rest = &after[address.trim_end_matches(ends).len()..];
    }
    out + rest
}

/// Whether `text` may ask him something, or tells of work that did not succeed: a question anywhere in it, a word that speaks
/// to him or of what is left, a failure, or a sentence that begins as a request does.
fn asks(text: &str) -> bool {
    let text = text.to_lowercase().replace('\u{2019}', "'");
    text.lines().any(|line| {
        let line = no_addresses(line);
        // Whether a part of a sentence begins, the word before in it, and whether that said that something is not so.
        let (mut begins, mut before, mut not) = (true, String::new(), false);
        line.contains(['?', '\u{ff1f}'])
            || line.split_whitespace().any(|word| {
                let whole = word.trim_matches(|c: char| !c.is_alphanumeric());
                let w = whole.split('\'').next().unwrap_or(whole);
                let is = |list: &[&str]| list.contains(&w);
                let found = is(ASKING)
                    || ASKING_PAIRS.contains(&(before.as_str(), w))
                    || UNABLE.contains(&whole)
                    || (is(FAILED) && !NONE.contains(&before.as_str()))
                    || (not && is(NOT_DONE))
                    || (begins && is(DO_THIS));
                // A mark alone (a bullet, a dash) and one after a word begin a part; "no: failed" says no "no failed".
                begins = whole.is_empty() || word.ends_with(['.', ',', ';', ':', '!', ')', '*']);
                not = !begins && (whole == "not" || whole.ends_with("n't"));
                before = if begins { String::new() } else { w.to_string() };
                found
            })
    })
}

fn leaves_nothing(store: &Store, kernel: &Kernel, session: &str) -> Result<bool> {
    // A routine speaks where he asked it to.
    if crate::routine::watch::read_run(store, session)? {
        return Ok(false);
    }
    let all = graph::all(store)?;
    let by_id = |id: &str| all.iter().find(|t| t.id == id);
    let Some(run) = by_id(&graph::of_session(session)) else {
        return Ok(false);
    };
    // Its own close may say that it failed, though its last turn ended well.
    let failed = run.state.is_closed() && run.state != TaskState::Done;
    if failed || waits(store, run)? {
        return Ok(false);
    }
    // What it worked on: the task it was opened for is done by its own word, and nothing above that waits for him.
    let mut up = run.parent.as_deref();
    let mut seen = 0;
    while let Some(id) = up.filter(|id| *id != INBOX) {
        let Some(t) = by_id(id).filter(|_| seen < all.len()) else {
            return Ok(false);
        };
        let opened_for = seen == 0 && t.kind == TaskKind::Item && t.session.is_none();
        let settled = !opened_for || t.state == TaskState::Done || says_done(store, t, session)?;
        if !settled || waits(store, t)? {
            return Ok(false);
        }
        (up, seen) = (t.parent.as_deref(), seen + 1);
    }
    // What it wrote down or started: a task that is his to do, or one that asks him something.
    let under = graph::subtree(&all, &run.id);
    let mut asking = vec![session];
    for t in &all {
        let its = t.origin.session == session || under.iter().any(|u| u.id == t.id);
        if !its || t.id == run.id {
            continue;
        }
        asking.extend(t.session.as_deref());
        let his = t.session.is_none() && ToDo::of(&t.owner) == ToDo::His;
        if (his && !t.state.is_closed()) || waits(store, t)? {
            return Ok(false);
        }
    }
    let open = kernel.pending_confirms()?;
    Ok(!open.iter().any(|q| asking.contains(&q.session_id.as_str())))
}

/// Whether the run in `session` said that `t` is done, which the engine works in once the run has ended (`project/drive.rs`).
fn says_done(store: &Store, t: &TaskRecord, session: &str) -> Result<bool> {
    let kept = doing::get(store, &t.id)?;
    Ok(kept.is_some_and(|d| {
        d.run.as_deref() == Some(session) && matches!(d.said, Some(Verdict::Done(_)))
    }))
}

/// Whether the record of `t` says that it waits for the owner.
fn waits(store: &Store, t: &TaskRecord) -> Result<bool> {
    if t.state.is_closed() {
        return Ok(false);
    }
    let stands = matches!(
        t.state,
        TaskState::Proposed | TaskState::WaitingHuman | TaskState::Blocked | TaskState::Suspended
    );
    let kept = doing::get(store, &t.id)?;
    let asked = kept.is_some_and(|d| {
        d.left.is_some() || d.first.is_some() || matches!(d.said, Some(Verdict::Needs(_)))
    });
    Ok(stands || t.proposal.is_some() || asked)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_question_is_found_on_any_line_and_an_address_is_none() {
        for t in [
            "Done.\n\nShall I push it?",
            "**Which buoy?**\nThe rest is done.",
            "Ready (push?).",
            "Can you approve the release? Everything else is ready.",
            "Everything else is ready. Please sign the commit.",
            "The gate is green. It needs to be merged by hand.",
            "Your call: merge it, or leave it for the train.",
            "The owner has to press Approve first.",
            "I am waiting for the key.",
            "I recommend the second plan.",
            "Merge [this](https://example.org/pull/17)?",
            "Merge https://example.org/pull/17?",
            "Merge <https://example.org/pull/17>?",
            "[Is it this](https://example.org/a_(b)?q=1)? Or the other",
            "Deployment failed. Sign in again and retry.",
            "The deploy did not finish.",
            "The tests don\u{2019}t pass on the new branch.",
            "I could not reach the harbour.",
            "Unable to open the lock.",
            "2 of 14 failed.",
            "Did it land: no, failed.",
            "The chart is drawn.\n- **Restart** the lamp to see it.",
            "To see it, restart the lamp.",
            "The key should be rotated.",
        ] {
            assert!(super::asks(t), "{t}");
        }
        for t in [
            "Done.",
            "See https://reef.example/?q=1 for it.",
            "See [the chart](https://reef.example/?q=1).",
            "It is at <https://reef.example/a_(b)?q=1&r=2>.",
            "Merged as https://reef.example/pull/17. 1,585 passed, 0 failed.",
            "The gate ran without errors, and nothing failed.",
            "It was not a leak: the pump runs, and the lamp was retried and is lit.",
            "",
        ] {
            assert!(!super::asks(t), "{t}");
        }
    }
}

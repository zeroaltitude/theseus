//! Whether a change of Theseus's own is read by a second model before the owner's card: the choice of the model that hands
//! it in, made with the call that hands it in (`self.propose_change`, the field [`Given`]).
//!
//! - **A review is a decision, not a step.** What to weigh is told to the model in words ([`WEIGH`]); no size, path or model
//!   decides it here.
//! - **Silence is a review.** With nothing said, the change is reviewed. A choice counts only for the commit it was made of,
//!   and only while it answers for every test the change removes or changes ([`Choice::skips`]).
//! - **No review skips the reviewer's turn and nothing else** (`join::unreviewed`), and no yes that stands without a card
//!   takes such a change (`join::contribute`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::join::git;
use super::tree::Place;
use crate::fact::rsi_join::TestSaid;
use crate::rpc::Core;

/// The most characters of the reason and of an answer for a test.
const MOST: usize = 300;

/// What a model is told to weigh, in the tool's own words and in a builder's.
pub const WEIGH: &str =
    "Weigh it each time: skip a review for a trivial, easily undone, low-risk change that a strong model made and is \
     happy with; have one for a large volume of code from a cheap, fast model, and for work that is truly novel or risky.";

/// The two answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    #[serde(rename = "review")]
    Review,
    #[serde(rename = "no review")]
    NoReview,
}

/// The field `review` of `self.propose_change`, as the model gives it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Given {
    pub decision: Decision,
    pub why: String,
    #[serde(default)]
    pub tests: Vec<Answer>,
    #[serde(default)]
    pub earlier: Option<Named>,
}

/// Its own answer for one test the change removes or changes.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub test: String,
    pub why: String,
}

/// A review done elsewhere, as it names it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    pub task: String,
    pub commit: String,
}

/// A review done elsewhere, looked up: the task is one, and the commit is one of the repository's. What it said is not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Earlier {
    pub task: String,
    pub title: String,
    /// The model that task last ran on, where its session says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The commit it read.
    pub commit: String,
    /// The commit that was handed in, before Theseus put it on main.
    pub handed: String,
}

/// The choice, as the ledger keeps it with the branch it was made of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub decision: Decision,
    pub why: String,
    /// The model that made it: the one that handed the change in.
    pub by: String,
    /// The commit it was made of. One that a fixer added to since is another.
    pub of: String,
    /// With no review, its own answer for each test the change removes or changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<TestSaid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier: Option<Earlier>,
}

/// The schema of the field.
pub fn schema() -> Value {
    json!({
        "type": "object",
        "description": format!(
            "With the call that builds: whether a second model reads the change before the owner's card. Left out, one does. {WEIGH} \
             His card says which, and why; every other check runs either way."
        ),
        "properties": {
            "decision": {"type": "string", "enum": ["review", "no review"]},
            "why": {"type": "string", "description": "Why, in one plain line for his card."},
            "tests": {
                "type": "array",
                "description": "With no review: your own answer for each test the change removes or changes. Left out, the call names them.",
                "items": {
                    "type": "object",
                    "properties": {
                        "test": {"type": "string", "description": "The test, as the call named it."},
                        "why": {"type": "string", "description": "Why what it held is still held, or need not be."}
                    },
                    "required": ["test", "why"],
                    "additionalProperties": false
                }
            },
            "earlier": {
                "type": "object",
                "description": "With no review: a review done already, if that is why.",
                "properties": {
                    "task": {"type": "string", "description": "The id of the task that made it."},
                    "commit": {"type": "string", "description": "The commit it read."}
                },
                "required": ["task", "commit"],
                "additionalProperties": false
            }
        },
        "required": ["decision", "why"],
        "additionalProperties": false
    })
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` in one line, no longer than it may be.
fn said(name: &str, text: &str) -> Result<String, String> {
    let s = one_line(text);
    match s.chars().count() {
        0 => Err(format!("`{name}` is empty")),
        n if n > MOST => Err(format!(
            "`{name}` is {n} characters; it is one line, {MOST} at most"
        )),
        _ => Ok(s),
    }
}

impl Given {
    /// Whether it can be taken at all, before anything is built of it.
    pub fn check(&self) -> Result<(), String> {
        said("review.why", &self.why)?;
        for a in &self.tests {
            said("review.tests", &a.why)?;
        }
        if self.decision == Decision::Review && (self.earlier.is_some() || !self.tests.is_empty()) {
            return Err("`review.tests` and `review.earlier` go with \"no review\"".into());
        }
        Ok(())
    }

    /// Its answer for each of the tests `named`, or what is still owed, in words for the model.
    fn answers(&self, named: &[String]) -> Result<Vec<TestSaid>, String> {
        let of = |test: &String| {
            let one = |a: &&Answer| {
                let t = a.test.trim();
                // By its bare name too, where that names one alone.
                t == test
                    || is_named(test, t) && named.iter().filter(|n| is_named(n, t)).count() == 1
            };
            self.tests.iter().find(one).and_then(|a| {
                let why = said("review.tests", &a.why).ok()?;
                Some(TestSaid {
                    test: test.clone(),
                    right: true,
                    why,
                })
            })
        };
        let owed: Vec<&str> = (named.iter().filter(|t| of(t).is_none()))
            .map(String::as_str)
            .collect();
        if owed.is_empty() {
            return Ok(named.iter().filter_map(of).collect());
        }
        Err(format!(
            "With no review nobody else answers for the tests this change removes or changes. Read what each held before and \
             what holds it now, and call again with an answer for each under `review.tests`, by the name it has here; or have \
             it reviewed:\n- {}",
            owed.join("\n- ")
        ))
    }
}

/// Whether the guard's words for a test are of the one called `name`.
fn is_named(said: &str, name: &str) -> bool {
    let bare = name.trim_matches('`');
    !bare.is_empty() && said.split('`').nth(1) == Some(bare)
}

impl Choice {
    /// Whether `head`, which removes or changes the tests `named`, goes on with no review by this choice.
    pub fn skips(&self, head: &str, named: &[String]) -> bool {
        self.decision == Decision::NoReview
            && self.of == head
            && named
                .iter()
                .all(|n| self.tests.iter().any(|t| t.test == *n))
    }

    /// The one a row holds, in its numbers.
    pub fn of_row(row: &Value) -> Option<Self> {
        serde_json::from_value(row["numbers"]["review"].clone()).ok()
    }

    /// The line of a frozen report.
    pub fn report(&self) -> String {
        let what = match self.decision {
            Decision::Review => "asked for",
            Decision::NoReview => "none asked for",
        };
        format!("- Review: {what} by {}: {}\n", self.by, self.why)
    }

    /// Why the change had no review, as the owner's card opens with it.
    pub fn words(&self) -> String {
        let mut out = format!(
            "⚠️ Review: none. No second model has read this change. {}, which handed it in, decided so: {}",
            self.by, self.why
        );
        if let Some(e) = &self.earlier {
            let on = e
                .model
                .as_deref()
                .map(|m| format!(", on {m}"))
                .unwrap_or_default();
            let short = super::join::short;
            out.push_str(&format!(
                "\nIt names an earlier review, whose word Theseus has not checked: task {} (\"{}\"{on}), which read commit {}. ",
                e.task,
                e.title,
                short(&e.commit)
            ));
            out.push_str(&match e.commit == e.handed {
                true => "That is the commit that was handed in.".to_string(),
                false => format!(
                    "⚠️ The commit handed in is another one, {}: that review did not read what is different in it.",
                    short(&e.handed)
                ),
            });
        }
        out
    }
}

/// The tests `head` removes or changes against the remote's main, as main's keel guard names them (issue 174).
pub(super) fn tests_named(p: &Place, remote: &str, head: &str) -> anyhow::Result<Vec<String>> {
    let main = git::main_of(p, remote)?;
    let from = git::merge_base(p, &main, head)?;
    let named = super::join::keel::tests_named(p, &main, &from, head)?;
    Ok(named.into_iter().map(|t| t.said).collect())
}

/// What a choice is made of.
pub(super) struct Made {
    /// The change on fresh main, as it goes to its gate.
    pub head: String,
    /// The commit the model handed in: the same, unless it was built outside the loop.
    pub handed: String,
    /// The model and the session that hand it in.
    pub by: String,
    pub session: String,
}

/// `given` as it is kept, or what the model has to do first. Blocking: it asks git and main's guard.
pub(super) fn take(core: &Core, p: &Place, given: &Given, of: Made) -> Result<Choice, String> {
    let clean = |s: &str| core.tools.scrubber.scrub(&one_line(s)).0;
    let mut choice = Choice {
        decision: given.decision,
        why: clean(&given.why),
        by: match of.by.is_empty() {
            true => "a model that did not say its name".into(),
            false => of.by.clone(),
        },
        of: of.head.clone(),
        tests: vec![],
        earlier: None,
    };
    if given.decision == Decision::Review {
        return Ok(choice);
    }
    let remote = super::join::remote_of(&core.cfg);
    let named = tests_named(p, &remote, &of.head).map_err(|e| {
        format!(
            "Which tests this change removes or changes could not be read ({e:#}), so nobody can answer for them: have it \
             reviewed."
        )
    })?;
    choice.tests = given.answers(&named)?;
    for t in &mut choice.tests {
        t.why = clean(&t.why);
    }
    if let Some(e) = &given.earlier {
        choice.earlier = Some(earlier(core, p, e, &of)?);
    }
    Ok(choice)
}

/// The review `named`, looked up.
fn earlier(core: &Core, p: &Place, named: &Named, of: &Made) -> Result<Earlier, String> {
    let id = named.task.trim();
    let t = crate::task_graph::get(&core.store, id)
        .map_err(|e| format!("`review.earlier.task` could not be read: {e:#}"))?
        .ok_or_else(|| {
            format!("`review.earlier.task` names no task: {id:?} is not in the task graph")
        })?;
    if t.session.as_deref() == Some(of.session.as_str()) {
        return Err(
            "`review.earlier.task` is this very session's: a change's own maker is no review of it"
                .into(),
        );
    }
    let commit =
        commit_of(p, &named.commit).map_err(|e| format!("`review.earlier.commit`: {e:#}"))?;
    Ok(Earlier {
        task: id.to_string(),
        title: core.tools.scrubber.scrub(&one_line(&t.title)).0,
        model: super::join::built_on(core, t.session.as_deref()),
        commit,
        handed: of.handed.clone(),
    })
}

#[cfg(test)]
#[path = "tests_review_choice.rs"]
mod tests;

/// The full id of `from`, a commit or a branch `[self] repo` has.
fn commit_of(p: &Place, from: &str) -> anyhow::Result<String> {
    let from = from.trim();
    if from.is_empty() || from.starts_with('-') {
        anyhow::bail!("`commit` must name a commit or a branch");
    }
    p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", "-q", &format!("{from}^{{commit}}")],
    )
    .map(|s| s.trim().to_string())
    .map_err(|_| {
        anyhow::anyhow!(
            "{from} is no commit of {}: build in a worktree of it, or fetch the branch into it",
            p.repo.display()
        )
    })
}

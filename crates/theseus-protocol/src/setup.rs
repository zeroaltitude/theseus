//! A setup command's plan (issues 160, 161, 168): what `theseus lsp setup` and `theseus self setup` would do, step by step, for a
//! person to read or for the agent they already have. One type for every setup command, and one set of flags:
//!
//! - `--plan` shows it and changes nothing; `--plan --json` prints this [`Plan`].
//! - `--apply ID` does exactly that plan and asks nothing. It is refused where what was found has changed since: the plan
//!   made then has another [`Plan::id`].
//!
//! **A step that is the person's own is never done for them** ([`State::Yours`]): a key, root's password, a cost, what runs
//! unasked. It carries the words to pass on, the one command they run, and how to see that it is done. No key is in a plan, only
//! that one is there or is not.

use serde::{Deserialize, Serialize};

/// Whether a step is done, and whose it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Nothing is left of it.
    Done,
    /// `--apply` does it.
    ToDo,
    /// The person's own to do.
    Yours,
}

impl State {
    /// As the text of a plan says it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::ToDo => "to do",
            Self::Yours => "yours",
        }
    }
}

/// One step of a setup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Its name, which stays the same from one plan to the next: short, in words with `-`.
    pub name: String,
    /// What it does, or did, in one sentence.
    pub does: String,
    pub state: State,
    /// For the person's own: the words an agent passes on to them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    /// For the person's own: the one command they run, where there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// How to see that it is done: a command, or what to look at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
}

impl Step {
    pub fn new(name: &str, does: impl Into<String>, state: State) -> Self {
        Self {
            name: name.into(),
            does: does.into(),
            state,
            say: None,
            run: None,
            check: None,
        }
    }

    /// The person's own: what to tell them, the command they run, and how to see that it is done.
    pub fn yours(name: &str, does: impl Into<String>, say: &str, run: &str, check: &str) -> Self {
        Self {
            say: Some(say.into()),
            run: Some(run.into()),
            check: Some(check.into()),
            ..Self::new(name, does, State::Yours)
        }
    }
}

/// What a setup command would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The command it is of, without its flags: `theseus lsp setup`.
    pub command: String,
    /// Names what was found and what would be done: another machine, or a later change, gives another. `--apply` takes it.
    pub id: String,
    pub steps: Vec<Step>,
}

impl Plan {
    /// Whether `--apply` would do anything.
    pub fn has_to_do(&self) -> bool {
        self.steps.iter().any(|s| s.state == State::ToDo)
    }

    /// It, for a person: a line for each step, and under the person's own what they do.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for s in &self.steps {
            out.push_str(&format!(
                "  {:<6} {}: {}\n",
                s.state.words(),
                s.name,
                s.does
            ));
            let more = [("", &s.say), ("run: ", &s.run), ("then: ", &s.check)];
            for (lead, t) in more.iter().filter_map(|(l, t)| Some((l, t.as_ref()?))) {
                out.push_str(&format!("         {lead}{t}\n"));
            }
        }
        if self.has_to_do() {
            out.push_str(&format!("To do it: {} --apply {}\n", self.command, self.id));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_reads_the_same_as_json_and_as_text() {
        let p = Plan {
            command: "theseus lsp setup".into(),
            id: "3f2a".into(),
            steps: vec![
                Step::new("program", "the servers' program is in place", State::Done),
                Step::new("service", "start the hub", State::ToDo),
                Step::yours(
                    "restart",
                    "Theseus starts again",
                    "Restart Theseus.",
                    "systemctl --user restart theseusd",
                    "theseus health",
                ),
            ],
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(
            v["steps"][1],
            serde_json::json!({"name": "service", "does": "start the hub", "state": "to_do"})
        );
        assert_eq!(v["steps"][2]["state"], "yours");
        assert_eq!(serde_json::from_value::<Plan>(v).unwrap(), p);
        let t = p.text();
        assert!(
            t.contains("yours  restart") && t.contains("run: systemctl --user restart theseusd"),
            "{t}"
        );
        assert!(
            t.ends_with("To do it: theseus lsp setup --apply 3f2a\n"),
            "{t}"
        );
    }
}

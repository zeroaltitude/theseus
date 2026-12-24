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
//!
//! **[`SETUPS`] is the one list of them**: `docs/agent-setup.md` prints it, and a plan holds no step it does not name.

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

/// One setup command, as the page for agents lists it.
#[derive(Debug, Clone, Copy)]
pub struct Setup {
    pub command: &'static str,
    /// What there is after it.
    pub gives: &'static str,
    /// The steps its plan may have. A `*` at an end stands for a name of its own.
    pub steps: &'static [&'static str],
    /// The person's own: no command ever does them.
    pub yours: &'static [&'static str],
}

/// Every setup, in the order they are done: the first two make a Theseus, the others are on request.
pub const SETUPS: [Setup; 5] = [
    Setup {
        command: "scripts/setup.sh",
        gives: "Theseus's programs, built on this machine",
        steps: &["machine", "rust", "node", "build", "programs", "service"],
        yours: &["system", "vault", "settings"],
    },
    Setup {
        command: "theseus init",
        gives: "a Theseus that runs and answers, in a terminal and on Discord",
        steps: &["discord", "service", "question"],
        yours: &["keys", "linger"],
    },
    Setup {
        command: "theseus lsp setup",
        gives: "better answers to questions about code",
        steps: &[
            "server-*",
            "program",
            "settings",
            "unit",
            "theseus",
            "theseus-code-files",
            "list",
            "service",
            "question",
            "by-hand",
            "services",
            "delete",
            "stays",
            "remove",
        ],
        yours: &[
            "folders",
            "not-running",
            "yours",
            "theseus-code-rust",
            "theseus-code",
            "restart",
            "clone",
        ],
    },
    Setup {
        command: "theseus aws bootstrap",
        gives: "an AWS account it can work in",
        steps: &[],
        yours: &["account", "stack-*"],
    },
    Setup {
        command: "theseus self setup",
        gives: "a Theseus that mends its own faults, and asks before it uses or shares a fix",
        steps: &[
            "joined", "machine", "tools*", "fork", "clone", "rust", "proof", "settings",
            "reviewer", "built", "unsent",
        ],
        yours: &["key", "service", "start"],
    },
];

impl Setup {
    /// The one `command` is of, with whatever it was given.
    pub fn of(command: &str) -> Option<&'static Self> {
        SETUPS.iter().find(|s| {
            command
                .strip_prefix(s.command)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
    }

    /// Whether its plan may have a step `name` in `state`: what is the person's own is never to do.
    pub fn has(&self, name: &str, state: State) -> bool {
        let is = |all: &[&str]| {
            all.iter().any(|n| match n.strip_suffix('*') {
                Some(start) => name.starts_with(start),
                None => *n == name,
            })
        };
        is(self.steps) || (state != State::ToDo && is(self.yours))
    }
}

/// The page's own table of [`SETUPS`]: `docs/agent-setup.md` holds it word for word.
pub fn table() -> String {
    let mut out = String::from(
        "| Command | What there is after it | What it does itself | Your person's own |\n|---|---|---|---|\n",
    );
    let names = |all: &[&str]| match all {
        [] => "nothing".to_string(),
        _ => (all.iter().map(|n| format!("`{n}`")))
            .collect::<Vec<_>>()
            .join(", "),
    };
    for s in &SETUPS {
        out.push_str(&format!(
            "| `{}` | {} | {} | {} |\n",
            s.command,
            s.gives,
            names(s.steps),
            names(s.yours)
        ));
    }
    out
}

/// What an agent is told where a command is its person's to run.
pub fn theirs(command: &str) -> String {
    format!("This is your person's own to do. Ask them to run it in their own terminal: {command}")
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
    /// The plan of `command`. A step that [`SETUPS`] does not list for it is a fault of this program, which its tests stop at.
    pub fn new(command: impl Into<String>, id: impl Into<String>, steps: Vec<Step>) -> Self {
        let command = command.into();
        debug_assert!(
            Setup::of(&command).is_some_and(|c| steps.iter().all(|s| c.has(&s.name, s.state))),
            "{command} has a step that SETUPS does not list: {steps:?}"
        );
        Self {
            command,
            id: id.into(),
            steps,
        }
    }

    /// Why `--apply` of `id` does nothing: this plan is another one. None where it is the one.
    pub fn refuses(&self, id: &str) -> Option<String> {
        (self.id != id.trim()).then(|| {
            format!(
                "{id} is not the plan any more: something it was made from has changed, and nothing was done. Look at it \
                 again: {} --plan",
                self.command
            )
        })
    }

    /// The person's own of it, with the words for them; nothing where nothing is theirs.
    pub fn left(&self) -> String {
        let yours = self.steps.iter().filter(|s| s.state == State::Yours);
        let one = |s: &Step| {
            let run = s.run.as_ref().map(|r| format!("  {r}\n"));
            format!("\nYours: {}\n{}", s.say.as_ref().unwrap_or(&s.does), run.unwrap_or_default())
        };
        yours.map(one).collect()
    }

    /// It, as `--plan` prints it, or as `--plan --json` does.
    pub fn shown(&self, json: bool) -> String {
        match json {
            true => serde_json::to_string_pretty(self).unwrap_or_default() + "\n",
            false => self.text(),
        }
    }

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

//! A setup command's plan (issues 160, 161, 168): what `theseus lsp setup` would do, step by step, for a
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

/// Who makes a thing Theseus needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maker {
    Anthropic,
    Brave,
    TypeSafe,
    Discord,
}

/// A thing only its person can get: one of the two Theseus needs, or an addition (issue 177, build 376).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Need {
    pub maker: Maker,
    pub name: &'static str,
    /// What Theseus does with it.
    pub is: &'static str,
    /// The page where it is made, and what to do there.
    pub page: &'static str,
    pub how: &'static str,
    /// What it asks of them: an account, a card, money.
    pub costs: &'static str,
}

/// What Theseus needs: with these two it runs and works in full. The setup asks for them, a start says which is missing, and
/// `docs/setup.md`, `docs/agent-setup.md` and the README print them.
pub static NEEDS: [Need; 2] = [
    Need {
        maker: Maker::Anthropic,
        name: "Claude",
        is: "the model that thinks and answers",
        page: "https://platform.claude.com/keys/api-keys",
        how: "make an account, buy credit under Billing, then press Create key",
        costs: "A card and prepaid credit. Roughly $2 to $60 a month for 40 messages a day, by the models it uses, and more when it \
                works with tools",
    },
    Need {
        maker: Maker::TypeSafe,
        name: "Jev",
        is: "the judge that picks a model for each message and checks whether an action can be undone, from TypeSafe",
        page: "https://console.typesafe.ai/keys",
        how: "sign in, add credit under Settings, Billing, then make a key",
        costs: "A card and prepaid credit; there is no free amount. Less than $1 a month for 300 judgments a \
                day",
    },
];

/// What is worth adding, in the order it is offered: what can be had soonest first. Each has one way in, which is the setup's: the same
/// command, a key in the same place, a word in the same line of health. That one is not there is never a fault.
pub static ADDITIONS: [Need; 2] = [
    Need {
        maker: Maker::Brave,
        name: "Web search",
        is: "so that it can look things up, with Brave",
        page: "https://api-dashboard.search.brave.com/app/keys",
        how: "make an account, take the Search plan, then press Add API Key",
        costs: "A card. The first 1,000 searches each month are free, the next 1,000 cost $5",
    },
    Need {
        maker: Maker::Discord,
        name: "Discord",
        is: "where you talk to it from anywhere, and where it tells you what it did",
        page: "https://discord.com/developers/applications?new_application=true",
        how: "give your bot a name and press Create; on its Bot page turn on Message Content Intent and save, then press Reset \
              Token and copy the token",
        costs: "A Discord account. No payment is asked for",
    },
];

/// The pages' own table of `things`: [`NEEDS`], or [`ADDITIONS`].
pub fn table_of(things: &[Need]) -> String {
    let mut out = String::from(
        "| | What it is | Where, and what to do there | What it asks and costs |\n|---|---|---|---|\n",
    );
    for n in things {
        out.push_str(&format!(
            "| **{}** | {} | <{}>: {} | {} |\n",
            n.name, n.is, n.page, n.how, n.costs
        ));
    }
    out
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
pub const SETUPS: [Setup; 4] = [
    Setup {
        command: "scripts/setup.sh",
        gives: "Theseus's programs, built on this machine",
        steps: &[
            "machine", "rust", "node", "build", "programs", "memory", "service",
        ],
        yours: &["system", "vault", "settings"],
    },
    Setup {
        command: "theseus init",
        gives: "a Theseus that runs and answers, in a terminal and on its web page, and on Discord where that is added",
        steps: &["service", "question"],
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
        yours: &["account", "stacks"],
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

/// Whether `words`, an error of Theseus's, refuse a command because an agent's process gave it, or a job of Theseus's own.
pub fn refused_an_agent(words: &str) -> bool {
    words.contains("agent's process") || words.contains("this shell is a Theseus job's")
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
            format!(
                "\nYours: {}\n{}",
                s.say.as_ref().unwrap_or(&s.does),
                run.unwrap_or_default()
            )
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
    /// Whether `page` has the list `what` of this file word for word; written there first with `THESEUS_WRITE_DOCS=1`.
    fn holds(page: &str, what: &str, list: &str) -> bool {
        let from =
            format!("<!-- {what} of crates/theseus-protocol/src/setup.rs: a test writes it -->\n");
        const TO: &str = "<!-- its end -->\n";
        let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(page);
        let text = std::fs::read_to_string(&at).unwrap();
        let (before, rest) = text.split_once(&from).expect("where the list begins");
        let (_, after) = rest.split_once(TO).expect("where the list ends");
        let want = format!("{before}{from}{list}{TO}{after}");
        let writes = std::env::var_os("THESEUS_WRITE_DOCS").is_some();
        if writes {
            std::fs::write(&at, &want).unwrap();
        }
        writes || text == want
    }

    /// The page for agents (issue 168) has the list of [`SETUPS`] word for word, and every page that names what Theseus
    /// needs (issue 177), and what is worth adding, has those.
    #[test]
    fn the_page_for_agents_has_the_list_the_plans_are_held_to() {
        const HOW: &str = "does not have the list: run this test with THESEUS_WRITE_DOCS=1";
        assert!(holds("docs/agent-setup.md", "the list", &table()), "{HOW}");
        for page in ["docs/agent-setup.md", "docs/setup.md", "README.md"] {
            assert!(holds(page, "the needs", &table_of(&NEEDS)), "{page} {HOW}");
            assert!(
                holds(page, "the additions", &table_of(&ADDITIONS)),
                "{page} {HOW}"
            );
        }
    }

    /// The README's tables of dependencies say "required" of Linux and the services in [`NEEDS`] and of nothing else, and
    /// "optional" of each of the [`ADDITIONS`].
    #[test]
    fn the_readme_requires_what_theseus_needs_and_nothing_else() {
        let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
        let text = std::fs::read_to_string(at).unwrap();
        let (_, rest) = text.split_once("\n## Dependencies\n").expect("the tables");
        let (tables, _) = rest.split_once("\n## ").expect("their end");
        let marked = |word: &str| -> Vec<&str> {
            let end = format!("· {word} |");
            tables.lines().filter(|l| l.contains(&end)).collect()
        };
        // What is used stands in the third column, after the role's own name.
        let used = |l: &&str| l.split("**").nth(3).unwrap().to_string();
        let mut required: Vec<String> = NEEDS.iter().map(|n| n.name.into()).collect();
        required.push("Linux".into());
        let rows = marked("required");
        assert_eq!(rows.iter().map(used).collect::<Vec<_>>(), required);
        let optional = marked("optional");
        for a in &ADDITIONS {
            let name = format!("**{}**", a.name);
            assert!(optional.iter().any(|l| l.contains(&name)), "{name}");
        }
    }

    /// A step is one its setup lists, by its whole name or by the start a `*` leaves open; what is the person's own is never to do.
    #[test]
    fn a_setup_has_the_steps_it_lists_and_no_other() {
        let of = |c: &str| Setup::of(c).unwrap();
        assert_eq!(of("theseus init").command, "theseus init");
        assert_eq!(
            of("scripts/setup.sh --prefix x").command,
            "scripts/setup.sh"
        );
        assert!(Setup::of("theseus initiate").is_none());
        let init = of("theseus init");
        assert!(init.has("service", State::ToDo) && init.has("service", State::Yours));
        assert!(init.has("keys", State::Yours) && init.has("keys", State::Done));
        assert!(!init.has("keys", State::ToDo) && !init.has("build", State::Done));
        assert!(of("theseus lsp setup").has("server-rust", State::ToDo));
        assert!(!of("theseus aws bootstrap").has("stacks", State::ToDo));
    }

    #[test]
    fn another_plan_is_refused_and_what_is_the_persons_own_is_said_with_its_command() {
        let steps = vec![
            Step::new("service", "start it", State::ToDo),
            Step::yours(
                "keys",
                "no key",
                "Run this.",
                "theseus init --keys",
                "look again",
            ),
        ];
        let p = Plan::new("theseus init", "3f2a", steps);
        assert_eq!(p.refuses(" 3f2a\n"), None);
        let why = p.refuses("9b1c").unwrap();
        assert!(
            why.contains("nothing was done") && why.ends_with("theseus init --plan"),
            "{why}"
        );
        assert_eq!(p.left(), "\nYours: Run this.\n  theseus init --keys\n");
        assert!(
            theirs("theseus init --keys").ends_with("in their own terminal: theseus init --keys")
        );
        assert!(refused_an_agent(
            "it came from an agent's process (agent:x), and ..."
        ));
        assert!(!refused_an_agent("no such session (code -32002)"));
    }
}

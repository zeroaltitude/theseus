//! The setup as a plan of steps (issue 168; `theseus_protocol::setup`): what an agent reads, and what `--apply` holds a run to.

use anyhow::{bail, Result};
pub use theseus_protocol::setup::{Plan, State, Step};

use super::files::{sum, Looked, Whose};
use super::machine::{gb, Server};
use super::place::{HUB_UNIT, THESEUS_UNIT};
use super::{own_code, Args, Here};

/// `s` as a shell takes it back.
pub fn shell(s: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./~:@%+=,-".contains(c);
    match !s.is_empty() && s.chars().all(plain) {
        true => s.to_string(),
        false => format!("'{}'", s.replace('\'', "'\\''")),
    }
}

/// The plan of `steps`, named by them and by `found`: what was looked at and would be written, as sums and never as text.
pub fn plan(command: String, steps: Vec<Step>, found: &[String]) -> Plan {
    let mut of = command.clone();
    for s in &steps {
        of.push_str(&format!("\n{}\t{}\t{}", s.name, s.does, s.state.words()));
    }
    for f in found {
        of.push('\n');
        of.push_str(f);
    }
    Plan {
        id: sum(of.as_bytes())[..12].to_string(),
        command,
        steps,
    }
}

/// Print it; its exit status.
pub fn print(p: &Plan, json: bool) -> Result<i32> {
    match json {
        true => println!("{}", serde_json::to_string_pretty(p)?),
        false => print!("{}", p.text()),
    }
    Ok(0)
}

/// Its steps, a line for each.
pub fn lines(p: &Plan) -> String {
    p.steps.iter().map(|s| format!("  {}\n", s.does)).collect()
}

/// Refused where `id` is not this plan's: what was found has changed since it was shown.
pub fn same(p: &Plan, id: Option<&str>) -> Result<()> {
    if id == Some(p.id.as_str()) {
        return Ok(());
    }
    bail!(
        "that is not the plan any more: something it was made from has changed, and nothing was done. Look at it again: {} --plan",
        p.command
    )
}

/// A step for each server: there, or the person's to get, since it is software of somebody else's.
fn servers(here: &Here, all: &[Server]) -> Vec<Step> {
    let mut out = Vec::new();
    for s in all {
        let name = format!("server-{}", s.key);
        let get = |name: &str, does: String, say: String| {
            let mut step = Step::yours(name, does, &say, "", "theseus lsp setup --plan");
            step.run.clone_from(&s.run);
            step
        };
        let note = s
            .note
            .as_ref()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default();
        match &s.at {
            Some(p) => {
                let does = format!("{}: {} is at {}", s.language, s.program, here.short(p));
                out.push(Step::new(&name, does, State::Done));
                if s.note.is_some() {
                    let does = format!("{}: {} lacks a part{note}", s.language, s.program);
                    let say = format!(
                        "{} works, and knows more with one more part of it: {}",
                        s.program, s.get
                    );
                    out.push(get(&format!("{name}-more"), does, say));
                }
            }
            None => {
                let does = format!(
                    "{}: {} is not on this machine{note}; only for a person who writes {}",
                    s.language, s.program, s.language
                );
                let say = format!(
                    "Code questions about {} need {}, which is not installed. If you write it: {}",
                    s.language, s.program, s.get
                );
                out.push(get(&name, does, say));
            }
        }
    }
    out
}

/// The plan where nothing can be set up yet.
pub fn of_nothing(here: &Here, a: &Args, all: &[Server], no_folder: bool) -> Plan {
    let mut steps = servers(here, all);
    if no_folder {
        steps.push(Step::yours(
            "folders",
            "no folder with projects was named or found",
            "Which folders hold your projects? Only projects in them get a language server.",
            "",
            "theseus lsp setup --plan --folder DIR, with the folder for DIR",
        ));
        steps.last_mut().map(|s| s.run.take());
    }
    plan(a.command(), steps, &[])
}

/// What the hub's settings say, in a sentence.
fn settings(here: &Here, p: &super::Plan) -> String {
    let folders: Vec<String> = p.folders.iter().map(|f| here.short(f)).collect();
    let has: Vec<&str> = (p.servers.iter().filter(|s| s.at.is_some()))
        .map(|s| s.language)
        .collect();
    format!(
        "{}: servers for {} in the projects in {}, {} at most for all together",
        here.short(&here.places.hub_file()),
        has.join(", "),
        folders.join(", "),
        gb(here.machine.memory().budget)
    )
}

/// The plan where another program stands in the place of the setup's own.
pub fn of_another_program(here: &Here, a: &Args, all: &[Server]) -> Plan {
    let at = &here.places.broker;
    let mut steps = servers(here, all);
    let (short, full) = (here.short(at), at.display().to_string());
    steps.push(Step::yours(
        "program",
        format!("{short} is there already and is not this command's, and the service would run it"),
        "There is a language-server program from before that you put there. Moved away, the setup puts this Theseus's own in its place; services of your own that name it then start with that one.",
        &format!("mv -i {0} {0}.before", shell(&full)),
        "theseus lsp setup --plan",
    ));
    plan(a.command(), steps, &looked(&[here.sums.look(at)]))
}

/// The plan of a setup.
pub fn of_setup(here: &Here, a: &Args, p: &super::Plan, theseus_runs: bool) -> Plan {
    let mut steps = servers(here, &p.servers);
    steps.extend(files(here, p));
    steps.extend(service(p));
    let off = p.off();
    if !off.is_empty() && !(p.wants.is_empty() && off == [HUB_UNIT]) {
        let off = off.join(" ");
        steps.push(Step::yours(
            "not-running",
            format!("set up, and not running: {off}"),
            "Some of the language servers' services are set up and off: stopped by you, or a setup that was cut off. Start them?",
            &format!("systemctl --user enable --now {off}"),
            "theseus lsp setup --plan",
        ));
    }
    for n in &p.notes {
        steps.push(Step::yours(
            "yours",
            n.trim_end(),
            "This file is yours, so it is for you to change.",
            "theseus lsp setup --plan",
            "theseus lsp setup --plan",
        ));
    }
    if let Some((channel, get)) = &p.lacks {
        steps.push(Step::yours(
            "theseus-code-rust",
            format!("Theseus's own Rust code can have a server of its own once its toolchain, {channel}, is here"),
            "This machine has a checkout of Theseus, and not the Rust toolchain it names. A language server for it needs that one.",
            get,
            "theseus lsp setup --plan",
        ));
    }
    if let Some((c, keys)) = &p.offered {
        steps.push(Step::yours(
            "theseus-code",
            own_code::question(&here.machine, c, keys).trim().trim_end_matches(" Set those up too? [y/N]").to_string(),
            "This machine has a checkout of Theseus itself. Its own language servers cost memory all day and run its build scripts, so that yes is yours: the setup asks it in your terminal.",
            "theseus lsp setup",
            "theseus lsp setup --plan",
        ));
    }
    if theseus_runs && p.writes(&here.places.lsp_file()).is_some() {
        steps.push(Step::yours(
            "restart",
            "Theseus uses the servers from its next start",
            "Theseus needs a restart to use the language servers. An answer in progress is taken up again.",
            &format!("systemctl --user restart {THESEUS_UNIT}"),
            "theseus health (its line `lsp:` names the hub)",
        ));
    }
    let mut found = looked(&p.looked);
    found.extend(
        p.wants
            .iter()
            .map(|w| format!("{} {}", w.path.display(), sum(&w.bytes))),
    );
    found.extend(
        p.folders
            .iter()
            .map(|f| format!("{:?}", f.canonicalize().ok())),
    );
    found.extend(p.units.iter().map(|u| format!("{u:?}")));
    plan(a.command(), steps, &found)
}

/// What was looked at, for a plan's name.
pub fn looked(all: &[Looked]) -> Vec<String> {
    all.iter().map(|l| format!("{l:?}")).collect()
}

/// A step for each file the setup writes.
fn files(here: &Here, p: &super::Plan) -> Vec<Step> {
    let at = &here.places;
    let files = [
        (
            "program",
            format!("{}: the program that runs them", here.short(&at.broker)),
            at.broker.clone(),
        ),
        ("settings", settings(here, p), at.hub_file()),
        (
            "unit",
            format!(
                "{}: their service, as this user",
                here.short(&at.hub_unit())
            ),
            at.hub_unit(),
        ),
        (
            "theseus",
            format!("{}: where Theseus finds them", here.short(&at.lsp_file())),
            at.lsp_file(),
        ),
    ];
    let mut steps = Vec::new();
    for (name, does, file) in files {
        let looked = p.looked.iter().find(|l| l.path == file).map(|l| l.whose);
        steps.push(match (p.writes(&file).is_some(), looked) {
            (true, _) => Step::new(name, does, State::ToDo),
            (_, Some(Whose::Ours)) => Step::new(name, does, State::Done),
            (_, Some(Whose::Changed)) => Step::new(
                name,
                format!("{}: as you changed it, and it stays so", here.short(&file)),
                State::Done,
            ),
            // Not looked at, or the person's: what there is to say of it is a note's.
            _ => continue,
        });
    }
    let more = own_code::places(at);
    let own: Vec<String> = p
        .wants
        .iter()
        .filter(|w| more.contains(&w.path))
        .map(|w| here.short(&w.path))
        .collect();
    if !own.is_empty() {
        let does = format!("for the always-on servers of Theseus's own code; those that run are started again, once the clone is brought to its main: {}", own.join(", "));
        steps.push(Step::new("theseus-code-files", does, State::ToDo));
    }
    let list = format!(
        "{}: what this wrote, so that it changes and removes only that",
        here.short(&at.sums())
    );
    steps.push(Step::new(
        "list",
        list,
        if p.wants.is_empty() {
            State::Done
        } else {
            State::ToDo
        },
    ));
    steps
}

/// The hub's service, and the question that shows it works.
fn service(p: &super::Plan) -> Vec<Step> {
    let runs = p.units.first().is_some_and(|(_, u)| u.active);
    let start = format!("systemctl --user enable --now {HUB_UNIT}");
    if !p.theirs.is_empty() {
        let files: Vec<String> = p.theirs.iter().map(|f| f.display().to_string()).collect();
        let mut step = Step::yours(
            "service",
            format!("{HUB_UNIT} is not as this command makes it ({}), so it is yours, and is not started or stopped", files.join(", ")),
            "You changed the language servers' service, so starting it is yours.",
            &format!("systemctl --user restart {HUB_UNIT}"),
            &format!("systemctl --user status {HUB_UNIT}"),
        );
        if runs {
            step.state = State::Done;
            (step.say, step.run, step.check) = (None, None, None);
        }
        return vec![step];
    }
    if p.wants.is_empty() {
        let does = format!("{HUB_UNIT} runs");
        return vec![match runs {
            true => Step::new("service", does, State::Done),
            false => Step::yours(
                "service",
                format!("{HUB_UNIT} is stopped"),
                "The language servers are set up and stopped. Start them?",
                &start,
                "theseus lsp setup --plan",
            ),
        }];
    }
    let does =
        format!("{HUB_UNIT} is started, now and at every login, or goes on with what changed");
    vec![
        Step::new("service", does, State::ToDo),
        Step::new("question", "one question is asked about a project in the folders and the answer is said, if there is one and no server runs yet", State::ToDo),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_is_named_by_what_it_would_do() {
        let step = |does: &str| vec![Step::new("a", does, State::ToDo)];
        let one = plan("theseus lsp setup".into(), step("x"), &["f 1".into()]);
        assert_eq!(
            one.id,
            plan("theseus lsp setup".into(), step("x"), &["f 1".into()]).id
        );
        for other in [
            plan(
                "theseus lsp setup --folder a".into(),
                step("x"),
                &["f 1".into()],
            ),
            plan("theseus lsp setup".into(), step("y"), &["f 1".into()]),
            plan("theseus lsp setup".into(), step("x"), &["f 2".into()]),
        ] {
            assert_ne!(one.id, other.id);
            assert!(same(&other, Some(&one.id))
                .unwrap_err()
                .to_string()
                .contains("not the plan any more"));
        }
        assert!(same(&one, Some(&one.id)).is_ok() && same(&one, None).is_err());
        assert_eq!(
            (shell("~/a b"), shell("~/a")),
            ("'~/a b'".into(), "~/a".into())
        );
    }
}

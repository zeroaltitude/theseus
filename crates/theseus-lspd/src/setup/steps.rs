//! The setup as a plan of steps (issue 168; `theseus_protocol::setup`): what an agent reads, and what `--apply` holds a run to.

use anyhow::{bail, Result};
pub use theseus_protocol::setup::{Plan, State, Step};

use super::files::{sum, Whose};
use super::machine::{gb, Server};
use super::place::{HUB_UNIT, THESEUS_UNIT};
use super::units::Unit;
use super::{Args, Here};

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
    let one = |s: &Server| {
        let name = format!("server-{}", s.key);
        match &s.at {
            Some(p) => Step::new(
                &name,
                format!("{}: {} is at {}", s.language, s.program, here.short(p)),
                State::Done,
            ),
            None => Step::yours(
                &name,
                format!(
                    "{}: {} is not on this machine; only for a person who writes {}",
                    s.language, s.program, s.language
                ),
                &format!(
                    "Code questions about {} need {}, which is not installed. If you write it: {}",
                    s.language, s.program, s.get
                ),
                &s.get,
                "theseus lsp setup --plan",
            ),
        }
    };
    all.iter().map(one).collect()
}

/// The plan where nothing can be set up yet.
pub fn of_nothing(here: &Here, a: &Args, all: &[Server], no_folder: bool) -> Plan {
    let mut steps = servers(here, all);
    if no_folder {
        steps.push(Step::yours(
            "folders",
            "no folder with projects was named or found",
            "Which folders hold your projects? Only projects in them get a language server.",
            "theseus lsp setup --folder DIR",
            "theseus lsp setup --plan --folder DIR",
        ));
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

/// The plan of a setup.
pub fn of_setup(here: &Here, a: &Args, p: &super::Plan, unit: &Unit, theseus_runs: bool) -> Plan {
    let at = &here.places;
    let mut steps = servers(here, &p.servers);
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
    for (name, does, file) in files {
        let looked = p.looked.iter().find(|(f, _)| *f == file).map(|(_, w)| *w);
        let state = match (p.writes(&file).is_some(), looked) {
            (true, _) => State::ToDo,
            (_, Some(Whose::Ours)) => State::Done,
            // Changed by the person, or not looked at: what there is to say of it is a note's, below.
            _ => continue,
        };
        steps.push(Step::new(name, does, state));
    }
    let more = super::own_code::places(at);
    let own = p.wants.iter().filter(|w| more.contains(&w.path)).count();
    if own > 0 {
        let does = format!("{own} files for the always-on servers of Theseus's own code, and those servers started");
        steps.push(Step::new("theseus-code", does, State::ToDo));
    }
    let on = unit.active && p.wants.is_empty();
    let does = format!("{HUB_UNIT} runs, and one question about a project here is answered");
    steps.push(match (on, p.wants.is_empty()) {
        (true, _) => Step::new("service", does, State::Done),
        (false, false) => Step::new("service", does, State::ToDo),
        (false, true) => Step::yours(
            "service",
            does,
            "The language servers are set up and stopped. Start them?",
            &format!("systemctl --user start {HUB_UNIT}"),
            "theseus lsp setup --plan",
        ),
    });
    for n in &p.notes {
        steps.push(Step::yours(
            "yours",
            n.trim_end(),
            "This file is yours, so it is for you to change.",
            "theseus lsp setup --plan",
            "theseus lsp setup --plan",
        ));
    }
    if let Some(c) = &p.offered {
        steps.push(Step::yours(
            "theseus-code",
            super::own_code::question(&here.machine, c).trim().trim_end_matches(" Set those up too? [y/N]").to_string(),
            "This machine has a checkout of Theseus itself. Its own language servers cost memory all day and run its build scripts, so that yes is yours: the setup asks it in your terminal.",
            "theseus lsp setup",
            "theseus lsp setup --plan",
        ));
    }
    if theseus_runs && p.writes(&at.lsp_file()).is_some() {
        steps.push(Step::yours(
            "restart",
            "Theseus uses the servers from its next start",
            "Theseus needs a restart to use the language servers. An answer in progress is taken up again.",
            &format!("systemctl --user restart {THESEUS_UNIT}"),
            "theseus health (its line `lsp:` names the hub)",
        ));
    }
    let mut found: Vec<String> = p
        .looked
        .iter()
        .map(|(f, w)| format!("{} {w:?}", f.display()))
        .collect();
    found.extend(
        p.wants
            .iter()
            .map(|w| format!("{} {}", w.path.display(), sum(&w.bytes))),
    );
    found.push(format!("{unit:?}"));
    plan(a.command(), steps, &found)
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

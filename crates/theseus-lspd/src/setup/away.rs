//! `theseus lsp setup --remove` (issue 161): what the list has goes, and nothing else. A step that fails puts back what went
//! before it; a run that is cut off is gone on with by the next, since the list says to the end what is still there.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use super::files::{Change, Looked, Whose};
use super::steps::{self, Plan, State, Step};
use super::talk::Answers;
use super::units::{Manager, Moves, Own, Unit};
use super::{hub_unit, other_service, own_code, Args, Here, NOTHING};

/// What goes, and what stays and why.
struct Away {
    /// Each of the setup's places as it was looked at.
    looked: Vec<Looked>,
    /// Every unit the setup has here, as it was looked at.
    units: Vec<(Own, Unit)>,
    files: Vec<PathBuf>,
    /// Files of the setup's that something of the person's uses.
    shared: Vec<PathBuf>,
    steps: Vec<Step>,
}

/// The step where a unit is not the setup's any more: then nothing is taken away.
fn changed(here: &Here, a: &Args, units: &[(Own, Unit)]) -> Option<Step> {
    let (own, theirs) = units
        .iter()
        .filter(|(_, u)| !u.is_off())
        .map(|(o, u)| (o, u.theirs(&here.sums, o)))
        .find(|(_, t)| !t.is_empty())?;
    let files: Vec<String> = theirs.iter().map(|f| here.short(f)).collect();
    Some(Step::yours(
        "service",
        format!(
            "{} is not as this command set it up, so it is yours, and nothing is taken away: {}",
            own.name,
            files.join(", ")
        ),
        &format!(
            "You changed {}. Stop it yourself, then the rest can be taken away.",
            own.name
        ),
        &format!("systemctl --user disable --now {}", own.name),
        &format!("{} --plan", a.command()),
    ))
}

/// What a person made by hand that may run the setup's program, from the same templates: a service's settings, or an instance.
fn by_hand(here: &Here, manager: &Manager, own: &[(Own, Unit)]) -> Result<Option<String>> {
    if let Some(s) = other_service(here) {
        return Ok(Some(here.short(&s)));
    }
    for (template, kind) in [
        ("theseus-lsp@", "service"),
        ("theseus-lsp-served@", "timer"),
        ("theseus-lsp-served@", "service"),
    ] {
        let all = manager.instances(template, kind)?;
        if let Some(i) = all
            .into_iter()
            .find(|i| !own.iter().any(|(o, _)| o.name == *i))
        {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

fn look(here: &Here, manager: &Manager, units: Vec<(Own, Unit)>) -> Result<Away> {
    let p = &here.places;
    let mut all = vec![p.hub_file(), p.hub_unit(), p.lsp_file(), p.broker.clone()];
    all.extend(own_code::places(p));
    all.push(p.sums());
    let looked: Vec<Looked> = all.iter().map(|f| here.sums.look(f)).collect();
    let mut files: Vec<PathBuf> = (looked.iter())
        .filter(|l| l.whose == Whose::Ours)
        .map(|l| l.path.clone())
        .collect();
    let stays = |f: &Path, why: &str| {
        Step::new(
            "stays",
            format!("{} stays: {why}", here.short(f)),
            State::Done,
        )
    };
    let names: Vec<&str> = units
        .iter()
        .filter(|(_, u)| !u.is_off())
        .map(|(o, _)| o.name.as_str())
        .collect();
    let mut steps = Vec::new();
    if !names.is_empty() {
        let does = format!(
            "stop {} and the servers it started, and take it out",
            names.join(", ")
        );
        steps.push(Step::new("services", does, State::ToDo));
    }
    let mut shared = Vec::new();
    if let Some(s) = by_hand(here, manager, &units)? {
        let mut may = own_code::shared(p);
        may.push(p.broker.clone());
        shared.extend(files.iter().filter(|f| may.contains(f)).cloned());
        files.retain(|f| !shared.contains(f));
        steps.extend(
            shared
                .iter()
                .map(|f| stays(f, &format!("{s} is yours and may use it"))),
        );
    }
    for l in looked.iter().filter(|l| here.sums.has(&l.path)) {
        match l.whose {
            Whose::Changed => steps.push(stays(&l.path, "you changed it")),
            Whose::Theirs => steps.push(stays(&l.path, "it is not what this command wrote there")),
            Whose::Ours | Whose::Nobody => {}
        }
    }
    steps.extend(
        files
            .iter()
            .chain([&p.sums()])
            .map(|f| Step::new("delete", format!("delete {}", here.short(f)), State::ToDo)),
    );
    let clone = own_code::clone_at(p);
    if units.len() > 1 && clone.exists() {
        let at = here.short(&clone);
        steps.push(Step::yours(
            "clone",
            format!("{at}, the clone of Theseus's own code, stays: there may be work of yours in it"),
            "The clone the language servers read stays. If there is nothing of yours in it, it can be deleted.",
            &format!("rm -rf {at}"),
            &format!("ls {at}"),
        ));
    }
    Ok(Away {
        looked,
        units,
        files,
        shared,
        steps,
    })
}

/// Take away what the list has, and only that.
pub fn remove(here: &Here, a: &Args) -> Result<i32> {
    let who = a.who();
    if !here.places.sums().exists() {
        let said = "nothing here was set up by this command, so there is nothing to take away";
        let step = Step::new("remove", said, State::Done);
        return steps::print(&steps::plan(a.command(), vec![step], &[]), a.json);
    }
    let manager = Manager::here(&here.places.runtime)?;
    let own = std::iter::once(hub_unit(&here.places)).chain(own_code::units(
        &here.places,
        &own_code::listed(&here.places, &here.sums),
    ));
    let units: Vec<(Own, Unit)> = own
        .map(|o| Ok((o.clone(), manager.unit(&o.name)?)))
        .collect::<Result<_>>()?;
    let shown_only = if a.plan { 0 } else { NOTHING };
    if let Some(s) = changed(here, a, &units) {
        steps::print(&steps::plan(a.command(), vec![s], &[]), a.json)?;
        return Ok(shown_only);
    }
    let away = look(here, &manager, units)?;
    let mut found = steps::looked(&away.looked);
    found.extend(away.units.iter().map(|u| format!("{u:?}")));
    let shown: Plan = steps::plan(a.command(), away.steps.clone(), &found);
    match who {
        Answers::Nobody => {
            steps::print(&shown, a.json)?;
            return Ok(shown_only);
        }
        Answers::Plan => steps::same(&shown, a.apply.as_deref())?,
        Answers::Person => {
            print!("This is what will be taken away\n{}", steps::lines(&shown));
            if !who.yes("Take it away? [y/N]") {
                println!("Nothing was taken away.");
                return Ok(0);
            }
        }
    }
    take(here, &manager, &away)?;
    println!("Taken away. Theseus goes on without language servers from its next start.");
    // What a person was shown a moment ago is not said twice.
    let stays = |s: &&Step| s.state == State::Yours || (s.name == "stays" && who == Answers::Plan);
    for s in away.steps.iter().filter(stays) {
        let run = s.run.as_ref().map(|r| format!("  To delete it: {r}"));
        println!("  {}{}", s.does, run.unwrap_or_default());
    }
    Ok(0)
}

fn take(here: &Here, manager: &Manager, away: &Away) -> Result<()> {
    let p = &here.places;
    let mut change = Change::begin(&p.lock(), &p.sums(), &away.looked)?;
    for (own, unit) in &away.units {
        if manager.unit(&own.name)? != *unit {
            bail!(
                "{} was changed meanwhile: nothing was done. Run it again",
                own.name
            );
        }
    }
    // What a person made by hand while they were asked may use what was to go.
    if look(here, manager, away.units.clone())?.steps != away.steps {
        bail!("something here was changed meanwhile: nothing was done. Run it again");
    }
    let own = away.units.iter().flat_map(|(o, _)| &o.drop_ins);
    let mut folders: Vec<PathBuf> = own
        .filter_map(|l| Some(l.parent()?.to_path_buf()))
        .collect();
    folders.extend(p.broker.parent().map(Path::to_path_buf));
    // Theseus's own folder for this stays: it is guarded only while it is there.
    folders.push(p.config.clone());
    let mut moves = Moves::new(manager);
    let mut all = || -> Result<Vec<PathBuf>> {
        for (own, _) in away.units.iter().filter(|(_, u)| !u.is_off()) {
            moves.call(&["disable", "--now"], &own.name)?;
        }
        for f in &away.files {
            change.remove(f)?;
        }
        for l in &away.looked {
            if away.shared.contains(&l.path) || matches!(l.whose, Whose::Changed | Whose::Theirs) {
                change.forget(&l.path)?;
            }
        }
        manager.call(&["daemon-reload"])?;
        change.finish_removal(&folders)
    };
    let elsewhere = match all() {
        Ok(e) => e,
        Err(e) => {
            return Err(super::put_back(
                e,
                manager,
                change,
                &moves,
                "nothing was taken away",
            ));
        }
    };
    for f in elsewhere {
        println!(
            "  {} was written by this command too, and its folder leads somewhere else now: it stays.",
            f.display()
        );
    }
    Ok(())
}

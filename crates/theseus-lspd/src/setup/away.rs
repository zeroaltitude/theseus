//! `theseus lsp setup --remove` (issue 161): what the list has goes, and nothing else.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::files::{Change, Whose};
use super::place::HUB_UNIT;
use super::steps::{self, Plan, State, Step};
use super::talk::Answers;
use super::units::Manager;
use super::{other_service, own_code, Args, Here, NOTHING};

/// A unit of the setup's, the file it is read from, and the drop-ins that are the setup's own.
type OwnUnit = (String, PathBuf, Vec<PathBuf>);

/// Every unit the setup may have started here.
fn own_units(here: &Here) -> Vec<OwnUnit> {
    let p = &here.places;
    let mut out = vec![(HUB_UNIT.to_string(), p.hub_unit(), Vec::new())];
    if own_code::is_set_up(p, &here.sums) {
        let file = |unit: &str| {
            let (name, kind) = (unit.split('@').next(), unit.rsplit('.').next());
            p.units.join(format!(
                "{}@.{}",
                name.unwrap_or(unit),
                kind.unwrap_or("service")
            ))
        };
        let more = own_code::units(p).into_iter();
        out.extend(more.map(|(u, limits)| (u.clone(), file(&u), limits)));
    }
    out
}

/// The files that make a running or enabled unit somebody else's: it is read from another file, that file is not as the setup
/// wrote it, or a drop-in that is not changes it. None for one that is the setup's, or is off.
fn not_ours(here: &Here, manager: &Manager, u: &OwnUnit) -> Result<Vec<PathBuf>> {
    let unit = manager.unit(&u.0)?;
    if !unit.active && !unit.enabled {
        return Ok(Vec::new());
    }
    let ours = |f: &PathBuf| here.sums.whose(f) == Whose::Ours;
    let mut out: Vec<PathBuf> = unit
        .file
        .into_iter()
        .filter(|f| *f != u.1 || !ours(f))
        .collect();
    out.extend(
        unit.drop_ins
            .into_iter()
            .filter(|d| !u.2.contains(d) || !ours(d)),
    );
    Ok(out)
}

/// The step where one of `units` is not the setup's any more: then nothing is taken away.
fn changed(here: &Here, a: &Args, manager: &Manager, units: &[OwnUnit]) -> Result<Option<Step>> {
    for u in units {
        let theirs = not_ours(here, manager, u)?;
        if theirs.is_empty() {
            continue;
        }
        let files: Vec<String> = theirs.iter().map(|f| here.short(f)).collect();
        return Ok(Some(Step::yours(
            "service",
            format!(
                "{} is not as this command set it up any more, so it is yours, and nothing is taken away: {}",
                u.0,
                files.join(", ")
            ),
            &format!("You changed {}. Stop it yourself, then the rest can be taken away.", u.0),
            &format!("systemctl --user disable --now {}", u.0),
            &format!("{} --plan", a.command()),
        )));
    }
    Ok(None)
}

/// What goes, and what stays and why.
struct Away {
    /// Each of the setup's places as it was looked at.
    looked: Vec<(PathBuf, Whose)>,
    files: Vec<PathBuf>,
    /// The clone of Theseus's own code, when nothing of the person's is in it.
    clone: Option<PathBuf>,
    steps: Vec<Step>,
}

fn look(here: &Here) -> Away {
    let p = &here.places;
    let mut all = vec![p.hub_file(), p.hub_unit(), p.lsp_file(), p.broker.clone()];
    all.extend(own_code::places(p));
    let looked: Vec<(PathBuf, Whose)> = all
        .into_iter()
        .map(|f| (f.clone(), here.sums.whose(&f)))
        .collect();
    let of = |w: Whose| {
        looked
            .iter()
            .filter(move |(_, x)| *x == w)
            .map(|(f, _)| f.clone())
    };
    let mut files: Vec<PathBuf> = of(Whose::Ours).collect();
    let stays = |f: &Path, why: &str| {
        Step::new(
            "stays",
            format!("{} stays: {why}", here.short(f)),
            State::Done,
        )
    };
    let mut steps = vec![Step::new(
        "services",
        "stop the language servers, and take their services out",
        State::ToDo,
    )];
    // A service made by hand may run the same program, from the same unit.
    if let Some(s) = other_service(here) {
        let shared = [p.broker.clone(), p.units.join("theseus-lsp@.service")];
        steps.push(stays(
            &p.broker,
            &format!("{} is yours and may use it", here.short(&s)),
        ));
        files.retain(|f| !shared.contains(f));
    }
    steps.extend(of(Whose::Changed).map(|f| stays(&f, "you changed it")));
    let at = own_code::clone_at(p);
    let mut clone = Some(at).filter(|c| own_code::is_set_up(p, &here.sums) && c.exists());
    if let Some(why) = clone.as_ref().and_then(|_| own_code::keeps(p)) {
        steps.extend(clone.take().map(|c| stays(&c, &why)));
    }
    let gone = files.iter().chain(&clone);
    steps.extend(
        gone.map(|f| Step::new("delete", format!("delete {}", here.short(f)), State::ToDo)),
    );
    Away {
        looked,
        files,
        clone,
        steps,
    }
}

/// Take away what the list has, and only that.
pub fn remove(here: &Here, a: &Args) -> Result<i32> {
    let who = a.who();
    let plan = |s: Vec<Step>| -> Plan { steps::plan(a.command(), s, &[]) };
    if !here.places.sums().exists() {
        let said = "nothing here was set up by this command, so there is nothing to take away";
        return steps::print(&plan(vec![Step::new("remove", said, State::Done)]), a.json);
    }
    let manager = Manager::here(&here.places.runtime)?;
    let units = own_units(here);
    let shown_only = if a.plan { 0 } else { NOTHING };
    if let Some(s) = changed(here, a, &manager, &units)? {
        steps::print(&plan(vec![s]), a.json)?;
        return Ok(shown_only);
    }
    let away = look(here);
    let shown = plan(away.steps.clone());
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
    take(here, &manager, &units, &away)?;
    println!("Taken away. Theseus goes on without language servers from its next start.");
    Ok(0)
}

fn take(here: &Here, manager: &Manager, units: &[OwnUnit], away: &Away) -> Result<()> {
    let p = &here.places;
    let mut change = Change::begin(&p.sums(), &away.looked)?;
    for (unit, ..) in units {
        manager.call(&["disable", "--now", unit])?;
    }
    // Looked at once more, now that nothing moves it, and before its mark goes.
    let clone = away.clone.as_ref().filter(|_| own_code::keeps(p).is_none());
    for f in &away.files {
        change.remove(f)?;
    }
    manager.call(&["daemon-reload"])?;
    if let Some(c) = clone {
        std::fs::remove_dir_all(c).with_context(|| c.display().to_string())?;
    }
    let limits = units.iter().flat_map(|u| &u.2);
    let mut folders: Vec<PathBuf> = limits
        .filter_map(|l| Some(l.parent()?.to_path_buf()))
        .collect();
    let served = own_code::clone_at(p);
    folders.extend(served.ancestors().skip(1).take(2).map(Path::to_path_buf));
    folders.extend(p.broker.parent().map(Path::to_path_buf));
    // Theseus's own folder for this stays: it is guarded only while it is there.
    folders.push(p.config.clone());
    for f in change.finish_removal(&folders)? {
        println!(
            "  {} was written by this command too, and is not where it looks now: it stays.",
            f.display()
        );
    }
    Ok(())
}

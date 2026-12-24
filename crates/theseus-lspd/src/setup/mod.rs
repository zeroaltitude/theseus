//! `theseus lsp setup` (issue 161), which is this program's `setup`: a person's own machine gets language servers with one
//! command, and is rid of them with the same one.
//!
//! 1. **Refused** as root and inside a Theseus job, before anything is looked at. A hub that was **made by hand** is
//!    recognised from its files alone, and nothing is offered.
//! 2. **Looked for** ([`machine`]): the servers a person has, their project folders, the memory. Nothing is run but their Node, for
//!    its version.
//! 3. **Shown**: what will be written, and asked. Without a yes nothing is written ([`talk`]). For the agent a person already
//!    has (issue 168) the same is a plan ([`steps`]): `--plan`, `--plan --json`, and `--apply ID`, which does exactly that plan or
//!    says that it is another one now. What is the person's own to do is said, never done.
//! 4. **Written** ([`files`]): only the setup's few places ([`place`]), and only files that are its own by the list it keeps. The
//!    hub's own code reads the settings before they are written ([`hub_file`]). A step that fails puts everything back.
//! 5. **Proved** ([`proof`]): the hub is asked for a server and the server one question, as Theseus asks. A question that is
//!    not answered is said, and changes nothing.
//!
//! Where a project folder holds a checkout of Theseus itself, its own always-on servers are a question of their own
//! ([`own_code`]).
//!
//! [`away`] takes away what the list has; `update` replaces the program when this one's version is newer, and asks nothing.

mod away;
mod files;
mod hub_file;
mod machine;
mod own_code;
mod place;
mod proof;
mod steps;
mod talk;
mod units;

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use files::{Change, Looked, Sums, Want, Whose};
use machine::{gb, Machine, Server};
use place::{Places, Settings, HUB_UNIT, THESEUS_UNIT};
use talk::{changes, inset, is_yes, Answers};
use units::{Manager, Moves, Own, Unit};

pub const USAGE: &str = "\
Language servers for Theseus: it asks them who uses what, where a name comes from, and what an edit breaks.

  theseus lsp setup              look at this machine, show what would be set up, and do it on your yes
      --folder DIR               a folder that holds your projects (again for each more)
      --remove                   take away what this command set up
      --plan [--json]            show each step (done, to do, or yours), and change nothing
      --apply ID                 do the plan that --plan showed, without a question; not when it is another one now
  theseus lsp update             bring the servers' program up to this Theseus's, when it is older

Run setup again at any time: it changes only what changed. docs/lsp-service.md has the rest.
";

/// Nothing was set up, and why is said.
const NOTHING: i32 = 3;

/// The hub's unit, as it is written: the file of `deploy/lsp`.
const UNIT_TEXT: &str = include_str!("../../../../deploy/lsp/theseus-lsp-hub.service");

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    folders: Vec<String>,
    remove: bool,
    plan: bool,
    json: bool,
    apply: Option<String>,
}

fn args(given: &[String]) -> Result<Args> {
    let mut a = Args::default();
    let mut given = given.iter();
    while let Some(g) = given.next() {
        match g.as_str() {
            "--folder" => {
                // Absolute from here on, so that the command a plan prints is this one again in any shell.
                let f = given.next().context("--folder needs a folder")?;
                let home = std::env::var("HOME").unwrap_or_default();
                a.folders.push(match f.strip_prefix("~/") {
                    Some(rest) if !home.is_empty() => format!("{home}/{rest}"),
                    _ => f.clone(),
                });
            }
            "--remove" => a.remove = true,
            "--plan" => a.plan = true,
            "--json" => a.json = true,
            "--apply" => {
                a.apply = Some(given.next().context("--apply needs the plan's id")?.clone())
            }
            other => bail!("{other} is no argument of setup; theseus lsp --help"),
        }
    }
    if a.json && !a.plan {
        bail!("--json goes with --plan");
    }
    if a.plan && a.apply.is_some() {
        bail!("--plan shows, --apply does: one of them");
    }
    Ok(a)
}

impl Args {
    fn who(&self) -> Answers {
        Answers::here(self.apply.is_some(), self.plan)
    }

    /// The command as it was given, without what shows or does its plan.
    fn command(&self) -> String {
        let mut out = "theseus lsp setup".to_string();
        if self.remove {
            out.push_str(" --remove");
        }
        for f in &self.folders {
            out.push_str(&format!(" --folder {}", steps::shell(f)));
        }
        out
    }
}

/// `theseus lsp ARGS`: its exit status. 0 done, or nothing to do; 1 it failed; 2 the arguments; 3 nothing was set up, for
/// the reason that was said.
pub async fn main(given: &[String]) -> i32 {
    let rest = given.get(1..).unwrap_or_default();
    let done = match given.first().map(String::as_str) {
        Some("setup") if !rest.iter().any(|a| a == "--help" || a == "-h") => match args(rest) {
            Ok(a) => run(a).await,
            Err(e) => {
                eprintln!("theseus lsp: {e:#}");
                return 2;
            }
        },
        Some("update") if rest.is_empty() => update(),
        Some("update") if rest.iter().all(|a| a == "--help" || a == "-h") => {
            print!("{USAGE}");
            return 0;
        }
        Some("update") => {
            eprintln!("theseus lsp: update takes no arguments");
            return 2;
        }
        None | Some("setup" | "help" | "--help" | "-h") => {
            print!("{USAGE}");
            return 0;
        }
        Some(other) => {
            eprintln!("theseus lsp: {other} is no command of it\n\n{USAGE}");
            return 2;
        }
    };
    done.unwrap_or_else(|e| {
        eprintln!("theseus lsp: {e:#}");
        1
    })
}

/// This is the person's own to run: from their own shell, as themselves.
fn allowed() -> Result<()> {
    // SAFETY: geteuid(2) takes nothing and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        bail!("run it as yourself, not as root: the language servers are your own user's");
    }
    let session = std::env::var("THESEUS_SESSION").unwrap_or_default();
    if !session.trim().is_empty() {
        bail!(
            "refused: it is the operator's to run, and this shell is a Theseus job's (THESEUS_SESSION={session} is set). \
             Ask them to run this in their own terminal: theseus lsp setup"
        );
    }
    Ok(())
}

/// What there is, looked at once.
struct Here {
    machine: Machine,
    settings: Settings,
    places: Places,
    sums: Sums,
}

impl Here {
    fn look() -> Result<Self> {
        let machine = Machine::here()?;
        let settings = Settings::find(&machine.home)?;
        let places = Places::here(&machine.home, &settings);
        let sums = Sums::read(&places.sums())?;
        if let Some(p) = sums.of_another(&places.lsp_file()) {
            bail!(
                "{} is a copy: what it lists was set up for the Theseus whose folder has {}. Run this for that one (THESEUS_STATE_DIR), \
                 or take the copy away",
                places.sums().display(),
                p.display()
            );
        }
        Ok(Self {
            machine,
            settings,
            places,
            sums,
        })
    }

    fn short(&self, p: &Path) -> String {
        self.machine.short(p)
    }
}

async fn run(a: Args) -> Result<i32> {
    allowed()?;
    let here = Here::look()?;
    if a.remove {
        return away::remove(&here, &a);
    }
    let theirs = |p: &Path| here.sums.whose(p) == Whose::Theirs;
    if theirs(&here.places.hub_file()) || theirs(&here.places.hub_unit()) {
        return by_hand(&here, &a);
    }
    setup(&here, &a, a.who()).await
}

/// The hub's unit, as the setup makes it.
fn hub_unit(p: &Places) -> Own {
    Own {
        name: HUB_UNIT.into(),
        file: p.hub_unit(),
        drop_ins: Vec::new(),
    }
}

/// A hub a person made: said, and left alone.
fn by_hand(here: &Here, a: &Args) -> Result<i32> {
    let p = &here.places;
    if a.json {
        let does = format!(
            "the language servers were set up by hand ({}): this command changes nothing of them",
            here.short(&p.hub_file())
        );
        let step = steps::Step::new("by-hand", does, steps::State::Done);
        return steps::print(&steps::plan(a.command(), vec![step], &[]), true);
    }
    println!(
        "The language servers here were set up by hand, so this command changes nothing of them."
    );
    let Ok(text) = std::fs::read_to_string(p.hub_file()) else {
        println!("  {}: their service", here.short(&p.hub_unit()));
        return Ok(0);
    };
    let said = hub_file::said(&here.machine, &text)
        .with_context(|| format!("{}, which was made by hand", p.hub_file().display()))?;
    let folders: Vec<String> = said.folders.iter().map(|f| here.short(f)).collect();
    let names: Vec<&str> = said.languages.iter().map(|(n, _)| n.as_str()).collect();
    println!(
        "  {}: {} for the projects in {}",
        here.short(&p.hub_file()),
        names.join(", "),
        folders.join(", ")
    );
    for (name, program) in said.languages.iter().filter(|(_, p)| !machine::runs(p)) {
        println!("  {name}: its server, {}, is not there", program.display());
    }
    Ok(0)
}

/// `[lsp]` for Theseus, as a person would write it in its settings.
fn lsp_text(p: &Places) -> String {
    let hub = toml::Value::String(p.hub_socket().display().to_string());
    format!("[lsp]\nenabled = true\nhub = {hub}\n")
}

/// Everything a run would do, before it does anything.
struct Plan {
    folders: Vec<PathBuf>,
    /// The servers that go in the file.
    servers: Vec<Server>,
    /// The languages that have an always-on server for Theseus's own code, those that get one now last.
    own_code: Vec<&'static str>,
    /// Those that get one now, by the person's own yes.
    new_code: Vec<&'static str>,
    /// A checkout of Theseus, and the languages it could have one for, where nobody could be asked.
    offered: Option<(PathBuf, Vec<&'static str>)>,
    /// The toolchain an always-on server for Theseus's Rust needs first, and the command that gets it.
    lacks: Option<(String, String)>,
    /// The setup's units here as they were looked at, the hub's first.
    units: Vec<(Own, Unit)>,
    /// Those of them that ran, as the setup made them.
    run: Vec<String>,
    /// The files that make the hub's unit the person's: then it is neither started nor stopped.
    theirs: Vec<PathBuf>,
    wants: Vec<Want>,
    /// Each of the setup's places as it was looked at.
    looked: Vec<Looked>,
    /// What of Theseus's own the settings, which are the person's now, do not hide.
    seen: Vec<PathBuf>,
    /// What a person has to do, or to know.
    notes: Vec<String>,
}

async fn setup(here: &Here, a: &Args, who: Answers) -> Result<i32> {
    let manager = Manager::here(&here.places.runtime)?;
    let before = std::fs::read_to_string(here.places.hub_file()).ok();
    let mut servers = here.machine.servers();
    if let Some(b) = &before {
        // One that is in use stays, though this shell does not find it: an environment that is not active, another PATH.
        hub_file::keep(&here.machine, b, &mut servers)?;
    }
    if who == Answers::Person {
        println!("Language servers let Theseus ask real questions about your code: who uses this, what does this edit break.\n");
        println!("On this machine");
        print!("{}", table(here, &servers));
    }
    let none = before.is_none() && servers.iter().all(|s| s.at.is_none());
    let folders = match none {
        true => None,
        false => folders(here, a, before.as_deref(), who)?,
    };
    let Some(folders) = folders else {
        return nothing_yet(here, a, who, &servers, none);
    };
    let hub = manager.unit(HUB_UNIT)?;
    if hub.file.is_some()
        && here.sums.whose(&here.places.hub_unit()) == Whose::Nobody
        && !hub.theirs(&here.sums, &hub_unit(&here.places)).is_empty()
    {
        bail!("there is a service {HUB_UNIT} already, from {}: it is not this command's, and one of that name would take its place", hub.file.unwrap_or_default().display());
    }
    let own = own_code(here, &folders, &servers, who);
    let mut plan = plan(here, folders, servers, own)?;
    let all = std::iter::once(hub_unit(&here.places))
        .chain(own_code::units(&here.places, &plan.own_code));
    plan.units = all
        .map(|o| Ok((o.clone(), manager.unit(&o.name)?)))
        .collect::<Result<_>>()?;
    plan.theirs = hub.theirs(&here.sums, &hub_unit(&here.places));
    let ours = |(o, u): &&(Own, Unit)| u.active && u.theirs(&here.sums, o).is_empty();
    plan.run = plan
        .units
        .iter()
        .filter(ours)
        .map(|(o, _)| o.name.clone())
        .collect();
    let broker = &here.places.broker;
    if !hub.active && matches!(here.sums.whose(broker), Whose::Changed | Whose::Theirs) {
        return another_program(here, a, who, &plan.servers);
    }
    let restarts = manager.unit(THESEUS_UNIT)?.active;
    let shown = steps::of_setup(here, a, &plan, restarts);
    match who {
        Answers::Nobody => {
            steps::print(&shown, a.json)?;
            return Ok(if a.plan || !shown.has_to_do() {
                0
            } else {
                NOTHING
            });
        }
        Answers::Plan => steps::same(&shown, a.apply.as_deref())?,
        Answers::Person => {}
    }
    if plan.wants.is_empty() {
        println!("\nEverything is set up as it would be now: nothing to change.");
        print!("{}", inset("  ", &plan.notes.join("\n")));
        let off = plan.off();
        if !off.is_empty() {
            println!(
                "  Not running: {0}. To start: systemctl --user enable --now {0}",
                off.join(" ")
            );
        }
        say_toolchain(&plan);
        return Ok(0);
    }
    if who == Answers::Person {
        show(here, &plan, before.as_deref());
        if !agreed(here, &plan, who) {
            println!("Nothing was written.");
            return Ok(0);
        }
    } else {
        say_changes(here, &plan, before.as_deref());
    }
    write(here, &manager, &plan).await?;
    if plan.theirs.is_empty() {
        println!(
            "Written. The service {} runs.",
            HUB_UNIT.trim_end_matches(".service")
        );
    } else {
        println!("Written. The service is as you changed it, and yours to start again: systemctl --user restart {HUB_UNIT}");
    }
    if plan.theirs.is_empty() || hub.active {
        prove(here, &plan).await;
    }
    theseus_next(here, &manager, &plan, who)?;
    Ok(0)
}

/// A program that is not the setup's stands where its services run theirs from: it would be what they start.
fn another_program(here: &Here, a: &Args, who: Answers, servers: &[Server]) -> Result<i32> {
    let shown = steps::of_another_program(here, a, servers);
    if who == Answers::Plan {
        steps::same(&shown, a.apply.as_deref())?;
    }
    steps::print(&shown, a.json)?;
    if who == Answers::Person {
        println!("Nothing was written.");
    }
    Ok(if a.plan { 0 } else { NOTHING })
}

/// There is no server to set up with, or no folder: what is the person's to do first.
fn nothing_yet(here: &Here, a: &Args, who: Answers, servers: &[Server], none: bool) -> Result<i32> {
    if who == Answers::Person {
        println!("\n{}", match none {
            true => "There is nothing to set up yet: get the server of a language you write, then run this again.",
            false => "No folder with projects was named or found. Name one: theseus lsp setup --folder DIR",
        });
        return Ok(NOTHING);
    }
    let shown = steps::of_nothing(here, a, servers, !none);
    if who == Answers::Plan {
        steps::same(&shown, a.apply.as_deref())?;
    }
    steps::print(&shown, a.json)?;
    Ok(if a.plan { 0 } else { NOTHING })
}

/// The three servers, found or not, and how to get each that is not.
fn table(here: &Here, servers: &[Server]) -> String {
    let mut out = String::new();
    for s in servers {
        let at = match &s.at {
            Some(p) => here.short(p),
            None => format!("not found.  To get it:  {}", s.get),
        };
        out.push_str(&format!("  {:<11} {:<14} {at}\n", s.language, s.program));
        if let Some(n) = &s.note {
            out.push_str(&format!("{:28}{n}\n", ""));
            if s.at.is_some() {
                out.push_str(&format!("{:28}{}\n", "", s.get));
            }
        }
    }
    out
}

/// The folders to serve: the ones that were named, those the file has, or the person's answer. None: there is none yet.
fn folders(
    here: &Here,
    a: &Args,
    before: Option<&str>,
    who: Answers,
) -> Result<Option<Vec<PathBuf>>> {
    let m = &here.machine;
    let read = |s: &str| -> Result<PathBuf> {
        let p = place::under(&m.home, s.trim());
        let p = match p.is_absolute() {
            true => p,
            false => std::env::current_dir()?.join(p),
        };
        if !p.is_dir() {
            bail!("{} is not a folder", p.display());
        }
        if let Some(why) = unfit(here, &p) {
            bail!("{why}");
        }
        // As it was named, a link kept; but not by a way that leads up.
        let up = p.components().any(|c| c == std::path::Component::ParentDir);
        Ok(if up { p.canonicalize()? } else { p })
    };
    if !a.folders.is_empty() {
        return a
            .folders
            .iter()
            .map(|f| read(f))
            .collect::<Result<_>>()
            .map(Some);
    }
    if let Some(b) = before {
        let has = hub_file::said(m, b)?.folders;
        if let Some(why) = has.iter().find_map(|f| unfit(here, f)) {
            bail!("a folder in {}: {why}", m.short(&here.places.hub_file()));
        }
        return Ok(Some(has));
    }
    let mut usual: Vec<PathBuf> = here
        .settings
        .projects
        .iter()
        .filter(|p| p.is_dir())
        .cloned()
        .collect();
    if usual.is_empty() {
        usual = m.usual_folders();
    }
    usual.retain(|p| unfit(here, p).is_none());
    let said = usual
        .iter()
        .map(|p| m.short(p))
        .collect::<Vec<_>>()
        .join(", ");
    let question = match usual.is_empty() {
        true => "\nWhich folders hold your projects? Only projects in them get a server. (Several: with commas between.)".to_string(),
        false => format!("\nWhich folders hold your projects? Only projects in them get a server. [{said}]"),
    };
    let answer = who.line(&question).filter(|a| !a.is_empty());
    let named = match &answer {
        Some(a) => a.split(',').map(read).collect::<Result<Vec<_>>>()?,
        None => usual,
    };
    Ok(Some(named).filter(|n| !n.is_empty()))
}

/// Why no project in `folder` can have a server, or none ([`crate::hub::never_serves`]).
fn unfit(here: &Here, folder: &Path) -> Option<String> {
    let own = here.settings.elsewhere(&here.places.home);
    crate::hub::never_serves(&here.places.home, &own, folder)
}

/// The always-on servers for Theseus's own code, by language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct OwnCode {
    /// Those that are there from before.
    has: Vec<&'static str>,
    /// Those the person said yes to now.
    new: Vec<&'static str>,
    /// What its Rust server needs first: the toolchain, and the command that gets it.
    lacks: Option<(String, String)>,
    /// The checkout, and those it could have: whether it gets them is the person's own to say, at their terminal.
    offered: Option<(PathBuf, Vec<&'static str>)>,
}

/// What is there from before stays. Where a checkout of Theseus is in the folders, no service of the person's own serves one, and a
/// server for one of its languages has none yet, they are asked. Nobody else says it for them.
fn own_code(here: &Here, folders: &[PathBuf], servers: &[Server], who: Answers) -> OwnCode {
    let mut out = OwnCode {
        has: own_code::listed(&here.places, &here.sums),
        ..OwnCode::default()
    };
    let mut could = own_code::could(&here.places, &here.sums, servers);
    // With an [lsp] of the person's own, Theseus reads none of the setup's lines: they would run and not be asked.
    let own = here.settings.lsp.is_some()
        || !matches!(
            here.sums.whose(&here.places.lsp_file()),
            Whose::Nobody | Whose::Ours
        );
    if could.is_empty() || own || other_service(here).is_some() {
        return out;
    }
    let Some(c) = own_code::checkout(folders) else {
        return out;
    };
    if could.contains(&"rust") {
        out.lacks = own_code::lacks_toolchain(&here.machine, &c);
        could.retain(|k| *k != "rust" || out.lacks.is_none());
    }
    if could.is_empty() {
        return out;
    }
    if who != Answers::Person {
        out.offered = Some((c, could));
    } else if who.yes(&own_code::question(&here.machine, &c, &could)) {
        out.new = could;
    }
    out
}

fn plan(here: &Here, folders: Vec<PathBuf>, servers: Vec<Server>, own: OwnCode) -> Result<Plan> {
    let p = &here.places;
    let mut plan = Plan {
        folders,
        servers,
        own_code: own.has.iter().chain(&own.new).copied().collect(),
        new_code: own.new,
        offered: own.offered,
        lacks: own.lacks,
        units: Vec::new(),
        run: Vec::new(),
        theirs: Vec::new(),
        wants: Vec::new(),
        looked: vec![here.sums.look(&p.sums())],
        seen: Vec::new(),
        notes: Vec::new(),
    };
    // The program first: what follows names it.
    let me = std::env::current_exe().context("this program")?;
    let me = std::fs::read(&me).with_context(|| me.display().to_string())?;
    plan.want(here, p.broker.clone(), me, 0o755, |old| {
        // The version is what counts: another build of the same one is no change.
        version_of(&p.broker).is_some_and(|v| v >= own_version()) && !old.is_empty()
    });
    match here.sums.whose(&p.hub_file()) {
        Whose::Changed => plan.lacks(here)?,
        _ => plan.hub(here)?,
    }
    plan.want(here, p.hub_unit(), UNIT_TEXT.into(), 0o644, |_| false);
    let mut lines = lsp_text(p);
    let hidden = here.settings.elsewhere(&p.home);
    let (files, servers) =
        own_code::wants(&here.machine, p, &plan.own_code, &plan.servers, &hidden);
    for w in files {
        plan.want(here, w.path, w.bytes, w.mode, |_| false);
    }
    lines.push_str(&servers);
    match &here.settings.lsp {
        None => {
            let head = "# Where Theseus finds the language servers. Written by `theseus lsp setup`; read only while Theseus's own\n\
                        # settings have no [lsp].\n";
            let text = format!("{head}{lines}");
            plan.want(here, p.lsp_file(), text.into(), 0o600, |_| false);
        }
        Some(l) if here.settings.asks(&p.home, &p.hub_socket()) && (plan.own_code.is_empty() || l.contains_key("servers")) => {}
        Some(_) => plan.notes.push(format!(
            "Theseus's settings, {}, have an [lsp] of their own that does not say all of this. For Theseus to use it, these lines go there:\n{}",
            here.settings.file.clone().unwrap_or_default().display(),
            inset("    ", &lines)
        )),
    }
    Ok(plan)
}

impl Plan {
    /// `bytes` at `path`, unless it is there already, is good enough as it is, or is not the setup's to write.
    fn want(
        &mut self,
        here: &Here,
        path: PathBuf,
        bytes: Vec<u8>,
        mode: u32,
        good: impl Fn(&[u8]) -> bool,
    ) {
        let looked = here.sums.look(&path);
        let whose = looked.whose;
        self.looked.push(looked);
        match whose {
            Whose::Nobody => {}
            Whose::Ours => {
                let old = std::fs::read(&path).unwrap_or_default();
                if old == bytes || good(&old) {
                    return;
                }
            }
            Whose::Changed | Whose::Theirs => {
                let old = std::fs::read(&path).unwrap_or_default();
                // Not run to ask its version: it is not known to be what this command wrote.
                if old != bytes {
                    self.notes.push(format!(
                        "{} is not as this command writes it, so it stays as it is.",
                        here.short(&path)
                    ));
                }
                return;
            }
        }
        self.wants.push(Want { path, bytes, mode });
    }

    /// The hub's settings, as the hub itself reads them.
    fn hub(&mut self, here: &Here) -> Result<()> {
        let text = hub_file::text(
            &here.machine,
            &self.folders,
            &here.settings.elsewhere(&here.places.home),
            &self.servers,
        );
        let vars = machine::variables(&here.places.home, &here.places.runtime);
        crate::hub::HubConfig::parse(&text, &|n| vars.get(n).cloned())
            .context("the settings that would be written are not ones the hub takes")?;
        self.want(here, here.places.hub_file(), text.into(), 0o600, |_| false);
        Ok(())
    }

    /// The person changed the hub's settings: what was found since and is not in them is said, to put in.
    fn lacks(&mut self, here: &Here) -> Result<()> {
        let file = here.places.hub_file();
        self.looked.push(here.sums.look(&file));
        let said = hub_file::said(&here.machine, &std::fs::read_to_string(&file)?)?;
        let memory = here.machine.memory();
        let missing: Vec<PathBuf> = (here.settings.elsewhere(&here.places.home).into_iter())
            .filter(|e| !said.never.contains(e))
            .collect();
        if !missing.is_empty() {
            self.seen.clone_from(&missing);
            self.notes.push(format!(
                "You changed {}, so it stays as it is, and it does not hide Theseus's own files from the servers. This line at its beginning does, in place of the `never` it may have:\n{}",
                here.short(&file),
                inset("    ", &hub_file::never(&here.machine, &[said.never.clone(), missing].concat()))
            ));
        }
        for s in &self.servers {
            let has = said.languages.iter().any(|(n, _)| n == s.key);
            let Some(lines) = (!has)
                .then(|| hub_file::language(&here.machine, s, memory))
                .flatten()
            else {
                continue;
            };
            self.notes.push(format!(
                "You changed {}, so it stays as it is. For {}, these lines at its end:\n{}",
                here.short(&file),
                s.language,
                inset("    ", &lines)
            ));
        }
        if said.folders != self.folders {
            self.notes.push(format!(
                "You changed {}, so it stays as it is: the folders are its line `serves`.",
                here.short(&file)
            ));
        }
        Ok(())
    }

    /// The setup's units that are off and that this run would not start: stopped by the person, or never started by a run that was cut
    /// off. Starting them is the person's.
    fn off(&self) -> Vec<&str> {
        let new = |n: &str| match n {
            HUB_UNIT => true,
            own_code::TIMER => !self.new_code.is_empty(),
            n => self
                .new_code
                .iter()
                .any(|k| own_code::unit_of(k).is_some_and(|u| u == n)),
        };
        let all = self
            .units
            .iter()
            .filter(|(_, u)| u.is_off())
            .map(|(o, _)| o.name.as_str());
        // The clone's mover is the timer's to start.
        all.filter(|n| *n != own_code::MOVES && (self.wants.is_empty() || !new(n)))
            .collect()
    }

    fn writes(&self, p: &Path) -> Option<&Want> {
        self.wants.iter().find(|w| w.path == p)
    }
}

fn own_version() -> Vec<u32> {
    numbers(crate::VERSION)
}

fn numbers(v: &str) -> Vec<u32> {
    v.split('.').filter_map(|n| n.parse().ok()).collect()
}

/// The version of the broker at `p`, asked of itself: only ever a file that is as this setup wrote it.
fn version_of(p: &Path) -> Option<Vec<u32>> {
    let out = std::process::Command::new(p)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    said.strip_prefix("theseus-lspd ").map(numbers)
}

/// What will be set up.
fn show(here: &Here, plan: &Plan, before: Option<&str>) {
    let m = &here.machine;
    let p = &here.places;
    println!("\nThis is what will be set up");
    let folders: Vec<String> = plan.folders.iter().map(|f| leading(m, f)).collect();
    println!("  Folders     {}", folders.join(", "));
    println!(
        "  Memory      {} at most for all of the projects' servers together (this machine has {}); one that nobody asks for 30 minutes stops",
        gb(m.memory().budget),
        gb(m.memory_mib)
    );
    if !plan.own_code.is_empty() {
        println!(
            "              and for Theseus's own code, always on: up to {}",
            own_code::costs(m, &plan.own_code)
        );
    }
    if m.memory_mib < 4000 {
        println!("              That is little: a Rust project of any size will not fit.");
    }
    println!("  Access      a server runs as you, not as root. It reads your projects and the packages they use; your keys");
    let own = match plan.seen.is_empty() {
        true => format!(
            "and Theseus's own files ({}) are hidden from it",
            m.short(&here.settings.state)
        ),
        false => {
            "are hidden from it; Theseus's own files are not, until the line below is in".into()
        }
    };
    println!("              (~/.ssh, ~/.gnupg, ~/.aws and the like) {own}");
    let what = [
        (p.hub_file(), "the settings: folders, memory, languages"),
        (p.hub_unit(), "the service"),
        (p.broker.clone(), "the program it runs, from this Theseus"),
        (p.lsp_file(), "where Theseus finds it"),
    ];
    let more = own_code::places(p);
    let more = more.iter().map(|f| (f.clone(), "for Theseus's own code"));
    let what: Vec<(PathBuf, &str)> = what.into_iter().chain(more).collect();
    let mut lead = "  Written     ";
    for (at, for_what) in what.iter().filter(|(at, _)| plan.writes(at).is_some()) {
        println!("{lead}{:<52} {for_what}", m.short(at));
        lead = "              ";
    }
    println!(
        "{lead}{:<52} what this wrote, so that it changes and removes only that",
        m.short(&p.sums())
    );
    say_changes(here, plan, before);
    say_toolchain(plan);
    for n in &plan.notes {
        println!("  {n}");
    }
}

/// What Theseus's own Rust waits for.
fn say_toolchain(plan: &Plan) {
    if let Some((channel, get)) = &plan.lacks {
        println!("  Theseus's own Rust code can have a server of its own once its toolchain, {channel}, is here. To get it: {get}");
    }
}

/// `folder` as a person reads it, with where it leads when that is somewhere else.
fn leading(m: &Machine, folder: &Path) -> String {
    match folder.canonicalize() {
        Ok(at) if at != folder => format!("{} (which is {})", m.short(folder), m.short(&at)),
        _ => m.short(folder),
    }
}

/// What changes in the settings that are there already.
fn say_changes(here: &Here, plan: &Plan, before: Option<&str>) {
    let file = here.places.hub_file();
    if let (Some(old), Some(new)) = (before, plan.writes(&file)) {
        println!("  Changed in {}:", here.short(&file));
        print!("{}", changes(old, &String::from_utf8_lossy(&new.bytes)));
    }
}

/// The person's yes to what was shown; `s` shows the files first.
fn agreed(here: &Here, plan: &Plan, who: Answers) -> bool {
    loop {
        let a = who.line("Write these and start the service? [y/N, or s to see the files]");
        match a.as_deref() {
            Some("s" | "S") => {
                for w in plan.wants.iter().filter(|w| w.path != here.places.broker) {
                    println!("---- {}", w.path.display());
                    print!("{}", String::from_utf8_lossy(&w.bytes));
                }
            }
            a => return a.is_some_and(is_yes),
        }
    }
}

/// Write it all and start the service, or put everything back.
async fn write(here: &Here, manager: &Manager, plan: &Plan) -> Result<()> {
    let mut change = Change::begin(&here.places.lock(), &here.places.sums(), &plan.looked)?;
    for (own, unit) in &plan.units {
        if manager.unit(&own.name)? != *unit {
            bail!(
                "{} was changed meanwhile: nothing was done. Run it again",
                own.name
            );
        }
    }
    // First, since it takes longest and the services need it. It stays whatever comes after: the next run uses it.
    if !plan.new_code.is_empty() && own_code::clone_it(&here.places)? {
        println!(
            "Cloned to {}.",
            here.short(&own_code::clone_at(&here.places))
        );
    }
    let mut moves = Moves::new(manager);
    let done = async {
        for w in &plan.wants {
            change.write(w)?;
        }
        manager.call(&["daemon-reload"])?;
        start(here, plan, change.sums(), manager, &mut moves).await
    }
    .await;
    let Err(e) = done else { return Ok(()) };
    let words = match moves.any() {
        true => manager.last_words(HUB_UNIT),
        false => String::new(),
    };
    let e = match words.is_empty() {
        true => e,
        false => e.context(format!("the service's last words: {words}")),
    };
    Err(put_back(e, manager, change, &moves, "it was not set up"))
}

/// Start what is new, and start again what changed and has no other way to see it. Each unit is looked at just before: one that a file of
/// somebody else's changes is not started, and this run is undone. `sums`: the list, with what was just written.
async fn start(
    here: &Here,
    plan: &Plan,
    sums: &Sums,
    manager: &Manager,
    moves: &mut Moves<'_>,
) -> Result<()> {
    let p = &here.places;
    let still_ours = |own: &Own| -> Result<()> {
        let theirs = manager.unit(&own.name)?.theirs(sums, own);
        if let Some(f) = theirs.first() {
            bail!(
                "{} is changed by {}, so it is not started: move that away, or do without",
                own.name,
                here.short(f)
            );
        }
        Ok(())
    };
    let written = |files: &[PathBuf]| {
        match files.iter().find(|f| sums.whose(f) != Whose::Ours) {
        Some(f) => bail!(
            "{} is not as this command writes it, so nothing is started from it: move it away first",
            here.short(f)
        ),
        None => Ok(()),
    }
    };
    let active = plan.units.first().is_some_and(|(_, u)| u.active);
    if plan.theirs.is_empty() {
        if !active {
            written(std::slice::from_ref(&p.broker))?;
        }
        still_ours(&hub_unit(p))?;
        moves.call(&["enable"], HUB_UNIT)?;
    }
    // A hub that runs reads its settings again and takes over its new program by itself; its unit is read at a start alone.
    match (
        plan.theirs.is_empty(),
        active && plan.writes(&p.hub_unit()).is_none(),
    ) {
        (_, true) => hub_has_read(here, plan).await?,
        (false, _) => {}
        (true, false) => {
            moves.call(&[if active { "restart" } else { "start" }], HUB_UNIT)?;
            proof::hub_up(&p.hub_socket()).await?;
        }
    }
    // One that runs is started again where its files changed; one the person stopped or changed stays as it is.
    let again = |key: &str| {
        let goes = own_code::unit_of(key).is_some_and(|u| plan.run.contains(&u));
        let mut files = own_code::files_of(p, key).into_iter();
        goes && files.any(|f| plan.writes(&f).is_some())
    };
    // rust-analyzer runs what is in the clone: it has to be main as it is, and the mover, which says no to anything else, has the word.
    if plan
        .own_code
        .iter()
        .any(|k| plan.new_code.contains(k) || again(k))
    {
        written(&[own_code::script(p), p.broker.clone()])?;
        for mover in own_code::units(p, &plan.own_code).iter().take(2) {
            still_ours(mover)?;
        }
        moves.call(&["start"], own_code::MOVES).with_context(|| {
            format!(
                "{} could not be brought to its main: there is an edit, a file or a commit of yours in it, or no network. Move it away, and it is \
                 cloned anew (journalctl --user -u {} has the reason)",
                here.short(&own_code::clone_at(p)),
                own_code::MOVES
            )
        })?;
    }
    if !plan.new_code.is_empty() {
        moves.call(&["enable", "--now"], own_code::TIMER)?;
        println!("The always-on servers for Theseus's own code are reading it: ready in a minute or two.");
    }
    for key in &plan.own_code {
        let Some(own) = own_code::unit(p, key) else {
            continue;
        };
        if plan.new_code.contains(key) {
            written(&own_code::files_of(p, key))?;
            still_ours(&own)?;
            moves.call(&["enable"], &own.name)?;
            moves.call(&["restart"], &own.name)?;
        } else if again(key) {
            still_ours(&own)?;
            moves.call(&["restart"], &own.name)?;
        }
    }
    Ok(())
}

/// Everything as it was before a run that failed with `e`: what it started is off, its files are as they were, and what ran runs.
fn put_back(
    e: anyhow::Error,
    manager: &Manager,
    change: Change,
    moves: &Moves<'_>,
    what: &str,
) -> anyhow::Error {
    let mut left = moves.stop_new();
    left.extend(change.undo());
    left.extend(
        manager
            .call(&["daemon-reload"])
            .err()
            .map(|e| format!("{e:#}")),
    );
    left.extend(moves.start_old());
    match left.is_empty() {
        true => e.context(format!("{what}, and everything is as it was before")),
        false => e.context(format!(
            "{what}, and not everything could be put back: {}",
            left.join("; ")
        )),
    }
}

/// Until the hub that runs has read its settings again, when they were written: at its next look.
async fn hub_has_read(here: &Here, plan: &Plan) -> Result<()> {
    let file = here.places.hub_file();
    if plan.writes(&file).is_none() {
        return Ok(());
    }
    println!("The service reads its settings again within half a minute...");
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let written = time(&file);
    let said = theseus_lsp::known::file_beside(&here.places.hub_socket());
    for _ in 0..900 {
        if time(&said) >= written {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    bail!("the service did not read its new settings in a minute and a half")
}

/// One question, as Theseus will ask it. What comes of it is said, and changes nothing.
async fn prove(here: &Here, plan: &Plan) {
    if !plan.seen.is_empty() {
        println!("Nothing was asked: first its settings have to hide Theseus's own files (above).");
        return;
    }
    // The memory is shared out: a server for this question could take the place of one that Theseus is using.
    let Some(warm) = proof::warm(&here.places.hub_socket()).await else {
        println!("Nothing was asked: the service did not say which servers run.");
        return;
    };
    if !warm.is_empty() {
        println!(
            "Nothing was asked, so that no server that runs is stopped for it. They go on: {}.",
            warm.join(", ")
        );
        return;
    }
    let keys: Vec<String> = (plan.servers.iter().filter(|s| s.at.is_some()))
        .map(|s| s.key.to_string())
        .collect();
    let of = |k: &str| plan.servers.iter().find(|s| s.key == k);
    let targets = proof::targets(&here.places.home, &plan.folders, &keys);
    let mut refused = Vec::new();
    for t in &targets {
        println!(
            "Asking about {} (the first answer may take a minute)...",
            here.short(&t.root)
        );
        match proof::ask(&here.places.hub_socket(), t).await {
            Ok(said) => {
                let program = of(&t.language.name).map_or("the server", |s| s.program);
                println!("{program} answered: {said}");
                return;
            }
            Err(proof::No::Refused(why)) => refused.push(why),
            Err(proof::No::Failed(e)) => {
                println!("It was not answered: {e:#}");
                println!("Everything is set up; Theseus will say the same of that project until this is mended.");
                return;
            }
        }
    }
    for why in &refused {
        println!("  {why}");
    }
    let names: Vec<&str> = keys.iter().filter_map(|k| Some(of(k)?.language)).collect();
    println!(
        "Nothing was asked: I found no {} project in the folders that it can serve. One gets its server at its first question.",
        names.join(" or ")
    );
}

/// When Theseus will use it.
fn theseus_next(here: &Here, manager: &Manager, plan: &Plan, who: Answers) -> Result<()> {
    let restart = format!("systemctl --user restart {THESEUS_UNIT}");
    let running = manager.unit(THESEUS_UNIT)?.active;
    match (plan.writes(&here.places.lsp_file()).is_some(), running) {
        (false, _) => {}
        (true, false) => println!("Theseus uses it from its next start."),
        (true, true) => {
            let q = "Theseus uses it from its next start. Restart it now? An answer in progress is taken up again. [y/N]";
            if who.yes(q) {
                manager.call(&["restart", THESEUS_UNIT])?;
                println!("Restarted.");
            } else {
                println!("Theseus uses it from its next start. That is yours to do: {restart}");
            }
        }
    }
    println!(
        "`theseus health` shows the servers. `theseus lsp setup --remove` takes all of this away."
    );
    Ok(())
}

/// A service's settings in `~/.config/theseus-lsp` that the person made by hand.
fn other_service(here: &Here) -> Option<PathBuf> {
    let all = std::fs::read_dir(&here.places.config).ok()?;
    all.flatten().map(|e| e.path()).find(|f| {
        let toml = f.extension().is_some_and(|x| x == "toml");
        toml && *f != here.places.hub_file() && here.sums.whose(f) != Whose::Ours
    })
}

/// The program that was set up, replaced by this one when it is older. Nothing is asked and nothing else changes: the hub
/// takes the new one over by itself when it holds no server.
fn update() -> Result<i32> {
    allowed()?;
    let here = Here::look()?;
    let at = here.places.broker.clone();
    let none =
        "The language servers' program was not set up by `theseus lsp setup`: nothing to update.";
    if here.sums.whose(&at) != Whose::Ours {
        println!("{none}");
        return Ok(0);
    }
    // Under the lock, so that of two Theseuses the older never comes last.
    let mut change = Change::begin(&here.places.lock(), &here.places.sums(), &[])?;
    if change.sums().whose(&at) != Whose::Ours {
        println!("{none}");
        return Ok(0);
    }
    let has = version_of(&at).unwrap_or_default();
    if has >= own_version() {
        println!(
            "The language servers' program is up to date ({}).",
            crate::VERSION
        );
        return Ok(0);
    }
    let me = std::env::current_exe().context("this program")?;
    let want = Want {
        path: at,
        bytes: std::fs::read(&me).with_context(|| me.display().to_string())?,
        mode: 0o755,
    };
    if let Err(e) = change.write(&want) {
        for l in change.undo() {
            eprintln!("{l}");
        }
        return Err(e);
    }
    println!(
        "The language servers' program is {} now. Servers that are warm stay; the hub goes on with the new one when none runs.",
        crate::VERSION
    );
    Ok(0)
}

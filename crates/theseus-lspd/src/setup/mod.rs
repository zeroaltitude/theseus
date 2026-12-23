//! `theseus lsp setup` (issue 161), which is this program's `setup`: a person's own machine gets language servers with one
//! command, and is rid of them with the same one.
//!
//! 1. **Refused** as root and inside a Theseus job, before anything is looked at. A hub that was **made by hand** is
//!    recognised from its files alone, and nothing is offered.
//! 2. **Looked for** ([`machine`]): the servers a person has, their project folders, the memory. Nothing is run.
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
//! `remove` takes away what the list has; `update` replaces the program when this one's version is newer, and asks nothing.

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

use files::{Change, Sums, Want, Whose};
use machine::{gb, Machine, Server};
use place::{Places, Settings, HUB_UNIT, THESEUS_UNIT};
use talk::{changes, inset, is_yes, Answers};
use units::Manager;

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
            "--folder" => a
                .folders
                .push(given.next().context("--folder needs a folder")?.clone()),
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
        Some("update") => update(),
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
        return remove(&here, &a);
    }
    let theirs = |p: &Path| here.sums.whose(p) == Whose::Theirs;
    if theirs(&here.places.hub_file()) || theirs(&here.places.hub_unit()) {
        return by_hand(&here, &a);
    }
    setup(&here, &a, a.who()).await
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
    let text = std::fs::read_to_string(p.hub_file()).unwrap_or_default();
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
    if !here.settings.asks(&p.home, &p.hub_socket()) && here.settings.lsp.is_none() {
        println!("Theseus's settings say nothing of them. These lines there have it use them:");
        print!("{}", inset("    ", &lsp_text(p)));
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
    /// The always-on servers for Theseus's own code too.
    own_code: bool,
    /// A checkout of Theseus they could be for, where nobody could be asked.
    offered: Option<PathBuf>,
    wants: Vec<Want>,
    /// Each of the setup's places as it was looked at.
    looked: Vec<(PathBuf, Whose)>,
    /// What a person has to do, or to know.
    notes: Vec<String>,
}

async fn setup(here: &Here, a: &Args, who: Answers) -> Result<i32> {
    let manager = Manager::here(&here.places.runtime)?;
    let servers = here.machine.servers();
    let before = std::fs::read_to_string(here.places.hub_file()).ok();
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
    let own = own_code(here, &folders, who)?;
    let mut plan = plan(here, folders, servers, own)?;
    let unit = manager.unit(HUB_UNIT)?;
    let restarts = manager.unit(THESEUS_UNIT)?.active;
    let shown = steps::of_setup(here, a, &plan, &unit, restarts);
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
        if !unit.active {
            println!("  The service does not run. To start it: systemctl --user start {HUB_UNIT}");
        }
        return Ok(0);
    }
    if who == Answers::Person {
        show(here, &plan, before.as_deref());
        if !agreed(here, &plan, who) {
            println!("Nothing was written.");
            return Ok(0);
        }
    }
    leave_out_old_node(here, &mut plan)?;
    write(here, &manager, &plan).await?;
    println!(
        "Written. The service {} runs.",
        HUB_UNIT.trim_end_matches(".service")
    );
    prove(here, &plan).await;
    theseus_next(here, &manager, &plan, who)?;
    Ok(0)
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
        if m.home.starts_with(&p) {
            bail!(
                "{} is too much: name the folders in it that hold your projects",
                p.display()
            );
        }
        Ok(p)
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
        return Ok(Some(hub_file::said(m, b)?.folders));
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

/// The always-on servers for Theseus's own code: part of it, or not, or a checkout there that they could be for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OwnCode {
    Yes,
    No,
    /// The checkout: whether it gets them is the person's own to say, at their terminal.
    Offered(PathBuf),
}

/// They are there from before; or a checkout of Theseus is in the folders, no service of the person's own serves one, and they
/// say yes to what it costs. Nobody else says it for them.
fn own_code(here: &Here, folders: &[PathBuf], who: Answers) -> Result<OwnCode> {
    if own_code::is_set_up(&here.places, &here.sums) {
        return Ok(OwnCode::Yes);
    }
    let named = here
        .settings
        .lsp
        .as_ref()
        .is_some_and(|l| l.contains_key("servers"));
    let found = own_code::checkout(folders).filter(|_| !named && other_service(here).is_none());
    Ok(match found {
        None => OwnCode::No,
        Some(c) if who != Answers::Person => OwnCode::Offered(c),
        Some(c) => match who.yes(&own_code::question(&here.machine, &c)) {
            true => OwnCode::Yes,
            false => OwnCode::No,
        },
    })
}

fn plan(here: &Here, folders: Vec<PathBuf>, servers: Vec<Server>, own: OwnCode) -> Result<Plan> {
    let p = &here.places;
    let mut plan = Plan {
        folders,
        servers,
        own_code: own == OwnCode::Yes,
        offered: match own {
            OwnCode::Offered(c) => Some(c),
            _ => None,
        },
        wants: Vec::new(),
        looked: Vec::new(),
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
    if plan.own_code {
        let (files, servers) = own_code::wants(&here.machine, p, &plan.servers);
        for w in files {
            plan.want(here, w.path, w.bytes, w.mode, |_| false);
        }
        lines.push_str(&servers);
    }
    match &here.settings.lsp {
        None => {
            let head = "# Where Theseus finds the language servers. Written by `theseus lsp setup`; read only while Theseus's own\n\
                        # settings have no [lsp].\n";
            let text = format!("{head}{lines}");
            plan.want(here, p.lsp_file(), text.into(), 0o600, |_| false);
        }
        Some(_) if here.settings.asks(&p.home, &p.hub_socket()) => {}
        Some(_) => plan.notes.push(format!(
            "Theseus's settings, {}, have an [lsp] of their own that does not use this. For it to, these lines go there:\n{}",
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
        let whose = here.sums.whose(&path);
        self.looked.push((path.clone(), whose));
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
        let text = hub_file::text(&here.machine, &self.folders, &self.servers);
        let vars = machine::variables(&here.places.home, &here.places.runtime);
        crate::hub::HubConfig::parse(&text, &|n| vars.get(n).cloned())
            .context("the settings that would be written are not ones the hub takes")?;
        self.want(here, here.places.hub_file(), text.into(), 0o600, |_| false);
        Ok(())
    }

    /// The person changed the hub's settings: what was found since and is not in them is said, to put in.
    fn lacks(&mut self, here: &Here) -> Result<()> {
        let file = here.places.hub_file();
        self.looked.push((file.clone(), Whose::Changed));
        let said = hub_file::said(&here.machine, &std::fs::read_to_string(&file)?)?;
        let memory = here.machine.memory();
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
    let folders: Vec<String> = plan.folders.iter().map(|f| m.short(f)).collect();
    println!("  Folders     {}", folders.join(", "));
    println!(
        "  Memory      {} at most for all servers together (this machine has {}); one that nobody asks for 30 minutes stops",
        gb(m.memory().budget),
        gb(m.memory_mib)
    );
    if m.memory_mib < 4000 {
        println!("              That is little: a Rust project of any size will not fit.");
    }
    println!("  Access      a server runs as you, not as root. It reads your projects and the packages they use; your keys");
    println!("              (~/.ssh, ~/.gnupg, ~/.aws and the like) and Theseus's own files are hidden from it");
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
    if let (Some(old), Some(new)) = (before, plan.writes(&p.hub_file())) {
        println!("  Changed in {}:", m.short(&p.hub_file()));
        print!("{}", changes(old, &String::from_utf8_lossy(&new.bytes)));
    }
    for n in &plan.notes {
        println!("  {n}");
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

/// Now that the person said yes, their Node says how old it is; one that will not run TypeScript's server leaves that out.
fn leave_out_old_node(here: &Here, plan: &mut Plan) -> Result<()> {
    let file = here.places.hub_file();
    if plan.writes(&file).is_none() {
        return Ok(());
    }
    let old = plan
        .servers
        .iter()
        .filter(|s| s.key == "typescript" && s.at.is_some())
        .find_map(|s| machine::old_node(s.path.first()?));
    let Some(why) = old else { return Ok(()) };
    println!(
        "TypeScript is left out: {why}. Put a newer Node first on your PATH and run this again."
    );
    plan.servers.retain(|s| s.key != "typescript");
    if plan.servers.iter().all(|s| s.at.is_none()) {
        bail!("no server is left to set up: nothing was written");
    }
    plan.wants.retain(|w| w.path != file);
    plan.looked.retain(|(p, _)| *p != file);
    plan.hub(here)
}

/// Write it all and start the service, or put everything back.
async fn write(here: &Here, manager: &Manager, plan: &Plan) -> Result<()> {
    let was = manager.unit(HUB_UNIT)?;
    let mut change = Change::begin(&here.places.sums(), &plan.looked)?;
    let mut cloned = false;
    let done = async {
        for w in &plan.wants {
            change.write(w)?;
        }
        if plan.own_code {
            if let Some(mark) = own_code::clone_it(&here.places, &here.sums)? {
                cloned = true;
                change.write(&mark)?;
            }
        }
        manager.call(&["daemon-reload"])?;
        manager.call(&["enable", HUB_UNIT])?;
        // A hub that runs reads its settings again and takes over its new program by itself; its unit is read at a start alone.
        match (was.active, plan.writes(&here.places.hub_unit())) {
            (true, None) => hub_has_read(here, plan).await?,
            (on, _) => {
                manager.call(&[if on { "restart" } else { "start" }, HUB_UNIT])?;
                proof::hub_up(&here.places.hub_socket()).await?;
            }
        }
        if plan.own_code && !plan.wants.is_empty() {
            start_own_code(here, manager, plan)?;
        }
        anyhow::Ok(())
    }
    .await;
    let Err(e) = done else { return Ok(()) };
    let words = manager.last_words(HUB_UNIT);
    if !was.active {
        let _ = manager.call(&["stop", HUB_UNIT]);
    }
    if !was.enabled {
        let _ = manager.call(&["disable", HUB_UNIT]);
    }
    if plan.own_code && cloned {
        stop_own_code(here, manager);
        // Made a moment ago, by this very run.
        let _ = std::fs::remove_dir_all(own_code::clone_at(&here.places));
    }
    let left = change.undo();
    let _ = manager.call(&["daemon-reload"]);
    if was.active {
        let _ = manager.call(&["restart", HUB_UNIT]);
    }
    for l in &left {
        eprintln!("{l}");
    }
    let said = match words.is_empty() {
        true => String::new(),
        false => format!(" ({words})"),
    };
    Err(e.context(format!(
        "the service did not start{said}; everything is as it was before"
    )))
}

/// The services for Theseus's own code, those whose files were written: started, or started again.
fn start_own_code(here: &Here, manager: &Manager, plan: &Plan) -> Result<()> {
    manager.call(&["enable", "--now", own_code::TIMER])?;
    for (unit, limits) in own_code::units(&here.places)
        .iter()
        .filter(|(_, l)| !l.is_empty())
    {
        if limits.iter().any(|l| l.exists()) {
            manager.call(&["enable", unit])?;
            let changed = limits.iter().any(|l| plan.writes(l).is_some());
            manager.call(&[if changed { "restart" } else { "start" }, unit])?;
        }
    }
    println!(
        "The always-on servers for Theseus's own code are reading it: ready in a minute or two."
    );
    Ok(())
}

fn stop_own_code(here: &Here, manager: &Manager) {
    for (unit, _) in own_code::units(&here.places) {
        let _ = manager.call(&["disable", "--now", &unit]);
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
    let keys: Vec<String> = (plan.servers.iter().filter(|s| s.at.is_some()))
        .map(|s| s.key.to_string())
        .collect();
    let of = |k: &str| plan.servers.iter().find(|s| s.key == k);
    let targets = proof::targets(&here.places.home, &plan.folders, &keys);
    let mut refused = Vec::new();
    for t in &targets {
        println!(
            "Asking about {} (the first answer may take a minute)...",
            here.short(&t.file)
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
        "Nothing to ask yet: no {} project it can serve is in the folders. The first one gets its server at its first question.",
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

/// Take away what the list has, and only that.
fn remove(here: &Here, a: &Args) -> Result<i32> {
    let (p, who) = (&here.places, a.who());
    if !p.sums().exists() {
        let said = "nothing here was set up by this command, so there is nothing to take away";
        let step = steps::Step::new("remove", said, steps::State::Done);
        return steps::print(&steps::plan(a.command(), vec![step], &[]), a.json);
    }
    let manager = Manager::here(&p.runtime)?;
    let units = own_units(here);
    for u in &units {
        let theirs = not_ours(here, &manager, u)?;
        if !theirs.is_empty() {
            let files: Vec<String> = theirs.iter().map(|f| here.short(f)).collect();
            let stop = format!("systemctl --user disable --now {}", u.0);
            let step = steps::Step::yours(
                "service",
                format!("{} is not as this command set it up any more, so it is yours, and nothing is taken away: {}", u.0, files.join(", ")),
                &format!("You changed {}. Stop it yourself, then the rest can be taken away.", u.0),
                &stop,
                &format!("{} --plan", a.command()),
            );
            steps::print(&steps::plan(a.command(), vec![step], &[]), a.json)?;
            return Ok(if a.plan { 0 } else { NOTHING });
        }
    }
    let mut all = vec![p.hub_file(), p.hub_unit(), p.lsp_file(), p.broker.clone()];
    all.extend(own_code::places(p));
    let whose = |f: &PathBuf| here.sums.whose(f);
    let mut goes: Vec<&PathBuf> = all.iter().filter(|f| whose(f) == Whose::Ours).collect();
    let mut shown = vec![steps::Step::new(
        "services",
        "stop the language servers, and take their services out",
        steps::State::ToDo,
    )];
    let mut stays = |f: &Path, why: &str| {
        shown.push(steps::Step::new(
            "stays",
            format!("{} stays: {why}", here.short(f)),
            steps::State::Done,
        ));
    };
    // A service made by hand may run the same program, from the same unit.
    if let Some(s) = other_service(here) {
        let shared = [p.broker.clone(), p.units.join("theseus-lsp@.service")];
        stays(
            &p.broker,
            &format!("{} is yours and may use it", here.short(&s)),
        );
        goes.retain(|f| !shared.contains(f));
    }
    for f in all.iter().filter(|f| whose(f) == Whose::Changed) {
        stays(f, "you changed it");
    }
    let clone = own_code::clone_at(p);
    let cloned = own_code::is_set_up(p, &here.sums) && clone.exists();
    let keeps = cloned.then(|| own_code::keeps(p)).flatten();
    if let Some(why) = &keeps {
        stays(&clone, why);
    }
    let gone = goes
        .iter()
        .map(|f| f.as_path())
        .chain((cloned && keeps.is_none()).then_some(clone.as_path()));
    shown.extend(gone.map(|f| {
        steps::Step::new(
            "delete",
            format!("delete {}", here.short(f)),
            steps::State::ToDo,
        )
    }));
    let shown = steps::plan(a.command(), shown, &[]);
    match who {
        Answers::Nobody => {
            steps::print(&shown, a.json)?;
            return Ok(if a.plan { 0 } else { NOTHING });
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
    let looked: Vec<_> = all.iter().map(|f| (f.clone(), whose(f))).collect();
    let mut change = Change::begin(&p.sums(), &looked)?;
    for (unit, ..) in &units {
        manager.call(&["disable", "--now", unit])?;
    }
    for f in goes {
        change.remove(f)?;
    }
    manager.call(&["daemon-reload"])?;
    // Looked at once more, now that nothing moves it.
    if cloned && keeps.is_none() && own_code::keeps(p).is_none() {
        std::fs::remove_dir_all(&clone).with_context(|| clone.display().to_string())?;
    }
    let mut folders: Vec<PathBuf> = units
        .iter()
        .flat_map(|u| &u.2)
        .filter_map(|l| Some(l.parent()?.to_path_buf()))
        .collect();
    folders.extend(clone.parent().map(Path::to_path_buf));
    folders.extend([p.config.clone(), p.broker.with_file_name("")]);
    for f in change.finish_removal(&folders)? {
        println!(
            "  {} was written by this command too, and is not where it looks now: it stays.",
            f.display()
        );
    }
    println!("Taken away. Theseus goes on without language servers from its next start.");
    Ok(0)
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
    if here.sums.whose(&at) != Whose::Ours {
        println!("The language servers' program was not set up by `theseus lsp setup`: nothing to update.");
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
        path: at.clone(),
        bytes: std::fs::read(&me).with_context(|| me.display().to_string())?,
        mode: 0o755,
    };
    let mut change = Change::begin(&here.places.sums(), &[(at, Whose::Ours)])?;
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

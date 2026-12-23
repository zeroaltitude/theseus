//! The setup's steps, each after a yes: the key, the fork, the clone, Rust, the proof, the settings; and the way
//! back. A step says one line as it ends, and an error names what stopped it, so the next run goes on from there.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context as _, Result};
use serde_json::Value;
use theseus_core::config_change::{edit, write};
use theseus_core::rsi::join::contribute::fetch;
use theseus_core::rsi::join::contribute::github::{self, Account, SCOPE};
use theseus_core::rsi::join::git::NO_MAIN_KEY;
use theseus_core::secrets::Secret;
use theseus_core::Config;
use theseus_protocol::setup::{SetupPlan, SetupStep, StepState, Yours};

use super::machine::version_of;
use super::{
    channel, edits, fork_of, minutes, vault_of, yes, Found, Made, Proof, Setup, FIELD, ITEM,
};
use crate::init::Ask;

/// The tools the gate runs that Rust does not bring, and the releases they were tried with.
const TOOLS: &[(&str, &str)] = &[("cargo-nextest", "0.9.146"), ("cargo-deny", "0.19.0")];
/// Where rustup's own installer comes from.
const RUSTUP: &str = "https://static.rust-lang.org/rustup/dist";
/// What the proof builds, and whose tests it runs: the programs themselves, and the crates with quick tests.
const PROOF_BUILDS: &[&str] = &["theseusd", "theseus"];
const PROOF_TESTS: &[&str] = &["theseus-protocol", "theseus-store", "theseus-memory"];

/// What git says in `dir`, or none: read only, asked of that repository's own config.
pub(super) fn git_says(dir: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap_or(dir))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !text.is_empty()).then_some(text)
}

/// `cmd`, which must succeed; its own words go to the terminal.
fn must(cmd: &mut Command, what: &str) -> Result<()> {
    let s = cmd
        .stdin(Stdio::null())
        .status()
        .with_context(|| format!("{what} could not start"))?;
    match s.success() {
        true => Ok(()),
        false => bail!("{what} failed ({s}); its own lines above say why"),
    }
}

/// Where cargo's programs are, whether or not the shell's `PATH` has them yet.
fn cargo_bin() -> PathBuf {
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    home.unwrap_or_else(|| theseus_core::config::expand_home("~/.cargo"))
        .join("bin")
}

fn cargo_program(name: &str) -> String {
    let there = cargo_bin().join(name);
    match there.is_file() {
        true => there.display().to_string(),
        false => name.to_string(),
    }
}

/// `PATH` with cargo's programs first.
fn path() -> std::ffi::OsString {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let all = std::iter::once(cargo_bin()).chain(std::env::split_paths(&old));
    std::env::join_paths(all).unwrap_or(old)
}

/// What of Rust and its tools is not there.
pub(super) fn rust_lacks() -> Vec<String> {
    let mut lacks = vec![];
    let rustup = cargo_program("rustup");
    if version_of(&rustup, &["--version"]).is_none() {
        lacks.push("rustup".to_string());
    }
    let has = Command::new(&rustup)
        .args(["toolchain", "list"])
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|l| l.starts_with(channel()))
        });
    if !has {
        lacks.push(format!("the toolchain {}", channel()));
    }
    for (tool, _) in TOOLS {
        if version_of(&cargo_program(tool), &["--version"]).is_none() {
            lacks.push((*tool).to_string());
        }
    }
    lacks
}

/// Rust and its tools, what is missing of them.
pub(super) async fn rust(ask: &mut dyn Ask) -> Result<()> {
    if version_of(&cargo_program("rustup"), &["--version"]).is_none() {
        install_rustup().await?;
    }
    let mut c = Command::new(cargo_program("rustup"));
    c.args(["toolchain", "install", channel(), "--profile", "minimal"]);
    for part in ["rustfmt", "clippy", "rust-analyzer"] {
        c.args(["-c", part]);
    }
    if cfg!(target_arch = "x86_64") {
        c.args(["-t", "x86_64-unknown-linux-musl"]);
    }
    must(&mut c, "rustup toolchain install")?;
    for (tool, version) in TOOLS {
        if version_of(&cargo_program(tool), &["--version"]).is_none() {
            ask.say(&format!(
                "Building {tool} {version} from crates.io (a few minutes)."
            ));
            let mut c = Command::new(cargo_program("cargo"));
            c.arg(format!("+{}", channel()))
                .args(["install", "--locked", "--version", version, tool])
                .env("PATH", path());
            must(&mut c, &format!("cargo install {tool}"))?;
        }
    }
    ask.say(&format!("Rust {} and its tools are there.", channel()));
    Ok(())
}

/// rustup's own installer, from the Rust project, checked against the sum it publishes, then run for this user alone.
async fn install_rustup() -> Result<()> {
    let url = format!(
        "{RUSTUP}/{}-unknown-linux-gnu/rustup-init",
        std::env::consts::ARCH
    );
    let program = fetch::checked(&url).await?;
    let dir = std::env::temp_dir().join(format!("theseus-rustup-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let at = dir.join("rustup-init");
    let ran = (|| {
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&at)?;
        f.write_all(&program)?;
        drop(f);
        let mut c = Command::new(&at);
        c.args(["-y", "--no-modify-path", "--default-toolchain", "none"]);
        must(&mut c, "rustup-init")
    })();
    let _ = std::fs::remove_dir_all(&dir);
    ran
}

/// Whether the running daemon can read the key, as its own health says.
pub(super) enum Reads {
    Yes,
    No(String),
    /// No daemon answers, or it does not know this key's setting yet.
    NotAsked,
}

/// What the installed `theseus`, beside this program, answers.
fn theseus(cfg: &Config, args: &[&str]) -> Option<Value> {
    let beside = std::env::current_exe().ok()?.with_file_name("theseus");
    let o = Command::new(beside)
        .arg("--socket")
        .arg(cfg.socket_path())
        .arg("--json")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    serde_json::from_slice(&o.stdout).ok()
}

pub(super) fn service_reads(cfg: &Config) -> Reads {
    let name = cfg.contribute.key();
    let Some(h) = theseus(cfg, &["health"]) else {
        return Reads::NotAsked;
    };
    let s = &h["secrets"];
    let of = |k: &str| s[k].as_array().cloned().unwrap_or_default();
    if of("ready").iter().any(|n| n == name) {
        return Reads::Yes;
    }
    match of("failed").iter().find(|f| f["name"] == name) {
        Some(f) => Reads::No(
            f["error"]
                .as_str()
                .unwrap_or("it did not resolve")
                .to_string(),
        ),
        None => Reads::NotAsked,
    }
}

/// Whether the kill switch was released: self-improvement would start with its settings.
pub(super) fn released(cfg: &Config) -> bool {
    theseus(cfg, &["self", "log", "--limit", "1"])
        .is_some_and(|v| v["state"]["halted"] == Value::Bool(false))
}

pub(super) fn halt(cfg: &Config) -> Result<()> {
    theseus(cfg, &["self", "halt", "the self-improvement setup"]);
    match released(cfg) {
        true => bail!("self-improvement's switch could not be halted, so nothing was changed: run `theseus self halt`"),
        false => Ok(()),
    }
}

impl Setup<'_> {
    /// The key, from the person: shown how to make it, read with the echo off, tried, and put in the vault. None when
    /// nobody can give it here.
    pub(super) async fn take_key(
        &mut self,
        ask: &mut dyn Ask,
    ) -> Result<Option<(String, Secret, Account)>> {
        ask.say(&format!(
            "\nOpen this page, signed in to GitHub, see that \"{SCOPE}\" is the only box ticked, and press \"Generate \
             token\":\n  {}\nWhat the key can do: change every PUBLIC repository your account can change (code, settings such \
             as hooks and\ncollaborators), make new public ones, star, and open pull requests as you. It cannot see private \
             repositories,\ndelete one, or change your account. GitHub has no narrower key that can open a pull request on a \
             project you are\nnot a member of. Theseus uses it to make your fork, to put branches on it, and to open pull \
             requests (or reports)\non {}.",
            github::key_page("Theseus"),
            self.root
        ));
        let vault = vault_of(&self.cfg);
        let Some(vault) = vault else {
            ask.say(
                "\nThis install has no 1Password to keep it in, and this setup writes no key to a file. Put it in a file only \
                 you can read, yourself, and run:\n  theseus self setup --key file:PATH\nEvery program you run can read that \
                 file, Theseus's own builds too. With 1Password it would be in no file.",
            );
            return Ok(None);
        };
        let Some(given) = ask.secret("Paste it here (it is not shown):")? else {
            ask.say("The key is yours to give, at a terminal: run `theseus self setup` there, or name one with --key.");
            return Ok(None);
        };
        let given = given.trim().to_string();
        if given.is_empty() {
            ask.say(
                "No key: nothing was changed. Run `theseus self setup` again when you have it.",
            );
            return Ok(None);
        }
        let key = Secret::new(given);
        let who = self
            .hub(&key)?
            .account()
            .await
            .map_err(|e| anyhow!("GitHub did not take the key: {}", e.message))?;
        let more = who.more_than_needed();
        if !more.is_empty() {
            let q = format!(
                "This key can do more than it needs: {}. Keep it all the same? [y/N]",
                more.join(", ")
            );
            if !yes(ask, &q)? {
                ask.say("It was not kept. Make one with only that box ticked, and run this again.");
                return Ok(None);
            }
        }
        let reference = self
            .op
            .make_item((&vault, ITEM, FIELD), &key)
            .await
            .map_err(|e| anyhow!("the key was not kept: {e}"))?;
        self.made.key = Some(reference.clone());
        self.made.key_item = true;
        self.made.write(&self.state)?;
        ask.say(&format!(
            "Signed in as {}. The key is in 1Password, {reference}.",
            who.login
        ));
        Ok(Some((reference, key, who)))
    }

    pub(super) async fn fork(&mut self, ask: &mut dyn Ask, f: &Found) -> Result<()> {
        let (Some((_, key)), Some(who)) = (&f.key, &f.who) else {
            bail!("there is no key to fork with");
        };
        let hub = self.hub(key)?;
        let slug = fork_of(&self.root, &who.login);
        let there = |r: Option<github::Repo>| match r {
            Some(r)
                if r.parent
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&self.root)) =>
            {
                Ok(true)
            }
            Some(r) => Err(anyhow!(
                "{} is there and is no fork of {}",
                r.full_name,
                self.root
            )),
            None => Ok(false),
        };
        if !there(hub.repo(&slug).await.map_err(|e| anyhow!(e.message))?)? {
            hub.fork(&self.root).await.map_err(|e| match e.status {
                Some(403 | 404) => anyhow!(
                    "this key may not fork {} ({}): fork it yourself on GitHub, then run this again",
                    self.root,
                    e.message
                ),
                _ => anyhow!(e.message),
            })?;
            // GitHub makes it a little later.
            let until = Instant::now() + Duration::from_secs(120);
            while !there(hub.repo(&slug).await.map_err(|e| anyhow!(e.message))?)? {
                if Instant::now() > until {
                    bail!(
                        "GitHub has not made the fork {slug} yet: run this again in a few minutes"
                    );
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            self.made.fork = Some(slug.clone());
            self.made.write(&self.state)?;
        }
        ask.say(&format!("Your fork is {slug}."));
        Ok(())
    }

    /// The clone: beside its place first, so a stopped one is never taken for a whole one.
    pub(super) fn clone_root(&mut self, ask: &mut dyn Ask, who: Option<&Account>) -> Result<()> {
        let url = github::git_url(self.git_base(), &self.root);
        let name = self.dir.file_name().context("--dir names no folder")?;
        let parent = self.dir.parent().context("--dir names no folder")?;
        std::fs::create_dir_all(parent)?;
        let part = parent.join(format!(".{}.part", name.to_string_lossy()));
        if part.exists() {
            std::fs::remove_dir_all(&part)?;
        }
        let mut c = Command::new("git");
        c.args(["clone", "--quiet", "--origin", "origin", &url])
            .arg(&part)
            .env("GIT_TERMINAL_PROMPT", "0");
        must(&mut c, "git clone")?;
        let (name, email) = match who {
            Some(w) => (w.login.clone(), w.no_reply()),
            None => ("Theseus".into(), "theseus@localhost".into()),
        };
        for (k, v) in [
            (NO_MAIN_KEY, "never"),
            ("user.name", name.as_str()),
            ("user.email", email.as_str()),
            ("commit.gpgsign", "false"),
        ] {
            let mut c = Command::new("git");
            c.arg("-C").arg(&part).args(["config", k, v]);
            must(&mut c, "git config")?;
        }
        if self.dir.exists() {
            // Only an empty folder is ever here (the look stopped at any other).
            std::fs::remove_dir(&self.dir)?;
        }
        std::fs::rename(&part, &self.dir)?;
        self.made.clone = Some(self.dir.clone());
        self.made.write(&self.state)?;
        ask.say(&format!("The clone is in {}.", self.dir.display()));
        Ok(())
    }

    /// One build of the root's main and the short tests, in a build folder of their own that goes afterwards.
    pub(super) fn prove(&mut self, ask: &mut dyn Ask) -> Result<()> {
        let commit =
            git_says(&self.dir, &["rev-parse", "HEAD"]).context("the clone has no commit")?;
        let home = self.state.join("self");
        std::fs::create_dir_all(&home)?;
        let (target, log) = (home.join("setup-build"), home.join("setup-proof.log"));
        ask.say(&format!(
            "Building Theseus once, and running the short tests. The whole output: {}",
            log.display()
        ));
        let started = Instant::now();
        let out = std::fs::File::create(&log)?;
        let packages = |ps: &[&str]| {
            ps.iter()
                .flat_map(|p| ["-p".to_string(), (*p).to_string()])
                .collect::<Vec<_>>()
        };
        let ran = (|| -> Result<()> {
            self.cargo(
                ask,
                &out,
                &target,
                &["build", "--locked"],
                &packages(PROOF_BUILDS),
            )?;
            self.cargo(
                ask,
                &out,
                &target,
                &["nextest", "run", "--locked"],
                &packages(PROOF_TESTS),
            )
        })();
        let secs = started.elapsed().as_secs();
        let _ = std::fs::remove_dir_all(&target);
        ran.with_context(|| {
            format!(
                "the proof did not pass; {} has the whole output",
                log.display()
            )
        })?;
        let tests = passed(&std::fs::read_to_string(&log).unwrap_or_default());
        if tests == 0 {
            bail!("no test ran: {} has the whole output", log.display());
        }
        self.made.proof = Some(Proof {
            commit,
            secs,
            tests,
        });
        self.made.write(&self.state)?;
        ask.say(&format!(
            "Proved: built in {}, {tests} tests passed.",
            minutes(secs)
        ));
        Ok(())
    }

    /// One cargo of the proof, with an environment that holds no secret of the person's, and a line a minute.
    fn cargo(
        &self,
        ask: &mut dyn Ask,
        out: &std::fs::File,
        target: &Path,
        what: &[&str],
        packages: &[String],
    ) -> Result<()> {
        let mut c = Command::new(cargo_program("cargo"));
        c.args(what)
            .args(packages)
            .current_dir(&self.dir)
            .env_clear()
            .env("PATH", path())
            .env("CARGO_TARGET_DIR", target)
            .env("CARGO_INCREMENTAL", "0")
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(out.try_clone()?);
        for k in [
            "HOME",
            "USER",
            "LANG",
            "TMPDIR",
            "CARGO_HOME",
            "RUSTUP_HOME",
            "https_proxy",
            "XDG_RUNTIME_DIR",
        ] {
            if let Some(v) = std::env::var_os(k) {
                c.env(k, v);
            }
        }
        let mut child = c.spawn().context("cargo could not start")?;
        let (started, mut said) = (Instant::now(), 0);
        let status = loop {
            if let Some(s) = child.try_wait()? {
                break s;
            }
            std::thread::sleep(Duration::from_millis(200));
            let m = started.elapsed().as_secs() / 60;
            if m > said {
                said = m;
                ask.say(&format!("  … cargo {}, {m} min", what[0]));
            }
        };
        match status.success() {
            true => Ok(()),
            false => bail!("cargo {} failed ({status})", what[0]),
        }
    }

    /// The settings, last: the config is loaded as a start loads it before a byte of it is written.
    pub(super) fn settings(
        &mut self,
        ask: &mut dyn Ask,
        f: &Found,
        only_report: bool,
    ) -> Result<()> {
        let key = f.key.as_ref().map(|k| k.0.as_str());
        let wrote = self.differ(&self.wants(only_report, key, f.who.as_ref()));
        if wrote.is_empty() {
            return Ok(());
        }
        let text = edit::apply(&self.text, &edits(&wrote)?).map_err(|e| anyhow!(e))?;
        let (cfg, _) =
            Config::parse(&text).context("the settings would not load, so nothing was written")?;
        let kept = keep_beside(&self.config, &self.text)?;
        write::write_config(&self.config, &text)
            .with_context(|| format!("writing {} (nothing was changed)", self.config.display()))?;
        ask.say(&format!("Settings, in {}:", self.config.display()));
        for w in &wrote {
            ask.say(&format!("  {} = {}", w.path, w.after));
        }
        ask.say(&format!("The file as it was: {}", kept.display()));
        for w in wrote {
            // A second run keeps what stood there before the first.
            match self.made.settings.iter_mut().find(|m| m.path == w.path) {
                Some(m) => m.after = w.after,
                None => self.made.settings.push(w),
            }
        }
        (self.text, self.cfg) = (text, self.named.over(cfg));
        self.made.write(&self.state)
    }
}

/// The tests nextest's summary says passed.
fn passed(log: &str) -> u64 {
    log.lines()
        .rev()
        .find(|l| l.trim_start().starts_with("Summary"))
        .and_then(|l| {
            l.split(" passed")
                .next()?
                .rsplit([' ', ':'])
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or(0)
}

/// The config's old text beside it, as `<file>.bak-<ms>`, with the file's own permissions.
fn keep_beside(config: &Path, text: &str) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let mut name = config.as_os_str().to_owned();
    name.push(format!(".bak-{}", theseus_protocol::now_unix_ms()));
    let to = PathBuf::from(name);
    let mode = std::fs::metadata(config)?.permissions().mode() & 0o777;
    write::atomic(&to, text, Some(mode)).with_context(|| format!("keeping {}", to.display()))?;
    Ok(to)
}

/// What `--remove` takes away: what the list says this setup made, where it is still as it made it.
struct Away {
    plan: SetupPlan,
    settings: Vec<super::Wrote>,
    clone: Option<PathBuf>,
}

/// Look at what is to be taken away.
fn away(s: &Setup<'_>) -> Away {
    let doc: Value = toml::from_str::<toml::Value>(&s.text)
        .ok()
        .and_then(|t| serde_json::to_value(t).ok())
        .unwrap_or_default();
    let now = |p: &str| p.split('.').try_fold(&doc, |v, k| v.get(k)).cloned();
    let (settings, changed): (Vec<_>, Vec<_>) = (s.made.settings.clone().into_iter())
        .partition(|w| now(&w.path).as_ref() == Some(&w.after));
    let mut steps = vec![];
    if !settings.is_empty() {
        let lines: Vec<String> = settings
            .iter()
            .map(|w| match &w.before {
                Some(b) => format!("{} back to {b}", w.path),
                None => format!("{} out", w.path),
            })
            .collect();
        steps.push(SetupStep::new(
            "settings",
            StepState::ToDo,
            format!("Settings in {}:\n{}", s.config.display(), lines.join("\n")),
        ));
    }
    for w in changed.iter().filter(|w| now(&w.path).is_some()) {
        let id = format!("stays-{}", w.path);
        let does = format!("{} was changed since, so it stays", w.path);
        steps.push(SetupStep::new(&id, StepState::Done, does));
    }
    let clone = s.made.clone.clone().filter(|_| s.cloned());
    if let Some(c) = &clone {
        let unsent = unsent(c);
        if !unsent.is_empty() {
            let does = format!(
                "The clone holds changes that were built here and may be sent nowhere: {}",
                unsent.join(", ")
            );
            steps.push(SetupStep::yours(
                "unsent",
                does.clone(),
                Yours {
                    say: format!("{does}. Say yourself whether they go too:"),
                    run: Some("theseus self setup --remove".into()),
                    check: "`theseus self setup --remove --plan --json` no longer has this step"
                        .into(),
                    first: true,
                },
            ));
        }
        let does = format!("The clone {} and the build folders beside it", c.display());
        steps.push(SetupStep::new("clone", StepState::ToDo, does));
    }
    if s.made.key_item {
        steps.push(SetupStep::new(
            "key",
            StepState::ToDo,
            format!(
                "The key in {} is emptied",
                s.made.key.as_deref().unwrap_or("1Password")
            ),
        ));
    }
    if s.made.key_item && !steps.is_empty() {
        steps.push(SetupStep::yours(
            "end-the-key",
            "The key itself, on GitHub",
            Yours {
                say: "End the key itself on GitHub's page: https://github.com/settings/tokens"
                    .into(),
                run: None,
                check: "the page no longer lists it".into(),
                first: false,
            },
        ));
    }
    Away {
        plan: SetupPlan::new("self-remove", steps),
        settings,
        clone,
    }
}

/// The way back. Your fork, your pull requests and Rust stay.
pub(super) async fn remove(s: &mut Setup<'_>, ask: &mut dyn Ask) -> Result<i32> {
    let a = away(s);
    if s.args.plan {
        return super::shown(ask, &a.plan, s.args.json);
    }
    if s.made == Made::default() {
        ask.say("This setup made nothing here, so there is nothing to take away.");
        return Ok(0);
    }
    if let Some(d) = &s.args.do_plan {
        if !super::same(ask, &a.plan, d, "theseus self setup --remove --plan") {
            return Ok(2);
        }
        if a.plan.blocked() {
            return super::left(ask, &a.plan);
        }
    } else {
        ask.say("This takes away what `theseus self setup` made. Your fork, your pull requests and Rust stay.");
        for l in a.plan.words() {
            ask.say(&l);
        }
        let unsent = a.plan.blocked();
        if (unsent
            && !yes(
                ask,
                "\nTake the changes that were sent nowhere away too? [y/N]",
            )?)
            || !yes(ask, "\nTake it away? [y/N]")?
        {
            ask.say("Nothing was changed.");
            return Ok(2);
        }
    }
    // The settings first, so nothing starts a build in a folder that is going.
    if !a.settings.is_empty() {
        let back = (a.settings.iter())
            .map(|w| {
                let path = edit::parse_path(&w.path).map_err(|e| anyhow!(e))?;
                Ok(match &w.before {
                    Some(b) => edit::Change::Set(path, b.clone()),
                    None => edit::Change::Remove(path),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let text = edit::apply(&s.text, &back).map_err(|e| anyhow!(e))?;
        Config::parse(&text)
            .context("the config would not load without them, so nothing was changed")?;
        let kept = keep_beside(&s.config, &s.text)?;
        write::write_config(&s.config, &text)?;
        ask.say(&format!(
            "The settings are out. The file as it was: {}",
            kept.display()
        ));
        s.made.settings.clear();
        s.made.write(&s.state)?;
    }
    if let Some(c) = &a.clone {
        for d in [
            "trees",
            "trees.opened",
            "target",
            "packages",
            "builders",
            "setup-build",
        ] {
            let _ = std::fs::remove_dir_all(s.state.join("self").join(d));
        }
        std::fs::remove_dir_all(c).with_context(|| format!("removing {}", c.display()))?;
        ask.say(&format!("{} is gone.", c.display()));
    }
    s.made.clone = None;
    s.made.proof = None;
    s.made.write(&s.state)?;
    if let Some(key) = s.made.key.clone().filter(|_| s.made.key_item) {
        s.op.clear_field(&key)
            .await
            .map_err(|e| anyhow!("the key in 1Password was not emptied: {e}"))?;
        ask.say("The key's field in 1Password is empty.");
    }
    let _ = std::fs::remove_file(Made::path(&s.state));
    ask.say("Restart Theseus for the settings to count: systemctl --user restart theseusd");
    super::left(ask, &a.plan)?;
    Ok(0)
}

/// The self branches of the clone that the root's main does not hold.
fn unsent(clone: &Path) -> Vec<String> {
    let args = [
        "for-each-ref",
        "--format=%(refname:short)",
        "--no-merged",
        "origin/main",
        "refs/heads/self/",
    ];
    git_says(clone, &args)
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_passed_tests_are_read_from_the_summary() {
        let log = "   Compiling x\n     Summary [  12.3s] 412 tests run: 411 passed (2 slow), 1 skipped\n";
        assert_eq!(passed(log), 411);
        assert_eq!(passed("error: no tests to run\n"), 0);
    }
}

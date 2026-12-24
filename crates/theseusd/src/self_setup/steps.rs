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
use theseus_protocol::setup::{State, Step};

use super::machine::version_of;
use super::{
    channel, edits, fork_of, minutes, vault_of, yes, yours, Found, Made, Proof, Scratch, Seen,
    Setup, FIELD, ITEM,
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
    /// It can, and it started before the settings were written: it goes by the old ones.
    Before,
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

/// `config`: the settings' file, which counts as the daemon read it: from its next start after any change, whose ever.
pub(super) fn service_reads(cfg: &Config, config: &Path) -> Reads {
    let name = cfg.contribute.key();
    let Some(h) = theseus(cfg, &["health"]) else {
        return Reads::NotAsked;
    };
    let s = &h["secrets"];
    let of = |k: &str| s[k].as_array().cloned().unwrap_or_default();
    if of("ready").iter().any(|n| n == name) {
        let since = std::fs::metadata(config)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64);
        return match started_ms(cfg).is_some_and(|at| at > since) {
            true => Reads::Yes,
            false => Reads::Before,
        };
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

/// When the process at `cfg`'s socket started, in Unix ms, by the kernel's word: its own count of its uptime stands still
/// while a machine sleeps.
fn started_ms(cfg: &Config) -> Option<u64> {
    let pid = at_the_socket(cfg)?;
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let up = std::fs::read_to_string("/proc/uptime").ok()?;
    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    started_of(&stat, &up, wall.ok()?.as_millis() as u64)
}

/// [`started_ms`] of what `/proc/PID/stat` and `/proc/uptime` say at `now`.
fn started_of(stat: &str, up: &str, now: u64) -> Option<u64> {
    // The program's name, in brackets, may hold anything; the start is the twentieth word after it, in hundredths.
    let after = stat.rsplit_once(')')?.1;
    let start: u64 = after.split_whitespace().nth(19)?.parse().ok()?;
    let up: f64 = up.split_whitespace().next()?.parse().ok()?;
    Some(now.saturating_sub(((up * 1000.0) as u64).saturating_sub(start * 10)))
}

/// How the kill switch stands, as the running daemon says it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Switch {
    /// Halted, or never released: a store that never was lets nothing start.
    #[default]
    Halted,
    Released,
    /// No daemon answers, and there is a store that could have been released.
    Unknown,
    /// The daemon that answers has another store open.
    Elsewhere,
}

/// Whose word the config's socket gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Serves {
    /// A daemon that has this very store open.
    This,
    Another,
    Nothing,
}

/// The process that listens at the config's socket.
fn at_the_socket(cfg: &Config) -> Option<i32> {
    std::os::unix::net::UnixStream::connect(cfg.socket_path())
        .and_then(|s| {
            s.set_nonblocking(true)?;
            tokio::net::UnixStream::from_std(s)?.peer_cred()
        })
        .ok()?
        .pid()
}

/// Ask the kernel, not the daemon: who is at the socket, and whether that process has a file of `state`'s store open.
pub(super) fn serves(cfg: &Config, state: &Path) -> Serves {
    let Some(pid) = at_the_socket(cfg) else {
        return Serves::Nothing;
    };
    let Ok(store) = std::fs::canonicalize(state.join("store")) else {
        return Serves::Another;
    };
    let open = std::fs::read_dir(format!("/proc/{pid}/fd"));
    let ours = open.is_ok_and(|d| {
        d.flatten()
            .filter_map(|f| std::fs::read_link(f.path()).ok())
            .any(|f| f.starts_with(&store))
    });
    match ours {
        true => Serves::This,
        false => Serves::Another,
    }
}

/// The word of the daemon that [`serves`] this store.
pub(super) fn switch(cfg: &Config) -> Switch {
    let said = theseus(cfg, &["self", "log", "--limit", "1"]);
    match said.as_ref().and_then(|v| v["state"]["halted"].as_bool()) {
        Some(true) => Switch::Halted,
        Some(false) => Switch::Released,
        None => Switch::Unknown,
    }
}

pub(super) fn halt(cfg: &Config) -> Result<()> {
    theseus(cfg, &["self", "halt", "the self-improvement setup"]);
    match switch(cfg) {
        Switch::Halted => Ok(()),
        _ => bail!(
            "self-improvement's switch could not be halted, so the settings were not written: run `theseus self halt`"
        ),
    }
}

/// Which folder stands at `at`, not followed.
fn which(at: &Path) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    let m = at.symlink_metadata()?;
    Ok((m.ino(), m.dev()))
}

impl Setup<'_> {
    /// A folder of a step's own: made here and nowhere else, then put in the list with which folder it is.
    fn scratch(&mut self, beside: &Path, name: &str) -> Result<PathBuf> {
        let at = beside.join(format!(
            "{name}-{}-{}",
            std::process::id(),
            theseus_protocol::now_unix_ms()
        ));
        std::fs::create_dir(&at).with_context(|| format!("making {}", at.display()))?;
        let (inode, device) = which(&at)?;
        self.made.scratch.push(Scratch {
            at: at.clone(),
            inode,
            device,
        });
        self.made.write(&self.state)?;
        Ok(at)
    }

    /// Take away the folders of steps that are over, or that a cut run left. A folder that is another one by now is not
    /// this setup's any more: it leaves the list, and stays.
    pub(super) fn sweep(&mut self) -> Result<()> {
        if self.made.scratch.is_empty() {
            return Ok(());
        }
        for s in std::mem::take(&mut self.made.scratch) {
            let same = which(&s.at).is_ok_and(|w| w == (s.inode, s.device));
            if same && std::fs::remove_dir_all(&s.at).is_err() {
                self.made.scratch.push(s);
            }
        }
        self.made.write(&self.state)
    }

    /// The config is as it was read: a change made meanwhile is never written over.
    fn as_read(&self) -> Result<()> {
        let now = std::fs::read_to_string(&self.config)
            .with_context(|| format!("reading {}", self.config.display()))?;
        match now == self.text {
            true => Ok(()),
            false => bail!(
                "{} was changed while this ran, so it was not written: run this again",
                self.config.display()
            ),
        }
    }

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
        let dir = self.dir.clone();
        let name = dir.file_name().context("--dir names no folder")?;
        let parent = dir.parent().context("--dir names no folder")?;
        std::fs::create_dir_all(parent)?;
        let part = self.scratch(parent, &format!(".{}.part", name.to_string_lossy()))?;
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
        self.made.scratch.retain(|s| s.at != part);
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
        let target = self.scratch(&home, "setup-build")?;
        let log = home.join(format!(
            "setup-proof-{}.log",
            theseus_protocol::now_unix_ms()
        ));
        ask.say(&format!(
            "Building Theseus once, and running the short tests. The whole output: {}",
            log.display()
        ));
        let started = Instant::now();
        let out = std::fs::File::create_new(&log)?;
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
        self.sweep()?;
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
        self.as_read()?;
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
    steps: Vec<Seen>,
    settings: Vec<super::Wrote>,
    /// The clone, then what was built beside it.
    folders: Vec<PathBuf>,
}

/// The settings that go: those that say what this setup wrote.
fn settings_away(s: &Setup<'_>, steps: &mut Vec<Seen>) -> Vec<super::Wrote> {
    let doc: Value = toml::from_str::<toml::Value>(&s.text)
        .ok()
        .and_then(|t| serde_json::to_value(t).ok())
        .unwrap_or_default();
    let now = |p: &str| p.split('.').try_fold(&doc, |v, k| v.get(k)).cloned();
    // A profile it added goes whole or stays whole: without one line it would be another profile, at another provider.
    let whole = |w: &super::Wrote| {
        let Some((of, _)) = w
            .path
            .rsplit_once('.')
            .filter(|(p, _)| p.starts_with("profiles."))
        else {
            return true;
        };
        let ours =
            (s.made.settings.iter()).filter(|o| o.path.rsplit_once('.').is_some_and(|p| p.0 == of));
        let lines = now(of).and_then(|t| t.as_object().map(serde_json::Map::len));
        lines == Some(ours.clone().count())
            && ours
                .clone()
                .all(|o| now(&o.path).as_ref() == Some(&o.after))
    };
    let (settings, changed): (Vec<_>, Vec<_>) = (s.made.settings.clone().into_iter())
        .partition(|w| now(&w.path).as_ref() == Some(&w.after) && whole(w));
    if !settings.is_empty() {
        let lines: Vec<String> = settings
            .iter()
            .map(|w| match &w.before {
                Some(b) => format!("{} back to {b}", w.path),
                None => format!("{} out", w.path),
            })
            .collect();
        let does = format!("settings in {}: {}", s.config.display(), lines.join("; "));
        steps.push(Step::new("settings", does, State::ToDo).into());
    }
    for w in changed.iter().filter(|w| now(&w.path).is_some()) {
        let id = format!("stays-{}", w.path);
        let does = match now(&w.path).as_ref() == Some(&w.after) {
            true => format!(
                "{} belongs to a profile you changed since, so it stays",
                w.path
            ),
            false => format!("{} was changed since, so it stays", w.path),
        };
        steps.push(Step::new(&id, does, State::Done).into());
    }
    settings
}

/// Look at what is to be taken away.
fn away(s: &Setup<'_>) -> Away {
    let mut steps: Vec<Seen> = vec![];
    let settings = settings_away(s, &mut steps);
    let clone = s.made.clone.clone().filter(|c| s.is_the_clone(c));
    let mut folders = vec![];
    if let Some(c) = &clone {
        folders.push(c.clone());
        let unsent = unsent(c);
        if !unsent.is_empty() {
            let does = format!(
                "The clone holds work that may be nowhere else: {}",
                unsent.join(", ")
            );
            let say = format!("{does}. Say yourself whether they go too:");
            let check = "`theseus self setup --remove --plan --json` no longer has this step";
            steps.push(Seen {
                first: true,
                ..yours(
                    "unsent",
                    does,
                    say,
                    Some("theseus self setup --remove"),
                    check,
                )
                .into()
            });
        }
        let named: Vec<String> = folders.iter().map(|d| d.display().to_string()).collect();
        let does = format!("the clone: {}", named.join(", "));
        steps.push(Step::new("clone", does, State::ToDo).into());
    }
    // What the loop built is the loop's, not this setup's: named, and left.
    let built: Vec<String> = (["trees", "target", "packages", "builders"].iter())
        .map(|d| s.state.join("self").join(d))
        .filter(|d| d.is_dir())
        .map(|d| d.display().to_string())
        .collect();
    if !built.is_empty() && clone.is_some() {
        let say = "What self-improvement built stands beside the clone and is not this setup's to take: look whether you want \
                   any of it, then remove it yourself";
        let quoted: Vec<String> = (built.iter())
            .map(|d| format!("'{}'", d.replace('\'', "'\\''")))
            .collect();
        let run = format!("rm -r -- {}", quoted.join(" "));
        let step = yours(
            "built",
            "What self-improvement built here",
            say,
            Some(&run),
            "they are gone",
        );
        steps.push(step.into());
    }
    if let Some(key) = s.made.key.as_deref().filter(|_| s.made.key_item) {
        let say = format!(
            "End the key on GitHub's page, https://github.com/settings/tokens, and take the item \"{ITEM}\" out of 1Password \
             ({key}). This setup empties no vault: the item may hold another key by now"
        );
        let step = yours(
            "key",
            "The key: on GitHub, and in 1Password",
            say,
            None,
            "neither page has it",
        );
        steps.push(step.into());
    }
    Away {
        steps,
        settings,
        folders,
    }
}

/// The sections `wrote` has settings in: one that a removal leaves with nothing in it goes too, since a bare header would
/// say something, and was not there before.
fn sections(wrote: &[super::Wrote]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = vec![];
    for w in wrote {
        let mut p: Vec<String> = w.path.split('.').map(str::to_string).collect();
        p.pop();
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Whether nothing but blank lines stands between `section`'s header and the next one.
fn header_is_bare(text: &str, section: &[String]) -> bool {
    let header = format!("[{}]", section.join("."));
    let mut lines = text.lines().skip_while(|l| l.trim() != header);
    // A header written another way, with a word beside it, is not found, and stays.
    lines.next().is_some()
        && (lines.find(|l| !l.trim().is_empty())).is_none_or(|l| l.trim_start().starts_with('['))
}

/// The way back. Your fork, your pull requests and Rust stay.
pub(super) fn remove(s: &mut Setup<'_>, ask: &mut dyn Ask) -> Result<i32> {
    let a = away(s);
    let plan = super::plan_of("theseus self setup --remove", &a.steps);
    let stands = super::blocked(&a.steps);
    if s.args.plan {
        return super::shown(ask, &plan, s.args.json);
    }
    if s.made == Made::default() {
        ask.say("This setup made nothing here, so there is nothing to take away.");
        return Ok(0);
    }
    if let Some(d) = &s.args.apply {
        if !super::same(ask, &plan, d) {
            return Ok(2);
        }
        if stands {
            return Ok(super::left(ask, &plan));
        }
    } else {
        ask.say("This takes away what `theseus self setup` made. Your fork, your pull requests and Rust stay.");
        ask.say(&super::words(&plan));
        if (stands && !yes(ask, "\nTake that work away too? [y/N]")?)
            || !yes(ask, "\nTake it away? [y/N]")?
        {
            ask.say("Nothing was changed.");
            return Ok(2);
        }
    }
    // As it is now, after what may have been a long wait for the answer: new work was not in the question.
    let now = super::plan_of("theseus self setup --remove", &away(s).steps);
    if now != plan {
        ask.say("Something changed since this was shown, so nothing was taken away. Look at it again: theseus self setup --remove");
        return Ok(2);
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
        let mut text = edit::apply(&s.text, &back).map_err(|e| anyhow!(e))?;
        // A section left with nothing in it goes with its last line: a bare header would say something.
        for section in sections(&a.settings) {
            let all: toml::Value = toml::from_str(&text)?;
            let empty = (section.iter().try_fold(&all, |v, k| v.get(k)))
                .and_then(toml::Value::as_table)
                .is_some_and(toml::Table::is_empty);
            // A word of the person's under the header keeps it, where a bare one may stand.
            let must = section[0] == "contribute" || section[0] == "profiles";
            if empty && (must || header_is_bare(&text, &section)) {
                text =
                    edit::apply(&text, &[edit::Change::Remove(section)]).map_err(|e| anyhow!(e))?;
            }
        }
        // Nor does the blank line that stood before it stay at the end.
        while text.ends_with("\n\n") && !s.text.ends_with("\n\n") {
            text.pop();
        }
        Config::parse(&text)
            .context("the config would not load without them, so nothing was changed")?;
        let kept = keep_beside(&s.config, &s.text)?;
        s.as_read()?;
        write::write_config(&s.config, &text)?;
        ask.say(&format!(
            "The settings are out. The file as it was: {}",
            kept.display()
        ));
        s.made.settings.clear();
        s.made.write(&s.state)?;
    }
    // What was built beside the clone first: its trees are the clone's own worktrees.
    for d in a.folders.iter().rev() {
        std::fs::remove_dir_all(d).with_context(|| format!("removing {}", d.display()))?;
        ask.say(&format!("{} is gone.", d.display()));
    }
    s.sweep()?;
    let _ = std::fs::remove_file(Made::path(&s.state));
    ask.say("Restart Theseus for the settings to count: systemctl --user restart theseusd");
    super::left(ask, &plan);
    Ok(0)
}

/// The work in the clone that may be nowhere else: branches and a commit the root's main does not hold, changed, new or
/// ignored files (but for the tests' own report), what is stashed, and other working copies of it. What cannot
/// be read counts as work.
pub(super) fn unsent(clone: &Path) -> Vec<String> {
    let mut found = vec![];
    let ask = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(clone)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let branches = [
        "for-each-ref",
        "--format=%(refname:short)",
        "--no-merged",
        "origin/main",
        "refs/heads/",
    ];
    let looks: [(&[&str], &str); 4] = [
        (&branches, "branches"),
        (
            &[
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignored",
                "--",
                ".",
                ":(exclude)target/nextest/default/junit.xml",
            ],
            "changed, new or ignored files",
        ),
        (&["stash", "list"], "stashed changes"),
        (&["rev-list", "HEAD", "^origin/main"], "commits of its own"),
    ];
    for (args, what) in looks {
        match ask(args) {
            None => found.push(format!("{what} (they could not be read)")),
            Some(t) if t.is_empty() => {}
            Some(t) if what == "branches" => found.extend(t.lines().map(str::to_string)),
            Some(t) => found.push(format!("{} {what}", t.lines().count())),
        }
    }
    let copies = ask(&["worktree", "list", "--porcelain"]);
    let copies = copies.map_or(1, |t| {
        t.lines().filter(|l| l.starts_with("worktree ")).count() - 1
    });
    if copies > 0 {
        found.push(format!("{copies} other working copies of it"));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings count from the next start, and a machine that slept meanwhile does not make a start later than it was.
    #[test]
    fn a_process_started_when_the_kernel_says() {
        let stat = format!("77 (a (odd) name) S {} 360000 1 2", "0 ".repeat(18).trim());
        // Up for two hours, of which the machine slept one; the process started one hour in.
        assert_eq!(
            started_of(&stat, "7200.00 9.0", 10_000_000),
            Some(10_000_000 - 3_600_000)
        );
        assert_eq!(started_of("no", "1.0 1.0", 5), None);
        let me = std::fs::read_to_string("/proc/self/stat").unwrap();
        let up = std::fs::read_to_string("/proc/uptime").unwrap();
        assert!(started_of(&me, &up, u64::MAX / 2).unwrap() > u64::MAX / 2 - 86_400_000 * 30);
    }

    #[test]
    fn a_header_with_the_persons_words_under_it_is_not_bare() {
        let bare = |t: &str| header_is_bare(t, &["self".to_string()]);
        assert!(bare("a = 1\n[self]\n") && bare("[self]\n\n[web]\nx = 1\n"));
        assert!(!bare("[self] # work laptop\n") && !bare("[ self ]\n") && !bare("a = 1\n"));
        assert!(!bare("[self]\n# off for now\n") && !bare("[self]\nmode = \"off\"\n"));
    }

    #[test]
    fn the_passed_tests_are_read_from_the_summary() {
        let log = "   Compiling x\n     Summary [  12.3s] 412 tests run: 411 passed (2 slow), 1 skipped\n";
        assert_eq!(passed(log), 411);
        assert_eq!(passed("error: no tests to run\n"), 0);
    }
}

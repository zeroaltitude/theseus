//! The hub (`theseus-lspd --hub`, issue 144): a language server for a workspace no configured service covers, started
//! at its first question, stopped when it idles. Theseus asks the hub for a language and a workspace root; the hub
//! checks its own config, starts a broker for that root if none runs, and answers with the broker's socket, which
//! Theseus then connects to as to any other. Theseus still starts nothing.
//!
//! - **Which folders**: a root must be a directory under one of `serves` (the operator's projects, say) and under none
//!   of `never` (keys, Theseus's own state, the served checkouts' configs, system folders are refused whatever the
//!   file says). Anything else is refused in one line ([`HUB_REFUSED`]), which Theseus keeps until it restarts.
//! - **What it starts**: one broker per (language, root), with the language's command and settings from this file and
//!   nothing from the asker; as a transient unit of the user's service manager with its own memory limit
//!   (`systemd-run --user`, [`Launch::Systemd`]), or as its own child ([`Launch::Direct`], for a machine without one
//!   and for tests). Every rust-analyzer it starts runs with build scripts and proc macros OFF: a workspace here is
//!   not reviewed code. The broker's config is written under the hub's own directory, mode 0600.
//! - **Its budget**: the sum of its brokers' memory limits stays within `memory_budget_mib`; a start that would pass it
//!   stops the brokers idle longest first, and is refused if that is not enough. A broker no request has reached for
//!   `idle_secs` is stopped. The configured services (`theseus-lsp@<name>`) are never the hub's: it stops only what it
//!   started.

use std::collections::BTreeMap;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use theseus_lsp::broker::{
    HubAsk, HubBroker, HubStatus, Served, HUB_REFUSED, HUB_SERVE, HUB_STATUS,
};
use theseus_lsp::framing;
use theseus_lsp::jsonrpc::{self, Incoming};
use tokio::io::BufReader;
use tokio::net::UnixStream;

/// The hub's file, as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    socket: Option<String>,
    serves: Vec<String>,
    #[serde(default)]
    never: Vec<String>,
    memory_budget_mib: u64,
    #[serde(default = "idle_default")]
    idle_secs: u64,
    /// How often the hub looks at its brokers' activity.
    #[serde(default = "look_default")]
    look_secs: u64,
    #[serde(default)]
    launch: Option<String>,
    /// The broker binary the hub starts; itself by default.
    #[serde(default)]
    lspd: Option<String>,
    languages: BTreeMap<String, LangFile>,
}

fn idle_default() -> u64 {
    1800
}

fn look_default() -> u64 {
    30
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LangFile {
    command: Vec<String>,
    memory_max_mib: u64,
    /// The LSP language ids it serves; the language's name by default.
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default)]
    ready: Option<String>,
    #[serde(default)]
    initialize_from: Option<String>,
    #[serde(default)]
    watch: Vec<String>,
    #[serde(default)]
    start_timeout_secs: Option<u64>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    settings: toml::Table,
}

/// How the hub starts a broker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// A transient unit of the user's service manager, `theseus-lsp-hub-<name>`, with the language's memory limit.
    Systemd,
    /// The hub's own child (no memory limit of its own: the hub's unit's covers it).
    Direct,
}

/// One language the hub starts servers for.
#[derive(Debug, Clone)]
pub struct Lang {
    pub command: Vec<String>,
    pub memory_max_mib: u64,
    languages: Vec<String>,
    ready: Option<String>,
    initialize_from: Option<String>,
    watch: Vec<String>,
    start_timeout_secs: Option<u64>,
    env: BTreeMap<String, String>,
    settings: toml::Table,
    /// A rust-analyzer's toolchain: its directory and name, from its command's path.
    toolchain: Option<(PathBuf, String)>,
}

impl Lang {
    /// The language `name` as its file says, its command's binary expanded.
    fn read(
        name: &str,
        l: LangFile,
        budget: u64,
        expand: &dyn Fn(&str) -> Result<PathBuf>,
    ) -> Result<Self> {
        if l.command.is_empty() {
            bail!("languages.{name}.command is empty");
        }
        if l.memory_max_mib == 0 || l.memory_max_mib > budget {
            bail!("languages.{name}.memory_max_mib must be within memory_budget_mib");
        }
        let command = l
            .command
            .iter()
            .enumerate()
            .map(|(i, c)| match i {
                0 => expand(c).map(|p| p.display().to_string()),
                _ => Ok(c.clone()),
            })
            .collect::<Result<Vec<_>>>()?;
        let toolchain = toolchain_of(&command);
        let languages = match l.languages.is_empty() {
            true => vec![name.to_string()],
            false => l.languages,
        };
        Ok(Self {
            command,
            memory_max_mib: l.memory_max_mib,
            languages,
            ready: l.ready,
            initialize_from: l.initialize_from,
            watch: l.watch,
            start_timeout_secs: l.start_timeout_secs,
            env: l.env,
            settings: l.settings,
            toolchain,
        })
    }

    /// Whether it is rust-analyzer: by its language's name or its command (review r1, B2: a wrapper of another name is
    /// still held to the rules).
    fn is_rust(&self) -> bool {
        self.languages.iter().any(|l| l == "rust")
            || self.command.iter().any(|c| c.contains("rust-analyzer"))
    }
}

/// The hub's config ([`HubConfig::load`]).
#[derive(Debug, Clone)]
pub struct HubConfig {
    pub socket: PathBuf,
    pub serves: Vec<PathBuf>,
    pub never: Vec<PathBuf>,
    pub memory_budget_mib: u64,
    pub idle: Duration,
    /// How often it looks at its brokers' activity.
    pub look: Duration,
    pub launch: Launch,
    pub lspd: PathBuf,
    /// Where it writes its brokers' configs and sockets: beside its own socket, `hub/`.
    pub dir: PathBuf,
    pub languages: BTreeMap<String, Lang>,
}

/// Folders a hub never serves, whatever its file says: system folders.
const SYSTEM: [&str; 9] = [
    "/", "/etc", "/usr", "/var", "/proc", "/sys", "/dev", "/boot", "/run",
];

/// Files that can make a Rust workspace's load run a program, or turn back on what the hub turns off.
const PROGRAM_FILES: [&str; 8] = [
    ".cargo/config",
    ".cargo/config.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
    "rust-analyzer.toml",
    ".rust-analyzer.toml",
    // A project file rust-analyzer takes before Cargo.toml: it names a sysroot whose rustc it runs (review r2, B2).
    "rust-project.json",
    ".rust-project.json",
];

/// Of [`PROGRAM_FILES`], the ones rust-analyzer also reads below a workspace's root (a crate's own config, a project
/// file): looked for in the whole workspace (review r2, S4).
const PROGRAM_FILES_BELOW: [&str; 4] = [
    "rust-analyzer.toml",
    ".rust-analyzer.toml",
    "rust-project.json",
    ".rust-project.json",
];

/// The most entries the walk for [`PROGRAM_FILES_BELOW`] looks at; past it, a workspace is refused, unread.
const BELOW_MOST: u64 = 100_000;

/// Folders under the home a hub never serves: keys and Theseus's own state.
const NEVER_HOME: [&str; 7] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".config",
    ".theseus",
    ".local/share/theseus-lsp",
    ".local/lib/theseus-lsp",
];

impl HubConfig {
    /// Read the hub's file at `path`, `$NAME` expanded by `env` and `~/` by `HOME`.
    pub fn load(path: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
        let f: File = toml::from_str(&text).with_context(|| path.display().to_string())?;
        let home = env("HOME").context("HOME is not set")?;
        let expand = |s: &str| -> Result<PathBuf> {
            let p = PathBuf::from(crate::config::expand(s, env)?);
            if !p.is_absolute() {
                bail!("{} must be absolute", p.display());
            }
            Ok(p)
        };
        let socket = match &f.socket {
            Some(s) => expand(s)?,
            None => {
                let run = env("XDG_RUNTIME_DIR")
                    .context("no socket is named and XDG_RUNTIME_DIR is not set")?;
                Path::new(&run).join("theseus-lsp/hub.sock")
            }
        };
        let serves = f
            .serves
            .iter()
            .map(|s| expand(s))
            .collect::<Result<Vec<_>>>()?;
        if serves.is_empty() {
            bail!("serves names no folder: the hub would serve nothing");
        }
        let mut never: Vec<PathBuf> = f.never.iter().map(|s| expand(s)).collect::<Result<_>>()?;
        never.extend(NEVER_HOME.iter().map(|n| Path::new(&home).join(n)));
        let launch = match f.launch.as_deref() {
            None | Some("systemd") => Launch::Systemd,
            Some("direct") => Launch::Direct,
            Some(o) => bail!("launch = {o:?}: \"systemd\" or \"direct\""),
        };
        let lspd = match &f.lspd {
            Some(s) => expand(s)?,
            None => std::env::current_exe().context("the hub's own binary")?,
        };
        if f.languages.is_empty() {
            bail!("no [languages.<name>]: the hub would start nothing");
        }
        let mut languages = BTreeMap::new();
        for (name, l) in f.languages {
            let lang = Lang::read(&name, l, f.memory_budget_mib, &expand)?;
            languages.insert(name, lang);
        }
        held_to_nothing(&languages)?;
        let dir = socket
            .parent()
            .context("the socket has no directory")?
            .join("hub");
        Ok(Self {
            socket,
            serves,
            never,
            memory_budget_mib: f.memory_budget_mib,
            idle: Duration::from_secs(f.idle_secs.max(1)),
            look: Duration::from_secs(f.look_secs.clamp(1, 3600)),
            launch,
            lspd,
            dir,
            languages,
        })
    }

    /// Why the hub refuses `root` for `language`, or none: a language it has, a directory under a folder it serves and
    /// under none it never serves. `root` is judged as it resolves.
    pub fn refuses(&self, language: &str, root: &Path) -> Option<String> {
        self.admit(language, root).err()
    }

    /// [`HubConfig::refuses`]'s rule, giving the root as it resolved when it was judged: the one path then used (review
    /// r1, S5: a link swapped between a check and a use is not followed twice).
    pub fn admit(&self, language: &str, root: &Path) -> std::result::Result<PathBuf, String> {
        if !self.languages.contains_key(language) {
            return Err(format!("the hub has no server for {language}"));
        }
        if !root.is_absolute() {
            return Err(format!("{} is not an absolute path", root.display()));
        }
        let Ok(at) = root.canonicalize() else {
            return Err(format!("{} is not there", root.display()));
        };
        if !at.is_dir() {
            return Err(format!("{} is not a folder", at.display()));
        }
        let canon = |p: &PathBuf| p.canonicalize().unwrap_or_else(|_| p.clone());
        let under = |dirs: &[PathBuf]| dirs.iter().map(canon).any(|d| at.starts_with(&d));
        if SYSTEM.iter().any(|s| at == Path::new(s))
            || at.starts_with("/etc")
            || at.starts_with("/proc")
        {
            return Err(format!("{} is a system folder", at.display()));
        }
        if under(&self.never) {
            return Err(format!(
                "{} is in a folder this hub never serves",
                at.display()
            ));
        }
        if !under(&self.serves) || self.serves.iter().map(canon).any(|d| at == d) {
            return Err(format!(
                "{} is not a folder this hub serves (it serves what is under {})",
                at.display(),
                self.serves
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if self.languages.get(language).is_some_and(Lang::is_rust) {
            if let Some(f) = self.names_programs(&at) {
                return Err(format!(
                    "{} has {}, which can name programs or settings a rust-analyzer load would use: the hub serves no \
                     such workspace",
                    at.display(),
                    f.display()
                ));
            }
        }
        Ok(at)
    }

    /// A file in `root`, or in a folder between it and the folder the hub serves it under, that can make cargo or
    /// rust-analyzer run a program or turn on what the hub turns off: cargo's config (a `rustc` or a wrapper), a
    /// toolchain file (a `path` toolchain), rust-analyzer's own config (review r1, B2).
    pub fn names_programs(&self, root: &Path) -> Option<PathBuf> {
        let top = self
            .serves
            .iter()
            .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
            .filter(|d| root.starts_with(d))
            .max_by_key(|d| d.components().count())?;
        let upto = top.components().count();
        for dir in root
            .ancestors()
            .take_while(|d| d.components().count() >= upto)
        {
            for name in PROGRAM_FILES {
                let f = dir.join(name);
                if std::fs::symlink_metadata(&f).is_ok() {
                    return Some(f);
                }
            }
        }
        // Below the root too, as git sees it (what an ignore file names is not read by rust-analyzer either), within a
        // bound: a workspace too large to look through is refused.
        let mut seen = 0u64;
        let mut w = ignore::WalkBuilder::new(root);
        w.hidden(false)
            .git_ignore(true)
            .git_global(false)
            .git_exclude(true)
            .parents(false)
            .require_git(false)
            .follow_links(false)
            .filter_entry(|e| e.file_name() != ".git");
        for e in w.build().flatten() {
            seen += 1;
            if seen > BELOW_MOST {
                return Some(root.join(format!("(more than {BELOW_MOST} files to look through)")));
            }
            let name = e.file_name().to_str().unwrap_or("");
            if PROGRAM_FILES_BELOW.contains(&name) {
                return Some(e.path().to_path_buf());
            }
        }
        None
    }

    /// The broker's name for `language` on `root`: the language and a hash of the root.
    fn name(language: &str, root: &Path) -> String {
        let h = Sha256::digest(root.as_os_str().as_encoded_bytes());
        let hex: String = h.iter().take(6).map(|b| format!("{b:02x}")).collect();
        format!("{language}-{hex}")
    }

    /// The broker's config file's text: the language's command, settings and limits, on `root`, at `socket`.
    fn broker_file(lang: &Lang, language: &str, root: &Path, socket: &Path) -> String {
        let mut t = toml::Table::new();
        t.insert("command".into(), toml::Value::from(lang.command.clone()));
        t.insert("root".into(), toml::Value::from(root.display().to_string()));
        t.insert(
            "socket".into(),
            toml::Value::from(socket.display().to_string()),
        );
        let _ = language;
        t.insert(
            "languages".into(),
            toml::Value::from(lang.languages.clone()),
        );
        if let Some(r) = &lang.ready {
            t.insert("ready".into(), toml::Value::from(r.clone()));
        }
        if let Some(i) = &lang.initialize_from {
            t.insert("initialize_from".into(), toml::Value::from(i.clone()));
        }
        let rust = lang.is_rust();
        if rust {
            // The broker tells it of `.rs` files alone (review r1, B2).
            t.insert("watch".into(), toml::Value::from(vec!["rs".to_string()]));
            // ...and its watchers are the broker's to register, or it watches the root itself (review r2, B1).
            t.insert("watch_offered".into(), toml::Value::from(true));
        } else if !lang.watch.is_empty() {
            t.insert("watch".into(), toml::Value::from(lang.watch.clone()));
        }
        if let Some(s) = lang.start_timeout_secs {
            t.insert("start_timeout_secs".into(), toml::Value::from(s as i64));
        }
        let mut env: toml::Table = lang
            .env
            .iter()
            .map(|(k, v)| (k.clone(), toml::Value::from(v.clone())))
            .collect();
        if rust {
            // Cargo's own load runs a workspace config's rustc and wrapper (measured): the environment names them, which
            // a config file cannot override, and no flags or network (review r1, B2).
            let mut guard: Vec<(&str, String)> = vec![
                ("RUSTC_WRAPPER", String::new()),
                ("RUSTC_WORKSPACE_WRAPPER", String::new()),
                ("CARGO_BUILD_RUSTC_WRAPPER", String::new()),
                ("RUSTFLAGS", String::new()),
                ("CARGO_ENCODED_RUSTFLAGS", String::new()),
                ("CARGO_NET_OFFLINE", "true".into()),
            ];
            if let Some((dir, name)) = &lang.toolchain {
                let rustc = dir.join("bin/rustc").display().to_string();
                guard.push(("RUSTC", rustc.clone()));
                guard.push(("CARGO_BUILD_RUSTC", rustc));
                guard.push(("RUSTUP_TOOLCHAIN", name.clone()));
                let path = env
                    .get("PATH")
                    .and_then(toml::Value::as_str)
                    .unwrap_or("/usr/bin:/bin")
                    .to_string();
                guard.push(("PATH", format!("{}:{path}", dir.join("bin").display())));
            }
            for (k, v) in guard {
                env.insert(k.into(), toml::Value::from(v));
            }
        }
        if !env.is_empty() {
            t.insert("env".into(), toml::Value::Table(env));
        }
        if !lang.settings.is_empty() {
            t.insert("settings".into(), toml::Value::Table(lang.settings.clone()));
        }
        toml::to_string(&t).unwrap_or_default()
    }
}

/// Every Rust language of a hub's file held to running nothing of a workspace's own (review r1, B2): build scripts,
/// proc macros and the check after a save said off (rust-analyzer's own default runs all three); its files watched
/// through the broker (`.rs` alone), so a config file written after its start is not read until a restart, whose
/// admission refuses it; and a rust-analyzer that is a toolchain's own, so its cargo and rustc are that toolchain's.
fn held_to_nothing(languages: &BTreeMap<String, Lang>) -> Result<()> {
    let off = |l: &Lang, path: &[&str]| setting(&l.settings, path) == Some(false);
    for (name, l) in languages.iter().filter(|(_, l)| l.is_rust()) {
        if setting_str(&l.settings, &["rust-analyzer", "files", "watcher"]) != Some("client") {
            bail!(
                "languages.{name}: a hub's rust-analyzer watches through the broker: files.watcher = \"client\""
            );
        }
        if l.command.iter().any(|c| c.contains("rust-analyzer")) && l.toolchain.is_none() {
            bail!(
                "languages.{name}.command: a toolchain's own rust-analyzer (.../toolchains/<name>/bin/rust-analyzer), \
                 so its cargo and rustc are that toolchain's"
            );
        }
        let all_off = off(l, &["rust-analyzer", "cargo", "buildScripts", "enable"])
            && off(l, &["rust-analyzer", "procMacro", "enable"])
            && off(l, &["rust-analyzer", "checkOnSave"]);
        if !all_off {
            bail!(
                "a hub's rust-analyzer runs with cargo.buildScripts.enable, procMacro.enable and checkOnSave false: its \
                 workspaces are not reviewed code"
            );
        }
    }
    Ok(())
}

/// The string at the key `path` of `t`, nested as TOML reads a dotted key.
fn setting_str<'a>(t: &'a toml::Table, path: &[&str]) -> Option<&'a str> {
    let (last, tables) = path.split_last()?;
    let mut table = t;
    for k in tables {
        table = table.get(*k)?.as_table()?;
    }
    table.get(*last)?.as_str()
}

/// The toolchain a command's binary is in: `<dir>/bin/<binary>` where `<dir>`'s parent is `toolchains`.
fn toolchain_of(command: &[String]) -> Option<(PathBuf, String)> {
    let bin = Path::new(command.first()?).parent()?;
    let dir = bin.parent()?;
    let name = dir.file_name()?.to_str()?.to_string();
    let under = dir.parent()?.file_name()? == "toolchains";
    (bin.file_name()? == "bin" && under).then(|| (dir.to_path_buf(), name))
}

/// The boolean at the key `path` of `t`, nested as TOML reads a dotted key; none when it is not there or not a boolean.
fn setting(t: &toml::Table, path: &[&str]) -> Option<bool> {
    let (last, tables) = path.split_last()?;
    let mut table = t;
    for k in tables {
        table = table.get(*k)?.as_table()?;
    }
    table.get(*last)?.as_bool()
}

/// One broker the hub started.
struct Broker {
    info: HubBroker,
    /// Its requests when last looked at.
    requests: u64,
    /// Its process, when it is the hub's own child.
    child: Option<tokio::process::Child>,
}

/// The hub's state, shared by its connections and its idle check.
pub struct Hub {
    cfg: HubConfig,
    brokers: Mutex<BTreeMap<String, Broker>>,
    /// One start at a time.
    starting: tokio::sync::Mutex<()>,
}

fn now_ms() -> u64 {
    theseus_protocol::now_unix_ms()
}

impl Hub {
    pub fn new(cfg: HubConfig) -> Arc<Self> {
        Arc::new(Self {
            cfg,
            brokers: Mutex::default(),
            starting: tokio::sync::Mutex::new(()),
        })
    }

    fn brokers(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Broker>> {
        self.brokers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What the hub says of itself.
    pub fn status(&self) -> HubStatus {
        HubStatus {
            version: env!("CARGO_PKG_VERSION").into(),
            serves: self.cfg.serves.clone(),
            memory_budget_mib: self.cfg.memory_budget_mib,
            idle_secs: self.cfg.idle.as_secs(),
            brokers: self.brokers().values().map(|b| b.info.clone()).collect(),
        }
    }

    /// The broker for `ask`, started if none runs: its socket, or the hub's refusal in words.
    pub async fn serve(&self, ask: HubAsk) -> std::result::Result<Served, String> {
        let root = self.cfg.admit(&ask.language, &ask.root)?;
        let name = HubConfig::name(&ask.language, &root);
        let socket = self.cfg.dir.join(format!("{name}.sock"));
        // A running one is answered at once, never behind another's start (review r1, S4); a record is forgotten only
        // under the lock, never one that is starting (review r2, S1).
        if self.running_now(&name, &socket) {
            return Ok(Served {
                socket,
                name,
                started: false,
            });
        }
        let _one = self.starting.lock().await;
        if self.running(&name, &socket) {
            return Ok(Served {
                socket,
                name,
                started: false,
            });
        }
        let lang = self.cfg.languages[&ask.language].clone();
        self.make_room(lang.memory_max_mib, &name).await?;
        self.start(&name, &ask.language, &lang, &root, &socket)
            .await?;
        Ok(Served {
            socket,
            name,
            started: true,
        })
    }

    /// Whether the broker `name` runs and answers now, a use being activity; nothing is forgotten here.
    fn running_now(&self, name: &str, socket: &Path) -> bool {
        let mut all = self.brokers();
        let Some(b) = all.get_mut(name) else {
            return false;
        };
        let alive = b
            .child
            .as_mut()
            .is_none_or(|c| c.try_wait().ok().flatten().is_none());
        let up = alive && std::os::unix::net::UnixStream::connect(socket).is_ok();
        if up {
            b.info.active_at_ms = now_ms();
        }
        up
    }

    /// Whether the broker `name` runs (its process, when it is the hub's child, and its socket); one that does not is
    /// forgotten (under the start lock: none is starting). A use is activity.
    fn running(&self, name: &str, socket: &Path) -> bool {
        let mut all = self.brokers();
        let alive = all.get_mut(name).is_some_and(|b| {
            b.child
                .as_mut()
                .is_none_or(|c| c.try_wait().ok().flatten().is_none())
        });
        // Answering on its socket: a killed broker leaves the file behind (review r1, N5).
        if alive && std::os::unix::net::UnixStream::connect(socket).is_ok() {
            if let Some(b) = all.get_mut(name) {
                b.info.active_at_ms = now_ms();
            }
            return true;
        }
        all.remove(name);
        false
    }

    /// Stop the brokers idle longest until `want` MiB more fit the budget; refused when they cannot.
    async fn make_room(&self, want: u64, name: &str) -> std::result::Result<(), String> {
        loop {
            let (used, oldest) = {
                let all = self.brokers();
                let used: u64 = all.values().map(|b| b.info.memory_max_mib).sum();
                let oldest = all
                    .values()
                    .filter(|b| b.info.name != name)
                    .min_by_key(|b| b.info.active_at_ms)
                    .map(|b| b.info.name.clone());
                (used, oldest)
            };
            if used + want <= self.cfg.memory_budget_mib {
                return Ok(());
            }
            match oldest {
                Some(o) => {
                    self.stop(&o, "to make room within the hub's memory budget")
                        .await
                }
                None => {
                    return Err(format!(
                        "starting it ({want} MiB) would pass the hub's memory budget of {} MiB",
                        self.cfg.memory_budget_mib
                    ))
                }
            }
        }
    }

    /// Start a broker: its config written, then the broker, then a wait for its socket.
    async fn start(
        &self,
        name: &str,
        language: &str,
        lang: &Lang,
        root: &Path,
        socket: &Path,
    ) -> std::result::Result<(), String> {
        // A socket a dead broker left is no sign of a new one (review r2, S5).
        if std::os::unix::net::UnixStream::connect(socket).is_err() {
            let _ = std::fs::remove_file(socket);
        }
        let file = self.write_file(name, lang, language, root, socket)?;
        let child = self.launch(name, lang, &file).await?;
        let info = HubBroker {
            name: name.to_string(),
            language: language.to_string(),
            root: root.to_path_buf(),
            socket: socket.to_path_buf(),
            memory_max_mib: lang.memory_max_mib,
            started_at_ms: now_ms(),
            active_at_ms: now_ms(),
        };
        self.brokers().insert(
            name.to_string(),
            Broker {
                info,
                requests: 0,
                child,
            },
        );
        let within = Duration::from_secs(lang.start_timeout_secs.unwrap_or(60).min(120));
        let t = tokio::time::Instant::now();
        while std::os::unix::net::UnixStream::connect(socket).is_err() {
            let gone = self.brokers().get_mut(name).is_some_and(|b| {
                b.child
                    .as_mut()
                    .is_some_and(|c| c.try_wait().ok().flatten().is_some())
            });
            if gone || t.elapsed() > within {
                self.stop(name, "it did not come up").await;
                return Err(format!(
                    "the server for {language} on {} did not come up within {} s",
                    root.display(),
                    within.as_secs()
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        eprintln!(
            "theseus-lspd hub: started {name} for {language} on {}",
            root.display()
        );
        Ok(())
    }

    /// The broker's config file, written anew under the hub's own directory (0700), mode 0600.
    fn write_file(
        &self,
        name: &str,
        lang: &Lang,
        language: &str,
        root: &Path,
        socket: &Path,
    ) -> std::result::Result<PathBuf, String> {
        use std::io::Write;
        let dir = &self.cfg.dir;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let file = dir.join(format!("{name}.toml"));
        let _ = std::fs::remove_file(&file);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        f.write_all(HubConfig::broker_file(lang, language, root, socket).as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(file)
    }

    /// Start the broker on `file`: the hub's child, or a transient unit with the language's memory limit.
    async fn launch(
        &self,
        name: &str,
        lang: &Lang,
        file: &Path,
    ) -> std::result::Result<Option<tokio::process::Child>, String> {
        let lspd = self.cfg.lspd.display().to_string();
        if self.cfg.launch == Launch::Direct {
            let mut c = tokio::process::Command::new(&lspd);
            c.arg("--config")
                .arg(file)
                .kill_on_drop(true)
                .stdin(std::process::Stdio::null());
            return Ok(Some(
                c.spawn().map_err(|e| format!("starting {lspd}: {e}"))?,
            ));
        }
        let unit = format!("theseus-lsp-hub-{name}");
        let mut c = tokio::process::Command::new("systemd-run");
        c.args(["--user", "--collect", "--quiet", "--unit", &unit])
            .arg(format!("--property=MemoryMax={}M", lang.memory_max_mib))
            .args([
                "--property=MemorySwapMax=0",
                "--property=OOMPolicy=stop",
                "--property=NoNewPrivileges=yes",
                "--property=UMask=0077",
                "--property=KillMode=control-group",
                "--property=PrivateUsers=yes",
            ])
            .arg(format!(
                "--property=InaccessiblePaths={}",
                hidden(&self.cfg).join(" ")
            ))
            .arg(&lspd)
            .arg("--config")
            .arg(file)
            .stdin(std::process::Stdio::null());
        let out = c.output().await.map_err(|e| format!("systemd-run: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "systemd-run could not start {unit}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(None)
    }

    /// Stop the broker `name`, which this hub started, and forget it.
    async fn stop(&self, name: &str, why: &str) {
        let Some(mut b) = self.brokers().remove(name) else {
            return;
        };
        match b.child.as_mut() {
            Some(c) => {
                // Its stop first, so it ends its server with it; then a kill.
                if let Some(pid) = c.id() {
                    // SAFETY: a plain signal to this hub's own child, not yet reaped.
                    unsafe {
                        libc::kill(pid as libc::pid_t, libc::SIGTERM);
                    }
                }
                if tokio::time::timeout(Duration::from_secs(15), c.wait())
                    .await
                    .is_err()
                {
                    let _ = c.start_kill();
                    let _ = tokio::time::timeout(Duration::from_secs(5), c.wait()).await;
                }
            }
            None => {
                let unit = format!("theseus-lsp-hub-{name}.service");
                let _ = tokio::process::Command::new("systemctl")
                    .args(["--user", "stop", &unit])
                    .output()
                    .await;
            }
        }
        let _ = std::fs::remove_file(self.cfg.dir.join(format!("{name}.toml")));
        eprintln!("theseus-lspd hub: stopped {name} ({why})");
    }

    /// One look at every broker: a request since the last look is activity; one idle past the limit is stopped, as is
    /// one whose process ended.
    pub async fn look(&self) {
        let names: Vec<(String, PathBuf, String, PathBuf)> = self
            .brokers()
            .values()
            .map(|b| {
                let i = &b.info;
                (
                    i.name.clone(),
                    i.socket.clone(),
                    i.language.clone(),
                    i.root.clone(),
                )
            })
            .collect();
        for (name, socket, language, root) in names {
            // A Rust workspace that has gained a file naming programs since its start is no longer served.
            let rust = self.cfg.languages.get(&language).is_some_and(Lang::is_rust);
            if let Some(f) = rust.then(|| self.cfg.names_programs(&root)).flatten() {
                self.stop(&name, &format!("{} appeared", f.display())).await;
                continue;
            }
            let requests = crate::status(&socket)
                .await
                .ok()
                .and_then(|v| v.get("requests").and_then(Value::as_u64));
            let idle = {
                let mut all = self.brokers();
                let Some(b) = all.get_mut(&name) else {
                    continue;
                };
                if let Some(n) = requests.filter(|n| *n != b.requests) {
                    b.requests = n;
                    b.info.active_at_ms = now_ms();
                }
                // One still within its start is not dead yet (review r2, S2).
                let starting = now_ms().saturating_sub(b.info.started_at_ms) < 120_000;
                let dead = requests.is_none()
                    && !starting
                    && std::os::unix::net::UnixStream::connect(&socket).is_err();
                let quiet = now_ms().saturating_sub(b.info.active_at_ms)
                    >= self.cfg.idle.as_millis() as u64;
                dead || quiet
            };
            if idle {
                self.stop(&name, "idle").await;
            }
        }
    }

    /// One connection: one request, one answer.
    async fn answer(self: &Arc<Self>, mut stream: UnixStream) {
        // SAFETY: getuid(2) takes nothing and cannot fail.
        let me = unsafe { libc::getuid() };
        if !stream.peer_cred().is_ok_and(|c| c.uid() == me) {
            return;
        }
        let body = {
            let mut r = BufReader::new(&mut stream);
            match tokio::time::timeout(
                Duration::from_secs(10),
                framing::read_message(&mut r, 1 << 20),
            )
            .await
            {
                Ok(Ok(Some(b))) => b,
                _ => return,
            }
        };
        let reply = match serde_json::from_slice(&body).map(jsonrpc::classify) {
            Ok(Ok(Incoming::Request { id, method, params })) => match method.as_str() {
                HUB_SERVE => match serde_json::from_value::<HubAsk>(params) {
                    Ok(ask) => match self.serve(ask).await {
                        Ok(s) => jsonrpc::response(id, json!(s)),
                        Err(why) => jsonrpc::error_response(id, HUB_REFUSED, &why),
                    },
                    Err(e) => {
                        jsonrpc::error_response(id, jsonrpc::code::INVALID_PARAMS, &e.to_string())
                    }
                },
                HUB_STATUS => jsonrpc::response(id, json!(self.status())),
                m => jsonrpc::error_response(
                    id,
                    jsonrpc::code::METHOD_NOT_FOUND,
                    &format!("the hub offers no {m}"),
                ),
            },
            _ => jsonrpc::error_response(
                Value::Null,
                jsonrpc::code::INVALID_REQUEST,
                "one request, framed as LSP",
            ),
        };
        let _ = framing::write_message(&mut stream, reply.to_string().as_bytes()).await;
    }

    /// What an earlier run of the hub left (it ended without stopping its brokers: a kill, a crash): each broker config
    /// in its directory is a broker it no longer counts, so its unit is stopped and its files go. The budget stays true.
    pub async fn clean_left(&self) {
        let Ok(dir) = std::fs::read_dir(&self.cfg.dir) else {
            return;
        };
        for e in dir.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "toml") {
                continue;
            }
            let Some(name) = p.file_stem().and_then(|n| n.to_str()).map(String::from) else {
                continue;
            };
            if self.cfg.launch == Launch::Systemd {
                let unit = format!("theseus-lsp-hub-{name}.service");
                let _ = tokio::process::Command::new("systemctl")
                    .args(["--user", "stop", &unit])
                    .output()
                    .await;
            }
            let _ = std::fs::remove_file(&p);
            let _ = std::fs::remove_file(self.cfg.dir.join(format!("{name}.sock")));
            eprintln!("theseus-lspd hub: stopped {name}, left by an earlier run");
        }
    }

    /// Stop every broker this hub started (its own end).
    pub async fn stop_all(&self) {
        let names: Vec<String> = self.brokers().keys().cloned().collect();
        for n in names {
            self.stop(&n, "the hub stops").await;
        }
    }
}

/// What a broker the hub starts may not see: keys and Theseus's own state, as the configured services' unit says, and
/// every folder the hub's file says it never serves (review r1, S5).
fn hidden(cfg: &HubConfig) -> Vec<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut out: Vec<String> = [
        ".ssh",
        ".gnupg",
        ".aws",
        ".config/gh",
        ".config/op",
        ".theseus",
    ]
    .iter()
    .map(|p| format!("-{home}/{p}"))
    .collect();
    out.push("-/etc/theseus".into());
    out.extend(cfg.never.iter().map(|p| format!("-{}", p.display())));
    out
}

/// Serve the hub until `stop` ends: its socket, its connections, and its look at its brokers every `look`.
pub async fn run(cfg: HubConfig, stop: impl std::future::Future<Output = ()>) -> Result<()> {
    let socket = crate::Socket::open(&cfg.socket)?;
    eprintln!(
        "theseus-lspd {} hub: serves {} at {}",
        env!("CARGO_PKG_VERSION"),
        cfg.serves
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", "),
        cfg.socket.display()
    );
    let every = cfg.look;
    let hub = Hub::new(cfg);
    hub.clean_left().await;
    let mut tick = tokio::time::interval(every);
    tokio::pin!(stop);
    loop {
        tokio::select! {
            _ = &mut stop => break,
            _ = tick.tick() => hub.look().await,
            got = socket.listener.accept() => {
                if let Ok((s, _)) = got {
                    let h = hub.clone();
                    tokio::spawn(async move { h.answer(s).await });
                }
            }
        }
    }
    hub.stop_all().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUST_OFF: &str =
        "cargo.buildScripts.enable = false\nprocMacro.enable = false\ncheckOnSave = false\n";

    fn cfg(dir: &Path, extra: &str) -> Result<HubConfig> {
        let file = dir.join("hub.toml");
        std::fs::write(
            &file,
            format!(
                "socket = \"{d}/run/hub.sock\"\nserves = [\"{d}/projects\"]\nmemory_budget_mib = 3000\n\
                 launch = \"direct\"\nlspd = \"/bin/true\"\n{extra}\n\
                 [languages.rust]\ncommand = [\"/t/toolchains/one/bin/rust-analyzer\"]\nmemory_max_mib = 2000\n\
                 [languages.rust.settings.rust-analyzer]\n{RUST_OFF}files.watcher = \"client\"\n\
                 [languages.python]\ncommand = [\"/bin/ty\", \"server\"]\nmemory_max_mib = 500\n",
                d = dir.display()
            ),
        )?;
        let home = dir.join("home").display().to_string();
        HubConfig::load(&file, &|k| match k {
            "HOME" => Some(home.clone()),
            _ => None,
        })
    }

    /// A hub file with one Rust language of `command` and `settings`, as the hub loads it.
    fn rust_only(dir: &Path, command: &str, settings: &str) -> Result<HubConfig> {
        let file = dir.join("one.toml");
        std::fs::write(
            &file,
            format!(
                "socket = \"/x/h.sock\"\nserves = [\"/x\"]\nmemory_budget_mib = 100\n[languages.rust]\n\
                 command = [\"{command}\"]\nmemory_max_mib = 50\n[languages.rust.settings.rust-analyzer]\n{settings}"
            ),
        )?;
        HubConfig::load(&file, &|k| (k == "HOME").then(|| "/h".into()))
    }

    #[test]
    fn a_hub_serves_its_folders_alone_and_never_runs_a_build_script() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path().canonicalize().unwrap();
        for p in [
            "projects/game",
            "projects/game/sub",
            "elsewhere",
            "home/.theseus/x",
        ] {
            std::fs::create_dir_all(d.join(p)).unwrap();
        }
        let c = cfg(&d, "").unwrap();
        assert_eq!(c.refuses("rust", &d.join("projects/game")), None);
        assert_eq!(c.refuses("python", &d.join("projects/game/sub")), None);
        for (lang, root, why) in [
            ("go", d.join("projects/game"), "no server for go"),
            ("rust", d.join("elsewhere"), "not a folder this hub serves"),
            ("rust", d.join("projects"), "not a folder this hub serves"),
            ("rust", d.join("projects/none"), "is not there"),
            (
                "rust",
                d.join("projects/game/../../elsewhere"),
                "not a folder this hub serves",
            ),
            (
                "rust",
                PathBuf::from("projects/game"),
                "not an absolute path",
            ),
            ("rust", PathBuf::from("/etc"), "system folder"),
        ] {
            let got = c.refuses(lang, &root).unwrap_or_default();
            assert!(got.contains(why), "{lang} {}: {got}", root.display());
        }
        // The root judged is the one used: as it resolved.
        assert_eq!(
            c.admit("rust", &d.join("projects/game/sub/..")),
            Ok(d.join("projects/game"))
        );
        // A served folder that holds a folder the hub never serves.
        let mut c2 = cfg(&d, "").unwrap();
        c2.serves = vec![d.join("home")];
        assert!(c2
            .refuses("rust", &d.join("home/.theseus/x"))
            .unwrap()
            .contains("never serves"));

        // A workspace that has, or sits in a folder up to the served one that has, what can name programs (review r1, B2).
        for (at, f) in [
            ("projects/game/sub", "rust-analyzer.toml"),
            ("projects/game", ".cargo/config.toml"),
            ("projects/game", ".cargo/config"),
            ("projects", "rust-toolchain.toml"),
            ("projects/game/sub", "rust-project.json"),
            ("projects/game/sub/deep/er", "rust-analyzer.toml"),
        ] {
            let p = d.join(at).join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
            let got = c
                .refuses("rust", &d.join("projects/game/sub"))
                .unwrap_or_default();
            assert!(got.contains("can name programs"), "{at}/{f}: {got}");
            assert!(
                c.refuses("python", &d.join("projects/game/sub")).is_none(),
                "{f}: Rust's rule alone"
            );
            std::fs::remove_file(&p).unwrap();
        }
        assert_eq!(c.refuses("rust", &d.join("projects/game/sub")), None);
    }

    /// The broker file: the language's settings, root and socket; for Rust its watch and the guard (review r1, B2).
    #[test]
    fn a_rust_broker_file_carries_its_watch_and_the_guard() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path().canonicalize().unwrap();
        let c = cfg(&d, "").unwrap();
        let t = HubConfig::broker_file(
            &c.languages["rust"],
            "rust",
            &d.join("projects/game"),
            &d.join("s.sock"),
        );
        let parsed: toml::Table = toml::from_str(&t).unwrap();
        assert_eq!(parsed["languages"].as_array().unwrap().len(), 1);
        assert!(
            t.contains("buildScripts") && t.contains("projects/game"),
            "{t}"
        );
        assert_eq!(
            parsed["watch"].as_array().unwrap().len(),
            1,
            "the broker tells it of .rs files alone"
        );
        assert_eq!(
            parsed["watch_offered"].as_bool(),
            Some(true),
            "and its watchers are the broker's"
        );
        let env = parsed["env"].as_table().unwrap();
        assert_eq!(env["RUSTC_WRAPPER"].as_str(), Some(""), "{t}");
        assert_eq!(env["RUSTC"].as_str(), Some("/t/toolchains/one/bin/rustc"));
        assert_eq!(env["RUSTUP_TOOLCHAIN"].as_str(), Some("one"));
        assert!(env["PATH"]
            .as_str()
            .unwrap()
            .starts_with("/t/toolchains/one/bin:"));
        let py = HubConfig::broker_file(
            &c.languages["python"],
            "python",
            &d.join("projects/game"),
            &d.join("p.sock"),
        );
        assert!(!py.contains("RUSTC"), "{py}");
        assert_eq!(
            HubConfig::name("rust", Path::new("/a")),
            HubConfig::name("rust", Path::new("/a"))
        );
        assert_ne!(
            HubConfig::name("rust", Path::new("/a")),
            HubConfig::name("rust", Path::new("/b"))
        );
    }

    /// A rust-analyzer whose build scripts, macros or check after a save are on, or not said off (its own default is
    /// on); whose files it watches itself; or that is no toolchain's own: refused at load (review r1, B2).
    #[test]
    fn a_hubs_rust_analyzer_is_held_to_running_nothing() {
        let d = tempfile::tempdir().unwrap();
        let tc = "/t/toolchains/one/bin/rust-analyzer";
        let watch = "files.watcher = \"client\"\n";
        for settings in [
            "cargo.buildScripts.enable = true\nprocMacro.enable = false\ncheckOnSave = false\n",
            "cargo.buildScripts.enable = false\ncheckOnSave = false\n",
            "cargo.buildScripts.enable = false\nprocMacro.enable = false\n",
            "",
        ] {
            let err = rust_only(d.path(), tc, &format!("{settings}{watch}")).unwrap_err();
            assert!(
                format!("{err:#}")
                    .contains("buildScripts.enable, procMacro.enable and checkOnSave false"),
                "{settings}: {err:#}"
            );
        }
        let err = rust_only(
            d.path(),
            tc,
            &format!("{RUST_OFF}files.watcher = \"server\"\n"),
        )
        .unwrap_err();
        assert!(
            format!("{err:#}").contains("watches through the broker"),
            "{err:#}"
        );
        let err =
            rust_only(d.path(), "/b/rust-analyzer", &format!("{RUST_OFF}{watch}")).unwrap_err();
        assert!(
            format!("{err:#}").contains("a toolchain's own rust-analyzer"),
            "{err:#}"
        );
        rust_only(d.path(), tc, &format!("{RUST_OFF}{watch}")).unwrap();
    }
}

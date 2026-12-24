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
//! - **What a broker may not see** ([`HubConfig::hidden_for`], issue 145): keys and Theseus's state always, and every
//!   folder the hub never serves, except what that broker itself must read (its own binary, its config in the hub's
//!   directory, its server's binary, toolchain and `PATH`): such a folder is hidden entry by entry, the entries that lead
//!   to what it needs left whole. Its unit runs with `PrivateUsers=yes`, without which a user manager does not enforce
//!   any of it (systemd 249, measured).
//! - **Which languages** (issue 161): the three known by name, and any a person adds: a table of its file with the
//!   `extensions` of its files and the `root_files` that mark a project. The hub writes what it has beside its socket
//!   (`theseus_lsp::known`), where Theseus looks when it meets an extension it does not know.
//! - **A new program** ([`Program`], issue 161): when its program's file is another than the one it started from, and it holds
//!   no server, the hub becomes the new one in place: the same process and the same listening socket, so no ask is lost
//!   and no warm server is stopped for it.
//! - **A start that fails is said at once** ([`HUB_FAILED`], issue 145): the broker's end (its unit's or its process's
//!   exit, and the first lines of its journal or its error output), with its record gone from the status and the
//!   budget; never a wait for the client's bound.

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
    HubAsk, HubBroker, HubStatus, Served, HUB_FAILED, HUB_REFUSED, HUB_SERVE, HUB_STATUS,
};
use theseus_lsp::framing;
use theseus_lsp::jsonrpc::{self, Incoming};
use theseus_lsp::known::{file_beside, known, Language, KNOWN};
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
    /// The start of its brokers' unit names ([`UNIT_PREFIX`] by default): another for a second hub, or a test's.
    #[serde(default)]
    unit_prefix: Option<String>,
    languages: BTreeMap<String, LangFile>,
}

/// The start of a broker's unit name, `theseus-lsp-hub-<language>-<hash>`.
pub const UNIT_PREFIX: &str = "theseus-lsp-hub-";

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
    /// [`MEMORY_MAX_MIB`] by default, or the whole budget where that is less.
    #[serde(default)]
    memory_max_mib: Option<u64>,
    /// The extensions of its files, without the dot: for a language not known by name.
    #[serde(default)]
    extensions: Vec<String>,
    /// The files that mark a project's root, the first found going up: for a language not known by name.
    #[serde(default)]
    root_files: Vec<String>,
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

/// A server's memory limit where its language names none.
const MEMORY_MAX_MIB: u64 = 2048;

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
    /// Its files, and what marks a project of it, as a client is told ([`theseus_lsp::known`]).
    pub files: Language,
    languages: Vec<String>,
    ready: Option<String>,
    initialize_from: Option<String>,
    watch: Vec<String>,
    start_timeout_secs: Option<u64>,
    env: BTreeMap<String, String>,
    settings: toml::Table,
    /// A rust-analyzer's toolchain: its directory and name, from its command's path.
    toolchain: Option<(PathBuf, String)>,
    /// What its broker must read beyond the hub's own (issue 145): its command's binary, as named and as it resolves, its
    /// toolchain, and each folder of its `PATH`.
    needs: Vec<PathBuf>,
    /// Whether its command is a rust-analyzer, under whatever name.
    analyzer: bool,
    /// Whether it is held to the rules for Rust: by its name, its languages or its command.
    rust: bool,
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
        // It is part of a unit's name and of a file's.
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        {
            bail!("languages.{name:?}: a language's name is letters, digits, '-' and '_'");
        }
        let memory_max_mib = l.memory_max_mib.unwrap_or(MEMORY_MAX_MIB.min(budget));
        if memory_max_mib == 0 || memory_max_mib > budget {
            bail!("languages.{name}.memory_max_mib must be within memory_budget_mib");
        }
        let plain = |s: &String| !(s.is_empty() || s.starts_with('.') || s.contains('/'));
        if let Some(e) = l.extensions.iter().find(|e| !plain(e)) {
            bail!("languages.{name}.extensions: {e:?} must be an extension without its dot");
        }
        let taken = |e: &&String| KNOWN.iter().any(|k| k.extensions.contains(&e.as_str()));
        if let Some(e) = l
            .extensions
            .iter()
            .find(taken)
            .filter(|_| known(name).is_none())
        {
            bail!("languages.{name}.extensions: {e:?} is a language's this knows by name: change that one's table");
        }
        if let Some(f) = l
            .root_files
            .iter()
            .find(|f| f.is_empty() || f.contains('/'))
        {
            bail!("languages.{name}.root_files: {f:?} must be a file's name");
        }
        let (files, watch) = match known(name) {
            Some(_) if !(l.extensions.is_empty() && l.root_files.is_empty()) => bail!(
                "languages.{name}: its files and its projects are known: leave out extensions and root_files"
            ),
            Some(k) => (k.language(), l.watch),
            // One a person added: its server is told of its files and of what marks its projects, if the entry says no other.
            None => {
                let ends = |f: &String| Some(f.rsplit_once('.')?.1.to_string());
                let mut watch = l.watch;
                if watch.is_empty() {
                    watch = l.extensions.clone();
                    watch.extend(l.root_files.iter().filter_map(ends));
                    watch.sort();
                    watch.dedup();
                }
                let files = Language {
                    name: name.to_string(),
                    extensions: l.extensions,
                    root_files: l.root_files,
                };
                (files, watch)
            }
        };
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
        let mut needs = vec![PathBuf::from(&command[0])];
        needs.extend(toolchain.iter().map(|(d, _)| d.clone()));
        // An entry that is not absolute once expanded (as 1.1.0 took it) is nothing a broker could need from a folder.
        if let Some(path) = l.env.get("PATH") {
            needs.extend(path.split(':').filter_map(|d| expand(d).ok()));
        }
        let named = |p: &Path| p.to_string_lossy().contains("rust-analyzer");
        let analyzer = command.iter().any(|c| named(Path::new(c)))
            || Path::new(&command[0])
                .canonicalize()
                .is_ok_and(|p| named(&p));
        let rust = analyzer || name == "rust" || languages.iter().any(|l| l == "rust");
        Ok(Self {
            analyzer,
            rust,
            command,
            memory_max_mib,
            files,
            languages,
            ready: l.ready,
            initialize_from: l.initialize_from,
            watch,
            start_timeout_secs: l.start_timeout_secs,
            env: l.env,
            settings: l.settings,
            toolchain,
            needs,
        })
    }

    /// Whether it is rust-analyzer: by its language's name or its command, a link to one included (review r1, B2: a wrapper of
    /// another name is still held to the rules).
    fn is_rust(&self) -> bool {
        self.rust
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
    /// The home folder its file was read with: where the keys and the folders it never serves are.
    pub home: PathBuf,
    /// The start of its brokers' unit names.
    pub unit_prefix: String,
    /// The file it was read from; empty for one read from a text.
    pub file: PathBuf,
}

/// This process's program, by the name it was started from: once its file is replaced, the system knows it no more.
fn own_program() -> Result<PathBuf> {
    static AT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    AT.get_or_init(|| std::env::current_exe().ok())
        .clone()
        .context("the hub's own binary")
}

/// Why no hub serves projects in `dir`, or none: a system folder, a folder that holds the whole home `home`, or one of those it never
/// serves. Judged as it resolves.
pub fn never_serves(home: &Path, never: &[PathBuf], dir: &Path) -> Option<String> {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let at = canon(dir);
    if canon(home).starts_with(&at) {
        return Some(format!(
            "{} is too much: name the folders in it that hold your projects",
            dir.display()
        ));
    }
    if SYSTEM.iter().skip(1).any(|s| at.starts_with(s)) {
        return Some(format!("{} is a system folder", at.display()));
    }
    let of_home = NEVER_HOME.iter().map(|n| home.join(n));
    let kept = never
        .iter()
        .cloned()
        .chain(of_home)
        .find(|n| at.starts_with(canon(n)));
    kept.map(|n| {
        format!(
            "{} is in {}, where keys and settings are",
            dir.display(),
            n.display()
        )
    })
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

/// What no broker the hub starts may see, whatever it needs, under the home (issue 145): keys, and Theseus's own state.
/// A path a broker needs that is in one of them is refused when the hub's file is read.
const KEYS_HOME: [&str; 14] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".config/gh",
    ".config/op",
    ".theseus",
    ".docker",
    ".kube",
    ".netrc",
    ".git-credentials",
    ".npmrc",
    ".pypirc",
    ".cargo/credentials",
    ".cargo/credentials.toml",
];

/// The same outside the home: Theseus's configuration.
const KEYS_ELSEWHERE: [&str; 1] = ["/etc/theseus"];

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
        let c = Self::parse(&text, env).with_context(|| path.display().to_string())?;
        Ok(Self {
            file: path.to_path_buf(),
            ..c
        })
    }

    /// [`HubConfig::load`] of `text`.
    pub fn parse(text: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Self> {
        let f: File = toml::from_str(text).map_err(|e| crate::config::not_toml(text, &e))?;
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
            None => own_program()?,
        };
        let unit_prefix = f.unit_prefix.unwrap_or_else(|| UNIT_PREFIX.to_string());
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if unit_prefix.is_empty() || !unit_prefix.chars().all(plain) {
            bail!("unit_prefix = {unit_prefix:?}: letters, digits, '-' and '_' only");
        }
        if f.languages.is_empty() {
            bail!("no [languages.<name>]: the hub would start nothing");
        }
        let mut languages = BTreeMap::new();
        for (name, l) in f.languages {
            let lang = Lang::read(&name, l, f.memory_budget_mib, &expand)?;
            languages.insert(name, lang);
        }
        held_to_nothing(&languages)?;
        let mut of = BTreeMap::new();
        for (name, l) in &languages {
            for e in &l.files.extensions {
                if let Some(other) = of.insert(e.clone(), name).filter(|o| *o != name) {
                    bail!("languages.{name}.extensions: {e:?} is {other}'s already");
                }
            }
        }
        let dir = socket
            .parent()
            .context("the socket has no directory")?
            .join("hub");
        let home = PathBuf::from(home);
        seeable(&home, &never, &lspd, &dir, &languages)?;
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
            home,
            unit_prefix,
            file: PathBuf::new(),
        })
    }

    /// What a broker for `language` may not see (issue 145): the keys and Theseus's state, and every folder this hub never
    /// serves, but what that broker must read: its own binary, its config and socket in the hub's directory, its server's
    /// binary and toolchain, the folders of its `PATH`. A folder that holds one of those is hidden entry by entry, the
    /// entry that leads to it left whole (a toolchain or a package needs its siblings). Absolute paths; for a language the
    /// file does not have, the keys and the folders alone.
    pub fn hidden_for(&self, language: &str) -> Vec<PathBuf> {
        let mut needs: Vec<PathBuf> = vec![self.lspd.clone(), self.dir.clone()];
        if let Some(l) = self.languages.get(language) {
            needs.extend(l.needs.iter().cloned());
        }
        let needs: Vec<PathBuf> = needs.iter().flat_map(|p| resolved(p)).collect();
        let mut out = keys(&self.home);
        for wall in &self.never {
            out.extend(split(wall, &needs));
        }
        out.sort();
        out.dedup();
        // A path inside another on the list is hidden with it, and a unit is not given it twice.
        let all = out.clone();
        out.retain(|p| !all.iter().any(|q| q != p && p.starts_with(q)));
        out
    }

    /// Whether a hub of this file is reached and starts its brokers as one of `other`.
    fn starts_as(&self, other: &Self) -> bool {
        let of = |c: &Self| (c.socket.clone(), c.launch.clone(), c.unit_prefix.clone());
        of(self) == of(other)
    }

    /// Why a server started under `old` on `root` does not go on under this file: it is not served any more, or more is hidden now, and
    /// what a unit may see is fixed at its start.
    fn ends(&self, old: &Self, language: &str, root: &Path) -> Option<String> {
        let more = self.never.iter().any(|n| !old.never.contains(n));
        self.refuses(language, root)
            .or_else(|| more.then(|| "a folder is not to be seen any more".into()))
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
        // The broker reads `$` as the start of a name: a path's own is written so that it stays.
        let path = |p: &Path| crate::config::plain(&p.display().to_string());
        let mut command = lang.command.clone();
        command[0] = path(Path::new(&command[0]));
        t.insert("command".into(), toml::Value::from(command));
        t.insert("root".into(), toml::Value::from(path(root)));
        t.insert("socket".into(), toml::Value::from(path(socket)));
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
                let rustc = path(&dir.join("bin/rustc"));
                guard.push(("RUSTC", rustc.clone()));
                guard.push(("CARGO_BUILD_RUSTC", rustc));
                guard.push(("RUSTUP_TOOLCHAIN", name.clone()));
                let rest = env
                    .get("PATH")
                    .and_then(toml::Value::as_str)
                    .unwrap_or("/usr/bin:/bin")
                    .to_string();
                guard.push(("PATH", format!("{}:{rest}", path(&dir.join("bin")))));
            }
            for (k, v) in guard {
                env.insert(k.into(), toml::Value::from(v));
            }
        }
        // The hub stops it when nobody asks: it does not rest on its own as well.
        t.insert("rest".into(), toml::Value::from(false));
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
        if l.analyzer && l.toolchain.is_none() {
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
    /// Whether it is a rust-analyzer: held to more, whatever the file says since.
    rust: bool,
    /// Why it is to end, where it could not be stopped yet: it serves nobody new, and every look tries again.
    ending: Option<String>,
    /// Its process, when it is the hub's own child.
    child: Option<tokio::process::Child>,
}

/// A child broker's first error lines, as they are read: what a start that fails says.
type Said = Arc<Mutex<Vec<String>>>;

/// The most lines of a broker's journal or error output a failed start says.
const FIRST_LINES: usize = 5;

/// Why the hub serves no broker for an ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotServed {
    /// The ask itself: not a folder it serves, a language it has no server for, past its budget ([`HUB_REFUSED`]).
    Refused(String),
    /// The broker it started did not come up, and why ([`HUB_FAILED`], issue 145).
    Failed(String),
}

impl NotServed {
    /// Its words.
    pub fn words(&self) -> &str {
        match self {
            Self::Refused(w) | Self::Failed(w) => w,
        }
    }
}

/// The hub's state, shared by its connections and its idle check.
pub struct Hub {
    /// Its file as last read ([`Hub::read_again`]).
    cfg: Mutex<Arc<HubConfig>>,
    brokers: Mutex<BTreeMap<String, Broker>>,
    /// One start at a time.
    starting: tokio::sync::Mutex<()>,
    /// Connections being answered now.
    answering: std::sync::atomic::AtomicUsize,
}

fn now_ms() -> u64 {
    theseus_protocol::now_unix_ms()
}

impl Hub {
    pub fn new(cfg: HubConfig) -> Arc<Self> {
        Arc::new(Self {
            cfg: Mutex::new(Arc::new(cfg)),
            brokers: Mutex::default(),
            starting: tokio::sync::Mutex::new(()),
            answering: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    fn cfg(&self) -> Arc<HubConfig> {
        let c = self.cfg.lock();
        c.unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Its file, read again because it changed (issue 161): what is asked next goes by it. A running server stays as it was
    /// started, but one of a language or a folder that is no longer served is stopped, and all are when `never` has grown; one that is being
    /// started then is looked at when it is up ([`Hub::serve`]). Where the hub is reached and how it starts its brokers stay as they were until it
    /// is started again. A file that does not read changes nothing.
    async fn read_again(&self) {
        let old = self.cfg();
        let read = match HubConfig::load(&old.file, &|n| std::env::var(n).ok()) {
            Ok(c) => c,
            Err(e) => {
                eprintln!(
                    "theseus-lspd hub: its file changed and is not used, the last one stays: {e:#}"
                );
                return;
            }
        };
        if !read.starts_as(&old) {
            eprintln!("theseus-lspd hub: where it is reached, or how it starts its servers, changes when it is started again");
        }
        let new = Arc::new(HubConfig {
            socket: old.socket.clone(),
            dir: old.dir.clone(),
            launch: old.launch.clone(),
            unit_prefix: old.unit_prefix.clone(),
            ..read
        });
        *self
            .cfg
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = new.clone();
        // Said once it holds: a client asks again about what was refused before.
        if let Err(e) = say_languages(&new) {
            eprintln!("theseus-lspd hub: its languages could not be said: {e:#}");
        }
        let names: Vec<&str> = new.languages.keys().map(String::as_str).collect();
        eprintln!("theseus-lspd hub: its file changed: {}", names.join(", "));
        let gone: Vec<(String, String)> = (self.brokers().values())
            .filter_map(|b| {
                Some((
                    b.info.name.clone(),
                    new.ends(&old, &b.info.language, &b.info.root)?,
                ))
            })
            .collect();
        for (name, why) in gone {
            self.stop(&name, &why).await;
        }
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
            serves: self.cfg().serves.clone(),
            memory_budget_mib: self.cfg().memory_budget_mib,
            idle_secs: self.cfg().idle.as_secs(),
            brokers: self.brokers().values().map(|b| b.info.clone()).collect(),
        }
    }

    /// The broker for `ask`, started if none runs: its socket, or why not, in words. Its file may be read again while one starts: what was
    /// started then goes on only if it still may, and the ask is judged anew.
    pub async fn serve(&self, ask: HubAsk) -> std::result::Result<Served, NotServed> {
        loop {
            let cfg = self.cfg();
            let root = cfg
                .admit(&ask.language, &ask.root)
                .map_err(NotServed::Refused)?;
            let name = HubConfig::name(&ask.language, &root);
            let socket = cfg.dir.join(format!("{name}.sock"));
            let served = |started| Served {
                socket: socket.clone(),
                name: name.clone(),
                started,
            };
            // A running one is answered at once, never behind another's start (review r1, S4); a record is forgotten only
            // under the lock, never one that is starting (review r2, S1).
            if self.running_now(&name, &socket) {
                return Ok(served(false));
            }
            let _one = self.starting.lock().await;
            if !Arc::ptr_eq(&cfg, &self.cfg()) {
                continue;
            }
            let ending = self.brokers().get(&name).and_then(|b| b.ending.clone());
            if let Some(why) = ending {
                if !self.stop(&name, &why).await {
                    return Err(NotServed::Failed(format!(
                        "the last server for {} is to end ({why}) and could not be stopped",
                        root.display()
                    )));
                }
            }
            if self.running(&name, &socket) {
                return Ok(served(false));
            }
            let lang = &cfg.languages[&ask.language];
            self.make_room(&cfg, lang.memory_max_mib, &name)
                .await
                .map_err(NotServed::Refused)?;
            self.start(&cfg, &name, &ask.language, &root, &socket)
                .await
                .map_err(NotServed::Failed)?;
            let now = self.cfg();
            match now.ends(&cfg, &ask.language, &root) {
                Some(why) if !Arc::ptr_eq(&cfg, &now) => {
                    self.stop(&name, &why).await;
                }
                _ => return Ok(served(true)),
            }
        }
    }

    /// Whether the broker `name` runs and answers now, a use being activity; nothing is forgotten here.
    fn running_now(&self, name: &str, socket: &Path) -> bool {
        let mut all = self.brokers();
        let Some(b) = all.get_mut(name).filter(|b| b.ending.is_none()) else {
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
    async fn make_room(
        &self,
        cfg: &HubConfig,
        want: u64,
        name: &str,
    ) -> std::result::Result<(), String> {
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
            if used + want <= cfg.memory_budget_mib {
                return Ok(());
            }
            match oldest {
                Some(o) => {
                    let why = "to make room within the hub's memory budget";
                    if !self.stop(&o, why).await {
                        return Err(format!("{o} could not be stopped {why}"));
                    }
                }
                None => {
                    return Err(format!(
                        "starting it ({want} MiB) would pass the hub's memory budget of {} MiB",
                        cfg.memory_budget_mib
                    ));
                }
            }
        }
    }

    /// Start a broker: its config written, then the broker, then a wait for its socket. A broker that ends first is said
    /// at once, with how it ended, and forgotten (issue 145).
    async fn start(
        &self,
        cfg: &HubConfig,
        name: &str,
        language: &str,
        root: &Path,
        socket: &Path,
    ) -> std::result::Result<(), String> {
        let lang = &cfg.languages[language];
        // A socket a dead broker left is no sign of a new one (review r2, S5).
        if std::os::unix::net::UnixStream::connect(socket).is_err() {
            let _ = std::fs::remove_file(socket);
        }
        let file = Self::write_file(cfg, name, language, root, socket)?;
        let since = now_ms();
        let (child, said) = Self::launch(cfg, name, language, &file).await?;
        let unit = format!("{}{name}", cfg.unit_prefix);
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
                rust: lang.is_rust(),
                ending: None,
                child,
            },
        );
        let within = Duration::from_secs(lang.start_timeout_secs.unwrap_or(60).min(120));
        let t = tokio::time::Instant::now();
        let mut looks = 0u32;
        while std::os::unix::net::UnixStream::connect(socket).is_err() {
            looks += 1;
            if let Some(how) = self.ended(name, &unit, since, &said, looks).await {
                self.stop(name, "it did not start").await;
                return Err(format!(
                    "the server for {language} on {} did not start: {how}",
                    root.display()
                ));
            }
            if t.elapsed() > within {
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
        cfg: &HubConfig,
        name: &str,
        language: &str,
        root: &Path,
        socket: &Path,
    ) -> std::result::Result<PathBuf, String> {
        use std::io::Write;
        let (dir, lang) = (&cfg.dir, &cfg.languages[language]);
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

    /// Whether the broker `name`, started at `since` (ms), has ended before its socket was made, and how, in words: a
    /// child's exit and its first error lines; a unit's end and the first lines its journal holds (the unit is looked at
    /// every fifth call, `looks`).
    async fn ended(
        &self,
        name: &str,
        unit: &str,
        since: u64,
        said: &Said,
        looks: u32,
    ) -> Option<String> {
        let exit = {
            let mut all = self.brokers();
            let b = all.get_mut(name)?;
            b.child.as_mut().map(|c| c.try_wait().ok().flatten())
        };
        match exit {
            Some(None) => None,
            Some(Some(status)) => {
                // What it wrote just before it ended is read by now, or nearly.
                tokio::time::sleep(Duration::from_millis(100)).await;
                let lines = said.lock().map(|s| s.clone()).unwrap_or_default();
                Some(with_lines(exited(status), &lines))
            }
            None if looks.is_multiple_of(5) => unit_ended(unit, since).await,
            None => None,
        }
    }

    /// Start the broker on `file`: the hub's child, or a transient unit with the language's memory limit, which sees
    /// nothing of [`HubConfig::hidden_for`] and runs in a user namespace of its own (without which a user manager does
    /// not hide anything, issue 145). With what the child says on its error output, as it says it.
    async fn launch(
        cfg: &HubConfig,
        name: &str,
        language: &str,
        file: &Path,
    ) -> std::result::Result<(Option<tokio::process::Child>, Said), String> {
        let lspd = cfg.lspd.display().to_string();
        let memory = cfg.languages[language].memory_max_mib;
        let said: Said = Arc::default();
        if cfg.launch == Launch::Direct {
            let mut c = tokio::process::Command::new(&lspd);
            c.arg("--config")
                .arg(file)
                .kill_on_drop(true)
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped());
            let mut child = c.spawn().map_err(|e| format!("starting {lspd}: {e}"))?;
            if let Some(err) = child.stderr.take() {
                tokio::spawn(keep_lines(err, said.clone()));
            }
            return Ok((Some(child), said));
        }
        let unit = format!("{}{name}", cfg.unit_prefix);
        let mut c = tokio::process::Command::new("systemd-run");
        c.args(["--user", "--collect", "--quiet", "--unit", &unit])
            .arg(format!("--property=MemoryMax={memory}M"))
            .args([
                "--property=MemorySwapMax=0",
                "--property=OOMPolicy=stop",
                "--property=NoNewPrivileges=yes",
                "--property=UMask=0077",
                "--property=KillMode=control-group",
                "--property=PrivateUsers=yes",
            ])
            .args(
                cfg.hidden_for(language)
                    .iter()
                    .map(|p| format!("--property=InaccessiblePaths=\"-{}\"", p.display())),
            )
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
        Ok((None, said))
    }

    /// Stop the broker `name`, which this hub started, and forget it; false where it could not be stopped, and it is kept, to be
    /// tried again at the next look.
    async fn stop(&self, name: &str, why: &str) -> bool {
        let Some(mut b) = self.brokers().remove(name) else {
            return true;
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
                let unit = format!("{}{name}.service", self.cfg().unit_prefix);
                if !unit_stopped(&unit).await {
                    eprintln!("theseus-lspd hub: {name} could not be stopped ({why})");
                    b.ending = Some(why.to_string());
                    self.brokers().insert(name.to_string(), b);
                    return false;
                }
            }
        }
        let _ = std::fs::remove_file(self.cfg().dir.join(format!("{name}.toml")));
        eprintln!("theseus-lspd hub: stopped {name} ({why})");
        true
    }

    /// One look at every broker: a request since the last look is activity; one idle past the limit is stopped, as is
    /// one whose process ended.
    pub async fn look(&self) {
        let names: Vec<(String, PathBuf, bool, PathBuf)> = self
            .brokers()
            .values()
            .map(|b| {
                let i = &b.info;
                (i.name.clone(), i.socket.clone(), b.rust, i.root.clone())
            })
            .collect();
        for (name, socket, rust, root) in names {
            let ending = self.brokers().get(&name).and_then(|b| b.ending.clone());
            if let Some(why) = ending {
                self.stop(&name, &why).await;
                continue;
            }
            // A Rust workspace that has gained a file naming programs since its start is no longer served.
            if let Some(f) = rust.then(|| self.cfg().names_programs(&root)).flatten() {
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
                    >= self.cfg().idle.as_millis() as u64;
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
                        Err(NotServed::Refused(why)) => {
                            jsonrpc::error_response(id, HUB_REFUSED, &why)
                        }
                        Err(NotServed::Failed(why)) => {
                            eprintln!("theseus-lspd hub: {why}");
                            jsonrpc::error_response(id, HUB_FAILED, &why)
                        }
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
        let Ok(dir) = std::fs::read_dir(&self.cfg().dir) else {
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
            if self.cfg().launch == Launch::Systemd {
                let unit = format!("{}{name}.service", self.cfg().unit_prefix);
                let _ = tokio::process::Command::new("systemctl")
                    .args(["--user", "stop", &unit])
                    .output()
                    .await;
            }
            // Its view too, which a killed broker leaves (hard links, which keep a removed file's space).
            let var = |n: &str| std::env::var(n).ok();
            if let Some(dir) = crate::config::Config::load(&p, &var)
                .ok()
                .and_then(|c| c.view_dir)
            {
                let _ = crate::view::reclaim(&dir);
            }
            let _ = std::fs::remove_file(&p);
            let _ = std::fs::remove_file(self.cfg().dir.join(format!("{name}.sock")));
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

/// Stop the unit `unit`; whether it is known to be stopped then, one the manager has not included.
async fn unit_stopped(unit: &str) -> bool {
    let ask = |args: &[&str]| {
        let mut c = tokio::process::Command::new("systemctl");
        c.arg("--user").args(args).arg(unit);
        async move { c.output().await.ok().filter(|o| o.status.success()) }
    };
    if ask(&["stop"]).await.is_some() {
        return true;
    }
    // A manager that does not answer has not said that it is gone.
    let state = ask(&["show", "-p", "ActiveState", "--value"]).await;
    state.is_some_and(|o| {
        matches!(
            String::from_utf8_lossy(&o.stdout).trim(),
            "inactive" | "failed"
        )
    })
}

/// A child's exit, in words.
fn exited(status: std::process::ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(c), _) => format!("it exited with status {c}"),
        (None, Some(s)) => format!("it was ended by signal {s}"),
        _ => "it ended".into(),
    }
}

/// `head`, then the lines that say more, if any.
fn with_lines(head: String, lines: &[String]) -> String {
    match lines.is_empty() {
        true => head,
        false => format!("{head}: {}", lines.join(" / ")),
    }
}

/// One line as a failure says it: trimmed, at most 240 characters.
fn cut(line: &str) -> String {
    let l = line.trim();
    match l.char_indices().nth(240) {
        Some((at, _)) => format!("{}…", &l[..at]),
        None => l.to_string(),
    }
}

/// A child broker's error output: each line passed on to the hub's own, and the first [`FIRST_LINES`] kept.
async fn keep_lines(err: tokio::process::ChildStderr, said: Said) {
    use tokio::io::AsyncBufReadExt;
    let mut r = BufReader::new(err);
    let mut buf = Vec::new();
    // Bytes, not text: a line that is not UTF-8 is said lossily, and the reading never stops before the child's end.
    while r.read_until(b'\n', &mut buf).await.is_ok_and(|n| n > 0) {
        let l = String::from_utf8_lossy(&buf).trim_end().to_string();
        buf.clear();
        eprintln!("{l}");
        let mut s = said
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.len() < FIRST_LINES && !l.trim().is_empty() {
            s.push(cut(&l));
        }
    }
}

/// The unit `unit`'s end, when it has ended (or is ending): its result and its main process's status, as the user
/// manager says while it still knows the unit, then the first lines its journal holds since `since` (ms); none while it
/// runs, or when the manager cannot be asked.
async fn unit_ended(unit: &str, since: u64) -> Option<String> {
    let full = format!("{unit}.service");
    let out = tokio::process::Command::new("systemctl")
        .args(["--user", "show", "-p"])
        .arg("LoadState,ActiveState,Result,ExecMainStatus")
        .arg("--")
        .arg(&full)
        .output()
        .await
        .ok()
        .filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let get = |k: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
            .unwrap_or("")
            .to_string()
    };
    if matches!(
        get("ActiveState").as_str(),
        "active" | "activating" | "reloading"
    ) {
        return None;
    }
    // A unit started with --collect is forgotten at its end, its result with it: the journal says the rest.
    let head = match (get("LoadState").as_str(), get("Result").as_str()) {
        ("loaded", r) if !r.is_empty() && r != "success" => {
            format!(
                "its unit {full} ended ({r}, status {})",
                get("ExecMainStatus")
            )
        }
        _ => format!("its unit {full} ended"),
    };
    // The journal's last word on it is written a moment after the end.
    tokio::time::sleep(Duration::from_millis(300)).await;
    Some(with_lines(head, &journal(&full, since).await))
}

/// The first [`FIRST_LINES`] lines the user journal holds of `unit` since `since` (ms), as written; none when it cannot
/// be read. Its "Started" line says nothing.
async fn journal(unit: &str, since: u64) -> Vec<String> {
    let out = tokio::process::Command::new("journalctl")
        .args(["--user", "--quiet", "--no-pager", "-o", "cat", "-u", unit])
        .arg(format!("--since=@{}", since / 1000))
        .output()
        .await;
    let Ok(out) = out else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("Started "))
        .take(FIRST_LINES)
        .map(cut)
        .collect()
}

/// Whether every path a broker needs is one it may see (issue 145): none among the keys, which no broker sees and so could
/// never be started from; and none that IS a folder the hub never serves, which a broker needing it whole would see whole.
fn seeable(
    home: &Path,
    never: &[PathBuf],
    lspd: &Path,
    dir: &Path,
    languages: &BTreeMap<String, Lang>,
) -> Result<()> {
    let keys = keys(home);
    let mut needed: Vec<(String, PathBuf)> = vec![
        ("lspd".into(), lspd.to_path_buf()),
        ("socket".into(), dir.to_path_buf()),
    ];
    for (name, l) in languages {
        needed.extend(
            l.needs
                .iter()
                .map(|p| (format!("languages.{name}"), p.clone())),
        );
    }
    for (what, p) in needed {
        if let Some(k) = keys
            .iter()
            .find(|k| resolved(&p).iter().any(|r| r.starts_with(k)))
        {
            bail!(
                "{what}: {} is in {}, which no broker may see",
                p.display(),
                k.display()
            );
        }
        if let Some(w) = never.iter().find(|w| resolved(&p).iter().any(|r| r == *w)) {
            bail!(
                "{what}: {} is {}, a folder the hub never serves: name what is needed inside it",
                p.display(),
                w.display()
            );
        }
    }
    Ok(())
}

/// What no broker may see under `home`, and outside it ([`KEYS_HOME`], [`KEYS_ELSEWHERE`]).
fn keys(home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = KEYS_HOME.iter().map(|k| home.join(k)).collect();
    out.extend(KEYS_ELSEWHERE.iter().map(PathBuf::from));
    out
}

/// `p` as named and as it resolves, when that differs: a broker reads both on its way to it.
fn resolved(p: &Path) -> Vec<PathBuf> {
    let mut out = vec![p.to_path_buf()];
    if let Ok(r) = p.canonicalize() {
        if r != p {
            out.push(r);
        }
    }
    out
}

/// The folder `wall`, hidden whole when nothing in `needs` is in it; else each of its entries but those that lead to
/// something in `needs`, which are left whole (one level: a toolchain's binary needs its siblings, as a package's script
/// does). It fails closed: a folder that is there and cannot be listed, or that holds an entry whose name a unit's list cannot carry
/// plainly (a quote, a backslash, a control character, bytes that are not UTF-8), is hidden whole, and a broker that
/// needed something in it does not start, and says why. An entry made after the broker starts is not on its list. A
/// needed path that is the wall itself is refused when the file is read ([`HubConfig::load`]).
fn split(wall: &Path, needs: &[PathBuf]) -> Vec<PathBuf> {
    let inside: Vec<&PathBuf> = needs.iter().filter(|n| n.starts_with(wall)).collect();
    if inside.is_empty() {
        return vec![wall.to_path_buf()];
    }
    let entries = match std::fs::read_dir(wall) {
        Ok(e) => e,
        // Nothing there to hide, and nothing in it to start from.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(_) => return vec![wall.to_path_buf()],
    };
    let plain = |c: &Path| {
        c.to_str().is_some_and(|s| {
            !s.chars()
                .any(|ch| matches!(ch, '"' | '\\' | '\'') || ch.is_control())
        })
    };
    let mut out = Vec::new();
    for c in entries.flatten().map(|e| e.path()) {
        if inside.iter().any(|n| n.starts_with(&c)) {
            continue;
        }
        if !plain(&c) {
            return vec![wall.to_path_buf()];
        }
        out.push(c);
    }
    out
}

/// The variable that hands the listening socket to the program that takes this one's place ([`Program`]).
const LISTENING: &str = "THESEUS_LSPD_LISTENING";

/// Which program and which settings a look at the hub's program was of.
type Seen = ((u64, u64), Option<(u64, i64, i64, u64)>);

/// The hub's program as it was when it started: its file, and which file that is.
struct Program {
    path: PathBuf,
    was: (u64, u64),
    /// The last new one that was asked whether it reads this hub's file, and what came of it once it is known. It is asked beside the
    /// hub, which goes on answering meanwhile.
    asked: Option<(
        Seen,
        tokio::sync::oneshot::Receiver<std::result::Result<(), String>>,
    )>,
    /// One that does, and one that does not, which is not asked again.
    reads: Option<Seen>,
    refused: Option<Seen>,
}

/// How long a new program has to read the hub's file.
const READS_WITHIN: Duration = Duration::from_secs(20);

impl Program {
    fn at_start() -> Option<Self> {
        let path = own_program().ok()?;
        let was = Self::which(&path)?;
        Some(Self {
            path,
            was,
            asked: None,
            reads: None,
            refused: None,
        })
    }

    fn which(path: &Path) -> Option<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
    }

    /// Whether another program is in its place now that reads the hub's `file`, asked at one look and known at a later one.
    fn is_newer(&mut self, file: &Path) -> bool {
        let Some(at) = Self::which(&self.path).filter(|now| *now != self.was) else {
            return false;
        };
        let now = (at, stamp(file));
        if let Some((seen, mut answer)) = self.asked.take() {
            match answer.try_recv() {
                Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                    self.asked = Some((seen, answer));
                    return false;
                }
                Ok(Ok(())) => self.reads = Some(seen),
                Ok(Err(why)) => self.refuse(seen, &why),
                Err(_) => {}
            }
        }
        if self.reads != Some(now) && self.refused != Some(now) {
            let (say, answer) = tokio::sync::oneshot::channel();
            let path = self.path.clone();
            tokio::spawn(async move { say.send(reads(&path).await) });
            self.asked = Some((now, answer));
        }
        self.reads == Some(now)
    }

    fn refuse(&mut self, seen: Seen, why: &str) {
        self.refused = Some(seen);
        eprintln!(
            "theseus-lspd hub: the new program at {} is not used: {why}",
            self.path.display()
        );
    }

    /// Become it: the process and the listening socket stay, so what connects meanwhile is answered by the new one. Called only
    /// while the hub holds no server and answers nobody. It returns when that fails.
    fn take_over(&mut self, socket: &crate::Socket) {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        let fd = socket.listener.as_raw_fd();
        // SAFETY: a flag of this process's own open socket: it stays open in the program that takes over.
        unsafe { libc::fcntl(fd, libc::F_SETFD, 0) };
        eprintln!("theseus-lspd hub: its program is a new one: it takes over");
        let e = std::process::Command::new(&self.path)
            .args(std::env::args_os().skip(1))
            .env(LISTENING, fd.to_string())
            .exec();
        // SAFETY: as above: closed again to what this hub starts.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        if let Some(seen) = self.reads.take() {
            self.refuse(seen, &e.to_string());
        }
    }
}

/// Whether the program at `path` reads this hub's file, or why not.
async fn reads(path: &Path) -> std::result::Result<(), String> {
    let ran = tokio::process::Command::new(path)
        .args(std::env::args_os().skip(1))
        .arg("--check")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true)
        .status();
    match tokio::time::timeout(READS_WITHIN, ran).await {
        Ok(Ok(s)) if s.success() => Ok(()),
        Ok(Ok(s)) => Err(format!("its --check ended with {s}")),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("its --check did not end".into()),
    }
}

/// Which file is at `p`, as it was last written.
fn stamp(p: &Path) -> Option<(u64, i64, i64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(p).ok()?;
    Some((m.ino(), m.mtime(), m.mtime_nsec(), m.size()))
}

/// Say beside the socket which languages the hub has, for a client that meets a file it does not know (issue 161).
fn say_languages(cfg: &HubConfig) -> Result<()> {
    let file = file_beside(&cfg.socket);
    let all: Vec<&Language> = cfg.languages.values().map(|l| &l.files).collect();
    let made = file.with_extension(format!("{}.new", std::process::id()));
    let _ = std::fs::remove_file(&made);
    let text = serde_json::to_vec(&all)?;
    let write = || -> std::io::Result<()> {
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&made)?;
        f.write_all(&text)?;
        std::fs::rename(&made, &file)
    };
    write().with_context(|| file.display().to_string())
}

/// Serve the hub until `stop` ends: its socket, its connections, and its look at its brokers every `look`.
pub async fn run(cfg: HubConfig, stop: impl std::future::Future<Output = ()>) -> Result<()> {
    use std::sync::atomic::Ordering::SeqCst;
    let mut program = Program::at_start();
    let handed = std::env::var(LISTENING).ok().and_then(|v| v.parse().ok());
    // Not for what this hub starts.
    std::env::remove_var(LISTENING);
    let socket = match handed {
        Some(fd) => crate::Socket::handed(&cfg.socket, fd)?,
        None => crate::Socket::open(&cfg.socket)?,
    };
    say_languages(&cfg)?;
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
    let mut read = stamp(&cfg.file);
    let hub = Hub::new(cfg);
    hub.clean_left().await;
    let mut tick = tokio::time::interval(every);
    tokio::pin!(stop);
    loop {
        tokio::select! {
            _ = &mut stop => break,
            _ = tick.tick() => {
                let now = stamp(&hub.cfg().file);
                if now.is_some() && now != read {
                    read = now;
                    hub.read_again().await;
                }
                hub.look().await;
                if let Some(p) = program.as_mut() {
                    let cfg = hub.cfg();
                    let newer = p.is_newer(&cfg.file);
                    // Nothing is awaited between this and the new program: nobody's ask is cut. One whose file now names another
                    // socket would listen where nobody asked it to: that takes a start.
                    if newer && hub.brokers().is_empty() && hub.answering.load(SeqCst) == 0
                        && HubConfig::load(&cfg.file, &|n| std::env::var(n).ok()).is_ok_and(|c| c.starts_as(&cfg))
                    {
                        p.take_over(&socket);
                    }
                }
            }
            got = socket.listener.accept() => {
                if let Ok((s, _)) = got {
                    let h = hub.clone();
                    h.answering.fetch_add(1, SeqCst);
                    tokio::spawn(async move {
                        h.answer(s).await;
                        h.answering.fetch_sub(1, SeqCst);
                    });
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

    /// A language of a person's own (issue 161): its files and what marks its projects are said, its server is told of both,
    /// its memory has a default, and it is no way around the rules for Rust.
    #[test]
    fn a_language_of_the_persons_own_is_read_from_a_short_entry() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path().canonicalize().unwrap();
        let go = "[languages.go]\ncommand = [\"/bin/gopls\"]\nextensions = [\"go\"]\nroot_files = [\"go.work\", \"go.mod\"]\n";
        let c = cfg(&d, go).unwrap();
        let l = &c.languages["go"];
        assert_eq!(l.memory_max_mib, MEMORY_MAX_MIB);
        assert_eq!(l.watch, ["go", "mod", "work"]);
        assert_eq!(l.files.root_files, ["go.work", "go.mod"]);
        assert_eq!(c.languages["python"].files.extensions, ["py", "pyi"]);
        say_languages(&HubConfig {
            socket: d.join("hub.sock"),
            ..c.clone()
        })
        .unwrap();
        let of = |f: &str| theseus_lsp::known::language_of(Path::new(f), &d.join("hub.sock"));
        assert_eq!(of("/p/a.go"), Some(l.files.clone()));
        let text = HubConfig::broker_file(l, "go", &d, &d.join("g.sock"));
        let b = crate::config::Config::parse("go", &text, &|_| Some("/h".into())).unwrap();
        assert_eq!((b.languages, b.rest), (vec!["go".to_string()], None));

        for (entry, says) in [
            ("[languages.\"g o\"]\ncommand = [\"/bin/g\"]", "letters, digits"),
            ("[languages.go]\ncommand = [\"/bin/g\"]\nextensions = [\".go\"]", "without its dot"),
            ("[languages.go]\ncommand = [\"/bin/g\"]\nextensions = [\"rs\"]", "knows by name"),
            ("[languages.go]\ncommand = [\"/bin/g\"]\nroot_files = [\"../go.mod\"]", "a file's name"),
            ("[languages.typescript]\ncommand = [\"/bin/g\"]\nextensions = [\"vue\"]", "leave out"),
            (
                "[languages.mine]\ncommand = [\"/t/toolchains/x/bin/rust-analyzer\"]\nextensions = [\"rsx\"]",
                "watches through the broker",
            ),
        ] {
            let e = format!("{:#}", cfg(&d, entry).unwrap_err());
            assert!(e.contains(says), "{entry}: {e}");
        }
    }

    /// Its file read again while it runs (issue 161): a language added is served, a folder taken out is not, and a file that
    /// does not read changes nothing.
    #[tokio::test]
    async fn the_hub_goes_by_its_file_as_it_is_now() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path().canonicalize().unwrap();
        std::fs::create_dir_all(d.join("projects/game")).unwrap();
        std::fs::create_dir_all(d.join("run")).unwrap();
        let hub = Hub::new(cfg(&d, "").unwrap());
        let why = |l: &str| hub.cfg().refuses(l, &d.join("projects/game"));
        assert!(why("go").unwrap().contains("no server for go"));
        cfg(
            &d,
            "[languages.go]\ncommand = [\"/bin/gopls\"]\nextensions = [\"go\"]\n",
        )
        .unwrap();
        hub.read_again().await;
        assert_eq!(why("go"), None);
        assert!(theseus_lsp::known::language_of(Path::new("a.go"), &hub.cfg().socket).is_some());
        let file = d.join("hub.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, "nothing = 1").unwrap();
        hub.read_again().await;
        assert_eq!(why("go"), None, "the last one stays");
        std::fs::write(&file, text.replace("/projects\"]", "/other\"]")).unwrap();
        hub.read_again().await;
        assert!(why("go").unwrap().contains("not a folder this hub serves"));
    }

    /// The operator's layout (docs/lsp-service.md): the broker binary in `~/.local/lib/theseus-lsp`, the TypeScript server
    /// under `~/.local/share/theseus-lsp`, both folders the hub never serves. Each broker sees its own binary, its config
    /// and socket, its server, toolchain and `PATH`, and nothing else of those folders; never the keys (issue 145: the
    /// broker binary's folder was hidden from every broker, which could not start).
    #[test]
    fn a_broker_sees_what_it_must_read_and_never_the_keys() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path().canonicalize().unwrap();
        let h = d.join("home");
        let lib = h.join(".local/lib/theseus-lsp");
        let share = h.join(".local/share/theseus-lsp");
        let ra = h.join(".rustup/toolchains/one/bin/rust-analyzer");
        let tsc = share.join("typescript/node_modules/.bin/tsc");
        for f in [
            lib.join("theseus-lspd"),
            lib.join("served-checkout.sh"),
            share.join("served/theseus/a.rs"),
            tsc.clone(),
            ra.clone(),
            h.join(".aws/credentials"),
            h.join(".config/theseus-lsp/hub.toml"),
        ] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, "x").unwrap();
        }
        std::fs::create_dir_all(d.join("projects")).unwrap();
        let file = d.join("hub.toml");
        std::fs::write(
            &file,
            format!(
                "socket = \"{d}/run/theseus-lsp/hub.sock\"\nserves = [\"{d}/projects\"]\nmemory_budget_mib = 3000\n\
                 lspd = \"~/.local/lib/theseus-lsp/theseus-lspd\"\n\
                 [languages.rust]\ncommand = [\"~/.rustup/toolchains/one/bin/rust-analyzer\"]\nmemory_max_mib = 2000\n\
                 [languages.rust.env]\nPATH = \"$HOME/.cargo/bin:/usr/bin:/bin\"\n\
                 [languages.rust.settings.rust-analyzer]\n{RUST_OFF}files.watcher = \"client\"\n\
                 [languages.typescript]\ncommand = [\"~/.local/share/theseus-lsp/typescript/node_modules/.bin/tsc\"]\n\
                 memory_max_mib = 500\n",
                d = d.display()
            ),
        )
        .unwrap();
        let home = h.display().to_string();
        let load = |f: &Path| {
            HubConfig::load(f, &|k| match k {
                "HOME" => Some(home.clone()),
                _ => None,
            })
        };
        let c = load(&file).unwrap();
        let sees = |hidden: &[PathBuf], p: &Path| !hidden.iter().any(|x| p.starts_with(x));
        let hub_dir = d.join("run/theseus-lsp/hub");
        for (lang, own, other) in [("rust", &ra, &tsc), ("typescript", &tsc, &ra)] {
            let hidden = c.hidden_for(lang);
            for p in [
                lib.join("theseus-lspd"),
                hub_dir.join("x.toml"),
                own.clone(),
            ] {
                assert!(sees(&hidden, &p), "{lang} sees {}: {hidden:?}", p.display());
            }
            for p in [
                h.join(".aws/credentials"),
                h.join(".ssh"),
                h.join(".theseus"),
                h.join(".config/theseus-lsp/hub.toml"),
                lib.join("served-checkout.sh"),
                share.join("served/theseus/a.rs"),
                PathBuf::from("/etc/theseus/theseus.toml"),
            ] {
                assert!(
                    !sees(&hidden, &p),
                    "{lang} never sees {}: {hidden:?}",
                    p.display()
                );
            }
            // The other language's server is not this broker's to read where it is in a folder never served.
            if other.starts_with(&share) {
                assert!(!sees(&hidden, other), "{lang}: {hidden:?}");
            }
        }
        // A broker binary among the keys could never be started: refused when the file is read.
        let keyed = d.join("keyed.toml");
        let text = std::fs::read_to_string(&file).unwrap().replace(
            "~/.local/lib/theseus-lsp/theseus-lspd",
            "~/.theseus/bin/theseus-lspd",
        );
        std::fs::write(&keyed, text).unwrap();
        let err = format!("{:#}", load(&keyed).unwrap_err());
        assert!(err.contains("no broker may see"), "{err}");
    }

    /// A broker that ends before its socket is made (issue 145): the ask is answered at once, with how it ended and what
    /// it said, and its record leaves the hub's status and budget; never a wait for the start's bound.
    #[tokio::test]
    async fn a_broker_that_cannot_start_is_said_at_once_and_forgotten() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let d = d.path().canonicalize().unwrap();
        std::fs::create_dir_all(d.join("projects/game")).unwrap();
        let broken = d.join("broken-lspd");
        std::fs::write(
            &broken,
            "#!/bin/sh\necho 'no server here: /bin/ty is not there' >&2\nexit 3\n",
        )
        .unwrap();
        std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut c = cfg(&d, "").unwrap();
        c.lspd = broken;
        // Room for exactly one Python broker: a record left behind would refuse the next ask for the budget.
        c.memory_budget_mib = 500;
        let hub = Hub::new(c);
        let t = std::time::Instant::now();
        let got = hub
            .serve(HubAsk {
                language: "python".into(),
                root: d.join("projects/game"),
            })
            .await
            .unwrap_err();
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        let NotServed::Failed(words) = &got else {
            panic!("a failure, not a refusal: {got:?}");
        };
        for want in [
            "did not start",
            "exited with status 3",
            "no server here: /bin/ty is not there",
        ] {
            assert!(words.contains(want), "{want}: {words}");
        }
        assert!(hub.status().brokers.is_empty(), "{:?}", hub.status());
        // Its budget is free again: a refusal for the budget would say so.
        let again = hub
            .serve(HubAsk {
                language: "python".into(),
                root: d.join("projects/game"),
            })
            .await
            .unwrap_err();
        assert!(matches!(again, NotServed::Failed(_)), "{again:?}");
        assert!(!d
            .join("run/hub")
            .join(format!(
                "{}.toml",
                HubConfig::name("python", &d.join("projects/game"))
            ))
            .exists());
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

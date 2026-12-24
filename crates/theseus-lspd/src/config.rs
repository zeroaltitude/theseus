//! One served project's file: the language server's command, the project root, the socket, and the settings the server
//! starts with. Every setting the server ever sees comes from here, never from a client.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// How the server says it has loaded the project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ready {
    /// No work-done progress is open.
    #[default]
    Progress,
    /// `experimental/serverStatus` says `quiescent` (rust-analyzer), and no progress is open.
    Status,
}

/// When a server nobody asks gives its memory back (issue 159). rust-analyzer never does by itself: on a workspace of this
/// size it is ready at under 1 GB, holds 5.6 after one question and 8 to 10 after a day's.
///
/// **What rests is what is needed.** A server that has been idle for `idle` and holds more than `over_mib` is ended and
/// started again small, but only while the machine has less than `keep_free_mib` available: a warm server on a machine with
/// room costs nobody anything, and a cold one costs the next question most of a minute. And once there is room again, `warm_mib`
/// beyond what is to be kept free, the last question is asked again by the broker itself, so the next one finds it warm.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rest {
    /// Nobody asked it anything for this long.
    pub idle_secs: u64,
    /// It holds more than this; 0: whatever it holds.
    #[serde(default)]
    pub over_mib: u64,
    /// The machine has less than this available; 0: whatever it has.
    #[serde(default)]
    pub keep_free_mib: u64,
    /// What it takes to be warm again; none: it stays small until it is asked.
    #[serde(default)]
    pub warm_mib: Option<u64>,
    /// Where the machine says what it has available: `/proc/meminfo`, and a test's own.
    #[serde(skip, default = "meminfo")]
    pub meminfo: PathBuf,
}

fn meminfo() -> PathBuf {
    "/proc/meminfo".into()
}

/// The figure `name` of what the machine says of its memory (`/proc/meminfo`), in MiB.
pub fn memory_mib(meminfo: &Path, name: &str) -> Option<u64> {
    let text = std::fs::read_to_string(meminfo).ok()?;
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
    let kib: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kib / 1024)
}

impl Rest {
    /// What a file that says nothing of it gets (issue 161): half an hour, grown past 2.5 GB, and the machine short of memory:
    /// less than half of what it has is available. It is not warmed again: what that takes only the file can say.
    fn by_default() -> Self {
        let meminfo = meminfo();
        Self {
            idle_secs: 1800,
            over_mib: 2500,
            keep_free_mib: memory_mib(&meminfo, "MemTotal").unwrap_or(0) / 2,
            warm_mib: None,
            meminfo,
        }
    }

    /// From the file's `rest`: a table, `false` (never), or nothing, which is the default.
    fn read(v: Option<toml::Value>) -> Result<Option<Self>> {
        match v {
            None => Ok(Some(Self::by_default())),
            Some(toml::Value::Boolean(false)) => Ok(None),
            Some(v @ toml::Value::Table(_)) => Ok(Some(v.try_into()?)),
            Some(v) => {
                bail!("rest = {v}: a table [rest], or false for a server that is held for good")
            }
        }
    }
}

/// The file as written.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    command: Vec<String>,
    root: String,
    #[serde(default)]
    socket: Option<String>,
    /// The LSP language ids it serves, for the record.
    languages: Vec<String>,
    #[serde(default)]
    ready: Ready,
    /// The progress token prefix of the server's check after a save. Only for a server that runs one.
    #[serde(default)]
    check_token: Option<String>,
    /// File extensions the broker watches under the root and tells the server of. Empty: the server watches for itself.
    #[serde(default)]
    watch: Vec<String>,
    /// The broker offers the server to register its file watchers with it, and tells it of `watch` alone (issue 144:
    /// the hub's rust-analyzer, whose own watcher would read a config file written after its start).
    #[serde(default)]
    watch_offered: bool,
    /// The server reads a view of the root (`view`), so that another checkout's added and removed files can be laid over
    /// it (issue 154: ty and TypeScript).
    #[serde(default)]
    view: bool,
    /// Where the view is made; `$XDG_CACHE_HOME/theseus-lsp/views/<name>-<hash>` (`~/.cache/...`) by default.
    #[serde(default)]
    view_dir: Option<String>,
    #[serde(default = "start_timeout")]
    start_timeout_secs: u64,
    #[serde(default = "stop_grace")]
    stop_grace_secs: u64,
    /// Added to the server's environment.
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    initialization_options: Option<toml::Value>,
    /// Take `initializationOptions` from this section of `[settings]`, so the two cannot differ.
    #[serde(default)]
    initialize_from: Option<String>,
    #[serde(default)]
    settings: Option<toml::Value>,
    /// When it gives its memory back ([`Rest::read`]).
    #[serde(default)]
    rest: Option<toml::Value>,
}

fn start_timeout() -> u64 {
    60
}

fn stop_grace() -> u64 {
    5
}

/// One served project.
#[derive(Debug, Clone)]
pub struct Config {
    /// The file's stem: `rust-ledger` of `rust-ledger.toml`.
    pub name: String,
    pub command: Vec<String>,
    /// Canonical.
    pub root: PathBuf,
    pub socket: PathBuf,
    pub languages: Vec<String>,
    pub ready: Ready,
    pub check_token: Option<String>,
    pub watch: Vec<String>,
    /// [`File`]'s `watch_offered`: the server's file watchers are the broker's to register.
    pub watch_offered: bool,
    /// The server reads a view of the root ([`crate::view`]).
    pub view: bool,
    /// Where a view of the root is made; none when no folder for it is known.
    pub view_dir: Option<PathBuf>,
    pub start_timeout: Duration,
    pub stop_grace: Duration,
    pub env: Vec<(String, String)>,
    pub initialization_options: Value,
    pub settings: Value,
    pub rest: Option<Rest>,
    /// [`Config::settings_hash`], of the file as it was read: what the broker adds for one project's packages is not in it.
    hash: String,
}

impl Config {
    /// Read and check `path`. `var` gives an environment variable.
    pub fn load(path: &Path, var: &dyn Fn(&str) -> Option<String>) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        Self::parse(name, &text, var).with_context(|| path.display().to_string())
    }

    /// [`Config::load`] of `text`.
    pub fn parse(name: &str, text: &str, var: &dyn Fn(&str) -> Option<String>) -> Result<Self> {
        let f: File = toml::from_str(text).map_err(|e| not_toml(text, &e))?;
        let rest = Rest::read(f.rest)?;
        if name.is_empty() || name.contains('/') {
            bail!("the file's name gives the service its name, and {name:?} is none");
        }
        let command: Vec<String> = (f.command.iter())
            .map(|a| expand(a, var))
            .collect::<Result<_>>()?;
        if command.first().is_none_or(String::is_empty) {
            bail!("command is empty");
        }
        if f.languages.is_empty() {
            bail!("languages is empty: name the LSP language ids it serves");
        }
        if let Some(e) = f
            .watch
            .iter()
            .find(|e| e.is_empty() || e.starts_with('.') || e.contains('/'))
        {
            bail!("watch: {e:?} must be an extension without its dot");
        }
        if f.check_token.as_deref() == Some("") {
            bail!("check_token is empty: leave it out for a server that runs no check");
        }
        if f.start_timeout_secs == 0 || rest.as_ref().is_some_and(|r| r.idle_secs == 0) {
            bail!("start_timeout_secs and [rest] idle_secs are over 0");
        }
        let root = PathBuf::from(expand(&f.root, var)?);
        if !root.is_absolute() {
            bail!("root {} must be absolute", root.display());
        }
        let root = std::fs::canonicalize(&root)
            .with_context(|| format!("root {}: the checkout is not there", root.display()))?;
        let socket = match &f.socket {
            Some(s) => PathBuf::from(expand(s, var)?),
            None => {
                let dir = var("XDG_RUNTIME_DIR")
                    .filter(|d| !d.is_empty())
                    .context("no socket is named and XDG_RUNTIME_DIR is not set")?;
                Path::new(&dir)
                    .join("theseus-lsp")
                    .join(format!("{name}.sock"))
            }
        };
        if !socket.is_absolute() {
            bail!("socket {} must be absolute", socket.display());
        }
        let view_dir = match (&f.view_dir, var("XDG_CACHE_HOME"), var("HOME")) {
            (Some(s), ..) => Some(PathBuf::from(expand(s, var)?)),
            (None, Some(c), _) if c.starts_with('/') => Some(PathBuf::from(c)),
            (None, _, Some(h)) if h.starts_with('/') => Some(Path::new(&h).join(".cache")),
            _ => None,
        }
        .map(|d| match f.view_dir {
            Some(_) => d,
            // Its own for this root and socket: two services of one file name never meet.
            None => {
                let of = format!("{}\n{}", root.display(), socket.display());
                let h = hex(of.as_bytes());
                d.join("theseus-lsp/views").join(format!("{name}-{h}"))
            }
        });
        if view_dir.as_ref().is_some_and(|d| !d.is_absolute()) || (f.view && view_dir.is_none()) {
            bail!("view: no folder for it (view_dir, or HOME)");
        }
        let settings = as_json(f.settings)?;
        let initialization_options = match (&f.initialize_from, f.initialization_options) {
            (Some(_), Some(_)) => bail!("give initialization_options or initialize_from, not both"),
            (Some(section), None) => settings
                .get(section)
                .cloned()
                .with_context(|| format!("initialize_from: [settings] has no {section:?}"))?,
            (None, own) => as_json(own)?,
        };
        let hash = hash_of(&command, &initialization_options, &settings);
        Ok(Self {
            name: name.to_string(),
            hash,
            command,
            root,
            socket,
            languages: f.languages,
            ready: f.ready,
            check_token: f.check_token,
            watch_offered: f.watch_offered && !f.watch.is_empty(),
            watch: f.watch,
            view: f.view,
            view_dir,
            start_timeout: Duration::from_secs(f.start_timeout_secs),
            stop_grace: Duration::from_secs(f.stop_grace_secs),
            env: f
                .env
                .iter()
                .map(|(k, v)| Ok((k.clone(), expand(v, var)?)))
                .collect::<Result<_>>()?,
            initialization_options,
            settings,
            rest,
        })
    }

    /// A short hash of what the server was started with: its command, options and settings. A client that names one
    /// refuses a broker started with others.
    pub fn settings_hash(&self) -> String {
        self.hash.clone()
    }

    /// `workspace/configuration`'s answer for one `section` (`a.b` is `settings["a"]["b"]`; none is the whole).
    pub fn section(&self, section: Option<&str>) -> Value {
        match section {
            None | Some("") => self.settings.clone(),
            Some(s) => s
                .split('.')
                .try_fold(&self.settings, |v, k| v.get(k))
                .cloned()
                .unwrap_or(Value::Null),
        }
    }
}

fn hash_of(command: &[String], options: &Value, settings: &Value) -> String {
    hex(json!([command, options, settings]).to_string().as_bytes())
}

/// The first six bytes of a hash, in hex.
fn hex(of: &[u8]) -> String {
    Sha256::digest(of)[..6]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn as_json(v: Option<toml::Value>) -> Result<Value> {
    Ok(v.map_or(Ok(Value::Null), serde_json::to_value)?)
}

/// What is wrong with `text`, which is no such TOML: the line and the kind of fault, never what the file says there, which may
/// be a key.
pub fn not_toml(text: &str, e: &toml::de::Error) -> anyhow::Error {
    let line = e.span().map_or(0, |s| {
        text.as_bytes()[..s.start.min(text.len())]
            .iter()
            .filter(|b| **b == b'\n')
            .count()
            + 1
    });
    let kind = e.message().split([',', '`']).next().unwrap_or("").trim();
    let kind = match kind.starts_with("invalid type") || kind.starts_with("invalid value") {
        true => "a value of another kind belongs there",
        false if kind == "unknown field" => e.message(),
        false => kind,
    };
    anyhow::anyhow!("line {line}: {kind}")
}

/// `s` as [`expand`] gives it back unchanged: a `$` in a path is a character of it.
pub fn plain(s: &str) -> String {
    s.replace('$', "$$")
}

/// `s` with a leading `~/` as the home directory and `$NAME` or `${NAME}` as its value, and `$$` as a `$`; a name with no value is
/// an error, never an empty path.
pub(crate) fn expand(s: &str, var: &dyn Fn(&str) -> Option<String>) -> Result<String> {
    let value = |name: &str| {
        var(name)
            .filter(|v| !v.is_empty())
            .with_context(|| format!("{s:?} names ${name}, which is not set"))
    };
    let mut out = String::new();
    let mut rest = s;
    if let Some(after) = s.strip_prefix("~/") {
        out = value("HOME")? + "/";
        rest = after;
    }
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(more) = after.strip_prefix('$') {
            out.push('$');
            rest = more;
            continue;
        }
        let (name, used) = match after.strip_prefix('{') {
            Some(b) => {
                let end = b
                    .find('}')
                    .with_context(|| format!("{s:?} has a ${{ with no }}"))?;
                (&b[..end], end + 2)
            }
            None => {
                let end = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                (&after[..end], end)
            }
        };
        if name.is_empty() {
            bail!("{s:?} has a $ with no name");
        }
        out.push_str(&value(name)?);
        rest = &after[used..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(name: &str) -> Option<String> {
        match name {
            "HOME" => Some("/home/someone".into()),
            "XDG_RUNTIME_DIR" => Some("/run/user/1000".into()),
            _ => None,
        }
    }

    fn parse(root: &Path, more: &str) -> Result<Config> {
        let text = format!(
            "command = [\"serve\", \"--stdio\"]\nroot = {:?}\nlanguages = [\"rust\"]\n{more}",
            root.display().to_string()
        );
        Config::parse("rust-ledger", &text, &vars)
    }

    #[test]
    fn a_file_gives_the_socket_the_settings_and_their_hash() {
        let d = tempfile::tempdir().unwrap();
        let c = parse(
            d.path(),
            "initialize_from = \"rust-analyzer\"\n[settings.rust-analyzer]\ncheckOnSave = false\nfiles.watcher = \"server\"\n",
        )
        .unwrap();
        assert_eq!(
            c.socket,
            Path::new("/run/user/1000/theseus-lsp/rust-ledger.sock")
        );
        assert_eq!(
            c.initialization_options,
            json!({"checkOnSave": false, "files": {"watcher": "server"}}),
            "the start's options are the settings' own section, so the two cannot differ"
        );
        assert_eq!(
            c.section(Some("rust-analyzer.files.watcher")),
            json!("server")
        );
        assert_eq!(c.section(Some("rust-analyzer.none")), Value::Null);
        assert_eq!(c.section(None), c.settings);
        let other = parse(
            d.path(),
            "initialize_from = \"rust-analyzer\"\n[settings.rust-analyzer]\ncheckOnSave = true\nfiles.watcher = \"server\"\n",
        )
        .unwrap();
        assert_eq!(c.settings_hash().len(), 12);
        assert_ne!(c.settings_hash(), other.settings_hash());
    }

    /// Every server rests but one whose file says it is held (issue 161).
    #[test]
    fn a_server_rests_unless_its_file_says_no() {
        let d = tempfile::tempdir().unwrap();
        let rest = |more: &str| parse(d.path(), more).unwrap().rest;
        let by_default = rest("").unwrap();
        assert_eq!((by_default.idle_secs, by_default.over_mib), (1800, 2500));
        assert_eq!(by_default.warm_mib, None);
        let total = memory_mib(&by_default.meminfo, "MemTotal").unwrap();
        assert_eq!(by_default.keep_free_mib, total / 2);
        assert_eq!(rest("rest = false"), None);
        assert_eq!(rest("[rest]\nidle_secs = 5").unwrap().over_mib, 0);
    }

    #[test]
    fn a_dollar_in_a_path_is_written_twice() {
        for p in ["/p/code$2026", "/p/$", "/p/a$$b", "/p/${x}"] {
            assert_eq!(expand(&plain(p), &vars).unwrap(), p);
        }
        assert_eq!(expand("$HOME/a$$b", &vars).unwrap(), "/home/someone/a$b");
    }

    /// What is wrong is said by its line, never by what the file has there.
    #[test]
    fn a_fault_is_said_without_what_the_file_says() {
        #[derive(Debug, Deserialize)]
        struct One {
            on: bool,
        }
        assert!(toml::from_str::<One>("on = true").unwrap().on);
        for text in [
            "a = 1\non = \"sk-made-up\"",
            "a = 1\nkey = sk-made-up",
            "a = 1\nkey = \"sk-made-up",
        ] {
            let e = toml::from_str::<One>(text).unwrap_err();
            let said = format!("{:#}", not_toml(text, &e));
            assert!(
                said.starts_with("line 2: ") && !said.contains("made-up"),
                "{said}"
            );
        }
    }

    #[test]
    fn a_wrong_file_is_refused_saying_what_is_wrong() {
        let d = tempfile::tempdir().unwrap();
        for (more, says) in [
            ("start = true", "unknown field"),
            ("watch = [\".py\"]", "without its dot"),
            ("check_token = \"\"", "check_token is empty"),
            ("start_timeout_secs = 0", "start_timeout_secs"),
            ("socket = \"here.sock\"", "must be absolute"),
            ("[rest]\nidle_secs = 0", "idle_secs are over 0"),
            ("[rest]\nidle_secs = 5\nwhen = 1", "unknown field"),
            ("rest = true", "or false for a server"),
            ("socket = \"$NOWHERE/a.sock\"", "$NOWHERE, which is not set"),
            ("initialize_from = \"x\"", "has no \"x\""),
        ] {
            let e = format!("{:#}", parse(d.path(), more).unwrap_err());
            assert!(e.contains(says), "{more}: {e}");
        }
        let gone = parse(&d.path().join("gone"), "").unwrap_err();
        assert!(format!("{gone:#}").contains("the checkout is not there"));
        assert_eq!(expand("~/x", &vars).unwrap(), "/home/someone/x");
        assert_eq!(
            expand("${HOME}/$HOME", &vars).unwrap(),
            "/home/someone//home/someone"
        );
    }
}

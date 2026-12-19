//! Rex (issue 83): Theseus watches the owner's Rex servers for a stuck pane and drives panes through
//! typed tools. Rex is a terminal multiplexer whose command line opens panes, types into them and
//! reads their screens; since build 232 Theseus's own CLI and TUI report their state to it (the
//! Program Status Protocol, OSC 7501). This is the other direction. Design: `docs/rex.md`.
//!
//! - **Off by default.** `[rex.servers.<name>]` (`config::rex`) names a server; with none named,
//!   nothing is watched, the tools are not registered, and the `rex` program is never started.
//! - **Through the `rex` program, never its socket.** Every call runs `rex --autostart=false -S
//!   <server> ...` ([`Rex::argv`]): it never starts a server, and the server is only ever one the
//!   settings name. Rex's own CLI is its documented contract, as herdr's socket API is the herdr
//!   adapter's. Each call has a time limit and a cap on what it reads ([`Rex::run`]).
//! - **The watch** (`watch.rs`, the parsing in `events.rs`): `rex events --all --json` for each
//!   server with `watch`, and one Lua script ([`SNAPSHOT_LUA`], Rex's own scripting) for what is
//!   blocked now and every pane's label. A pane whose program reports `blocked` is told to the owner
//!   once, in his DM, with its label and the program's own one-line message, and told again when it
//!   clears. Nothing of a pane's screen is read for it.
//! - **The tools** (`tools.rs`): `rex.list` and `rex.read` are reads; `rex.open`, `rex.type` and
//!   `rex.key` act, and every call of theirs waits for the owner's own press of Approve on a card
//!   that shows the exact text, the pane and the server, unless his own `[policy.tools]` line for it
//!   says `notify` (`told.rs`, issue 138): then it runs and he is told at once with the card's words,
//!   except while the conversation carries the injection label or outside text with no content
//!   verdict. All five are the owner's own, in his private place (the settings' wall), never a
//!   job's, a task's or a shared place's.
//! - **The only way in.** A multiplexer's control socket lets whoever holds it type into the
//!   owner's panes, so the shell mask hides Rex's runtime directory and herdr's
//!   (`sandbox::multiplexers`) and every socket `[rex.servers]` names ([`mask_paths`]) from every
//!   shell command.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::config::rex::RexConfig;

pub mod events;
pub mod told;
pub mod tools;
pub mod watch;

#[cfg(test)]
mod tests;

/// The tools' names, the one place they are spelt.
pub const LIST: &str = "rex.list";
pub const READ: &str = "rex.read";
pub const OPEN: &str = "rex.open";
pub const TYPE: &str = "rex.type";
pub const KEY: &str = "rex.key";
/// Every Rex tool, as the config's `[policy.tools]` checks them.
pub const NAMES: [&str; 5] = [LIST, READ, OPEN, TYPE, KEY];
/// The tools that act on a pane: every call asks the owner ([`tools::asks`]) unless his own
/// `[policy.tools]` line says `notify` ([`told`]).
pub const ACTS: [&str; 3] = [OPEN, TYPE, KEY];

/// Whether `tool` is a Rex tool.
pub fn is_tool(tool: &str) -> bool {
    NAMES.contains(&tool)
}

/// Whether `tool`'s result is outside text: a listing holds programs' own messages, a read a screen.
pub fn outside(tool: &str) -> bool {
    tool == LIST || tool == READ
}

/// Whether `tool` is one of the Rex tools that act.
pub fn is_act(tool: &str) -> bool {
    ACTS.contains(&tool)
}

/// How long one `rex` call may take (`rex --timeout` bounds its connection; this bounds the rest).
pub const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// The most bytes one `rex` call's output is read to: the rest is not read.
pub const OUTPUT_CAP: usize = 256 * 1024;

/// What a call's environment never carries over: the variables by which the `rex` program would
/// pick a pane, a client or a config of its own instead of the ones the call names.
const REX_VARS: [&str; 5] = [
    "REX_BLOCK",
    "REX_CLIENT",
    "REX_SESSION",
    "REX_CONFIG",
    "REX_SERVER",
];

/// The Lua script that reads one server as it is now (Rex's own scripting: one call, not one a
/// session): each session's label, each pane's label, and the status its program reports. It reads
/// no screen. Each session is attached to read its blocks and detached again.
pub const SNAPSHOT_LUA: &str = r#"local out = {}
for _, s in ipairs((rex.call("session.list") or {}).sessions or {}) do
  local panes = {}
  if pcall(rex.call, "session.attach", {session_id = s.session_id}) then
    local ok, r = pcall(rex.call, "session.list_blocks", {session_id = s.session_id})
    for _, b in ipairs((ok and r and r.blocks) or {}) do
      local st = nil
      if b.creator_name == "com.superlogical.terminal" then
        local ok2, got = pcall(rex.call, "block.method",
          {session_id = s.session_id, block_id = b.block_id, method = "program_status"})
        if ok2 then st = got end
      end
      table.insert(panes, {block_id = b.block_id, label = b.label, status = st})
    end
    pcall(rex.call, "session.detach", {session_id = s.session_id})
  end
  table.insert(out, {session_id = s.session_id, label = s.label, panes = panes})
end
return {sessions = out}
"#;

/// One server as the settings name it, and the program that reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rex {
    /// The server's name in `[rex.servers]`.
    pub name: String,
    /// What `rex --server` is given.
    pub server: String,
    /// The `rex` program.
    pub program: PathBuf,
}

impl Rex {
    /// The server `name` names, if `[rex.servers]` has it.
    pub fn of(cfg: &RexConfig, name: &str) -> Option<Self> {
        let s = cfg.servers.get(name)?;
        let server = s.server.trim();
        let server = match server.starts_with("~/") {
            true => crate::config::expand_home(server).display().to_string(),
            false => server.to_string(),
        };
        Some(Self {
            name: name.to_string(),
            server,
            program: cfg.program.as_deref().map_or_else(
                || PathBuf::from("rex"),
                |p| crate::config::expand_home(p.trim()),
            ),
        })
    }

    /// The whole argv of a call: the program, then the options every call carries (never start a
    /// server, no colour, a bounded connection, exactly this server), then `args`.
    pub fn argv(&self, args: &[String]) -> Vec<String> {
        let mut v = vec![
            self.program.display().to_string(),
            "--autostart=false".into(),
            "--color".into(),
            "never".into(),
            "--timeout".into(),
            "5s".into(),
            "--server".into(),
            self.server.clone(),
        ];
        v.extend(args.iter().cloned());
        v
    }

    /// The command for `args`, with nothing of a pane's own environment that would redirect it.
    pub fn command(&self, args: &[String]) -> tokio::process::Command {
        let argv = self.argv(args);
        let mut c = tokio::process::Command::new(&argv[0]);
        c.args(&argv[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for v in REX_VARS {
            c.env_remove(v);
        }
        c
    }

    /// Start `cmd`, registered as a child its spawner waits for (`theseus_kernel::children`), so the
    /// daemon's sweep never reaps it from under its wait.
    pub fn start(
        &self,
        mut cmd: tokio::process::Command,
    ) -> std::io::Result<tokio::process::Child> {
        use theseus_kernel::children::{self, Kind};
        children::spawn(Kind::Owned, || cmd.spawn(), tokio::process::Child::id)
    }

    /// Run `rex <args>`: its output, the newest [`OUTPUT_CAP`] bytes of it, and whether older bytes
    /// were dropped; or why it failed, in words (rex's own first line of error, which names no pane's
    /// text). Both streams are read to their end at once, so a long output never stalls the call.
    pub async fn run(&self, args: &[String]) -> Result<(String, bool), String> {
        let mut child = self.start(self.command(args)).map_err(|e| {
            format!(
                "the rex program ({}) did not start: {e}",
                self.program.display()
            )
        })?;
        let out = child.stdout.take().ok_or("rex gave no output")?;
        let err = child.stderr.take().ok_or("rex gave no output")?;
        let read = async {
            let (o, e) = tokio::join!(newest(out, OUTPUT_CAP), newest(err, 4096));
            let status = child.wait().await.map_err(|e| e.to_string())?;
            Ok::<_, String>((o?, e?, status))
        };
        let ((buf, cut), (e, _), status) = tokio::time::timeout(CALL_TIMEOUT, read)
            .await
            .map_err(|_| format!("rex did not answer within {} s", CALL_TIMEOUT.as_secs()))??;
        if !status.success() {
            let said = String::from_utf8_lossy(&e);
            let first = said.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            return Err(format!(
                "rex on server {} failed ({status}): {}",
                self.name,
                one_line(first, 300)
            ));
        }
        Ok((String::from_utf8_lossy(&buf).into_owned(), cut))
    }

    /// The server as it is now: [`SNAPSHOT_LUA`]'s answer.
    pub async fn snapshot(&self) -> Result<Snapshot, String> {
        let args = ["do", "-e", SNAPSHOT_LUA, "--json"].map(String::from);
        let (text, _) = self.run(&args).await?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| format!("rex's answer to the listing was not JSON: {e}"))?;
        Ok(Snapshot::parse(&v))
    }
}

/// The directories of the sockets `[rex.servers]` names (a value that begins with `/` or `~/`),
/// covered whole by every shell command's mask beside Rex's own runtime directory
/// (`sandbox::multiplexers`): so a server that starts after a job does is out of its reach too, as
/// Rex's own is. The settings refuse a socket whose directory is a shared one ([`shared_dir`]).
pub fn mask_paths(cfg: &RexConfig) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = cfg
        .servers
        .values()
        .map(|s| s.server.trim())
        .filter(|v| v.starts_with('/') || v.starts_with("~/"))
        .map(crate::config::expand_home)
        .filter_map(|p| p.parent().map(PathBuf::from))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Why a socket's directory cannot be covered whole, or none: it is the root, a directory every
/// program shares (`/tmp`, `/var/tmp`, `/dev/shm`, `/run`), a user's runtime directory itself (which
/// a shell command gets empty and of its own) or the home directory itself.
pub fn shared_dir(dir: &std::path::Path) -> Option<&'static str> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let shared = ["/", "/tmp", "/var/tmp", "/dev/shm", "/run", "/run/user"]
        .iter()
        .any(|d| dir == std::path::Path::new(d))
        || dir.parent() == Some(std::path::Path::new("/run/user"))
        || std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|r| dir == std::path::Path::new(&r));
    match (shared, home.as_deref() == Some(dir)) {
        (true, _) => Some("a directory every program shares"),
        (_, true) => Some("the home directory itself"),
        _ => None,
    }
}

/// Hide every socket directory [`mask_paths`] names from every shell command `sandbox` masks: the
/// runtime does this once it builds its sandbox, before any job starts. A directory not there yet is
/// made first (this user's alone, 0700), since the mask covers only what exists when a job starts and
/// a server started later would make its socket in it.
pub fn hide_sockets(cfg: &RexConfig, sandbox: &crate::sandbox::Sandbox) {
    use std::os::unix::fs::DirBuilderExt;
    for p in mask_paths(cfg) {
        if !p.exists() {
            if let Err(e) = std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&p)
            {
                tracing::warn!(dir = %p.display(), error = %e, "rex: a socket's directory could not be made, so it is not covered until it exists");
            }
        }
        sandbox.hide(p);
    }
}

/// `r` read to its end, keeping its newest `cap` bytes, and whether older ones were dropped.
async fn newest(mut r: impl AsyncRead + Unpin, cap: usize) -> Result<(Vec<u8>, bool), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut cut = false;
    loop {
        let n = r.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            if buf.len() > cap {
                buf.drain(..buf.len() - cap);
                cut = true;
            }
            return Ok((buf, cut));
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > cap * 2 {
            buf.drain(..buf.len() - cap);
            cut = true;
        }
    }
}

/// A server as it is now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub sessions: Vec<Session>,
}

/// A session and its panes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub label: String,
    pub panes: Vec<Pane>,
}

/// A pane: its block's id, its label, and what its program reports, if anything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pane {
    pub id: String,
    pub label: String,
    /// Each status record its programs report (a program may report more than one, by id).
    pub status: Vec<events::Record>,
}

impl Snapshot {
    /// [`SNAPSHOT_LUA`]'s JSON. Lua writes an empty list as `{}`, so either is read as none.
    pub fn parse(v: &Value) -> Self {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let sessions = list(&v["sessions"])
            .iter()
            .map(|s| Session {
                id: text(&s["session_id"]),
                label: text(&s["label"]),
                panes: list(&s["panes"])
                    .iter()
                    .map(|p| Pane {
                        id: text(&p["block_id"]),
                        label: text(&p["label"]),
                        status: list(&p["status"]["records"])
                            .iter()
                            .filter_map(events::Record::of)
                            .collect(),
                    })
                    .collect(),
            })
            .collect();
        Self { sessions }
    }

    /// Each pane with its session.
    pub fn panes(&self) -> impl Iterator<Item = (&Session, &Pane)> {
        self.sessions
            .iter()
            .flat_map(|s| s.panes.iter().map(move |p| (s, p)))
    }
}

/// A pane's names as a listing last saw them: its session's label and its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    pub session: String,
    pub pane: String,
}

/// What the runtime holds for Rex: the settings, and the names each pane last had, by server and
/// block id, which a card and a notice show beside the id. Filled by every listing.
#[derive(Debug, Default)]
pub struct Board {
    pub cfg: RexConfig,
    names: Mutex<HashMap<(String, String), Named>>,
}

impl Board {
    pub fn new(cfg: &RexConfig) -> Self {
        Self {
            cfg: cfg.clone(),
            names: Mutex::default(),
        }
    }

    /// The server `name`, if the settings name it.
    pub fn rex(&self, name: &str) -> Option<Rex> {
        Rex::of(&self.cfg, name)
    }

    /// Learn every pane's names from a listing of `server`.
    pub fn learn(&self, server: &str, snap: &Snapshot) {
        let mut names = self.names.lock().unwrap_or_else(|p| p.into_inner());
        for (s, p) in snap.panes() {
            names.insert(
                (server.to_string(), p.id.clone()),
                Named {
                    session: s.label.clone(),
                    pane: p.label.clone(),
                },
            );
        }
    }

    /// The names a listing last saw for the pane `block` of `server`.
    pub fn named(&self, server: &str, block: &str) -> Option<Named> {
        let names = self.names.lock().unwrap_or_else(|p| p.into_inner());
        names.get(&(server.to_string(), block.to_string())).cloned()
    }
}

/// `s` as one line of at most `max` characters: every control character a space, runs of
/// whitespace one space, and a cut marked with `…`. A program's own message and rex's errors are
/// shown through it, so neither can draw on a surface or run on.
pub fn one_line(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in s.chars() {
        let c = if c.is_control() || c.is_whitespace() {
            ' '
        } else {
            c
        };
        if c == ' ' {
            if !space && !out.is_empty() {
                out.push(' ');
            }
            space = true;
            continue;
        }
        space = false;
        out.push(c);
    }
    // Cut through `scrub::safe`, so a known value is kept whole or not at all and the scrub after finds it.
    crate::scrub::safe::head_marked(out.trim_end(), max)
}

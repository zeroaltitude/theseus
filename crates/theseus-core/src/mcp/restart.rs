//! `mcp.restart` (issue 70): a failed MCP server started again from chat, by the owner alone.
//!
//! After a server crashes three times in ten minutes the board parks it `failed` and waits on one
//! signal, a restart (and, since issue 81, a slow retry of its own: `retry.rs`). Until the tool only
//! `theseus mcp restart <name>` sent a restart, so the owner left the chat for a terminal. The tool
//! is that command's second door, **not a second road**: both reach [`McpBoard::restart_named`],
//! which is `mcp.restart`'s method (`rpc/mcp.rs`), with the same
//! refusals in the same words, a disabled server and one that is not configured.
//!
//! - **Who.** The owner's own turn in a private place, by the wall the settings tools keep
//!   (`config_change::wall`: never a shared place, a task, a routine's run, the self loop, a job or a
//!   connected client), and two walls more, as `mcp.attach` and `proc.sudo` keep them: a message that
//!   came through an agent's process is not his own word, and neither is another participant's turn
//!   (issue 76). A shared place is not offered the tool at all (`places`), and a call made there
//!   anyway is declined by that rule, in its own words.
//! - **No card.** It starts one connection and changes no setting, so it asks nothing. It inherits
//!   `[policy] enforcement`, as the looks and the sign-in offer do, and the shipped template's `notify`
//!   makes each restart a notice (`tool.notified`); the template names it (`# "mcp.restart" = "notify"`).
//! - **What it says.** `restarting` is no answer to "is it back?", so the call waits, bounded, for
//!   what the start came to ([`McpBoard::restart_and_settle`]): ready with its tools, ended again
//!   (and how, in the daemon's words), or still starting when the wait ran out. A server that needs a
//!   sign-in is said to, since no restart helps. **A server's own words are never repeated** (only the
//!   HTTP status and a standard code, [`attached::refusal`]): they are outside text, and the owner
//!   reads the rest in `theseus mcp`.
//! - **A restart asked while a start is in flight** takes effect when that attempt ends, as the CLI's
//!   does (`McpBoard::restart`): the board does not cut a start short.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};
use tokio::time::Instant;

use super::{attached, McpBoard, Server, State, CRASHES_TO_FAIL};
use crate::config_change::wall;
use crate::toolrun::{ToolRuntime, TurnCtx};

pub const RESTART: &str = "mcp.restart";
/// The tool's names, as the config's `[policy.tools]` checks them.
pub const NAMES: [&str; 1] = [RESTART];

/// The longest one call waits for a start to come to something, however long the server's own
/// `start_timeout_secs` is: the board's attempt ends by then (a start is cut at its timeout), so the
/// wait is the server's own limit and a little slack, and never a turn held for minutes.
pub const MAX_WAIT: Duration = Duration::from_secs(60);
/// What the wait adds to the server's `start_timeout_secs`: the board's own work after an attempt ends.
const SLACK: Duration = Duration::from_secs(5);

/// Why a restart was refused, in the words both doors say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// `enabled = false` in its table: nothing starts it.
    Disabled,
    /// No such server; these are the ones there are.
    Unknown { known: Vec<String> },
}

impl Refused {
    /// The refusal as `mcp.restart` has always said it: the CLI, the cockpit and the tool.
    pub fn words(&self, name: &str) -> String {
        match self {
            Refused::Disabled => format!(
                "MCP server {name} is disabled (enabled = false in its [mcp.servers] table)"
            ),
            Refused::Unknown { known } => format!(
                "no MCP server {name:?} is configured (the servers: {})",
                if known.is_empty() {
                    "none".to_string()
                } else {
                    known.join(", ")
                }
            ),
        }
    }
}

/// What a restart came to, as the tool says it.
#[derive(Debug, Clone, PartialEq)]
pub struct Restarted {
    pub name: String,
    /// The state it was in when asked.
    pub was: State,
    /// The state when the wait ended.
    pub now: State,
    /// Whether the start came to something (up, or ended again) rather than the wait running out.
    pub settled: bool,
    /// The tools it lists now.
    pub tools: usize,
    /// How its last connection ended, in the daemon's words (`ended_how`), when it did.
    pub how: Option<String>,
    /// The daemon's own reason a server that signs in waits for one.
    pub sign_in: Option<String>,
    /// How long the call waited, in milliseconds.
    pub waited_ms: u64,
    /// The wait's bound, in seconds.
    pub bound_secs: u64,
}

/// How a connection that did not stay up ended, from the board's reason: the HTTP status and a standard
/// code, or a JSON-RPC number, as a conversation that attached a server is told (`attached::failed_note`),
/// and for anything else only that it did not come up. Never a word of the server's own.
pub fn ended_how(why: Option<&str>) -> String {
    match why.and_then(attached::refusal) {
        Some(r) => format!("it refused the connection with {r}"),
        None => "its connection did not come up".to_string(),
    }
}

fn plural(n: usize) -> String {
    match n {
        1 => "1 tool".to_string(),
        n => format!("{n} tools"),
    }
}

impl Restarted {
    /// What the model reads, and says to the owner.
    pub fn words(&self) -> String {
        let name = &self.name;
        // `needs sign-in` is the state's name and reads wrong after "was".
        let was = match self.was {
            State::NeedsSignIn => "waiting for a sign-in",
            s => s.as_str(),
        };
        let head = format!("MCP server {name} was {was}; it was started again");
        if !self.settled {
            return format!(
                "{head} and had not finished starting after {} s (the wait's bound); it is {} now and \
                 Theseus keeps going. `theseus mcp` shows where it is.",
                self.bound_secs,
                self.now.as_str()
            );
        }
        let took = format!("{:.1} s", self.waited_ms as f64 / 1000.0);
        match self.now {
            State::Ready => format!(
                "{head} and is ready now, with {} (up in {took}).",
                plural(self.tools)
            ),
            State::NeedsSignIn => format!(
                "{head}, and it needs a sign-in{}: starting it again does not help until the owner \
                 signs in. The owner can press the Sign in button (offer it with mcp_sign_in_offer) or \
                 run `theseus mcp login {name}`.",
                self.sign_in
                    .as_deref()
                    .map(|w| format!(" ({w})"))
                    .unwrap_or_default()
            ),
            State::Failed => format!(
                "{head} and ended again: {}. It is failed again ({CRASHES_TO_FAIL} crashes in ten \
                 minutes) and parked: Theseus tries it again by itself every 10 to 30 minutes. If \
                 its cause is not fixed, starting it again will not help; `theseus mcp` shows its \
                 reason to the owner.",
                self.how.as_deref().unwrap_or("its connection did not come up")
            ),
            now => format!(
                "{head} and ended again: {}. Theseus keeps trying by itself (it is {} now); a third \
                 crash in ten minutes leaves it failed, and then it is tried again by itself every \
                 10 to 30 minutes. If its cause is not fixed, starting it again will not help; \
                 `theseus mcp` shows its reason to the owner.",
                self.how.as_deref().unwrap_or("its connection did not come up"),
                now.as_str()
            ),
        }
    }

    /// The same, as the call's structured result.
    pub fn meta(&self) -> Value {
        json!({
            "server": self.name,
            "was": self.was.as_str(),
            "now": self.now.as_str(),
            "settled": self.settled,
            "tools": self.tools,
            "waited_ms": self.waited_ms,
        })
    }
}

impl McpBoard {
    /// `mcp.restart`: the one road under both doors. Start the server again now, a failed one
    /// included, its crashes forgotten; the state it was in, or why not (a disabled server is never
    /// started, and one that is not configured is not there).
    pub fn restart_named(self: &Arc<Self>, name: &str) -> Result<State, Refused> {
        match self.restart(name) {
            Some(State::Disabled) => Err(Refused::Disabled),
            Some(was) => Ok(was),
            None => Err(self.unknown()),
        }
    }

    /// The refusal for a name that is no server here: the servers there are, as health lists them.
    fn unknown(&self) -> Refused {
        Refused::Unknown {
            known: self.status().into_iter().map(|s| s.name).collect(),
        }
    }

    /// The server `name`: configured, or attached live (`restart` reaches the same two).
    fn find(&self, name: &str) -> Option<Arc<Server>> {
        self.servers
            .get(name)
            .cloned()
            .or_else(|| self.loaded_server(name))
    }

    /// [`Self::restart_named`], then the wait for what the start came to: up, or ended again, or the
    /// bound, which is the server's own start timeout and a little slack, never past [`MAX_WAIT`].
    /// The wait is on the server's own change signal (a call waiting for a server uses it), and on
    /// tokio's clock, so a test runs it on a paused one.
    pub async fn restart_and_settle(self: &Arc<Self>, name: &str) -> Result<Restarted, Refused> {
        let s = self.find(name).ok_or_else(|| self.unknown())?;
        // Listen and count before asking, so nothing the restart does is missed or mistaken: a ready
        // server still reads `ready` for a moment after the ask, until its old connection is gone.
        let mut changed = s.changed.subscribe();
        let (ups, downs) = {
            let l = s.live();
            (l.ups, l.downs)
        };
        let was = self.restart_named(name)?;
        let bound =
            (Duration::from_secs(s.cfg.start_timeout_secs).saturating_add(SLACK)).min(MAX_WAIT);
        let t0 = Instant::now();
        let deadline = t0 + bound;
        let report = |settled: bool| {
            let l = s.live();
            let now = l.state.unwrap_or(State::Stopped);
            Restarted {
                name: name.to_string(),
                was,
                now,
                settled,
                tools: l.tools.len(),
                how: (settled && !matches!(now, State::Ready | State::NeedsSignIn))
                    .then(|| ended_how(l.last_error.as_deref())),
                sign_in: l.last_error.clone().filter(|_| now == State::NeedsSignIn),
                waited_ms: u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX),
                bound_secs: bound.as_secs(),
            }
        };
        loop {
            if came_to(&s, ups, downs) {
                return Ok(report(true));
            }
            match tokio::time::timeout_at(deadline, changed.changed()).await {
                Ok(Ok(())) => {}
                // The bound ran out (or the board is gone): one last look, then say which.
                _ => return Ok(report(came_to(&s, ups, downs))),
            }
        }
    }
}

/// Whether the start this restart began has come to something: the server came up since (`ups`
/// counted before the ask), or a start or connection of it ended since (`downs`). The counter says
/// it, not the state that follows: a restart asked while a start was in flight leaves a permit that
/// the board takes the moment the attempt ends, so it can pass `restarting` before anyone looks.
fn came_to(s: &Server, ups: u64, downs: u64) -> bool {
    let l = s.live();
    let up = l.ups > ups && l.state == Some(State::Ready) && l.client.is_some();
    up || l.downs > downs
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    name: String,
}

/// Register the tool where an MCP server can exist: one is configured, or the settings are a file,
/// which an attach by asking writes to (so a server may be attached while the daemon runs). A daemon
/// with neither carries no restart tool, and no request a default test config builds carries it
/// (as `look::register` and `sudo::register` hold theirs back).
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if !cfg.mcp.servers.is_empty() || cfg.config_file.is_some() {
        r.register(Arc::new(Restart));
    }
}

/// `mcp.restart`.
pub struct Restart;

impl Tool for Restart {
    fn name(&self) -> &str {
        RESTART
    }

    fn description(&self) -> &str {
        "Start an MCP server again now, on the owner's word: one parked failed (three crashes in ten \
         minutes; it is retried on its own every 10 to 30 minutes, and this starts it now), stuck, \
         or whose cause was fixed on the provider's side. It starts one connection and changes no setting, so it asks nothing. It waits for what the \
         start came to and says it: ready, with its tools; ended again, and how; or still starting. A \
         server that needs a sign-in is not helped by a restart: offer the Sign in button. Name the \
         server as `theseus mcp` lists it. Offered only to the owner, in a private place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "The MCP server's name, as attached."}
            },
            "required": ["name"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Run
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i: Input = parse(input)?;
        Ok(Plan {
            summary: format!("start the MCP server {} again", i.name),
            ..Default::default()
        })
    }
}

/// Why this turn may not restart a server, or none: the settings' wall, then a message that came
/// through an agent's process, then another participant's turn (issue 76).
pub fn refusal(tc: &TurnCtx<'_>) -> Option<String> {
    if let Some(why) = wall::refusal(tc) {
        return Some(worded(why));
    }
    // The agent behind this turn's input: on the sink, and, for a turn that goes on after an approval
    // or a wait, as the input path kept it.
    let kept = tc
        .store
        .get_meta::<String>(&crate::rpc::agent_input_key(tc.session_id))
        .ok()
        .flatten();
    if let Some(agent) = tc.sink.agent.clone().or(kept) {
        return Some(format!(
            "{RESTART} is the owner's own act, and this message came through an agent's process \
             ({agent}): it is not offered. The owner asks in their own words, from a DM, their own \
             terminal or the web UI"
        ));
    }
    tc.others_turn().then(|| {
        format!(
            "{RESTART} is the owner's own act, and this turn is another participant's (a guest's, a \
             bot's or a job's): it is not offered here"
        )
    })
}

/// The wall's refusal in this tool's words.
fn worded(why: &str) -> String {
    let what = "start an MCP server again";
    match why {
        w if w == wall::NOT_PRIVATE => format!(
            "{RESTART} can {what}, so it is only for the owner's own private place: it is not \
             offered in a shared one"
        ),
        w if w == wall::NOT_ALONE => format!(
            "{RESTART} can {what}, so it is for a place only the owner writes in: this one is \
             shared with others"
        ),
        w if w == wall::NOT_A_TASK => format!(
            "{RESTART} is not for a task's session (a routine's run is one): a task may not {what}; \
             report what is needed and the owner asks for it"
        ),
        _ => format!(
            "{RESTART} is only for the owner's own conversation: this session belongs to a job, the \
             self-improvement loop or a connected client, none of which may {what}"
        ),
    }
}

/// What a call run again after a restart answers: whether the server was started again is not known,
/// and it is never asked again. The daemon starts every MCP server when it starts, so it is up or
/// trying whatever this call did.
pub const NOT_KNOWN: &str = "Theseus stopped while this restart ran, so whether the server was \
     started again is not known; it was not asked again. Theseus starts every MCP server when it \
     starts, and `theseus mcp` shows where this one is.";

/// A call run again after a restart (the harness's re-run of a call whose outcome was not recorded):
/// unknown, and never run twice.
pub fn again() -> Result<(String, Value), String> {
    Ok((NOT_KNOWN.into(), json!({"outcome_unknown": true})))
}

/// Run `mcp.restart`: the wall, then the one road, then the wait. A refusal is the call's error, in
/// the words the CLI says it. The wait is a task a cancel reaches (`/stop` ends it at once, and the
/// restart it asked for stands, as the board's does).
pub async fn run(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    input: &Value,
    correlation_id: &str,
) -> Result<(String, Value), String> {
    if let Some(why) = refusal(tc) {
        return Err(why);
    }
    let i: Input = parse(input)?;
    let board = rt
        .extend
        .board()
        .ok_or("the MCP board is not running, so no server can be started again")?;
    let name = i.name.clone();
    let mut task = tokio::spawn(async move { board.restart_and_settle(&name).await });
    let _stoppable = rt.stops.track(correlation_id, task.abort_handle());
    match (&mut task).await {
        Ok(Ok(done)) => Ok((done.words(), done.meta())),
        Ok(Err(refused)) => Err(refused.words(&i.name)),
        Err(e) if e.is_cancelled() => Err(crate::extend::STOPPED.into()),
        Err(e) => Err(format!("the restart failed: {e}")),
    }
}

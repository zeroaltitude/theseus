//! `proc.sudo`: a command run as root, through its own tool and never a shell
//! command (lane D of the amendment to build 230). The owner, 2026-12-05: "we
//! do have to have a way to sudo, but we should bring that back independently
//! of shell commands", and "a sudo tool looks like the normal shell tool, but
//! here we can put up an approve button deterministically".
//!
//! - **It looks like `proc.run`**: `argv` (one program, no shell) or `command`
//!   (a line in `/bin/bash -c`), `cwd`, `timeout_secs` and `background`, and
//!   the same jobs (`job_read`, `job_wait`, `job_stop`, a run past its limit
//!   going on in the background). No `env`, `steps` or `sandbox`.
//! - **Every call asks** ([`asks`]): the gate's order ends with it, and the
//!   gate applies it once more to what the order and `undo.v1` returned, so no
//!   posture, grant, mode, routine, tightening, allow list or judgment lowers
//!   it. Nothing offers a second yes (a grant, a mode), and one press binds
//!   one action, which is one call.
//! - **Only the owner, in his own private turn** ([`refusal`]): the settings'
//!   wall (a private place only he writes in, his own conversation, not a
//!   task, a routine's run, the self loop or an MCP client's session), no
//!   agent's or job's input, and no other participant's turn (a bot's or a
//!   guest's, issue 76). Refused at the gate, before any card. Only his own
//!   press answers the card (`rpc/sudo_card.rs`): no agent's process, no
//!   channel, no yes typed in words.
//! - **How it runs**: the daemon's own job wrapper runs sudo itself, at L0 and
//!   outside any mask a shell child gets. With a password (`[sudo] password`,
//!   a `[secrets]` entry), one `/bin/sh` runs three sudo calls
//!   ([`CHECK_THEN_RUN`]): `sudo -S -p '' -v` reads the password from the
//!   input and checks it, then the shell's input becomes /dev/null and `sudo
//!   -n -- <argv>` runs the command on what the check left sudo remembering,
//!   then `sudo -k` forgets it. So the command never reads the password, whatever
//!   sudoers asks of it (review r1's first finding, ruled (a)). Without a
//!   password, `sudo -n -k -- <argv>`, when sudo's own refusal is the answer
//!   and the result says how to name a password. The sudo run is the first on
//!   the job's PATH that root owns ([`program`]), and the shell, named by
//!   its path, is a file root owns; a debug build runs only a test's stand-in
//!   for sudo.
//! - **The password** comes from the secrets board, goes into a pipe the
//!   wrapper hands the shell (`theseus_kernel::job::spawn_detached_fed`), and
//!   is never in the call, its plan, an argv, an environment, the command's
//!   input, the spool, a row or a result: the scrubber knows it as a
//!   `[secrets]` value, and a sudo job's output is scrubbed of it besides
//!   ([`Board::scrubbed`]), should the command print it from anywhere else.
//! - **The record**: `action.confirm_answered` (who pressed), `tool.job_started`
//!   (the argv as run, sudo's flags included) and `action.succeeded` or
//!   `action.failed` (its exit code and how long it took), under one
//!   correlation id. Jev's gate judges it as it judges every call that acts.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::{
    parse, Access, Backend, JobSpec, Plan, Resource, Retry, Tool, ToolClass, ToolCtx,
};
use zeroize::Zeroizing;

use crate::policy::{Decision, Posture};
use crate::secrets::{SecretBoard, Waited};
use crate::toolrun::TurnCtx;

pub mod program;

#[cfg(test)]
mod tests;

/// The tool's name.
pub const TOOL: &str = "proc.sudo";

/// Its names, as the config's `[policy.tools]` checks them.
pub const NAMES: [&str; 1] = [TOOL];

/// The shell a `command` runs in, by its path: root's PATH is sudo's own.
pub const BASH: &str = "/bin/bash";

/// The shell that holds a password's sudo calls ([`CHECK_THEN_RUN`]), by its
/// path, never looked for on a PATH: it is handed the password, so it is
/// root's ([`program::root_owned`]).
pub const SH: &str = "/bin/sh";

/// What [`SH`] runs when a password is configured, with `$0` the tool's name
/// (what an error of the shell's own begins with), `$1` the sudo and the
/// command after it (ruling (a) on review r1's first finding):
/// - `sudo -S -p '' -v` reads the password, the one line on the shell's
///   input, checks it, and has sudo remember it for this shell (its default
///   `timestamp_type` keys that on the parent's pid when there is no
///   terminal). On a failure nothing else runs: its status is the job's.
/// - `exec </dev/null`: from here on the shell's input is /dev/null, so
///   neither the command nor `sudo -k` holds the pipe. A line `-v` left
///   unread (sudoers asked it for no password) is in no process's input.
/// - `sudo -n -- <argv> </dev/null` runs the command on what `-v` left
///   remembered, its input /dev/null (said twice, the ruling's words), and
///   never asks: where sudo keeps nothing between two calls
///   (`timestamp_timeout = 0`) it refuses with "a password is required", so
///   the tool fails closed.
/// - `sudo -k` forgets it, and the shell ends with the command's status. Not
///   the last command, so no shell runs it in its own place (an exec would
///   give it another parent, and forget nothing).
pub const CHECK_THEN_RUN: &str = concat!(
    "sudo=$1; shift; ",
    "\"$sudo\" -S -p '' -v || exit; ",
    "exec </dev/null; ",
    "\"$sudo\" -n -- \"$@\" </dev/null; ran=$?; ",
    "\"$sudo\" -k; exit $ran"
);

/// A call gives exactly one of these.
const ONE_OF: &str =
    "give exactly one of argv (one program, no shell) and command (a line run in bash)";

/// Why a yes typed or spoken in words does not answer a sudo call's card.
pub const BY_PRESS: &str = "a command run as root is allowed by the owner's own press of Approve, \
     or from his own terminal or the web UI: a yes in words does not count";

/// Why a sudo job bound for the sandbox does not start: never reached, since
/// the class is never L1 (`rsi::own_tree::l1_of`).
pub const AT_L1: &str =
    "proc.sudo runs outside the sandbox only, and this call was bound for it; nothing ran";

/// Why a call waits, in the reason's parenthesis: what every card of this tool
/// says it asks for.
pub const ASKS: &str =
    "sudo runs it as root: every call waits for the owner's own press, and no setting lowers that";

/// `proc.sudo`'s input.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    #[serde(default)]
    argv: Option<Vec<String>>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u64>,
    /// Answer at once with the job's handle: the runtime reads it from the
    /// input (`run_job`), as `proc.run`'s; the plan says it.
    #[serde(default)]
    background: bool,
}

impl Args {
    /// What sudo runs: `argv`, or `command` in bash.
    fn program(&self) -> Result<Vec<String>, String> {
        match (&self.argv, &self.command) {
            (Some(_), Some(_)) => Err(ONE_OF.into()),
            (None, None) => Err(format!("name a command: {ONE_OF}")),
            (Some(a), None) if a.first().is_none_or(|p| p.trim().is_empty()) => {
                Err("argv must name a program".into())
            }
            (Some(a), None) => Ok(a.clone()),
            (None, Some(c)) if c.trim().is_empty() => Err("command must not be empty".into()),
            (None, Some(c)) => Ok(vec![BASH.into(), "-c".into(), c.clone()]),
        }
    }

    /// The command as the owner reads it: the line, or the argv quoted as a
    /// shell would need it.
    fn shown(&self) -> String {
        match (&self.command, &self.argv) {
            (Some(c), _) => c.clone(),
            (None, Some(a)) => a.iter().map(|w| quoted(w)).collect::<Vec<_>>().join(" "),
            (None, None) => String::new(),
        }
    }

    fn timeout(&self, ctx: &ToolCtx) -> u64 {
        self.timeout_secs
            .unwrap_or(ctx.proc_timeout_secs)
            .clamp(1, ctx.proc_timeout_max_secs.max(1))
    }
}

/// A word as a shell would need it quoted, plain when it needs none.
fn quoted(w: &str) -> String {
    let plain = !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c));
    match plain {
        true => w.to_string(),
        false => format!("'{}'", w.replace('\'', r"'\''")),
    }
}

/// Register the tool, in a daemon started from a config (a file, or the
/// vault's note), as the looks are (`look::register`): a default test config
/// has neither, so the tests that size a request's tools are not moved by it.
/// The gate and the wall decide who may call it.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.config_file.is_some() || cfg.config_copy.is_some() {
        r.register(Arc::new(Sudo));
    }
}

/// `proc.sudo`, the toollet: its schema, its plan, and the command's job. The
/// runtime makes the job sudo's ([`Board::prepare`]).
pub struct Sudo;

impl Tool for Sudo {
    fn name(&self) -> &'static str {
        TOOL
    }
    fn description(&self) -> &'static str {
        "Run one command as root with sudo, outside the shell sandbox: installing a package, a system service, a file root owns. Every call waits for the owner's own press of Approve on a card that shows the exact command, its directory and its time limit; one press runs one call, and no setting lowers that. Only in the owner's own private conversation. `argv` runs one program as root with no shell; `command` runs a line in bash as root. Never for what proc_run can do as the owner. Its jobs are proc_run's: a run past its time limit goes on in the background (job_read, job_wait, job_stop), and `background` starts one so at once. With no sudo password configured, sudo runs with -n, so only what sudoers allows without a password runs."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "argv": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "One program and its arguments, run as root with no shell, e.g. [\"apt-get\", \"install\", \"-y\", \"jq\"]. Give exactly one of argv and command."},
                "command": {"type": "string", "minLength": 1, "description": "A line run as root in bash (/bin/bash -c), with its pipes, redirects and variables."},
                "cwd": {"type": "string", "description": "Working directory. Default: the working directory."},
                "timeout_secs": {"type": "integer", "minimum": 1, "description": "Kill it after this many seconds."},
                "background": {"type": "boolean", "description": "Answer at once with the job's id and leave it running: job_read shows its latest output, job_wait waits for its end, job_stop stops it."}
            },
            "additionalProperties": false
        })
    }
    fn class(&self) -> ToolClass {
        ToolClass::Run
    }
    fn backend(&self) -> Backend {
        Backend::Job
    }
    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }
    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let a: Args = parse(input)?;
        let argv = a.program()?;
        let cwd = a
            .cwd
            .as_deref()
            .map_or_else(|| ctx.cwd.clone(), |p| ctx.resolve(p));
        Ok(Plan {
            summary: format!(
                "run `{}` as root in {}, with a time limit of {} s{}",
                a.shown(),
                cwd.display(),
                a.timeout(ctx),
                if a.background {
                    ", in the background"
                } else {
                    ""
                }
            ),
            resources: vec![Resource {
                path: cwd,
                access: Access::Exec,
            }],
            argv: Some(argv),
            ..Default::default()
        })
    }
    fn job(&self, input: &Value, ctx: &ToolCtx) -> Result<JobSpec, String> {
        let a: Args = parse(input)?;
        let cwd = a
            .cwd
            .as_deref()
            .map_or_else(|| ctx.cwd.clone(), |p| ctx.resolve(p));
        if !cwd.is_dir() {
            return Err(format!(
                "working directory {} does not exist",
                cwd.display()
            ));
        }
        Ok(JobSpec {
            argv: a.program()?,
            cwd,
            timeout_secs: a.timeout(ctx),
            env: Vec::new(),
        })
    }
    fn rest(&self, _left_out: &str) -> String {
        "what was dropped is gone: run it again printing less, or with its output sent to a file \
         that fs_read then reads in ranges"
            .into()
    }
}

/// The decision for a call of `tool`: for `proc.sudo`, `approve` whatever
/// came before, with its own reason; any other call's, as it was. The gate's
/// order ends with it, and the gate applies it again to what the order and
/// `undo.v1` returned, so every path to a decision ends here.
pub fn asks(tool: &str, d: Decision, summary: &str) -> Decision {
    if tool != TOOL {
        return d;
    }
    Decision {
        posture: Posture::Approve,
        reason: format!("{summary}: {TOOL} — approve ({ASKS})"),
        notify: None,
        floor: false,
        granted: None,
        outside: d.outside,
    }
}

/// Why this turn may not call `tool`, or none: always none for any other tool.
/// For `proc.sudo`, the settings' wall (`config_change::wall`), then an
/// agent's or a job's input, then another participant's turn.
pub fn refusal(tc: &TurnCtx<'_>, tool: &str) -> Option<String> {
    if tool != TOOL {
        return None;
    }
    if let Some(why) = crate::config_change::wall::refusal(tc) {
        return Some(worded(why));
    }
    // The agent behind this turn's input: on the sink, and, for a turn that
    // goes on after an approval or a wait, as the input path kept it.
    let kept = tc
        .store
        .get_meta::<String>(&crate::rpc::agent_input_key(tc.session_id))
        .ok()
        .flatten();
    if let Some(agent) = tc.sink.agent.clone().or(kept) {
        return Some(format!(
            "{TOOL} is the owner's own act, and this message came through a process that is not \
             his own hand ({agent}): it is not offered. The owner asks in his own words, from a \
             DM, his own terminal or the web UI"
        ));
    }
    tc.others_turn().then(|| {
        format!(
            "{TOOL} is the owner's own act, and this turn is another participant's (a guest's, a \
             bot's or a job's): it is not offered here"
        )
    })
}

/// The wall's refusal in this tool's words.
fn worded(why: &str) -> String {
    use crate::config_change::wall;
    let what = "run a command as root";
    match why {
        w if w == wall::NOT_PRIVATE => format!(
            "{TOOL} can {what}, so it is only for the owner's own private place: it is not \
             offered in a shared one"
        ),
        w if w == wall::NOT_ALONE => format!(
            "{TOOL} can {what}, so it is for a place only the owner writes in: this one is \
             shared with others"
        ),
        w if w == wall::NOT_A_TASK => format!(
            "{TOOL} is not for a task's session (a routine's run is one): a task may not {what}; \
             report what is needed and the owner asks for it"
        ),
        _ => format!(
            "{TOOL} is only for the owner's own conversation: this session belongs to a job, the \
             self-improvement loop or a connected client, none of which may {what}"
        ),
    }
}

/// What the runtime holds for `proc.sudo`: the `[secrets]` entry of its
/// password, the board that resolves it, and a test's stand-in for sudo.
#[derive(Default)]
pub struct Board {
    password: Option<String>,
    secrets: Option<Arc<SecretBoard>>,
    stand_in: Mutex<Option<PathBuf>>,
}

/// A sudo job as it is started: its argv (sudo's, or [`SH`]'s holding
/// [`CHECK_THEN_RUN`]), and the bytes its standard input holds (the password and a
/// newline), if any.
pub struct Prepared {
    pub argv: Vec<String>,
    pub stdin: Option<Zeroizing<Vec<u8>>>,
}

/// What a test sets for a debug build to run instead of sudo: the stand-in's
/// path. A release build reads nothing of it.
pub const TEST_SUDO: &str = "THESEUS_TEST_SUDO";

impl Board {
    pub fn new(cfg: &crate::Config, secrets: Arc<SecretBoard>) -> Self {
        Self {
            password: cfg.sudo.password.clone(),
            secrets: Some(secrets),
            stand_in: Mutex::new(None),
        }
    }

    /// Whether a password is configured (`[sudo] password`).
    pub fn has_password(&self) -> bool {
        self.password.is_some()
    }

    /// Run `sudo` at `path` instead of looking for one: a test's stand-in.
    #[cfg(test)]
    pub(crate) fn stand_in(&self, path: PathBuf) {
        *self.stand_in.lock().unwrap() = Some(path);
    }

    /// The sudo this call runs: a test's stand-in, else in a debug build the
    /// one `THESEUS_TEST_SUDO` names (never a real one), else the first on
    /// `path` that root owns ([`program::trusted`]).
    pub fn program(&self, path: Option<&str>) -> Result<PathBuf, String> {
        if let Some(p) = self.stand_in.lock().unwrap().clone() {
            return Ok(p);
        }
        if cfg!(debug_assertions) {
            return std::env::var_os(TEST_SUDO)
                .map(PathBuf::from)
                .ok_or_else(|| {
                    format!(
                    "this is a debug build, which runs no real sudo: {TEST_SUDO} names a test's \
                     stand-in"
                )
                });
        }
        program::trusted(path)
    }

    /// The job of `argv` as sudo runs it. With no password configured,
    /// `sudo -n -k -- <argv>` and no input. With one, [`SH`] running
    /// [`CHECK_THEN_RUN`] with the sudo and `argv` after it, and the password on its
    /// input: waited for as a turn waits for its secrets, and refused when it
    /// did not resolve, is too short for the scrubber to keep out of what
    /// Theseus shows, or holds a line break.
    pub async fn prepare(&self, argv: &[String], path: Option<&str>) -> Result<Prepared, String> {
        let sudo = self.program(path)?.display().to_string();
        let Some(name) = &self.password else {
            let mut out: Vec<String> = vec![sudo, "-n".into(), "-k".into(), "--".into()];
            out.extend(argv.iter().cloned());
            return Ok(Prepared {
                argv: out,
                stdin: None,
            });
        };
        program::root_owned(Path::new(SH)).map_err(|why| {
            format!(
                "{SH} would be handed sudo's password, and it is not a file only root may write \
                 ({why}), so it is not used; nothing ran"
            )
        })?;
        let value = self.password_value(name).await?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(value.len() + 1));
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(b'\n');
        let mut out: Vec<String> = vec![
            SH.into(),
            "-c".into(),
            CHECK_THEN_RUN.into(),
            TOOL.into(),
            sudo,
        ];
        out.extend(argv.iter().cloned());
        Ok(Prepared {
            argv: out,
            stdin: Some(bytes),
        })
    }

    async fn password_value(&self, name: &str) -> Result<Zeroizing<String>, String> {
        let board = self
            .secrets
            .as_ref()
            .ok_or_else(|| format!("no secrets board holds [secrets] {name}"))?;
        let value = match board.wait(name, crate::turn::SECRET_WAIT).await {
            Waited::Ready(s) => Zeroizing::new(s.expose().to_string()),
            Waited::Failed(why) => {
                return Err(format!(
                    "sudo's password, the [secrets] entry {name}, did not resolve ({why}); \
                     nothing ran"
                ))
            }
            Waited::Resolving => {
                return Err(format!(
                    "sudo's password, the [secrets] entry {name}, is still resolving; nothing ran"
                ))
            }
            Waited::Absent => {
                return Err(format!(
                    "sudo's password names [secrets] {name}, which is not configured; nothing ran"
                ))
            }
        };
        if !crate::scrub::protectable(&value) {
            return Err(format!(
                "sudo's password, the [secrets] entry {name}, is shorter than {} characters, too \
                 short for Theseus to keep out of what it shows, so it is not used; nothing ran",
                crate::scrub::MIN_VALUE
            ));
        }
        if value.contains(['\n', '\r', '\0']) {
            return Err(format!(
                "sudo's password, the [secrets] entry {name}, holds a line break, which sudo reads \
                 as its end; nothing ran"
            ));
        }
        Ok(value)
    }

    /// `text`, a sudo job's output, with its password replaced by the
    /// scrubber's marker; any other tool's as it is.
    pub fn scrubbed(&self, tool: &str, text: String) -> String {
        let (Some(name), Some(board), true) = (&self.password, &self.secrets, tool == TOOL) else {
            return text;
        };
        let Some(value) = board.get(name) else {
            return text;
        };
        crate::scrub::Scrubber::with_values(vec![(value.expose().to_string(), name.clone())])
            .scrub(&text)
            .0
    }

    /// The line a sudo result ends with when sudo refused for want of a
    /// password: with none configured, how the owner names one; with one,
    /// why the password sudo took did not reach the command.
    pub fn hint(&self, tool: &str, out: &str) -> Option<String> {
        if tool != TOOL || !out.contains("a password is required") {
            return None;
        }
        Some(match self.password {
            None => {
                "[sudo asked for a password, and none is configured: the owner can name one in \
                 the config, as a [secrets] entry such as sudo_password = \
                 \"op://<vault>/<item>/password\" and [sudo] password = \"sudo_password\"; until \
                 then only what sudoers allows without a password runs]"
                    .into()
            }
            // `-v` took it (the shell goes on only then), and `-n` found
            // nothing remembered.
            Some(_) => "[sudo took the configured password, then refused the command for want of \
                 one: sudoers here remembers no password from one sudo call to the next \
                 (timestamp_timeout = 0, or a timestamp_type that keeps none without a \
                 terminal), and proc.sudo never hands the password to the command itself, so \
                 only what sudoers allows without a password runs]"
                .into(),
        })
    }
}

/// A call's command as the owner reads it on its card: the line, or the argv
/// quoted as a shell would need it; empty for input that does not parse.
pub fn shown(input: &Value) -> String {
    parse::<Args>(input).map(|a| a.shown()).unwrap_or_default()
}

/// The card's preview of a call of this tool: the command, its directory and
/// its time limit.
pub fn preview(input: &Value, ctx: &ToolCtx) -> Option<theseus_protocol::ConfirmPreview> {
    let a: Args = parse(input).ok()?;
    let dir = a
        .cwd
        .as_deref()
        .map_or_else(|| ctx.cwd.clone(), |d| ctx.resolve(d));
    Some(theseus_protocol::ConfirmPreview {
        kind: theseus_protocol::ConfirmPreview::COMMAND.into(),
        body: format!(
            "sudo {}\nin {}, as root, with a time limit of {} s",
            a.shown(),
            dir.display(),
            a.timeout(ctx)
        ),
    })
}

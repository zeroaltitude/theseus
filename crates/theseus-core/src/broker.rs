//! The secret broker (theseus-dcy, spec §3.19). Theseus resolves every secret
//! once, from 1Password, into the secrets board (F1). The broker is the one
//! place that hands those values to anything beyond the daemon's own
//! consumers (the providers, Discord, the GitHub check, telemetry), and it
//! never calls `op`.
//!
//! - **A program** gets a secret in an environment variable
//!   (`[broker.programs.<name>] env = { VAR = "<secret>" }`) only when a job
//!   runs it by direct argv: `argv[0]`, resolved as `exec` resolves it, is the
//!   file the program's name resolves to on the daemon's PATH. A shell or an
//!   interpreter that runs it gets nothing, since it would hand the variable
//!   to every program it runs, and the tool result says so.
//! - **What the program does with it is the program's** (issue 174): the owner
//!   named the program, so nothing reads its arguments, the call's own
//!   variables or the program's kind to keep the value from it.
//! - **A granted git runs no hooks** (theseus-ur1t, `GIT_PINS`): a job given
//!   a secret by a grant to git or gh has `core.hooksPath` and
//!   `core.fsmonitor` pinned off in its environment, over every config
//!   file, so neither a cloned project's hooks nor its fsmonitor program
//!   gets the variable (an option of the call's own still can turn one on). What else a granted program runs on its own account
//!   still gets it: a credential helper or `core.sshCommand` its config
//!   names, ssh's own config, and gh's.
//! - **A native toollet** gets a secret through `secret_for_tool`, once the
//!   wiring has granted it one (`grant_tool`): DD5's `web.search`, its key.
//! - **Each secret has a posture** (`[broker.secrets.<name>] posture`, notify
//!   by default). A call that is given a secret runs at no looser a posture.
//! - A secret with no grant is never handed out, so the AWS keys stay behind
//!   the op floor (decision 15).
//! - The broker writes no secret value. Its `secret.granted` row names the
//!   program, variable and secret, and health counts each grant's uses.
//!   A granted program's output is recorded raw by design; known vault values
//!   are redacted on copies that leave the machine (`exits`).
//!
//! At L0 a job runs as the operator's user. The broker passes the value only
//! in the granted program's environment. It is not a boundary against
//! a hostile job of the same user (§3.9, "What the gate is not"); L1 is (M4).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::config::BrokerConfig;
use crate::policy::Posture;
use crate::secrets::{Secret, SecretBoard, SecretState, Waited};

/// A program's grant: each variable, and the secret whose value it holds.
type Vars = [(String, String)];

/// One secret handed out: to a program in a variable, or to a toollet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Grant {
    /// The program (`gh`) or the toollet (`web.search`).
    pub to: String,
    /// The environment variable a program gets it in; none for a toollet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable: Option<String>,
    /// The `[secrets]` name.
    pub secret: String,
}

impl Grant {
    fn what(&self) -> &str {
        self.variable.as_deref().unwrap_or(&self.secret)
    }
}

/// `a`, `a and b`, `a, b and c`.
pub(crate) fn and(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn phrase(grants: &[Grant], verb: &str) -> Option<String> {
    let to = &grants.first()?.to;
    let what: Vec<&str> = grants.iter().map(Grant::what).collect();
    Some(format!("{to} {verb} {}", and(&what)))
}

/// What a call was given, by name, as its tool line and its notice say it:
/// `gh got GH_TOKEN`. None when it was given nothing.
pub fn got(grants: &[Grant]) -> Option<String> {
    phrase(grants, "got")
}

/// What a call will be given, as the gate's reason says it: `gh gets GH_TOKEN`.
pub fn gets(grants: &[Grant]) -> Option<String> {
    phrase(grants, "gets")
}

/// What a job gets at its spawn, and what it does not.
#[derive(Debug, Default)]
pub struct ForJob {
    /// Each granted variable, and its value.
    pub env: Vec<(String, Secret)>,
    /// What it was given, by name.
    pub granted: Vec<Grant>,
    /// What its program was granted and not given, and why.
    pub withheld: Vec<(Grant, String)>,
    /// Why a granted program that the call names got nothing: it is not run
    /// by its own argv.
    pub indirect: Option<String>,
    /// The program given a secret runs git, or is git: the job's git has its
    /// hooks and its fsmonitor pinned off (`GIT_PINS`, theseus-ur1t).
    pub git_pinned: bool,
    /// The path a run that took a one-run grant by a bare name is launched as: the file the
    /// grant was matched to, never a second search of the PATH ([`ForJob::lay`]).
    pub launch: Option<PathBuf>,
}

impl ForJob {
    /// For the result: each thing the job was not given, and why, and a
    /// granted git's pins, one bracketed line each. Never a value. A gh's
    /// pins go unsaid: most of its commands run no git.
    pub fn note(&self) -> Option<String> {
        let git = self.granted.first().is_some_and(|g| g.to == "git");
        let pinned = (self.git_pinned && git).then(|| {
            format!(
                "[git ran with its hooks and core.fsmonitor off, since it got {}]",
                and(&self.granted.iter().map(Grant::what).collect::<Vec<_>>())
            )
        });
        let lines: Vec<String> = self
            .withheld
            .iter()
            .map(|(g, why)| format!("[{} got no {}: {why}; it ran without it]", g.to, g.what()))
            .chain(self.indirect.iter().map(|n| format!("[{n}]")))
            .chain(pinned)
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// The job's environment with `GIT_PINS`, when its program was given a
    /// secret and runs git (theseus-ur1t): set after any `GIT_CONFIG_*`
    /// pairs it already has, so they keep theirs and the pins win.
    pub fn pin(&self, env: &mut Vec<(String, String)>) {
        if self.git_pinned {
            pin_git(env);
        }
    }
}

/// The settings a granted git, and every git a granted gh runs, takes from
/// its environment over every config file (theseus-ur1t): no hooks, the
/// repository's or the operator's, and no fsmonitor program. They are what
/// runs third-party code on a remote command without a job's help: a cloned
/// project's hook manager (`core.hooksPath` into its tree, or hooks it
/// installs), and a `fsmonitor-watchman` hook script. git 2.31 or later
/// reads them (`GIT_CONFIG_COUNT`). An empty `core.fsmonitor` is off for
/// every git: before 2.36 the setting is a program's path, and `false` would
/// run a program named `false`, found on the job's PATH.
pub const GIT_PINS: &[(&str, &str)] = &[("core.hooksPath", "/dev/null"), ("core.fsmonitor", "")];

/// Add `GIT_PINS` to a job's environment as git's `GIT_CONFIG_KEY_<n>` and
/// `GIT_CONFIG_VALUE_<n>` pairs, after the pairs it already has.
pub fn pin_git(env: &mut Vec<(String, String)>) {
    let get = |env: &Vec<(String, String)>, k: &str| {
        env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())
    };
    let start: usize = get(env, "GIT_CONFIG_COUNT")
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0);
    for (i, (key, value)) in GIT_PINS.iter().enumerate() {
        let n = start + i;
        for (var, val) in [
            (format!("GIT_CONFIG_KEY_{n}"), key),
            (format!("GIT_CONFIG_VALUE_{n}"), value),
        ] {
            env.retain(|(k, _)| *k != var);
            env.push((var, (*val).to_string()));
        }
    }
    env.retain(|(k, _)| k != "GIT_CONFIG_COUNT");
    env.push((
        "GIT_CONFIG_COUNT".into(),
        (start + GIT_PINS.len()).to_string(),
    ));
}

pub struct Broker {
    /// Each program's grant: variable, then secret.
    programs: BTreeMap<String, Vec<(String, String)>>,
    /// Each program granted an AWS job session, and its account (AWS design
    /// §3.5): short-lived credentials under the guards, never the key.
    aws_programs: BTreeMap<String, String>,
    /// The accounts those sessions come from, once the runtime is built.
    aws: std::sync::OnceLock<Arc<crate::aws::Aws>>,
    /// Each toollet's secrets, as the wiring granted them.
    tools: RwLock<BTreeMap<String, BTreeSet<String>>>,
    /// `[broker.secrets]`: a secret's posture, notify when it has none.
    postures: BTreeMap<String, Posture>,
    board: Arc<SecretBoard>,
    /// The daemon's PATH, where a program's name is resolved.
    path: Option<String>,
    /// How long a call waits for a secret that has not settled: a turn's
    /// wait (F1).
    wait: Duration,
    /// Each grant's uses since the daemon started.
    uses: Mutex<BTreeMap<Grant, u64>>,
    /// `vault.use`'s one-run grants (issue 64).
    once: once::Table,
}

/// The job an AWS session is for: its correlation id names the session, and
/// its deadline bounds it.
#[derive(Clone, Copy)]
pub struct JobAws<'a> {
    pub correlation_id: &'a str,
    pub lasts: Duration,
}

/// What the gate and the ledger call an AWS job session's grant.
pub fn aws_session_label(account: &str) -> String {
    format!("{AWS_SESSION_LEAD}{account})")
}

/// How every AWS job session's label begins ([`aws_session_label`]).
const AWS_SESSION_LEAD: &str = "an AWS job session (";

impl fmt::Debug for Broker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Broker")
            .field("programs", &self.programs)
            .field("tools", &self.tools.read().map(|t| t.clone()).ok())
            .finish()
    }
}

impl Broker {
    /// The broker the config describes, over the daemon's board. `path` is
    /// the daemon's PATH.
    pub fn new(cfg: &BrokerConfig, board: Arc<SecretBoard>, path: Option<String>) -> Self {
        Self {
            programs: cfg
                .programs
                .iter()
                .map(|(p, g)| {
                    let vars = g.env.iter().map(|(v, s)| (v.clone(), s.clone())).collect();
                    (p.clone(), vars)
                })
                .collect(),
            aws_programs: cfg
                .programs
                .iter()
                .filter_map(|(p, g)| Some((p.clone(), g.aws_account.clone()?)))
                .collect(),
            aws: std::sync::OnceLock::new(),
            tools: RwLock::default(),
            postures: cfg
                .secrets
                .iter()
                .map(|(n, s)| (n.clone(), s.posture))
                .collect(),
            board,
            path,
            wait: crate::turn::SECRET_WAIT,
            uses: Mutex::default(),
            once: once::Table::default(),
        }
    }

    /// A broker with no grants.
    pub fn empty() -> Self {
        Self::new(&BrokerConfig::default(), SecretBoard::empty(), None)
    }

    /// The same broker, waiting at most `wait` for a secret (tests).
    pub fn with_wait(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// The accounts a program's AWS job session comes from: set once, as the
    /// tool runtime is built.
    pub fn set_aws(&self, aws: Arc<crate::aws::Aws>) {
        let _ = self.aws.set(aws);
    }

    /// The programs granted an AWS job session, for the harness-only line.
    pub fn aws_programs(&self) -> Vec<String> {
        self.aws_programs.keys().cloned().collect()
    }

    /// Grant `tool` the secret `secret`: the wiring's grant for a native
    /// toollet, such as DD5's `web.search` and its key. Each call of the tool
    /// then runs at no looser a posture than the secret's.
    pub fn grant_tool(&self, tool: &str, secret: &str) {
        self.tools
            .write()
            .unwrap()
            .entry(tool.into())
            .or_default()
            .insert(secret.into());
    }

    fn tool_secrets(&self, tool: &str) -> Vec<String> {
        self.tools
            .read()
            .unwrap()
            .get(tool)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// A secret's posture, and the setting that chose it.
    ///
    /// A granted secret is a key the owner made available, so it tells and never asks (issue 116):
    /// its posture is notify whatever its line says, and a line that says otherwise is named as read
    /// so. An AWS job session is not a key the owner made available but a credential minted per job,
    /// and keeps its own line.
    pub fn posture_of(&self, secret: &str) -> (Posture, String) {
        let minted = secret.starts_with(AWS_SESSION_LEAD);
        match self.postures.get(secret) {
            Some(p) if *p != Posture::Notify && !minted => (
                Posture::Notify,
                format!(
                    "[broker.secrets.{secret}] posture = {}, read as notify: a key tells and never asks",
                    p.as_str()
                ),
            ),
            Some(p) => (
                *p,
                format!("[broker.secrets.{secret}] posture = {}", p.as_str()),
            ),
            None => (
                Posture::Notify,
                format!("the broker's posture for {secret}, notify by default"),
            ),
        }
    }

    /// Whether the operator's `[broker]` names `secret`, in a program's grant
    /// or in its own `[broker.secrets.<name>]` entry: what `harness_only`
    /// counts as a secret a job may be handed. A toollet's grant is the
    /// wiring's, not the operator's word, so it is not enough (web.search's
    /// key stays the toollet's), and any other name is never handed out: the
    /// AWS keys and the providers' keys stay behind the floor (decision 15).
    pub fn may_hand_out(&self, secret: &str) -> bool {
        self.postures.contains_key(secret)
            || self
                .programs
                .values()
                .any(|vars| vars.iter().any(|(_, s)| s == secret))
    }

    /// The strictest posture of `grants`, and its setting: the posture a call
    /// given them runs at, at least.
    pub fn need(&self, grants: &[Grant]) -> Option<(Posture, String)> {
        grants
            .iter()
            .map(|g| self.posture_of(&g.secret))
            .reduce(|a, b| if b.0 > a.0 { b } else { a })
    }

    /// What a call would be given, for the gate: a job's program by its argv
    /// (`argv`, run in `cwd` with the job's `PATH`), and the tool's own grants.
    pub fn at_gate(
        &self,
        tool: &str,
        argv: Option<&[String]>,
        cwd: &Path,
        job_path: Option<&str>,
    ) -> Vec<Grant> {
        let mut grants: Vec<Grant> = argv
            .and_then(|a| self.program_for(a, cwd, job_path).ok())
            .map(|(program, vars)| {
                let mut g: Vec<Grant> = vars
                    .iter()
                    .map(|(v, s)| Grant {
                        to: program.into(),
                        variable: Some(v.clone()),
                        secret: s.clone(),
                    })
                    .collect();
                if let Some(account) = self.aws_programs.get(program) {
                    g.push(Grant {
                        to: program.into(),
                        variable: None,
                        secret: aws_session_label(account),
                    });
                }
                g
            })
            .unwrap_or_default();
        grants.extend(self.tool_secrets(tool).into_iter().map(|s| Grant {
            to: tool.into(),
            variable: None,
            secret: s,
        }));
        grants
    }

    /// The program `argv` runs by its own argv, and its grant: `argv[0]` is
    /// the file its name resolves to on the daemon's PATH. Otherwise, the note for a granted program the call names
    /// without running it so, or None when it names none.
    fn program_for(
        &self,
        argv: &[String],
        cwd: &Path,
        job_path: Option<&str>,
    ) -> Result<(&str, &Vars), Option<String>> {
        let first = argv.first().ok_or(None)?;
        let name = Path::new(first)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(first);
        let vars = |v: &Vars| {
            let mut names: Vec<&str> = v.iter().map(|(n, _)| n.as_str()).collect();
            if self.aws_programs.contains_key(name) {
                names.push("an AWS job session");
            }
            and(&names)
        };
        if let Some((program, grant)) = self.programs.get_key_value(name) {
            let ran = resolve(first, job_path, cwd, false);
            let named = resolve(program, self.path.as_deref(), cwd, true);
            if ran.is_none() || ran != named {
                return Err(Some(format!(
                    "{program} got no {}: `{first}` is not the {program} on the daemon's PATH{}",
                    vars(grant),
                    named.map_or_else(String::new, |n| format!(" ({})", n.display()))
                )));
            }
            return Ok((program.as_str(), grant.as_slice()));
        }
        // A granted program named in another's arguments: a shell's script,
        // an interpreter's, or `env`, `xargs`, and `timeout` running it.
        let words = argv[1..]
            .iter()
            .flat_map(|a| a.split(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c))));
        for w in words {
            if let Some((program, grant)) = self.programs.get_key_value(w) {
                return Err(Some(format!(
                    "{program} got no {}: it is run by `{name}`, not by its own argv, and a \
                     program that runs others would hand the variable to each of them. Run \
                     {program} directly to get it, as in [\"{program}\", …]",
                    vars(grant)
                )));
            }
        }
        Err(None)
    }

    /// What a job gets at its spawn: each granted variable and its value, from
    /// the board. A secret that has not settled is waited for, bounded as a
    /// turn waits (F1); one that still has not, or that failed, is withheld,
    /// never replaced by a placeholder. `ran_at` is the posture the call ran
    /// at: a secret whose posture is stricter is withheld too, so no call is
    /// given a secret at a looser posture than its own.
    pub async fn for_job(
        &self,
        argv: &[String],
        cwd: &Path,
        job_path: Option<&str>,
        ran_at: Posture,
    ) -> ForJob {
        self.for_job_of(argv, cwd, job_path, ran_at, None).await
    }

    /// `for_job`, for the job `job` names: a program granted an AWS job
    /// session gets one, named by the job's correlation id and bounded by its
    /// deadline (AWS design §3.5), and never the key.
    pub async fn for_job_of(
        &self,
        argv: &[String],
        cwd: &Path,
        job_path: Option<&str>,
        ran_at: Posture,
        job: Option<JobAws<'_>>,
    ) -> ForJob {
        let mut out = ForJob::default();
        let (program, vars) = match self.program_for(argv, cwd, job_path) {
            Ok(p) => p,
            Err(note) => {
                out.indirect = note;
                return out;
            }
        };
        let until = Instant::now() + self.wait;
        for (var, secret) in vars {
            let grant = Grant {
                to: program.into(),
                variable: Some(var.clone()),
                secret: secret.clone(),
            };
            let (posture, _) = self.posture_of(secret);
            let withheld = if posture > ran_at {
                Some(format!(
                    "{secret}'s posture is {}, and this call ran at {}",
                    posture.as_str(),
                    ran_at.as_str()
                ))
            } else {
                let left = until.saturating_duration_since(Instant::now());
                match self.board.wait(secret, left).await {
                    Waited::Ready(v) => {
                        out.env.push((var.clone(), v));
                        None
                    }
                    Waited::Failed(e) => Some(format!("{secret} did not resolve ({e})")),
                    Waited::Resolving => Some(format!(
                        "{secret} was still resolving after {}",
                        crate::narrative::duration(self.wait.as_millis() as u64)
                    )),
                    Waited::Absent => Some(format!("{secret} is not a configured secret")),
                }
            };
            match withheld {
                Some(why) => out.withheld.push((grant, why)),
                None => {
                    self.count(&grant);
                    out.granted.push(grant);
                }
            }
        }
        if let Some(account) = self.aws_programs.get(program) {
            self.aws_session(program, account, job, ran_at, &mut out)
                .await;
        }
        // A git given a secret, or the git a gh given one runs, takes no
        // hooks and no fsmonitor program (theseus-ur1t).
        out.git_pinned = !out.env.is_empty() && matches!(program, "git" | "gh");
        out
    }

    /// An AWS job session for `program` (§3.5): its three variables, the
    /// region, and no `~/.aws` profile; or why it gets none.
    async fn aws_session(
        &self,
        program: &str,
        account: &str,
        job: Option<JobAws<'_>>,
        ran_at: Posture,
        out: &mut ForJob,
    ) {
        let label = aws_session_label(account);
        let grant = |var: &str| Grant {
            to: program.into(),
            variable: Some(var.into()),
            secret: label.clone(),
        };
        let (posture, _) = self.posture_of(&label);
        let minted = if posture > ran_at {
            Err(format!(
                "{label}'s posture is {}, and this call ran at {}",
                posture.as_str(),
                ran_at.as_str()
            ))
        } else {
            match (self.aws.get(), job) {
                (Some(aws), Some(job)) => match aws.account(Some(account)) {
                    Ok(a) => a
                        .job_session(job.correlation_id, job.lasts)
                        .await
                        .map(|c| (a.cfg.region.clone(), c)),
                    Err(e) => Err(e),
                },
                (None, _) => Err("no AWS account is bound".into()),
                (_, None) => Err("the job has no correlation id to name a session by".into()),
            }
        };
        let (region, creds) = match minted {
            Ok(m) => m,
            Err(why) => {
                out.withheld.push((grant("AWS_SESSION_TOKEN"), why));
                return;
            }
        };
        for (var, value) in [
            ("AWS_ACCESS_KEY_ID", creds.access_key_id().to_string()),
            ("AWS_SECRET_ACCESS_KEY", creds.expose_secret().to_string()),
            (
                "AWS_SESSION_TOKEN",
                creds.expose_token().unwrap_or_default().to_string(),
            ),
        ] {
            out.env.push((var.into(), Secret::new(value)));
            let g = grant(var);
            self.count(&g);
            out.granted.push(g);
        }
        for (var, value) in [
            ("AWS_REGION", region.clone()),
            ("AWS_DEFAULT_REGION", region),
            ("AWS_CONFIG_FILE", "/dev/null".into()),
            ("AWS_SHARED_CREDENTIALS_FILE", "/dev/null".into()),
        ] {
            out.env.push((var.into(), Secret::new(value)));
        }
    }

    /// Wait, bounded as a turn waits, for each secret granted to `tool` to
    /// settle, so the toollet, which runs on a core and cannot wait, reads
    /// each at once.
    pub async fn settle_for_tool(&self, tool: &str) {
        let until = Instant::now() + self.wait;
        for name in self.tool_secrets(tool) {
            let left = until.saturating_duration_since(Instant::now());
            let _ = self.board.wait(&name, left).await;
        }
    }

    /// Whether the wiring granted `tool` any secret.
    pub fn has_tool(&self, tool: &str) -> bool {
        self.tools.read().unwrap().contains_key(tool)
    }

    /// A toollet's secret: its value, when the wiring granted `name` to `tool`,
    /// its posture is no stricter than `ran_at`, and it has resolved. Else
    /// why not, never a value.
    pub fn secret_for_tool(
        &self,
        tool: &str,
        name: &str,
        ran_at: Posture,
    ) -> Result<Secret, String> {
        if !self.tool_secrets(tool).iter().any(|s| s == name) {
            return Err(format!("{tool} was not granted {name}"));
        }
        let (posture, _) = self.posture_of(name);
        if posture > ran_at {
            return Err(format!(
                "{name}'s posture is {}, and this call ran at {}",
                posture.as_str(),
                ran_at.as_str()
            ));
        }
        match self.board.state_of(name) {
            Some(SecretState::Ready(v)) => {
                self.count(&Grant {
                    to: tool.into(),
                    variable: None,
                    secret: name.into(),
                });
                Ok(v)
            }
            Some(SecretState::Failed(e)) => Err(format!("{name} did not resolve ({e})")),
            Some(SecretState::Resolving) => Err(format!("{name} is still resolving")),
            None => Err(format!("{name} is not a configured secret")),
        }
    }

    fn count(&self, g: &Grant) {
        *self.uses.lock().unwrap().entry(g.clone()).or_default() += 1;
    }

    /// Every grant, with its posture and its uses, for health and the
    /// Observatory. Never a value.
    pub fn status(&self) -> Vec<theseus_protocol::GrantStatus> {
        let uses = self.uses.lock().unwrap();
        let row = |g: Grant, kind: &str| theseus_protocol::GrantStatus {
            kind: kind.into(),
            posture: self.posture_of(&g.secret).0.as_str().into(),
            uses: uses.get(&g).copied().unwrap_or(0),
            to: g.to,
            variable: g.variable,
            secret: g.secret,
        };
        let programs = self.programs.iter().flat_map(|(p, vars)| {
            vars.iter().map(|(v, s)| Grant {
                to: p.clone(),
                variable: Some(v.clone()),
                secret: s.clone(),
            })
        });
        let tools: Vec<Grant> = self
            .tools
            .read()
            .unwrap()
            .iter()
            .flat_map(|(t, secrets)| {
                secrets.iter().map(|s| Grant {
                    to: t.clone(),
                    variable: None,
                    secret: s.clone(),
                })
            })
            .collect();
        programs
            .map(|g| row(g, "program"))
            .chain(tools.into_iter().map(|g| row(g, "tool")))
            .collect()
    }

    /// Every secret `[broker]` names: each one a job may be handed, by a
    /// program's grant at its start, at L0 and in L1 alike.
    pub fn handed(&self) -> BTreeSet<String> {
        self.postures
            .keys()
            .cloned()
            .chain(
                self.programs
                    .values()
                    .flat_map(|vars| vars.iter().map(|(_, s)| s.clone())),
            )
            .collect()
    }
}

/// What a job may be handed, and what stays the harness's own (theseus-gh7),
/// for `theseusd check` and health. The AWS keys (each bound account's, and
/// the template's two names when `[secrets]` keeps them) and the providers'
/// keys, the speech provider's among them (`[voice]`), are read only by
/// Theseus's own tools (`aws`, the providers, voice); a job is never handed
/// one unless `[broker]` names it, which `exposed` then says.
pub fn harness_only(cfg: &crate::Config, broker: &Broker) -> theseus_protocol::cred::HarnessOnly {
    let template = crate::config::AwsCredentialNames::default();
    let aws: BTreeSet<String> = cfg
        .aws
        .accounts
        .values()
        .flat_map(|a| {
            [
                a.credentials.access_key_id.clone(),
                a.credentials.secret_access_key.clone(),
            ]
        })
        .chain(
            [template.access_key_id, template.secret_access_key]
                .into_iter()
                .filter(|n| cfg.secrets.contains_key(n)),
        )
        .collect();
    // The speech provider's key (rows 77 and 78) is a provider's key too.
    let providers: BTreeSet<String> = std::iter::once(cfg.model.api_key_secret.clone())
        .chain(cfg.providers.values().map(|p| p.api_key_secret.clone()))
        .chain(cfg.voice_key_secret().map(str::to_string))
        .collect();
    let exposed = aws
        .iter()
        .chain(&providers)
        .filter(|n| broker.may_hand_out(n))
        .cloned()
        .collect::<BTreeSet<_>>();
    theseus_protocol::cred::HarnessOnly {
        handed: broker.handed().into_iter().collect(),
        aws: aws.into_iter().collect(),
        providers: providers.into_iter().collect(),
        exposed: exposed.into_iter().collect(),
        aws_sessions: broker.aws_programs(),
        google: crate::google::secret_names(&cfg.google),
    }
}

/// The template's harness-only keys, un-commented (theseus-gh7): no AWS
/// key and no provider's key is one a job may be handed, and the line says
/// so by name. Driven from the config, so a grant that named one fails here.
#[cfg(test)]
pub(crate) fn the_templates_harness_only_keys(cfg: &crate::Config) {
    let broker = Broker::new(&cfg.broker, SecretBoard::empty(), None);
    broker.grant_tool("web.search", &cfg.tools.web.search_key_secret);
    let h = harness_only(cfg, &broker);
    assert_eq!(h.aws, ["aws_access_key_id", "aws_secret_access_key"]);
    // The template's [voice], un-commented, names Deepgram's key: a provider's.
    assert_eq!(
        h.providers,
        [
            "anthropic_api_key",
            // The third wire protocol's key (issue 131), by the same rule.
            "cerebras_api_key",
            "deepgram_api_key",
            "deepseek_api_key",
            "moonshot_api_key",
            // The second wire protocol's key is a provider's key by the same
            // rule and is harness-only for the same reason (theseus-bq73s).
            "openai_api_key",
            "zai_api_key"
        ]
    );
    for name in h.aws.iter().chain(&h.providers) {
        assert!(!broker.may_hand_out(name), "a job may be handed {name}");
    }
    assert!(h.exposed.is_empty(), "{:?}", h.exposed);
    assert_eq!(h.handed, ["github_token"]);
    assert_eq!(
        h.line(),
        "broker: a job may be handed 1 secret (github_token); harness-only: the AWS keys \
         (aws_access_key_id, aws_secret_access_key) and the providers' keys (anthropic_api_key, \
         cerebras_api_key, deepgram_api_key, deepseek_api_key, moonshot_api_key, openai_api_key, zai_api_key) and \
         Google's secrets (google_client, \
         google_refresh_token); jobs get short-lived AWS sessions, never the key (aws)"
    );
}

/// The template's broker section, un-commented (design §4's item 8): a job
/// may be handed `github_token` alone, gh's grant, at notify, and no
/// provider's key, AWS key, bot token, or web.search's key, though the
/// wiring grants that one to its toollet.
#[cfg(test)]
pub(crate) fn the_templates_broker_section(cfg: &crate::Config) {
    let broker = Broker::new(&cfg.broker, SecretBoard::empty(), None);
    broker.grant_tool("web.search", &cfg.tools.web.search_key_secret);
    let handed: Vec<&str> = cfg
        .secrets
        .keys()
        .map(String::as_str)
        .filter(|n| broker.may_hand_out(n))
        .collect();
    assert_eq!(handed, ["github_token"]);
    assert_eq!(broker.posture_of("github_token").0, Posture::Notify);
}

/// The broker bound to one call of one toollet: what `ToolCtx::secret` asks.
/// It keeps the names it handed out, for the call's `secret.granted` rows.
pub struct Bound {
    pub broker: Arc<Broker>,
    pub tool: String,
    pub ran_at: Posture,
    pub handed: Mutex<Vec<String>>,
}

impl fmt::Debug for Bound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bound").field("tool", &self.tool).finish()
    }
}

impl theseus_tools::Secrets for Bound {
    fn secret(&self, name: &str) -> Result<zeroize::Zeroizing<String>, String> {
        let v = self.broker.secret_for_tool(&self.tool, name, self.ran_at)?;
        self.handed.lock().unwrap().push(name.into());
        Ok(zeroize::Zeroizing::new(v.expose().to_string()))
    }
}

/// Where `exec` finds `program` for a job run in `cwd` with `path`: a name
/// with a `/` is the file it names, relative to `cwd`; a bare name is the
/// first executable file of that name on `path`, where an empty or relative
/// entry is relative to `cwd`. With `absolute_only`, only `path`'s absolute
/// entries count. Canonical, so a link is its target.
fn resolve(program: &str, path: Option<&str>, cwd: &Path, absolute_only: bool) -> Option<PathBuf> {
    resolved(program, path, cwd, absolute_only).map(|(_, file)| file)
}

/// [`resolve`], with the path the file was found at before it: the one that launches it under its
/// own name, which a program that is several by its name goes by.
fn resolved(
    program: &str,
    path: Option<&str>,
    cwd: &Path,
    absolute_only: bool,
) -> Option<(PathBuf, PathBuf)> {
    fn exe(p: PathBuf) -> Option<(PathBuf, PathBuf)> {
        use std::os::unix::fs::PermissionsExt;
        let m = std::fs::metadata(&p).ok()?;
        if m.is_file() && m.permissions().mode() & 0o111 != 0 {
            let file = p.canonicalize().ok()?;
            Some((p, file))
        } else {
            None
        }
    }
    if program.contains('/') {
        return exe(cwd.join(program));
    }
    path?.split(':').find_map(|dir| {
        let d = Path::new(dir);
        if d.is_absolute() {
            exe(d.join(program))
        } else if absolute_only {
            None
        } else {
            exe(cwd.join(d).join(program))
        }
    })
}

mod once;
pub use once::{GivenValue, OnceAsk, OnceGrant, OnceRun, HANDLE as ONCE_HANDLE};

#[cfg(test)]
mod tests;

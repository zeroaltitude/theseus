//! `proc.run` (spec §3.23): the escape hatch. One program, a typed argv, no
//! shell (a shell is `["bash", "-c", "..."]`, visible as such), run by the
//! detached job wrapper with a cleared environment, its own deadline, and a
//! spooled result. It is counted: the shell-fallback ratio watches it.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::{parse, Access, Backend, JobSpec, Plan, Resource, Retry, Tool, ToolClass, ToolCtx};

/// `proc.run`. `sandbox` is whether its schema offers the sandboxed tier: a
/// host that cannot run it (a root daemon) is not asked for it
/// (theseus-n88g.13).
pub struct Run {
    pub sandbox: bool,
}

impl Default for Run {
    fn default() -> Self {
        Run { sandbox: true }
    }
}

impl Run {
    /// The tool as a host that cannot run L1 offers it: no `sandbox` input.
    pub fn without_sandbox() -> Self {
        Run { sandbox: false }
    }
}

/// The most steps a call may give (theseus-7gir.3): a batch is a handful of
/// shell steps, and its card lists every one of them whole.
pub const MAX_STEPS: usize = 16;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunArgs {
    #[serde(default)]
    argv: Option<Vec<String>>,
    /// A line run as `["bash", "-c", command]` (theseus-9dt2): exactly one
    /// of `argv`, `steps` and `command`.
    #[serde(default)]
    command: Option<String>,
    /// Programs run in turn, stopping at the first that fails
    /// (theseus-7gir.3): exactly one of `argv`, `steps` and `command`.
    #[serde(default)]
    steps: Option<Vec<StepArgs>>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u64>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    /// L1 (M4 17b): the core reads it from the input when it chooses the
    /// call's class; here its egress hosts are checked (18c).
    #[serde(default)]
    sandbox: Option<Sandbox>,
    /// Answer at once with the job's handle, and leave it running
    /// (theseus-n8gk): one program, not a batch.
    #[serde(default)]
    background: bool,
}

/// One step of a batch: its own program, and its own directory and timeout,
/// each the call's when it gives none. `env` and `sandbox` are the call's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepArgs {
    argv: Vec<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    #[expect(
        dead_code,
        reason = "read from the input, as each step alone (`steps`)"
    )]
    timeout_secs: Option<u64>,
}

impl RunArgs {
    /// The one program, the line, or the steps: exactly one, each naming a
    /// program.
    fn checked(&self) -> Result<(), String> {
        let given = [
            self.argv.is_some(),
            self.steps.is_some(),
            self.command.is_some(),
        ];
        if given.iter().filter(|g| **g).count() > 1 {
            return Err(ONE_OF.into());
        }
        match (&self.argv, &self.steps, &self.command) {
            (None, None, None) => Err(format!("name a program: {ONE_OF}")),
            (_, Some(_), _) if self.background => Err(
                "background runs one program (argv or command); a batch's steps run in turn and are waited for"
                    .into(),
            ),
            (Some(argv), _, _) => named(argv)
                .then_some(())
                .ok_or_else(|| "argv must name a program".into()),
            (_, _, Some(line)) => (!line.trim().is_empty())
                .then_some(())
                .ok_or_else(|| "command must not be empty".into()),
            (_, Some(steps), _) if steps.is_empty() => {
                Err("steps must hold at least one step".into())
            }
            (_, Some(steps), _) if steps.len() > MAX_STEPS => Err(format!(
                "steps holds {} steps, more than {MAX_STEPS}: split the batch",
                steps.len()
            )),
            (_, Some(steps), _) => match steps.iter().position(|s| !named(&s.argv)) {
                Some(i) => Err(format!("step {}'s argv must name a program", i + 1)),
                None => Ok(()),
            },
        }
    }

    /// `command` as the argv it runs as, the call's own `argv` otherwise.
    fn program(&mut self) -> Option<Vec<String>> {
        match self.command.take() {
            Some(line) => Some(shell_argv(&line)),
            None => self.argv.take(),
        }
    }
}

/// A call gives exactly one of these.
const ONE_OF: &str = "give exactly one of argv (one program, no shell), steps (programs run in \
    turn) and command (a line run in bash)";

/// What `command` runs as (theseus-9dt2): the gate judges this argv, as it
/// judges a `bash -c` call.
pub fn shell_argv(line: &str) -> Vec<String> {
    vec!["bash".into(), "-c".into(), line.into()]
}

fn named(argv: &[String]) -> bool {
    argv.first().is_some_and(|p| !p.trim().is_empty())
}

/// `sandbox: true`, or `sandbox: { egress: [...] }` (M4 18c): L1, with hosts
/// beyond `[sandbox] egress` that its job may reach once the call is
/// approved.
#[derive(Deserialize)]
#[serde(untagged)]
enum Sandbox {
    Asked(#[expect(dead_code, reason = "read by the core, from the call's input")] bool),
    With(SandboxWith),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SandboxWith {
    #[serde(default)]
    egress: Vec<String>,
}

impl Tool for Run {
    fn name(&self) -> &'static str {
        "proc.run"
    }
    fn description(&self) -> &'static str {
        "Run a program: builds, tests, linters, git commands the git tools do not cover. `argv` runs one program with no shell; `command` runs a line in bash. Returns combined stdout and stderr with the exit code and the directory it ran in. The proc_run calls of one response run at once, each its own job, except that one naming a file or other thing (a service, a container) an earlier one names waits for it; programs that must run in order go in one call as `steps`. Prefer the fs, text, and git tools when they can do the job. Not for `theseus` or the vault's program: look_theseus, look_vault, config_show do that. A run past its time limit goes on as a background job that job_read, job_wait and job_stop take, and its result arrives by itself when it ends; `background` starts one so at once. Work as root goes through proc_sudo (tools_find loads it), never sudo in a command. To look instead of run: fs_stat (stat, wc, du, df), git_status, git_show, proc_list (ps, pgrep), host_info (date, uname, uptime, free, df), time_wait (sleep), look_theseus (process, log: systemctl status, journalctl)."
    }
    fn input_schema(&self) -> Value {
        let mut schema = json!({
            "type": "object",
            "properties": {
                "argv": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "One program and its arguments, run with no shell, e.g. [\"cargo\", \"test\", \"-p\", \"core\"]. Give exactly one of argv, command and steps."},
                "command": {"type": "string", "minLength": 1, "description": "A line run in bash (bash -c), with its pipes, redirects and variables."},
                "steps": {"type": "array", "minItems": 1, "maxItems": MAX_STEPS, "items": {"type": "object", "properties": {"argv": {"type": "array", "items": {"type": "string"}, "minItems": 1}, "cwd": {"type": "string"}, "timeout_secs": {"type": "integer", "minimum": 1}}, "required": ["argv"], "additionalProperties": false}, "description": "Programs run in order, in place of argv or command, each with its own argv and optional cwd and timeout_secs (the call's are the default; env and sandbox apply to every step). The run stops at the first step that exits non-zero, and the result names the steps not run."},
                "cwd": {"type": "string", "description": "Working directory. Default: the working directory."},
                "timeout_secs": {"type": "integer", "minimum": 1, "description": "Kill the program after this many seconds."},
                "background": {"type": "boolean", "description": "Answer at once with the job's id and leave it running (a server, a long build): job_read shows its latest output, job_wait waits for its end, job_stop stops it. Not with steps. The one wait: a cargo build or test run, or a gate script, first waits (up to five minutes) while the machine is short of memory, and is not started if it stays short."},
                "env": {"type": "object", "additionalProperties": {"type": "string"}, "description": "Extra environment variables (no secrets; token/key names are refused)."},
                "sandbox": {"anyOf": [{"type": "boolean"}, {"type": "object", "properties": {"egress": {"type": "array", "items": {"type": "string"}}}}], "description": "Run it in the sandbox (L1): no network, an empty HOME, and its writes discarded afterwards. {\"egress\": [\"host:port\"]} lets it reach those hosts through the proxy HTTPS_PROXY names, once approved if the operator has not listed them; what it brings back is outside text."}
            },
            "additionalProperties": false
        });
        if !self.sandbox {
            // A host that cannot run L1 never offers it: the call would only fail there.
            schema["properties"]
                .as_object_mut()
                .map(|p| p.remove("sandbox"));
            let steps = &mut schema["properties"]["steps"]["description"];
            if let Some(d) = steps.as_str() {
                *steps = json!(d.replace("env and sandbox apply", "env applies"));
            }
        }
        schema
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
        let mut a: RunArgs = parse(input)?;
        a.checked()?;
        if let Some(Sandbox::With(w)) = &a.sandbox {
            for e in &w.egress {
                e.parse::<crate::net::Allow>()
                    .map_err(|why| format!("sandbox.egress: {why}"))?;
            }
        }
        let program = a.program();
        let dir = |cwd: Option<&str>| {
            cwd.or(a.cwd.as_deref())
                .map(|p| ctx.resolve(p))
                .unwrap_or_else(|| ctx.cwd.clone())
        };
        let Some(steps) = &a.steps else {
            let cwd = dir(None);
            let argv = program.unwrap_or_default();
            return Ok(Plan {
                summary: format!("run `{}` in {}", argv.join(" "), cwd.display()),
                resources: vec![Resource {
                    path: cwd,
                    access: Access::Exec,
                }],
                argv: Some(argv),
                url: None,
                ..Default::default()
            });
        };
        // The card shows the batch whole: every step's argv and directory.
        let mut resources: Vec<Resource> = Vec::new();
        let mut listed = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            let cwd = dir(step.cwd.as_deref());
            listed.push(format!(
                "{}. `{}` in {}",
                i + 1,
                step.argv.join(" "),
                cwd.display()
            ));
            if !resources.iter().any(|r| r.path == cwd) {
                resources.push(Resource {
                    path: cwd,
                    access: Access::Exec,
                });
            }
        }
        Ok(Plan {
            summary: format!(
                "run {} steps in turn, stopping at the first that fails: {}",
                steps.len(),
                listed.join("; ")
            ),
            resources,
            steps: Some(steps.iter().map(|s| s.argv.clone()).collect()),
            ..Default::default()
        })
    }
    fn job(&self, input: &Value, ctx: &ToolCtx) -> Result<JobSpec, String> {
        let mut a: RunArgs = parse(input)?;
        let cwd = a
            .cwd
            .as_deref()
            .map(|p| ctx.resolve(p))
            .unwrap_or_else(|| ctx.cwd.clone());
        if !cwd.is_dir() {
            return Err(format!(
                "working directory {} does not exist",
                cwd.display()
            ));
        }
        Ok(JobSpec {
            argv: a.program().ok_or("a batch's jobs are its steps'")?,
            cwd,
            timeout_secs: a
                .timeout_secs
                .unwrap_or(ctx.proc_timeout_secs)
                .clamp(1, ctx.proc_timeout_max_secs),
            env: a.env.into_iter().collect(),
        })
    }
    /// Each step's job, every directory checked before the first starts.
    fn jobs(&self, input: &Value, ctx: &ToolCtx) -> Result<Vec<JobSpec>, String> {
        match self.steps(input) {
            None => self.job(input, ctx).map(|j| vec![j]),
            Some(steps) => steps
                .iter()
                .enumerate()
                .map(|(i, s)| self.job(s, ctx).map_err(|e| format!("step {}: {e}", i + 1)))
                .collect(),
        }
    }
    /// Each step as the call it would be alone: its argv, its directory and
    /// timeout or the call's, and the call's `env` and `sandbox`.
    fn steps(&self, input: &Value) -> Option<Vec<Value>> {
        let steps = input.get("steps")?.as_array()?;
        let mut alone = input.as_object()?.clone();
        alone.remove("steps");
        Some(
            steps
                .iter()
                .map(|s| {
                    let mut one = alone.clone();
                    for k in ["argv", "cwd", "timeout_secs"] {
                        if let Some(v) = s.get(k) {
                            one.insert(k.into(), v.clone());
                        }
                    }
                    Value::Object(one)
                })
                .collect(),
        )
    }
    /// What its output cap dropped is gone: only a run that prints less, or
    /// keeps its output in a file, gets it. What the result's cap leaves out
    /// is kept, and the runtime names its file (theseus-v73m).
    fn rest(&self, _left_out: &str) -> String {
        "what was dropped is gone: run it again printing less, or with its output sent to a file \
         that fs_read then reads in ranges"
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_argv_and_clamps_timeouts() {
        let d = tempfile::tempdir().unwrap();
        let c = ToolCtx::for_tests(d.path());
        let p = Run::default()
            .plan(&json!({"argv": ["cargo", "test"]}), &c)
            .unwrap();
        assert_eq!(p.argv.unwrap(), vec!["cargo", "test"]);
        assert_eq!(p.resources[0].access, Access::Exec);
        let j = Run::default()
            .job(&json!({"argv": ["sleep", "1"], "timeout_secs": 999999}), &c)
            .unwrap();
        assert_eq!(j.timeout_secs, 3600);
        assert!(Run::default().plan(&json!({"argv": []}), &c).is_err());
        assert!(Run::default()
            .job(&json!({"argv": ["ls"], "cwd": "no/such/dir"}), &c)
            .is_err());
    }

    /// `argv` or `steps`, exactly one, each naming a program, at most
    /// `MAX_STEPS` of them (theseus-7gir.3); the plan lists every step's
    /// argv and directory, and each step alone is the call with its own.
    #[test]
    fn steps_or_argv_exactly_one_and_the_plan_lists_every_step() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let c = ToolCtx::for_tests(d.path());
        let err = |i: Value| Run::default().plan(&i, &c).unwrap_err();
        assert!(
            err(json!({"argv": ["a"], "steps": [{"argv": ["b"]}]})).contains("exactly one of argv")
        );
        assert!(err(json!({})).contains("name a program"));
        assert!(err(json!({"steps": []})).contains("at least one step"));
        assert!(err(json!({"steps": [{"argv": ["a"]}, {"argv": []}]})).contains("step 2's argv"));
        assert!(err(json!({"steps": [{"argv": ["a"], "env": {}}]})).contains("unknown field"));
        let many: Vec<Value> = (0..=MAX_STEPS).map(|_| json!({"argv": ["true"]})).collect();
        assert!(err(json!({"steps": many})).contains("more than 16"));
        let batch = json!({"steps": [{"argv": ["make", "x"]}, {"argv": ["ls"], "cwd": "sub", "timeout_secs": 5}], "env": {"A": "1"}, "timeout_secs": 9});
        let p = Run::default().plan(&batch, &c).unwrap();
        assert_eq!(p.argv, None);
        assert_eq!(
            p.steps,
            Some(vec![
                vec!["make".to_string(), "x".into()],
                vec!["ls".into()]
            ])
        );
        assert!(
            p.summary.contains("1. `make x` in ") && p.summary.contains("2. `ls` in "),
            "{}",
            p.summary
        );
        assert!(p.summary.contains("/sub"), "{}", p.summary);
        assert_eq!(p.resources.len(), 2);
        let alone = Run::default().steps(&batch).unwrap();
        assert_eq!(
            alone[1],
            json!({"argv": ["ls"], "cwd": "sub", "timeout_secs": 5, "env": {"A": "1"}})
        );
        assert_eq!(alone[0]["timeout_secs"], 9);
        let jobs = Run::default().jobs(&batch, &c).unwrap();
        assert_eq!((jobs[0].timeout_secs, jobs[1].timeout_secs), (9, 5));
        assert!(jobs[1].cwd.ends_with("sub"));
        let gone = json!({"steps": [{"argv": ["ls"]}, {"argv": ["ls"], "cwd": "nowhere"}]});
        assert!(Run::default()
            .jobs(&gone, &c)
            .unwrap_err()
            .starts_with("step 2: "));
        assert!(Run::default().steps(&json!({"argv": ["ls"]})).is_none());
    }

    /// `command` is a line run as `["bash", "-c", line]` in the call's
    /// directory, the plan's argv for the gate; exactly one of `argv`,
    /// `steps` and `command`, and an error that names the three
    /// (theseus-9dt2).
    #[test]
    fn command_runs_as_bash_c_and_a_call_gives_exactly_one_of_the_three() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let c = ToolCtx::for_tests(d.path());
        let p = Run::default()
            .plan(&json!({"command": "echo $((1+1)) | cat"}), &c)
            .unwrap();
        assert_eq!(
            p.argv.unwrap(),
            vec!["bash", "-c", "echo $((1+1)) | cat"],
            "the gate judges the argv it runs as"
        );
        let j = Run::default()
            .job(&json!({"command": "pwd", "cwd": "sub"}), &c)
            .unwrap();
        assert_eq!(j.argv, vec!["bash", "-c", "pwd"]);
        assert!(j.cwd.ends_with("sub"));
        assert_eq!(
            Run::default()
                .job(&json!({"command": "pwd"}), &c)
                .unwrap()
                .cwd,
            c.cwd
        );
        for input in [
            json!({"command": "ls", "argv": ["ls"]}),
            json!({"command": "ls", "steps": [{"argv": ["ls"]}]}),
            json!({"argv": ["ls"], "steps": [{"argv": ["ls"]}]}),
            json!({}),
            json!({"cwd": "sub"}),
        ] {
            let e = Run::default().plan(&input, &c).unwrap_err();
            assert!(
                ["argv", "steps", "command"].iter().all(|f| e.contains(f)),
                "{input}: {e}"
            );
        }
        assert!(Run::default().plan(&json!({"command": "  "}), &c).is_err());
        let schema = Run::default().input_schema();
        assert!(schema["properties"]["command"].is_object());
        assert!(
            Run::default()
                .description()
                .contains("`argv` runs one program with no shell")
                && Run::default()
                    .description()
                    .contains("`command` runs a line in bash"),
            "{}",
            Run::default().description()
        );
    }

    /// The description points at the tools that look instead of run (issue 72, the owner's amendment to #230), by the
    /// names the model calls them: the four this crate registers exist, and the three core registers are named as
    /// they are in `look/theseus/tests_parts.rs`.
    #[test]
    fn the_pointer_to_the_looks_names_tools_that_exist() {
        let run = Run::default();
        let pointer = run
            .description()
            .split("To look instead of run:")
            .nth(1)
            .expect("the pointer");
        let names: Vec<&str> = pointer
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| w.contains('_'))
            .collect();
        assert_eq!(
            names,
            [
                "fs_stat",
                "git_status",
                "git_show",
                "proc_list",
                "host_info",
                "time_wait",
                "look_theseus"
            ]
        );
        let registry = crate::default_registry();
        for n in ["fs_stat", "git_status", "git_show", "time_wait"] {
            let dotted = n.replacen('_', ".", 1);
            let tool = registry.get(&dotted).unwrap_or_else(|| panic!("{dotted}"));
            assert_eq!(tool.wire_name(), n);
        }
    }

    /// A host that cannot run the sandboxed tier does not offer it
    /// (theseus-n88g.13): no `sandbox` input, and nothing else in the schema
    /// changes but the words that mention it.
    #[test]
    fn a_host_that_cannot_run_l1_does_not_offer_sandbox() {
        let offered = Run::default().input_schema();
        let bare = Run::without_sandbox().input_schema();
        assert!(offered["properties"]["sandbox"].is_object());
        assert!(bare["properties"]["sandbox"].is_null(), "{bare}");
        let keys = |s: &Value| -> Vec<String> {
            s["properties"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect()
        };
        let mut want = keys(&offered);
        want.retain(|k| k != "sandbox");
        assert_eq!(keys(&bare), want);
        assert!(!bare.to_string().contains("sandbox"), "{bare}");
        assert_eq!(bare["additionalProperties"], false);
    }

    /// `sandbox` is `true`, or `{ egress: [...] }` whose every entry is
    /// `host:port` (18c): a bad entry, or another key, is invalid input.
    #[test]
    fn a_sandbox_with_egress_names_hosts_as_host_and_port() {
        let d = tempfile::tempdir().unwrap();
        let c = ToolCtx::for_tests(d.path());
        let plan = |sandbox: Value| {
            Run::default().plan(&json!({"argv": ["true"], "sandbox": sandbox}), &c)
        };
        assert!(plan(json!(true)).is_ok());
        assert!(plan(json!({})).is_ok());
        assert!(plan(json!({"egress": ["api.github.com:443", "*.crates.io:443"]})).is_ok());
        let bad = plan(json!({"egress": ["api.github.com"]})).unwrap_err();
        assert!(bad.starts_with("sandbox.egress: "), "{bad}");
        assert!(plan(json!({"egress": ["https://pypi.org/"]})).is_err());
        assert!(plan(json!({"hosts": ["a.test:443"]})).is_err());
        assert!(plan(json!("yes")).is_err());
    }

    /// `background: true` (theseus-n8gk) starts one program as a job and
    /// plans as the same run; a batch's steps are waited for, so a batch
    /// with it is invalid input.
    #[test]
    fn background_takes_one_program_and_never_a_batch() {
        let d = tempfile::tempdir().unwrap();
        let c = ToolCtx::for_tests(d.path());
        let p = Run::default()
            .plan(&json!({"argv": ["sleep", "20"], "background": true}), &c)
            .unwrap();
        assert_eq!(p.argv.unwrap(), vec!["sleep", "20"]);
        let j = Run::default()
            .job(&json!({"argv": ["sleep", "20"], "background": true}), &c)
            .unwrap();
        assert_eq!(j.argv, vec!["sleep", "20"]);
        let bad = Run::default()
            .plan(
                &json!({"steps": [{"argv": ["ls"]}], "background": true}),
                &c,
            )
            .unwrap_err();
        assert!(bad.starts_with("background runs one program"), "{bad}");
        assert!(Run::default()
            .plan(&json!({"argv": ["ls"], "background": "yes"}), &c)
            .is_err());
    }
}

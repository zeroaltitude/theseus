//! The probe (issue 87, slice 2): the runner's one verb, run on a host over ssh or, for this
//! machine, by the daemon itself; and the reading of its answer. Nothing a host says is run or
//! trusted beyond numbers and names: its answer is one line of JSON, read into typed fields, and
//! anything else is an `error` probe.

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Deserialize;
use theseus_protocol::hosts::HostProbe;
use tokio::io::AsyncReadExt;

use super::agent::Bins;
use super::ssh;

/// The most of a host's answer that is read: one line of numbers and names.
pub const MAX_ANSWER: u64 = 64 * 1024;

/// How long a probe's connection, run and answer may take.
pub const PROBE_WAIT: Duration = Duration::from_secs(30);

/// The runner's answer, as `scripts/host/runner probe` prints it.
#[derive(Debug, Deserialize)]
struct Answer {
    runner: String,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    cpus: Option<f64>,
    #[serde(default)]
    mem_total_kb: Option<f64>,
    #[serde(default)]
    mem_available_kb: Option<f64>,
    #[serde(default)]
    psi_some_avg10: Option<f64>,
    #[serde(default)]
    load5: Option<f64>,
    #[serde(default)]
    disk_total_kb: Option<f64>,
    #[serde(default)]
    disk_free_kb: Option<f64>,
    #[serde(default)]
    caps: Vec<String>,
    #[serde(default)]
    credential_files: Vec<String>,
}

/// A name a host gave that may be shown: a short relative path of plain characters.
fn plain_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 120
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '(' | ')' | ' ')
        })
}

/// A probe with no measure yet: the host's name, reach and the time it began.
pub fn begun(host: &str, reach: &str) -> HostProbe {
    HostProbe {
        host: host.to_string(),
        reach: reach.to_string(),
        at_unix_ms: theseus_protocol::now_unix_ms(),
        ..HostProbe::default()
    }
}

/// `p` as a failure: its state and why.
pub fn failed(mut p: HostProbe, state: &str, why: impl Into<String>, began: Instant) -> HostProbe {
    p.state = state.to_string();
    p.why = Some(why.into());
    p.took_ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    p
}

/// Read the runner's answer into `p`: up with its measures, or an `error` probe.
pub fn read(mut p: HostProbe, out: &str, began: Instant) -> HostProbe {
    let Some(line) = out.lines().find(|l| l.trim_start().starts_with('{')) else {
        return failed(p, "error", "the host's runner gave no answer", began);
    };
    let a: Answer = match serde_json::from_str(line) {
        Ok(a) => a,
        Err(_) => return failed(p, "error", "the host's answer could not be read", began),
    };
    if a.runner != "theseus-host-runner" {
        return failed(
            p,
            "error",
            "the host answered as something other than the runner",
            began,
        );
    }
    let whole = |v: Option<f64>| v.filter(|v| v.is_finite() && *v >= 0.0);
    let mb = |kb: Option<f64>| whole(kb).map(|kb| (kb / 1024.0) as u64);
    let gb = |kb: Option<f64>| whole(kb).map(|kb| kb / 1024.0 / 1024.0);
    p.state = "up".into();
    p.cpus = whole(a.cpus).map(|c| c as u32);
    p.mem_total_mb = mb(a.mem_total_kb);
    p.mem_available_mb = mb(a.mem_available_kb);
    p.psi_some_avg10 = whole(a.psi_some_avg10);
    p.load5 = whole(a.load5);
    p.disk_total_gb = gb(a.disk_total_kb);
    p.disk_free_gb = gb(a.disk_free_kb);
    p.caps = a
        .caps
        .into_iter()
        .filter(|c| c == "memory" || c == "cpu")
        .collect();
    p.runner_digest = a
        .digest
        .filter(|d| d.len() == 64 && d.chars().all(|c| c.is_ascii_hexdigit()));
    p.credential_files = a
        .credential_files
        .into_iter()
        .filter(|f| plain_name(f))
        .take(40)
        .collect();
    p.took_ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    p
}

/// What a program printed and how it ended.
pub struct Ran {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

/// Run `program` with `args` and the environment `env` alone, no input, its output read up to
/// [`MAX_ANSWER`] each, within `wait`, registered with the daemon's children first.
pub async fn run(
    program: &str,
    args: &[String],
    env: &[(&str, String)],
    wait: Duration,
) -> Result<Ran, String> {
    use theseus_kernel::children::{self, Kind};
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = children::spawn(Kind::Owned, || cmd.spawn(), tokio::process::Child::id)
        .map_err(|e| format!("{program} did not start: {e}"))?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(format!("{program} has no output"));
    };
    let read_all = async {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let (mut so, mut se) = (stdout.take(MAX_ANSWER), stderr.take(MAX_ANSWER));
        let _ = tokio::join!(so.read_to_end(&mut out), se.read_to_end(&mut err));
        let status = child.wait().await;
        (out, err, status)
    };
    match tokio::time::timeout(wait, read_all).await {
        Err(_) => Err(format!("no answer within {} s", wait.as_secs())),
        Ok((out, err, status)) => Ok(Ran {
            ok: status.is_ok_and(|s| s.success()),
            out: String::from_utf8_lossy(&out).into_owned(),
            err: String::from_utf8_lossy(&err).into_owned(),
        }),
    }
}

/// The environment a probe's programs run with: `PATH` alone, and `HOME` as the hosts directory
/// so no program reads the owner's own dotfiles.
pub fn env(dir: &Path) -> Vec<(&'static str, String)> {
    vec![
        ("PATH", std::env::var("PATH").unwrap_or_default()),
        ("HOME", dir.display().to_string()),
    ]
}

/// Probe this machine: the runner, as this build carries it, written into the hosts directory
/// and run by the daemon itself with `probe`.
pub async fn local(bins: &Bins, dir: &Path, name: &str) -> HostProbe {
    let began = Instant::now();
    let p = begun(name, "local");
    let runner = dir.join("runner");
    let write = super::agent::private_dir(dir).and_then(|()| {
        write_runner(&runner).map_err(|e| format!("the runner could not be written: {e}"))
    });
    if let Err(why) = write {
        return failed(p, "error", why, began);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let env = [
        ("PATH", std::env::var("PATH").unwrap_or_default()),
        ("HOME", home),
    ];
    let args = [runner.display().to_string(), "probe".into()];
    match run(&bins.sh, &args, &env, PROBE_WAIT).await {
        Err(why) => failed(p, "error", why, began),
        Ok(r) if !r.ok => failed(p, "error", "the runner refused or failed", began),
        Ok(r) => read(p, &r.out, began),
    }
}

/// Write the runner where a local probe runs it, when it is not already this build's.
fn write_runner(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if std::fs::read_to_string(path).is_ok_and(|t| t == super::RUNNER) {
        return Ok(());
    }
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, super::RUNNER)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700))?;
    std::fs::rename(&tmp, path)
}

/// What a remote probe is given: the target, besides the pin.
pub struct Remote<'a> {
    pub name: &'a str,
    pub address: &'a str,
    pub user: &'a str,
    pub pin: &'a str,
    pub agent: &'a Path,
    pub public: &'a Path,
}

/// Probe a host over ssh: its keys scanned and the pinned one kept, then the runner's `probe`.
/// A host whose keys are all other than the pin is `quarantined`, and no connection is made.
pub async fn remote(bins: &Bins, dir: &Path, r: &Remote<'_>) -> HostProbe {
    let began = Instant::now();
    let p = begun(r.name, "ssh");
    let env = env(dir);
    let scan = match run(
        &bins.keyscan,
        &ssh::keyscan_argv(r.address),
        &env,
        PROBE_WAIT,
    )
    .await
    {
        Ok(s) => s.out,
        Err(why) => return failed(p, "down", why, began),
    };
    let (key_type, blob) = match ssh::pick(&scan, r.pin) {
        ssh::Pick::Pinned { key_type, blob } => (key_type, blob),
        ssh::Pick::Other(seen) => {
            return failed(
                p,
                "quarantined",
                format!(
                    "its host key is not the pinned one (it offered {}): nothing is sent there \
                     until the owner pins its key again",
                    seen.join(", ")
                ),
                began,
            )
        }
        ssh::Pick::Nothing => {
            return failed(
                p,
                "down",
                format!("no answer within {} s", ssh::CONNECT_SECS),
                began,
            )
        }
    };
    let known = dir.join(format!("known_hosts-{}", r.name));
    if let Err(e) = std::fs::write(&known, ssh::known_line(r.name, &key_type, &blob)) {
        return failed(p, "error", format!("the known-hosts file: {e}"), began);
    }
    let target = ssh::Target {
        name: r.name,
        address: r.address,
        user: r.user,
        agent: r.agent,
        public: r.public,
        known_hosts: &known,
        key_type: &key_type,
    };
    match run(&bins.ssh, &ssh::argv(&target, "probe"), &env, PROBE_WAIT).await {
        Err(why) => failed(p, "down", why, began),
        Ok(o) if o.ok => read(p, &o.out, began),
        Ok(o) => classify(p, &o.err, began),
    }
}

/// A connection that ended badly, by the client's own words.
fn classify(p: HostProbe, err: &str, began: Instant) -> HostProbe {
    if err.contains("Host key verification failed") || err.contains("HOST IDENTIFICATION") {
        return failed(
            p,
            "quarantined",
            "its host key did not verify against the pinned one",
            began,
        );
    }
    if err.contains("Permission denied") {
        return failed(
            p,
            "not_installed",
            "it refused Theseus's key: run `theseus hosts install` for it, from your own terminal",
            began,
        );
    }
    if err.contains("refused:") {
        return failed(p, "error", "the host's runner refused the request", began);
    }
    failed(p, "down", "the connection failed", began)
}

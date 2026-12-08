//! The daemon's private ssh-agent for its work-host keys (issue 87; `docs/design/work-hosts.md`
//! §2.3, "The credential"): the signing door's shape for holding a credential.
//!
//! - Each key is a `[secrets]` vault reference, resolved into the secrets board after serving,
//!   like every secret, and held in zeroizing memory only for the moment it is handed on.
//! - The daemon starts `ssh-agent -D -a <state_dir>/hosts/agent.sock` through `children::spawn`
//!   and adds each key with `ssh-add -` on its standard input: never an argv, an environment, a
//!   file, a row or a log. The agent's own environment is `PATH` alone.
//! - `<state_dir>/hosts/` is on the floor (`toolrun/guarded.rs`): the light mask covers it and no
//!   L1 view shows it, so no job reaches the socket. The directory is the owner's alone (0700).
//! - What is written there is public: each key's PUBLIC half (`id-*.pub`), which selects it in
//!   the agent, and the agent's pid, by which a later start ends an agent an earlier daemon left.
//! - **No key is ever a file in the owner's ssh directory**, and config validation refuses a
//!   credential read from a file in one (`config::work_hosts`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::AsyncWriteExt;
use zeroize::Zeroizing;

/// The agent's socket, in the hosts directory.
pub const SOCKET: &str = "agent.sock";
/// The agent's pid, in the hosts directory.
pub const PID: &str = "agent.pid";

/// How long the agent has to make its socket, and `ssh-add` to answer.
const WAIT: Duration = Duration::from_secs(10);

/// The programs, by name on the daemon's PATH (a test gives stand-ins).
#[derive(Debug, Clone)]
pub struct Bins {
    pub ssh: String,
    pub keyscan: String,
    pub agent: String,
    pub add: String,
    pub sh: String,
}

impl Default for Bins {
    fn default() -> Self {
        Self {
            ssh: "ssh".into(),
            keyscan: "ssh-keyscan".into(),
            agent: "ssh-agent".into(),
            add: "ssh-add".into(),
            sh: "/bin/sh".into(),
        }
    }
}

/// A running agent and the public half of each key it holds, by `[secrets]` name.
pub struct Agent {
    child: tokio::process::Child,
    pub socket: PathBuf,
    pub publics: BTreeMap<String, (String, PathBuf)>,
}

impl Agent {
    /// Whether the agent is still running.
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

/// The environment every program of the agent's runs with: `PATH`, and the socket when given.
fn env(cmd: &mut tokio::process::Command, socket: Option<&Path>) {
    cmd.env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default());
    if let Some(s) = socket {
        cmd.env("SSH_AUTH_SOCK", s);
    }
}

/// Make `dir` the owner's alone.
pub fn private_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).map_err(|e| format!("the hosts directory: {e}"))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("the hosts directory's mode: {e}"))
}

/// End an agent an earlier daemon left, named by the pid file, when that pid is an ssh-agent
/// serving this very socket.
fn end_stale(dir: &Path, socket: &Path) {
    let Ok(text) = std::fs::read_to_string(dir.join(PID)) else {
        return;
    };
    let Ok(pid) = text.trim().parse::<u32>() else {
        return;
    };
    let ours = std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| {
        let c = String::from_utf8_lossy(&c);
        c.contains("ssh-agent") && c.contains(&*socket.to_string_lossy())
    });
    if let Some(st) = theseus_kernel::tree::stat(pid).filter(|_| ours) {
        let p = theseus_kernel::tree::Proc {
            pid,
            start: st.start,
        };
        let _ = theseus_kernel::tree::signal(p, libc::SIGTERM);
    }
}

/// Start the agent in `dir` and add each key: `keys` is each `[secrets]` name and its value, held
/// zeroized. The public half of each is kept beside the socket.
pub async fn start(
    bins: &Bins,
    dir: &Path,
    keys: Vec<(String, Zeroizing<String>)>,
) -> Result<Agent, String> {
    use theseus_kernel::children::{self, Kind};
    private_dir(dir)?;
    let socket = dir.join(SOCKET);
    end_stale(dir, &socket);
    let _ = std::fs::remove_file(&socket);
    let mut cmd = tokio::process::Command::new(&bins.agent);
    cmd.arg("-D").arg("-a").arg(&socket);
    env(&mut cmd, None);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let child = children::spawn(Kind::Owned, || cmd.spawn(), tokio::process::Child::id)
        .map_err(|e| format!("ssh-agent did not start: {e}"))?;
    if let Some(pid) = child.id() {
        let _ = std::fs::write(dir.join(PID), pid.to_string());
    }
    let mut agent = Agent {
        child,
        socket: socket.clone(),
        publics: BTreeMap::new(),
    };
    let began = Instant::now();
    while !socket.exists() {
        if began.elapsed() > WAIT || !agent.alive() {
            return Err("ssh-agent made no socket".into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for (name, value) in keys {
        let before = list(bins, &socket).await.unwrap_or_default();
        add(bins, &socket, &value)
            .await
            .map_err(|e| format!("the key [secrets] {name} was not added: {e}"))?;
        drop(value);
        let after = list(bins, &socket).await?;
        let line = after
            .lines()
            .filter(|l| ["ssh-", "ecdsa-", "sk-"].iter().any(|p| l.starts_with(p)))
            .find(|l| !before.lines().any(|b| b == *l))
            .ok_or_else(|| format!("the key [secrets] {name} is not in the agent after its add"))?
            .to_string();
        let public = dir.join(public_file(&name));
        std::fs::write(&public, format!("{line}\n"))
            .map_err(|e| format!("the public half of [secrets] {name}: {e}"))?;
        agent.publics.insert(name, (line, public));
    }
    Ok(agent)
}

/// The file the public half of the key `[secrets] name` is kept in: named by a digest, so a
/// secret's name is not a path.
pub fn public_file(name: &str) -> String {
    use sha2::{Digest, Sha256};
    let d = hex::encode(Sha256::digest(name.as_bytes()));
    format!("id-{}.pub", &d[..12])
}

/// `ssh-add -` with the key on its input. Its own words are not kept: they could name the key's
/// comment. The status alone says how it went.
async fn add(bins: &Bins, socket: &Path, value: &Zeroizing<String>) -> Result<(), String> {
    use theseus_kernel::children::{self, Kind};
    let mut cmd = tokio::process::Command::new(&bins.add);
    cmd.arg("-");
    env(&mut cmd, Some(socket));
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = children::spawn(Kind::Owned, || cmd.spawn(), tokio::process::Child::id)
        .map_err(|e| format!("ssh-add did not start: {e}"))?;
    let mut input = child.stdin.take().ok_or("ssh-add has no input")?;
    let mut bytes = Zeroizing::new(value.as_bytes().to_vec());
    if !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    let fed = tokio::time::timeout(WAIT, input.write_all(&bytes)).await;
    drop(input);
    drop(bytes);
    if !matches!(fed, Ok(Ok(()))) {
        return Err("ssh-add did not take the key".into());
    }
    match tokio::time::timeout(WAIT, child.wait()).await {
        Ok(Ok(s)) if s.success() => Ok(()),
        Ok(Ok(s)) => Err(format!("ssh-add exited {s}: is it an OpenSSH private key?")),
        _ => Err("ssh-add did not answer".into()),
    }
}

/// `ssh-add -L`: the public halves the agent holds, one a line.
async fn list(bins: &Bins, socket: &Path) -> Result<String, String> {
    use theseus_kernel::children::{self, Kind};
    let mut cmd = tokio::process::Command::new(&bins.add);
    cmd.arg("-L");
    env(&mut cmd, Some(socket));
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let child = children::spawn(Kind::Owned, || cmd.spawn(), tokio::process::Child::id)
        .map_err(|e| format!("ssh-add did not start: {e}"))?;
    match tokio::time::timeout(WAIT, child.wait_with_output()).await {
        // `ssh-add -L` exits 1 when the agent holds no key yet.
        Ok(Ok(o)) => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        _ => Err("ssh-add -L did not answer".into()),
    }
}

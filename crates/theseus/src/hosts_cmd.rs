//! `theseus hosts [list] | probe [NAME] | install NAME` (issue 87, slice 2;
//! `docs/design/work-hosts.md`): the work hosts the config lists, a probe of their reach, and the
//! one-time installation on a host.
//!
//! `install` is the OWNER's step, run in his own terminal with HIS OWN access to the host (his ssh
//! configuration and agent; nothing of the daemon's): it copies the runner to
//! `~/.theseus-runner/runner` there, writes Theseus's public key into the login's
//! `authorized_keys` with the forced command and every restriction (`restrict,command="<runner>
//! serve"`), prints the host key's fingerprint for the config's `host_key` (and for the card that
//! adds the host), and runs a probe. Theseus's key cannot put itself anywhere: this is the only
//! road, and only the owner walks it.

use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};
use clap::Subcommand;
use theseus_client::Conn;
use theseus_protocol::hosts::{
    HostEntry, HostProbe, HostsListParams, HostsListResult, HostsProbeParams, HostsProbeResult,
};
use theseus_protocol::method;

use crate::cmd::output;

/// Where the runner lives on a host, under the login's home (`hosts::RUNNER_HOME_PATH` in the core).
const RUNNER_DIR: &str = ".theseus-runner";

#[derive(Subcommand, Debug)]
pub enum HostsCmd {
    /// Each listed host: its reach, what it holds, the kinds it takes, its pinned key and last probe.
    List,
    /// Probe one host, or every one: its reach and headroom, by the runner's `probe` alone.
    Probe {
        /// The host's name in `[work_hosts]`; every host when left out.
        name: Option<String>,
    },
    /// Install the runner and Theseus's key on a host, with YOUR OWN access to it (run it in your
    /// own terminal): the forced command, the host key's fingerprint for `host_key`, and a probe.
    Install {
        /// The host's name in `[work_hosts]`.
        name: String,
    },
}

pub async fn run(conn: &mut Conn, json: bool, cmd: Option<HostsCmd>) -> Result<()> {
    match cmd.unwrap_or(HostsCmd::List) {
        HostsCmd::List => {
            let v = conn
                .request(method::HOSTS_LIST, HostsListParams::default())
                .await?;
            output(json, v, |r: HostsListResult| {
                for l in list_lines(&r) {
                    println!("{l}");
                }
                Ok(())
            })
        }
        HostsCmd::Probe { name } => {
            let v = conn
                .request(method::HOSTS_PROBE, HostsProbeParams { host: name })
                .await?;
            output(json, v, |r: HostsProbeResult| {
                for p in &r.probes {
                    println!("{}", probe_line(p));
                }
                Ok(())
            })
        }
        HostsCmd::Install { name } => install(conn, &name).await,
    }
}

/// `theseus hosts list`'s lines.
pub fn list_lines(r: &HostsListResult) -> Vec<String> {
    if r.hosts.is_empty() {
        return vec![
            "no work host is listed: add a [work_hosts.<name>] table to the config".into(),
        ];
    }
    let mut out = Vec::new();
    for h in &r.hosts {
        let at = match (&h.user, &h.address) {
            (Some(u), Some(a)) => format!("ssh {u}@{a}"),
            _ => "this machine".into(),
        };
        out.push(format!(
            "{}{} · {at} · {} · {} · key {}",
            h.name,
            h.label
                .as_ref()
                .map(|l| format!(" ({l})"))
                .unwrap_or_default(),
            h.holds,
            h.kinds.join(", "),
            h.host_key.as_deref().unwrap_or("none (local)")
        ));
        if let Some(p) = &h.probe {
            out.push(format!("  last probe: {}", probe_line(p)));
        }
    }
    if !r.order.is_empty() {
        out.push(format!("order: {}", r.order.join(", ")));
    }
    if let Some(why) = &r.key_error {
        out.push(format!("no key yet: {why}"));
    }
    out
}

/// One probe in a line.
pub fn probe_line(p: &HostProbe) -> String {
    if p.state != "up" {
        return format!(
            "{} {}: {}",
            p.host,
            p.state,
            p.why.as_deref().unwrap_or("no reason given")
        );
    }
    let gb = |mb: Option<u64>| mb.map_or("?".to_string(), |m| format!("{:.1}", m as f64 / 1024.0));
    format!(
        "{} up in {} ms · {} cpus, load {} · {} of {} GB free · {} GB disk free · caps [{}]{}",
        p.host,
        p.took_ms,
        p.cpus.map_or("?".into(), |c| c.to_string()),
        p.load5.map_or("?".into(), |l| format!("{l:.2}")),
        gb(p.mem_available_mb),
        gb(p.mem_total_mb),
        p.disk_free_gb.map_or("?".into(), |d| format!("{d:.0}")),
        p.caps.join(", "),
        match p.credential_files.is_empty() {
            true => String::new(),
            false => format!(
                " · credential-class files: {}",
                p.credential_files.join(", ")
            ),
        }
    )
}

/// Whether a public key line is plain enough to go into a shell script: a key type and base64.
fn plain_key(line: &str) -> Option<(String, String)> {
    let mut w = line.split_whitespace();
    let (kind, blob) = (w.next()?, w.next()?);
    let kind_ok = kind
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '@' | '.'));
    let blob_ok = blob
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='));
    (kind_ok && blob_ok).then(|| (kind.to_string(), blob.to_string()))
}

/// The script the owner's own ssh runs on the host: the runner copied, Theseus's line placed in
/// `authorized_keys` (an earlier line for the same host replaced), the host keys' fingerprints and
/// a probe printed. Every value in it is checked plain before it is written.
pub fn installer(name: &str, public: &str, runner: &str) -> Result<String> {
    let Some((kind, blob)) = plain_key(public) else {
        bail!("the daemon's public key is not one plain OpenSSH line");
    };
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
    {
        bail!("{name:?} is not a host's name");
    }
    if runner.contains("THESEUS_RUNNER_EOF") {
        bail!("the runner's text holds the installer's end marker");
    }
    let marker = format!("theseus-work-host:{name}");
    let runner = match runner.ends_with('\n') {
        true => runner.to_string(),
        false => format!("{runner}\n"),
    };
    Ok(format!(
        "set -eu\numask 077\nd=\"$HOME/{RUNNER_DIR}\"\nmkdir -p \"$d\" \"$HOME/.ssh\"\n\
         cat > \"$d/runner.new\" <<'THESEUS_RUNNER_EOF'\n{runner}THESEUS_RUNNER_EOF\n\
         chmod 700 \"$d/runner.new\"\nmv -f \"$d/runner.new\" \"$d/runner\"\n\
         ak=\"$HOME/.ssh/authorized_keys\"\ntouch \"$ak\"\nchmod 600 \"$ak\"\n\
         awk -v m='{marker}' '$NF != m' \"$ak\" > \"$ak.theseus-new\"\n\
         printf '%s\\n' \"restrict,command=\\\"$d/runner serve\\\" {kind} {blob} {marker}\" >> \"$ak.theseus-new\"\n\
         mv -f \"$ak.theseus-new\" \"$ak\"\n\
         for f in /etc/ssh/ssh_host_ed25519_key.pub /etc/ssh/ssh_host_ecdsa_key.pub /etc/ssh/ssh_host_rsa_key.pub; do\n\
         \x20 if [ -r \"$f\" ]; then printf 'hostkey %s\\n' \"$(ssh-keygen -l -E sha256 -f \"$f\")\"; fi\n\
         done\nprintf 'probe %s\\n' \"$(\"$d/runner\" probe)\"\n"
    ))
}

/// The fingerprints the installer printed, best key first: `(fingerprint, type)`.
pub fn fingerprints(out: &str) -> Vec<(String, String)> {
    out.lines()
        .filter_map(|l| l.strip_prefix("hostkey "))
        .filter_map(|l| {
            let fp = l.split_whitespace().find(|w| w.starts_with("SHA256:"))?;
            let kind = l
                .split_whitespace()
                .last()
                .unwrap_or("")
                .trim_matches(['(', ')']);
            Some((fp.to_string(), kind.to_string()))
        })
        .collect()
}

async fn install(conn: &mut Conn, name: &str) -> Result<()> {
    let v = conn
        .request(method::HOSTS_LIST, HostsListParams::default())
        .await?;
    let list: HostsListResult = serde_json::from_value(v)?;
    let Some(h) = list.hosts.iter().find(|h| h.name == name) else {
        bail!("no host {name:?} is listed in [work_hosts]: add its table first");
    };
    if h.reach != "ssh" {
        println!("{name} is this machine (reach = \"local\"): the daemon probes it itself, and there is nothing to install");
        return Ok(());
    }
    let (Some(user), Some(address)) = (&h.user, &h.address) else {
        bail!("[work_hosts.{name}] has no user or address");
    };
    let Some(public) = &h.public_key else {
        bail!(
            "the daemon holds no key for {name} yet: {}. Create the key item in the vault (an SSH key), \
             name it in [secrets] and as the host's credential, restart, and run this again",
            list.key_error.as_deref().unwrap_or("its credential did not resolve")
        );
    };
    let script = installer(name, public, &list.runner)?;
    eprintln!("installing on {user}@{address} with your own access (your ssh, your keys)…");
    let out = owners_ssh(user, address, &script)?;
    report(name, h, &out, &list.runner_digest);
    let v = conn
        .request(
            method::HOSTS_PROBE,
            HostsProbeParams {
                host: Some(name.to_string()),
            },
        )
        .await?;
    let r: HostsProbeResult = serde_json::from_value(v)?;
    for p in &r.probes {
        println!("Theseus's own probe, with its own key: {}", probe_line(p));
    }
    Ok(())
}

/// Run the installer on the host through the owner's own OpenSSH client and environment.
fn owners_ssh(user: &str, address: &str, script: &str) -> Result<String> {
    let mut child = Command::new("ssh")
        .args(["--", &format!("{user}@{address}"), "sh -s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("your ssh did not start")?;
    child
        .stdin
        .take()
        .context("ssh has no input")?
        .write_all(script.as_bytes())?;
    let o = child.wait_with_output()?;
    if !o.status.success() {
        bail!(
            "the installation on the host failed ({}): nothing above was confirmed",
            o.status
        );
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// What the installation found, for the owner: the fingerprint to pin, and the probe's answer.
fn report(name: &str, h: &HostEntry, out: &str, digest: &str) {
    let fps = fingerprints(out);
    for (fp, kind) in &fps {
        println!("host key ({kind}): {fp}");
    }
    let best = fps
        .iter()
        .find(|(_, k)| k == "ED25519")
        .or(fps.first())
        .map(|(fp, _)| fp.as_str());
    match (best, h.host_key.as_deref()) {
        (Some(fp), Some(pin)) if fps.iter().any(|(f, _)| f == pin) => {
            println!("[work_hosts.{name}] host_key = \"{pin}\" is this host's key{}",
                if pin == fp { "" } else { " (another of its keys)" });
        }
        (Some(fp), pin) => println!(
            "set [work_hosts.{name}] host_key = \"{fp}\"{}: your own edit, or ask Theseus (its card is your \
             own press of Approve, and shows this fingerprint)",
            pin.map(|p| format!(" (it pins {p} now)")).unwrap_or_default()
        ),
        (None, _) => println!("the host printed no host key: read /etc/ssh/ssh_host_*_key.pub there yourself"),
    }
    if let Some(p) = out.lines().find_map(|l| l.strip_prefix("probe ")) {
        let same = p.contains(&format!("\"digest\":\"{digest}\""));
        println!(
            "the runner answered its probe{}",
            if same {
                ", and is this build's"
            } else {
                ", but is NOT this build's"
            }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExampleExampleExample0 c";

    #[test]
    fn the_installer_places_the_forced_command_and_restrict_and_nothing_else() {
        let s = installer("buildbox", KEY, "#!/bin/sh\necho runner\n").unwrap();
        assert!(s.contains(
            "restrict,command=\\\"$d/runner serve\\\" ssh-ed25519 \
             AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExampleExampleExample0 theseus-work-host:buildbox"
        ), "{s}");
        assert!(
            s.contains("awk -v m='theseus-work-host:buildbox' '$NF != m'"),
            "{s}"
        );
        assert!(
            !s.contains(" c\""),
            "the key's own comment is not carried: {s}"
        );
    }

    /// The filter drops this host's own line and nothing else: not a host whose name it begins.
    #[test]
    fn a_reinstall_replaces_only_this_hosts_line() {
        let dir = tempfile::tempdir().unwrap();
        let ak = dir.path().join("authorized_keys");
        std::fs::write(
            &ak,
            "ssh-ed25519 AAAA mine@laptop\nrestrict ssh-ed25519 BBBB theseus-work-host:buildbox\n\
             restrict ssh-ed25519 CCCC theseus-work-host:buildbox2\n",
        )
        .unwrap();
        let out = std::process::Command::new("awk")
            .args(["-v", "m=theseus-work-host:buildbox", "$NF != m"])
            .arg(&ak)
            .output()
            .unwrap();
        let kept = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success());
        assert!(
            kept.contains("mine@laptop") && kept.contains("buildbox2"),
            "{kept}"
        );
        assert!(!kept.contains("BBBB"), "{kept}");
    }

    #[test]
    fn the_installer_refuses_what_is_not_plain() {
        assert!(installer("buildbox", "ssh-ed25519 AAAA$(id)", "x\n").is_err());
        assert!(installer("Build;box", KEY, "x\n").is_err());
        assert!(installer("buildbox", KEY, "THESEUS_RUNNER_EOF\n").is_err());
    }

    #[test]
    fn the_fingerprints_are_read_from_the_installers_lines() {
        let out =
            "hostkey 256 SHA256:abc host (ED25519)\nhostkey 3072 SHA256:def host (RSA)\nprobe {}\n";
        assert_eq!(
            fingerprints(out),
            [
                ("SHA256:abc".to_string(), "ED25519".to_string()),
                ("SHA256:def".to_string(), "RSA".to_string())
            ]
        );
    }
}

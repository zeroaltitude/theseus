//! The work hosts' reach (issue 87, slice 2): the host key pinned by fingerprint, the client's
//! options, the runner serving `probe` and nothing else as a forced command, the probe against a
//! fake host (stand-in programs that do what OpenSSH would, the runner run for real behind them),
//! the key never in an argv, a file or a probe, and health's line.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::agent::Bins;
use super::{health, probe, ssh, Hosts};
use crate::secrets::{Secret, SecretBoard};

/// A throwaway host key made for these tests, and its fingerprint as `ssh-keygen -l` printed it.
const BLOB: &str = "AAAAC3NzaC1lZDI1NTE5AAAAILowNr1meqLEDjm3L51+5S90gMLA/YuHnWRfr+TF/8Rd";
const PIN: &str = "SHA256:EWMzCOYfLsj6pwPUI39WiQAFovZlfJ1WCqkl0vhlXnw";
/// Another throwaway host key: what a host that is not the pinned one offers.
const OTHER: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIH19qjUOI2+sO02HhuiHHoP3Lcp627mx186dfvw/T9B4";
const OTHER_PIN: &str = "SHA256:YwPs7OEawB7lMgWwuFzIuKQ1KGRa9avH/8CWAapUMlc";

/// What the vault would hold: a stand-in private key, whose text must reach no argv, file or row.
const KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nTHESEUS-TEST-KEY-NEVER-SHOWN-7f3a9c\n-----END OPENSSH PRIVATE KEY-----";

#[test]
fn a_fingerprint_is_the_one_ssh_keygen_prints() {
    assert_eq!(ssh::fingerprint(BLOB).as_deref(), Some(PIN));
    assert_eq!(ssh::fingerprint(OTHER).as_deref(), Some(OTHER_PIN));
    assert_eq!(ssh::fingerprint("not base64 !"), None);
}

#[test]
fn only_the_pinned_key_is_kept_from_a_scan() {
    let scan = format!("# h:22 SSH-2.0\nh ssh-rsa {OTHER}\nh ssh-ed25519 {BLOB}\n");
    assert_eq!(
        ssh::pick(&scan, PIN),
        ssh::Pick::Pinned {
            key_type: "ssh-ed25519".into(),
            blob: BLOB.into()
        }
    );
    assert_eq!(
        ssh::pick(&format!("h ssh-ed25519 {OTHER}\n"), PIN),
        ssh::Pick::Other(vec![OTHER_PIN.into()])
    );
    assert_eq!(ssh::pick("# nothing\n", PIN), ssh::Pick::Nothing);
    assert_eq!(
        ssh::known_line("buildbox", "ssh-ed25519", BLOB),
        format!("work-host-buildbox ssh-ed25519 {BLOB}\n")
    );
}

#[test]
fn the_client_reads_no_config_forwards_nothing_and_pins_the_key() {
    let t = ssh::Target {
        name: "buildbox",
        address: "build.example.test",
        user: "builder",
        agent: Path::new("/s/hosts/agent.sock"),
        public: Path::new("/s/hosts/id-0.pub"),
        known_hosts: Path::new("/s/hosts/known_hosts-buildbox"),
        key_type: "ssh-ed25519",
    };
    let a = ssh::argv(&t, "probe");
    assert_eq!(&a[..2], ["-F", "/dev/null"]);
    for o in [
        "BatchMode=yes",
        "IdentitiesOnly=yes",
        "IdentityAgent=/s/hosts/agent.sock",
        "IdentityFile=/s/hosts/id-0.pub",
        "PasswordAuthentication=no",
        "StrictHostKeyChecking=yes",
        "UserKnownHostsFile=/s/hosts/known_hosts-buildbox",
        "GlobalKnownHostsFile=/dev/null",
        "HostKeyAlias=work-host-buildbox",
        "ForwardAgent=no",
        "ForwardX11=no",
        "ClearAllForwardings=yes",
        "PermitLocalCommand=no",
        "ConnectTimeout=10",
    ] {
        assert!(a.iter().any(|x| x == o), "{o} missing from {a:?}");
    }
    let n = a.len();
    assert_eq!(&a[n - 3..], ["--", "build.example.test", "probe"], "{a:?}");
    assert_eq!(
        ssh::host_key_algorithms("ssh-rsa"),
        "rsa-sha2-512,rsa-sha2-256"
    );
    assert_eq!(
        ssh::authorized_line("/h/.theseus-runner/runner", "ssh-ed25519 AAAA x@y", "buildbox"),
        "restrict,command=\"/h/.theseus-runner/runner serve\" ssh-ed25519 AAAA theseus-work-host:buildbox"
    );
}

/// The runner, run as sshd runs a forced command: `probe` alone is served.
fn serve(dir: &Path, request: Option<&str>) -> std::process::Output {
    let runner = dir.join("runner");
    std::fs::write(&runner, super::RUNNER).unwrap();
    let mut c = std::process::Command::new("/bin/sh");
    c.arg(&runner)
        .arg("serve")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir);
    if let Some(r) = request {
        c.env("SSH_ORIGINAL_COMMAND", r);
    }
    c.output().unwrap()
}

#[test]
fn the_forced_command_serves_probe_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let ok = serve(dir.path(), Some("probe"));
    assert!(ok.status.success(), "{ok:?}");
    let out = String::from_utf8_lossy(&ok.stdout);
    let p = probe::read(probe::begun("h", "ssh"), &out, std::time::Instant::now());
    assert_eq!(p.state, "up", "{out}");
    assert_eq!(
        p.runner_digest.as_deref(),
        Some(super::runner_digest().as_str())
    );
    for bad in [
        None,
        Some(""),
        Some("probe; id"),
        Some("probe x"),
        Some(" probe"),
        Some("run job"),
        Some("receive"),
        Some("sh"),
        Some("$(id)"),
        Some("probe\nid"),
    ] {
        let o = serve(dir.path(), bad);
        assert_eq!(o.status.code(), Some(64), "{bad:?} must be refused: {o:?}");
        assert!(o.stdout.is_empty(), "{bad:?} ran nothing: {o:?}");
    }
}

#[test]
fn the_runner_names_credential_files_and_never_reads_them() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".aws")).unwrap();
    std::fs::write(dir.path().join(".aws/credentials"), "SECRET-CONTENT-x9").unwrap();
    let o = serve(dir.path(), Some("probe"));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("\".aws/credentials\""), "{out}");
    assert!(!out.contains("SECRET-CONTENT"), "{out}");
}

#[test]
fn an_answer_that_is_not_the_runners_is_an_error_probe() {
    let now = std::time::Instant::now();
    for out in ["", "hello", "{\"runner\":\"other\"}", "{not json"] {
        let p = probe::read(probe::begun("h", "ssh"), out, now);
        assert_eq!(p.state, "error", "{out}");
    }
}

/// Stand-ins for OpenSSH's four programs in `dir`: an agent that makes its socket, an `ssh-add`
/// that counts what it was given and lists one public key, a scan that offers `offered`, and a
/// client that records its arguments and runs the runner as the host's forced command would.
fn fake_host(dir: &Path, offered: &str) -> (Bins, PathBuf) {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let runner = dir.join("host-runner");
    std::fs::write(&runner, super::RUNNER).unwrap();
    let rec = dir.join("argv");
    let added = dir.join("added");
    let script = |name: &str, body: String| {
        use std::os::unix::fs::PermissionsExt;
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p.display().to_string()
    };
    let bins = Bins {
        agent: script("agent", "touch \"$3\"\nexec sleep 300\n".into()),
        add: script(
            "add",
            format!(
                "if [ \"$1\" = - ]; then wc -c > '{a}'; exit 0; fi\n\
                 if [ -e '{a}' ]; then echo 'ssh-ed25519 {OTHER} theseus'; exit 0; fi\n\
                 echo 'The agent has no identities.'; exit 1\n",
                a = added.display()
            ),
        ),
        keyscan: script("scan", format!("echo \"$6 ssh-ed25519 {offered}\"\n")),
        ssh: script(
            "ssh",
            format!(
                "for a in \"$@\"; do printf '%s\\n' \"$a\" >> '{r}'; done\n\
                 for a in \"$@\"; do last=$a; done\n\
                 SSH_ORIGINAL_COMMAND=$last exec /bin/sh '{h}' serve\n",
                r = rec.display(),
                h = runner.display()
            ),
        ),
        sh: "/bin/sh".into(),
    };
    (bins, rec)
}

fn board(state: &Path, bins: Bins) -> Hosts {
    let text = format!(
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\nwork_host_key = \"op://v/hosts/private key\"\n\n\
         [work_hosts.buildbox]\nreach = \"ssh\"\naddress = \"build.example.test\"\nuser = \"builder\"\n\
         host_key = \"{PIN}\"\ncredential = \"work_host_key\"\nholds = \"dedicated\"\nkinds = [\"build\"]\n\n\
         [work_hosts.workstation]\nreach = \"local\"\nholds = \"personal\"\nkinds = [\"build\"]\n"
    );
    let (cfg, _) = crate::Config::parse(&text).unwrap();
    let secrets: Arc<SecretBoard> = SecretBoard::empty();
    secrets.hold("work_host_key", Secret::new(KEY.into()));
    Hosts::new(&cfg, secrets, state).with_bins(bins)
}

/// Every file under `dir`, read as text where it can be.
fn every_file(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(every_file(&p));
        } else if let Ok(t) = std::fs::read(&p) {
            out.push((p, String::from_utf8_lossy(&t).into_owned()));
        }
    }
    out
}

#[tokio::test]
async fn a_fake_host_is_probed_through_the_pinned_key_and_the_key_is_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    let (bins, rec) = fake_host(dir.path(), BLOB);
    let state = dir.path().join("state");
    let hosts = board(&state, bins);
    let p = hosts.probe("buildbox").await.unwrap();
    assert_eq!(p.state, "up", "{p:?}");
    assert!(p.cpus.is_some() && p.mem_total_mb.is_some(), "{p:?}");
    let argv = std::fs::read_to_string(&rec).unwrap();
    assert!(argv.contains("StrictHostKeyChecking=yes"), "{argv}");
    assert!(argv.lines().last() == Some("probe"), "{argv}");
    let added = std::fs::read_to_string(dir.path().join("added")).unwrap();
    assert!(
        added.trim().parse::<usize>().unwrap() >= KEY.len(),
        "the agent was given the key"
    );
    // The key's text is in no argv, no file the daemon wrote, and no probe.
    assert!(!argv.contains("THESEUS-TEST-KEY"), "{argv}");
    for (path, text) in every_file(&super::dir(&state)) {
        assert!(!text.contains("THESEUS-TEST-KEY"), "{path:?} holds the key");
    }
    assert!(!format!("{p:?}").contains("THESEUS-TEST-KEY"));
    let known = std::fs::read_to_string(super::dir(&state).join("known_hosts-buildbox")).unwrap();
    assert_eq!(known, format!("work-host-buildbox ssh-ed25519 {BLOB}\n"));
    // A probe names no address.
    assert!(!format!("{p:?}").contains("example.test"), "{p:?}");
}

#[tokio::test]
async fn a_host_offering_another_key_is_quarantined_and_never_connected() {
    let dir = tempfile::tempdir().unwrap();
    let (bins, rec) = fake_host(dir.path(), OTHER);
    let hosts = board(&dir.path().join("state"), bins);
    let p = hosts.probe("buildbox").await.unwrap();
    assert_eq!(p.state, "quarantined", "{p:?}");
    assert!(p.why.as_deref().unwrap_or("").contains(OTHER_PIN), "{p:?}");
    assert!(!rec.exists(), "no connection was made");
    let again = hosts.probe("buildbox").await.unwrap();
    assert_eq!(again.state, "quarantined", "it stays quarantined this run");
    assert!(!rec.exists(), "and is never connected");
}

#[tokio::test]
async fn this_machine_is_probed_by_the_daemon_running_the_runner() {
    let dir = tempfile::tempdir().unwrap();
    let (bins, _) = fake_host(dir.path(), BLOB);
    let hosts = board(&dir.path().join("state"), bins);
    let p = hosts.probe("workstation").await.unwrap();
    assert_eq!(
        (p.state.as_str(), p.reach.as_str()),
        ("up", "local"),
        "{p:?}"
    );
    let h = hosts.health(theseus_protocol::now_unix_ms()).unwrap();
    assert!(h.line.starts_with("hosts: "), "{}", h.line);
    assert!(
        h.line.contains("workstation (this machine) up"),
        "{}",
        h.line
    );
    assert!(h.line.contains("money lines inert at cost 0"), "{}", h.line);
    assert!(!h.line.contains("buildbox (this machine)"), "{}", h.line);
    assert!(h.line.contains("buildbox not probed yet"), "{}", h.line);
}

#[test]
fn health_warns_of_a_stale_resource_note_and_credential_files_by_name() {
    let text =
        "[work_hosts.buildbox]\nreach = \"local\"\nholds = \"personal\"\nkinds = [\"build\"]\n\
                cpus = 10\nram_gb = 30\n";
    let (cfg, _) = crate::Config::parse(&format!(
        "[secrets]\nanthropic_api_key = \"op://v/i/f\"\n{text}"
    ))
    .unwrap();
    let p = theseus_protocol::hosts::HostProbe {
        host: "buildbox".into(),
        reach: "local".into(),
        state: "up".into(),
        cpus: Some(10),
        mem_total_mb: Some(15 * 1024),
        mem_available_mb: Some(8 * 1024),
        psi_some_avg10: Some(0.0),
        load5: Some(1.0),
        disk_free_gb: Some(400.0),
        caps: vec!["memory".into()],
        credential_files: vec![".aws/credentials".into()],
        ..Default::default()
    };
    let probes = [("buildbox".to_string(), p)].into_iter().collect();
    let h = health::health(&cfg.work_hosts, &probes, theseus_protocol::now_unix_ms()).unwrap();
    let w = h.warnings.join("\n");
    assert!(w.contains("ram_gb = 30, the probe reads 15.0"), "{w}");
    assert!(
        !w.contains("cpus = 10"),
        "a figure within a tenth is no warning: {w}"
    );
    assert!(
        w.contains("credential-class files") && w.contains(".aws/credentials"),
        "{w}"
    );
    assert!(w.contains("cpu controller"), "{w}");
    assert!(h.line.contains("caps memory (cpu advisory)"), "{}", h.line);
    assert!(health::health(&Default::default(), &Default::default(), 0).is_none());
}

/// A start that could not make the hosts' directory holds no key that run: a directory made later
/// would be outside the mask of every job already running (review r2's B1).
#[tokio::test]
async fn no_key_is_held_when_the_directory_was_not_made_at_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let (bins, rec) = fake_host(dir.path(), BLOB);
    let state = dir.path().join("state");
    let hosts = board(&state, bins).failed_early("read-only");
    let _ = std::fs::remove_dir_all(super::dir(&state));
    let p = hosts.probe("buildbox").await.unwrap();
    assert_eq!(p.state, "no_key", "{p:?}");
    assert!(!super::dir(&state).exists(), "nothing made later");
    assert!(!dir.path().join("added").exists(), "no key added");
    assert!(!rec.exists(), "no connection");
}

#[test]
fn the_hosts_directory_is_made_with_the_board_before_any_job() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let _ = board(&state, Bins::default());
    let mode = std::fs::metadata(super::dir(&state))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

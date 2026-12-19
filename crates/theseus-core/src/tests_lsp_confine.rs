//! A language server's confinement (build 263, item 2), proved on a real
//! process started by the daemon's own spawn (`lsp::confine::spawn`, which
//! `ChildrenSpawn` is), with the board's own confinement (`Board::confine`,
//! from the sandbox's mask lists and `[lsp]`): the child cannot see the
//! daemon's socket or the floor, gets the operator's umask and the memory
//! cap, sees only the job environment, and is in a cgroup of its own where
//! the daemon's is delegated. As the kernel's mask tests do, it reads the
//! same paths without the mask, so the test is not empty.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::lsp::confine::{self, Confine};
use crate::lsp::Board;
use crate::Config;

const CANARY: &str = "FLOOR-CANARY-41c7";

/// `sh -c script` in `cwd` under `c`: what it printed, and what the start
/// says of its confinement.
async fn run(c: &Confine, script: &str, cwd: &Path, log: &Path) -> (String, serde_json::Value) {
    let argv: Vec<String> = vec!["/bin/sh".into(), "-c".into(), script.into()];
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
    let (s, said) = confine::spawn(&argv, cwd, &env, log, c).unwrap();
    let mut out = String::new();
    let mut r = s.server.reader;
    tokio::time::timeout(Duration::from_secs(20), r.read_to_string(&mut out))
        .await
        .expect("the child ends")
        .unwrap();
    (out, said)
}

#[tokio::test]
async fn a_server_cannot_see_the_socket_or_the_floor_and_gets_the_umask_and_the_cap() {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().canonicalize().unwrap();
    let floor = base.join("state");
    std::fs::create_dir(&floor).unwrap();
    std::fs::write(floor.join("secret.txt"), CANARY).unwrap();
    let sock = base.join("daemon.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let work = base.join("work");
    std::fs::create_dir(&work).unwrap();
    let mut cfg = Config::example();
    cfg.lsp.enabled = true;
    cfg.lsp.memory_mb = 3000;
    let board = Board::new(&cfg.lsp, vec![work.clone()], vec![], &base);
    let sandbox = Arc::new(crate::sandbox::Sandbox::new(
        &cfg.sandbox,
        std::slice::from_ref(&work),
        std::slice::from_ref(&floor),
    ));
    sandbox.hide(sock.clone());
    let board = board.masked_by(sandbox);
    let mut c = board.confine();
    let hide = &c.mask.as_ref().expect("on by default, no setting").hide;
    assert!(hide.contains(&sock) && hide.contains(&floor), "{hide:?}");
    assert_eq!(c.umask, theseus_kernel::umask::operator());
    assert_eq!(c.memory_bytes, Some(3000 << 20));
    assert_eq!(c.cgroup, theseus_kernel::cgroup::ready_jobs().cloned());
    c.umask = Some(0o027);
    let script = format!(
        "if test -S {s}; then echo sock-seen; else echo sock-hidden; fi; \
         cat {f}/secret.txt 2>/dev/null; echo; echo \"[ls]$(ls -A {f})[/ls]\"; \
         echo \"umask $(umask)\"; grep 'Max data size' /proc/self/limits; \
         echo \"env $(env | cut -d= -f1 | grep -v '^PWD$\\|^SHLVL$\\|^_$' | sort | tr '\\n' ' ')\"; \
         grep '^0::' /proc/self/cgroup",
        s = sock.display(),
        f = floor.display()
    );
    let log = base.join("server.log");
    let (out, said) = run(&c, &script, &work, &log).await;
    assert!(out.contains("sock-hidden\n"), "{out}");
    assert!(!out.contains(CANARY), "the floor reads empty: {out}");
    assert!(out.contains("[ls][/ls]"), "the floor lists nothing: {out}");
    assert!(out.contains("umask 0027\n"), "{out}");
    let cap = (3000u64 << 20).to_string();
    let limit = out
        .lines()
        .find(|l| l.starts_with("Max data size"))
        .unwrap_or_default();
    assert_eq!(
        limit.split_whitespace().filter(|w| *w == cap).count(),
        2,
        "soft and hard: {out}"
    );
    assert!(
        out.contains("env PATH \n"),
        "the job environment only: {out}"
    );
    assert_eq!(said["mask"], true);
    assert_eq!(said["umask"], "0027");
    assert_eq!(said["memory_mb"], 3000);
    assert_eq!(said["memory_by"], "rlimit_data");
    assert_eq!(said["memory_max"], false);
    match theseus_kernel::cgroup::ready_jobs() {
        Some(jobs) => {
            let own = said["cgroup"].as_str().expect("its own cgroup");
            assert!(own.starts_with(&jobs.dir.display().to_string()), "{said}");
            let rel = own.trim_start_matches("/sys/fs/cgroup");
            assert!(out.contains(&format!("0::{rel}")), "{out}");
        }
        None => {
            // No delegated cgroup in a test process (`cargo test`, gate.sh): the start says so,
            // and memory.max is not set in any case (a thread root's children are threaded).
            assert!(said["cgroup"].is_null(), "{said}");
            let why = said["why"].as_str().unwrap();
            assert!(
                why.contains("not delegated") && why.contains("memory.max is not set"),
                "{why}"
            );
            eprintln!("skipped: the server's own cgroup (no delegated cgroup here): {why}");
        }
    }
    assert!(confine::line(&said).starts_with("light mask, umask 0027, 3000 MB per process"));
    // The same reads with no mask see the socket and the floor.
    let bare = Confine {
        umask: c.umask,
        ..Confine::default()
    };
    let (plain, said) = run(&bare, &script, &work, &log).await;
    assert!(
        plain.contains("sock-seen\n") && plain.contains(CANARY),
        "{plain}"
    );
    assert_eq!(said["mask"], false);
}

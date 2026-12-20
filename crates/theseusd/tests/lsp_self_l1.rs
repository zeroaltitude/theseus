//! A self task's tree's language server in L1 (issue 142, line 1), with the real `theseusd` in
//! its real `mcp-sandbox` role and L1 init, started by the board's own L1 path
//! (`theseus_core::lsp::self_build::spawn_l1`, which the daemon's spawn takes for a builder whose
//! command `[sandbox]` puts in L1), with a builder's view built here: the tree read-only under
//! overlays, the build folder its one read-write directory, the floor and the daemon's socket on
//! its hidden list. The "server" is a shell that reports what it sees on the pipe the board
//! reads. As the kernel's mask tests do, the same reads on the machine with no confinement see
//! the socket and the floor, so the test is not empty.
//!
//! As root, L1 refuses every start (theseus-pv6i): the start fails with that reason, and nothing
//! runs at L0. Run it as an ordinary user.

use std::path::{Path, PathBuf};
use std::time::Duration;

use theseus_kernel::job::L1;
use tokio::io::AsyncReadExt;

const CANARY: &str = "FLOOR-CANARY-9b3e";

fn root() -> bool {
    // SAFETY: no arguments.
    unsafe { libc::geteuid() == 0 }
}

/// What the probe prints, from the server's stdout, which the board reads.
async fn read_all(mut r: Box<dyn tokio::io::AsyncRead + Send + Unpin>) -> String {
    let mut out = String::new();
    tokio::time::timeout(Duration::from_secs(30), r.read_to_string(&mut out))
        .await
        .expect("the server ends")
        .unwrap();
    out
}

fn probe(sock: &Path, floor: &Path, build: &Path, tree: &Path) -> String {
    format!(
        "if test -S {s}; then echo sock-seen; else echo sock-hidden; fi; \
         cat {f}/secret.txt 2>/dev/null; echo; echo \"[ls]$(ls -A {f} 2>/dev/null)[/ls]\"; \
         echo built > {b}/out.txt && echo build-written; \
         echo changed > {t}/lib.rs 2>/dev/null; echo \"tree $(cat {t}/lib.rs)\"; \
         grep 'Max data size' /proc/self/limits; \
         echo \"env $(env | cut -d= -f1 | sort | tr '\\n' ' ')\"",
        s = sock.display(),
        f = floor.display(),
        b = build.display(),
        t = tree.display(),
    )
}

#[test]
fn a_self_trees_server_in_l1_cannot_see_the_socket_or_the_floor_and_writes_only_its_build_folder() {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().canonicalize().unwrap();
    let floor = base.join("state");
    std::fs::create_dir(&floor).unwrap();
    std::fs::write(floor.join("secret.txt"), CANARY).unwrap();
    let sock = base.join("daemon.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let tree = base.join("tree");
    std::fs::create_dir(&tree).unwrap();
    std::fs::write(tree.join("lib.rs"), "original\n").unwrap();
    let build = base.join("build");
    std::fs::create_dir(&build).unwrap();
    let view = L1 {
        workspace: vec![base.clone()],
        hidden: vec![floor.clone(), sock.clone()],
        rw: vec![build.clone()],
        ..Default::default()
    };
    let argv: Vec<String> = vec![
        "/bin/sh".into(),
        "-c".into(),
        probe(&sock, &floor, &build, &tree),
    ];
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_theseusd"));
    let log = base.join("server.log");
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let started = theseus_core::lsp::self_build::spawn_l1(
            &exe,
            view,
            &argv,
            env.clone(),
            &tree,
            &log,
            Some(3000 << 20),
        );
        if root() {
            let e = started.err().map(|e| e.to_string()).unwrap_or_default();
            let logged = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(
                e.contains("L1") || logged.contains("could not start in L1"),
                "as root nothing runs: {e} {logged}"
            );
            eprintln!("skipped: as root, L1 refuses every start");
            return;
        }
        let (s, said) = started.unwrap();
        let out = read_all(s.server.reader).await;
        let logged = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(out.contains("sock-hidden\n"), "{out}\n{logged}");
        assert!(!out.contains(CANARY), "the floor reads empty: {out}");
        assert!(out.contains("[ls][/ls]"), "the floor lists nothing: {out}");
        assert!(out.contains("build-written\n"), "{out}\n{logged}");
        assert_eq!(
            std::fs::read_to_string(build.join("out.txt")).unwrap(),
            "built\n",
            "the build folder is read-write, at its own path"
        );
        assert_eq!(
            std::fs::read_to_string(tree.join("lib.rs")).unwrap(),
            "original\n",
            "the tree is read-only: a write there is the overlay's scratch"
        );
        let cap = (3000u64 << 20).to_string();
        let limit = out
            .lines()
            .find(|l| l.starts_with("Max data size"))
            .unwrap_or_default();
        assert_eq!(
            limit.split_whitespace().filter(|w| *w == cap).count(),
            2,
            "the memory cap, soft and hard: {out}"
        );
        let env_line = out
            .lines()
            .find(|l| l.starts_with("env "))
            .unwrap_or_default();
        assert!(
            env_line.contains("PATH") && !env_line.contains("THESEUS"),
            "the job environment, and not the role's spec: {out}"
        );
        assert_eq!(said["class"], "l1");
        assert_eq!(said["self_tree"], true);
        assert_eq!(said["rw"][0], build.display().to_string());
        assert!(
            theseus_core::lsp::confine::line(&said).starts_with("in the builder's L1 view"),
            "{said}"
        );
        // The same reads with no confinement see the socket and the floor.
        let plain = theseus_core::lsp::confine::Confine::default();
        let (s, _) = theseus_core::lsp::confine::spawn(&argv, &tree, &env, &log, &plain).unwrap();
        let bare = read_all(s.server.reader).await;
        assert!(
            bare.contains("sock-seen\n") && bare.contains(CANARY),
            "{bare}"
        );
    });
}

//! A self task's own tree gets its language server inside the builder's own confinement (issue
//! 142, line 1; `lsp::self_build`), through the whole core: placed where the builder's own
//! `proc.run` of the server's command runs (here on the machine, `[sandbox]`'s default), judged
//! as that `proc.run` is, and nowhere looser. With no confinement to be had (no cgroup of its
//! own), or `[lsp] self_builds = false`, nothing starts and the edit's `meta.lsp` says why.

use super::*;
use std::time::Duration;

fn board(r: &Rig) -> Arc<crate::lsp::Board> {
    r.core.tools.lsp.clone().unwrap()
}

/// The fake as rust-analyzer: it reports its status, quiescent at once, as rust-analyzer does
/// once its workspace is loaded, is pulled, and checks after a save.
fn as_rust_analyzer(spawner: &InProcess) {
    *spawner.cfg.lock().unwrap() = Some(theseus_lsp::fake::Config {
        diagnostics: theseus_lsp::fake::Diagnostics::PullAndCheck,
        load_ms: 1,
        ..Default::default()
    });
}

fn errors_edit(file: &Path) -> Value {
    json!({"path": file, "old_string": "{ 1 }", "new_string": "{ 2 }\nERROR here"})
}

/// An edit in its own tree starts the tree's server where the builder's commands run, judged as
/// its `proc.run` is (which fails open for a self session, so the owner's `proc.run = approve`
/// does not hold it), and comes back with the new errors; health says where it runs.
#[tokio::test]
async fn a_self_tasks_edit_in_its_own_tree_comes_back_with_the_new_errors() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, spawner) = held_with(|cfg| {
        cfg.policy.tools.insert("proc.run".into(), Posture::Approve);
        cfg.lsp.edit_wait_ms = 10_000;
    });
    as_rust_analyzer(&spawner);
    let (sid, file, tree) = task(&r, "sails");
    let said = r.turn(&sid, "fs_edit", errors_edit(&file)).await;
    assert_eq!(asked(&r, &sid), None, "{said}");
    assert!(
        said.contains("Errors after this edit") && said.contains("planted error"),
        "{said}"
    );
    assert_eq!(spawner.count(), 1, "one server, for the tree");
    let (_, meta) = crate::tests_lsp_edits::result_of(&r.core, &sid, "c1");
    assert!(meta["lsp"]["not_started"].is_null(), "{meta}");
    let up = board(&r).up();
    assert_eq!(up.len(), 1);
    assert!(
        up[0].root().starts_with(&tree),
        "{}",
        up[0].root().display()
    );
    let health = board(&r).health();
    let line = health[0].confinement.clone().unwrap_or_default();
    assert!(
        line.contains("a self task's tree, confined as its builder's commands are"),
        "{line}"
    );
}

/// With no cgroup of its own to be had on the machine (no delegated cgroup, as in a test
/// process), the builder's commands' confinement cannot be met: no server starts, and the
/// edit's meta says why.
#[tokio::test]
async fn with_no_cgroup_of_its_own_no_server_starts_and_the_edit_says_why() {
    let (r, spawner) = held();
    let (sid, file, _) = task(&r, "sails");
    r.turn(&sid, "fs_edit", errors_edit(&file)).await;
    assert_eq!(spawner.count(), 0, "no server");
    let (text, meta) = crate::tests_lsp_edits::result_of(&r.core, &sid, "c1");
    assert!(!text.contains("Errors after this edit"), "{text}");
    assert_eq!(meta["lsp"]["not_started"], "self tree", "{meta}");
    let why = meta["lsp"]["why"][0].as_str().unwrap_or_default();
    assert!(
        why.starts_with("rust-analyzer on ") && why.contains("no cgroup of its own"),
        "{why}"
    );
}

/// `[lsp] self_builds = false`: exactly as before build 266, no server in a self tree, and the
/// edit's meta says the setting.
#[tokio::test]
async fn with_self_builds_off_no_server_starts_and_the_edit_says_why() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, spawner) = held_with(|cfg| {
        cfg.policy.tools.insert("proc.run".into(), Posture::Approve);
        cfg.lsp.self_builds = false;
    });
    let (sid, file, _) = task(&r, "sails");
    r.turn(&sid, "fs_edit", errors_edit(&file)).await;
    assert_eq!(asked(&r, &sid), None);
    assert!(changed(&file), "the edit ran");
    assert_eq!(spawner.count(), 0, "no server");
    let (_, meta) = crate::tests_lsp_edits::result_of(&r.core, &sid, "c1");
    assert_eq!(meta["lsp"]["not_started"], "self tree", "{meta}");
    let why = meta["lsp"]["why"][0].as_str().unwrap_or_default();
    assert!(why.ends_with("[lsp] self_builds is off"), "{why}");
}

/// `code.read` in its own tree starts the server in the builder's confinement too, where before
/// it was refused; with `self_builds` off it is refused with the setting named.
#[tokio::test]
async fn a_self_tasks_code_read_in_its_own_tree_starts_its_server_or_says_why_not() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, spawner) = held_with(|_| {});
    as_rust_analyzer(&spawner);
    let (sid, file, _) = task(&r, "sails");
    let said = r
        .turn(&sid, "code_read", json!({"path": file, "symbol": "wind"}))
        .await;
    assert!(!said.contains("no language server is started"), "{said}");
    assert_eq!(spawner.count(), 1, "{said}");
    let (r, spawner) = held_with(|cfg| cfg.lsp.self_builds = false);
    let (sid, file, _) = task(&r, "sails");
    let said = r
        .turn(&sid, "code_read", json!({"path": file, "symbol": "wind"}))
        .await;
    assert!(
        said.contains("own tree, where no language server is started")
            && said.contains("[lsp] self_builds is off"),
        "{said}"
    );
    assert_eq!(spawner.count(), 0);
}

const CANARY: &str = "FLOOR-CANARY-5d21";

/// A real child, started by the daemon's own spawn through the self-tree path (the board's
/// `ChildrenSpawn`, `self_build::spawn_placed`), for a builder whose command runs on the
/// machine: it cannot see the daemon's socket or the floor (the store), it has the build
/// folder's environment and the memory cap, and it runs in the tree. The "server" is a shell
/// that writes what it sees to its log and ends, so its start fails; the same reads with no
/// confinement see both, so the test is not empty.
#[tokio::test]
async fn a_real_child_through_the_self_tree_path_cannot_see_the_socket_or_the_floor() {
    crate::rsi::precheck::allow_without_cgroup();
    let f = crate::rsi::tests_tree::fixture();
    let state = f.place.state.clone();
    std::fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    let (store, sock) = (state.join("store"), state.join("test-daemon.sock"));
    let script = format!(
        "{{ if test -S {s}; then echo sock-seen; else echo sock-hidden; fi; \
         cat {f}/canary.txt 2>/dev/null; echo; echo \"[ls]$(ls -A {f} 2>/dev/null)[/ls]\"; \
         echo \"pwd $(pwd)\"; echo \"target $CARGO_TARGET_DIR\"; \
         grep 'Max data size' /proc/self/limits; echo probe-done; }} >&2",
        s = sock.display(),
        f = store.display(),
    );
    let r = rig_on(f, SelfMode::Act, None, |cfg| {
        cfg.lsp = toml::from_str("enabled = true\nmemory_mb = 3000\n").unwrap();
        let ra = crate::config::LspServerConfig {
            command: Some(vec!["/bin/sh".into(), "-c".into(), script.clone()]),
            ..Default::default()
        };
        cfg.lsp.servers.insert("rust-analyzer".into(), ra);
    });
    std::fs::write(store.join("canary.txt"), CANARY).unwrap();
    let _listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    r.core.tools.sandbox.hide(sock.clone());
    let (sid, file, tree) = task(&r, "sails");
    // An open tree (its `.git`) has a build folder, whose target the builder's commands get.
    std::fs::create_dir_all(tree.join(".git")).unwrap();
    r.turn(&sid, "fs_edit", edit(&file)).await;
    let logs = state.join("lsp");
    let mut out = String::new();
    for _ in 0..200 {
        out = std::fs::read_dir(&logs)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .collect();
        if out.contains("probe-done") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(out.contains("sock-hidden\n"), "{out}");
    assert!(!out.contains(CANARY), "the floor reads empty: {out}");
    assert!(out.contains("[ls][/ls]"), "the floor lists nothing: {out}");
    assert!(out.contains(&format!("pwd {}\n", tree.display())), "{out}");
    let folder = crate::rsi::own_tree::builder_path(&r.core.tools, &sid).expect("its folder");
    let target = crate::rsi::builder_dir::target_in(&folder);
    assert!(
        out.contains(&format!("target {}\n", target.display())),
        "the build folder's target: {out}"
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
    // The same reads with no confinement see the socket and the floor.
    let argv = vec!["/bin/sh".to_string(), "-c".to_string(), script];
    let env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
    let log = state.join("bare.log");
    let plain = crate::lsp::confine::Confine::default();
    let (s, _) = crate::lsp::confine::spawn(&argv, &tree, &env, &log, &plain).unwrap();
    drop(s);
    let mut bare = String::new();
    for _ in 0..200 {
        bare = std::fs::read_to_string(&log).unwrap_or_default();
        if bare.contains("probe-done") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        bare.contains("sock-seen\n") && bare.contains(CANARY),
        "{bare}"
    );
}

/// The ledger's rows of `kind`, waited for a moment: the board writes them off the workers.
async fn rows_of(r: &Rig, kind: &str) -> Vec<Value> {
    let read = || -> Vec<Value> {
        r.core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(100_000)
            .unwrap()
            .into_iter()
            .filter(|(_, row)| row.is_kind(kind))
            .map(|(_, row)| row.data)
            .collect()
    };
    for _ in 0..100 {
        if !read().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    read()
}

/// `[lsp] self_during_compile = false`, the default: a build `proc.run` of the same task stops
/// its tree's server first, with the plain line in its `lsp.stopped` row; a command that builds
/// nothing, and another task's build, leave it up; the next edit starts it again.
#[tokio::test]
async fn a_build_of_the_same_task_stops_its_server_first() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, spawner) = held();
    let (sid, file, tree) = task(&r, "sails");
    r.turn(&sid, "fs_edit", edit(&file)).await;
    assert_eq!(board(&r).up().len(), 1);
    r.turn(&sid, "proc_run", json!({"argv": ["ls"], "cwd": tree}))
        .await;
    assert_eq!(board(&r).up().len(), 1, "a command that builds nothing");
    let (other, _, other_tree) = task(&r, "tides");
    let build = |cwd: &Path| json!({"argv": ["cargo", "build", "--offline"], "cwd": cwd});
    r.turn(&other, "proc_run", build(&other_tree)).await;
    assert_eq!(board(&r).up().len(), 1, "another task's build");
    r.turn(&sid, "proc_run", build(&tree)).await;
    assert!(board(&r).up().is_empty(), "stopped for its own build");
    let rows = rows_of(&r, "lsp.stopped").await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["why"], "compile");
    let said = rows[0]["said"].as_str().unwrap_or_default();
    assert!(
        said.starts_with("rust-analyzer on ")
            && said.contains(
                "was stopped while this task's build runs ([lsp] self_during_compile = false)"
            ),
        "{said}"
    );
    r.turn(
        &sid,
        "fs_edit",
        json!({"path": file, "old_string": "{ 2 }", "new_string": "{ 3 }"}),
    )
    .await;
    assert_eq!(board(&r).up().len(), 1, "the next edit starts it again");
    assert_eq!(spawner.count(), 2);
}

/// `self_during_compile = true` keeps it up through the task's own build.
#[tokio::test]
async fn with_self_during_compile_on_a_build_leaves_the_server_up() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, _) = held_with(|cfg| {
        cfg.policy.tools.insert("proc.run".into(), Posture::Approve);
        cfg.lsp.self_during_compile = true;
    });
    let (sid, file, tree) = task(&r, "sails");
    r.turn(&sid, "fs_edit", edit(&file)).await;
    let build = json!({"argv": ["cargo", "build", "--offline"], "cwd": tree});
    r.turn(&sid, "proc_run", build).await;
    assert_eq!(board(&r).up().len(), 1);
}

/// When the task starts work (`backlog_run`'s `Core::lsp_self_warm`), its tree's server starts in
/// the background through the same path, so the first edit is not cold; with `self_builds` off,
/// none does.
#[tokio::test]
async fn a_self_tasks_server_starts_when_it_starts_work() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, spawner) = held();
    let (sid, _, tree) = task(&r, "sails");
    r.core.lsp_self_warm(&sid);
    for _ in 0..100 {
        if !board(&r).up().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let up = board(&r).up();
    assert_eq!(up.len(), 1, "started at the task's start");
    assert!(up[0].root().starts_with(&tree));
    assert_eq!(spawner.count(), 1);
    let health = board(&r).health();
    assert!(
        health[0]
            .confinement
            .as_deref()
            .is_some_and(|l| l.contains("a self task's tree")),
        "{health:?}"
    );
    let (r, spawner) = held_with(|cfg| cfg.lsp.self_builds = false);
    let (sid, _, _) = task(&r, "sails");
    r.core.lsp_self_warm(&sid);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(spawner.count(), 0);
}

/// A root above the task's own tree (here a Cargo workspace at the trees' root) would serve
/// other trees from this task's start: no server starts there, and the edit says why.
#[tokio::test]
async fn a_root_above_the_tasks_own_tree_starts_nothing() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, spawner) = held();
    let (sid, file, tree) = task(&r, "sails");
    let trees = tree.parent().unwrap();
    std::fs::write(trees.join("Cargo.toml"), "[workspace]\n").unwrap();
    r.turn(&sid, "fs_edit", edit(&file)).await;
    assert_eq!(spawner.count(), 0);
    let (_, meta) = crate::tests_lsp_edits::result_of(&r.core, &sid, "c1");
    let why = meta["lsp"]["why"][0].as_str().unwrap_or_default();
    assert!(why.contains("is outside this task's tree"), "{meta}");
}

/// An `lsp.*` call in a self session's own tree starts its server inside the builder's
/// confinement too, never under the board's own L0 one; with no confinement to be had, it is
/// refused with the reason and nothing starts.
#[tokio::test]
async fn an_lsp_call_in_its_own_tree_starts_its_server_only_in_the_builders_confinement() {
    let (r, spawner) = held_with(|_| {});
    as_rust_analyzer(&spawner);
    let (sid, file, _) = task(&r, "sails");
    let hover = json!({"path": file, "line": 1, "symbol": "wind"});
    let said = r.turn(&sid, "lsp_hover", hover.clone()).await;
    assert!(
        said.contains("own tree, where no language server is started")
            && said.contains("no cgroup of its own"),
        "{said}"
    );
    assert_eq!(
        spawner.count(),
        0,
        "no server under the board's confinement"
    );
    crate::rsi::precheck::allow_without_cgroup();
    let said = r.turn(&sid, "lsp_hover", hover).await;
    assert_eq!(spawner.count(), 1, "{said}");
    let line = board(&r).health()[0]
        .confinement
        .clone()
        .unwrap_or_default();
    assert!(line.contains("a self task's tree"), "{line}");
}

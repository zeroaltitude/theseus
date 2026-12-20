//! Review r2's three findings on a self tree's server (issue 142), through the whole core: a stop
//! on the machine leaves nothing behind (finding 1); the server on the machine is a run of the
//! loop's own, marked, watched and told as the builder's own `proc.run` is (finding 2); and a self
//! tree is served only by a server started in its builder's confinement (finding 3).

use super::*;
use std::time::Duration;

use crate::lsp::{self_build, Spawn, Spawned};

fn board(r: &Rig) -> Arc<crate::lsp::Board> {
    r.core.tools.lsp.clone().unwrap()
}

/// The fake as rust-analyzer: quiescent at once, pulled, checked after a save.
fn as_rust_analyzer(spawner: &InProcess) {
    *spawner.cfg.lock().unwrap() = Some(theseus_lsp::fake::Config {
        diagnostics: theseus_lsp::fake::Diagnostics::PullAndCheck,
        load_ms: 1,
        ..Default::default()
    });
}

fn errors_edit(file: &Path, from: &str, to: &str) -> Value {
    json!({"path": file, "old_string": from, "new_string": format!("{to}\nERROR here")})
}

/// The daemon's own spawn of a self tree's server (`self_build::spawn_placed`, `ChildrenSpawn`'s),
/// a real process in the builder's confinement, whose protocol is the fake's: the board talks to
/// the fake, and stops, signals and ends the real process and its cgroup.
struct Real {
    fake: Arc<InProcess>,
}

impl Spawn for Real {
    fn spawn(
        &self,
        argv: &[String],
        cwd: &Path,
        env: &[(String, String)],
        log: &Path,
    ) -> std::io::Result<Spawned> {
        self.fake.spawn(argv, cwd, env, log)
    }

    fn spawn_placed(
        &self,
        p: &self_build::Placed,
        argv: &[String],
        cwd: &Path,
        log: &Path,
    ) -> std::io::Result<(Spawned, Value)> {
        let (real, said) = self_build::spawn_placed(p, argv, cwd, log)?;
        let fake = self.fake.spawn(argv, cwd, &p.env, log)?;
        let server = theseus_lsp::Server {
            reader: fake.server.reader,
            writer: fake.server.writer,
            kill: real.server.kill,
            pid: real.pid,
        };
        Ok((
            Spawned {
                server,
                pid: real.pid,
                term: real.term,
                end: real.end,
            },
            said,
        ))
    }

    fn installed(&self, _program: &str, _path: Option<&str>) -> bool {
        true
    }
}

/// The real process: its environment and its leader's pid to its log, a grandchild in a session
/// of its own (as a build script's `setsid` or a double fork leaves), then it waits.
const PROBE: &str = "{ echo env-start; env; echo env-end; \
     setsid sh -c 'echo \"grandchild $$\"; exec sleep 300' & echo \"leader $$\"; } >&2; \
     sleep 0.2; exec sleep 300";

/// A core whose self tree's rust-analyzer is the real probe behind the fake (`Real`), with
/// `proc.run = approve` (a self session fails open past it, to a notice).
fn real_rig() -> (Rig, Arc<InProcess>) {
    let (r, fake) = held_with(|cfg| {
        cfg.policy.tools.insert("proc.run".into(), Posture::Approve);
        cfg.lsp.edit_wait_ms = 10_000;
        let ra = cfg.lsp.servers.entry("rust-analyzer".into()).or_default();
        ra.command = Some(vec!["/bin/sh".into(), "-c".into(), PROBE.into()]);
    });
    as_rust_analyzer(&fake);
    board(&r).set_spawner(Arc::new(Real { fake: fake.clone() }));
    (r, fake)
}

/// The ledger's rows of `kind` that `keep` keeps, once `enough` of them are there or two seconds
/// have passed: the board and the watch write them off the workers.
async fn rows(r: &Rig, kind: &str, keep: impl Fn(&Value) -> bool, enough: usize) -> Vec<Value> {
    let read = || -> Vec<Value> {
        r.core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(100_000)
            .unwrap()
            .into_iter()
            .filter(|(_, row)| row.is_kind(kind))
            .map(|(_, row)| row.data)
            .filter(|d| keep(d))
            .collect()
    };
    for _ in 0..100 {
        if read().len() >= enough {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    read()
}

/// The last start's row: its log and its own cgroup.
async fn last_started(r: &Rig, n: usize) -> Value {
    let started = rows(r, "lsp.started", |_| true, n).await;
    assert_eq!(started.len(), n, "{started:?}");
    started.last().cloned().unwrap()
}

/// The probe's `what <pid>` lines in `log`, once `n` are there (up to five seconds).
async fn pids(log: &Path, what: &str, n: usize) -> Vec<u32> {
    let read = || -> Vec<u32> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.strip_prefix(&format!("{what} "))?.trim().parse().ok())
            .collect()
    };
    for _ in 0..250 {
        if read().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    read()
}

/// Running: neither gone nor a zombie waiting on its new parent's reap.
fn running(pid: u32) -> bool {
    theseus_kernel::tree::stat(pid).is_some_and(|s| !matches!(s.state, 'Z' | 'X'))
}

/// Up to five seconds for `pid` to stop running and `cgroup` to be removed: whether both came.
async fn left_nothing(pid: u32, cgroup: &Path) -> bool {
    for _ in 0..250 {
        if !running(pid) && !cgroup.exists() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

/// This test process's own cgroup readied as a daemon readies its delegated one, or why it
/// cannot be (a shell, an unprivileged runner): as `machine_run`'s test of the same does. Each
/// test is a process of its own under nextest, so it reaches no other test.
fn delegated() -> Result<(), String> {
    let dir = theseus_kernel::cgroup::own().map_err(|e| e.to_string())?;
    let jobs = theseus_kernel::cgroup::Jobs {
        dir,
        pids_max: 4096,
    };
    theseus_kernel::cgroup::ready(jobs).map_err(|e| e.to_string())
}

/// Review r2, finding 1: a self tree's server on the machine is in a cgroup of its own, and
/// every stop of it (the board's stop, its leader's death, as at its memory cap, the daemon's
/// stop of the board) kills what that cgroup holds, a grandchild in a session of its own too,
/// and removes the cgroup. Where this test process's cgroup cannot be delegated, the rule the
/// daemon holds is what is shown: with no cgroup of its own nothing starts, and the edit says why.
#[tokio::test]
async fn a_stop_of_a_self_trees_server_on_the_machine_leaves_nothing_behind() {
    let ready = delegated();
    let (r, fake) = real_rig();
    let (sid, file, _) = task(&r, "sails");
    if let Err(why) = ready {
        r.turn(&sid, "fs_edit", errors_edit(&file, "{ 1 }", "{ 2 }"))
            .await;
        assert_eq!(fake.count(), 0, "no cgroup of its own, no server");
        let (_, meta) = crate::tests_lsp_edits::result_of(&r.core, &sid, "c1");
        let said = meta["lsp"]["why"][0].as_str().unwrap_or_default();
        assert!(said.contains("no cgroup of its own"), "{meta}");
        eprintln!("skipped: this process's cgroup is not delegated to it ({why})");
        return;
    }
    let steps = [("{ 1 }", "{ 2 }"), ("{ 2 }", "{ 3 }"), ("{ 3 }", "{ 4 }")];
    for (n, (from, to)) in steps.into_iter().enumerate() {
        r.turn(&sid, "fs_edit", errors_edit(&file, from, to)).await;
        let up = board(&r).up();
        assert_eq!(up.len(), 1, "start {n}");
        let row = last_started(&r, n + 1).await;
        let cgroup = PathBuf::from(row["confined"]["cgroup"].as_str().expect("its own cgroup"));
        assert!(cgroup.is_dir(), "{row}");
        let log = PathBuf::from(row["log"].as_str().unwrap());
        let grandchild = *pids(&log, "grandchild", n + 1)
            .await
            .last()
            .expect("a grandchild");
        assert!(
            running(grandchild),
            "start {n}: the grandchild {grandchild} runs"
        );
        match n {
            0 => board(&r).stop_live(&up[0], "idle").await,
            1 => {
                // Its leader dies (as at its own memory cap): the wait that reaps it ends the rest.
                let leader = up[0].pid.expect("a real leader");
                // SAFETY: kill(2) of this test's own server's leader.
                unsafe { libc::kill(leader as libc::pid_t, libc::SIGKILL) };
                assert!(
                    left_nothing(grandchild, &cgroup).await,
                    "after its leader's death"
                );
                board(&r).stop_live(&up[0], "idle").await;
            }
            _ => board(&r).stop_all(),
        }
        assert!(
            left_nothing(grandchild, &cgroup).await,
            "stop {n}: the grandchild {grandchild} or the cgroup {} outlived it",
            cgroup.display()
        );
    }
}

/// Review r2, finding 2: a self tree's server on the machine is a run of the loop's own, as the
/// builder's own `proc.run` there is: its processes carry the watch's mark, and the watch has its
/// run from its start until it has ended, with its row.
#[tokio::test]
async fn a_self_trees_server_on_the_machine_is_marked_and_watched_from_start_to_stop() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, _) = real_rig();
    let (sid, file, tree) = task(&r, "sails");
    let watch = r.core.tools.self_pr.watch.clone();
    assert_eq!(watch.live(), 0);
    r.turn(&sid, "fs_edit", errors_edit(&file, "{ 1 }", "{ 2 }"))
        .await;
    let up = board(&r).up();
    assert_eq!(up.len(), 1);
    assert_eq!(watch.live(), 1, "a run begun at its start");
    let row = last_started(&r, 1).await;
    let log = PathBuf::from(row["log"].as_str().unwrap());
    assert_eq!(pids(&log, "leader", 1).await.len(), 1, "the probe ran");
    let text = std::fs::read_to_string(&log).unwrap();
    let mark = format!(
        "{}={}-",
        theseus_kernel::machine_run::MARK,
        self_build::WATCH_KIND.replace(' ', "-")
    );
    assert!(
        text.contains(&mark),
        "its environment carries the mark: {text}"
    );
    board(&r).stop_live(&up[0], "idle").await;
    for _ in 0..250 {
        if watch.live() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(watch.live(), 0, "its run ended once it had");
    let ours = |d: &Value| d["kind"] == self_build::WATCH_KIND;
    let mut ran = rows(&r, "self.run", ours, 1).await;
    if ran.is_empty() {
        // A watch with no core keeps its rows itself.
        ran = watch
            .kept()
            .rows
            .iter()
            .map(|row| json!({"kind": row.kind, "tree": row.tree}))
            .filter(ours)
            .collect();
    }
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0]["tree"], tree.display().to_string(), "{ran:?}");
}

/// Review r2, finding 2: under the owner's `proc.run = approve` a self session's start fails
/// open to a notice, as its own `proc.run` of the command does; the start posts it (a
/// `tool.notified` row naming the server), once for the tree and server: the restart after its
/// compile stop does not post it again.
#[tokio::test]
async fn a_self_trees_server_start_is_told_once_as_its_proc_run_would_be() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, spawner) = held();
    let (sid, file, tree) = task(&r, "sails");
    let ours = |d: &Value| {
        d["summary"]
            .as_str()
            .is_some_and(|s| s.starts_with("start rust-analyzer on "))
    };
    r.turn(&sid, "fs_edit", edit(&file)).await;
    assert_eq!(spawner.count(), 1);
    let told = rows(&r, "tool.notified", ours, 1).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["session_id"], sid.as_str());
    assert_eq!(
        told[0]["setting"], "self-improvement fails open",
        "{}",
        told[0]
    );
    assert_eq!(told[0]["tool"], "proc.run");
    let build = json!({"argv": ["cargo", "build", "--offline"], "cwd": tree});
    r.turn(&sid, "proc_run", build).await;
    assert!(board(&r).up().is_empty(), "stopped for its build");
    let again = json!({"path": file, "old_string": "{ 2 }", "new_string": "{ 3 }"});
    r.turn(&sid, "fs_edit", again).await;
    assert_eq!(spawner.count(), 2, "started again");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        rows(&r, "tool.notified", ours, 2).await.len(),
        1,
        "told once"
    );
}

/// Review r2, finding 3: a server for a root in a self task's tree that any other session would
/// start under the board's own confinement is refused, as a warm start there is; and one up
/// there not started in the tree's builder's confinement is not reused by the self session's
/// edit or `code.read`: each stops it, with its line, and starts the confined one, on which the
/// edit's errors come back.
#[tokio::test]
async fn a_self_tree_is_served_only_by_a_server_started_in_its_builders_confinement() {
    crate::rsi::precheck::allow_without_cgroup();
    let (r, spawner) = held_with(|cfg| cfg.lsp.edit_wait_ms = 10_000);
    as_rust_analyzer(&spawner);
    let (sid, file, tree) = task(&r, "sails");
    let b = board(&r);
    let (spec, root) = b.server_for(&file).unwrap();
    let why = b.live(&spec, &root).await.err().unwrap_or_default();
    assert!(why.contains("inside the self loop's directory"), "{why}");
    let inner = b
        .live(&spec, &tree.join("src"))
        .await
        .err()
        .unwrap_or_default();
    assert!(
        inner.contains("inside the self loop's directory"),
        "{inner}"
    );
    assert_eq!(
        spawner.count(),
        0,
        "no server under the board's confinement"
    );
    let unconfined = b.start_unplaced(&spec, &root).await.unwrap();
    assert_eq!(spawner.count(), 1);
    let said = r
        .turn(&sid, "fs_edit", errors_edit(&file, "{ 1 }", "{ 2 }"))
        .await;
    assert_eq!(spawner.count(), 2, "the confined one started: {said}");
    assert!(
        said.contains("Errors after this edit") && said.contains("planted error"),
        "{said}"
    );
    let up = b.up();
    assert_eq!(up.len(), 1);
    assert!(!Arc::ptr_eq(&up[0], &unconfined), "not reused");
    let line = b.health()[0].confinement.clone().unwrap_or_default();
    assert!(line.contains("a self task's tree"), "{line}");
    let stopped = rows(&r, "lsp.stopped", |d| d["why"] == "self tree", 1).await;
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    // The same through `code.read` (its own tree's server, `live_self`).
    b.stop_live(&up[0], "idle").await;
    b.start_unplaced(&spec, &root).await.unwrap();
    let said = r
        .turn(&sid, "code_read", json!({"path": file, "symbol": "wind"}))
        .await;
    assert_eq!(spawner.count(), 4, "{said}");
    let line = b.health()[0].confinement.clone().unwrap_or_default();
    assert!(line.contains("a self task's tree"), "{line}");
}

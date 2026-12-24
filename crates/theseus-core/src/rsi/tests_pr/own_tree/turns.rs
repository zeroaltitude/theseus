//! A self session's own command takes its turn with the loop's other compiles (issue 171).

use theseus_kernel::Spool;

use super::builder_folder::{item, rig, Kept};
use super::*;

/// While a gate compiles, a builder's `cargo test` is not started. When the gate is done it starts with the whole of the
/// time it was given, and says what it waited for. A command that compiles nothing waits for nobody, and nor does a build
/// of another principal's.
#[tokio::test]
async fn a_builders_test_waits_for_the_gate_and_keeps_its_own_time() {
    let kept = Arc::new(Kept::default());
    let r = rig(&kept);
    let (sid, t) = item(&r, "sails");
    let turns = r.core.tools.self_pr.turns.clone();
    turns.set_memory(15);
    let gate = turns.line_up("the gate of self/tides", None);
    gate.start().unwrap();
    let started = || kept.args.lock().unwrap().len();

    let plain = json!({"argv": ["echo", "sails"], "cwd": t.dir});
    r.turn(&sid, "proc_run", plain).await;
    assert_eq!(started(), 1, "no build");
    let operator = r.session("operator");
    let work = r._work.path().canonicalize().unwrap();
    let build = |cwd: &Path| json!({"argv": ["cargo", "test"], "cwd": cwd, "timeout_secs": 77});
    r.turn(&operator, "proc_run", build(&work)).await;
    assert_eq!(started(), 2, "the owner's work goes first");

    let waits = async {
        while !turns.now().iter().any(|c| c.waits) {
            tokio::task::yield_now().await;
        }
        assert_eq!(started(), 2, "it waits, and no job of it is there");
        drop(gate);
    };
    let (said, ()) = tokio::join!(r.turn(&sid, "proc_run", build(&t.dir)), waits);
    assert!(
        said.contains("for its turn to compile") && said.contains("the gate of self/tides"),
        "{said}"
    );
    let args = kept.args.lock().unwrap()[2].clone();
    assert_eq!(args.deadline_ms, 77_000, "its own time, whole");
    let a = r.core.kernel.action(&args.correlation_id).unwrap().unwrap();
    let longest = crate::rsi::turns::LONGEST.as_millis() as u64;
    assert!(
        a.deadline_at_ms >= a.planned_at_ms + 77_000 + longest,
        "the call is not overdue while it waits"
    );
}

/// A build that ran on over a restart holds its place in the new daemon's book.
#[tokio::test]
async fn a_build_from_before_a_restart_is_in_the_book() {
    let d = tempfile::tempdir().unwrap();
    let spool = Spool::open(d.path()).unwrap();
    let old = crate::peer::Standin::start("act_old");
    spool.write_pid("act_old", old.wrapper).unwrap();
    spool
        .write_argv("act_old", &["cargo".into(), "test".into()])
        .unwrap();
    let plain = crate::peer::Standin::start("act_plain");
    spool.write_pid("act_plain", plain.wrapper).unwrap();
    spool.write_argv("act_plain", &["ls".into()]).unwrap();
    let turns = Arc::new(crate::rsi::turns::Turns::default());
    turns.set_memory(15);
    turns.adopt(&spool);
    let gate = turns.line_up("the gate of self/tides", None);
    assert_eq!(gate.start(), Err("`cargo test`".into()));
    drop(old);
    while gate.start().is_err() {
        tokio::task::yield_now().await;
    }
}

//! Theseus's own heavy compiles take turns (issue 171). The compilers here are stand-ins that take a while and nothing
//! else, and the memory is a test's own number.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::rsi::launch::{Job, Launcher};
use crate::rsi::tree::{Place, Stop, Tree};

fn small() -> Arc<Turns> {
    let t = Arc::new(Turns::default());
    t.set_memory(15);
    t
}

#[test]
fn one_runs_and_the_next_is_the_one_that_came_first() {
    let t = small();
    let gate = t.line_up("the gate of self/a", None);
    let test = t.line_up("`cargo test`", Some("ses_b"));
    let later = t.line_up("the planted revert of self/c", None);
    assert_eq!(gate.start(), Ok(()));
    assert_eq!(test.start(), Err("the gate of self/a".into()));
    assert_eq!(
        later.start(),
        Err("the gate of self/a, then `cargo test`".into())
    );
    let now: Vec<(String, bool)> = t.now().into_iter().map(|c| (c.what, c.waits)).collect();
    assert_eq!(
        now,
        [
            ("the gate of self/a".into(), false),
            ("`cargo test`".into(), true),
            ("the planted revert of self/c".into(), true)
        ]
    );
    drop(gate);
    assert_eq!(later.start(), Err("`cargo test`".into()), "not its turn");
    assert_eq!(test.start(), Ok(()));
    // One that stops waiting is out of the line.
    let last = t.line_up("the install build of self/d", None);
    drop(later);
    drop(test);
    assert_eq!(last.start(), Ok(()));
}

#[test]
fn another_starts_beside_it_only_with_memory_for_all_of_them() {
    let t = small();
    let a = t.line_up("a", None);
    let b = t.line_up("b", None);
    let c = t.line_up("c", None);
    a.start().unwrap();
    t.set_memory(2 * HEAVY_GB - 1);
    assert_eq!(b.start(), Err("a".into()));
    t.set_memory(2 * HEAVY_GB);
    assert_eq!(b.start(), Ok(()));
    assert_eq!(c.start(), Err("a and b".into()), "for three, not for two");
    t.set_memory(3 * HEAVY_GB);
    assert_eq!(c.start(), Ok(()));
    // With nothing else of Theseus's running one starts whatever the memory is: it would wait for nobody.
    let t = small();
    t.set_memory(0);
    assert_eq!(t.line_up("a", None).start(), Ok(()));
}

/// Jobs that are no compiles can hold the memory all jobs may have (build 313): the first compile waits for room among
/// them and says for what, but not for ever, and a bound too small for a heavy compile asks for half of itself. Beside
/// another compile the room for all of them is asked for, as ever.
#[tokio::test(start_paused = true)]
async fn the_first_waits_for_room_among_the_other_jobs_and_not_for_ever() {
    let t = small();
    t.set_group(HEAVY_GB - 1, 98);
    let a = t.line_up("a", None);
    assert_eq!(a.start(), Err(HELD.into()));
    t.set_group(HEAVY_GB, 98);
    assert_eq!(a.start(), Ok(()));
    drop(a);

    t.set_group(0, 98);
    let b = t.line_up("b", None);
    assert_eq!(b.start(), Err(HELD.into()));
    tokio::time::advance(FOR_ROOM).await;
    assert_eq!(b.start(), Ok(()), "the memory may be held for good");
    drop(b);

    t.set_group(5, 10);
    assert_eq!(
        t.line_up("c", None).start(),
        Ok(()),
        "half of a small bound"
    );
}

#[test]
fn the_owners_build_waits_for_nobody_and_the_loops_waits_for_it() {
    let t = small();
    let gate = t.line_up("the gate of self/a", None);
    gate.start().unwrap();
    let his = t.at_once("`cargo build`");
    let next = t.line_up("`cargo test`", Some("ses_b"));
    drop(gate);
    assert_eq!(next.start(), Err("`cargo build`".into()));
    drop(his);
    assert_eq!(next.start(), Ok(()));
}

#[tokio::test(start_paused = true)]
async fn a_wait_says_what_it_waited_for_and_is_no_time_of_the_sessions() {
    let t = small();
    let gate = t.line_up("the gate of self/a", None);
    gate.start().unwrap();
    let mine = t.line_up("`cargo test`", Some("ses_b"));
    let freed = async {
        tokio::time::sleep(Duration::from_secs(1200)).await;
        assert!(t.waited("ses_b") >= Duration::from_secs(1200), "as it goes");
        drop(gate);
    };
    let (came, ()) = tokio::join!(mine.wait(|| None), freed);
    let line = came.unwrap().unwrap();
    assert!(
        line.contains("waited 120") && line.contains("the gate of self/a"),
        "{line}"
    );
    let waited = t.waited("ses_b");
    assert!(waited >= Duration::from_secs(1200) && waited < Duration::from_secs(1210));
    // While it runs, its time is its own.
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(t.waited("ses_b"), waited);
    assert_eq!(t.waited("ses_c"), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn a_command_is_answered_after_the_longest_wait_and_ends_early_when_told() {
    let t = small();
    let gate = t.line_up("the gate of self/a", None);
    gate.start().unwrap();
    let mine = t.line_up("`cargo test`", Some("ses_b"));
    let why = mine.wait(|| None).await.unwrap_err();
    assert!(
        why.starts_with("Not started: after 120 minutes") && why.contains("the gate of self/a"),
        "{why}"
    );
    assert!(t.waited("ses_b") >= LONGEST);
    let told = mine.wait(|| Some("a message".into())).await;
    assert_eq!(told, Err("a message".into()));
}

/// A program named `name` that does nothing for a while: the kernel knows a script by its own name.
fn stand_in(dir: &Path, name: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let at = dir.join(name);
    std::fs::write(&at, "#!/bin/sh\nsleep 300\n:\n").unwrap();
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    at
}

/// A wrapper (a stand-in, as `crate::peer::Standin`) whose command left `program` running under it.
struct Left {
    dir: tempfile::TempDir,
    wrapper: std::process::Child,
}

impl Left {
    fn running(program: &str) -> Self {
        use std::os::unix::process::CommandExt;
        let dir = tempfile::tempdir().unwrap();
        stand_in(dir.path(), program);
        let wrapper = std::process::Command::new("flock")
            .current_dir(dir.path())
            .args([theseus_kernel::job::WRAPPER_MODE, "sh", "-c"])
            .arg(format!("./{program} & echo > up; wait"))
            .args(["--correlation-id", "act_1"])
            .process_group(0)
            .spawn()
            .unwrap();
        while !dir.path().join("up").exists()
            || !tree::descendants(wrapper.id())
                .iter()
                .any(|p| comm(p.pid).trim() == program)
        {
            std::thread::yield_now();
        }
        Self { dir, wrapper }
    }

    fn end(&mut self) {
        let group = format!("-{}", self.wrapper.id());
        let kill = std::process::Command::new("kill")
            .args(["-9", "--", &group])
            .status();
        assert!(kill.unwrap().success());
        self.wrapper.wait().unwrap();
    }
}

/// A job holds its place while its command runs, and after its report while a compiler it left still works. A program that
/// is none does not.
#[test]
fn a_job_holds_its_place_while_it_compiles_and_not_for_what_it_leaves_running() {
    for (program, compiles) in [("rustc", true), ("harbourd", false)] {
        let mut left = Left::running(program);
        let spool = Spool::open(&left.dir.path().join("spool")).unwrap();
        let pid = left.wrapper.id();
        spool.write_pid("act_1", pid).unwrap();
        let t = small();
        let job = t.line_up("`cargo build`", Some("ses_b"));
        job.start().unwrap();
        job.is_job(pid, "act_1", &spool);
        let next = t.line_up("the gate of self/a", None);
        assert!(next.start().is_err(), "{program}: its command runs");
        // It has reported: its wrapper stays for what the command left.
        spool.remove_pid(&"act_1".to_string());
        assert_eq!(next.start().is_err(), compiles, "{program}");
        left.end();
        assert_eq!(next.start(), Ok(()), "{program}: all of it is gone");
    }
}

/// A gate that a killed daemon left behind holds one place from its first compiler to its last, and between them. One of a
/// daemon that lives is that one's.
#[test]
fn a_gate_that_a_killed_daemon_left_holds_its_place_to_its_end() {
    let d = tempfile::tempdir().unwrap();
    let wait = |f: &str| format!("while [ ! -e {f} ]; do sleep 0.02; done; rm {f}\n");
    let script = |name: &str, text: String| {
        let at = stand_in(d.path(), name);
        std::fs::write(at, format!("#!/bin/sh\n{text}:\n")).unwrap();
    };
    script("rustc", wait("compiled"));
    script("gate", format!("./rustc\n{}./rustc\n", wait("checked")));
    let start = |mark: &str| {
        std::process::Command::new("./gate")
            .current_dir(d.path())
            .env(theseus_kernel::machine_run::MARK, mark)
            .spawn()
            .unwrap()
    };
    let compiles = |pid: u32| {
        let all = tree::descendants(pid);
        all.iter().any(|p| comm(p.pid).trim() == "rustc")
    };
    let until = |f: &dyn Fn() -> bool| {
        while !f() {
            std::thread::yield_now();
        }
    };
    let mut gone = std::process::Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    let left = format!("gate-{}-1798000000000-0", gone.id());
    let mut old = start(&left);
    until(&|| compiles(old.id()));
    let t = small();
    t.find();
    let held = || t.now().iter().filter(|c| c.what.contains(&left)).count();
    assert_eq!(held(), 1, "once, whatever it has started");
    std::fs::write(d.path().join("compiled"), "").unwrap();
    until(&|| !compiles(old.id()));
    assert_eq!(held(), 1, "between two of its compiles");
    std::fs::write(d.path().join("checked"), "").unwrap();
    until(&|| compiles(old.id()));
    assert_eq!(held(), 1);
    std::fs::write(d.path().join("compiled"), "").unwrap();
    old.wait().unwrap();
    assert_eq!(held(), 0);

    let own = crate::rsi::watch::mark("gate");
    let mut mine = start(&own);
    until(&|| compiles(mine.id()));
    t.find();
    assert!(!t.now().iter().any(|c| c.what.contains(&own)));
    std::fs::write(d.path().join("checked"), "").unwrap();
    std::fs::write(d.path().join("compiled"), "").unwrap();
    until(&|| !d.path().join("compiled").exists());
    std::fs::write(d.path().join("compiled"), "").unwrap();
    mine.wait().unwrap();
}

/// What the owner asked for himself is the next, and still not beside another.
#[test]
fn what_he_asked_for_goes_first_in_line() {
    let t = small();
    let gate = t.line_up("the gate of self/a", None);
    gate.start().unwrap();
    let test = t.line_up("`cargo test`", Some("ses_b"));
    let revert = t.line_up("the merge gate of the revert", None);
    revert.goes_first();
    assert_eq!(revert.start(), Err("the gate of self/a".into()));
    drop(gate);
    assert!(test.start().is_err());
    assert_eq!(revert.start(), Ok(()));
}

struct Rig {
    _d: tempfile::TempDir,
    place: Place,
    tree: Tree,
}

fn rig(stop: Option<Stop>) -> Rig {
    let d = tempfile::tempdir().unwrap();
    let root: PathBuf = d.path().canonicalize().unwrap();
    let tree = Tree {
        slug: "t".into(),
        branch: "self/t".into(),
        dir: root.join("tree"),
        target: root.join("target"),
    };
    std::fs::create_dir_all(&tree.dir).unwrap();
    std::fs::create_dir_all(&tree.target).unwrap();
    let place = Place {
        repo: root.join("repo"),
        state: root.join("state"),
        env: vec![],
        launcher: None,
        notify: None,
        stop,
        owner: None,
    };
    Rig { _d: d, place, tree }
}

fn job<'a>(tree: &'a Tree, script: &str, log: &'a Path) -> Job<'a> {
    Job {
        kind: "gate",
        tree,
        argv: ["sh", "-c", script].map(Into::into).to_vec(),
        env: vec![],
        log,
        limit: Duration::from_secs(60),
    }
}

/// Four runs of the loop's launcher at once, each a compiler that finds out whether another is at work beside it.
#[test]
fn the_launchers_runs_never_compile_side_by_side() {
    const COMPILER: &str = "mkdir at-work || exit 7; sleep 0.05; rmdir at-work";
    let (r, turns) = (rig(None), small());
    std::thread::scope(|s| {
        let runs: Vec<_> = (0..4)
            .map(|i| {
                let (r, l) = (&r, Launcher::new().in_turn(turns.clone()));
                s.spawn(move || {
                    let log = r.tree.target.join(format!("{i}.log"));
                    l.run_blocking(&r.place, &job(&r.tree, COMPILER, &log))
                })
            })
            .collect();
        for run in runs {
            assert_eq!(run.join().unwrap().unwrap(), Some(0));
        }
    });
    assert!(turns.now().is_empty(), "each gave its place back");
}

/// The owner's stop ends a run's wait for its turn: nothing of it starts.
#[test]
fn a_stop_ends_a_runs_wait() {
    static STOPPED: AtomicBool = AtomicBool::new(false);
    let stop = Stop::new(|| STOPPED.load(Ordering::SeqCst).then(|| "halted".to_string()));
    let (r, turns) = (rig(Some(stop)), small());
    let other = turns.line_up("`cargo test`", Some("ses_b"));
    other.start().unwrap();
    STOPPED.store(true, Ordering::SeqCst);
    let log = r.tree.target.join("log");
    let run = Launcher::new()
        .in_turn(turns.clone())
        .run_blocking(&r.place, &job(&r.tree, "touch ran", &log));
    assert_eq!(run.unwrap_err().to_string(), "halted");
    assert!(!r.tree.dir.join("ran").exists());
    assert_eq!(turns.now().len(), 1);
}

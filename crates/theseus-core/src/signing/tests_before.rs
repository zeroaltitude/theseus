//! What a look through `/proc` says of a job of before, with each read that a test cannot bring about stood in for:
//! refused, failed, empty or cut short, none of them is an exit. The whole path, a real agent's: `tests_signing.rs`.

use super::*;
use std::io;
use std::process::{Child, Command, Stdio};

/// A process of this test's that reads as a wrapper of `spool`, killed when dropped.
struct StandIn(Child);

impl StandIn {
    fn of(dir: &std::path::Path, spool: &Spool) -> Self {
        Self::named(dir, spool, "c-1")
    }

    fn named(dir: &std::path::Path, spool: &Spool, id: &str) -> Self {
        std::fs::write(dir.join("job-wrapper"), "read x\n:\n").unwrap();
        let child = Command::new("sh")
            .args(["job-wrapper", "--spool"])
            .arg(spool.dir())
            .args(["--correlation-id", id, "--"])
            .current_dir(dir)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let me = Self(child);
        while !super::super::wrapper_of(
            &std::fs::read(format!("/proc/{}/cmdline", me.0.id())).unwrap(),
            spool.dir(),
        ) {
            std::thread::sleep(Duration::from_millis(2));
        }
        me
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spool() -> (tempfile::TempDir, Spool) {
    let dir = tempfile::tempdir().unwrap();
    let spool = Spool::open(&dir.path().join("spool")).unwrap();
    (dir, spool)
}

/// The wrapper is there, and `file` of it reads as `read` gives it: the look finds it, or says that it could not
/// tell, and is never the clean look that unlocks the key.
#[test]
fn a_read_that_says_nothing_never_clears_the_look() {
    let (dir, spool) = spool();
    let w = StandIn::of(dir.path(), &spool);
    let pid = w.0.id();
    let (live, why) = survey(&spool, u64::MAX, &proc_read::read);
    assert!(
        why.is_none() && live.len() == 1 && live[0].proc.pid == pid,
        "{why:?}"
    );
    let err = |code| Read::Failed(io::Error::from_raw_os_error(code));
    type Gives<'a> = &'a dyn Fn() -> Read;
    let cases: [(&str, Gives); 6] = [
        ("cmdline", &|| err(libc::EACCES)),
        ("cmdline", &|| err(libc::EIO)),
        ("cmdline", &|| Read::Bytes(vec![])),
        ("cmdline", &|| {
            Read::Bytes(b"theseusd\0job-wrapper\0--spo".to_vec())
        }),
        ("stat", &|| err(libc::EACCES)),
        ("stat", &|| Read::Bytes(b"cut".to_vec())),
    ];
    for (file, gives) in cases {
        let look = |p: u32, f: &str| match p == pid && f == file {
            true => gives(),
            false => proc_read::read(p, f),
        };
        let (live, why) = survey(&spool, u64::MAX, &look);
        assert!(
            live.is_empty() && why.is_some_and(|w| w.contains(&pid.to_string())),
            "{file}"
        );
    }
    // One read that says nothing, and then one that does.
    let first = std::cell::Cell::new(true);
    let look = |p: u32, f: &str| match p == pid && f == "cmdline" && first.take() {
        true => Read::Bytes(vec![]),
        false => proc_read::read(p, f),
    };
    let (live, why) = survey(&spool, u64::MAX, &look);
    assert!(why.is_none() && live.len() == 1);
}

/// The daemon started as `theseusd`, with no arguments, does not take itself for a job of before; another process
/// that reads so still may be one.
#[test]
fn the_daemon_by_its_bare_name_is_no_job_of_before() {
    let (dir, spool) = spool();
    let other = StandIn::of(dir.path(), &spool);
    let bare = |pid: u32| {
        move |p: u32, f: &str| match p == pid && f == "cmdline" {
            true => Read::Bytes(b"theseusd\0".to_vec()),
            false => proc_read::read(p, f),
        }
    };
    let (live, why) = survey(&spool, u64::MAX, &bare(std::process::id()));
    assert!(why.is_none() && live.len() == 1, "{why:?}");
    let (live, why) = survey(&spool, u64::MAX, &bare(other.0.id()));
    assert!(live.is_empty() && why.is_some());
}

/// A wrapper whose command line spells the spool another way is found by its job, which the spool's records name,
/// whatever they hold: a marker a full disk left empty was passed over, and the wrapper with it. One that then does
/// not read whole is said, as any other.
#[test]
fn a_wrapper_only_a_record_names_is_found_or_said() {
    let (dir, spool) = spool();
    let other = dir.path().join("other-name");
    std::os::unix::fs::symlink(spool.dir(), &other).unwrap();
    // A job of its own: another test's stand-in, in its own process beside this one, is no record's here.
    let id = format!("c-spelled-{}", std::process::id());
    let w = StandIn::named(dir.path(), &Spool::open(&other).unwrap(), &id);
    let pid = w.0.id();
    assert!(survey(&spool, u64::MAX, &proc_read::read).0.is_empty());
    for held in ["", "12x", &pid.to_string()] {
        std::fs::write(spool.dir().join("lingering").join(&id), held).unwrap();
        let (live, why) = survey(&spool, u64::MAX, &proc_read::read);
        assert!(why.is_none() && live.len() == 1, "{held:?}: {why:?}");
    }
    for file in ["stat", "cmdline"] {
        let look = |p: u32, f: &str| match p == pid && f == file {
            true => Read::Failed(io::Error::from_raw_os_error(libc::EIO)),
            false => proc_read::read(p, f),
        };
        assert!(survey(&spool, u64::MAX, &look).1.is_some(), "{file}");
    }
    std::fs::remove_dir_all(spool.dir().join("lingering")).unwrap();
    assert!(survey(&spool, 0, &proc_read::read).1.is_some());
}

/// One found stays, whatever a later look finds or cannot read, until its exit is seen: by its pidfd, or, with
/// none, by a `/proc` that no longer has it.
#[test]
fn one_found_is_kept_until_its_exit_is_seen() {
    let (dir, spool) = spool();
    let mut w = StandIn::of(dir.path(), &spool);
    let pid = w.0.id();
    let proc = tree::Proc {
        pid,
        start: tree::stat(pid).unwrap().start,
    };
    let b = Before {
        proc,
        job: "c-1".into(),
        stage: Stage::Runs,
        at_ms: 0,
        limit_ms: None,
        cgroup: None,
    };
    let (watch, nobody) = (Watch::default(), Watch::default());
    let gone = |_: u32, _: &str| Read::Gone;
    let failed = |_: u32, _: &str| Read::Failed(io::Error::from_raw_os_error(libc::EACCES));
    assert_eq!(watch.keep(vec![b.clone()], &proc_read::read).len(), 1);
    nobody.0.lock().unwrap().held.insert(proc, (b, None));
    watch.unread();
    for look in [&gone as Look, &failed] {
        let held = watch.keep(vec![], look);
        assert_eq!(held.len(), 1, "its pidfd says it runs");
        assert_eq!(held[0].stage, Stage::Stays(Alone::Unread));
    }
    assert_eq!(nobody.keep(vec![], &failed).len(), 1);
    assert_eq!(nobody.keep(vec![], &proc_read::read).len(), 1);
    w.0.kill().unwrap();
    w.0.wait().unwrap();
    assert_eq!(
        nobody.keep(vec![], &failed).len(),
        1,
        "a look that fails sees no exit"
    );
    assert!(nobody.keep(vec![], &proc_read::read).is_empty());
    assert!(
        watch.keep(vec![], &failed).is_empty(),
        "its pidfd says it exited"
    );
}

/// A job whose wrapper was killed: what lives in its cgroup, or in one it made below, holds the key, within its limit
/// and, in the operator's own view, past it, where it is not ended. A cgroup empty or removed proves that it is over;
/// with none there ever, nothing does, so the key waits a bounded time, and as long as the job may run where a look
/// fails. A wrapper that left by itself needs no proof.
#[test]
fn a_job_whose_wrapper_was_killed_holds_while_it_may_live_and_never_for_good() {
    let (dir, now) = (
        tempfile::tempdir().unwrap(),
        theseus_protocol::now_unix_ms(),
    );
    let mut runs = Command::new("sleep").arg("60").spawn().unwrap();
    let stage = |limit_ms, seen, cgroup: Option<&std::path::Path>, killed| {
        let b = Before {
            // No process: the wrapper's number is free, and so no session has it.
            proc: tree::Proc {
                pid: u32::MAX >> 1,
                start: 1,
            },
            job: "c-1".into(),
            stage: Stage::Runs,
            at_ms: now,
            limit_ms,
            cgroup: cgroup.map(Into::into),
        };
        after(&b, seen, killed).map(|b| b.stage)
    };
    let (early, late) = (Some(now + 3_600_000), Some(now - 1));
    let (job, below) = (dir.path().join("job-c-1"), dir.path().join("job-c-1/own"));
    std::fs::create_dir_all(&below).unwrap();
    let write = |file: &std::path::Path, text: &str| std::fs::write(file, text).unwrap();
    write(&job.join("cgroup.threads"), "");
    write(&below.join("cgroup.threads"), &runs.id().to_string());
    let cgroup = Some(job.as_path());
    assert_eq!(stage(early, now, cgroup, true), Some(Stage::Left));
    assert_eq!(stage(early, 0, cgroup, false), Some(Stage::Left));
    assert_eq!(
        stage(late, 0, cgroup, true),
        Some(Stage::Stays(Alone::View))
    );
    assert!(runs.try_wait().unwrap().is_none(), "it was ended");
    runs.kill().unwrap();
    runs.wait().unwrap();
    write(&below.join("cgroup.threads"), "");
    assert_eq!(stage(early, now, cgroup, true), None);
    // The kernel says that something is there, and no look finds it.
    write(&job.join("cgroup.events"), "populated 1\nfrozen 0\n");
    for (limit, seen, holds) in [(early, 0, true), (late, now, true), (late, 0, false)] {
        let want = holds.then_some(Stage::Lost);
        assert_eq!(stage(limit, seen, cgroup, true), want, "{limit:?} {seen}");
    }
    std::fs::remove_dir_all(&job).unwrap();
    assert_eq!(stage(early, now, cgroup, true), None, "removed");
    assert_eq!(stage(early, now, None, true), Some(Stage::Lost));
    assert_eq!(stage(early, now - UNSURE - 1, None, true), None, "bounded");
    assert_eq!(stage(early, now, None, false), None);
}

/// A job whose cgroup the kernel calls populated, and in which no look finds a process, is said at the start and holds the
/// key until its limit; not where its wrapper runs, which another look finds.
#[test]
fn a_look_that_fails_at_the_start_is_said_and_bounded() {
    let (dir, spool) = spool();
    let now = theseus_protocol::now_unix_ms();
    let id = format!("c-unseen-{}", std::process::id());
    let job = dir.path().join(format!("jobs/job-{id}"));
    std::fs::create_dir_all(&job).unwrap();
    std::fs::write(job.join("cgroup.threads"), "").unwrap();
    std::fs::write(job.join("cgroup.events"), "populated 1\n").unwrap();
    let said = |deadline: u64| {
        let action = |id: &str| {
            let a = serde_json::json!({"correlation_id": id, "schema": 4, "execution_id": "e", "session_id": "s",
                "tool": "proc.run", "args_digest": "", "retry_class": {"class": "non_repeatable"}, "state": "dispatched",
                "deadline_at_ms": deadline, "planned_at_ms": 1, "completions_seen": 0});
            serde_json::from_value(a).ok()
        };
        let mut failed = None;
        let jobs = dir.path().join("jobs");
        let found = unwatched(&spool, Some(&jobs), u64::MAX, &action, &mut failed);
        assert!(found.is_empty());
        failed
    };
    assert!(said(now + 3_600_000).is_some_and(|w| w.contains(&id)));
    assert_eq!(said(now - 1), None, "bounded");
    let w = StandIn::named(dir.path(), &spool, &id);
    spool.write_pid(&id, w.0.id()).unwrap();
    assert_eq!(said(now + 3_600_000), None);
}

/// Which command lines may be the front of a wrapper's of this spool: none of another program's, whole or not, so
/// a title a program gave itself never keeps the key locked.
#[test]
fn only_the_front_of_a_wrappers_command_line_may_be_one() {
    let (_dir, spool) = spool();
    let ours = spool.dir().display();
    let of = Ours {
        spool: spool.dir(),
        named: HashSet::new(),
    };
    let front = format!("theseusd\0job-wrapper\0--spool\0{ours}");
    for cut in [
        "",
        "these",
        "theseusd\0",
        "theseusd\0job-w",
        "theseusd\0job-wrapper\0",
        "theseusd\0job-wrapper\0--spool\0/sp",
        &front,
        &format!("{front}\0--correlation-id\0"),
        // A wrapper of this spool, whole, that names no job.
        &format!("{front}\0--\0"),
    ] {
        assert!(of.may_be_cut(cut.as_bytes()), "{cut:?}");
    }
    for not in [
        // The owner's client, started with no arguments.
        "theseus\0",
        "sh\0",
        "/opt/chrome --type=zygote",
        "sshd: me@pts/0",
        "theseusd\0--config\0/x\0",
        "git\0commit\0-m\0job-wra",
        "theseusd\0job-wrapper\0--spool\0/another/spool\0--correl",
        "theseusd\0job-wrapper\0--\0",
    ] {
        assert!(!of.may_be_cut(not.as_bytes()), "{not:?}");
    }
}

/// Every front of a genuine wrapper's command line is told as a wrapper's or as what may be one: cut inside
/// `--spool`, after its two dashes, it read as whole and another's.
#[test]
fn every_cut_of_a_wrappers_command_line_is_a_wrappers_or_may_be() {
    let (_dir, spool) = spool();
    for (spelled, named) in [(spool.dir(), None), ("/other/name".as_ref(), Some("c-1"))] {
        let of = Ours {
            spool: spool.dir(),
            named: named.into_iter().map(String::from).collect(),
        };
        let line = format!(
            "theseusd\0job-wrapper\0--spool\0{}\0--correlation-id\0c-1\0--deadline-ms\060000\0--\0sh\0-c\0true\0",
            spelled.display()
        );
        for n in 0..=line.len() {
            let cut = &line.as_bytes()[..n];
            assert!(of.wrapper(cut) || of.may_be_cut(cut), "{:?}", &line[..n]);
        }
    }
}

/// What the owner is told of one that was to be asked: that it was, only when a signal was sent; and nothing of one
/// that had gone by then, which is why none was.
#[test]
fn one_no_signal_was_sent_to_is_not_told_as_asked() {
    let (dir, spool) = spool();
    let mut w = StandIn::of(dir.path(), &spool);
    let pid = w.0.id();
    let proc = tree::Proc {
        pid,
        start: tree::stat(pid).unwrap().start,
    };
    let b = Before {
        proc,
        // Another job's: what it was found as no longer holds, so nothing is sent.
        job: "c-2".into(),
        stage: Stage::Over,
        at_ms: 0,
        limit_ms: None,
        cgroup: None,
    };
    let watch = Watch::default();
    watch.keep(vec![b.clone()], &proc_read::read);
    let sent = ask(&b, &watch).is_some();
    assert!(!sent && !watch.asked(&proc), "it is tried again");
    let stage = |asked| still(b.clone(), asked, &watch).map(|b| b.stage);
    assert_eq!(stage(sent), Some(Stage::Stays(Alone::Unasked)));
    assert_eq!(stage(true), Some(Stage::Stays(Alone::Asked)));
    w.0.kill().unwrap();
    w.0.wait().unwrap();
    assert_eq!(stage(sent), None);
}

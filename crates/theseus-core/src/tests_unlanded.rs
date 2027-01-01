//! Who landed it, and what is never said to be not landed. Real worktrees and the real book; the runs are made up.

use serde_json::{json, Value};

use super::*;
use crate::landing::tests::git;
use crate::rewind::{Before, PreImage};
use crate::tests_task_graph::{rig_on, Rig};

struct Sea {
    r: Rig,
    repo: PathBuf,
    /// An hour ago: when the oldest landing in the book was called for.
    t0: u64,
    tasks: Vec<TaskInfo>,
    records: Vec<TaskRecord>,
}

fn sea() -> Sea {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(repo.join("crates/theseusd")).unwrap();
    std::fs::write(repo.join(SOURCE), "").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "begin"]);
    git(&repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let r = rig_on(dir, |_| {});
    let t0 = r.core.kernel.now_ms() - 3_600_000;
    let s = Sea {
        r,
        repo,
        t0,
        tasks: vec![],
        records: vec![],
    };
    s.lands("ses_old", "", "", 0, Step::Live);
    s
}

impl Sea {
    /// A worktree with a commit of its own.
    fn lane(&self, name: &str) -> PathBuf {
        let at = self.repo.with_file_name(name);
        git(
            &self.repo,
            &["worktree", "add", "-q", "-b", name, &at.to_string_lossy()],
        );
        git(&at, &["commit", "-q", "--allow-empty", "-m", name]);
        at
    }

    fn head(&self, at: &Path) -> String {
        git(at, &["rev-parse", "HEAD"]).trim().to_string()
    }

    /// The run `id` in `state`, under `up`, that edited a file of `tree` `mins` after [`Sea::t0`].
    fn run(&mut self, id: &str, up: &str, state: &str, tree: &Path, mins: u64) {
        self.edits(id, tree, mins, None);
        let info = json!({"task_id": id, "short": "abc", "execution_id": format!("exe_{id}"), "parent_session_id": up,
            "parent_execution_id": "exe_x", "title": "Mend the pier", "state": state, "spent_usd": 0.0, "limit_usd": 1.0,
            "cost_usd": 0.0, "turns": 1, "created_at_ms": self.t0, "updated_at_ms": self.t0 + (mins + 1) * 60_000});
        self.tasks.push(serde_json::from_value(info).unwrap());
    }

    /// An edit of it; `before`, the digest of what it found.
    fn edits(&self, id: &str, tree: &Path, mins: u64, before: Option<&str>) {
        let i = PreImage {
            session_id: id.into(),
            call_id: format!("{id}-{mins}"),
            tool: "fs.write".into(),
            path: tree.join("pier.rs").to_string_lossy().into(),
            before: before.map_or(Before::Absent, |d| Before::Kept {
                digest: d.into(),
                bytes: 1,
            }),
            after: before.is_none().then(|| "d1".into()),
            added: 1,
            removed: 0,
            at_ms: self.t0 + mins * 60_000,
        };
        self.r.core.store.append(&[i.record(0).unwrap()]).unwrap();
    }

    fn lands(&self, by: &str, tree: &str, commit: &str, mins: u64, step: Step) {
        let l = Landing {
            call: format!("act_{by}_{mins}"),
            session: by.into(),
            tree: tree.into(),
            commit: commit.into(),
            at_ms: self.t0 + mins * 60_000,
            step,
            ..Landing::default()
        };
        book::add(&self.r.core.store, l).unwrap();
    }

    /// The run `id` carries out the planned task `tsk_plan`, which stands at `state` by `by`.
    fn planned(&mut self, id: &str, state: TaskState, by: &str) {
        let run = TaskRecord {
            id: of_session(id),
            session: Some(id.into()),
            parent: Some("tsk_plan".into()),
            ..TaskRecord::default()
        };
        let end = json!({"identity": "done", "by": by, "at_ms": 1});
        let plan = TaskRecord {
            id: "tsk_plan".into(),
            state,
            evidence: vec![serde_json::from_value(end).unwrap()],
            ..TaskRecord::default()
        };
        self.records = vec![run, plan];
    }

    /// What is said once git has answered.
    fn told(&self) -> Vec<String> {
        let core = &self.r.core;
        let read = || core.not_landed(&self.tasks, &self.records);
        read();
        for _ in 0..300 {
            let asked = core.unlanded.asked.lock().unwrap();
            if asked.values().all(|(said, _)| said.is_some()) {
                break;
            }
            drop(asked);
            std::thread::sleep(Duration::from_millis(10));
        }
        read().into_iter().map(|w| w.id).collect()
    }
}

/// One finished run in a lane of its own, which nobody landed.
fn left() -> (Sea, PathBuf) {
    let mut s = sea();
    let pier = s.lane("pier");
    s.run("ses_a", "ses_talk", "complete", &pier, 10);
    (s, pier)
}

/// KEY: what has ended and nobody landed is said, with its worktree, once git has looked; and the first read waits for no git.
#[test]
fn what_nobody_landed_is_said_once_git_has_looked() {
    let (s, pier) = left();
    assert_eq!(
        s.r.core.not_landed(&s.tasks, &[]),
        [],
        "nothing before git has answered"
    );
    assert_eq!(s.told(), ["ses_a"]);
    let w = s.r.core.not_landed(&s.tasks, &[]).remove(0);
    assert_eq!(
        (w.pill, w.title.as_deref()),
        (Pill::NotLanded, Some("Mend the pier"))
    );
    assert_eq!(w.beside.as_deref(), Some(&*pier.to_string_lossy()));
    // A landing that came back landed nothing.
    s.lands(
        "ses_a",
        &pier.to_string_lossy(),
        "",
        20,
        Step::Stopped("red".into()),
    );
    assert_eq!(s.told(), ["ses_a"]);
    // The next one goes on: whoever called for it, from that worktree.
    s.lands("ses_later", &pier.to_string_lossy(), "", 30, Step::Waits);
    assert!(s.told().is_empty());
}

/// KEY: whoever landed it, it is landed: its orchestrator from a tree of its own, another run of the same task, a conversation that
/// merged it with more, and somebody who pushed main by hand.
#[test]
fn whoever_landed_it_it_is_landed() {
    let (mut s, _) = left();
    let quay = s.lane("quay");
    s.run("ses_orch", "ses_talk", "complete", &quay, 1);
    s.tasks[0].parent_session_id = "ses_orch".into();
    s.lands("ses_orch", &quay.to_string_lossy(), "", 20, Step::Live);
    assert!(s.told().is_empty(), "the orchestrator");

    let (mut s, _) = left();
    s.planned("ses_a", TaskState::Done, "Theseus");
    assert_eq!(s.told(), ["ses_a"], "nobody yet");
    let again = TaskRecord {
        id: "tsk_b".into(),
        session: Some("ses_b".into()),
        ..s.records[0].clone()
    };
    s.records.push(again);
    s.lands("ses_b", "/elsewhere", "", 20, Step::Live);
    assert!(s.told().is_empty(), "the next run of the same task");

    // A conversation lands another lane: as it is, and then with this one merged into it.
    let (s, pier) = left();
    let quay = s.lane("quay");
    s.lands(
        "ses_talk",
        &quay.to_string_lossy(),
        &s.head(&quay),
        20,
        Step::Live,
    );
    assert_eq!(s.told(), ["ses_a"], "two were built, and one landed");
    let (s, _) = left();
    let quay = s.lane("quay");
    git(&quay, &["merge", "-q", "--no-ff", "-m", "both", "pier"]);
    s.lands(
        "ses_talk",
        &quay.to_string_lossy(),
        &s.head(&quay),
        20,
        Step::Live,
    );
    assert!(s.told().is_empty(), "both in one");
    drop(pier);

    let (s, pier) = left();
    git(
        &s.repo,
        &["update-ref", "refs/remotes/origin/main", &s.head(&pier)],
    );
    assert!(s.told().is_empty(), "main was pushed by hand");
}

/// KEY: where it goes on, is settled, or cannot be told, nothing is said.
#[test]
fn what_goes_on_is_settled_or_cannot_be_told_is_not_said() {
    let quiet = |what: &str, change: &dyn Fn(&mut Sea, &Path)| {
        let (mut s, pier) = left();
        change(&mut s, &pier);
        assert!(s.told().is_empty(), "{what}");
    };
    quiet("it failed", &|s, _| s.tasks[0].state = "failed".into());
    quiet("he looked at it", &|s, _| {
        s.tasks[0].cleared_at_ms = Some(1)
    });
    quiet("its orchestrator works", &|s, pier| {
        s.run("ses_orch", "ses_talk", "waiting", pier, 1);
        s.tasks[0].parent_session_id = "ses_orch".into();
    });
    quiet("a later run mends it in the same worktree", &|s, pier| {
        s.run("ses_b", "ses_talk", "running", pier, 20);
    });
    quiet("he said that it is done", &|s, _| {
        s.planned("ses_a", TaskState::Done, "the web UI")
    });
    quiet("he dropped it", &|s, _| {
        s.planned("ses_a", TaskState::Abandoned, "Theseus")
    });
    quiet("it put its edit back", &|s, pier| {
        s.tasks.clear();
        s.run("ses_c", "ses_talk", "complete", pier, 10);
        let back = s.repo.with_file_name("pier");
        s.edits("ses_c", &back, 11, Some("x"));
    });
    quiet("the worktree is gone", &|_, pier| {
        std::fs::remove_dir_all(pier).unwrap()
    });
    quiet("git has no answer", &|_, pier| {
        std::fs::write(pier.join(".git"), "gitdir: /nowhere\n").unwrap()
    });
    quiet("it is older than the book", &|s, _| {
        for n in 0..60 {
            s.lands(&format!("ses_{n}"), "/elsewhere", "", 30 + n, Step::Live);
        }
    });
    // Two in one worktree are one piece of work, told by the later.
    let (mut s, pier) = left();
    s.run("ses_b", "ses_talk", "complete", &pier, 20);
    assert_eq!(s.told(), ["ses_b"]);
}

/// A landing written before its worktree was: it reads, and a conversation's counts for what was built for it.
#[test]
fn a_landing_from_before_reads_and_counts_for_its_conversation() {
    let old: Value = json!({"call": "act_1", "session": "ses_talk", "title": "Mend the pier", "at_ms": 7, "step": "live"});
    let old: Landing = serde_json::from_value(old).unwrap();
    assert_eq!((old.tree.as_str(), &old.step), ("", &Step::Live));
    let (s, _) = left();
    s.lands("ses_talk", "", "", 20, Step::Live);
    assert!(s.told().is_empty());
}

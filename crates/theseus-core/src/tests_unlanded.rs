//! What is said to be not landed, and what never is. Real worktrees and a real git; the runs are made up.

use serde_json::json;

use super::*;
use crate::landing::book::{Landing, Step};
use crate::landing::tests::git;
use crate::rewind::{Before, PreImage};
use crate::tests_task_graph::{rig_on, Rig};

/// One finished run, with a commit in a worktree of its own that nobody landed.
struct Pier {
    r: Rig,
    repo: PathBuf,
    tree: PathBuf,
    now: u64,
    tasks: Vec<TaskInfo>,
    records: Vec<TaskRecord>,
}

fn pier() -> Pier {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let named = repo.to_string_lossy().into_owned();
    std::fs::create_dir_all(repo.join("crates/theseusd")).unwrap();
    std::fs::write(repo.join(SOURCE), "").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "begin"]);
    let r = rig_on(dir, |c| c.landing.repo = Some(named));
    let (now, tree) = (r.core.kernel.now_ms(), repo.with_file_name("pier"));
    let mut p = Pier {
        r,
        repo,
        tree,
        now,
        tasks: vec![],
        records: vec![],
    };
    p.main_is("HEAD");
    git(
        &p.repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "pier",
            &p.tree.to_string_lossy(),
        ],
    );
    p.commits("pier.rs", "mended");
    p.run("ses_a", "complete", 60);
    p
}

impl Pier {
    fn main_is(&self, commit: &str) {
        git(
            &self.repo,
            &["update-ref", "refs/remotes/origin/main", commit],
        );
    }

    fn commits(&self, file: &str, text: &str) -> String {
        std::fs::write(self.tree.join(file), text).unwrap();
        git(&self.tree, &["add", "."]);
        git(&self.tree, &["commit", "-q", "-m", file]);
        git(&self.tree, &["rev-parse", "HEAD"]).trim().to_string()
    }

    /// The run `id`, in `state`, that edited the worktree `mins` ago and was last heard of then.
    fn run(&mut self, id: &str, state: &str, mins: u64) {
        let at_ms = self.now - mins * 60_000;
        let i = PreImage {
            session_id: id.into(),
            call_id: format!("call_{id}"),
            tool: "fs.write".into(),
            path: self.tree.join("pier.rs").to_string_lossy().into(),
            before: Before::Absent,
            after: None,
            added: 1,
            removed: 0,
            at_ms,
        };
        self.r.core.store.append(&[i.record(0).unwrap()]).unwrap();
        self.stands(id, "ses_talk", state, at_ms);
    }

    fn stands(&mut self, id: &str, up: &str, state: &str, at_ms: u64) {
        let info = json!({"task_id": id, "short": "abc", "execution_id": format!("exe_{id}"), "parent_session_id": up,
            "parent_execution_id": "exe_x", "title": "Mend the pier", "state": state, "spent_usd": 0.0, "limit_usd": 1.0,
            "cost_usd": 0.0, "turns": 1, "created_at_ms": at_ms, "updated_at_ms": at_ms});
        self.tasks.push(serde_json::from_value(info).unwrap());
    }

    /// The run carries out a planned task, which stands at `state`, and `by` said so.
    fn planned(&mut self, state: TaskState, by: &str) {
        let end = json!({"identity": "done", "by": by, "at_ms": 1});
        let run = TaskRecord {
            id: of_session("ses_a"),
            session: Some("ses_a".into()),
            parent: Some("tsk_plan".into()),
            ..TaskRecord::default()
        };
        let plan = TaskRecord {
            id: "tsk_plan".into(),
            state,
            evidence: vec![serde_json::from_value(end).unwrap()],
            ..TaskRecord::default()
        };
        self.records = vec![run, plan];
    }

    fn landing(&self, commit: &str, step: Step) {
        let l = Landing {
            call: "act_1".into(),
            commit: commit.into(),
            step,
            ..Landing::default()
        };
        book::add(&self.r.core.store, l).unwrap();
    }

    fn read(&self) -> Vec<AtWork> {
        self.r.core.not_landed(&self.tasks, &self.records).unwrap()
    }

    /// What is said once every git that a read asked has ended.
    fn told(&self) -> Vec<String> {
        self.read();
        let asked = &self.r.core.unlanded.asked;
        for _ in 0..1000 {
            // A thread that asks holds the board until it has answered.
            if Arc::strong_count(asked) == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.read().into_iter().map(|w| w.id).collect()
    }

    /// As though the answers were an hour old.
    fn an_hour_on(&self) {
        for a in self.r.core.unlanded.asked.lock().unwrap().values_mut() {
            a.1 -= AGAIN_MS;
        }
    }
}

/// KEY: what has ended and is not on main is said, with its worktree, once git has looked; the first read waits for no git, and a read
/// again asks none.
#[tokio::test]
async fn what_nobody_landed_is_said_once_git_has_looked() {
    let p = pier();
    assert_eq!(p.read(), [], "nothing before git has answered");
    assert_eq!(p.told(), ["ses_a"]);
    let w = p.read().remove(0);
    assert_eq!(
        (w.pill, w.title.as_deref()),
        (Pill::NotLanded, Some("Mend the pier"))
    );
    assert_eq!(w.beside.as_deref(), Some(&*p.tree.to_string_lossy()));
    // Main takes it in by hand: heard within the hour, and then for good.
    p.main_is("pier");
    assert_eq!(p.told(), ["ses_a"], "git was asked already");
    p.an_hour_on();
    assert!(p.told().is_empty());
    p.main_is("main");
    p.an_hour_on();
    assert!(p.told().is_empty(), "a yes stands");
}

/// KEY: a landing takes it in: while it is under way, once it is live, and not where it came back.
#[tokio::test]
async fn a_landing_that_holds_it_ends_the_word_at_once() {
    let p = pier();
    assert_eq!(p.told(), ["ses_a"]);
    // A commit on top of it, as where two pieces land as one.
    git(&p.repo, &["checkout", "-q", "-b", "both", "pier"]);
    git(&p.repo, &["commit", "-q", "--allow-empty", "-m", "both"]);
    let both = git(&p.repo, &["rev-parse", "both"]).trim().to_string();
    p.landing(&both, Step::Waits);
    assert!(p.told().is_empty(), "it is being landed");
    book::of(&p.r.core.store, "act_1", |l| {
        l.step = Step::Stopped("red".into())
    })
    .unwrap();
    assert_eq!(p.told(), ["ses_a"], "it came back");
}

/// KEY: where it is on main, goes on, is settled, or cannot be told, nothing is said.
#[tokio::test]
async fn what_is_landed_goes_on_or_cannot_be_told_is_not_said() {
    let quiet = |what: &str, change: &dyn Fn(&mut Pier)| {
        let mut p = pier();
        change(&mut p);
        assert!(p.told().is_empty(), "{what}");
    };
    quiet("main holds it", &|p| p.main_is("pier"));
    quiet("the same change is on main under another commit", &|p| {
        git(&p.repo, &["commit", "-q", "--allow-empty", "-m", "other"]);
        git(&p.repo, &["cherry-pick", "pier"]);
        p.main_is("main");
    });
    quiet("nothing was committed", &|p| {
        git(&p.tree, &["reset", "-q", "--soft", "main"]);
    });
    quiet("it failed", &|p| p.tasks[0].state = "failed".into());
    quiet("he looked at it", &|p| p.tasks[0].cleared_at_ms = Some(1));
    quiet("it ended long ago", &|p| {
        p.tasks[0].updated_at_ms -= TOLD_MS
    });
    quiet("a later run is at work in it", &|p| {
        p.run("ses_b", "running", 1)
    });
    quiet("the task above it is open", &|p| {
        p.stands("ses_up", "ses_talk", "waiting", p.now);
        p.tasks[0].parent_session_id = "ses_up".into();
    });
    quiet("its planned task is open", &|p| {
        p.planned(TaskState::InProgress, "Theseus")
    });
    quiet("he said that it is done", &|p| {
        p.planned(TaskState::Done, "the web UI")
    });
    quiet("he dropped it", &|p| {
        p.planned(TaskState::Abandoned, "the web UI")
    });
    quiet("the worktree is gone", &|p| {
        std::fs::remove_dir_all(&p.tree).unwrap()
    });
    quiet("git has no answer", &|p| {
        std::fs::write(p.tree.join(".git"), "gitdir: /nowhere\n").unwrap();
    });
}

/// Two runs in one worktree are one piece of work, told by the later; and a planned task that Theseus closed is no word of his.
#[tokio::test]
async fn a_worktree_is_told_once_by_its_newest_run() {
    let mut p = pier();
    p.run("ses_b", "complete", 1);
    assert_eq!(p.told(), ["ses_b"]);
    let mut p = pier();
    p.planned(TaskState::Done, "Theseus");
    assert_eq!(p.told(), ["ses_a"]);
}

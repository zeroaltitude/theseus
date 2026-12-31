//! `work.changes` over a real repository, real jobs and real tasks: the session whose job wrote a branch is tied to it,
//! and its change goes from its commit to a review, to main, and into the running build.

use std::path::{Path, PathBuf};

use serde_json::json;
use theseus_protocol::work::changes::{ChangeRow, ChangeStage as Stage, WorkChangesResult};
use theseus_protocol::{now_unix_ms, LedgerKind};

use super::repo;
use crate::ledger::LedgerRow;
use crate::rsi::tests_tree::git;
use crate::tests_task_graph::{results, rig_on, session, turn, until, Rig};

struct Sea {
    r: Rig,
    repo: PathBuf,
    /// The commit main began at.
    base: String,
}

/// A repository on main, which `[self]` names, and a daemon beside it.
fn sea() -> Sea {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "T"]);
    git(&repo, &["config", "user.email", "t@localhost"]);
    // The jobs' git reads this machine's own settings, which may sign.
    git(&repo, &["config", "commit.gpgsign", "false"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "begin"]);
    let base = git(&repo, &["rev-parse", "HEAD"]).trim().to_string();
    let named = repo.to_string_lossy().into_owned();
    let r = rig_on(dir, |c| {
        c.self_improve.repo = Some(named);
        c.tools.proc_sync_secs = 30;
    });
    Sea { r, repo, base }
}

impl Sea {
    fn tree(&self, name: &str) -> PathBuf {
        self.repo.with_file_name(name)
    }

    /// A line of bash, by the session's own `proc.run`.
    async fn run(&self, s: &str, line: &str, background: bool) {
        let args = json!({"command": line, "background": background});
        self.r.calls(&[("proc_run", args)]);
        turn(&self.r.core, s, "go on").await;
        let got = results(&self.r.core, s, "proc.run");
        let (status, said) = got.last().expect("the job ran");
        let went = match background {
            true => crate::node::ResultStatus::Background,
            false => crate::node::ResultStatus::Ok,
        };
        assert_eq!(*status, went, "{said}");
    }

    fn read_as(&self, running: &str) -> WorkChangesResult {
        let c = &self.r.core;
        c.changes_as(Some(running.into()), now_unix_ms()).unwrap()
    }

    fn one(&self) -> ChangeRow {
        let got = self.read_as(&self.base);
        assert_eq!(got.in_flight.len(), 1, "{got:?}");
        got.in_flight.into_iter().next().unwrap()
    }

    fn started(&self, commit: &str) {
        let build = json!({"build": {"version": "t", "commit": commit}});
        let row = LedgerRow::new(LedgerKind::ServerStarted, None, None, build);
        self.r.core.store.append_ledger(&row).unwrap();
    }
}

/// The line that makes a worktree on a branch and commits to it.
fn work(repo: &Path, tree: &Path, branch: &str, subject: &str) -> String {
    format!(
        "git -C {} worktree add -q {} -b {branch} && cd {} && git commit -q --allow-empty -m '{subject}'",
        repo.display(),
        tree.display(),
        tree.display()
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_goes_from_its_commit_to_main_and_into_the_running_build() {
    let sea = sea();
    let s = session(&sea.r.core);
    let tree = sea.tree("pier");
    sea.run(
        &s,
        &work(&sea.repo, &tree, "feat/pier", "Mend the pier"),
        false,
    )
    .await;
    // A conversation's: committed, and nothing says whether it is finished. Its commit names it.
    let row = sea.one();
    assert_eq!(row.stage, Stage::NotKnown, "{row:?}");
    assert_eq!(row.title, "Mend the pier");
    assert_eq!(row.branch.as_deref(), Some("feat/pier"));
    assert_eq!(row.session_id.as_deref(), Some(s.as_str()));

    // A job of its own that builds there, for as long as it runs.
    let build = format!("cd {} && sleep 20; cargo check --version", tree.display());
    sea.run(&s, &build, true).await;
    assert_eq!(sea.one().stage, Stage::Building);

    // Merged with another into a bundle, which is no change of its own; then the whole suite runs on it.
    let quay = sea.tree("quay");
    sea.run(
        &s,
        &work(&sea.repo, &quay, "feat/quay", "Sweep the quay"),
        false,
    )
    .await;
    let train = sea.tree("train");
    let bundle = format!(
        "git -C {} worktree add -q {} -b land/train main && cd {} && git merge -q --no-ff -m a feat/pier && \
         git merge -q --no-ff -m b feat/quay",
        sea.repo.display(),
        train.display(),
        train.display()
    );
    sea.run(&s, &bundle, false).await;
    let stages = |sea: &Sea| {
        let got = sea.read_as(&sea.base).in_flight;
        let mut got: Vec<_> = got.into_iter().map(|r| (r.title, r.stage)).collect();
        got.sort_by(|a, b| a.0.cmp(&b.0));
        got
    };
    let both = |stage| {
        vec![
            ("Mend the pier".into(), stage),
            ("Sweep the quay".into(), stage),
        ]
    };
    assert_eq!(stages(&sea), both(Stage::Integrating));
    let gate = format!(
        "cd {} && sleep 20; cargo test --workspace --version",
        train.display()
    );
    sea.run(&s, &gate, true).await;
    assert_eq!(stages(&sea), both(Stage::FullTest));
    git(
        &sea.repo,
        &["worktree", "remove", "--force", &quay.to_string_lossy()],
    );
    git(&sea.repo, &["branch", "-q", "-D", "feat/quay"]);
    sea.r
        .core
        .changes
        .seen
        .lock()
        .unwrap()
        .lanes
        .retain(|l, _| l.1 != "feat/quay");

    // On main, and the running build is main's old one.
    let main = &sea.repo;
    git(
        main,
        &[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "Merge the pier",
            "feat/pier",
        ],
    );
    let merge = git(main, &["rev-parse", "HEAD"]).trim().to_string();
    sea.started(&sea.base);
    let row = sea.one();
    assert_eq!(row.stage, Stage::Merged);
    assert!(row.since_ms.is_some(), "the merge's own time");

    // The daemon that starts from the merge runs it, and its branch and worktree may be gone.
    sea.started(&merge);
    git(
        main,
        &["worktree", "remove", "--force", &tree.to_string_lossy()],
    );
    let got = sea.read_as(&merge);
    assert!(got.in_flight.is_empty(), "{got:?}");
    assert_eq!(got.finished[0].stage, Stage::Live);
    assert!(got.finished[0].since_ms.is_some());
    // A day later it is not told any more.
    let later = now_unix_ms() + 25 * 3_600_000;
    let got = sea.r.core.changes_as(Some(merge), later).unwrap();
    assert!(got.finished.is_empty(), "{got:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tasks_change_is_ready_reviewed_and_ready_again() {
    let sea = sea();
    let (core, s) = (&sea.r.core, session(&sea.r.core));
    let tree = sea.tree("buoy");
    let brief =
        "Paint every buoy in the outer harbour, and report what you painted when it is done.";
    let task = json!({"brief": brief, "title": "Paint the buoys", "arrangement":
        {"pieces": [{"quote": "paint every buoy in the outer harbour", "role": "objective"}]}});
    sea.r.calls(&[("task_create", task)]);
    turn(core, &s, "paint every buoy in the outer harbour").await;
    let of = || sea.r.by_title("Paint the buoys");
    until("the task ends", || of().state.is_closed()).await;
    let work_session = of().session.unwrap();
    // The stand-in model's task runs no job: the tie, which the test above shows is made, is given here.
    sea.run(&s, &work(&sea.repo, &tree, "feat/buoy", "Red paint"), false)
        .await;
    sea.one();
    let lane = (sea.repo.clone(), "feat/buoy".to_string());
    let tied = [(work_session.clone(), now_unix_ms())].into();
    core.changes.seen.lock().unwrap().lanes.insert(lane, tied);
    // The commit came after the task's end.
    let row = sea.one();
    assert_eq!(
        row.title, "Paint the buoys",
        "the task's title, not the commit's"
    );

    sea.r
        .model
        .hold_tasks
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let check = json!({"brief": "Say whether every buoy is painted, from the harbour itself.",
                       "check_of": work_session, "title": "Look at the buoys"});
    sea.r.calls(&[("task_create", check)]);
    turn(core, &s, "have it checked").await;
    let row = sea.one();
    assert_eq!(
        (row.stage, row.round),
        (Stage::InReview, Some(1)),
        "{row:?}"
    );
    assert_eq!(row.waits_on.as_deref(), Some("Look at the buoys"));

    // It ends with a report that praises: the record has no verdict, so none is told.
    sea.r
        .model
        .report_with("PASS. Everything is perfect and ready to land.");
    sea.r
        .model
        .hold_tasks
        .store(false, std::sync::atomic::Ordering::SeqCst);
    until("the check ends", || {
        sea.r.by_title("Look at the buoys").state.is_closed()
    })
    .await;
    let row = sea.one();
    assert_eq!(row.stage, Stage::NotKnown, "{row:?}");
    assert!(row.note.unwrap().contains("not on record"));

    // A reflog's clock counts whole seconds: the fix is a second later.
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    git(
        &tree,
        &["commit", "-q", "--allow-empty", "-m", "Second coat"],
    );
    let row = sea.one();
    assert_eq!(row.stage, Stage::Ready, "{row:?}");
    assert!(row.note.unwrap().contains("not reviewed again"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_worktree_ties_nothing_and_another_repository_is_no_change() {
    let sea = sea();
    let s = session(&sea.r.core);
    let tree = sea.tree("mole");
    // Somebody else's branch, written before: this session only looks at it, and rebases nothing.
    git(
        &sea.repo,
        &[
            "worktree",
            "add",
            "-q",
            &tree.to_string_lossy(),
            "-b",
            "feat/mole",
        ],
    );
    git(&tree, &["commit", "-q", "--allow-empty", "-m", "The mole"]);
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    let look = format!(
        "cd {} && git log --oneline && git merge-base HEAD HEAD",
        tree.display()
    );
    sea.run(&s, &look, false).await;
    assert!(sea.read_as(&sea.base).in_flight.is_empty());

    let other = sea.tree("other");
    let line = format!(
        "git init -q -b main {0} && cd {0} && git config user.name T && git config user.email t@localhost && \
         git config commit.gpgsign false && git switch -q -c feat/elsewhere && git commit -q --allow-empty -m 'Not of Theseus'",
        other.display()
    );
    sea.run(&s, &line, false).await;
    assert_eq!(
        repo::reflog(&other, "feat/elsewhere").len(),
        1,
        "it was made"
    );
    let got = sea.read_as(&sea.base);
    assert!(got.in_flight.is_empty(), "{got:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_landing_on_the_owners_word_with_no_branch_here_is_told_from_its_row() {
    let sea = sea();
    git(&sea.repo, &["commit", "-q", "--allow-empty", "-m", "asked"]);
    let merge = git(&sea.repo, &["rev-parse", "HEAD"]).trim().to_string();
    let row = json!({"branch": "asked/1", "head": merge, "merge": merge, "title": "Ring the bell",
                     "session": "ses_1"});
    let row = LedgerRow::named(super::scan::OWNER_LANDED, None, None, row);
    sea.r.core.store.append_ledger(&row).unwrap();
    let got = sea.one();
    assert_eq!(
        (got.stage, got.title.as_str()),
        (Stage::Merged, "Ring the bell")
    );
    sea.started(&merge);
    let got = sea.read_as(&merge);
    assert_eq!(got.finished[0].stage, Stage::Live);

    // A build with no stamp: that it is merged is known, and whether it is live is said not to be.
    let got = sea.r.core.changes_as(None, now_unix_ms()).unwrap();
    let row = &got.in_flight[0];
    assert_eq!(row.stage, Stage::Merged);
    assert!(row.note.as_deref().unwrap().contains("not known"));
}

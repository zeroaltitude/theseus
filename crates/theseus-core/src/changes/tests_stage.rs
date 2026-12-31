//! The stage from what was found, rule by rule, and the case nothing answers (`stage::place`).

use serde_json::json;
use theseus_kernel::{ExecState, Wake};
use theseus_protocol::rsi::SelfPipelineItem;
use theseus_protocol::work::changes::{ChangeRow, ChangeStage as Stage, ChangeWaits as Waits};

use super::asked::{Asked, Entry};
use super::looped::{queued, Book};
use super::stage::{place, Bundle, Found, Held, Landing, Placed, Review, Running, Worker};

const MIN: u64 = 60_000;

fn worker(state: ExecState, started_ms: u64) -> Worker {
    Worker {
        session: format!("ses_{started_ms}"),
        task: true,
        state,
        wake: None,
        waits_for: None,
        started_ms,
        ended_ms: state.is_terminal().then_some(started_ms + 10 * MIN),
    }
}

fn review(at_ms: u64, ended_ms: Option<u64>, passed: Option<bool>) -> Review {
    Review {
        at_ms,
        ended_ms,
        passed,
        title: "Check the tide table".into(),
    }
}

/// One task that ended at minute 10, its commit at minute 9, on no main and in no build.
fn done() -> Found {
    Found {
        workers: vec![worker(ExecState::Complete, 0)],
        reviews: vec![],
        running: None,
        commits: vec![9 * MIN],
        live: Held::No,
        main: Held::No,
        installing: None,
        landing: None,
        bundle: None,
    }
}

fn open() -> Found {
    Found {
        workers: vec![worker(ExecState::Running, 0)],
        ..done()
    }
}

fn at(f: &Found) -> Placed {
    place(f).expect("a change")
}

fn stage(f: &Found) -> Stage {
    at(f).stage
}

#[test]
fn an_open_task_works_and_says_what_it_waits_on() {
    let p = at(&open());
    assert_eq!((p.stage, p.since_ms), (Stage::Working, Some(0)));
    assert_eq!(p.waits, None);
    let waits = |state, wake, waits_for: Option<&str>| {
        let mut f = open();
        f.workers[0].state = state;
        f.workers[0].wake = wake;
        f.workers[0].waits_for = waits_for.map(str::to_string);
        at(&f).waits
    };
    let owner = Some((Waits::Owner, "the owner".to_string()));
    let ask = Wake::Confirm {
        confirm_id: "c".into(),
    };
    assert_eq!(waits(ExecState::Waiting, Some(ask), None), owner);
    assert_eq!(waits(ExecState::Blocked, None, None), owner);
    let other = Wake::Execution {
        execution_id: "e".into(),
    };
    assert_eq!(
        waits(ExecState::Waiting, Some(other), Some("Paint the pier")),
        Some((Waits::Change, "Paint the pier".into()))
    );
    // A job it waits for is no wait of its own: the job's stage says it.
    let job = Wake::Actions {
        correlation_ids: vec![],
    };
    assert_eq!(waits(ExecState::Waiting, Some(job), None), None);
}

#[test]
fn a_job_that_runs_is_the_stage() {
    let with = |build| {
        at(&Found {
            running: Some(Running {
                build,
                whole: false,
                since_ms: 5 * MIN,
            }),
            ..open()
        })
    };
    assert_eq!(with(true).stage, Stage::Building);
    assert_eq!(with(false).stage, Stage::Testing);
    assert_eq!(with(false).since_ms, Some(5 * MIN));
    assert_eq!(with(true).waits, Some((Waits::Build, "a build".into())));
}

#[test]
fn a_review_that_has_not_ended_is_a_review_and_names_its_round() {
    let mut f = done();
    f.reviews = vec![review(11 * MIN, None, None)];
    let p = at(&f);
    assert_eq!((p.stage, p.round), (Stage::InReview, Some(1)));
    assert_eq!(p.since_ms, Some(11 * MIN));
    assert_eq!(
        p.waits,
        Some((Waits::Review, "Check the tide table".into()))
    );
    // After one that ended, it is the second.
    f.reviews.insert(0, review(1, Some(10 * MIN), Some(false)));
    assert_eq!(at(&f).round, Some(2));
}

#[test]
fn work_after_a_review_fixes_what_it_found() {
    let mut f = done();
    f.reviews = vec![review(11 * MIN, Some(20 * MIN), None)];
    f.workers.push(worker(ExecState::Running, 21 * MIN));
    let p = at(&f);
    assert_eq!((p.stage, p.round), (Stage::Fixing, Some(1)));
    assert_eq!(p.since_ms, Some(21 * MIN));
    // Its build says building, and still which round it is.
    f.running = Some(Running {
        build: true,
        whole: false,
        since_ms: 22 * MIN,
    });
    assert_eq!((stage(&f), at(&f).round), (Stage::Building, Some(1)));
    // A task that was open before the review ended has shown nothing of a fix.
    let mut f = open();
    f.reviews = vec![review(MIN, Some(20 * MIN), None)];
    assert_eq!(stage(&f), Stage::Working);
}

#[test]
fn a_review_that_ended_is_told_by_its_form_alone() {
    let after = |passed, commits: Vec<u64>| {
        let mut f = done();
        f.reviews = vec![review(11 * MIN, Some(20 * MIN), passed)];
        f.commits = commits;
        at(&f)
    };
    assert_eq!(after(Some(true), vec![9 * MIN]).stage, Stage::Ready);
    let failed = after(Some(false), vec![9 * MIN]);
    assert_eq!((failed.stage, failed.round), (Stage::Fixing, Some(1)));
    assert!(failed.waits.unwrap().1.contains("somebody to fix"));
    // No form: what it found is not known, whatever its report says.
    let unsaid = after(None, vec![9 * MIN]);
    assert_eq!(unsaid.stage, Stage::NotKnown);
    assert!(unsaid.note.unwrap().contains("not on record"));
    // A commit after it is evidence.
    let fixed = after(Some(false), vec![9 * MIN, 25 * MIN]);
    assert_eq!(fixed.stage, Stage::Ready);
    assert!(fixed.note.unwrap().contains("not reviewed again"));
}

#[test]
fn a_task_that_ended_leaves_it_ready_failed_or_stopped() {
    let p = at(&done());
    assert_eq!((p.stage, p.since_ms), (Stage::Ready, Some(10 * MIN)));
    assert_eq!(p.waits.unwrap().0, Waits::Landing);
    let ended = |state| {
        stage(&Found {
            workers: vec![worker(state, 0)],
            ..done()
        })
    };
    assert_eq!(ended(ExecState::Failed), Stage::Failed);
    assert_eq!(ended(ExecState::Cancelled), Stage::Stopped);
    assert_eq!(ended(ExecState::BudgetExhausted), Stage::Stopped);
    let f = Found {
        landing: Some(Landing::Stopped("its gate failed".into())),
        ..done()
    };
    assert_eq!(stage(&f), Stage::Stopped);
    assert!(at(&f).note.unwrap().contains("its gate failed"));
}

#[test]
fn a_commit_on_its_way_is_read_from_git_before_anything_else() {
    // Whatever its tasks do: an open one, a failed one.
    for f in [open(), done()] {
        let f = |live, main, installing| Found {
            live,
            main,
            installing,
            ..f.clone()
        };
        let yes = |t| Held::Yes(Some(t));
        let live = at(&f(yes(9), yes(5), Some(Some(7))));
        assert_eq!((live.stage, live.since_ms), (Stage::Live, Some(9)));
        assert_eq!(live.waits, None);
        let going = at(&f(Held::No, yes(5), Some(Some(7))));
        assert_eq!((going.stage, going.since_ms), (Stage::Installing, Some(7)));
        let merged = at(&f(Held::No, yes(5), None));
        assert_eq!((merged.stage, merged.since_ms), (Stage::Merged, Some(5)));
        assert_eq!(merged.waits.unwrap().0, Waits::Install);
        // A build that does not name its commit: merged is known, live is not.
        let blind = at(&f(Held::Unknown("no stamp".into()), yes(5), None));
        assert_eq!(blind.stage, Stage::Merged);
        assert!(blind.note.unwrap().contains("not known: no stamp"));
    }
    let f = Found {
        landing: Some(Landing::Pushing),
        ..done()
    };
    assert_eq!(stage(&f), Stage::Merging);
}

#[test]
fn a_change_in_a_bundle_integrates_and_then_has_the_full_test() {
    let with = |job: Option<(bool, bool)>| Found {
        bundle: Some(Bundle {
            since_ms: 12 * MIN,
            others: 2,
            running: job.map(|(build, whole)| Running {
                build,
                whole,
                since_ms: 14 * MIN,
            }),
        }),
        ..done()
    };
    let p = at(&with(None));
    assert_eq!((p.stage, p.since_ms), (Stage::Integrating, Some(12 * MIN)));
    assert!(p.note.unwrap().contains("2 other changes"));
    let p = at(&with(Some((true, false))));
    assert_eq!(p.stage, Stage::Integrating);
    assert_eq!(p.waits.unwrap().1, "the bundle's build");
    let p = at(&with(Some((false, true))));
    assert_eq!((p.stage, p.since_ms), (Stage::FullTest, Some(14 * MIN)));
    // Main has it: the bundle landed.
    let f = Found {
        main: Held::Yes(None),
        ..with(None)
    };
    assert_eq!(stage(&f), Stage::Merged);
}

#[test]
fn what_the_record_cannot_say_is_not_known() {
    // A conversation committed: nothing says it is finished.
    let mut f = open();
    f.workers[0].task = false;
    let p = at(&f);
    assert_eq!((p.stage, p.since_ms), (Stage::NotKnown, Some(9 * MIN)));
    assert!(p.note.unwrap().contains("nothing on record"));
    // It went on after the task ended.
    let mut f = done();
    f.commits.push(12 * MIN);
    assert_eq!(stage(&f), Stage::NotKnown);
    // Main could not be asked: ready, and it says that.
    let mut f = done();
    f.main = Held::Unknown("no main here".into());
    assert_eq!(stage(&f), Stage::Ready);
    assert!(at(&f).note.unwrap().contains("merged is not known"));
}

#[test]
fn a_branch_with_no_commit_and_nobody_at_work_is_no_change() {
    let mut f = done();
    f.commits.clear();
    // A new branch is where main is: that is not a change that is live.
    f.live = Held::Yes(Some(1));
    assert_eq!(place(&f), None);
    f.workers = open().workers;
    assert_eq!(stage(&f), Stage::Working);
}

#[test]
fn the_loops_queues_are_stages() {
    let item = |queue: &str, rejections, fixing: Option<&str>| {
        let i = SelfPipelineItem {
            queue: queue.into(),
            rejections,
            fixing: fixing.map(str::to_string),
            ..SelfPipelineItem::default()
        };
        let p = queued(&i, false);
        (p.stage, p.round)
    };
    assert_eq!(item("building", 0, None), (Stage::Working, None));
    assert_eq!(item("building", 1, None), (Stage::Fixing, Some(1)));
    assert_eq!(item("reviewing", 1, None), (Stage::InReview, Some(2)));
    assert_eq!(item("reviewing", 0, Some("x")).0, Stage::Fixing);
    assert_eq!(item("joining", 0, None), (Stage::Merging, None));
    // Held with nothing asked: nobody goes on with it, and it waits for nobody.
    assert_eq!(item("held", 0, None).0, Stage::Stopped);
    // Red on main and tried again by itself; and what waits for his yes, whatever queue it is in.
    let of = |queue: &str, asks| {
        let i = SelfPipelineItem {
            queue: queue.into(),
            ..SelfPipelineItem::default()
        };
        let p = queued(&i, asks);
        (p.stage, p.waits.map(|(w, _)| w))
    };
    assert_eq!(of("later", false), (Stage::Ready, Some(Waits::Change)));
    for queue in ["joining", "held", "later"] {
        assert_eq!(
            of(queue, true),
            (Stage::Ready, Some(Waits::Owner)),
            "{queue}"
        );
    }
}

/// KEY: a change waits on the owner by an entry of his one list and never without one, and names it: by the card about its item or
/// its branch; else by what its own session asks, where that is what it waits by. What is over waits for nobody.
#[test]
fn a_change_waits_on_him_only_by_an_entry_he_can_answer() {
    let entry = |id: &str, session: &str, item: Option<&str>, branch: Option<&str>| Entry {
        id: id.into(),
        session: session.into(),
        asks: id != "exe_4",
        item: item.map(str::to_string),
        branch: branch.map(str::to_string),
    };
    let asked = Asked(vec![
        entry("act_1", "ses_loop", Some("tsk_sails"), Some("self/sails")),
        entry("act_2", "ses_reef", None, None),
        entry("act_3", "ses_build", None, None),
        entry("exe_4", "ses_old", None, None),
    ]);
    let placed = |id: &str, session: &str, branch: &str, p: Placed| {
        let mut r = ChangeRow {
            session_id: Some(session.into()),
            branch: Some(branch.into()),
            ..super::row(id.into(), "Trim the sails".into(), p)
        };
        asked.place(&mut r);
        (r.stage, r.waits, r.ask)
    };
    let on_him = |stage| Placed::at(stage, None).waits(Waits::Owner, "the owner");
    let yes = |stage, id: &str| (stage, Some(Waits::Owner), Some(id.to_string()));
    // Its card, by the item or by the branch: it is not being merged while that is open.
    let merging = || Placed::at(Stage::Merging, None);
    assert_eq!(
        placed("self:tsk_sails", "", "x", merging()),
        yes(Stage::Ready, "act_1")
    );
    assert_eq!(
        placed("/r:self/sails", "", "self/sails", merging()),
        yes(Stage::Ready, "act_1")
    );
    // Its session's question, where it waits by that; a conversation's question beside a build is not the change's.
    assert_eq!(
        placed("/r:reef", "ses_reef", "reef", on_him(Stage::Working)),
        yes(Stage::Working, "act_2")
    );
    let builds = Placed::at(Stage::Building, None).waits(Waits::Build, "a build");
    assert_eq!(
        placed("/r:reef", "ses_reef", "reef", builds),
        (Stage::Building, Some(Waits::Build), None)
    );
    // The loop's builder works on this change alone: what it asks, the change waits for, and its stage is as it was. A run
    // of it that ended badly is no question about what goes on.
    let works = || Placed::at(Stage::Working, None);
    assert_eq!(
        placed("self:tsk_mast", "ses_build", "x", works()),
        yes(Stage::Working, "act_3")
    );
    assert_eq!(
        placed("self:tsk_mast", "ses_old", "x", works()),
        (Stage::Working, None, None)
    );
    // Said to wait on him with nothing asked: a turn he dismissed, a task parked on input.
    assert_eq!(
        placed("/r:quay", "ses_quay", "quay", on_him(Stage::Working)),
        (Stage::Working, None, None)
    );
    assert_eq!(
        placed("self:tsk_sails", "", "x", Placed::at(Stage::Live, None)),
        (Stage::Live, None, None)
    );
}

/// The landing's book as `rsi::join::direct::landing` writes it.
#[test]
fn the_landings_book_is_read_and_what_does_not_read_is_left_out() {
    let landed = |step: serde_json::Value| {
        json!({"change": {"commit": "c1", "title": "Mend the pier", "session": "ses_1"},
               "tried": {"commit": "m1", "gate": "green"}, "step": step, "installs": 0})
    };
    let steps = [json!("pushing"), json!({"stopped": "red"}), json!("done")];
    let mut all: Vec<_> = steps.map(landed).to_vec();
    all.push(json!({"change": 7}));
    let b = Book::of_value(&json!({ "landed": all }));
    let got: Vec<_> = b.0.iter().map(|e| e.landing.clone()).collect();
    let want = [
        Some(Landing::Pushing),
        Some(Landing::Stopped("red".into())),
        None,
    ];
    assert_eq!(got, want);
    assert!(Book::of_value(&json!(null)).0.is_empty());
}

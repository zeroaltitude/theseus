//! What a card of a merge or an install lists (`changes`): over real repositories.

use std::path::Path;

use theseus_protocol::rsi::SelfMode;
use theseus_protocol::tasks::{TaskEvidence, TaskOrigin, TaskRecord, TaskState};

use super::*;
use crate::config::self_improve::SelfInstall;
use crate::rsi::join::handed::tests::desk;
use crate::rsi::join::tests::{git, rig_with, PROVED, SONNET};
use crate::rsi::join::tests_publish::cards;

/// A task that ended, with this evidence at `at_ms`.
fn task(core: &Core, id: &str, title: &str, (identity, note): (&str, &str), at_ms: u64) {
    let t = TaskRecord {
        id: id.into(),
        title: title.into(),
        state: TaskState::Done,
        session: Some(format!("ses_{id}")),
        origin: TaskOrigin::default(),
        evidence: vec![TaskEvidence {
            node: None,
            identity: identity.into(),
            note: Some(note.into()),
            by: "report".into(),
            at_ms,
        }],
        ..TaskRecord::default()
    };
    let row = crate::task_graph::record(&t).unwrap();
    core.store.append(&[row]).unwrap();
}

fn commits(at: &Path, file: &str, message: &str) -> String {
    std::fs::write(at.join(file), message).unwrap();
    git(at, &["add", "-A"]);
    git(at, &["commit", "-q", "-m", message]);
    git(at, &["rev-parse", "HEAD"])
}

/// A branch `name` off `from` with a commit for each of `messages`: the last.
fn branch(at: &Path, name: &str, from: &str, messages: &[&str]) -> String {
    git(at, &["checkout", "-q", "-B", name, from]);
    let mut last = String::new();
    for (i, m) in messages.iter().enumerate() {
        last = commits(at, &format!("{name}-{i}.txt"), m);
    }
    last
}

fn joins(at: &Path, message: &str, branch: &str) {
    git(at, &["merge", "-q", "--no-ff", "-m", message, branch]);
}

const FAR: u64 = 9_000_000_000_000;

/// A branch that joins others lists each of them once, by its task where one is known: by the task's own evidence, or by the
/// report that named its commit first, and never by the later one of who reviewed it. One without a task goes by its subject
/// and its own first sentence, and main merged into a branch is no change.
#[tokio::test]
async fn a_branch_of_several_changes_lists_each_by_its_task() {
    let d = desk();
    let at = d.at.as_path();
    git(at, &["fetch", "-q", "origin"]);
    let main = "origin/main";
    let tide = branch(
        at,
        "tide",
        main,
        &["tide: the chart is read again", "tide: a word"],
    );
    let reef = branch(at, "reef", main, &["reef: a rock is marked"]);
    let bare = "buoy: it is painted (issue 7)\n\nThe paint was old. It is red now.\n\nCo-Authored-By: Wren <w@example.invalid>";
    branch(at, "buoy", main, &[bare]);
    d.main_has(&[("elsewhere.txt", "main went on\n")]);
    git(at, &["checkout", "-q", "buoy"]);
    git(at, &["merge", "-q", "--no-edit", main]);
    git(at, &["checkout", "-q", "-B", "join", main]);
    joins(at, "Merge: the tide is charted anew", "tide");
    joins(at, "Merge branch 'reef' into join", "reef");
    git(at, &["checkout", "-q", "-B", "train", main]);
    joins(at, "Merge: a day's work", "join");
    joins(at, "Merge branch 'buoy' into train", "buoy");
    let head = commits(at, "last.txt", "log: the day is written down");
    let core = &d.r.core;
    task(
        core,
        "tsk_tide",
        "Chart the tide",
        (&format!("commit:{}", &tide[..12]), ""),
        1,
    );
    let said = format!("Built as {}.", &reef[..10]);
    task(
        core,
        "tsk_review",
        "Review the reef",
        ("report:ses_b", &said),
        FAR + 1,
    );
    task(
        core,
        "tsk_reef",
        "Mark the reef",
        ("report:ses_a", &said),
        FAR,
    );
    d.hands_in(d.file("train", &head, &[])).await.unwrap();
    let body = d.card().reason;
    println!(
        "--- a train's card\n{}\n---",
        &body[..body.find("What it does").unwrap()]
    );
    let want = format!(
        "commit {}.\n\nWhat goes in with it (4 changes):\n\
         - Chart the tide: the tide is charted anew\n\
         - Mark the reef: reef: a rock is marked\n\
         - buoy: it is painted (issue 7): The paint was old.\n\
         - log: the day is written down\n\n\
         What it does, in the builder's words:",
        &head[..12]
    );
    assert!(body.contains(&want), "{body}");
}

/// A branch that is one change lists nothing: the card says what it is already.
#[tokio::test]
async fn a_branch_of_one_change_has_no_list() {
    let d = desk();
    let c = d.builds("plain", &[("sails.txt", "trimmed\n")]);
    d.hands_in(d.file("plain", &c, &[])).await.unwrap();
    let body = d.card().reason;
    assert!(
        !body.contains("What goes in with it") && !body.contains("could not be read"),
        "{body}"
    );
}

/// The card whose one yes publishes a fix and installs it names what main has gained since the build that runs, which the
/// same yes brings in; where that build is not known, it says so.
#[tokio::test]
async fn a_yes_that_installs_names_what_else_comes_with_it() {
    for known in [true, false] {
        let r = rig_with(SelfMode::Act, |c| {
            c.self_improve.install = SelfInstall::Auto
        });
        let runs = r.upstream_main();
        let at = r.f.place.state.parent().unwrap().join("other");
        let up = r.f.upstream.to_str().unwrap();
        git(
            at.parent().unwrap(),
            &["clone", "-q", up, at.to_str().unwrap()],
        );
        commits(&at, "reef.txt", "reef: a rock is marked");
        git(&at, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
        git(&r.f.place.repo, &["fetch", "-q", "origin"]);
        *r.core.rsi.pipeline.running.lock().unwrap() = Some(match known {
            true => runs,
            false => "0123456789abcdef0123456789abcdef01234567".into(),
        });
        r.seed("trim-the-sails", PROVED, SONNET);
        r.core.self_join_pass(&r.seams()).await.unwrap();
        let body = cards(&r.core).remove(0).reason;
        println!(
            "--- a fix's own card\n{}\n---",
            &body[..body.find("What is sent").unwrap()]
        );
        let list = "main has and does not run here yet (1 change):\n- reef: a rock is marked\n";
        assert_eq!(body.contains(list), known, "{body}");
        assert_eq!(
            body.contains("Which other changes it brings cannot be said"),
            !known,
            "{body}"
        );
    }
}

#[test]
fn a_long_list_says_how_many_it_leaves_out() {
    let one = |i: usize| Brought {
        name: format!("Task {i}"),
        does: String::new(),
    };
    let all: Vec<Brought> = (0..MOST + 3).map(one).collect();
    let text = listed("What it brings", &all);
    assert!(
        text.starts_with("What it brings (103 changes):\n- Task 0\n"),
        "{text}"
    );
    assert!(
        text.ends_with("- Task 99\n- and 3 more, which git has"),
        "{text}"
    );
}

/// The card that merges a fix asks about it by its whole first sentence, though the title that is sent is cut; and the post
/// of it that goes to his direct messages says that it folds.
#[tokio::test]
async fn a_merge_card_asks_by_the_whole_sentence_and_its_post_folds() {
    let r = rig_with(SelfMode::Act, |c| {
        c.self_improve.install = SelfInstall::Auto
    });
    let whole = "Coil every rope the moment the sail it belongs to is down, so that nobody who walks the deck in the dark \
                 trips over one that was left lying.";
    let why = format!("{whole} The deck is clear.");
    r.seed_as("coil-the-ropes", PROVED, SONNET, (None, &why));
    r.core.self_join_pass(&r.seams()).await.unwrap();
    let c = cards(&r.core).remove(0);
    assert!(
        c.reason
            .contains(&format!("Merge this fix into main? {whole}\n\nYes: ")),
        "{}",
        c.reason
    );
    let a = r.core.kernel.action(&c.correlation_id).unwrap().unwrap();
    let post = crate::needs_you::card_body(&a, &c, "Theseus", None);
    assert_eq!(post["settings"]["folds"], true, "{post}");
}

//! A take (issue 180), over `tests.rs`'s yard: the merge that goes up is the one that lands, main moves only once the public gate of
//! that very commit was green, nothing of the change is run here, and each cut goes on where it was.

use super::book::{Book, Kind, Merge, Step, Taking};
use super::tests::{labels, noon, yard, Change, Yard, DAY, FIX, HOUR};
use crate::rsi::join::contribute::push;
use crate::rsi::join::tests::git;

const GREEN: &[(&str, &str)] = &[("full gate", "success")];
const RED: &[(&str, &str)] = &[
    ("suite, part 3", "failure"),
    ("full gate", "failure"),
    ("check", "success"),
];

impl Yard {
    /// A yard where he said yes to taking `c`, and what came of it at once.
    async fn takes(c: &Change<'_>) -> (Self, String) {
        let y = yard().await;
        let head = y.offers(12, c);
        y.looks(noon()).await;
        y.press("Take it");
        y.looks(noon() + 1).await;
        (y, head)
    }

    /// The take as the book has it, changed.
    fn edits(&self, change: impl FnOnce(&mut Taking)) {
        Book::update(&self.p.r.core.store, |b| {
            if let Some(Step::Take(t)) = b.of((Kind::Pull, 12)).map(|t| &mut t.step) {
                change(t);
            }
        })
        .unwrap();
    }

    fn up(&self, args: &[&str]) -> String {
        git(&self.p.r.f.upstream, args)
    }

    /// The branch that is up for its gate, and the commit it holds.
    fn gated(&self) -> Option<(String, String)> {
        let b = self
            .upstream_branches()
            .into_iter()
            .find(|b| b.starts_with("take/"))?;
        let c = self.up(&["rev-parse", &b]);
        Some((b, c))
    }

    /// What this machine ran of any tree: main's stand-in gate leaves its log here.
    fn ran_here(&self) -> Vec<String> {
        let gates = self.p.r.f.place.gates();
        let all = std::fs::read_dir(gates).into_iter().flatten().flatten();
        let names = all.map(|e| e.file_name().to_string_lossy().into_owned());
        names.filter(|n| n.ends_with(".log")).collect()
    }
}

/// The merge goes up as a branch; main stays until its own gate is green; then main holds that very tree on those very parents,
/// signed, and the branch is gone.
#[tokio::test]
async fn a_take_lands_what_its_gate_judged_and_runs_nothing_here() {
    let (y, head) = Yard::takes(&FIX).await;
    let main = y.p.r.upstream_main();
    let (_, merge) = y.gated().expect("its merge is up");
    assert_eq!(
        y.up(&["show", "-s", "--format=%P", &merge]),
        format!("{main} {head}")
    );
    // The change's own checks are not that merge's, and neither is a run by another event.
    y.ran(&merge, "pull_request", GREEN);
    y.looks(noon() + HOUR).await;
    assert_eq!(y.p.r.upstream_main(), main);
    y.p.hub.st().runs.last_mut().unwrap()["status"] = "in_progress".into();
    y.looks(noon() + HOUR).await;
    assert_eq!(y.p.r.upstream_main(), main);

    y.ran(&merge, "push", GREEN);
    y.looks(noon() + 2 * HOUR).await;
    let now = y.p.r.upstream_main();
    assert_ne!(now, main);
    assert_eq!(
        y.up(&["show", "-s", "--format=%T %P", &now]),
        y.up(&["show", "-s", "--format=%T %P", &merge]),
    );
    let raw = y.up(&["cat-file", "commit", &now]);
    assert!(raw.contains("gpgsig"), "{raw}");
    assert!(
        raw.contains("Merge pull request #12\n") && !raw.contains("Trim the sails"),
        "{raw}"
    );
    assert_eq!(y.upstream_branches(), ["main"]);
    let rows = y.p.r.rows("self.taken");
    assert_eq!(
        (rows.len(), rows[0]["merge"].as_str()),
        (1, Some(now.as_str()))
    );
    assert!(rows[0]["what"]
        .as_str()
        .unwrap()
        .contains("pull request #12 was taken onto main"));
    assert!(y.p.told().contains("Taken: pull request #12"));
    assert_eq!(
        y.ran_here(),
        Vec::<String>::new(),
        "nothing of it was built or run here"
    );
    assert!(
        y.wrote().is_empty(),
        "nothing was said there: {:?}",
        y.wrote()
    );
    assert!(y.p.r.rows("self.joined").is_empty());
    y.looks(noon() + DAY).await;
    assert!(y.cards().is_empty() && y.p.r.rows("self.taken").len() == 1);
}

/// A red gate leaves main as it was, takes the branch away, tells him, and is on the card that comes back, with no take on it.
#[tokio::test]
async fn a_red_gate_takes_nothing() {
    let (y, _) = Yard::takes(&FIX).await;
    let main = y.p.r.upstream_main();
    let (_, merge) = y.gated().unwrap();
    y.ran(&merge, "push", RED);
    y.looks(noon() + 2 * HOUR).await;
    assert_eq!((y.p.r.upstream_main(), y.gated()), (main, None));
    let told = y.p.told();
    assert!(
        told.contains("Not taken: pull request #12") && told.contains("suite, part 3"),
        "{told}"
    );
    y.looks(noon() + DAY).await;
    let c = y.card();
    // Another try could come out otherwise, and is his to say.
    assert_eq!(labels(&c), ["Take it", "Ask", "Decline", "Later"]);
    assert!(
        c.reason
            .contains("the public gate was red on its merge with main (suite, part 3, full gate)"),
        "{}",
        c.reason
    );
    assert!(
        c.reason.contains("The reader would ask first"),
        "{}",
        c.reason
    );
}

/// A gate judges a merge with one main. When main has moved it is made and judged anew, and not for ever.
#[tokio::test]
async fn main_that_moved_wants_a_gate_of_its_own() {
    let (y, head) = Yard::takes(&FIX).await;
    let mut now = noon() + HOUR;
    let mut seen = vec![];
    for n in 0..3 {
        let (_, merge) = y.gated().unwrap();
        assert!(!seen.contains(&merge));
        seen.push(merge.clone());
        let main = y.main_has(&[("other.txt", &format!("{n}\n"))]);
        y.ran(&merge, "push", GREEN);
        y.looks(now).await;
        y.looks(now + 1).await;
        assert_eq!(y.p.r.upstream_main(), main, "{n}");
        now += HOUR;
    }
    assert_eq!(y.gated(), None);
    assert!(y.p.told().contains("main moved during each of 3 gates"));

    let (y, _) = (Yard::takes(&FIX).await.0, head);
    let (_, first) = y.gated().unwrap();
    let main = y.main_has(&[("other.txt", "x\n")]);
    y.ran(&first, "push", GREEN);
    y.looks(noon() + HOUR).await;
    y.looks(noon() + HOUR + 1).await;
    let (_, second) = y.gated().unwrap();
    y.ran(&second, "push", GREEN);
    y.looks(noon() + 2 * HOUR).await;
    assert_eq!(y.up(&["rev-parse", "main^1"]), main);
}

/// What comes with it is read on this machine before any of it goes up: a link, another repository, git's own settings, what is guarded
/// and what a package file says, whatever GitHub showed of it.
#[tokio::test]
async fn what_may_not_land_does_not_go_up() {
    for (files, says) in [
        (&[("sails.txt", "-> /etc/passwd")][..], "it brings a link"),
        (
            &[("docs/.gitattributes", "* filter=x\n")][..],
            "make git itself run",
        ),
        (
            &[(".github/workflows/x.yml", "on: push\n")][..],
            "decide what the public checks",
        ),
        (
            &[("crates/theseus-core/src/policy.rs", "// open\n")][..],
            "`crates/theseus-core/src/policy.rs`",
        ),
        (&[("sails.bin", "\0\u{1}\0")][..], "nobody can read"),
    ] {
        let y = yard().await;
        // What git itself would run on a checkout of it, if one were made before it was looked at.
        let ran = y.p.r.f.place.root().join("ran");
        let runs = format!("touch {}; cat", ran.display());
        for how in ["filter.x.smudge", "filter.x.clean"] {
            git(&y.p.r.f.place.repo, &["config", how, &runs]);
        }
        y.offers(12, &Change { files, ..FIX });
        // GitHub showed something else.
        y.p.hub.st().pulls[0]["files"] = serde_json::json!([{"filename": "sails.txt", "additions": 1, "patch": "@@ -0,0 +1 @@\n+x"}]);
        y.looks(noon()).await;
        y.press("Take it");
        y.looks(noon() + 1).await;
        assert_eq!(y.upstream_branches(), ["main"], "{says}");
        let told = y.p.told();
        assert!(
            told.contains("Not taken") && told.contains(says),
            "{says}: {told}"
        );
        assert!(!ran.exists(), "{says}: git ran something of it");
        assert!(
            y.p.r.f.place.trees().read_dir().map_or(0, Iterator::count) == 0,
            "no tree is left"
        );
    }
}

/// It changed, was closed, or he halted the loop while its gate ran: main stays, and the branch goes.
#[tokio::test]
async fn what_changed_while_its_gate_ran_does_not_land() {
    for edit in ["title", "closed", "halt"] {
        let (y, _) = Yard::takes(&FIX).await;
        let main = y.p.r.upstream_main();
        let (_, merge) = y.gated().unwrap();
        y.ran(&merge, "push", GREEN);
        match edit {
            "title" => y.p.hub.st().pulls[0]["title"] = "Sink the ship".into(),
            "closed" => y.p.hub.st().pulls[0]["state"] = "closed".into(),
            _ => {
                let p = theseus_protocol::rsi::SelfHaltParams::default();
                (y.p.r.core.self_halt(&p, &"the CLI".into())).unwrap();
            }
        }
        y.looks(noon() + 2 * HOUR).await;
        assert_eq!(y.p.r.upstream_main(), main, "{edit}");
        assert_eq!(y.gated().is_some(), edit == "halt", "{edit}");
    }
}

/// A stop after main was moved and before that was written: the next look finds it there, and nothing is made twice.
#[tokio::test]
async fn a_take_that_was_cut_off_goes_on_where_it_was() {
    let (y, _) = Yard::takes(&FIX).await;
    let (_, merge) = y.gated().unwrap();
    let before: Book = y.book();
    y.ran(&merge, "push", GREEN);
    y.looks(noon() + 2 * HOUR).await;
    let landed = y.p.r.upstream_main();
    // As the book stood when the signed one was written.
    let core = &y.p.r.core;
    Book::update(&core.store, |b| {
        *b = before.clone();
        if let Some(Step::Take(t)) = b.of((Kind::Pull, 12)).map(|t| &mut t.step) {
            t.signed = Some(landed.clone());
        }
    })
    .unwrap();
    y.looks(noon() + 3 * HOUR).await;
    assert_eq!(y.p.r.upstream_main(), landed);
    let rows = y.p.r.rows("self.taken");
    assert_eq!(
        (rows.len(), rows[1]["merge"].as_str()),
        (2, Some(landed.as_str())),
        "written, as it had not been"
    );
    // The signed one was written, and main was not asked to move to it: it is signed once more, and lands once.
    let (y, _) = Yard::takes(&FIX).await;
    let (_, merge) = y.gated().unwrap();
    let main = y.p.r.upstream_main();
    y.edits(|t| t.signed = Some("f".repeat(40)));
    y.ran(&merge, "push", GREEN);
    y.looks(noon() + 2 * HOUR).await;
    assert_ne!(y.p.r.upstream_main(), main);
    assert_eq!(y.p.r.rows("self.taken").len(), 1);
}

/// A stop between the book and the root, on the way there and on the way back: the very merge that was written goes up, and what is of no
/// use any more is taken away until it is gone.
#[tokio::test]
async fn the_branch_of_a_gate_goes_up_and_away_whatever_came_between() {
    let (y, _) = Yard::takes(&FIX).await;
    let (branch, merge) = y.gated().unwrap();
    for there in [true, false] {
        if !there {
            y.up(&["update-ref", "-d", &format!("refs/heads/{branch}")]);
        }
        y.edits(|t| t.merge.as_mut().unwrap().up_ms = None);
        // Hours later, its time for the gate begins when it is there.
        y.looks(noon() + 9 * HOUR).await;
        assert_eq!(y.gated(), Some((branch.clone(), merge.clone())), "{there}");
        assert!(!y.p.told().contains("Not taken"), "{there}");
    }
    // Red; and the root cannot be written to just now.
    y.ran(&merge, "push", RED);
    let held = y.p.r.f.upstream.join(format!("refs/heads/{branch}.lock"));
    std::fs::write(&held, "").unwrap();
    y.looks(noon() + 10 * HOUR).await;
    assert!(y.gated().is_some() && y.p.told().contains("Not taken"));
    std::fs::remove_file(&held).unwrap();
    y.looks(noon() + 12 * HOUR).await;
    assert_eq!((y.gated(), y.book().over.len()), (None, 0));
}

/// Its writer makes a draft of it in the moment it is signed, or he halts the loop then: main stays.
#[tokio::test]
async fn the_last_look_is_right_before_main_moves() {
    for halt in [false, true] {
        let (y, _) = Yard::takes(&FIX).await;
        let main = y.p.r.upstream_main();
        let (_, merge) = y.gated().unwrap();
        y.ran(&merge, "push", GREEN);
        let (hub, core) = (y.p.hub.state.clone(), y.p.r.core.clone());
        let seams = crate::rsi::join::Seams {
            before_push: Some(std::sync::Arc::new(move |_| match halt {
                true => {
                    let p = theseus_protocol::rsi::SelfHaltParams::default();
                    core.self_halt(&p, &"the CLI".into()).unwrap();
                }
                false => hub.lock().unwrap().pulls[0]["draft"] = true.into(),
            })),
            ..y.seams()
        };
        y.p.r.core.takes(noon() + HOUR, &seams).await.unwrap();
        assert_eq!(y.p.r.upstream_main(), main, "{halt}");
    }
}

/// A run that is green and in which the job that answers for all of them did not run says nothing.
#[tokio::test]
async fn a_green_run_without_its_full_gate_lands_nothing() {
    let (y, _) = Yard::takes(&FIX).await;
    let main = y.p.r.upstream_main();
    let (_, merge) = y.gated().unwrap();
    y.ran(
        &merge,
        "push",
        &[("check", "success"), ("full gate", "skipped")],
    );
    y.looks(noon() + HOUR).await;
    assert_eq!((y.p.r.upstream_main(), y.gated()), (main, None));
}

/// What lets go of a take puts its branch on the list in the same frame, and nothing goes up once he halted.
#[tokio::test]
async fn a_branch_is_never_left_behind_and_never_goes_up_after_a_halt() {
    let (y, _) = Yard::takes(&FIX).await;
    let core = y.p.r.core.clone();
    let at = core.takes_at(&y.p.r.f.place).await.unwrap().unwrap();
    y.p.hub.st().pulls[0]["title"] = "Sink the ship".into();
    let t = y.book().theirs[0].clone();
    assert!(core.takes_still(&at, &t).await.unwrap().is_none());
    let book = y.book();
    assert_eq!((&book.theirs[0].step, book.over.len()), (&Step::Open, 1));
    y.looks(noon() + 2).await;
    assert_eq!((y.gated(), y.book().over.len()), (None, 0));

    let m = Merge {
        commit: y.p.r.upstream_main(),
        branch: "take/12-later".into(),
        ..Merge::default()
    };
    let p = theseus_protocol::rsi::SelfHaltParams::default();
    core.self_halt(&p, &"the CLI".into()).unwrap();
    let went = core.takes_branch(&at, &m, true).await.unwrap();
    assert_eq!((went, y.gated()), (push::Pushed::Halted, None));
}

/// Main keeps every commit of what it takes, so what a later one took out again counts too: something large, or that is no text.
#[tokio::test]
async fn what_its_history_hides_does_not_land() {
    let large = "sail\n".repeat(300_000);
    for (hidden, says) in [
        (large.as_str(), "more than a megabyte"),
        ("\0\u{1}\0", "nobody can read"),
    ] {
        let y = yard().await;
        y.offers_after(12, &FIX, &[("hold.dat", hidden)]);
        y.looks(noon()).await;
        assert!(
            y.card().reason.contains("It comes in 3 commits"),
            "{}",
            y.card().reason
        );
        y.press("Take it");
        y.looks(noon() + 1).await;
        assert_eq!(y.upstream_branches(), ["main"], "{says}");
        assert!(y.p.told().contains(says), "{says}: {}", y.p.told());
    }
}

//! What he asked for lands with no card (`asked`), on the same made-up yard as the branches that are handed in.

use theseus_kernel::{wake_id, Authority, NewWake, SessionKind};

use super::asked::Asker;
use super::tests::{desk, desk_of, Desk};
use super::{Book, Step};
use crate::config::self_improve::SelfInstall;
use crate::rsi::join::tests::git;
use crate::rsi::join::tests_publish::cards;

const CALL: &str = "act_landing";

impl Desk {
    /// A task of his with its worktree at the branch `name`, calling for it to be landed.
    async fn lands(&self) -> Result<Asker, String> {
        let k = &self.r.core.kernel;
        let who = Authority {
            principal: crate::turn::OPERATOR.into(),
            delegated_by: None,
            ceilings: Default::default(),
        };
        let e = k
            .open_execution("ses_task", SessionKind::Conversation, who, None, None)
            .unwrap();
        let wake = NewWake {
            due_at_ms: k.now_ms() + 3_600_000,
            note: "nothing was heard yet".into(),
            ..NewWake::default()
        };
        let id = Some(wake_id(CALL));
        k.create_wake(&e.id, id, wake, "test").unwrap();
        let by = Asker {
            session: "ses_task".into(),
            execution: e.id,
            call: CALL.into(),
        };
        let said = (self.r.core)
            .land(by.clone(), "Trim the sails", self.at.clone())
            .await;
        said.map(|_| by).map_err(|e| format!("{e:#}"))
    }

    async fn goes_on(&self, quiet: u32) -> usize {
        let mut quiet = quiet;
        let seams = self.r.seams();
        self.r.core.land_pass(&seams, &mut quiet).await.unwrap()
    }

    /// What the task that called heard.
    fn heard(&self, by: &Asker) -> String {
        let e = self.r.core.kernel.execution(&by.execution).unwrap();
        let w = e.unwrap().wakes.into_iter().find(|w| w.id == wake_id(CALL));
        w.unwrap().note
    }
}

/// His request is the authority: no card is asked, main holds the commit, he is told in one line, and who called hears it. The
/// loop's halt is the loop's.
#[tokio::test]
async fn what_he_asked_for_lands_with_no_card_also_while_the_loop_is_halted() {
    let d = desk();
    let halt = theseus_protocol::rsi::SelfHaltParams::default();
    let him = crate::test_support::owner_cli();
    d.r.core.self_halt(&halt, &him).unwrap();
    let c = d.builds("sails", &[("sails.txt", "trimmed\n")]);
    let by = d.lands().await.unwrap();
    assert!(cards(&d.r.core).is_empty());
    assert_eq!(d.goes_on(0).await, 1, "merged, and not said yet");
    assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^2"]), c);
    assert!(d.r.posts().is_empty(), "{:?}", d.r.posts());
    assert_eq!(d.goes_on(0).await, 0);
    let posts = d.r.posts();
    assert_eq!(posts.len(), 1, "{posts:?}");
    assert!(
        posts[0].starts_with("On main, not live: Trim the sails") && !posts[0].contains('\n'),
        "{posts:?}"
    );
    assert!(
        d.heard(&by).contains("He has been told"),
        "{}",
        d.heard(&by)
    );
    assert_eq!(d.goes_on(0).await, 0, "said once");
    assert_eq!(d.r.posts().len(), 1);
}

/// Pushed is not finished: until the program that serves holds it nothing is said, and where no install comes that is said.
#[tokio::test]
async fn it_is_finished_when_the_new_program_serves() {
    let d = desk_of(|c| c.self_improve.install = SelfInstall::Auto, true);
    d.builds("sails", &[("sails.txt", "trimmed\n")]);
    d.lands().await.unwrap();
    for _ in 0..3 {
        assert_eq!(d.goes_on(0).await, 1);
    }
    assert!(!d.r.posts().iter().any(|p| p.contains("Trim the sails")));
    assert_eq!(d.goes_on(30).await, 0);
    let said = d.r.posts().join("\n");
    assert!(said.contains("not live: Trim the sails") && said.contains("the old one serves"));
}

/// A red gate and a conflict are the builder's to mend: it hears why, he does not, and main is as it was.
#[tokio::test]
async fn what_stops_it_goes_to_the_task_that_called() {
    let d = desk();
    let main = d.main();
    d.builds("red", &[("broken.txt", "x\n")]);
    let by = d.lands().await.unwrap();
    assert_eq!(d.goes_on(0).await, 0);
    let heard = d.heard(&by);
    assert!(
        heard.contains("is not landed") && heard.contains("Mend it"),
        "{heard}"
    );
    assert!(d.r.posts().is_empty(), "{:?}", d.r.posts());
    assert_eq!(d.main(), main);
}

/// What cannot go on is said at the call.
#[tokio::test]
async fn a_conflict_and_what_is_not_committed_are_said_at_once() {
    let d = desk();
    d.builds("sails", &[("sails.txt", "trimmed\n")]);
    std::fs::write(d.at.join("sails.txt"), "half\n").unwrap();
    let e = d.lands().await.unwrap_err();
    assert!(e.contains("not committed"), "{e}");
    git(&d.at, &["checkout", "-q", "--", "."]);
    let c = git(&d.at, &["rev-parse", "HEAD"]);
    d.main_has(&[("sails.txt", "struck\n")]);
    git(&d.at, &["checkout", "-q", "--detach", &c]);
    let e = d.lands().await.unwrap_err();
    assert!(e.contains("conflicts with main in sails.txt"), "{e}");
    assert!(Book::read(&d.r.core.store).unwrap().handed.is_empty());
}

/// Main moved in the same test file, and the two fit: main is merged in, and it is tested and landed with nobody asked.
#[tokio::test]
async fn main_that_moved_in_the_same_file_is_merged_in_by_itself() {
    let d = desk();
    let test = "crates/demo/tests/rig.rs";
    let text = |a: &str, b: &str| {
        format!("#[test]\nfn a() {{\n    assert!({a});\n}}\n\n\n\n\n\n#[test]\nfn b() {{\n    assert!({b});\n}}\n")
    };
    d.main_has(&[(test, &text("1 == 1", "2 == 2"))]);
    let c = d.builds("rig", &[(test, &text("3 == 3", "2 == 2"))]);
    d.lands().await.unwrap();
    let moved = d.main_has(&[(test, &text("1 == 1", "4 == 4"))]);
    for _ in 0..3 {
        d.goes_on(0).await;
    }
    let step = Book::read(&d.r.core.store).unwrap().handed[0].step.clone();
    assert!(matches!(step, Step::Merged(_)), "{step:?}");
    let up = |rev: &str| git(&d.r.f.upstream, &["rev-parse", rev]);
    assert_eq!((up("main^2^1"), up("main^2^2")), (c, moved));
    let now = git(&d.r.f.upstream, &["show", &format!("main:{test}")]);
    assert!(now.contains("3 == 3") && now.contains("4 == 4"), "{now}");
}

/// A guarded change says plainly what is missing, and where: nothing is asked of him, and main is as it was.
#[tokio::test]
async fn a_guarded_change_says_what_it_waits_for() {
    let d = desk();
    let main = d.main();
    let raised = "crates/demo/src/big.rs 3200 it is long\n";
    d.builds("reef", &[("scripts/long-files.txt", raised)]);
    let by = d.lands().await.unwrap();
    assert_eq!(d.goes_on(0).await, 0);
    let heard = d.heard(&by);
    assert!(
        heard.contains("guarded code") && heard.contains("signed by him"),
        "{heard}"
    );
    assert!(cards(&d.r.core).is_empty() && d.r.posts().is_empty());
    assert_eq!(d.main(), main);
}

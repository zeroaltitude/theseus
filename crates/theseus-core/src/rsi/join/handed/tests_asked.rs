//! What he asked for lands with no card (`asked`), on the same made-up yard as the branches that are handed in.

use serde_json::Value;
use theseus_kernel::{wake_id, Authority, NewWake, SessionKind};
use theseus_protocol::work::changes::ChangeStage;

use super::asked::{Asker, LAND};
use super::tests::{desk, desk_of, Desk};
use super::{Book, Step};
use crate::config::self_improve::SelfInstall;
use crate::node::{Body, Node};
use crate::rsi::join::install::{Installer, Started};
use crate::rsi::join::tests::git;
use crate::rsi::join::tests_publish::cards;
use crate::rsi::join::Seams;
use crate::rsi::tree::Place;

const CALL: &str = "act_landing";

/// The row of a daemon that started with the build `commit`.
pub(super) fn started(core: &crate::rpc::Core, commit: &str) {
    let build = serde_json::json!({"build": {"version": "t", "commit": commit}});
    let kind = theseus_protocol::LedgerKind::ServerStarted;
    let row = crate::ledger::LedgerRow::new(kind, None, None, build);
    core.store.append_ledger(&row).unwrap();
}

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
        let id = wake_id(&by.call);
        let w = e.unwrap().wakes.into_iter().find(|w| w.id == id);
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
    // How the work stands has it from the call on: on its way, then on main, then landed (`changes::looped`).
    let stands = |running: &str| {
        let c =
            d.r.core
                .changes_as(Some(running.into()), theseus_protocol::now_unix_ms());
        let c = c.unwrap();
        (c.in_flight.into_iter().chain(c.finished))
            .filter(|r| r.title == "Trim the sails")
            .map(|r| r.stage)
            .collect::<Vec<_>>()
    };
    let old = d.main();
    assert_eq!(stands(&old), [ChangeStage::Merging]);
    assert_eq!(d.goes_on(0).await, 1, "merged, and not said yet");
    assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^2"]), c);
    assert_eq!(stands(&old), [ChangeStage::Merged]);
    started(&d.r.core, &d.main());
    assert_eq!(stands(&d.main()), [ChangeStage::Live]);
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
    assert!(said.contains("not live: Trim the sails") && said.contains("which is the old one"));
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
        heard.contains("is not landed") && heard.contains("once that is mended"),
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

/// A turn of `person`'s that calls `work.land`, as the record has it, and that call.
fn calls(d: &Desk, person: &str) -> Asker {
    let (c, sid, turn) = (&d.r.core, "ses_talk", "turn_land");
    crate::tests_security::history_exchange(c, sid, turn, ("cli", person), "trim the sails");
    let who = Authority {
        principal: crate::turn::OPERATOR.into(),
        delegated_by: None,
        ceilings: Default::default(),
    };
    let (k, conversation) = (&c.kernel, SessionKind::Conversation);
    let e = k
        .open_execution(sid, conversation, who, None, None)
        .unwrap();
    let guard = k.admit_input(&e.id).unwrap();
    let p = theseus_kernel::Proposal {
        tool: LAND.into(),
        args: Value::Null,
        resource: None,
        policy_context: Value::Null,
    };
    let once = theseus_kernel::RetryClass::NonRepeatable;
    let call = k
        .plan_action(&guard, &p, once, None, 0)
        .unwrap()
        .correlation_id;
    let body = Body::ToolCall {
        tool_use_id: "t1".into(),
        tool: LAND.into(),
        wire_name: "work_land".into(),
        input: Value::Null,
        assistant_node: "msg_1".into(),
        correlation_id: Some(call.clone()),
        gate: None,
    };
    let node = Node::assistant(sid, turn, 0, body);
    c.store.append(&[node.record().unwrap()]).unwrap();
    let wake = NewWake {
        due_at_ms: k.now_ms() + 3_600_000,
        note: "nothing was heard yet".into(),
        ..NewWake::default()
    };
    k.create_wake(&e.id, Some(wake_id(&call)), wake, "test")
        .unwrap();
    Asker {
        session: sid.into(),
        execution: e.id,
        call,
    }
}

/// A guarded change lands by his request, and the note names what was guarded. A record that does not lead from the call to his
/// own message passes nothing, whatever the book says.
#[tokio::test]
async fn a_guarded_change_lands_by_his_request_and_by_no_one_elses() {
    for (person, lands) in [(crate::exchange::OWNER, true), ("discord:7", false)] {
        let d = desk();
        let main = d.main();
        let raised = "crates/demo/src/big.rs 3200 it is long\n";
        let c = d.builds("reef", &[("scripts/long-files.txt", raised)]);
        let by = calls(&d, person);
        let said = (d.r.core)
            .land(by.clone(), "Trim the sails", d.at.clone())
            .await;
        said.unwrap();
        for _ in 0..3 {
            d.goes_on(0).await;
        }
        assert!(cards(&d.r.core).is_empty(), "{person}: he is not asked");
        let told = d.r.posts().join("\n");
        if lands {
            assert_eq!(git(&d.r.f.upstream, &["rev-parse", "main^2"]), c);
            assert!(
                told.contains("Guarded: ") && told.contains("long-files.txt"),
                "{told}"
            );
        } else {
            assert_eq!(d.main(), main);
            let heard = d.heard(&by);
            assert!(
                heard.contains("not shown to be his request's work"),
                "{heard}"
            );
        }
    }
}

/// How often an install was begun.
#[derive(Default)]
struct Begun(std::sync::atomic::AtomicU32);

impl Installer for Begun {
    fn start(&self, _: &Place, _: &str) -> anyhow::Result<Started> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Started::Unit("install".into()))
    }
}

/// The install that could not begin right after the push begins at a later pass, also while the loop is halted.
#[tokio::test]
async fn an_install_left_over_begins_later_whatever_the_loops_halt_says() {
    let d = desk_of(|c| c.self_improve.install = SelfInstall::Auto, true);
    d.builds("sails", &[("sails.txt", "trimmed\n")]);
    d.lands().await.unwrap();
    d.goes_on(0).await;
    let halt = theseus_protocol::rsi::SelfHaltParams::default();
    let him = crate::test_support::owner_cli();
    d.r.core.self_halt(&halt, &him).unwrap();
    Book::update(&d.r.core.store, vec![], |b| b.handed[0].installs = true).unwrap();
    let begun = std::sync::Arc::new(Begun::default());
    let seams = Seams {
        installer: begun.clone(),
        ..d.r.seams()
    };
    d.r.core.land_pass(&seams, &mut 0).await.unwrap();
    assert_eq!(begun.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(!Book::read(&d.r.core.store).unwrap().handed[0].installs);
}

/// Who called is gone: what stopped the landing is told to him, and is not lost.
#[tokio::test]
async fn what_stops_it_is_told_to_him_when_the_task_has_ended() {
    let d = desk();
    d.builds("red", &[("broken.txt", "x\n")]);
    let by = d.lands().await.unwrap();
    let k = &d.r.core.kernel;
    k.cancel_wake(&by.execution, &wake_id(CALL), "test")
        .unwrap();
    assert_eq!(d.goes_on(0).await, 0);
    let posts = d.r.posts();
    assert!(
        posts.len() == 1 && posts[0].contains("is not landed"),
        "{posts:?}"
    );
}

/// Called off while the suite runs, by its wake or by a cancel of the task: main is not pushed, and it is said.
#[tokio::test]
async fn what_is_called_off_while_the_suite_runs_is_not_pushed() {
    for cancels in [true, false] {
        let d = desk();
        let main = d.main();
        d.builds("sails", &[("sails.txt", "trimmed\n")]);
        let by = d.lands().await.unwrap();
        let (k, exec) = (d.r.core.kernel.clone(), by.execution.clone());
        let seams = Seams {
            before_push: Some(std::sync::Arc::new(move |_| match cancels {
                true => drop(k.cancel_execution(&exec, "the owner").unwrap()),
                false => drop(k.cancel_wake(&exec, &wake_id(CALL), "the owner").unwrap()),
            })),
            ..d.r.seams()
        };
        for _ in 0..2 {
            d.r.core.land_pass(&seams, &mut 0).await.unwrap();
        }
        assert_eq!(d.main(), main);
        let posts = d.r.posts();
        assert!(
            posts.len() == 1 && posts[0].contains("called off"),
            "{posts:?}"
        );
    }
}

/// "Pause everything" while it is under way: nothing is pushed, nothing is refused, and it lands after the resume.
#[tokio::test]
async fn a_hold_stops_it_before_the_push_and_the_resume_lets_it_land() {
    let d = desk();
    let main = d.main();
    d.builds("sails", &[("sails.txt", "trimmed\n")]);
    d.lands().await.unwrap();
    let core = d.r.core.clone();
    let seams = Seams {
        before_push: Some(std::sync::Arc::new(move |_| core.kernel.hold_all(Some(1)))),
        ..d.r.seams()
    };
    assert_eq!(d.r.core.land_pass(&seams, &mut 0).await.unwrap(), 1);
    assert_eq!(d.main(), main, "held before the push");
    assert_eq!(d.goes_on(0).await, 1, "held before it begins");
    assert_eq!(d.main(), main);
    assert!(d.r.posts().is_empty(), "{:?}", d.r.posts());
    d.r.core.kernel.hold_all(None);
    assert_eq!(d.goes_on(0).await, 1);
    assert_ne!(d.main(), main);
    // Main has moved: what is left of it ends, whatever is held now.
    d.r.core.kernel.hold_all(Some(2));
    assert_eq!(d.goes_on(0).await, 0);
    assert!(Book::read(&d.r.core.store).unwrap().handed[0].live);
    assert!(d.r.posts().is_empty(), "it is in the resume's summary");
}

/// Main holds it and the word of that was lost: it cannot be called off any more, and it goes on to its end.
#[tokio::test]
async fn what_main_holds_already_is_not_called_off() {
    let d = desk();
    d.builds("sails", &[("sails.txt", "trimmed\n")]);
    let by = d.lands().await.unwrap();
    d.goes_on(0).await;
    Book::update(&d.r.core.store, vec![], |b| b.handed[0].step = Step::Agreed).unwrap();
    (d.r.core.kernel)
        .cancel_wake(&by.execution, &wake_id(CALL), "him")
        .unwrap();
    for _ in 0..2 {
        d.goes_on(0).await;
    }
    let h = Book::read(&d.r.core.store).unwrap().handed.remove(0);
    assert!(matches!(h.step, Step::Merged(_)) && h.live, "{:?}", h.step);
    let posts = d.r.posts();
    assert!(
        posts.len() == 1 && posts[0].starts_with("On main"),
        "{posts:?}"
    );
}

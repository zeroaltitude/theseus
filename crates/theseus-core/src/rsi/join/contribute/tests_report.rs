//! A fault told without a fix (issue 180): the made-up case and what it may hold, a fault the root knows already, and whose press
//! stands for a signer's.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde_json::json;
use theseus_judge::fake::Scripted;
use theseus_protocol::tasks::{TaskEvidence, TaskState};

use super::book::Book;
use super::report::{Case, TellAsk, TellTurn, Teller};
use super::tests::{port_on, Port, ROOT};
use crate::config::self_improve::SelfInstall;
use crate::judge::same_fault::REPORTS;
use crate::rsi::join::tests::{git, PROVED, SONNET};
use crate::rsi::join::tests_publish::OWNER;
use crate::rsi::join::Seams;
use crate::rsi::tests_tree::fixture;
use crate::test_support::{jev_reads, judged_by};
use crate::{Config, Core};

/// What a stand-in was asked: the fault, and why it was asked again.
type Asked = (String, Option<String>);

/// A stand-in that tells the cases it was given, one after the other, and then none.
#[derive(Default)]
struct Tells {
    cases: Mutex<Vec<Case>>,
    asked: Mutex<Vec<Asked>>,
}

impl Teller for Tells {
    fn tell<'a>(
        &'a self,
        _core: &'a Arc<Core>,
        ask: &'a TellAsk,
    ) -> Pin<Box<dyn Future<Output = Result<Case>> + Send + 'a>> {
        let mut asked = self.asked.lock().unwrap();
        asked.push((ask.fault.clone(), ask.again.clone()));
        let mut cases = self.cases.lock().unwrap();
        let case = match cases.is_empty() {
            true => Case {
                verdict: "none".into(),
                ..Case::default()
            },
            false => cases.remove(0),
        };
        Box::pin(async move { Ok(case) })
    }
}

fn case(shows: &str) -> Case {
    Case {
        verdict: "made".into(),
        happened: "A boat that is moored twice stays at sea.".into(),
        expected: "It is moored once.".into(),
        case: shows.into(),
    }
}

struct Told {
    p: Port,
    tells: Arc<Tells>,
}

/// A contributor whose backlog holds one fault of the ledger's, the item `state`d and with these notes.
async fn told(
    cases: Vec<Case>,
    notes: &[&str],
    state: TaskState,
    edit: impl FnOnce(&mut Config),
) -> Told {
    let p = port_on(fixture(), edit).await;
    let now = 1_790_000_000_000;
    let mut t = crate::task_graph::NewTask {
        id: "tsk_a".into(),
        title: "Moor once",
        objective: "x".into(),
        acceptance: vec![],
        parent: None,
        deps: vec![],
        session: None,
        origin: theseus_protocol::tasks::TaskOrigin {
            session: "s".into(),
            principal: "self".into(),
            by_model: false,
            self_started: false,
            because: None,
            project: None,
        },
        state,
    }
    .build(now);
    t.evidence = (notes.iter())
        .map(|n| TaskEvidence {
            node: None,
            identity: format!("note:{n}"),
            note: Some((*n).into()),
            by: "self".into(),
            at_ms: now,
        })
        .collect();
    p.r.core
        .store
        .append(&[crate::task_graph::record(&t).unwrap()])
        .unwrap();
    let meta = json!({"cause": "turn.failed:kernel", "source": "turn.failed", "count": 3, "usd": 0.1, "person": true,
                      "task_failed": true, "work": 1, "last_ms": now, "rank": 1});
    p.r.core
        .store
        .put_meta("self.backlog", &json!({"items": {"tsk_a": meta}}))
        .unwrap();
    Told {
        p,
        tells: Arc::new(Tells {
            cases: Mutex::new(cases),
            asked: Mutex::default(),
        }),
    }
}

impl Told {
    async fn pass(&self) {
        let seams = Seams {
            teller: self.tells.clone(),
            ..self.p.r.seams()
        };
        self.p.r.core.self_join_pass(&seams).await.unwrap();
    }
}

fn only(c: &mut Config) {
    c.contribute.only_report = true;
}

/// The case stands on the card whole, and what goes out is the card's. It was made from the fault's class and its counts: nothing that
/// was noted of it is in what its writer is given, whether it looks like his own or not.
#[tokio::test]
async fn a_report_has_a_made_up_case_and_the_card_shows_all_of_it() {
    let his = format!("asked by {OWNER}");
    let t = told(
        vec![case("Moor the boat Kestrel twice.")],
        &["while the harbour accounts were reconciled", &his],
        TaskState::Proposed,
        only,
    )
    .await;
    t.pass().await;
    let asked = t.tells.asked.lock().unwrap()[0].0.clone();
    assert!(
        asked.contains("turn.failed:kernel") && !asked.contains("harbour"),
        "{asked}"
    );
    let c = t.p.card("report");
    for want in [
        "turn.failed:kernel",
        "Moor the boat Kestrel twice.",
        "It is moored once.",
        "The case is made up",
    ] {
        assert!(c.reason.contains(want), "{want}: {}", c.reason);
    }
    assert!(t.p.hub.st().issues.is_empty());
    t.p.answer("report", true);
    t.pass().await;
    t.pass().await;
    let st = t.p.hub.st();
    assert_eq!(st.issues.len(), 1);
    assert_eq!(st.issues[0]["body"], c.input["what"]["text"]);
}

/// A case that holds something of his is made again, once; then the report goes without one and says so.
#[tokio::test]
async fn a_case_with_something_of_his_own_is_never_on_the_card() {
    let bad = || case(&format!("Write to {OWNER}."));
    let t = told(
        vec![bad(), case("Moor it twice.")],
        &[],
        TaskState::Proposed,
        only,
    )
    .await;
    t.pass().await;
    assert!(t.p.card("report").reason.contains("Moor it twice."));
    let again = t.tells.asked.lock().unwrap()[1].1.clone().unwrap();
    assert!(
        again.contains("Jev judged") && !again.contains(&OWNER.to_string()),
        "{again}"
    );

    let t = told(
        vec![bad(), bad(), case("never asked for")],
        &[],
        TaskState::Proposed,
        only,
    )
    .await;
    t.pass().await;
    let c = t.p.card("report");
    assert!(
        c.reason.contains("No example is attached") && !c.reason.contains(&OWNER.to_string()),
        "{}",
        c.reason
    );
    assert_eq!(t.tells.asked.lock().unwrap().len(), 2);
}

/// A report he agreed to while Jev could not judge it goes out once Jev has cleared it, and not at all when he refuses.
#[tokio::test]
async fn a_report_is_sent_only_once_jev_cleared_it() {
    use crate::judge::private::{Said, Silent};
    for (then, sent) in [
        (Said::Clear, 1),
        (Said::Private("money".into()), 0),
        (Said::Unsure, 0),
    ] {
        let cases = vec![case("Moor it twice.")];
        let t = told(cases, &[], TaskState::Proposed, only).await;
        let judge = &t.p.r.core.runner.judge;
        judge.private_with(Some(Arc::new(|_| Err(Silent::Unreached))));
        t.pass().await;
        t.p.answer("report", true);
        t.pass().await;
        assert!(t.p.hub.st().issues.is_empty(), "not before he has");
        judge.private_with(Some(Arc::new(move |_| Ok(then.clone()))));
        t.pass().await;
        t.pass().await;
        assert_eq!(t.p.hub.st().issues.len(), sent);
        assert!(t.p.book().reports[0].step.settled());
    }
}

/// Where fixes are built, a fault is told once its item came to its end without one, and not before.
#[tokio::test]
async fn a_fault_whose_fix_came_to_nothing_is_told_too() {
    let quiet = |c: &mut Config| c.self_improve.install = SelfInstall::Off;
    for (state, tells) in [
        (TaskState::Proposed, 0),
        (TaskState::InProgress, 0),
        (TaskState::Failed, 1),
    ] {
        let t = told(vec![case("Moor it twice.")], &[], state, quiet).await;
        t.pass().await;
        assert_eq!(t.p.cards().len(), tells, "{state:?}");
    }
}

/// One that an open report tells of already is a thumb up under that one, on his yes, and only while it is the report he saw.
#[tokio::test]
async fn a_fault_that_is_known_there_is_a_thumb_and_no_second_report() {
    for changed in ["", "edited", "gone"] {
        let jev = jev_reads(&[("Twice at the quay", "same", 0.95)]);
        jev.script("same", Scripted::Noul(0.05));
        let t = told(
            vec![case("Moor it twice."); 3],
            &[],
            TaskState::Proposed,
            |c| {
                only(c);
                judged_by(c, &jev);
                c.judge.packs.remove(REPORTS);
            },
        )
        .await;
        crate::tests_judge::warm(&t.p.r.core);
        for (n, title) in [(4, "Twice at the quay"), (5, "Paint the hull")] {
            t.p.hub.st().issues.push(json!({
                "number": n, "state": "open", "title": title, "body": "", "user": {"login": "ann"},
                "html_url": format!("https://github.com/{ROOT}/issues/{n}"),
            }));
        }
        t.pass().await;
        let c = t.p.card("me_too");
        assert!(
            c.reason.contains("`Twice at the quay`") && c.reason.contains("/issues/4"),
            "{}",
            c.reason
        );
        assert!(t.p.hub.st().thumbs.is_empty());
        match changed {
            "edited" => t.p.hub.st().issues[0]["body"] = json!("Something else by now."),
            "gone" => drop(t.p.hub.st().issues.remove(0)),
            _ => {}
        }
        t.p.answer("me_too", true);
        t.pass().await;
        t.pass().await;
        let want = match changed {
            "" => vec![("sailor".to_string(), 4)],
            _ => vec![],
        };
        assert_eq!(t.p.hub.st().thumbs, want, "{changed}");
        // What is not there any more holds nothing back: he is asked anew.
        assert_eq!(
            t.p.cards().len(),
            usize::from(!changed.is_empty()),
            "{changed}"
        );
    }
}

/// He said yes for the account on the card. With another's key nothing is sent, and he is asked for that one.
#[tokio::test]
async fn a_report_goes_out_under_the_name_on_its_card() {
    let t = told(
        vec![case("Moor it twice."); 2],
        &[],
        TaskState::Proposed,
        only,
    )
    .await;
    t.pass().await;
    assert!(t
        .p
        .card("report")
        .reason
        .contains("under your name (sailor)"));
    t.p.answer("report", true);
    t.p.hub.st().login = "cook".into();
    t.pass().await;
    t.pass().await;
    assert!(t.p.hub.st().issues.is_empty());
    assert!(t.p.card("report").reason.contains("under your name (cook)"));
}

/// A stop between the asking and the book: the card that is there is the card, its answer counts, and nobody asks a second time.
#[tokio::test]
async fn a_report_that_was_asked_and_not_written_down_is_that_question() {
    for yes in [true, false] {
        let t = told(
            vec![case("Moor it twice."); 3],
            &[],
            TaskState::Proposed,
            only,
        )
        .await;
        t.pass().await;
        Book::update(&t.p.r.core.store, |b| b.reports.clear()).unwrap();
        t.p.answer("report", yes);
        for _ in 0..3 {
            t.pass().await;
        }
        assert_eq!(t.p.hub.st().issues.len(), usize::from(yes), "{yes}");
        assert_eq!(
            (t.p.cards().len(), t.tells.asked.lock().unwrap().len()),
            (0, 1),
            "{yes}"
        );
    }
}

/// He halts the loop while GitHub is asked: nothing goes out, and his yes is carried out once it goes on.
#[tokio::test]
async fn a_halt_while_github_is_asked_sends_nothing() {
    let t = told(vec![case("Moor it twice.")], &[], TaskState::Proposed, only).await;
    t.pass().await;
    t.p.answer("report", true);
    let core = t.p.r.core.clone();
    let halts = move || {
        let p = theseus_protocol::rsi::SelfHaltParams::default();
        drop(core.self_halt(&p, &"the CLI".into()));
    };
    t.p.hub.st().at = Some(("GET /user".into(), Arc::new(halts)));
    t.pass().await;
    assert!(t.p.hub.st().issues.is_empty());
    t.p.hub.st().at = None;
    let p = theseus_protocol::rsi::SelfResumeParams::default();
    t.p.r.core.self_resume(&p, &"the CLI".into()).unwrap();
    t.pass().await;
    assert_eq!(t.p.hub.st().issues.len(), 1);
}

/// The core's own writer has no tool but its form.
#[tokio::test]
async fn the_writer_of_a_case_has_no_tool_but_its_form() {
    let t = told(
        vec![],
        &["the harbour accounts"],
        TaskState::Proposed,
        |c| {
            only(c);
            for p in c.profiles.values_mut() {
                p.system = Some("Call him skipper.".into());
            }
        },
    )
    .await;
    let seams = Seams {
        teller: Arc::new(TellTurn),
        ..t.p.r.seams()
    };
    t.p.r.core.self_join_pass(&seams).await.unwrap();
    let requests = t.p.r.says.requests.lock().unwrap();
    let r = serde_json::to_string(requests.first().expect("a turn was asked")).unwrap();
    assert!(
        r.contains("verdict_give") && r.contains("turn.failed:kernel"),
        "{r}"
    );
    for his in ["harbour", "skipper", "Directory:", "Date:"] {
        assert!(!r.contains(his), "{his}: {r}");
    }
    for tool in [
        "fs_read",
        "proc_run",
        "http_fetch",
        "github",
        "task_create",
        "context_history",
    ] {
        assert!(!r.contains(&format!("\"name\":\"{tool}")), "{tool}");
    }
}

/// The press of an install's owner stands for a signer's yes where the project's list names the key the clone signs with, and nowhere
/// else: there a change to a guarded part is held, and says how that is mended.
#[tokio::test]
async fn a_press_is_a_signers_only_where_the_key_is_listed() {
    const KEY: &str = "0123456789ABCDEF0123456789ABCDEF01234567";
    for (list, asks) in [
        (
            "routine gpg 0123456789ABCDEF0123456789ABCDEF01234567\n",
            true,
        ),
        (
            "signer gpg 76543210FEDCBA9876543210FEDCBA9876543210\n",
            false,
        ),
    ] {
        let p = port_on(fixture(), |c| {
            c.contribute.fork = Some(ROOT.into());
            c.self_improve.install = SelfInstall::Off;
        })
        .await;
        p.hub.st().writes.push(ROOT.into());
        let repo = &p.r.f.place.repo;
        git(repo, &["config", "user.signingkey", KEY]);
        std::fs::write(repo.join("scripts/keel-signers"), list).unwrap();
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-q", "-m", "who signs"]);
        git(repo, &["push", "-q", "origin", "HEAD:main"]);
        // A change to nothing guarded is asked about wherever it is.
        p.r.seed("trim-the-sails", PROVED, SONNET);
        p.pass().await;
        assert_eq!(p.cards().len(), 1, "{list}");
        p.answer("send", false);
        let mut files = PROVED.to_vec();
        files.push(("crates/theseus-core/src/policy.rs", "// looser\n"));
        p.r.seed("open-the-gate", &files, SONNET);
        p.pass().await;
        assert_eq!(p.cards().len(), usize::from(asks), "{list}");
        assert_eq!(p.told().contains("list of signers"), !asks, "{}", p.told());
    }
}

//! The questions in `log.read` (362): each is asked and ended as in life, and the log is read afterwards, as a page that is opened
//! anew reads it. Every name is invented.

use serde_json::json;
use theseus_kernel::{ActionState, Execution};
use theseus_protocol::log::{LogAsk, LogReadParams};
use theseus_protocol::SessionKind;

use super::log::ended;
use super::Core;
use crate::places::BoundPlace;
use crate::policy::Posture;
use crate::provider::{ProviderRequest, Scripted};
use crate::session::SessionRecord;
use crate::test_support::turn;
use crate::tests_tasks::{answers_a_call, last_user, rig, Rig};

const SECRET: &str = "log-test-secret-0123456789";

/// `ASK <question>` is asked of the owner, `WRITE` needs his yes, and all else is answered.
fn model(req: &ProviderRequest) -> Scripted {
    let said = last_user(req);
    if answers_a_call(req) {
        return Scripted::text("Noted.");
    }
    if let Some((_, q)) = said.split_once("ASK ") {
        let options = [json!({"label": "Matt"}), json!({"label": "Gloss"})];
        let input = json!({"question": q, "options": options, "default": 1});
        return Scripted::tools("", &[("t_ask", "owner_ask", input)]);
    }
    if said.contains("WRITE") {
        let input = json!({"path": "chart.txt", "content": "x"});
        return Scripted::tools("", &[("t_write", "fs_write", input)]);
    }
    Scripted::text("Good morning.")
}

/// A conversation in a private place of its own: what is said in one place is one talk.
fn talk(core: &Core) -> String {
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    let sid = rec.session_id.clone();
    core.store.put_session(&sid, &rec).unwrap();
    core.outbox.bind_place(&format!("dm:{sid}"), &sid).unwrap();
    // He is asked nowhere that others read.
    core.runner.place_rule.bind_more(BoundPlace {
        target: format!("discord:dm:{sid}"),
        name: "DM".into(),
        private: true,
        ..Default::default()
    });
    sid
}

/// A conversation of its own in which `said` was written: its session and the question it waits on.
async fn asks(r: &Rig, said: &str) -> (String, String) {
    let sid = talk(&r.core);
    let q = turn(&r.core, &sid, said).await.awaiting_confirm;
    (sid, q.expect("it waits"))
}

fn run_of(core: &Core, sid: &str) -> Execution {
    let all = core.kernel.open_executions().unwrap();
    all.into_iter().find(|e| e.session_id == sid).unwrap()
}

fn kept(core: &Core, since_ms: u64, until_ms: Option<u64>) -> Vec<LogAsk> {
    let p = LogReadParams {
        since_ms,
        until_ms,
        ..Default::default()
    };
    core.log_read(&p).unwrap().asks
}

/// KEY: what was asked stays in the log with when and by whom, and how it ended: answered, run out, stopped, or a message that came
/// instead; one that waits is there without an end. A row that holds no question is no line.
#[tokio::test]
async fn every_question_is_kept_with_how_it_ended() {
    let r = rig(model, |c| c.policy.enforcement = Posture::Approve);
    let core = &r.core;
    let since = core.kernel.now_ms();
    let (_, late) = asks(&r, "ASK Which dock?").await;
    assert_eq!(core.expire_questions(u64::MAX / 2), 1);
    let (_, answered) = asks(&r, "ASK Matt or gloss?").await;
    crate::tests_ask::answer_from_cli(core, &answered, "2").await;
    let (_, declined) = asks(&r, "WRITE it down").await;
    core.confirm_action(&declined, false, Some("not now"), "test")
        .unwrap();
    let (sid, replaced) = asks(&r, "ASK Which lamp?").await;
    turn(core, &sid, "Never mind, the old one.").await;
    let (sid, stopped) = asks(&r, "ASK Which bell?").await;
    core.stop_execution(&run_of(core, &sid).id, "owner")
        .await
        .unwrap();
    let (sid, open) = asks(&r, "ASK Which rope?").await;
    for data in [json!({"correlation_id": "act_old"}), json!({})] {
        let row = json!({"at_unix_ms": since, "kind": "tool.confirm_requested", "session_id": sid, "data": data});
        core.store.append_ledger(&row).unwrap();
    }

    let all = kept(core, since, None);
    let told: Vec<_> = (all.iter())
        .map(|a| (a.id.as_str(), a.what.as_str(), a.how.as_deref()))
        .collect();
    assert_eq!(told[0], (&*late, "Which dock?", Some("It expired")));
    assert_eq!(told[1], (&*answered, "Matt or gloss?", Some("Answered")));
    assert_eq!((told[2].0, told[2].2), (&*declined, Some("Answered")));
    assert!(told[2].1.contains("chart.txt"), "{told:?}");
    assert_eq!(
        told[3],
        (
            &*replaced,
            "Which lamp?",
            Some("A newer message came instead")
        )
    );
    assert_eq!(told[4], (&*stopped, "Which bell?", Some("Stopped")));
    assert_eq!(told[5], (&*open, "Which rope?", None));
    assert_eq!(told.len(), 6, "{told:?}");
    for a in &all {
        let asked = core.kernel.action(&a.id).unwrap().unwrap().planned_at_ms;
        assert!(a.at_ms >= asked && a.at_ms < asked + 60_000, "{a:?}");
        assert_eq!(a.end_ms.is_some(), a.how.is_some());
        assert!(
            a.end_ms.is_none_or(|at| at >= a.at_ms) && !a.name.is_empty(),
            "{a:?}"
        );
    }
    // A read back holds what was asked in its stretch, whenever that ended.
    let first = kept(core, since, Some(all[0].at_ms));
    assert_eq!(first[0], all[0]);
    assert!(first.iter().all(|a| a.at_ms <= all[0].at_ms));
    assert_eq!(kept(core, core.kernel.now_ms() + 1, None), []);
}

/// A question about money has a row of its own kind; and what its action was settled with says how it ended, where no row does.
#[tokio::test]
async fn a_question_about_money_is_kept_and_a_withdrawn_one_says_so() {
    let r = rig(model, |_| {});
    let core = &r.core;
    let sid = talk(core);
    turn(core, &sid, "Good morning").await;
    let guard = core.kernel.admit_input(&run_of(core, &sid).id).unwrap();
    let q = core.kernel.ask_budget(&guard, 300_000).unwrap();
    let read = || kept(core, 0, None).remove(0);
    assert_eq!((read().id, read().how), (q.correlation_id.clone(), None));
    assert!(
        read().what.starts_with("spend $0.30 more on "),
        "{:?}",
        read()
    );
    core.kernel.ask_budget(&guard, 400_000).unwrap();
    assert_eq!(read().how.as_deref(), Some("A newer question came instead"));

    let mut a = core.kernel.action(&q.correlation_id).unwrap().unwrap();
    let at = a.settled_at_ms.unwrap();
    a.resolution = Some("withdrawn: the spend limit was raised".into());
    assert_eq!(ended(&a, &[]), Some(("Withdrawn", at)));
    // It ran, and no row says that he let it: no guess.
    (a.state, a.resolution) = (ActionState::Succeeded, None);
    assert_eq!(ended(&a, &[]), None);
}

/// KEY: a secret in a question is masked before the line is cut, so no part of one is left at its end. It became one after the question,
/// whose row holds it as it was asked.
#[tokio::test]
async fn a_question_is_masked_before_it_is_cut() {
    let r = rig(model, |_| {});
    let long = format!("{} {SECRET} or the other?", "x".repeat(228));
    asks(&r, &format!("ASK {long}")).await;
    asks(&r, &format!("ASK Is it {SECRET}?")).await;
    let (rows, _) = (r
        .core
        .newest_rows(&["tool.confirm_requested"], None, None, 9, u64::MAX / 4))
    .unwrap();
    assert!(
        rows.iter().all(|r| r.data.to_string().contains(SECRET)),
        "the rows hold it"
    );
    let value = Ok(crate::secrets::Secret::new(SECRET.into()));
    (r.core.secrets).publish([("log_test_secret".to_string(), value)].into(), "test");
    let all = kept(&r.core, 0, None);
    assert_eq!(all.len(), 2);
    for a in all {
        assert!(!a.what.contains("log-test"), "{}", a.what);
        assert!(a.what.chars().count() <= 241, "{}", a.what);
    }
}

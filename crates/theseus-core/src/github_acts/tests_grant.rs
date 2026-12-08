//! The acts' narrow grant through the whole core (issue 92): each act asks; its card offers a
//! grant for its repository and its pull request's author, which only the owner's own press
//! makes (nor may an agent's process approve the act itself) and no answer can widen; it covers the acts on that repository's pull requests by that
//! author, in that session, until it ends; another author's pull request, a task the conversation
//! started and an expired grant each still ask; a task the owner did not start is refused.

use serde_json::json;
use theseus_protocol::grants::{GrantAnswer, KIND_GITHUB};
use theseus_protocol::SessionKind;

use super::grant::{Grant, ASKS};
use super::tests_core::{rig, Rig, REPO};
use crate::node::ResultStatus;
use crate::provider::Scripted;
use crate::session::SessionRecord;

fn reply(pr: u64, thread: &str) -> serde_json::Value {
    json!({"repo": REPO, "pr": pr, "thread": thread, "body": "Fixed."})
}

/// A task session of `parent`, with its task's record: one the owner started unless
/// `self_started`.
fn task(r: &Rig, parent: &str, self_started: bool) -> String {
    let mut rec = SessionRecord::new(SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent.into(),
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    let t = theseus_protocol::tasks::TaskRecord {
        id: crate::task_graph::of_session(&rec.session_id),
        title: "Work through the review".into(),
        session: Some(rec.session_id.clone()),
        owner: "agent".into(),
        origin: theseus_protocol::tasks::TaskOrigin {
            session: parent.into(),
            principal: crate::turn::OPERATOR.into(),
            self_started,
            by_model: self_started,
            ..Default::default()
        },
        ..Default::default()
    };
    r.core
        .store
        .append(&[crate::task_graph::record(&t).unwrap()])
        .unwrap();
    rec.session_id
}

fn cards(r: &Rig, sid: &str) -> Vec<theseus_protocol::ConfirmRequest> {
    r.core.pending_confirms(sid).unwrap()
}

/// The owner's DM, where an act on pull request 12 waited: its card and its offer.
async fn asked(
    r: &Rig,
) -> (
    String,
    theseus_protocol::TurnSubmitResult,
    theseus_protocol::ConfirmRequest,
) {
    let sid = r.dm();
    let res = r.owners_turn(&sid, "work through the bot's review").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let q = cards(r, &sid).remove(0);
    (sid, res, q)
}

fn pattern(p: &str) -> GrantAnswer {
    GrantAnswer { pattern: p.into() }
}

fn first_reply() -> Scripted {
    Scripted::tools(
        "Replying.",
        &[("t1", "github_thread_reply", reply(12, "PRRT_a"))],
    )
}

/// The act asks, and its card offers a grant for its repository and its pull request's author.
/// Nothing but the owner's own press of that offer makes one: an agent's process may neither take
/// it nor approve the call, words never do (the model's answer tool, a typed confirm, a typed
/// `work.answer` of the grant's option, review r2), and no answer can widen it.
#[tokio::test]
async fn nothing_but_the_owners_own_press_of_the_offer_makes_a_grant() {
    let r = rig(vec![first_reply(), Scripted::text("Done.")], |_| {}).await;
    let (sid, _, q) = asked(&r).await;
    let offer = q.grant_offer.clone().expect("an offer");
    assert_eq!(
        (offer.kind.as_str(), offer.pattern.as_str()),
        (KIND_GITHUB, "example/repo by octo-bot")
    );
    assert!(q.reason.contains(ASKS), "{}", q.reason);
    let agent = crate::approval::Answerer {
        label: "the CLI".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: Some("agent:claude".into()),
    };
    let id = &q.correlation_id;
    let e = r
        .core
        .confirm_granting(id, None, agent.clone(), &pattern(&offer.pattern))
        .unwrap_err();
    assert!(format!("{e:#}").contains("agent's process"), "{e:#}");
    let e = r
        .core
        .confirm_action_with(id, true, None, agent, Default::default())
        .unwrap_err();
    assert!(
        format!("{e:#}").contains("agent's process"),
        "a plain yes too: {e:#}"
    );
    let owner = crate::test_support::owner_cli;
    let typed = r
        .core
        .answer_plain_act(&q, "yes", None, owner())
        .unwrap_err();
    assert!(typed.contains("a yes in words does not count"), "{typed}");
    let words = crate::rpc::Rides {
        typed: true,
        ..Default::default()
    };
    let typed = r
        .core
        .confirm_action_with(id, true, None, owner(), words)
        .unwrap_err();
    assert!(format!("{typed:#}").contains("a yes in words"), "{typed:#}");
    let client = crate::tests_m3::surface("sock#1", crate::approval::Surface::Cli)
        .behind(crate::peer_proc::Behind::Owner);
    let params = json!({"question_id": id, "option": "approve_grant", "typed": true});
    let e = crate::tests_m3::rpc_as(&r.core, client, "work.answer", params)
        .await
        .unwrap_err();
    assert!(e.message.contains("never by words"), "{}", e.message);
    let wider = pattern("example/repo by someone-else");
    let e = r
        .core
        .confirm_granting(id, None, owner(), &wider)
        .unwrap_err();
    assert!(format!("{e:#}").contains("not the one offered"), "{e:#}");
    assert!(r.rows("github.granted").is_empty(), "no grant");
    assert_eq!(cards(&r, &sid).len(), 1, "the card still waits");
    let posted = r.gh.st().threads["PRRT_a"].comments.len();
    assert_eq!(posted, 1, "nothing was posted");
}

/// The owner's press runs the call; the next act on the same author's pull request runs with a
/// notice naming the grant and no card; one on another author's asks with its own offer; the
/// press is recorded, and the grant ends eight hours after it.
#[tokio::test]
async fn one_press_allows_one_repository_and_author_for_eight_hours() {
    let script = vec![
        first_reply(),
        Scripted::tools(
            "Resolving.",
            &[(
                "t2",
                "github_thread_resolve",
                json!({"repo": REPO, "pr": 12, "thread": "PRRT_a"}),
            )],
        ),
        Scripted::tools(
            "The other one.",
            &[("t3", "github_thread_reply", reply(13, "PRRT_b"))],
        ),
        Scripted::text("Done."),
    ];
    let r = rig(script, |_| {}).await;
    let (sid, res, q) = asked(&r).await;
    let offer = q.grant_offer.clone().unwrap();
    let owner = crate::test_support::owner_cli();
    r.core
        .confirm_granting(&q.correlation_id, None, owner, &pattern(&offer.pattern))
        .unwrap();
    let exec = res.execution_id.clone().unwrap();
    let cont = r.core.continue_execution(&exec).await.unwrap().unwrap();
    assert_eq!(cont.stop_reason, "awaiting_confirm", "{cont:?}");
    assert_eq!(r.gh.st().threads["PRRT_a"].comments.len(), 2, "replied");
    assert!(
        r.gh.st().threads["PRRT_a"].resolved,
        "resolved under the grant, unasked"
    );
    let q3 = cards(&r, &sid);
    assert_eq!(q3.len(), 1, "only the other author's pull request asks");
    let other = &q3[0].grant_offer.as_ref().unwrap().pattern;
    assert_eq!(other, "example/repo by someone-else");
    let notified = r.rows("tool.notified");
    let says = "ran under the GitHub grant: example/repo, pull requests by octo-bot";
    assert!(
        notified.iter().any(|n| n.to_string().contains(says)),
        "{notified:?}"
    );
    let granted = r.rows("github.granted");
    assert_eq!(granted.len(), 1, "{granted:?}");
    let g = &granted[0];
    assert_eq!(
        (g["repo"].as_str(), g["author"].as_str()),
        (Some(REPO), Some("octo-bot"))
    );
    let left = g["until_ms"].as_u64().unwrap() - theseus_protocol::now_unix_ms();
    assert_eq!(
        left / 3_600_000,
        super::grant::TTL_HOURS - 1,
        "ends 8 hours from the press"
    );
    r.core
        .confirm_action(&q3[0].correlation_id, false, None, "test")
        .unwrap();
    r.core.continue_execution(&exec).await.unwrap();
    let posted = r.gh.st().threads["PRRT_b"].comments.len();
    assert_eq!(posted, 1, "declined: nothing posted");
}

/// A task the conversation started holds none of its grant (its call asks); a task the owner did
/// not start may not act at all; and a grant that has ended covers nothing.
#[tokio::test]
async fn a_task_holds_no_grant_and_an_ended_grant_covers_nothing() {
    let script = vec![
        Scripted::tools(
            "In the task.",
            &[("t4", "github_thread_reply", reply(12, "PRRT_a"))],
        ),
        Scripted::tools(
            "Self-started.",
            &[("t5", "github_thread_reply", reply(12, "PRRT_a"))],
        ),
        Scripted::text("Refused."),
        Scripted::tools(
            "Later.",
            &[("t6", "github_thread_reply", reply(12, "PRRT_a"))],
        ),
    ];
    let r = rig(script, |_| {}).await;
    let acts = r.core.tools.github.clone().unwrap();
    let grant = |until_ms| Grant {
        repo: REPO.into(),
        author: "octo-bot".into(),
        until_ms,
    };
    let sid = r.dm();
    acts.grants.add(&sid, grant(u64::MAX));
    let t = task(&r, &sid, false);
    let res = r.owners_turn(&t, "work").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    assert_eq!(cards(&r, &t).len(), 1);
    let t2 = task(&r, &sid, true);
    let res = r.owners_turn(&t2, "work").await;
    assert_ne!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let last = r.results(&t2).pop().unwrap();
    assert_ne!(last.0, ResultStatus::Ok);
    assert!(
        last.1.contains("not started from the owner's own turn"),
        "{}",
        last.1
    );
    let later = r.dm();
    acts.grants.add(&later, grant(1));
    let res = r.owners_turn(&later, "again").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
}

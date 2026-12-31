//! Which task's report only informs the owner (`task/informs.rs`): the mark that lets it stand beside his conversation.
//! A run whose turn ended well may have left him something, and then its report has no mark.

use serde_json::{json, Value};
use theseus_kernel::{Authority, Proposal, RetryClass};
use theseus_protocol::tasks::{TaskKind, TaskProposal, TaskState};

use crate::outbox::{announces, body_of};
use crate::provider::Scripted;
use crate::task::informs;
use crate::task_graph as graph;
use crate::tests_drive::{carrying, his, put, says, task, until, written};
use crate::tests_tasks::{
    answers_a_call, arranged, exec, first_user, parent_session, posts, rig, turn, Rig, ASK,
};

/// The report of the one task a conversation starts, whose model does `child`.
async fn reported(child: impl Fn(bool) -> Scripted + Send + Sync + 'static) -> (Rig, Value) {
    let r = rig(
        move |req| {
            let called = answers_a_call(req);
            if first_user(req).contains("CHILD") {
                return child(called);
            }
            match called {
                true => Scripted::text("Started."),
                false => {
                    let it = json!({"brief": "CHILD: count the boats", "arrangement": arranged()});
                    Scripted::tools("", &[("t_task", "task_create", it)])
                }
            }
        },
        |_| {},
    );
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    until(&r, "the report", || !posts(&r.core, "report").is_empty()).await;
    let body = body_of(&posts(&r.core, "report")[0]).clone();
    (r, body)
}

/// KEY: the task's run ends well each time, and only the one that says that its task is done has a report that asks
/// nothing. One that names what only he can give, and one that says nothing of its task, leave it with him.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_ended_well_and_needs_him_is_not_marked() {
    for (how, moves) in [("done", true), ("needs", false), ("", false)] {
        let r = carrying(true, json!({}), says(how));
        parent_session(&r.core);
        let id = written(&r, "Open the boathouse").await.id;
        his(&r, json!({"do": "start", "ids": [id]})).await;
        until(&r, "the report", || !posts(&r.core, "report").is_empty()).await;
        let body = body_of(&posts(&r.core, "report")[0]).clone();
        assert_eq!(body["outcome"], "complete", "{how}: {body}");
        assert_eq!(announces(&body), moves, "{how}: {body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plain_task_is_marked_unless_its_words_ask_or_it_leaves_him_a_task() {
    let (_r, body) = reported(|_| Scripted::text("Fourteen boats.")).await;
    assert!(announces(&body), "{body}");
    let (_r, body) = reported(|_| Scripted::text("Fourteen boats.\n\nShall I paint them?")).await;
    assert_eq!(body["outcome"], "complete");
    assert!(!announces(&body), "{body}");
    let (_r, body) = reported(|called| match called {
        true => Scripted::text("Fourteen boats. The rest is on your list."),
        false => {
            let it = json!({"title": "Sign the count", "owner": "owner", "parent": "inbox"});
            Scripted::tools("", &[("t_his", "task_create", it)])
        }
    })
    .await;
    assert_eq!(body["outcome"], "complete");
    assert!(!announces(&body), "{body}");
}

/// KEY: the turn ended well, and its last words ask him behind an address, or tell of work that did not succeed. One that
/// only names an address with a question mark in it is marked.
#[tokio::test(flavor = "multi_thread")]
async fn words_that_ask_behind_an_address_or_tell_of_a_failure_take_the_mark() {
    for (words, moves) in [
        ("Merge [this](https://example.org/pull/17)?", false),
        ("[Is this it](https://example.org/pull/17)?", false),
        ("Deployment failed. Sign in again and retry.", false),
        ("See https://example.org/chart?q=1 for the chart.", true),
    ] {
        let (_r, body) = reported(move |_| Scripted::text(words)).await;
        assert_eq!(body["outcome"], "complete", "{words}");
        assert_eq!(announces(&body), moves, "{words}: {body}");
    }
}

/// Each record that says that something waits for him, and a record that is not there.
#[tokio::test(flavor = "multi_thread")]
async fn a_record_that_waits_for_him_or_is_missing_takes_the_mark() {
    let (r, body) = reported(|_| Scripted::text("Fourteen boats.")).await;
    let e = exec(&r.core, body["execution_id"].as_str().unwrap());
    let only = || informs::only(&r.core.store, &r.core.kernel, &e, None);
    let run = graph::of_session(&e.session_id);
    let was = task(&r, &run);
    let back = || put(&r, &run, |t| *t = was.clone());
    assert!(only());
    put(&r, &run, |t| t.state = TaskState::Failed);
    assert!(!only(), "its own close says that it failed");
    back();
    // The project it is filed under waits for his yes.
    let project = written(&r, "The harbour").await.id;
    put(&r, &project, |t| t.kind = TaskKind::Project);
    put(&r, &run, |t| t.parent = Some(project.clone()));
    assert!(only());
    put(&r, &project, |t| {
        t.proposal = Some(TaskProposal {
            by: "ses_other".into(),
            ..Default::default()
        });
    });
    assert!(!only(), "a change of its project waits for him");
    put(&r, &run, |t| t.parent = Some("tsk_gone".into()));
    assert!(!only(), "what it was for cannot be read");
    back();
    // A task it started asks him something.
    let asks = crate::session::SessionRecord::new(theseus_protocol::SessionKind::Task, None);
    let child = written(&r, "Count the oars").await.id;
    put(&r, &child, |t| {
        t.session = Some(asks.session_id.clone());
        t.parent = Some(run.clone());
    });
    assert!(only());
    let k = &r.core.kernel;
    let operator = Authority {
        principal: crate::turn::OPERATOR.into(),
        ..Default::default()
    };
    let x = k.open_execution(&asks.session_id, asks.kind, operator, None, None);
    let x = x.unwrap().id;
    k.wake_input(&x).unwrap();
    let guard = k.admit(&x).unwrap();
    let p = Proposal {
        tool: "aws.stack.apply".into(),
        args: json!({"stack": "example-harbour"}),
        resource: None,
        policy_context: Value::Null,
    };
    k.plan_confirm(&guard, &p, RetryClass::NonRepeatable, Some(600_000))
        .unwrap();
    assert!(!only(), "a question of its own work is open");
}

/// A read that failed is no answer: a routine's mark that cannot be read keeps the report.
#[tokio::test(flavor = "multi_thread")]
async fn a_routines_mark_that_cannot_be_read_takes_the_mark() {
    let (r, body) = reported(|_| Scripted::text("Fourteen boats.")).await;
    let e = exec(&r.core, body["execution_id"].as_str().unwrap());
    let only = || informs::only(&r.core.store, &r.core.kernel, &e, None);
    assert!(only());
    // Whether it is a routine's run cannot be read.
    let mark = format!("{}{}", theseus_protocol::routines::RUN_PREFIX, e.session_id);
    r.core.store.put_meta(&mark, &"no mark").unwrap();
    assert!(!only(), "its routine's mark cannot be read");
}

/// A task's own notes, a long turn's among them, go beside the conversation and name the task; a conversation's stay.
#[tokio::test(flavor = "multi_thread")]
async fn a_tasks_long_turn_is_told_beside_the_conversation() {
    let diff = |n: usize| {
        let it = json!({"a": "x\n", "b": "y\n"});
        Scripted::tools("", &[(&format!("t{n}"), "text_diff", it)])
    };
    let steps = std::sync::atomic::AtomicUsize::new(0);
    let both = std::sync::atomic::AtomicUsize::new(0);
    let next =
        |n: &std::sync::atomic::AtomicUsize| n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let r = rig(
        move |req| {
            if first_user(req).contains("CHILD") {
                return match next(&steps) {
                    n @ 0..3 => diff(n),
                    _ => Scripted::text("Fourteen boats."),
                };
            }
            match next(&both) {
                0 => {
                    let it = json!({"brief": "CHILD: count the boats", "arrangement": arranged()});
                    Scripted::tools("", &[("t_task", "task_create", it)])
                }
                n @ 1..4 => diff(10 + n),
                _ => Scripted::text("Started."),
            }
        },
        |c| {
            let text = crate::Config::EXAMPLE_TOML
                .replace("on_max_loops = \"notify\"", "")
                .replace("max_loops = 40", "max_loops = 2");
            let mut two = crate::Config::parse(&text).unwrap().0;
            (two.server, two.tools) = (c.server.clone(), c.tools.clone());
            two.policy = c.policy.clone();
            *c = two;
        },
    );
    let parent = parent_session(&r.core);
    turn(&r.core, &parent, ASK).await;
    until(&r, "the report", || !posts(&r.core, "report").is_empty()).await;
    let long: Vec<Value> = (posts(&r.core, "notice").iter())
        .map(|a| body_of(a).clone())
        .filter(|b| b["text"].as_str().unwrap().contains("steps so far"))
        .collect();
    let task = r.core.kernel.tasks(None).unwrap().remove(0).id;
    let (his, tasks): (Vec<_>, Vec<_>) = long.iter().partition(|b| b["beside"].is_null());
    assert!(!his.is_empty() && !tasks.is_empty(), "{long:#?}");
    for b in tasks {
        assert_eq!(b["beside"], task.as_str());
        let text = b["text"].as_str().unwrap();
        assert!(
            !text.contains("/stop") && text.contains("`/tasks`"),
            "{text}"
        );
    }
    assert!(his
        .iter()
        .all(|b| b["text"].as_str().unwrap().contains("`/stop`")));
}

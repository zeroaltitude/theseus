//! A message that asks for a task loads the tasks family for that turn (theseus-gg78p). In a DM
//! the family is deferred (the owner's rule), and a model that never searched took `proc_run`'s
//! `background` job for "start two background tasks". The rig is `tests_places`'s, in a DM.

use serde_json::Value;

use crate::catalog::CatalogRow;
use crate::provider::ProviderRequest;
use crate::tests_places::{rig_deferring, session, turn, Rig, OWNER};
use crate::tools_defer::PlaceKind;

/// The owner's words of the locked flow's first step, with invented paths.
const STEP_ONE: &str =
    "Start two background tasks, $1 each: A) bash ~/work/slow.sh census 3; B) slow.sh load 3";

fn rig(search: bool) -> Rig {
    // The rollback of theseus-6su0y: this file tests which WORDS load the tasks family in a DM
    // (`want::asks_for_task`), so the standing admission a private place now makes — which reads
    // no words at all — is off here. `a_private_place_admits_the_tasks_whatever_the_words_are`
    // below holds the shipped default.
    rig_with(search, crate::tests_places::no_standing_admissions)
}

fn rig_with(search: bool, tweak: impl Fn(&mut crate::Config) + Send + 'static) -> Rig {
    rig_deferring(
        move |c| {
            tweak(c);
            c.catalog.insert(
                "claude-sonnet-5-5".into(),
                CatalogRow {
                    tool_search: Some(search),
                    ..Default::default()
                },
            );
        },
        |_| crate::provider::Scripted::text("ok"),
    )
}

/// Whether the first request to the model loads `task_create`: offered, and not deferred.
async fn loads_tasks(search: bool, message: &str) -> bool {
    loads_tasks_with(rig(search), message).await
}

async fn loads_tasks_with(r: Rig, message: &str) -> bool {
    let sid = session(&r.core, Some(&format!("dm:{OWNER}")));
    turn(&r.core, &sid, message).await;
    let req: ProviderRequest = r.requests().remove(0);
    let tool = req
        .tools
        .iter()
        .find(|t: &&Value| t["name"] == "task_create");
    tool.is_some_and(|t| t["defer_loading"] != true)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dm_message_asking_for_background_tasks_loads_the_tasks_family() {
    assert!(loads_tasks(true, STEP_ONE).await, "tool search on");
}

/// With tool search the asked family is held to the same ceiling as without: when it would
/// not fit, `task_create` stays deferred and searchable (theseus-s48k6).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_asked_family_on_tool_search_stays_under_the_ceiling() {
    let tight = rig_with(true, |c| c.tools.defer.admit_ceiling = 0.01);
    assert!(!loads_tasks_with(tight, STEP_ONE).await);
    assert!(
        loads_tasks(true, STEP_ONE).await,
        "the base config still loads it"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dm_message_asking_for_background_tasks_loads_the_tasks_family_without_tool_search() {
    assert!(loads_tasks(false, STEP_ONE).await, "tool search off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn everyday_task_words_do_not_load_the_family() {
    for message in [
        "what tasks are open?",
        "my tasks today are mostly email",
        "how do I finish a task faster",
        "list the tasks you did yesterday",
        "good morning",
    ] {
        for search in [true, false] {
            assert!(!loads_tasks(search, message).await, "{message} ({search})");
        }
    }
}

/// The shipped default. Until issue 137 a private place admitted the tasks family whatever the message said
/// (theseus-6su0y), which every test above turns off; since, `always_admitted_private` is empty, so the shipped
/// default is the words' rule alone: only a message that asks for a task loads them. (The name is the test's
/// from before.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_private_place_admits_the_tasks_whatever_the_words_are() {
    for search in [true, false] {
        for message in ["good morning", "what tasks are open?", STEP_ONE] {
            assert_eq!(
                loads_tasks_with(rig_with(search, |_| {}), message).await,
                message == STEP_ONE,
                "{message} ({search})"
            );
        }
    }
}

#[test]
fn the_dm_defaults_still_defer_tasks() {
    // Since issue 137 no place has a standing set: the DM defers the tasks, and the rest with them.
    assert_eq!(PlaceKind::Dm.defaults(), &[] as &[&str]);
}

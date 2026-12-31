//! What the content judge is offered (theseus-sh1n3): every item a turn writes, a harness tool's result
//! included, and never the harness's own words (the clock line).

use std::time::Instant;

use serde_json::json;
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::node::Body;
use crate::provider::Scripted;
use crate::session::SessionRecord;
use crate::turn::TurnRequest;

const PLAIN: &str = "Rename the call sites in the billing module.";

/// A turn on the live profile whose clock has a deadline of `secs`, as `--deadline` sets it.
async fn turn_with_deadline(
    core: &std::sync::Arc<crate::rpc::Core>,
    input: &str,
    secs: u64,
) -> TurnSubmitResult {
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let arrived = Instant::now();
    crate::turn::clock_step::set_deadline(&rec.session_id, arrived, Some(secs)).unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = EventSink::new(core.bus.clone(), &rec.session_id, None);
    core.runner
        .run(TurnRequest {
            prompt: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "test".into(),
            attachments: Vec::new(),
            arrived: Some(arrived),
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap()
}

/// A turn given a deadline appends `[The harness: N minutes left of this turn's M.]`, author
/// `harness:clock`, at its first loop. The clock's words are the harness's own and are no item: nothing
/// offers them to the judge.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_clock_line_is_never_offered_for_judgment() {
    let r = crate::tests_route::rig(None, 2, |_| {});
    let with = turn_with_deadline(&r.core, PLAIN, 840).await;
    // The clock's node really was written, so the test is not vacuous...
    let nodes = r.core.store.transcript(&with.session_id).unwrap();
    let clock: Vec<&str> = nodes
        .iter()
        .filter(|(_, n)| n.author.as_deref() == Some(crate::turn::clock_step::CLOCK_AUTHOR))
        .map(|(_, n)| n.id.as_str())
        .collect();
    assert!(
        !clock.is_empty(),
        "the turn wrote no clock line, so this proves nothing"
    );
    // ...and the harness's own words are never offered to the judge.
    let submitted = r.core.runner.judge.content_submitted();
    assert!(
        clock.iter().all(|id| !submitted.iter().any(|s| s == id)),
        "the clock line was offered for judgment: {submitted:?}"
    );
}

/// **The invariant, over a real turn** (theseus-sh1n3): every node a turn writes that is an item is a
/// node some hook site offered for judgment. Anything else is a node that is **never asked about**
/// (theseus-gyjyo.7: no sweep makes up for a site that forgets), and so a label never raised.
///
/// The turn here calls `task.create`, a tool the **harness** runs itself (`ToolRuntime::harness_done`):
/// the site that once wrote a result node and queued nothing. It writes the operator's message, a tool
/// call, a result and the model's reply, so the walk covers the ordinary kinds too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_item_a_turn_writes_is_offered_for_judgment() {
    use crate::tests_tasks::{answers_a_call, arranged, parent_session, rig as task_rig, ASK};
    let r = task_rig(
        |req| {
            if answers_a_call(req) {
                return Scripted::text("Started it.");
            }
            Scripted::tools(
                "Starting it.",
                &[(
                    "t_task",
                    "task_create",
                    json!({"brief": "CHILD: count to three", "budget_usd": 1.5,
                           "arrangement": arranged()}),
                )],
            )
        },
        |_| {},
    );
    let sid = parent_session(&r.core);
    crate::test_support::turn(&r.core, &sid, ASK).await;
    let submitted = r.core.runner.judge.content_submitted();
    let nodes = r.core.store.transcript(&sid).unwrap();
    let missed: Vec<String> = nodes
        .iter()
        .filter(|(_, n)| crate::content::item_text(n).is_some())
        .filter(|(_, n)| !submitted.contains(&n.id))
        .map(|(_, n)| format!("{} {:?} {:?}", n.id, n.kind, n.author))
        .collect();
    assert!(
        missed.is_empty(),
        "these are items and no site submits them, so nothing is ever asked \
         about them and a label they earn is never raised: {missed:#?}"
    );
    // Not vacuous: the harness tool's result really is in the transcript.
    assert!(
        nodes.iter().any(|(_, n)| matches!(&n.body,
            Body::ToolResult { tool, .. } if tool == crate::task::CREATE)),
        "no task.create result was written"
    );
}

//! `import.notes` through the whole core (issue 127): the model calls it in the owner's DM; the card lists every note
//! the write takes; only his own press writes,
//! exactly the card's notes whose path and sha256 still match, once; an agent's process, a channel and a yes in words
//! write nothing; a directory over the floor is never read; a shared place gets no card; and it is deferred. The notes
//! are invented and hold no person's name and no real path.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::{ConfirmPreview, SessionKind, TurnSubmitResult};

use super::notes_tool::{card_of, first_run, freeze, Card, CARD_KEY, TOOL, WIRE};
use super::{notes_dir, session_id_of};
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// The owner's Discord id, as `[places] owner` names it.
const OWNER: u64 = 900_000_000_000_000_013;

/// A rules note: the rule reads it as durable.
const RULES: &str = "\
- The gate runs before every commit, and you chain the commit with `&&`.
- Every commit subject is `area: what changed (<issue id>)`, in lower case.
- A lane never writes a shared file: those change only at the join.
";

/// A second rules note.
const MORE: &str = "\
- Always read the whole diff before you say yes to a branch.
- Every finding is fixed in the branch that found it, and never filed elsewhere.
- Measure a test that flakes alone before you call it flaky in a report.
";

/// A run log.
const LOG: &str = "Ran the suite after the rebase. Pushed it. Waiting for the reviewer now.\n";

/// A daemon started from a settings file (so the tool is registered), whose owner is [`OWNER`], with `script`.
fn rig(dir: &Path, script: Vec<Scripted>) -> Arc<Core> {
    let root = dir.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.config_file = Some(dir.join("theseus.toml"));
    cfg.index.enabled = false;
    cfg.validate().unwrap();
    let store = Store::open(&dir.join("store")).unwrap();
    Core::build(crate::rpc::Parts::for_tests(
        cfg,
        Arc::new(FakeProvider::scripted(script)),
        store,
    ))
    .unwrap()
}

/// A notes directory under `dir`: two rules notes and a run log.
fn notes_in(dir: &Path) -> std::path::PathBuf {
    let n = dir.join("notes");
    std::fs::create_dir_all(n.join("refs")).unwrap();
    std::fs::write(n.join("refs/building.md"), RULES).unwrap();
    std::fs::write(n.join("refs/review.md"), MORE).unwrap();
    std::fs::write(n.join("day-notes.md"), LOG).unwrap();
    n.canonicalize().unwrap()
}

/// One call of `import_notes` with `input`, then a closing line.
fn call(input: Value) -> Vec<Scripted> {
    vec![
        Scripted::tools("I'll ask you first.", &[("t1", WIRE, input)]),
        Scripted::text("Done."),
    ]
}

fn session(core: &Core, place: &str) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    core.outbox.bind_place(place, &r.session_id).unwrap();
    r.session_id
}

/// A turn in `sid` whose input arrives as `sink` says.
async fn turn_as(
    core: &Arc<Core>,
    sid: &str,
    input: &str,
    sink: impl FnOnce(crate::bus::EventSink) -> crate::bus::EventSink,
) -> TurnSubmitResult {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = sink(crate::bus::EventSink::new(core.bus.clone(), sid, None));
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap()
}

/// The owner's own turn in `sid`, typed in person.
async fn owners_turn(core: &Arc<Core>, sid: &str, input: &str) -> TurnSubmitResult {
    let mark = crate::view_gate::test_mark(&core.runner, sid, true);
    turn_as(core, sid, input, |s| {
        s.with_arrival(Some(mark)).from_owner(true)
    })
    .await
}

/// The tool results of `sid`.
fn said(core: &Core, sid: &str) -> Vec<String> {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .filter_map(|(_, n)| match n.body {
            crate::node::Body::ToolResult { content, .. } => Some(content),
            _ => None,
        })
        .collect()
}

/// Whether the note `rel` of `text` is in memory.
fn stored(core: &Core, rel: &str, text: &str) -> bool {
    let sid = session_id_of(&notes_dir::episode_id(rel, text));
    core.store
        .get_session::<SessionRecord>(&sid)
        .unwrap()
        .is_some()
}

/// The card lists every note and its reading; an agent's process, a channel and a yes in words write nothing; the
/// owner's press writes exactly the card's notes, skips one that changed since the card, and runs once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_owners_press_writes_exactly_what_the_card_listed() {
    let dir = crate::scratch::tempdir();
    let notes = notes_in(dir.path());
    let core = rig(dir.path(), call(json!({"dir": notes.to_string_lossy()})));
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "import my agent notes").await;
    assert_eq!(
        res.stop_reason,
        "awaiting_confirm",
        "{res:?} {:?}",
        said(&core, &sid)
    );
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    assert_eq!(q.tool, TOOL);
    let p = q.preview.clone().expect("the card lists the notes");
    assert_eq!(p.kind, ConfirmPreview::POST, "a post: no surface cuts it");
    for want in [
        "- refs/building.md",
        "- refs/review.md",
        "- day-notes.md",
        "Approve writes exactly these 3, once",
        "the judge says which are worth keeping",
    ] {
        assert!(p.body.contains(want), "{want}: {}", p.body);
    }
    // A note changed after the card: the press does not take it.
    std::fs::write(
        notes.join("refs/review.md"),
        format!("{MORE}- One more line, added later.\n"),
    )
    .unwrap();

    // Not the owner's hand: an agent's process, a channel, a yes in words. Nothing is written.
    let agent = crate::approval::Answerer {
        label: "the CLI".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: Some("agent:claude".into()),
    };
    for who in [agent, crate::test_support::stranger()] {
        assert!(
            core.confirm_action_with(
                &q.correlation_id,
                true,
                None,
                who.clone(),
                Default::default()
            )
            .is_err(),
            "{who:?}"
        );
    }
    let typed = core
        .answer_plain_act(&q, "yes", None, crate::test_support::owner_cli())
        .unwrap_err();
    assert!(typed.contains("a yes in words does not count"), "{typed}");
    assert!(
        !stored(&core, "refs/building.md", RULES),
        "nothing written yet"
    );

    core.confirm_action(
        &q.correlation_id,
        true,
        None,
        crate::test_support::owner_cli(),
    )
    .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
    let out = said(&core, &sid).join("\n");
    assert!(
        out.contains("Written on the owner's press: 2 notes into memory"),
        "{out}"
    );
    assert!(
        out.contains("Skipped, changed or gone since the card: refs/review.md"),
        "{out}"
    );
    assert!(
        stored(&core, "refs/building.md", RULES),
        "the card's note went in"
    );
    assert!(
        !stored(&core, "refs/review.md", MORE),
        "the changed one did not, old text"
    );
    let changed = format!("{MORE}- One more line, added later.\n");
    assert!(
        !stored(&core, "refs/review.md", &changed),
        "nor its new text"
    );
    assert!(stored(&core, "day-notes.md", LOG), "the run log too");
    // Once: the call's write is marked, and a second start is refused.
    assert!(!first_run(&core.store, &q.correlation_id));
}

/// Decline writes nothing at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decline_writes_nothing() {
    let dir = crate::scratch::tempdir();
    let notes = notes_in(dir.path());
    let core = rig(dir.path(), call(json!({"dir": notes.to_string_lossy()})));
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "import my agent notes").await;
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    let body = q.preview.clone().unwrap().body;
    assert!(body.contains("Approve writes exactly these 3"), "{body}");
    core.confirm_action(&q.correlation_id, false, Some("not now"), "test")
        .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
    for (rel, text) in [
        ("refs/building.md", RULES),
        ("refs/review.md", MORE),
        ("day-notes.md", LOG),
    ] {
        assert!(!stored(&core, rel, text), "{rel}");
    }
}

/// A directory that is, or holds, a floor path (here the state dir's parent) is never read: the card says why and
/// Approve writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_over_the_floor_is_never_read() {
    let dir = crate::scratch::tempdir();
    let _ = notes_in(dir.path());
    let root = dir.path().canonicalize().unwrap();
    let core = rig(dir.path(), call(json!({"dir": root.to_string_lossy()})));
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "import everything").await;
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    let body = q.preview.clone().unwrap().body;
    assert!(body.contains("a path Theseus guards"), "{body}");
    assert!(body.contains("Approve writes nothing"), "{body}");
    core.confirm_action(
        &q.correlation_id,
        true,
        None,
        crate::test_support::owner_cli(),
    )
    .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
    assert!(said(&core, &sid).join("\n").contains("Nothing was written"));
    assert!(!stored(&core, "notes/refs/building.md", RULES));
    assert!(!stored(&core, "refs/building.md", RULES));
}

/// Deferred everywhere, in the owner's runs' family.
#[test]
fn it_is_deferred_in_the_owners_runs_family() {
    assert_eq!(crate::tools_defer::family::of_wire(WIRE), "owner-runs");
    let (started, _dir) =
        crate::tests_first_request::rig_started(crate::tests_first_request::OWNER_SHAPE);
    assert!(started.tools.registry.get(TOOL).is_some());
    for kind in crate::tools_defer::PlaceKind::ALL {
        let loaded = started.first_request(kind.as_str()).unwrap().loaded;
        assert!(!loaded.iter().any(|t| t == WIRE), "{kind:?}: {loaded:?}");
    }
}

fn refused_here(core: &Core, sid: &str, res: &TurnSubmitResult, says: &str, who: &str) {
    assert_ne!(res.stop_reason, "awaiting_confirm", "{who}: {res:?}");
    assert!(
        core.pending_confirms(sid).unwrap().is_empty(),
        "{who}: a card was raised"
    );
    let results = said(core, sid);
    assert_eq!(results.len(), 1, "{who}: {results:?}");
    assert!(results[0].contains(says), "{who}: {}", results[0]);
}

/// The wall, as `judge.backfill`'s (`config_change::tests_wall`'s cases): the owner's own turn in a private place may
/// call it, a guild channel he trusts included, and nobody else's. Another person's turn in that channel, a task and
/// a shared channel are each refused before any card; his DM and the terminal ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_owners_own_private_turn_may_call_it() {
    let trusted = "channel:900000000000000079";
    let fresh = || {
        let dir = crate::scratch::tempdir();
        let notes = notes_in(dir.path());
        let core = rig(dir.path(), call(json!({"dir": notes.to_string_lossy()})));
        core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
        (core, dir)
    };
    // His own turn in the channel he trusts asks, as in his DM.
    let (core, _d) = fresh();
    let sid = session(&core, trusted);
    let mark = crate::config_change::tests_wall::mark_of(OWNER, true);
    let res = turn_as(&core, &sid, "import my notes", |s| {
        s.with_arrival(Some(mark)).from_owner(true)
    })
    .await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    // Another person's turn in it.
    let (core, _d) = fresh();
    let sid = session(&core, trusted);
    let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
    let res = turn_as(&core, &sid, "import my notes", |s| {
        s.with_arrival(Some(guest))
    })
    .await;
    refused_here(
        &core,
        &sid,
        &res,
        crate::config_change::wall::OTHERS_TAIL,
        "a guest",
    );
    // A shared channel.
    let (core, _d) = fresh();
    let place = "channel:900000000000000077";
    let sid = session(&core, place);
    let res = owners_turn(&core, &sid, "import my notes").await;
    refused_here(&core, &sid, &res, "not offered in a shared one", place);
    // A task's session.
    let (core, _d) = fresh();
    let parent = session(&core, "dm:1");
    let mut rec = SessionRecord::new(SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent,
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let res = owners_turn(&core, &rec.session_id, "import my notes").await;
    refused_here(
        &core,
        &rec.session_id,
        &res,
        "not for a task's session",
        "a task",
    );
    // His DM and his terminal ask.
    for place in [Some(format!("dm:{OWNER}")), None] {
        let (core, _d) = fresh();
        let sid = match &place {
            Some(p) => session(&core, p),
            None => {
                let s = SessionRecord::new(SessionKind::Conversation, None);
                core.store.put_session(&s.session_id, &s).unwrap();
                s.session_id
            }
        };
        let res = owners_turn(&core, &sid, "import my notes").await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{place:?}: {res:?}");
    }
}

/// A card kept by an earlier build, which marked notes as not written, is not drawn again from today's files: the owner's
/// press would answer a question he was not asked. (Planted revert: `freeze` draws whatever does not read.)
#[test]
fn a_card_this_build_cannot_read_is_never_drawn_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(&dir.path().join("store")).unwrap();
    let old = json!({"dir": "/notes", "tag": "notes", "keep_run_state": false, "body": "2 notes",
        "notes": [{"rel": "log.md", "sha256": "ab", "refused": "one day's work"}]});
    store.put_meta(&format!("{CARD_KEY}call_1"), &old).unwrap();
    assert_eq!(freeze(&store, "call_1", Card::default), None);
    assert_eq!(card_of(&store, "call_1"), None);
    assert!(freeze(&store, "call_2", Card::default).is_some());
}

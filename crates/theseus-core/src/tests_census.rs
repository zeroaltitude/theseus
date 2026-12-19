//! `context.census` (theseus-7m7w.1): the next request counted part by part. The parts add up to the
//! compile's own total, each tool's line is its definition's bytes, the system and the tools are the ones a
//! turn then sends, the use is the ledger's, and the answer is stable.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::census::{ContextCensusParams, ContextCensusResult, PLACES};
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::provider::{FakeProvider, ProviderRequest, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

struct Rig {
    core: Arc<Core>,
    fake: Arc<FakeProvider>,
    dir: tempfile::TempDir,
}

fn rig(script: Vec<Scripted>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    std::fs::write(root.join("RULES.md"), "Keep the tide tables dry.\n").unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.context.files = vec![format!("{}/RULES.md", root.display()).into()];
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script));
    let core = Core::build(crate::rpc::Parts::for_tests(cfg, fake.clone(), store)).unwrap();
    Rig { core, fake, dir }
}

fn census(
    core: &Core,
    session: Option<&str>,
    place: Option<&str>,
) -> (ContextCensusResult, ProviderRequest) {
    let (r, req, _) = core
        .context_census(&ContextCensusParams {
            session_id: session.map(str::to_string),
            place: place.map(str::to_string),
            exact: false,
        })
        .unwrap();
    (r, req)
}

async fn turn(core: &Arc<Core>, session: Option<&str>, input: &str) -> TurnSubmitResult {
    let rec = match session {
        Some(id) => core
            .store
            .get_session::<SessionRecord>(id)
            .unwrap()
            .unwrap(),
        None => {
            let r = SessionRecord::new(SessionKind::Conversation, None);
            core.store.put_session(&r.session_id, &r).unwrap();
            r
        }
    };
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = EventSink::new(core.bus.clone(), &rec.session_id, None);
    core.runner
        .run(TurnRequest {
            prompt: None,
            answer_at: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            surface: None,
        })
        .await
        .unwrap()
}

/// `req` with one message, who am I as this test builds it for the request's spec (the live profile, the
/// request's model, the persona in play: the book's default, the built-in one in this rig), its cache mark as the
/// request carries it on a front that is the block alone (none).
fn who_alone(core: &Core, req: &ProviderRequest) -> ProviderRequest {
    let (live, _) = core.live_profile();
    let persona = core.personas().persona_for(None, None).name;
    let who = crate::view::who::text(&crate::view::who::Who {
        profile: &live,
        model: &req.model,
        persona: &persona,
    });
    ProviderRequest {
        messages: vec![json!({"role": "user", "content": [{"type": "text", "text": who}]})],
        ..req.clone()
    }
}

/// The tokens `req`'s messages add to its estimate: the request less the same request with no message.
fn adds(req: &ProviderRequest) -> u64 {
    let bare = ProviderRequest {
        messages: vec![],
        ..req.clone()
    };
    req.estimate_tokens() - bare.estimate_tokens()
}

/// What the fake provider (it counts by the estimate) answers for `req` as `exact` sends it: its server tools
/// left out.
fn counted(req: &ProviderRequest) -> u64 {
    let mut req = req.clone();
    req.tools
        .retain(|t| t.get("type").is_none_or(|ty| ty == "custom"));
    req.estimate_tokens()
}

fn json_len(v: &Value) -> u64 {
    serde_json::to_string(v).unwrap().len() as u64
}

/// The parts of every kind of place add up to the request's total, which is the compile's own estimate.
#[test]
fn the_parts_add_up_to_the_compiles_total() {
    let r = rig(vec![]);
    for place in PLACES {
        let (c, req) = census(&r.core, None, Some(place));
        assert_eq!(
            c.parts_sum(),
            c.total_tokens,
            "{place}: system + tools + messages + images"
        );
        assert_eq!(
            c.total_tokens,
            req.estimate_tokens(),
            "{place}: the request's estimate"
        );
        assert_eq!(
            c.total_tokens, c.compile_tokens,
            "{place}: the compile's figure"
        );
        let blocks: u64 = c.system.iter().map(|b| b.tokens).sum();
        assert_eq!(blocks, c.system_tokens, "{place}");
        for b in &c.system {
            let parts: u64 = b.parts.iter().map(|p| p.tokens).sum();
            assert_eq!(parts + b.framing, b.tokens, "{place} {}", b.block);
            let bytes: u64 = b.parts.iter().map(|p| p.bytes).sum();
            assert_eq!(
                bytes, b.bytes,
                "{place} {}: the sections cover the block",
                b.block
            );
        }
        let tools: u64 = c.tools.iter().map(|t| t.tokens).sum();
        assert_eq!(tools, c.tools_tokens, "{place}");
        assert!(c.tools_tokens > 0 && c.system_tokens > 0, "{place}");
        let who = who_alone(&r.core, &req);
        assert_eq!(
            req.messages, who.messages,
            "{place}: a fresh session's one message is who am I"
        );
        assert_eq!(
            c.messages_tokens,
            adds(&who),
            "{place}: a fresh session's messages are who am I's tokens"
        );
    }
}

/// Each tool's line is its definition's bytes: the description's, the schema's, and the rest, and its tokens
/// are its three parts'.
#[test]
fn each_tools_line_matches_its_definition_s_bytes() {
    let r = rig(vec![]);
    let (c, req) = census(&r.core, None, None);
    assert_eq!(
        c.tools.len(),
        req.tools.len(),
        "a tool left out of the census"
    );
    for (line, def) in c.tools.iter().zip(&req.tools) {
        assert_eq!(line.name, def["name"].as_str().unwrap());
        assert_eq!(
            line.schema_bytes,
            json_len(&def["input_schema"]),
            "{}",
            line.name
        );
        assert_eq!(
            line.description_bytes,
            json_len(&def["description"]),
            "{}",
            line.name
        );
        assert_eq!(
            line.bytes,
            json_len(def),
            "{}: the definition as the request carries it",
            line.name
        );
        assert!(
            line.description_tokens + line.schema_tokens <= line.tokens,
            "{}",
            line.name
        );
    }
    let total: u64 = c.tools.iter().map(|t| t.bytes).sum();
    assert_eq!(
        total,
        json_len(&Value::Array(req.tools.clone())) - (req.tools.len() as u64 - 1) - 2
    );
}

/// What the census compiles is what a turn then sends: the same system blocks and the same tools, byte for
/// byte, and the turn's request is the census's plus its message.
#[tokio::test]
async fn a_fresh_census_is_the_first_request_a_turn_sends() {
    let r = rig(vec![Scripted::text("Aye.")]);
    let (_, ahead) = census(&r.core, None, Some("cli"));
    turn(&r.core, None, "Where is the harbour?").await;
    let sent = r.fake.requests().remove(0);
    assert_eq!(sent.system, ahead.system, "the system blocks");
    assert_eq!(sent.tools, ahead.tools, "the tools");
}

/// A session's next request, as the view builds it: its exchange in the window, a new chain as every view
/// turn is, and the parts adding up to the whole.
#[tokio::test]
async fn a_sessions_next_request_lays_its_exchange_in_the_window() {
    let r = rig(vec![Scripted::text("Aye."), Scripted::text("Aye again.")]);
    let first = turn(&r.core, None, "Where is the harbour?").await;
    let sid = first.session_id;
    let (c, req) = census(&r.core, Some(&sid), None);
    assert_eq!(c.place, "session");
    assert_eq!(c.session_id.as_deref(), Some(sid.as_str()));
    assert_eq!(c.compile, "recompile", "a view turn begins its chain");
    assert!(c.messages_tokens > 0, "{c:?}");
    assert_eq!(c.parts_sum(), c.total_tokens);
    let sent = serde_json::to_string(&req.messages).unwrap();
    assert!(
        sent.contains("Where is the harbour?"),
        "the question: {sent}"
    );
    assert_eq!(
        sent.matches("Aye.").count(),
        1,
        "and the answer, once: {sent}"
    );
}

/// Tools are counted in the ledger by what was planned, with the last call's time.
#[tokio::test]
async fn a_tools_use_is_the_ledgers_calls_in_the_window() {
    let work = rig(vec![
        Scripted::tools("", &[("t1", "fs_list", json!({"path": "."}))]),
        Scripted::text("Done."),
    ]);
    let (before, _) = census(&work.core, None, None);
    assert!(before.use_unread.is_none(), "{:?}", before.use_unread);
    assert!(before
        .tools
        .iter()
        .all(|t| t.calls == 0 && t.last_call_ms.is_none()));
    turn(&work.core, None, "List the dock.").await;
    let (after, _) = census(&work.core, None, None);
    let list = after.tools.iter().find(|t| t.name == "fs_list").unwrap();
    assert_eq!(list.calls, 1, "{list:?}");
    assert!(list.last_call_ms.is_some());
    assert_eq!(
        after.tools.iter().map(|t| t.calls).sum::<u64>(),
        1,
        "no other tool was called"
    );
    let _ = &work.dir;
}

/// The answer is the same twice (but for its time) and its JSON has the same keys.
#[test]
fn the_answer_is_stable() {
    let r = rig(vec![]);
    let mut a = serde_json::to_value(census(&r.core, None, None).0).unwrap();
    let mut b = serde_json::to_value(census(&r.core, None, None).0).unwrap();
    for v in [&mut a, &mut b] {
        v["ms"] = json!(0);
        v["use_since_ms"] = json!(0);
    }
    assert_eq!(a, b);
    let keys: Vec<&str> = a.as_object().unwrap().keys().map(String::as_str).collect();
    for k in [
        "place",
        "class",
        "model",
        "compile",
        "system",
        "tools",
        "total_tokens",
        "tools_tokens",
    ] {
        assert!(keys.contains(&k), "{k} in {keys:?}");
    }
}

/// A place the census does not know, and a session that takes no turn, are refused with words.
#[test]
fn a_place_or_session_it_cannot_count_is_refused() {
    let r = rig(vec![]);
    let e = r
        .core
        .context_census(&ContextCensusParams {
            place: Some("moon".into()),
            ..ContextCensusParams::default()
        })
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("no place kind") && e.contains(&PLACES.join(", ")),
        "{e}"
    );
    let e = r
        .core
        .context_census(&ContextCensusParams {
            session_id: Some("ses_nobody".into()),
            ..ContextCensusParams::default()
        })
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("no session"), "{e}");
}

/// `exact` asks the provider to count and reads the counts back; a provider that cannot says why.
#[tokio::test]
async fn exact_asks_the_provider_to_count() {
    let r = rig(vec![]);
    let c = r
        .core
        .context_census_exact(ContextCensusParams {
            exact: true,
            ..ContextCensusParams::default()
        })
        .await
        .unwrap();
    let e = c.exact.expect("the fake provider counts by the estimate");
    // A fresh session has no message of the person's to count (theseus-7okz9): its one message is who am I
    // (`view::who`), so its total is the count of the request with that block alone, and the fake counts by the
    // estimate, which the smallest form's own word rounds by a token.
    let (_, req) = census(&r.core, None, None);
    assert_eq!(e.total, counted(&who_alone(&r.core, &req)), "{e:?}");
    assert_eq!(e.total, e.system + e.tools + e.messages);
    assert!(
        e.total.abs_diff(c.total_tokens) <= 2,
        "{e:?} {}",
        c.total_tokens
    );
    assert!(e.tools > 0 && e.system > 0);
    assert!(c.exact_error.is_none());
    let plain = r
        .core
        .context_census_exact(ContextCensusParams::default())
        .await
        .unwrap();
    assert!(plain.exact.is_none() && plain.exact_error.is_none());
}

/// The counter refuses a request with no message (HTTP 400, as the API answers), and a fresh session's first
/// request has none of the person's yet (theseus-7okz9: `theseus census --exact` on a fresh session answered a
/// 400): its one message is who am I (`view::who`), laid by code, so it is counted whole and answers no error.
#[tokio::test]
async fn exact_on_a_fresh_session_counts_with_no_message() {
    let r = rig(vec![]);
    for place in ["cli", "dm", "task", "harness"] {
        let (_, req) = census(&r.core, None, Some(place));
        let who = who_alone(&r.core, &req);
        let c = r
            .core
            .context_census_exact(ContextCensusParams {
                place: Some(place.into()),
                exact: true,
                ..ContextCensusParams::default()
            })
            .await
            .unwrap();
        assert_eq!(
            req.messages, who.messages,
            "{place}: a fresh session's one message is who am I"
        );
        assert_eq!(
            c.messages_tokens,
            adds(&who),
            "{place}: a fresh session's messages are who am I's tokens"
        );
        assert!(c.exact_error.is_none(), "{place}: {:?}", c.exact_error);
        let e = c
            .exact
            .unwrap_or_else(|| panic!("{place}: no exact counts"));
        assert!(e.system > 0 && e.tools > 0, "{place}: {e:?}");
        assert_eq!(
            e.messages,
            counted(&who) - e.system - e.tools,
            "{place}: the messages counted are who am I: {e:?}"
        );
        assert_eq!(e.total, e.system + e.tools + e.messages, "{place}: {e:?}");
    }
}

/// The counter refuses a request with no message (HTTP 400, as the API answers, theseus-7okz9). A session's
/// request always carries who am I now, but `exact` keeps its path for a request with none, driven here
/// directly: it counts the system and the tools over the smallest form, its messages none, and asks the counter
/// nothing it would refuse.
#[tokio::test]
async fn exact_counts_a_request_with_no_message_without_a_refusal() {
    let r = rig(vec![]);
    let (_, mut req) = census(&r.core, None, Some("cli"));
    req.messages.clear();
    let e = crate::census::exact_counts(r.fake.as_ref(), &req)
        .await
        .unwrap();
    assert!(e.system > 0 && e.tools > 0, "{e:?}");
    assert_eq!(e.messages, 0, "{e:?}");
    assert_eq!(e.total, e.system + e.tools, "{e:?}");
}

/// Once a session has a message the request is counted whole, the messages the rest of it.
#[tokio::test]
async fn exact_on_a_session_with_messages_counts_the_whole_request() {
    let r = rig(vec![Scripted::text("Aye.")]);
    let done = turn(&r.core, None, "How deep is the harbour?").await;
    let c = r
        .core
        .context_census_exact(ContextCensusParams {
            session_id: Some(done.session_id),
            exact: true,
            ..ContextCensusParams::default()
        })
        .await
        .unwrap();
    assert!(c.exact_error.is_none(), "{:?}", c.exact_error);
    let e = c.exact.unwrap();
    assert!(
        e.messages > 0 && e.total == e.system + e.tools + e.messages,
        "{e:?}"
    );
}

/// With deferred tools (theseus-7m7w.2), the census counts the request a turn
/// sends: the same tools, deferred as the turn defers them, each deferred
/// line marked, and the parts still the compile's total (the deferred tools'
/// constant on the first one's line, the search tool at its own).
///
/// But for what the turn *admits*. The census is the place's first-request
/// budget — what a request costs before any family is admitted
/// (`first_request`) — and a turn admits what its message names, what Jev
/// judges relevant, and, in a private place, the standing list
/// `[tools.defer] always_admitted_private` names (theseus-6su0y). Each of
/// those rides past the budget by exactly its own size, under the ceiling,
/// and is in the turn's request and not in the census's. This test holds the
/// difference to exactly the standing list, and the rest byte for byte.
#[tokio::test]
async fn with_tools_deferred_the_census_is_the_request_a_turn_sends() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::example();
    cfg.tools.roots = vec![];
    // The standing list is empty by default since issue 137; this is the mechanism, with the tasks on it.
    cfg.tools.defer.always_admitted_private = vec!["tasks".into()];
    cfg.server.state_dir = dir.path().to_string_lossy().into_owned();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(vec![Scripted::text("Aye.")]));
    let mut parts = crate::rpc::Parts::for_tests(cfg, fake.clone(), store);
    parts.cfg.tools.defer.enabled = true;
    let core = Core::build(parts).unwrap();
    let (c, ahead) = census(&core, None, Some("cli"));
    assert!(c.tools.iter().any(|t| t.deferred), "{:?}", c.tools);
    assert_eq!(
        c.tools.iter().filter(|t| t.deferred).count(),
        ahead
            .tools
            .iter()
            .filter(|t| t.get("defer_loading") == Some(&Value::Bool(true)))
            .count()
    );
    assert_eq!(c.parts_sum(), c.total_tokens);
    assert_eq!(
        c.total_tokens,
        ahead.estimate_tokens(),
        "the request's estimate"
    );
    let tools: u64 = c.tools.iter().map(|t| t.tokens).sum();
    assert_eq!(tools, c.tools_tokens);
    turn(&core, None, "Where is the harbour?").await;
    let sent = fake.requests().remove(0);
    // The cli is a private place, so the turn admitted the standing list and the census did
    // not. Everything else is byte for byte.
    let standing = |t: &Value| {
        t["name"]
            .as_str()
            .map(crate::tools_defer::family::of_wire)
            .is_some_and(|f| core.cfg.tools.defer.always_admitted_private.contains(&f))
    };
    assert!(
        sent.tools.iter().any(standing)
            && sent
                .tools
                .iter()
                .filter(|t| standing(t))
                .all(|t| t.get("defer_loading").is_none()),
        "the turn admitted the standing list"
    );
    assert!(
        ahead
            .tools
            .iter()
            .filter(|t| standing(t))
            .all(|t| t.get("defer_loading") == Some(&Value::Bool(true))),
        "the census counted it deferred"
    );
    let rest = |ts: &[Value]| {
        ts.iter()
            .filter(|t| !standing(t))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rest(&sent.tools),
        rest(&ahead.tools),
        "the tools, deferred as sent"
    );
    assert_eq!(sent.system, ahead.system, "the system blocks");
}

/// The census names what the request carries: the context files' block is `context`, each persona file a part of
/// its own under its file's name, the session's block `session` (theseus-nsp9l.1: it printed the 11 KB of persona
/// files as `session · directory` and the one `Directory:` line as `system · directory`), and the parts still
/// add up to the turn's total.
#[test]
fn census_names_the_context_block_and_each_persona_file() {
    let (core, _dir) = crate::tests_first_request::rig_of(crate::tests_first_request::OWNER_SHAPE);
    let place = |p: &str| {
        let (c, req, _) = core
            .context_census(&ContextCensusParams {
                place: Some(p.into()),
                ..ContextCensusParams::default()
            })
            .unwrap();
        (c, req)
    };
    let (cli, _) = place("cli");
    let blocks: Vec<&str> = cli.system.iter().map(|b| b.block.as_str()).collect();
    assert_eq!(blocks, ["header", "context", "session"], "{blocks:?}");
    let context = &cli.system[1];
    let parts: Vec<&str> = context.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        parts,
        ["alder.md"],
        "a cli carries the persona in play alone"
    );
    assert_eq!(cli.system[2].parts[0].name, "directory");
    assert_eq!(cli.parts_sum(), cli.total_tokens);
    let (dm, _) = place("dm");
    let parts: Vec<&str> = dm.system[1].parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        parts,
        [
            "alder.md",
            "brook.md",
            "cinder.md",
            "dune.md",
            "ember.md",
            "joins"
        ],
        "a DM carries every persona's file, the blank lines between them the joins"
    );
    assert_eq!(dm.parts_sum(), dm.total_tokens);
    assert_eq!(core.first_request("dm").unwrap().tokens, dm.total_tokens);
}

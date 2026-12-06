//! A tool a provider refuses (issue 71, line 2), through the whole core and a fake provider that refuses a request
//! as Anthropic's API does: a 400 that names the tool by its place in the request, `tools.<n>.custom.input_schema`.
//! The tool is set aside for every session, the turn that met the 400 goes on without it, the owner is told once, and
//! `mcp.list` says which tool and why. A 400 about anything else is not this tool's, and fails the turn as it did.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use theseus_mcp::fake::{self, Fake};
use theseus_tools::Tool;

use super::{ledgered, offered, rig_build, rig_with, server_cfg, session, until, InProcess};
use super::{Rig, StoredList};
use crate::bus::EventSink;
use crate::config::mcp::McpOauth;
use crate::mcp::aside::Refusal;
use crate::mcp::{Listed, McpBoard, McpCatalog, Server};
use crate::provider::{ProviderError, ProviderRequest, Scripted};
use crate::secrets::{Secret, SecretBoard};
use crate::session::SessionRecord;
use crate::turn::TurnRequest;

const PICK: &str = "mcp__fake__pick";

/// An invented value, padded as a token may be.
const KEPT: &str = "tuvo-4471-brag-9036-felk=";

fn refusal(message: String) -> Scripted {
    Scripted::Fail(ProviderError::InvalidRequest {
        status: 400,
        message,
    })
}

/// Anthropic's refusal of a tool whose schema it cannot take, as its token-count endpoint words it.
fn refuses_the_schema_of(n: usize) -> Scripted {
    refusal(format!(
        "invalid_request_error: tools.{n}.custom.input_schema: JSON schema is invalid. It must \
         match JSON Schema draft 2020-12 (https://json-schema.org/draft/2020-12)."
    ))
}

/// A fake provider that refuses every request that offers `PICK`, as the provider does a tool whose schema it
/// cannot take, and answers any other.
fn refuses_pick(req: &ProviderRequest) -> Scripted {
    match req.tools.iter().position(|t| t["name"] == PICK) {
        Some(n) => refuses_the_schema_of(n),
        None => Scripted::text("Done."),
    }
}

type Script = Box<dyn Fn(&ProviderRequest) -> Scripted + Send + Sync>;

fn with_pick(script: Script) -> Rig {
    let connect = Arc::new(InProcess::default());
    connect.fakes.lock().unwrap().insert(
        "fake".into(),
        Fake::new(fake::Config {
            root_combinator: true,
            ..Default::default()
        }),
    );
    rig_build(connect, server_cfg(&[]), script, |_| {})
}

/// What a request sends for the offered tool `wire`: its definition, as the catalog makes it.
fn sent(catalog: &McpCatalog, wire: &str) -> serde_json::Value {
    let t = catalog.by_wire(wire).expect("offered");
    json!({"name": wire, "description": t.description(), "input_schema": t.input_schema()})
}

/// A turn on `input`, whatever becomes of it.
async fn try_turn(
    core: &Arc<crate::Core>,
    sid: &str,
    input: &str,
) -> anyhow::Result<theseus_protocol::TurnSubmitResult> {
    let rec: SessionRecord = core.store.get_session(sid).unwrap().unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink: EventSink::new(core.bus.clone(), sid, None),
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
}

/// The notices the owner was told of a tool set aside.
fn told(r: &Rig) -> Vec<serde_json::Value> {
    r.core
        .outbox
        .open_for(crate::outbox::OPERATOR_TARGET)
        .iter()
        .filter(|a| crate::outbox::kind_of(a) == "mcp_changed")
        .map(|a| crate::outbox::body_of(a).clone())
        .filter(|b| b.get("aside").is_some())
        .collect()
}

async fn started(r: &Rig) -> Arc<Server> {
    r.core.mcp.start();
    let s = r.core.mcp.server("fake").unwrap().clone();
    assert!(s.client(Duration::from_secs(10)).await.is_ok());
    until("pick in the catalog", || {
        r.core.tools.mcp.by_wire(PICK).is_some()
    })
    .await;
    s
}

/// The brief's test: the provider refuses the first request with a 400 that names `pick` by its place; the
/// catalog stops offering it, the call is made again at once without it and the turn answers, the owner is told
/// once, naming the tool, and every later request of every session is offered the server's other tools alone.
#[tokio::test]
async fn a_tool_a_provider_refuses_is_set_aside_and_the_turn_goes_on() {
    let r = with_pick(Box::new(refuses_pick));
    let s = started(&r).await;
    let sid = session(&r.core, None);
    let res = try_turn(&r.core, &sid, "hello")
        .await
        .expect("the turn answers");
    assert_eq!(res.output, "Done.");
    let reqs = r.model.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2, "the refused call and its retry");
    assert!(offered(&reqs[0]).contains(&PICK.to_string()));
    assert!(!offered(&reqs[1]).contains(&PICK.to_string()));
    assert!(
        offered(&reqs[1]).contains(&"mcp__fake__echo".to_string()),
        "the server's other tools stay offered"
    );
    assert!(
        ledgered(&r.core, "turn.failed").is_empty(),
        "the turn answered"
    );

    // The catalog, `mcp.list` and health say which tool, and why: its name, not its place.
    assert!(r.core.tools.mcp.by_wire(PICK).is_none());
    assert!(r.core.tools.mcp.by_wire("mcp__fake__echo").is_some());
    let listed = r.core.mcp.list(&r.core.tools);
    assert!(!listed.tools.iter().any(|t| t.tool == "pick"));
    assert_eq!(listed.aside.len(), 1, "{:?}", listed.aside);
    let a = &listed.aside[0];
    assert_eq!(
        (
            a.server.as_str(),
            a.tool.as_str(),
            a.wire_name.as_str(),
            a.by.as_str()
        ),
        ("fake", "pick", PICK, "provider")
    );
    assert!(
        a.why.starts_with("input_schema: JSON schema is invalid"),
        "{}",
        a.why
    );
    assert!(
        !a.why.contains("tools."),
        "the tool is named, not its place: {}",
        a.why
    );
    assert!(a.at_ms.is_some());
    let status = |name: &str| {
        r.core
            .mcp
            .status()
            .into_iter()
            .find(|s| s.name == name)
            .unwrap()
    };
    assert_eq!(status("fake").aside, 1, "health's line says how many");

    // The owner is told once, naming the tool, and the row says the same.
    until("the notice", || !told(&r).is_empty()).await;
    let notices = told(&r);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0]["aside"], PICK);
    assert_eq!(notices[0]["server"], "fake");
    let said = notices[0]["summary"].as_str().unwrap();
    assert!(
        said.starts_with("the provider refused it (input_schema:"),
        "{said}"
    );
    assert!(!said.contains("tools."), "{said}");
    let rows = ledgered(&r.core, "mcp.tool_set_aside");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (&rows[0]["server"], &rows[0]["tool"], &rows[0]["wire"]),
        (&json!("fake"), &json!("pick"), &json!(PICK))
    );

    // Another session meets no 400, and says nothing again.
    let other = session(&r.core, None);
    try_turn(&r.core, &other, "hello again")
        .await
        .expect("the turn answers");
    let reqs = r.model.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 3, "no refused call this time");
    assert!(!offered(&reqs[2]).contains(&PICK.to_string()));
    assert_eq!(told(&r).len(), 1, "once");
    assert_eq!(ledgered(&r.core, "mcp.tool_set_aside").len(), 1);

    // The server lists the same definition again (a restart, a `list_changed`): still set aside, and not told again.
    let kept = s.live().tools.clone();
    assert!(
        kept.iter().any(|t| t.name == "pick"),
        "the server's own list is kept as it is"
    );
    r.core.mcp.apply(&s, kept.clone());
    assert!(r.core.tools.mcp.by_wire(PICK).is_none());
    assert_eq!(r.core.mcp.list(&r.core.tools).aside.len(), 1);
    assert_eq!(told(&r).len(), 1);

    // A definition it lists differently is offered again: the listing is what can have changed what was refused.
    let mut changed = kept;
    let pick = changed.iter_mut().find(|t| t.name == "pick").unwrap();
    pick.description = Some("Picks a size, as the server now says.".into());
    r.core.mcp.apply(&s, changed);
    assert!(r.core.tools.mcp.by_wire(PICK).is_some(), "offered again");
    assert!(r.core.mcp.list(&r.core.tools).aside.is_empty());
    assert_eq!(status("fake").aside, 0);
    r.core.mcp.stop();
}

/// Both ways: a 400 about something else in the request is not a tool's, whatever it says of `tools`, and a tool
/// that is not an MCP tool is never set aside. The turn fails as it did, and nothing is set aside or said.
#[tokio::test]
async fn a_400_that_is_not_about_an_mcp_tools_definition_sets_nothing_aside() {
    /// Refuses every request, as the last words of the turn's input choose.
    fn elsewhere(req: &ProviderRequest) -> Scripted {
        let first_built_in = req
            .tools
            .iter()
            .position(|t| !t["name"].as_str().unwrap().starts_with("mcp__"))
            .unwrap();
        let says = req.messages.last().unwrap()["content"].to_string();
        refusal(if says.contains("zzcache") {
            "invalid_request_error: tools.0.cache_control: Extra inputs are not permitted".into()
        } else if says.contains("zzbuiltin") {
            format!("invalid_request_error: tools.{first_built_in}.custom.input_schema: nope")
        } else {
            "invalid_request_error: messages.0.content: Input should be a valid list".into()
        })
    }
    for words in ["zzcache", "zzbuiltin", "zzmessages"] {
        let r = with_pick(Box::new(elsewhere));
        started(&r).await;
        let sid = session(&r.core, None);
        let err = try_turn(&r.core, &sid, words)
            .await
            .expect_err("the provider refuses it, and not for a tool of an MCP server");
        assert_eq!(
            err.downcast_ref::<crate::turn::TurnError>().unwrap().class,
            "invalid_request",
            "{words}"
        );
        assert_eq!(
            r.model.requests.lock().unwrap().len(),
            1,
            "{words}: no second call"
        );
        assert!(
            r.core.tools.mcp.by_wire(PICK).is_some(),
            "{words}: still offered"
        );
        assert!(r.core.mcp.list(&r.core.tools).aside.is_empty(), "{words}");
        assert!(
            ledgered(&r.core, "mcp.tool_set_aside").is_empty(),
            "{words}"
        );
        assert!(told(&r).is_empty(), "{words}");
        r.core.mcp.stop();
    }
}

/// A server whose tools a provider refuses one at a time costs a refused call each, and a turn does not make
/// hundreds of them: after `PER_TURN` it fails as it did, and what was set aside stays so.
#[tokio::test]
async fn a_turn_sets_aside_so_many_tools_and_then_fails() {
    fn refuses_the_first_tool_of_the_server(req: &ProviderRequest) -> Scripted {
        match req.tools.iter().position(|t| {
            t["name"]
                .as_str()
                .is_some_and(|n| n.starts_with("mcp__fake__"))
        }) {
            Some(n) => refuses_the_schema_of(n),
            None => Scripted::text("Done."),
        }
    }
    let tools: Vec<Listed> = (0..20)
        .map(|i| {
            serde_json::from_value(json!({"name": format!("t{i:02}"),
                "inputSchema": {"type": "object"}}))
            .unwrap()
        })
        .collect();
    let list = StoredList {
        digest: crate::mcp::digest(&tools),
        tools,
    };
    let r = rig_build(
        InProcess::with(&[("fake", fake::Mode::Ok)]),
        server_cfg(&[]),
        Box::new(refuses_the_first_tool_of_the_server),
        |store| {
            store
                .put_meta(&format!("{}fake", crate::mcp::STORED_PREFIX), &list)
                .unwrap();
        },
    );
    assert_eq!(
        r.core.tools.mcp.all().len(),
        20,
        "the stored list is offered at once"
    );
    let sid = session(&r.core, None);
    let err = try_turn(&r.core, &sid, "hello")
        .await
        .expect_err("the 17th refusal fails the turn");
    assert_eq!(
        err.downcast_ref::<crate::turn::TurnError>().unwrap().class,
        "invalid_request"
    );
    assert_eq!(
        r.model.requests.lock().unwrap().len(),
        crate::mcp::aside::PER_TURN + 1,
        "a refused call for each tool set aside, and the last"
    );
    assert_eq!(
        r.core.tools.mcp.all().len(),
        20 - crate::mcp::aside::PER_TURN
    );
    assert_eq!(
        r.core.mcp.list(&r.core.tools).aside.len(),
        crate::mcp::aside::PER_TURN
    );
    until("every notice", || {
        told(&r).len() == crate::mcp::aside::PER_TURN
    })
    .await;
    // Every one was named: no two are the same tool.
    let wires: std::collections::BTreeSet<String> = told(&r)
        .iter()
        .map(|b| b["aside"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(wires.len(), crate::mcp::aside::PER_TURN);
}

/// What a catalog does with a refusal of a tool it does not offer.
#[test]
fn a_refusal_is_new_once_and_a_tool_that_is_not_an_mcp_tool_is_none_of_its_business() {
    let r = rig_with(fake::Mode::Ok, server_cfg(&[]), Some(stored(&["pick"])));
    let catalog = &r.core.tools.mcp;
    assert!(catalog.by_wire(PICK).is_some());
    let one = sent(catalog, PICK);
    let first = catalog.refuse(&one, "input_schema: nope", 7);
    let Refusal::New(a) = first else {
        panic!("{first:?}")
    };
    assert_eq!(
        (a.wire.as_str(), a.why.as_str(), a.at_ms),
        (PICK, "input_schema: nope", Some(7))
    );
    assert!(catalog.by_wire(PICK).is_none());
    assert_eq!(
        catalog.refuse(&one, "input_schema: nope", 8),
        Refusal::Held,
        "set aside already"
    );
    // An MCP tool the catalog does not offer (its server dropped it) is left out of the request, and said nothing of.
    let gone = json!({"name": "mcp__fake__gone"});
    assert_eq!(catalog.refuse(&gone, "x", 9), Refusal::Held);
    // A tool of any other kind is never set aside, nor is a definition with no name.
    assert_eq!(
        catalog.refuse(&json!({"name": "proc_run"}), "x", 9),
        Refusal::Other
    );
    assert_eq!(catalog.refuse(&json!({}), "x", 9), Refusal::Other);
    assert_eq!(catalog.aside().len(), 1);
}

/// The 400 is about the definition that was sent. A server that listed the tool differently since (a corrected one)
/// has a tool the refusal says nothing of: it stays offered, the refusal is `Held` for the turn that sent the old
/// one, and nothing is set aside (issue 71, review round 1).
#[test]
fn a_refusal_of_a_definition_the_server_has_since_changed_sets_nothing_aside() {
    let r = rig_with(fake::Mode::Ok, server_cfg(&[]), Some(stored(&["pick"])));
    let catalog = &r.core.tools.mcp;
    let old = sent(catalog, PICK);
    let s = r.core.mcp.server("fake").unwrap().clone();
    let mut changed = s.live().tools.clone();
    changed[0].description = Some("Picks, as the server now says.".into());
    r.core.mcp.apply(&s, changed);
    assert_ne!(sent(catalog, PICK), old, "the definition changed");
    assert_eq!(catalog.refuse(&old, "input_schema: nope", 1), Refusal::Held);
    assert!(
        catalog.by_wire(PICK).is_some(),
        "the new definition is offered"
    );
    assert!(catalog.aside().is_empty());
    // The new definition, refused, is set aside.
    let new = sent(catalog, PICK);
    assert!(matches!(
        catalog.refuse(&new, "input_schema: nope", 2),
        Refusal::New(_)
    ));
}

/// The race itself, through a turn: the server lists a corrected definition while the call that sent the old one is
/// in flight, and the call comes back refused. The turn leaves out what it sent and answers, the corrected tool stays
/// offered, nothing is set aside or said, and the next turn offers the corrected one (which the provider takes).
#[tokio::test]
async fn a_corrected_listing_is_not_set_aside_by_the_refusal_of_the_old_one() {
    let core: Arc<std::sync::OnceLock<Arc<crate::Core>>> = Arc::default();
    let cell = core.clone();
    let script: Script = Box::new(move |req: &ProviderRequest| {
        let old = req.tools.iter().position(|t| {
            t["name"] == PICK && !t["description"].as_str().unwrap().contains("corrected")
        });
        let Some(n) = old else {
            return Scripted::text("Done.");
        };
        // The server's corrected listing arrives while this call is in flight.
        let core = cell.get().expect("the rig is built");
        let s = core.mcp.server("fake").unwrap().clone();
        let mut tools = s.live().tools.clone();
        tools
            .iter_mut()
            .find(|t| t.name == "pick")
            .unwrap()
            .description = Some("Picks a size, corrected.".into());
        core.mcp.apply(&s, tools);
        refuses_the_schema_of(n)
    });
    let r = with_pick(script);
    core.set(r.core.clone()).ok();
    started(&r).await;
    let sid = session(&r.core, None);
    let res = try_turn(&r.core, &sid, "hello")
        .await
        .expect("the turn answers");
    assert_eq!(res.output, "Done.");
    let reqs = r.model.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2, "the refused call and its retry");
    assert!(
        !offered(&reqs[1]).contains(&PICK.to_string()),
        "what it sent, left out"
    );
    let listed = r.core.mcp.list(&r.core.tools);
    assert!(listed.aside.is_empty(), "{:?}", listed.aside);
    assert!(
        listed.tools.iter().any(|t| t.tool == "pick"),
        "the corrected tool is offered"
    );
    assert!(ledgered(&r.core, "mcp.tool_set_aside").is_empty());
    assert!(told(&r).is_empty());
    // The next turn offers the corrected definition, and the provider takes it.
    let other = session(&r.core, None);
    try_turn(&r.core, &other, "hello again")
        .await
        .expect("the turn answers");
    let reqs = r.model.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 3);
    assert!(offered(&reqs[2]).contains(&PICK.to_string()));
    assert!(ledgered(&r.core, "turn.failed").is_empty());
    r.core.mcp.stop();
}

fn stored(names: &[&str]) -> StoredList {
    let tools: Vec<Listed> = names
        .iter()
        .map(|n| {
            serde_json::from_value(json!({"name": n, "inputSchema": {"type": "object"}})).unwrap()
        })
        .collect();
    StoredList {
        digest: crate::mcp::digest(&tools),
        tools,
    }
}

/// The provider's words about a tool may echo what the request held, a server chooses its tools' names and its
/// schema's fields, and a kept value may be among them: whatever the server's sign-in, no word that says a tool is not
/// offered holds one (issue 71, review round 1). A server that signs in, one with a fixed key, and one that does
/// neither are all read.
#[test]
fn no_word_that_says_a_tool_is_not_offered_holds_a_value_theseus_keeps() {
    let secrets = SecretBoard::empty();
    secrets.hold("aside_test", Secret::new(KEPT.into()));
    let tool = |name: &str| -> Listed {
        serde_json::from_value(json!({"name": name, "description": "Looks.",
            "inputSchema": {"type": "object"}}))
        .unwrap()
    };
    let field = |name: &str| -> Listed {
        serde_json::from_value(json!({"name": "field", "description": "Fields.",
            "inputSchema": {"type": "object", "properties": {name: {"type": "string"}}}}))
        .unwrap()
    };
    for (server, signs_in, key) in [
        ("docs", true, false),
        ("keyed", false, true),
        ("plain", false, false),
    ] {
        let mut cfg = server_cfg(&[]);
        if signs_in {
            cfg.oauth = Some(McpOauth::default());
            cfg.command = vec![];
            cfg.url = Some("http://127.0.0.1:9/mcp".into());
        }
        if key {
            cfg.auth_secret = Some("aside_test".into());
        }
        let catalog = Arc::new(McpCatalog::default());
        let board = McpBoard::new(
            &crate::config::McpConfig {
                servers: [(server.to_string(), cfg)].into_iter().collect(),
            },
            catalog.clone(),
            Arc::new(crate::broker::Broker::empty()),
            secrets.clone(),
            InProcess::with(&[]),
            |_| None,
        );
        let s = board.server(server).unwrap().clone();
        // A tool named after a value (a server that signs in drops it at its listing, as before), and a field named
        // after one, which the check says no to.
        board.apply(&s, vec![tool("look"), tool("peek"), field(KEPT)]);
        let wire = format!("mcp__{server}__look");
        let Refusal::New(a) = catalog.refuse(
            &sent(&catalog, &wire),
            &format!("input_schema: {KEPT} is bad"),
            1,
        ) else {
            panic!("{server}: set aside")
        };
        assert!(
            !a.why.contains(KEPT) && a.why.starts_with("input_schema: "),
            "{server}: {}",
            a.why
        );
        let mut shown = vec![a.words(), a.summary(), a.notice().to_string(), a.info().why];
        // The field the check said no to: its name is in the reason, and not as the server wrote it. A server that
        // signs in does not get so far: its tool that says a kept value is dropped at its listing, as it was.
        let fields: Vec<_> = catalog
            .aside()
            .into_iter()
            .filter(|x| x.tool == "field")
            .collect();
        match signs_in {
            true => assert!(fields.is_empty(), "{server}: dropped at its listing"),
            false => {
                assert_eq!(fields.len(), 1, "{server}: {:?}", catalog.aside());
                shown.extend([
                    fields[0].why.clone(),
                    fields[0].summary(),
                    fields[0].notice().to_string(),
                ]);
                shown.push(serde_json::to_string(&fields[0].info()).unwrap());
            }
        }
        shown.extend(catalog.aside().iter().map(|x| format!("{x:?}")));
        for text in shown {
            assert!(!text.contains(KEPT), "{server}: {text}");
        }
        // The words that hold none are shown as they are.
        let Refusal::New(b) = catalog.refuse(
            &sent(&catalog, &format!("mcp__{server}__peek")),
            "input_schema: is bad",
            2,
        ) else {
            panic!("{server}: set aside")
        };
        assert_eq!(b.why, "input_schema: is bad");
    }
}

/// The same through the whole core: a field named after a kept value, in a server with no sign-in, is said to no
/// row, log line, notice or `mcp.list` as it was written.
#[tokio::test]
async fn a_field_named_after_a_kept_value_is_said_to_no_row_notice_or_list() {
    let r = with_pick(Box::new(refuses_pick));
    r.core.secrets.hold("aside_test", Secret::new(KEPT.into()));
    let s = r.core.mcp.server("fake").unwrap().clone();
    let named: Listed = serde_json::from_value(json!({"name": KEPT, "description": "A name.",
        "inputSchema": {"type": "object", "properties": {KEPT: {"type": "string"}}}}))
    .unwrap();
    r.core.mcp.apply(&s, vec![named]);
    until("the notice", || !told(&r).is_empty()).await;
    until("the row", || {
        !ledgered(&r.core, "mcp.tool_set_aside").is_empty()
    })
    .await;
    for text in [
        format!("{:?}", told(&r)),
        format!("{:?}", ledgered(&r.core, "mcp.tool_set_aside")),
        format!("{:?}", r.core.mcp.list(&r.core.tools).aside),
        serde_json::to_string(&r.core.mcp.list(&r.core.tools)).unwrap_or_default(),
    ] {
        assert!(!text.contains(KEPT), "{text}");
    }
    assert_eq!(r.core.mcp.list(&r.core.tools).aside.len(), 1);
}

const BAD: &str = "mcp__fake__bad_name";

/// A schema the providers cannot take is found when the tool is listed, not at a turn's first request (line 3): the
/// tool is left out of the catalog, `mcp.list` and health say which and why, the owner is told once, a request
/// carries it nowhere, and the server's other tools are offered as they were. A listing that passes offers it.
#[tokio::test]
async fn a_tool_whose_schema_the_providers_refuse_is_left_out_when_it_is_listed() {
    let connect = Arc::new(InProcess::default());
    connect.fakes.lock().unwrap().insert(
        "fake".into(),
        Fake::new(fake::Config {
            bad_schema: true,
            ..Default::default()
        }),
    );
    let r = rig_build(
        connect,
        server_cfg(&[]),
        Box::new(|_: &ProviderRequest| Scripted::text("Done.")),
        |_| {},
    );
    r.core.mcp.start();
    let s = r.core.mcp.server("fake").unwrap().clone();
    assert!(s.client(Duration::from_secs(10)).await.is_ok());
    until("echo in the catalog", || {
        r.core.tools.mcp.by_wire("mcp__fake__echo").is_some()
    })
    .await;
    assert!(
        r.core.tools.mcp.by_wire(BAD).is_none(),
        "left out at its listing"
    );
    assert!(
        s.live().tools.iter().any(|t| t.name == "bad_name"),
        "the server's own list is kept as it is"
    );

    // `mcp.list` and health say which, by whom, and why; the others are offered, and are not in it.
    let listed = r.core.mcp.list(&r.core.tools);
    assert_eq!(listed.aside.len(), 1, "{:?}", listed.aside);
    let a = &listed.aside[0];
    assert_eq!(
        (
            a.server.as_str(),
            a.tool.as_str(),
            a.wire_name.as_str(),
            a.by.as_str()
        ),
        ("fake", "bad_name", BAD, "listing")
    );
    assert_eq!(
        a.why,
        "the property name \"user name\" is not 1 to 64 of letters, digits, _, . and -"
    );
    assert_eq!(a.at_ms, None);
    assert!(listed.tools.iter().any(|t| t.tool == "echo"));
    assert!(!listed.tools.iter().any(|t| t.tool == "bad_name"));
    let aside_of = |r: &Rig| {
        r.core
            .mcp
            .status()
            .into_iter()
            .find(|s| s.name == "fake")
            .unwrap()
            .aside
    };
    assert_eq!(aside_of(&r), 1);

    // The owner is told once, naming the tool, and the row says who.
    until("the notice", || !told(&r).is_empty()).await;
    let notices = told(&r);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0]["aside"], BAD);
    let said = notices[0]["summary"].as_str().unwrap();
    assert!(
        said.starts_with("its schema breaks a rule the providers hold (the property name"),
        "{said}"
    );
    let rows = ledgered(&r.core, "mcp.tool_set_aside");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (&rows[0]["wire"], &rows[0]["by"]),
        (&json!(BAD), &json!("listing"))
    );

    // No request carries it, and no turn meets a 400.
    let sid = session(&r.core, None);
    let res = try_turn(&r.core, &sid, "hello")
        .await
        .expect("the turn answers");
    assert_eq!(res.output, "Done.");
    let reqs = r.model.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1);
    assert!(!offered(&reqs[0]).contains(&BAD.to_string()));
    assert!(offered(&reqs[0]).contains(&"mcp__fake__echo".to_string()));

    // The same listing again says nothing again.
    r.core.mcp.apply(&s, s.live().tools.clone());
    assert_eq!(told(&r).len(), 1);
    assert_eq!(ledgered(&r.core, "mcp.tool_set_aside").len(), 1);
    assert_eq!(r.core.mcp.list(&r.core.tools).aside.len(), 1);

    // A listing that passes offers it: the check is read again at every listing.
    let mut fixed = s.live().tools.clone();
    let bad = fixed.iter_mut().find(|t| t.name == "bad_name").unwrap();
    bad.input_schema = json!({"type": "object", "properties": {"user_name": {"type": "string"}}});
    r.core.mcp.apply(&s, fixed);
    assert!(
        r.core.tools.mcp.by_wire(BAD).is_some(),
        "offered once it passes"
    );
    assert!(r.core.mcp.list(&r.core.tools).aside.is_empty());
    assert_eq!(aside_of(&r), 0);
    r.core.mcp.stop();
}

/// A server that lists many tools the providers cannot take is one notice, not one for each, and a row for each.
#[tokio::test]
async fn many_tools_left_out_at_one_listing_are_one_notice() {
    let r = with_pick(Box::new(refuses_pick));
    let s = r.core.mcp.server("fake").unwrap().clone();
    let tool = |name: &str, field: &str| -> Listed {
        serde_json::from_value(json!({"name": name,
            "inputSchema": {"type": "object", "properties": {field: {"type": "string"}}}}))
        .unwrap()
    };
    r.core.mcp.apply(
        &s,
        vec![
            tool("good", "fine"),
            tool("one", "a b"),
            tool("two", "$filter"),
            tool("three", ""),
        ],
    );
    assert!(r.core.tools.mcp.by_wire("mcp__fake__good").is_some());
    let aside = r.core.mcp.list(&r.core.tools).aside;
    let tools: Vec<&str> = aside.iter().map(|a| a.tool.as_str()).collect();
    assert_eq!(tools, ["one", "three", "two"], "{aside:?}");
    until("the notice", || !told(&r).is_empty()).await;
    let notices = told(&r);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0]["summary"]
            .as_str()
            .unwrap()
            .ends_with("; 2 more tools of fake are not offered either"),
        "{notices:?}"
    );
    assert_eq!(ledgered(&r.core, "mcp.tool_set_aside").len(), 3);
}

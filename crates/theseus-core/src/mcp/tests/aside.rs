//! A tool a provider refuses (issue 71, line 2), through the whole core and a fake provider that refuses a request
//! as Anthropic's API does: a 400 that names the tool by its place in the request, `tools.<n>.custom.input_schema`.
//! The tool is set aside for every session, the turn that met the 400 goes on without it, the owner is told once, and
//! `mcp.list` says which tool and why. A 400 about anything else is not this tool's, and fails the turn as it did.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use theseus_mcp::fake::{self, Fake};

use super::oauth_exits::capture;
use super::{ledgered, offered, rig_build, rig_with, server_cfg, session, until, InProcess};
use super::{Rig, StoredList};
use crate::bus::EventSink;
use crate::config::mcp::McpOauth;
use crate::fact::Fact;
use crate::mcp::aside::{By, Refusal, SAY_MAX, WITHHELD, WITHHELD_NAME};
use crate::mcp::{Listed, McpBoard, McpCatalog, Server};
use crate::provider::{ProviderError, ProviderRequest, Scripted};
use crate::scrub::Scrubber;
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

/// The server's `aside` count, as health says it.
fn aside_count(r: &Rig, server: &str) -> u64 {
    r.core
        .mcp
        .status()
        .into_iter()
        .find(|s| s.name == server)
        .unwrap()
        .aside
}

/// The brief's test: the provider refuses the first request with a 400 that names `pick` by its place; the
/// catalog stops offering it, the call is made again at once without it and the turn answers, and `mcp.list` and
/// health say which tool and why, by its name.
#[tokio::test]
async fn a_tool_a_provider_refuses_is_set_aside_and_the_turn_goes_on() {
    let r = with_pick(Box::new(refuses_pick));
    started(&r).await;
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
    assert_eq!(aside_count(&r, "fake"), 1, "health's line says how many");
    r.core.mcp.stop();
}

/// The owner is told once, naming the tool and the provider's words but not its place in the request, and the row
/// says the same.
#[tokio::test]
async fn the_owner_is_told_once_by_the_tools_name() {
    let r = with_pick(Box::new(refuses_pick));
    started(&r).await;
    let sid = session(&r.core, None);
    try_turn(&r.core, &sid, "hello")
        .await
        .expect("the turn answers");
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
    r.core.mcp.stop();
}

/// It is held for every session while the server lists the definition that was refused, and ends with a change of it:
/// another session meets no 400 and says nothing again, the same listing keeps it set aside, a different one offers
/// it again.
#[tokio::test]
async fn a_refusal_holds_while_the_listing_is_the_same_and_ends_when_it_changes() {
    let r = with_pick(Box::new(refuses_pick));
    let s = started(&r).await;
    let sid = session(&r.core, None);
    try_turn(&r.core, &sid, "hello")
        .await
        .expect("the turn answers");
    until("the notice", || !told(&r).is_empty()).await;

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
    assert_eq!(aside_count(&r, "fake"), 0);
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

/// A tool listed in brief (issue 135) is sent with its line cut and its schema bared: what was sent is known as the
/// cut of the tool the catalog offers, and a refusal of it, read as the whole definition, sets that tool aside; a cut
/// of another definition is not.
#[test]
fn a_refusal_of_a_tool_sent_in_brief_sets_it_aside() {
    let r = rig_with(fake::Mode::Ok, server_cfg(&[]), Some(stored(&["pick"])));
    let catalog = &r.core.tools.mcp;
    let terse = crate::tools_defer::terse::Terse::of(&{
        let mut c = crate::config::ToolsConfig::default();
        c.terse = vec!["mcp:fake".into()];
        c
    });
    let whole = sent(catalog, PICK);
    let mut brief = [whole.clone()];
    terse.apply(&mut brief, |_| None);
    assert!(crate::tools_defer::terse::words(brief[0]["description"].as_str().unwrap()) <= 10);
    assert!(terse.sent_as(&brief[0], &whole, None));
    let mut other = whole.clone();
    other["description"] = json!("Another tool's words, now.");
    assert!(!terse.sent_as(&brief[0], &other, None));
    assert!(matches!(
        catalog.refuse(&whole, "input_schema: nope", 7),
        Refusal::New(_)
    ));
    assert!(catalog.by_wire(PICK).is_none());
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

/// Whether `text` holds a run of 12 characters of one line of `secret` (the whole line if it is shorter): the value
/// as it was written, or what is left of it where its padding was changed, its lines joined or its end cut off.
fn leaks(text: &str, secret: &str) -> bool {
    secret.lines().any(|line| {
        let chars: Vec<char> = line.chars().collect();
        let width = chars.len().min(12);
        width > 0
            && chars
                .windows(width)
                .any(|w| text.contains(&w.iter().collect::<String>()))
    })
}

/// A board of one server (`signs_in`: it signs in; `keyed`: it has a fixed key held as `aside_test`), over `secrets`.
fn board_of(
    server: &str,
    (signs_in, keyed): (bool, bool),
    secrets: Arc<SecretBoard>,
) -> (Arc<McpBoard>, Arc<McpCatalog>, Arc<Server>) {
    let mut cfg = server_cfg(&[]);
    if signs_in {
        cfg.oauth = Some(McpOauth::default());
        cfg.command = vec![];
        cfg.url = Some("http://127.0.0.1:9/mcp".into());
    }
    if keyed {
        cfg.auth_secret = Some("aside_test".into());
    }
    let catalog = Arc::new(McpCatalog::default());
    let board = McpBoard::new(
        &crate::config::McpConfig {
            servers: [(server.to_string(), cfg)].into_iter().collect(),
        },
        catalog.clone(),
        Arc::new(crate::broker::Broker::empty()),
        secrets,
        InProcess::with(&[]),
        |_| None,
    );
    let s = board.server(server).unwrap().clone();
    (board, catalog, s)
}

/// A tool named `name`, with a schema of no field.
fn named_tool(name: &str) -> Listed {
    serde_json::from_value(json!({"name": name, "description": "Looks.",
        "inputSchema": {"type": "object"}}))
    .unwrap()
}

/// A tool named `field`, with one field named `field`.
fn field_tool(field: &str) -> Listed {
    serde_json::from_value(json!({"name": "field", "description": "Fields.",
        "inputSchema": {"type": "object", "properties": {field: {"type": "string"}}}}))
    .unwrap()
}

/// Everything a tool set aside is said by, as text: its words, its notice and its row, its list entry and its debug
/// form.
fn said_of(a: &crate::mcp::aside::Aside) -> Vec<String> {
    vec![
        a.words(),
        a.summary(),
        a.notice().to_string(),
        a.info().why,
        a.info().tool,
        a.info().wire_name,
        serde_json::to_string(&a.info()).unwrap(),
        a.fact().row().to_string(),
        format!("{a:?}"),
    ]
}

/// What one server, which `flags` say signs in or has a fixed key, says of the tools set aside, over `secrets`, which
/// hold `KEPT` (see the test that calls it for each kind).
fn says_no_kept_value(server: &str, flags: (bool, bool), secrets: &Arc<SecretBoard>) {
    let signs_in = flags.0;
    let (board, catalog, s) = board_of(server, flags, secrets.clone());
    // Tools named `look` and `peek`, one named after the value, and one with a field named after it, which the check
    // says no to.
    board.apply(
        &s,
        vec![
            named_tool("look"),
            named_tool("peek"),
            named_tool(KEPT),
            field_tool(KEPT),
        ],
    );
    let wire = format!("mcp__{server}__look");
    let Refusal::New(a) = catalog.refuse(
        &sent(&catalog, &wire),
        &format!("input_schema: {KEPT} is bad"),
        1,
    ) else {
        panic!("{server}: set aside")
    };
    // Its definition holds no value: what the provider said of it is shown, masked where it echoes one.
    assert!(
        !a.why.contains(KEPT) && a.why.starts_with("input_schema: "),
        "{server}: {}",
        a.why
    );
    let mut shown = said_of(&a);
    // The tool named after the value, and the field named after it. A server that signs in does not get so far: a tool
    // that says a kept value is dropped at its listing, as it was.
    let named: Vec<_> = catalog
        .all()
        .iter()
        .filter(|t| t.listed.name == KEPT)
        .cloned()
        .collect();
    let fields: Vec<_> = catalog
        .aside()
        .into_iter()
        .filter(|x| x.by == By::Listing)
        .collect();
    if signs_in {
        assert!(
            named.is_empty() && fields.is_empty(),
            "{server}: dropped at its listing"
        );
    } else {
        // The premise of the review of round 2: the wire name of a tool named after a padded value is changed (`=`
        // becomes `_`, and a digest is added), holds most of the value, and the masker cannot see it.
        let real = &named[0].wire;
        assert!(leaks(real, KEPT), "{server}: {real}");
        let unseen = Scrubber::from_board(secrets.clone()).scrub(real).1;
        assert_eq!(unseen, 0, "{server}: {real}");
        // So no word derived from it is shown at all: the name and the wire are stood in for, the reason is that they
        // are withheld, and the real wire stays what the catalog calls the tool.
        let Refusal::New(n) = catalog.refuse(&sent(&catalog, real), "input_schema: nope", 3) else {
            panic!("{server}: the tool named after the value is set aside")
        };
        assert_eq!((n.tool.as_str(), n.why.as_str()), (WITHHELD_NAME, WITHHELD));
        let stands_in = format!("mcp__{server}__withheld_");
        assert!(n.wire.starts_with(&stands_in), "{server}: {}", n.wire);
        shown.extend(said_of(&n));
        // The field the check said no to: it quotes the name, so it is withheld too.
        assert_eq!(fields.len(), 1, "{server}: {:?}", catalog.aside());
        assert_eq!(
            (fields[0].tool.as_str(), fields[0].why.as_str()),
            (WITHHELD_NAME, WITHHELD)
        );
        shown.extend(said_of(&fields[0]));
    }
    shown.extend(catalog.aside().iter().map(|x| format!("{x:?}")));
    for text in &shown {
        assert!(!leaks(text, KEPT), "{server}: {text}");
    }
    // The words that hold none are shown as they are.
    let peek = sent(&catalog, &format!("mcp__{server}__peek"));
    let Refusal::New(b) = catalog.refuse(&peek, "input_schema: is bad", 2) else {
        panic!("{server}: set aside")
    };
    assert_eq!(b.why, "input_schema: is bad");
}

/// The provider's words about a tool may echo what the request held, a server chooses its tools' names and its
/// schema's fields, and a kept value may be among them: whatever the server's sign-in, no word that says a tool is not
/// offered holds one (issue 71, review rounds 1 and 2). A server that signs in, one with a fixed key, and one that
/// does neither are all read.
#[test]
fn no_word_that_says_a_tool_is_not_offered_holds_a_value_theseus_keeps() {
    let secrets = SecretBoard::empty();
    secrets.hold("aside_test", Secret::new(KEPT.into()));
    says_no_kept_value("docs", (true, false), &secrets);
    says_no_kept_value("keyed", (false, true), &secrets);
    says_no_kept_value("plain", (false, false), &secrets);
}

/// What a name is changed by on its way to a wire name or into a reason is more than its padding: a value longer
/// than a wire name is cut and a digest added, a value of several lines (a key) is joined into one, and a reason
/// quotes a name one line and cut. None of it shows what is left of a value (issue 71, review round 2).
#[test]
fn a_value_cut_or_joined_on_its_way_to_a_name_is_not_shown() {
    let long = "tuvo-9-brag-felk-wren-0123456789-abcdefghij-klmnopqrst-uvwxyz-ABCDEFGHIJ-KLMNOPQRST-UVWXYZ";
    let pem = "-----BEGIN KEY-----\nabcd1234efgh5678\nijkl9012mnop3456\n-----END KEY-----";
    assert!(long.len() > 64 && pem.lines().count() > 1);
    let secrets = SecretBoard::empty();
    secrets.hold("aside_long", Secret::new(long.into()));
    secrets.hold("aside_pem", Secret::new(pem.into()));
    let (board, catalog, s) = board_of("keyed", (false, false), secrets.clone());
    board.apply(
        &s,
        vec![
            named_tool(long),
            named_tool(&format!("{long}.")),
            field_tool(long),
            field_tool(pem),
            named_tool("look"),
        ],
    );
    let mut shown: Vec<String> = Vec::new();
    for t in catalog
        .all()
        .iter()
        .filter(|t| t.listed.name.starts_with("tuvo-9"))
    {
        // The cut wire holds most of the long value and the masker sees none of it.
        assert!(leaks(&t.wire, long), "{}", t.wire);
        assert_eq!(
            Scrubber::from_board(secrets.clone()).scrub(&t.wire).1,
            0,
            "{}",
            t.wire
        );
        let Refusal::New(a) = catalog.refuse(&sent(&catalog, &t.wire), "input_schema: nope", 1)
        else {
            panic!("{}: set aside", t.wire)
        };
        assert_eq!((a.tool.as_str(), a.why.as_str()), (WITHHELD_NAME, WITHHELD));
        shown.extend(said_of(&a));
    }
    // The fields the check says no to: a name of several lines, and one longer than a reason quotes.
    let by_listing: Vec<_> = catalog
        .aside()
        .into_iter()
        .filter(|x| x.by == crate::mcp::aside::By::Listing)
        .collect();
    assert_eq!(by_listing.len(), 2, "{by_listing:?}");
    for a in &by_listing {
        assert_eq!((a.tool.as_str(), a.why.as_str()), (WITHHELD_NAME, WITHHELD));
        shown.extend(said_of(a));
    }
    for text in &shown {
        assert!(!leaks(text, long) && !leaks(text, pem), "{text}");
    }
    // Not withheld, a tool of the same server is said as it was.
    let Refusal::New(b) =
        catalog.refuse(&sent(&catalog, "mcp__keyed__look"), "input_schema: nope", 2)
    else {
        panic!("set aside")
    };
    assert_eq!(
        (b.tool.as_str(), b.why.as_str()),
        ("look", "input_schema: nope")
    );
}

/// Two withheld tools are two: each is known by a digest of its own definition, so neither is lost among the others,
/// and neither shows what is left of the value it was named after.
#[test]
fn withheld_tools_are_known_by_a_digest_of_their_definition() {
    let secrets = SecretBoard::empty();
    secrets.hold("aside_test", Secret::new(KEPT.into()));
    let (board, catalog, s) = board_of("plain", (false, false), secrets);
    board.apply(&s, vec![named_tool(KEPT), named_tool(&format!("{KEPT}x"))]);
    let wires: Vec<String> = catalog.all().iter().map(|t| t.wire.clone()).collect();
    assert_eq!(wires.len(), 2, "{wires:?}");
    let mut seen = Vec::new();
    for w in &wires {
        let Refusal::New(a) = catalog.refuse(&sent(&catalog, w), "x", 1) else {
            panic!("set aside")
        };
        seen.push(a.wire);
    }
    assert_ne!(seen[0], seen[1], "{seen:?}");
    assert!(seen.iter().all(|w| !leaks(w, KEPT)), "{seen:?}");
}

/// The same through the whole core: a tool and a field named after a kept value, in a server with no sign-in, are
/// said to no row, log line, notice or `mcp.list` as they were written, or as the name is changed on its way to a
/// wire name (issue 71, review rounds 1 and 2).
#[tokio::test]
async fn a_field_named_after_a_kept_value_is_said_to_no_row_notice_or_list() {
    let (buf, _guard) = capture();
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
    let log = String::from_utf8_lossy(&buf.lock().unwrap()).into_owned();
    let said: Vec<&str> = log.lines().filter(|l| l.contains("(issue 71)")).collect();
    assert_eq!(said.len(), 1, "{log}");
    for text in [
        said.join("\n"),
        format!("{:?}", told(&r)),
        format!("{:?}", ledgered(&r.core, "mcp.tool_set_aside")),
        format!("{:?}", r.core.mcp.list(&r.core.tools).aside),
        serde_json::to_string(&r.core.mcp.list(&r.core.tools)).unwrap_or_default(),
    ] {
        assert!(!leaks(&text, KEPT), "{text}");
    }
    let aside = r.core.mcp.list(&r.core.tools).aside;
    assert_eq!(aside.len(), 1);
    assert_eq!(
        (aside[0].tool.as_str(), aside[0].why.as_str()),
        (WITHHELD_NAME, WITHHELD)
    );
}

/// The provider's path through the whole core, a tool named after a kept value that the listing check takes and a
/// provider refuses: the log line, the row, the notice and the list say it by a digest and that it is withheld, and
/// the turn goes on (issue 71, review round 2).
#[tokio::test]
async fn a_tool_named_after_a_kept_value_that_a_provider_refuses_is_said_to_no_log_row_notice_or_list(
) {
    fn refuses_it(req: &ProviderRequest) -> Scripted {
        let named = req.tools.iter().position(|t| {
            t["name"]
                .as_str()
                .is_some_and(|n| n.starts_with("mcp__fake__tuvo-4471"))
        });
        match named {
            Some(n) => refuses_the_schema_of(n),
            None => Scripted::text("Done."),
        }
    }
    let (buf, _guard) = capture();
    let r = with_pick(Box::new(refuses_it));
    r.core.secrets.hold("aside_test", Secret::new(KEPT.into()));
    let s = r.core.mcp.server("fake").unwrap().clone();
    r.core.mcp.apply(&s, vec![named_tool(KEPT)]);
    // The premise: what the model is offered, and the log line would have said, is a name the masker cannot see.
    let real = r.core.tools.mcp.all()[0].wire.clone();
    assert!(leaks(&real, KEPT), "{real}");
    assert_eq!(
        Scrubber::from_board(r.core.secrets.clone()).scrub(&real).1,
        0,
        "{real}"
    );
    let sid = session(&r.core, None);
    let res = try_turn(&r.core, &sid, "hello")
        .await
        .expect("the turn answers");
    assert_eq!(res.output, "Done.");
    assert!(r.core.tools.mcp.by_wire(&real).is_none(), "set aside");
    until("the notice", || !told(&r).is_empty()).await;
    until("the row", || {
        !ledgered(&r.core, "mcp.tool_set_aside").is_empty()
    })
    .await;
    let log = String::from_utf8_lossy(&buf.lock().unwrap()).into_owned();
    let said: Vec<&str> = log.lines().filter(|l| l.contains("(issue 71)")).collect();
    assert_eq!(said.len(), 1, "{log}");
    assert!(said[0].contains("an MCP tool is set aside"), "{}", said[0]);
    for text in [
        said.join("\n"),
        format!("{:?}", told(&r)),
        format!("{:?}", ledgered(&r.core, "mcp.tool_set_aside")),
        format!("{:?}", r.core.mcp.list(&r.core.tools)),
    ] {
        assert!(!leaks(&text, KEPT), "{text}");
    }
    let notices = told(&r);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0]["aside"]
            .as_str()
            .unwrap()
            .starts_with("mcp__fake__withheld_"),
        "{notices:?}"
    );
    assert!(
        notices[0]["summary"].as_str().unwrap().contains(WITHHELD),
        "{notices:?}"
    );
}

/// A server that lists thousands of tools the providers refuse costs the owner one notice with their number, and a
/// row and a log line for each of the first `SAY_MAX`: every one is in `mcp.list`, and a listing said already says
/// nothing more (issue 71).
#[tokio::test]
async fn a_listing_of_many_tools_the_providers_refuse_says_a_bounded_few() {
    let r = with_pick(Box::new(refuses_pick));
    let s = r.core.mcp.server("fake").unwrap().clone();
    let total = SAY_MAX + 10;
    let tools: Vec<Listed> = (0..total)
        .map(|i| {
            serde_json::from_value(json!({"name": format!("t{i:02}"),
                "inputSchema": {"type": "object", "properties": {"a b": {"type": "string"}}}}))
            .unwrap()
        })
        .collect();
    r.core.mcp.apply(&s, tools.clone());
    until("the rows", || {
        ledgered(&r.core, "mcp.tool_set_aside").len() >= SAY_MAX
    })
    .await;
    until("the notice", || !told(&r).is_empty()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(ledgered(&r.core, "mcp.tool_set_aside").len(), SAY_MAX);
    let notices = told(&r);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0]["summary"].as_str().unwrap().ends_with(&format!(
            "; {} more tools of fake are not offered either",
            total - 1
        )),
        "{notices:?}"
    );
    assert_eq!(
        r.core.mcp.list(&r.core.tools).aside.len(),
        total,
        "each is listed"
    );
    // The same listing again says nothing more.
    r.core.mcp.apply(&s, tools);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(ledgered(&r.core, "mcp.tool_set_aside").len(), SAY_MAX);
    assert_eq!(told(&r).len(), 1);
}

const BAD: &str = "mcp__fake__bad_name";

/// A rig whose server lists the tool `bad_name` (a field named `user name`) beside the others, started, with a model
/// that answers.
async fn listed_bad() -> (Rig, Arc<Server>) {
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
    (r, s)
}

/// A schema the providers cannot take is found when the tool is listed, not at a turn's first request (line 3): the
/// tool is left out of the catalog, `mcp.list` and health say which and why, the owner is told once, and the server's
/// other tools are offered as they were.
#[tokio::test]
async fn a_tool_whose_schema_the_providers_refuse_is_left_out_when_it_is_listed() {
    let (r, s) = listed_bad().await;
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
    assert_eq!(aside_count(&r, "fake"), 1);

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
    r.core.mcp.stop();
}

/// Then no request carries it and no turn meets a 400; the same listing says nothing again; and a listing that
/// passes offers it, since the check is read again at every listing.
#[tokio::test]
async fn a_tool_left_out_at_its_listing_is_offered_again_by_a_listing_that_passes() {
    let (r, s) = listed_bad().await;
    until("the notice", || !told(&r).is_empty()).await;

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
    // (A separate statement: `apply` takes the server's lock, which a guard held across the call would hold too.)
    let again = s.live().tools.clone();
    r.core.mcp.apply(&s, again);
    assert_eq!(told(&r).len(), 1);
    assert_eq!(ledgered(&r.core, "mcp.tool_set_aside").len(), 1);
    assert_eq!(r.core.mcp.list(&r.core.tools).aside.len(), 1);

    // A listing that passes offers it.
    let mut fixed = s.live().tools.clone();
    let bad = fixed.iter_mut().find(|t| t.name == "bad_name").unwrap();
    bad.input_schema = json!({"type": "object", "properties": {"user_name": {"type": "string"}}});
    r.core.mcp.apply(&s, fixed);
    assert!(
        r.core.tools.mcp.by_wire(BAD).is_some(),
        "offered once it passes"
    );
    assert!(r.core.mcp.list(&r.core.tools).aside.is_empty());
    assert_eq!(aside_count(&r, "fake"), 0);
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

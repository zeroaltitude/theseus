//! The client with a server of revision 2026-07-28: no handshake, no session,
//! each request for itself; the older revisions beside it (`tests/client.rs`).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_mcp::client::{CallOptions, Client, Error, Event, Events, HttpTarget, Options};
use theseus_mcp::fake::{Config, Fake, Mode};
use theseus_mcp::{Transport, LATEST_HANDSHAKE_VERSION, LATEST_PROTOCOL_VERSION};

const WAIT: Duration = Duration::from_secs(5);

fn cfg() -> Config {
    Config {
        stateless: true,
        ..Config::default()
    }
}

async fn over_pipes(fake: &Arc<Fake>, opts: Options) -> Result<(Client, Events), Error> {
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    let (sr, sw) = tokio::io::split(theirs);
    tokio::spawn(fake.clone().serve_pipes(sr, sw));
    let (cr, cw) = tokio::io::split(ours);
    Client::connect(Transport::pipes(cr, cw), opts).await
}

async fn over_http(cfg: Config) -> (Arc<Fake>, Client, Events) {
    let fake = Fake::new(cfg);
    let addr = fake.clone().serve_http(0).await.unwrap();
    let mut target = HttpTarget::new(format!("http://{addr}/mcp"));
    target.connect_timeout = Duration::from_secs(2);
    let (c, e) = Client::connect(Transport::Http(target), Options::default())
        .await
        .unwrap();
    (fake, c, e)
}

async fn event(events: &mut Events, want: &Event) {
    let found = async {
        while let Some(e) = events.recv().await {
            if e == *want {
                return;
            }
        }
        panic!("the connection ended before {want:?}");
    };
    tokio::time::timeout(WAIT, found)
        .await
        .unwrap_or_else(|_| panic!("no {want:?} in time"));
}

fn methods(fake: &Fake) -> Vec<String> {
    let all = fake.seen().messages;
    all.iter()
        .filter_map(|m| m["method"].as_str().map(String::from))
        .collect()
}

/// Everything a turn needs, with no handshake on the wire.
async fn basics(client: &Client, fake: &Fake) {
    let info = client.server_info();
    assert_eq!(info.protocol_version, LATEST_PROTOCOL_VERSION);
    assert_eq!(info.server.name, "fake");
    assert!(info.instructions.is_some() && client.session_id().is_none());
    let tools = client.list_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "echo"));
    assert_eq!(client.list_prompts().await.unwrap().len(), 3);
    let r = client.call_tool("echo", json!({"text": "hi"})).await;
    assert_eq!(r.unwrap().text_for_model(), "hi");
    // A state to bring back is brought back; a wish for input is refused.
    let r = client.call_tool("again", json!({})).await;
    assert_eq!(r.unwrap().text_for_model(), "again ran");
    let e = client.call_tool("asks", json!({})).await.unwrap_err();
    assert!(e.to_string().contains("elicitation/create"), "{e}");
    assert!(!e.outcome_unknown());
    // One that wants the call again and says nothing new is not asked for ever.
    let e = client.call_tool("forgets", json!({})).await.unwrap_err();
    assert!(e.to_string().contains("neither"), "{e}");
    assert_eq!(fake.seen().calls, 1 + 1, "`echo`, and `again` once it ran");
    client.ping().await.unwrap();
    let said = methods(fake);
    for gone in ["initialize", "notifications/initialized", "ping"] {
        assert!(!said.iter().any(|m| m == gone), "{gone}: {said:?}");
    }
    for m in fake.seen().messages.iter().filter(|m| m["id"].is_i64()) {
        let meta = &m["params"]["_meta"];
        assert_eq!(
            meta["io.modelcontextprotocol/protocolVersion"],
            LATEST_PROTOCOL_VERSION
        );
        assert_eq!(
            meta["io.modelcontextprotocol/clientInfo"]["name"],
            "theseus"
        );
    }
}

#[tokio::test]
async fn a_stateless_server_over_pipes_and_http() {
    let fake = Fake::new(cfg());
    let (client, _events) = over_pipes(&fake, Options::default()).await.unwrap();
    basics(&client, &fake).await;
    for sse in [true, false] {
        let (fake, client, _events) = over_http(Config { sse, ..cfg() }).await;
        basics(&client, &fake).await;
        // No session, and the same said in headers (the fake holds them
        // against the body).
        assert!(fake.seen().sessions.iter().all(Option::is_none));
        // A tool whose header rule is broken is not offered; an argument that
        // rides as a header does.
        let tools = client.list_tools().await.unwrap();
        assert!(!tools.iter().any(|t| t.name == "bad_header"));
        let r = client
            .call_tool("region", json!({"region": "Zürich"}))
            .await
            .unwrap();
        assert_eq!(r.text_for_model(), "region ran");
        let heads = fake.seen().heads;
        let region = heads.iter().find_map(|h| h.get("mcp-param-region"));
        assert_eq!(region.map(String::as_str), Some("=?base64?WsO8cmljaA==?="));
    }
}

/// The tools an argument header was not known for: the server refuses the call
/// before it runs, and the list is read again and the call goes again, once.
#[tokio::test]
async fn a_header_the_client_did_not_know_of_is_learned() {
    let (_fake, client, mut events) = over_http(cfg()).await;
    let r = client
        .call_tool("region", json!({"region": "west"}))
        .await
        .unwrap();
    assert_eq!(r.text_for_model(), "region ran");
    event(&mut events, &Event::ToolListChanged).await;
}

/// A change comes on the subscription, over both transports; one that ended is
/// asked for again, and what may have been missed is read again.
#[tokio::test]
async fn changes_come_on_a_subscription() {
    let change = Config {
        mode: Mode::ChangeTools,
        ..cfg()
    };
    let fake = Fake::new(change.clone());
    let (client, mut events) = over_pipes(&fake, Options::default()).await.unwrap();
    assert!(fake.wait_until(WAIT, |s| s.server_streams == 1).await);
    client
        .call_tool("echo", json!({"text": "a"}))
        .await
        .unwrap();
    event(&mut events, &Event::ToolListChanged).await;

    let (fake, client, mut events) = over_http(change).await;
    assert!(fake.wait_until(WAIT, |s| s.server_streams == 1).await);
    client
        .call_tool("echo", json!({"text": "a"}))
        .await
        .unwrap();
    event(&mut events, &Event::ToolListChanged).await;
    fake.set_mode(Mode::Ok);
    fake.end_streams();
    assert!(fake.wait_until(WAIT, |s| s.server_streams == 2).await);
    event(&mut events, &Event::ToolListChanged).await;
    event(&mut events, &Event::PromptListChanged).await;
}

/// A server that announces nothing and says how long its list holds: one call
/// within that time reads nothing again, the first one after it does, once.
/// One that says nothing (0) is never asked again.
#[tokio::test(start_paused = true)]
async fn a_list_is_read_again_only_past_its_own_word() {
    let quiet = |ttl_ms, prompts| Config {
        announces: false,
        announces_prompts: prompts,
        ttl_ms,
        page_size: 100,
        ..cfg()
    };
    let changed = |events: &mut Events| {
        let mut n = 0;
        while let Ok(e) = events.try_recv() {
            n += usize::from(e == Event::ToolListChanged);
        }
        n
    };
    // One that announces its prompts alone says nothing of its tools.
    for prompts in [false, true] {
        let fake = Fake::new(quiet(60_000, prompts));
        let (client, mut events) = over_pipes(&fake, Options::default()).await.unwrap();
        let listens = |s: &theseus_mcp::fake::Seen| s.server_streams == u32::from(prompts);
        assert!(fake.wait_until(WAIT, listens).await);
        client.list_tools().await.unwrap();
        let call = || client.call_tool("echo", json!({"text": "x"}));
        call().await.unwrap();
        assert_eq!(changed(&mut events), 0);
        tokio::time::sleep(Duration::from_secs(61)).await;
        call().await.unwrap();
        call().await.unwrap();
        assert_eq!(changed(&mut events), 1, "prompts {prompts}");
    }

    let fake = Fake::new(quiet(0, false));
    let (client, mut events) = over_pipes(&fake, Options::default()).await.unwrap();
    client.list_tools().await.unwrap();
    tokio::time::sleep(Duration::from_secs(9_000)).await;
    client
        .call_tool("echo", json!({"text": "x"}))
        .await
        .unwrap();
    assert_eq!(changed(&mut events), 0);
}

/// A server updated under the client, and put back: the next call finds out,
/// and is answered, whichever official server's words the refusal has.
#[tokio::test]
async fn a_server_that_changes_its_revision_is_found_out_again() {
    for refuses_with in [-32000, -32600] {
        changes_its_revision(refuses_with).await;
    }
}

async fn changes_its_revision(refuses_with: i64) {
    let older = Config {
        refuses_with,
        ..Config::default()
    };
    let (fake, client, mut events) = over_http(older).await;
    let speaks = || client.server_info().protocol_version.clone();
    assert_eq!(speaks(), LATEST_HANDSHAKE_VERSION);
    for (stateless, version) in [
        (true, LATEST_PROTOCOL_VERSION),
        (false, LATEST_HANDSHAKE_VERSION),
    ] {
        fake.set_stateless(stateless);
        fake.expire_sessions();
        let r = client.call_tool("echo", json!({"text": "on"})).await;
        assert_eq!(r.unwrap().text_for_model(), "on");
        assert_eq!(speaks(), version);
        assert_eq!(client.session_id().is_some(), !stateless);
        event(&mut events, &Event::Reinitialized).await;
    }
}

/// A refusal that only looks like another revision's: the server is asked, and
/// speaks what it spoke. The call ran once, its own words come back, and an
/// older server's session is kept.
#[tokio::test]
async fn a_refusal_in_a_servers_own_way_is_no_change() {
    for (stateless, tool, code) in [(true, "odd", -31000), (false, "odd-params", -32602)] {
        let (fake, client, mut events) = over_http(Config {
            stateless,
            announces: false,
            announces_prompts: false,
            ..Config::default()
        })
        .await;
        let session = client.session_id();
        let e = client.call_tool(tool, json!({})).await.unwrap_err();
        assert!(e.to_string().contains("an odd answer"), "{e}");
        assert!(e.to_string().contains(&code.to_string()), "{e}");
        assert_eq!((fake.seen().calls, client.session_id()), (1, session));
        client
            .call_tool("echo", json!({"text": "on"}))
            .await
            .unwrap();
        while let Ok(e) = events.try_recv() {
            assert_ne!(e, Event::Reinitialized);
        }
    }
}

/// Known to be an older server: it is not asked. Known wrongly: its refusal of
/// the handshake has it asked.
#[tokio::test]
async fn what_is_known_of_a_server_is_used_until_it_says_otherwise() {
    let known = || Options {
        handshake: true,
        ..Options::default()
    };
    let fake = Fake::new(Config::default());
    let (_client, _events) = over_pipes(&fake, known()).await.unwrap();
    assert_eq!(methods(&fake)[0], "initialize");
    let fake = Fake::new(cfg());
    let (client, _events) = over_pipes(&fake, known()).await.unwrap();
    assert_eq!(
        client.server_info().protocol_version,
        LATEST_PROTOCOL_VERSION
    );
}

/// A server of a revision this client does not know, and none it does.
#[tokio::test]
async fn a_server_with_no_revision_in_common_is_refused() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    tokio::spawn(async move {
        let (r, mut w) = tokio::io::split(theirs);
        let mut lines = BufReader::new(r).lines();
        while let Some(l) = lines.next_line().await.unwrap() {
            let m: Value = serde_json::from_str(&l).unwrap();
            let e = json!({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32022,
                "message": "no", "data": {"supported": ["2031-01-01"]}}});
            w.write_all(format!("{e}\n").as_bytes()).await.unwrap();
        }
    });
    let (r, w) = tokio::io::split(ours);
    let e = Client::connect(Transport::pipes(r, w), Options::default()).await;
    let e = e.err().expect("a refusal");
    assert!(
        matches!(&e, Error::UnsupportedVersion { answered, .. } if answered.contains("2031")),
        "{e:?}"
    );
}

/// Over HTTP the closed stream is the cancel; over pipes it is said.
#[tokio::test]
async fn a_cancel_is_the_transports_own() {
    let brief = CallOptions {
        timeout: Some(Duration::from_millis(200)),
        ..CallOptions::default()
    };
    let (fake, client, _events) = over_http(cfg()).await;
    let args = json!({"ms": 20_000});
    let e = client.call_tool_with("sleep", args.clone(), &brief).await;
    assert!(matches!(e, Err(Error::Timeout { .. })), "{e:?}");
    client.ping().await.unwrap();
    assert!(fake.seen().cancelled.is_empty());
    let fake = Fake::new(cfg());
    let (client, _events) = over_pipes(&fake, Options::default()).await.unwrap();
    let e = client.call_tool_with("sleep", args, &brief).await;
    assert!(matches!(e, Err(Error::Timeout { .. })), "{e:?}");
    assert!(fake.wait_until(WAIT, |s| s.cancelled.len() == 1).await);
}

/// Each list and call names a tool once: no list is sent twice for nothing.
#[tokio::test]
async fn a_quiet_server_is_asked_for_its_list_once() {
    let (fake, client, _events) = over_http(cfg()).await;
    client.list_tools().await.unwrap();
    let pages = |f: &Fake| methods(f).iter().filter(|m| *m == "tools/list").count();
    let first = pages(&fake);
    for _ in 0..5 {
        client
            .call_tool("echo", json!({"text": "x"}))
            .await
            .unwrap();
    }
    assert_eq!(pages(&fake), first);
    let ids: HashSet<String> = (fake.seen().messages.iter())
        .filter(|m| m["id"].is_i64())
        .map(|m| m["id"].to_string())
        .collect();
    assert_eq!(ids.len(), methods(&fake).len());
}

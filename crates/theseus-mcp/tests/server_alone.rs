//! Theseus's MCP server asked in revision 2026-07-28: no handshake, no
//! session, each request for itself (`src/server/alone.rs`); by this crate's
//! client, and by requests written by hand. The handshake's revisions are
//! `tests/server.rs`.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_mcp::client::{Client, HttpTarget, Options};
use theseus_mcp::server::{Config, FakeCore, Server, Why};
use theseus_mcp::{Transport, LATEST_HANDSHAKE_VERSION, LATEST_PROTOCOL_VERSION};

const KEY: &str = "test-key-0123456789abcdef";

async fn start(core: &Arc<FakeCore>) -> Server {
    let cfg = Config::new("127.0.0.1:0".parse().unwrap(), KEY);
    Server::bind(cfg, core.clone()).await.unwrap()
}

async fn client(server: &Server, life: Duration) -> Client {
    let mut t = HttpTarget::new(format!("http://{}/mcp", server.addr()));
    t.bearer = Some(KEY.into());
    t.life = life;
    let c = Client::connect(Transport::Http(t), Options::default()).await;
    c.expect("a connection").0
}

/// A request as the revision asks for it, `also` changing its headers ("" takes
/// one out); its status and its answer.
async fn ask(
    http: &reqwest::Client,
    server: &Server,
    method: &str,
    params: Value,
    also: &[(&str, &str)],
) -> (reqwest::Response, String) {
    let mut h = vec![
        ("authorization", format!("Bearer {KEY}")),
        ("mcp-protocol-version", LATEST_PROTOCOL_VERSION.into()),
        ("mcp-method", method.into()),
    ];
    if let Some(n) = params["name"].as_str() {
        h.push(("mcp-name", n.into()));
    }
    for (k, v) in also {
        h.retain(|(n, _)| n != k);
        if !v.is_empty() {
            h.push((k, v.to_string()));
        }
    }
    let mut req = http.post(format!("http://{}/mcp", server.addr()));
    for (k, v) in h {
        req = req.header(k, v);
    }
    let body = json!({"jsonrpc": "2.0", "id": "a", "method": method, "params": params});
    let r = req.body(body.to_string()).send().await.unwrap();
    let status = r.status().as_u16().to_string();
    (r, status)
}

fn meta() -> Value {
    json!({"io.modelcontextprotocol/protocolVersion": LATEST_PROTOCOL_VERSION,
        "io.modelcontextprotocol/clientInfo": {"name": "raw", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": {}})
}

fn plain() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

#[tokio::test]
async fn a_conversation_with_no_handshake_on_one_connection() {
    let core = Arc::new(FakeCore::default());
    let server = start(&core).await;
    let c = client(&server, Duration::from_secs(3600)).await;
    let info = c.server_info();
    assert_eq!(info.protocol_version, LATEST_PROTOCOL_VERSION);
    assert_eq!(info.server.name, "theseus");
    assert!(info.instructions.is_some() && c.session_id().is_none());
    assert_eq!(c.list_tools().await.unwrap().len(), 8);
    let r = c.call_tool("conversation_open", json!({})).await.unwrap();
    let sid = r.structured_content.unwrap()["session_id"].clone();
    for text in ["one", "two", "three"] {
        let args = json!({"session_id": sid, "text": text});
        let r = c.call_tool("conversation_send", args).await.unwrap();
        assert_eq!(
            r.structured_content.unwrap()["reply"],
            format!("you said: {text}")
        );
    }
    let callers = core.callers();
    assert_eq!(callers.len(), 4);
    assert!(callers
        .iter()
        .all(|c| c.client_name == "theseus" && c.mcp_session.is_none()));
    let ends: HashSet<_> = callers.iter().map(|c| c.ends.client).collect();
    assert_eq!(ends.len(), 1, "every call came on one connection");
    let stats = server.stats();
    assert_eq!((stats.sessions, stats.opened, stats.calls), (1, 1, 4));
    assert_eq!(stats.clients, ["theseus"]);

    // A connection past its life is not used for a new request.
    let c = client(&server, Duration::ZERO).await;
    for _ in 0..2 {
        c.call_tool("task_list", json!({})).await.unwrap();
    }
    let ends: HashSet<_> = core.callers()[4..].iter().map(|c| c.ends.client).collect();
    assert_eq!(ends.len(), 2);
}

/// What the revision asks of every answer and of every refusal.
#[tokio::test]
async fn requests_by_hand() {
    let core = Arc::new(FakeCore::default());
    let server = start(&core).await;
    let http = plain();
    for method in ["server/discover", "tools/list"] {
        let (r, status) = ask(&http, &server, method, json!({"_meta": meta()}), &[]).await;
        assert!(r.headers().get("mcp-session-id").is_none());
        let v: Value = r.json().await.unwrap();
        let r = &v["result"];
        assert_eq!(
            (status.as_str(), &r["resultType"]),
            ("200", &json!("complete"))
        );
        assert!(r["ttlMs"].as_u64().is_some() && r["cacheScope"] == "private");
        let who = &r["_meta"]["io.modelcontextprotocol/serverInfo"]["name"];
        assert_eq!(who, "theseus");
        if method == "server/discover" {
            assert_eq!(r["supportedVersions"][0], LATEST_PROTOCOL_VERSION);
        }
    }
    let without = |k: &str| {
        let mut m = meta();
        m.as_object_mut().unwrap().remove(k);
        json!({ "_meta": m })
    };
    let call = json!({"name": "task_list", "_meta": meta()});
    let mut later = meta();
    later["io.modelcontextprotocol/protocolVersion"] = json!("2031-01-01");
    let later = json!({ "_meta": later });
    let whole = json!({"_meta": meta()});
    let caps = "io.modelcontextprotocol/clientCapabilities";
    let version = "io.modelcontextprotocol/protocolVersion";
    type Case<'a> = (&'a str, &'a Value, &'a [(&'a str, &'a str)], &'a str, i64);
    let cases: [Case; 9] = [
        ("tools/list", &without(version), &[], "400", -32602),
        ("tools/list", &without(caps), &[], "400", -32602),
        (
            "tools/list",
            &whole,
            &[("mcp-protocol-version", "")],
            "400",
            -32020,
        ),
        (
            "tools/list",
            &whole,
            &[("mcp-method", "tools/call")],
            "400",
            -32020,
        ),
        (
            "tools/call",
            &call,
            &[("mcp-name", "wake_list")],
            "400",
            -32020,
        ),
        ("tools/call", &call, &[("mcp-name", "")], "400", -32020),
        (
            "tools/list",
            &later,
            &[("mcp-protocol-version", "2031-01-01")],
            "400",
            -32022,
        ),
        ("ping", &whole, &[], "404", -32601),
        ("subscriptions/listen", &whole, &[], "404", -32601),
    ];
    for (method, params, also, status, code) in cases {
        let (r, got) = ask(&http, &server, method, params.clone(), also).await;
        let v: Value = r.json().await.unwrap();
        assert_eq!(
            (got.as_str(), &v["error"]["code"]),
            (status, &json!(code)),
            "{v}"
        );
        assert_eq!(v["id"], "a");
        if code == -32022 {
            let speaks = v["error"]["data"]["supported"].as_array().unwrap();
            assert!(speaks.contains(&json!(LATEST_PROTOCOL_VERSION)));
            assert!(speaks.contains(&json!(LATEST_HANDSHAKE_VERSION)));
        }
    }
    assert!(core.calls().is_empty());
    // The name may come in base64, and a session id is nobody's.
    let also = [
        ("mcp-name", "=?base64?dGFza19saXN0?="),
        ("mcp-session-id", "never-given"),
    ];
    let (_, status) = ask(&http, &server, "tools/call", call, &also).await;
    assert_eq!((status.as_str(), core.calls().len()), ("200", 1));
}

/// The door is the same for every revision: the key, the `Host` and the
/// `Origin` come before anything a request says of itself.
#[tokio::test]
async fn the_door_is_the_same() {
    let core = Arc::new(FakeCore::default());
    let server = start(&core).await;
    let call = json!({"name": "conversation_open", "_meta": meta()});
    let port = server.addr().port();
    let elsewhere = format!("evil.example:{port}");
    for (also, status, why) in [
        (
            ("authorization", "Bearer wrong-key-0123456789"),
            "401",
            Why::Key,
        ),
        (("authorization", ""), "401", Why::Key),
        (("host", elsewhere.as_str()), "403", Why::Host),
        (("origin", "http://evil.example"), "403", Why::Origin),
    ] {
        let (_, got) = ask(&plain(), &server, "tools/call", call.clone(), &[also]).await;
        assert_eq!(got, status, "{also:?}");
        assert!(server.stats().refused[&why] >= 1);
    }
    assert!(core.callers().is_empty());
    assert_eq!(server.stats().sessions, 0);
}

/// HTTP/2 begun by the client, with many requests at once on one connection;
/// its `:authority` stands for the `Host`.
#[tokio::test]
async fn http2_on_one_connection() {
    let core = Arc::new(FakeCore::new(Duration::from_millis(100)));
    let server = start(&core).await;
    let http = reqwest::Client::builder()
        .no_proxy()
        .http2_prior_knowledge()
        .build()
        .unwrap();
    let call = || json!({"name": "conversation_open", "_meta": meta()});
    let all = (0..20).map(|_| ask(&http, &server, "tools/call", call(), &[]));
    for (r, status) in futures_util::future::join_all(all).await {
        assert_eq!(status, "200");
        assert_eq!(r.version(), reqwest::Version::HTTP_2);
    }
    let ends: HashSet<_> = core.callers().iter().map(|c| c.ends.client).collect();
    assert_eq!((core.callers().len(), ends.len()), (20, 1));
    // A page that rebinds its name is refused over HTTP/2 as well.
    let named = format!("localhost.evil.example:{}", server.addr().port());
    let http = reqwest::Client::builder()
        .no_proxy()
        .http2_prior_knowledge()
        .resolve("localhost.evil.example", server.addr())
        .build()
        .unwrap();
    let r = http
        .post(format!("http://{named}/mcp"))
        .bearer_auth(KEY)
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 403);
}

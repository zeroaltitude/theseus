//! The fake as a server of revision 2026-07-28 alone ([`super::Config::stateless`]):
//! it knows no handshake, no session and no `ping`, holds a POST's headers
//! against its body, and sends its lists' changes on a `subscriptions/listen`.
//! It lists four more tools: `region`, whose argument rides as a header,
//! `bad_header`, whose definition breaks that rule, `again`, which wants the
//! same call once more with a state, and `asks`, which wants input first.

use super::*;
use crate::stateless as wire;

/// Where a listening client's stream is kept, beside the sessions' own.
const LISTENER: &str = "stateless";

pub(super) fn tools() -> Vec<Value> {
    let tool = |name: &str, props: Value| {
        json!({"name": name, "description": format!("The stateless fake's {name}."),
            "inputSchema": {"type": "object", "properties": props}})
    };
    vec![
        tool(
            "region",
            json!({"region": {"type": "string", "x-mcp-header": "Region"}}),
        ),
        tool(
            "bad_header",
            json!({"x": {"type": "number", "x-mcp-header": "X"}}),
        ),
        tool("again", json!({})),
        tool("asks", json!({})),
    ]
}

/// What its own tools answer; None for any other call.
pub(super) fn called(id: &Value, params: &Value) -> Option<Outcome> {
    let result = match params["name"].as_str()? {
        "again" if params["requestState"] != "s-1" => {
            json!({"resultType": "input_required", "requestState": "s-1"})
        }
        "forgets" if params["requestState"].is_null() => {
            json!({"resultType": "input_required", "requestState": "s-1"})
        }
        "forgets" => json!({"resultType": "input_required"}),
        "asks" => json!({"resultType": "input_required", "inputRequests": {"who": {
            "method": "elicitation/create", "params": {"message": "who?"}}}}),
        _ => return None,
    };
    Some(Outcome::Answer(jsonrpc::response(id.clone(), result)))
}

/// Why it does not take a request: an HTTP status, and the error.
pub(super) fn refusal(method: &str, params: &Value) -> Option<(u16, Value)> {
    let meta = &params["_meta"];
    let said = meta[wire::VERSION].as_str();
    if said.is_some_and(|v| v != crate::LATEST_PROTOCOL_VERSION) {
        return Some((
            400,
            json!({"code": wire::code::UNSUPPORTED_VERSION, "message": "another revision",
                "data": {"supported": [crate::LATEST_PROTOCOL_VERSION], "requested": said}}),
        ));
    }
    if matches!(method, "initialize" | "ping") {
        return Some((
            404,
            json!({"code": code::METHOD_NOT_FOUND, "message": "2026-07-28 has none"}),
        ));
    }
    if said.is_none() || !meta[wire::CAPABILITIES].is_object() {
        return Some((
            400,
            json!({"code": code::INVALID_PARAMS, "message": "no _meta"}),
        ));
    }
    None
}

/// Why it does not take a POST whose headers say another thing than its body.
pub(super) fn mismatch(head: &HashMap<String, String>, msg: &Value) -> Option<(u16, Value)> {
    let (method, params) = (msg["method"].as_str()?, &msg["params"]);
    let of = |k: &str| head.get(k).and_then(|v| wire::decode(v));
    let region = params["arguments"]["region"]
        .as_str()
        .filter(|_| params["name"] == "region");
    let agree = of("mcp-method").as_deref() == Some(method)
        && of("mcp-protocol-version").as_deref() == params["_meta"][wire::VERSION].as_str()
        && of("mcp-name").as_deref() == wire::name_of(method, params)
        && of("mcp-param-region").as_deref() == region;
    (!agree).then(|| {
        (
            400,
            json!({"code": wire::code::HEADER_MISMATCH, "message": "headers"}),
        )
    })
}

impl Fake {
    /// Speak 2026-07-28 alone from now on, or the handshake's revisions again.
    pub fn set_stateless(&self, on: bool) {
        lock(&self.cfg).stateless = on;
    }

    /// The key every request must carry from now on ([`super::Config::bearer`]).
    pub fn set_bearer(&self, key: &str) {
        lock(&self.cfg).bearer = Some(key.into());
    }

    /// What is this revision's alone; None for what the older ones have too.
    pub(super) async fn answer_stateless(
        &self,
        id: &Value,
        method: &str,
        params: &Value,
        reply: &Sink,
    ) -> Option<Outcome> {
        if let Some((_, error)) = refusal(method, params) {
            return Some(Outcome::Answer(
                json!({"jsonrpc": "2.0", "id": id, "error": error}),
            ));
        }
        match method {
            wire::DISCOVER => Some(Outcome::Answer(jsonrpc::response(
                id.clone(),
                json!({
                    "supportedVersions": [crate::LATEST_PROTOCOL_VERSION],
                    "capabilities": {"tools": {"listChanged": self.config().announces},
                        "prompts": {"listChanged": self.config().announces_prompts}},
                    "instructions": "A fake MCP server, for Theseus's tests.",
                }),
            ))),
            "subscriptions/listen" => {
                lock(&self.http)
                    .streams
                    .insert(LISTENER.into(), reply.0.clone());
                reply.send(jsonrpc::notification(
                    "notifications/subscriptions/acknowledged",
                    json!({"_meta": {"io.modelcontextprotocol/subscriptionId": id},
                        "notifications": params["notifications"]}),
                ));
                self.record(|s| s.server_streams += 1);
                // Until `end_streams`, or the client's end.
                loop {
                    let changed = self.changed.notified();
                    if !lock(&self.http).streams.contains_key(LISTENER) {
                        return Some(Outcome::Answer(jsonrpc::response(id.clone(), json!({}))));
                    }
                    changed.await;
                }
            }
            "tools/call" => called(id, params),
            _ => None,
        }
    }

    /// An answer as this revision words one.
    pub(super) fn complete(&self, method: &str, a: &mut Value) {
        let cfg = self.config();
        let Some(r) = a.get_mut("result") else { return };
        if r.get("resultType").is_none() {
            r["resultType"] = json!("complete");
        }
        r["_meta"][wire::SERVER_INFO] = json!({"name": cfg.name, "version": "1.0.0"});
        if method == wire::DISCOVER || method.ends_with("/list") {
            r["ttlMs"] = json!(cfg.ttl_ms);
            r["cacheScope"] = json!("private");
        }
    }
}

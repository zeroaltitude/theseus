//! Revision 2026-07-28 on the wire, as both sides of it need it: no handshake
//! and no session, so every request says its revision and its client in
//! `_meta`, and over HTTP again in headers, which a server holds against the
//! body (`Mcp-Method`, `Mcp-Name`, and `Mcp-Param-*` for an argument whose
//! schema says `x-mcp-header`).
//!
//! A server's side of it is plain functions, for every door that answers in this
//! revision: a request's headers and message in, a status and a body out
//! ([`answer`]), and a tool call's result as the revision words it
//! ([`finish`]). Who may come in, and what a call does, is the door's.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use reqwest::header::HeaderMap;
use serde_json::{json, Value};

use crate::jsonrpc;
use crate::types::Implementation;

/// The keys of a request's `_meta`, and the one of an answer's.
pub const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
pub const CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
pub const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
pub const SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// The one request that asks a server what it speaks.
pub const DISCOVER: &str = "server/discover";

/// The errors only a server of this revision answers.
pub mod code {
    pub const HEADER_MISMATCH: i64 = -32020;
    pub const MISSING_CAPABILITY: i64 = -32021;
    pub const UNSUPPORTED_VERSION: i64 = -32022;
}

/// Whether `code` is one of this revision's own.
pub fn own_code(code: i64) -> bool {
    (code::UNSUPPORTED_VERSION..=code::HEADER_MISMATCH).contains(&code)
}

/// `params` with what every request says of its client.
pub fn with_meta(params: &Value, client: &Implementation) -> Value {
    let mut p = match params {
        Value::Object(_) => params.clone(),
        _ => json!({}),
    };
    if !p["_meta"].is_object() {
        p["_meta"] = json!({});
    }
    p["_meta"][VERSION] = json!(crate::LATEST_PROTOCOL_VERSION);
    p["_meta"][CLIENT_INFO] = json!(client);
    p["_meta"][CAPABILITIES] = json!({});
    p
}

/// What a request names, for `Mcp-Name`: a tool, a prompt, or a resource.
pub fn name_of<'a>(method: &str, params: &'a Value) -> Option<&'a str> {
    match method {
        "tools/call" | "prompts/get" => params["name"].as_str(),
        "resources/read" => params["uri"].as_str(),
        _ => None,
    }
}

/// `v` as a header's value: itself when it is plain ASCII, else base64 between
/// the markers the revision names.
pub fn encode(v: &str) -> String {
    let plain = v.bytes().all(|b| matches!(b, b'\t' | b' '..=b'~'))
        && v.trim() == v
        && !(v.starts_with("=?base64?") && v.ends_with("?="));
    match plain {
        true => v.to_string(),
        false => format!("=?base64?{}?=", STANDARD.encode(v)),
    }
}

/// A header's value, read back; None when its base64 does not read.
pub fn decode(v: &str) -> Option<String> {
    match v
        .strip_prefix("=?base64?")
        .and_then(|r| r.strip_suffix("?="))
    {
        Some(b) => String::from_utf8(STANDARD.decode(b).ok()?).ok(),
        None => Some(v.to_string()),
    }
}

/// An argument that also rides as a header: where it is in the arguments, and
/// the header's name after `Mcp-Param-`.
pub type ParamHeader = (Vec<String>, String);

/// The arguments of `schema` that ride as headers (`x-mcp-header`), or why the
/// tool's definition breaks the rules, for which a client leaves it out.
pub fn param_headers(schema: &Value) -> Result<Vec<ParamHeader>, &'static str> {
    let mut out = Vec::new();
    walk(schema, &mut Vec::new(), true, &mut out)?;
    Ok(out)
}

const MARK: &str = "x-mcp-header";

fn walk(
    v: &Value,
    path: &mut Vec<String>,
    reached: bool,
    out: &mut Vec<ParamHeader>,
) -> Result<(), &'static str> {
    let Value::Object(o) = v else {
        let items = v.as_array().into_iter().flatten();
        return items
            .into_iter()
            .try_for_each(|i| walk(i, path, false, out));
    };
    if let Some(name) = o.get(MARK) {
        let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        let name = name
            .as_str()
            .filter(|n| !n.is_empty() && n.bytes().all(token))
            .ok_or("its x-mcp-header is not a header's name")?;
        if !reached || path.is_empty() {
            return Err("its x-mcp-header is not on an argument with a fixed place");
        }
        if !matches!(
            o.get("type").and_then(Value::as_str),
            Some("string" | "integer" | "boolean")
        ) {
            return Err("its x-mcp-header is not on a string, an integer or a boolean");
        }
        if out.iter().any(|(_, n)| n.eq_ignore_ascii_case(name)) {
            return Err("two of its arguments name one x-mcp-header");
        }
        out.push((path.clone(), name.to_string()));
    }
    for (k, child) in o {
        match (k.as_str(), child) {
            ("properties", Value::Object(props)) => {
                for (name, p) in props {
                    path.push(name.clone());
                    walk(p, path, reached, out)?;
                    path.pop();
                }
            }
            // Values, not schemas.
            ("default" | "const" | "enum" | "examples", _) => {}
            _ => walk(child, path, false, out)?,
        }
    }
    Ok(())
}

/// The headers of one request: its revision, its method, what it names, and
/// the arguments that ride as headers.
pub fn headers(method: &str, params: &Value, of_tool: &[ParamHeader]) -> Vec<(String, String)> {
    let mut h = vec![
        (
            "mcp-protocol-version".to_string(),
            crate::LATEST_PROTOCOL_VERSION.to_string(),
        ),
        ("mcp-method".to_string(), encode(method)),
    ];
    if let Some(n) = name_of(method, params) {
        h.push(("mcp-name".into(), encode(n)));
    }
    for (path, name) in of_tool {
        let at = path
            .iter()
            .try_fold(&params["arguments"], |v, k| v.get(k.as_str()));
        let text = match at {
            Some(Value::String(s)) => encode(s),
            Some(v @ (Value::Bool(_) | Value::Number(_))) => v.to_string(),
            _ => continue,
        };
        h.push((format!("mcp-param-{}", name.to_ascii_lowercase()), text));
    }
    h
}

/// How long a client may keep what it read of a server: a new daemon may offer
/// other tools.
const HOLDS_MS: u64 = 300_000;

/// What a door says of itself.
pub struct Door<'a> {
    pub server: &'a Implementation,
    pub instructions: Option<&'a str>,
    /// The revisions it answers, the newest first.
    pub speaks: &'a [&'a str],
    /// Its tools, as `tools/list` gives them, in one order always.
    pub tools: &'a (dyn Fn() -> Value + Sync),
}

/// Whether a message is this revision's: it says its version in `_meta`, or
/// this one in its header.
pub fn is_stateless(headers: &HeaderMap, params: &Value) -> bool {
    !params["_meta"][VERSION].is_null()
        || text(headers, "mcp-protocol-version") == Some(crate::LATEST_PROTOCOL_VERSION)
}

/// Who asks, by their own word: nothing is decided by it.
pub fn client_of(params: &Value) -> Implementation {
    let said: Implementation =
        serde_json::from_value(params["_meta"][CLIENT_INFO].clone()).unwrap_or_default();
    Implementation::new(
        &jsonrpc::clip(&said.name, 64),
        &jsonrpc::clip(&said.version, 32),
    )
}

/// The answer to a request, as an HTTP status and a body; None for a
/// `tools/call` in order, which the door runs and then [`finish`]es. The door
/// sends nothing unasked, so it has no `subscriptions/listen`.
pub fn answer(
    door: &Door<'_>,
    headers: &HeaderMap,
    id: &Value,
    method: &str,
    params: &Value,
) -> Option<(u16, Value)> {
    if let Err((code, why, data)) = refused(door, headers, method, params) {
        let mut body = jsonrpc::error_response(id.clone(), code, &why);
        if !data.is_null() {
            body["error"]["data"] = data;
        }
        return Some((400, body));
    }
    let mut result = match method {
        "tools/call" => return None,
        "tools/list" => json!({ "tools": (door.tools)() }),
        DISCOVER => json!({ "supportedVersions": door.speaks, "capabilities": { "tools": {} } }),
        _ => {
            let why = format!("this server offers no {}", jsonrpc::clip(method, 80));
            let code = jsonrpc::code::METHOD_NOT_FOUND;
            return Some((404, jsonrpc::error_response(id.clone(), code, &why)));
        }
    };
    if let Some(i) = door.instructions.filter(|_| method == DISCOVER) {
        result["instructions"] = json!(i);
    }
    // For the one who asked alone: it is behind a key.
    result["ttlMs"] = json!(HOLDS_MS);
    result["cacheScope"] = json!("private");
    let mut body = jsonrpc::response(id.clone(), result);
    finish(&mut body, door.server);
    Some((200, body))
}

/// A result, if `body` has one, as this revision words it: complete, and whose.
pub fn finish(body: &mut Value, server: &Implementation) {
    if let Some(r) = body.get_mut("result") {
        r["resultType"] = json!("complete");
        r["_meta"] = json!({ SERVER_INFO: server });
    }
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Why a request is not taken: its JSON-RPC error.
fn refused(
    door: &Door<'_>,
    headers: &HeaderMap,
    method: &str,
    params: &Value,
) -> Result<(), (i64, String, Value)> {
    let meta = &params["_meta"];
    let none = |key: &str| {
        let code = jsonrpc::code::INVALID_PARAMS;
        (code, format!("_meta needs {key}"), Value::Null)
    };
    let asked = meta[VERSION].as_str().ok_or_else(|| none(VERSION))?;
    for (header, body) in [
        ("mcp-protocol-version", Some(asked)),
        ("mcp-method", Some(method)),
        ("mcp-name", name_of(method, params)),
    ] {
        let Some(body) = body else { continue };
        let said = text(headers, header).and_then(decode);
        if said.as_deref() != Some(body) {
            let why = format!("Header mismatch: {header} does not say what the body says");
            return Err((code::HEADER_MISMATCH, why, Value::Null));
        }
    }
    if asked != crate::LATEST_PROTOCOL_VERSION {
        return Err((
            code::UNSUPPORTED_VERSION,
            "Unsupported protocol version".into(),
            json!({"supported": door.speaks, "requested": jsonrpc::clip(asked, 40)}),
        ));
    }
    match meta[CAPABILITIES].is_object() {
        true => Ok(()),
        false => Err(none(CAPABILITIES)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_headers_value_goes_there_and_back() {
        for (v, shown) in [
            ("us-west1", "us-west1"),
            ("", ""),
            ("Hello, 世界", "=?base64?SGVsbG8sIOS4lueVjA==?="),
            (" padded ", "=?base64?IHBhZGRlZCA=?="),
            ("line1\nline2", "=?base64?bGluZTEKbGluZTI=?="),
            ("=?base64?literal?=", "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="),
        ] {
            assert_eq!(encode(v), shown);
            assert_eq!(decode(shown).as_deref(), Some(v));
        }
        assert_eq!(decode("=?base64?%%%?="), None);
    }

    #[test]
    fn arguments_that_ride_as_headers() {
        let schema = json!({"type": "object", "properties": {
            "region": {"type": "string", "x-mcp-header": "Region"},
            "at": {"type": "object", "properties": {"n": {"type": "integer", "x-mcp-header": "N"}}},
            "x-mcp-header": {"type": "string", "default": {"x-mcp-header": 3}}}});
        let of_tool = param_headers(&schema).unwrap();
        assert_eq!(of_tool.len(), 2, "{of_tool:?}");
        let params = json!({"name": "q", "arguments": {"region": "café", "at": {"n": 42}}});
        let h = headers("tools/call", &params, &of_tool);
        let of = |k: &str| h.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(of("mcp-name"), Some("q"));
        assert_eq!(of("mcp-param-region"), Some("=?base64?Y2Fmw6k=?="));
        assert_eq!(of("mcp-param-n"), Some("42"));
        // Not given, or null: no header.
        let h = headers(
            "tools/call",
            &json!({"name": "q", "arguments": {"region": null}}),
            &of_tool,
        );
        assert_eq!(h.len(), 3, "{h:?}");
        for bad in [
            json!({"properties": {"a": {"type": "string", "x-mcp-header": ""}}}),
            json!({"properties": {"a": {"type": "string", "x-mcp-header": "a b"}}}),
            json!({"properties": {"a": {"type": "number", "x-mcp-header": "A"}}}),
            json!({"properties": {"a": {"type": "string", "x-mcp-header": "A"},
                "b": {"type": "string", "x-mcp-header": "a"}}}),
            json!({"properties": {"a": {"items": {"type": "string", "x-mcp-header": "A"}}}}),
            json!({"oneOf": [{"properties": {"a": {"type": "string", "x-mcp-header": "A"}}}]}),
        ] {
            assert!(param_headers(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_request_says_its_client_and_keeps_its_own_meta() {
        let p = with_meta(
            &json!({"name": "q", "_meta": {"progressToken": "t"}}),
            &Implementation::new("theseus", "1"),
        );
        assert_eq!(p["_meta"]["progressToken"], "t");
        assert_eq!(p["_meta"][VERSION], crate::LATEST_PROTOCOL_VERSION);
        assert_eq!(p["_meta"][CLIENT_INFO]["name"], "theseus");
        assert_eq!(
            with_meta(&Value::Null, &Implementation::default())["_meta"][CAPABILITIES],
            json!({})
        );
    }
}

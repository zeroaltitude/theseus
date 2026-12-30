//! One request through the protocol server, as a client sends it: its response, errors included.

use std::sync::Arc;

use serde_json::Value;
use theseus_protocol::Response;

use crate::approval::{Client, Surface};
use crate::rpc::Core;

pub(crate) async fn call_on(
    core: &Arc<Core>,
    surface: Surface,
    method: &str,
    params: Value,
) -> Response {
    let label = format!("{}#1", surface.as_str());
    call_as(core, Client::new(label, surface), method, params).await
}

/// `call_on`, on a connection `client` says (its surface, and who is behind it).
pub(crate) async fn call_as(
    core: &Arc<Core>,
    client: Client,
    method: &str,
    params: Value,
) -> Response {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let (client_end, server) = tokio::io::duplex(64 * 1024);
    let (sr, sw) = tokio::io::split(server);
    let srv = tokio::spawn(core.clone().serve_connection(sr, sw, client));
    let (cr, mut cw) = tokio::io::split(client_end);
    let req = theseus_protocol::Request::new(theseus_protocol::Id::Num(1), method, params);
    let mut line = serde_json::to_string(&req).unwrap();
    line.push('\n');
    cw.write_all(line.as_bytes()).await.unwrap();
    let mut lines = tokio::io::BufReader::new(cr).lines();
    let r = loop {
        let l = lines.next_line().await.unwrap().unwrap();
        if let theseus_protocol::Message::Response(r) = serde_json::from_str(&l).unwrap() {
            break r;
        }
    };
    cw.shutdown().await.unwrap();
    drop(lines);
    let _ = srv.await;
    r
}

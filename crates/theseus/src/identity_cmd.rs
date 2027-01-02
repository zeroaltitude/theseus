//! `theseus identity` (372): the public half of this Theseus's identity, and with `--prove` the proof of the private one.

use anyhow::Result;
use serde_json::{json, Value};
use theseus_client::{render, Conn};
use theseus_protocol::identity::{IdentityGetResult, IdentityProveResult};
use theseus_protocol::method;

pub async fn run(c: &mut Conn, json: bool, prove: Option<String>) -> Result<()> {
    if let Some(nonce) = prove {
        let v = (c.request(method::IDENTITY_PROVE, json!({ "nonce": nonce }))).await?;
        return crate::cmd::output(json, v, |p: IdentityProveResult| {
            println!(
                "{} signed {} for {}\nIt counts only when both hold.",
                p.id, p.nonce, p.namespace
            );
            for s in p.signatures {
                println!(
                    "\n{}:\n{}",
                    s.algorithm,
                    s.ssh.unwrap_or(s.signature).trim_end()
                );
            }
            Ok(())
        });
    }
    let v = c.request(method::IDENTITY_GET, Value::Null).await?;
    crate::cmd::output(json, v, |g: IdentityGetResult| {
        println!("{}", render::identity_line(&g.identity));
        if g.keys.is_empty() {
            return Ok(());
        }
        println!("the whole fingerprint: {}", g.sha256);
        for k in g.keys {
            println!("\n{}:\n{}", k.algorithm, k.ssh.unwrap_or(k.public));
        }
        Ok(())
    })
}

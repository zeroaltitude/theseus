//! `theseus grants` (issue 98): the groups of similar calls and the GitHub act grants you allowed, standing now, each
//! with its id, its conversation, what it allows and when it lapses; `theseus grants end ID` ends one at once. Every
//! one is in the daemon's memory only, so a restart ends them all. Ending is refused inside a job, as every operator
//! verb (`client::OPERATORS`).

use anyhow::Result;
use clap::Subcommand;
use serde_json::json;
use theseus_client::Conn;
use theseus_protocol::grants::{GrantsEndResult, GrantsListResult};
use theseus_protocol::method;

use crate::cmd::output;

#[derive(Subcommand, Debug)]
pub enum GrantsCmd {
    /// End a group or a grant at once, by the id `theseus grants` and its notices name.
    End { id: String },
}

pub async fn run(conn: &mut Conn, json: bool, cmd: Option<GrantsCmd>) -> Result<()> {
    match cmd {
        None => {
            let v = conn.request(method::GRANTS_LIST, json!({})).await?;
            output(json, v, |r: GrantsListResult| {
                if r.grants.is_empty() {
                    println!("No group or grant stands.");
                }
                let now = theseus_protocol::now_unix_ms();
                for g in r.grants {
                    // One with no end stands until it is ended (issue 160).
                    if g.until_ms == 0 {
                        println!(
                            "{}  {}  everywhere  {}  (until you end it)",
                            g.id, g.kind, g.words
                        );
                        continue;
                    }
                    let mins = g.until_ms.saturating_sub(now) / 60_000;
                    println!(
                        "{}  {}  in {}  {}  (lapses in {}h{:02}m)",
                        g.id,
                        g.kind,
                        g.session_id,
                        g.words,
                        mins / 60,
                        mins % 60
                    );
                }
                Ok(())
            })
        }
        Some(GrantsCmd::End { id }) => {
            let v = conn.request(method::GRANTS_END, json!({"id": id})).await?;
            output(json, v, |r: GrantsEndResult| {
                match r.ended {
                    true => println!("Ended: {}", r.words),
                    false => println!("No group or grant stands under {id}: nothing changed."),
                }
                Ok(())
            })
        }
    }
}

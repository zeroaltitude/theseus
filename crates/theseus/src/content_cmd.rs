//! `theseus content` (theseus-9ymz0): what the content check found in the items of a conversation. `theseus content
//! SESSION` lists the labelled ones, a line for each label (the flag, when, the item and where it came from); `theseus
//! content clear NODE FLAG` clears one label of one item, when the check was wrong.
//!
//! A label is its item's alone (build 316): nothing is held or refused because a conversation once read the item. A
//! clearing says the check was wrong, so it is the owner's act (`content.clear` is in `client::OPERATORS`: a job's
//! shell is refused before anything is sent, and the daemon refuses it again).

use anyhow::{bail, Result};
use clap::{Args, Subcommand};
use theseus_client::{render, Conn};
use theseus_protocol::{
    method, ContentClearParams, ContentCleared, ContentListParams, ContentListResult,
};

use crate::cmd::output;

/// The flags' words, as the daemon takes them.
const FLAGS: [&str; 4] = ["injection", "secret", "confidential", "personal"];

#[derive(Args, Debug)]
pub struct ContentArgs {
    /// The conversation or task: its id, or at least its last four characters.
    #[arg(value_name = "SESSION")]
    pub session: Option<String>,
    #[command(subcommand)]
    pub cmd: Option<ContentCmd>,
}

#[derive(Subcommand, Debug)]
pub enum ContentCmd {
    /// Clear one label of one item: the check was wrong. Yours alone to do.
    Clear {
        /// The item, whole, as `theseus content SESSION` or the note names it.
        #[arg(value_name = "NODE")]
        node: String,
        /// `injection`, `secret`, `confidential` or `personal`.
        #[arg(value_name = "FLAG", value_parser = FLAGS)]
        flag: String,
    },
}

pub async fn run(conn: &mut Conn, json: bool, a: ContentArgs) -> Result<()> {
    match (a.cmd, a.session) {
        (Some(ContentCmd::Clear { node, flag }), _) => {
            let v = conn
                .request(
                    method::CONTENT_CLEAR,
                    ContentClearParams {
                        node,
                        flag,
                        author: None,
                        discord: None,
                    },
                )
                .await?;
            output(json, v, |r: ContentCleared| {
                println!("{}", render::content::cleared_line(&r));
                Ok(())
            })
        }
        (None, Some(session)) => {
            let session_id = theseus_client::resolve::session(conn, &session).await?;
            let v = conn
                .request(method::CONTENT_LIST, ContentListParams { session_id })
                .await?;
            output(json, v, |r: ContentListResult| {
                for l in render::content::item_lines(&r.items) {
                    println!("{l}");
                }
                Ok(())
            })
        }
        (None, None) => bail!("name a conversation: `theseus content SESSION`"),
    }
}

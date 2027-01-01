//! `theseus model replay …` (theseus-pw1q.12), with `model catalog`: one past
//! turn's first request (or, with `--whole`, the whole turn) sent to another profile. The
//! replay spends money and is the owner's (refused inside a job, `client::OPERATORS`).

use anyhow::Result;
use clap::Subcommand;
use theseus_client::render::own_bench::replay_lines;
use theseus_client::Conn;
use theseus_protocol::method;
use theseus_protocol::own_bench::{TurnReplayParams, TurnReplayResult};

use crate::cmd::output;

/// `theseus model …`: the commands about models and their cost.
#[derive(Subcommand, Debug)]
pub enum ModelCmd {
    /// Rebuild a past turn's first request byte for byte, send it to another profile with no tool
    /// run, and show its reply beside the original's. Writes one `turn.replayed` row and nothing
    /// else. Refused when the request cannot be rebuilt, naming the part.
    Replay {
        /// The turn's conversation.
        session: String,
        /// The turn.
        turn: String,
        /// The profile to send it to.
        #[arg(long, short = 'P')]
        profile: String,
        /// The effort to run it at (low, medium, high, xhigh, max).
        #[arg(long)]
        effort: Option<String>,
        /// Run the whole turn, tools and all, on a scratch copy of its directory: programs in L1
        /// with their writes discarded, tools that would reach you or the world answered with a
        /// recorded stub (the row names each), under `[route_bench] whole_loops|whole_seconds|
        /// whole_usd`. The tests, the paths changed and the exit codes are compared. Refused when
        /// the turn's directory cannot be put back as it was.
        #[arg(long)]
        whole: bool,
    },
    /// The model catalog: context windows, output limits, prices per million tokens.
    Catalog,
}

pub async fn run(conn: &mut Conn, json: bool, cmd: ModelCmd) -> Result<()> {
    match cmd {
        ModelCmd::Replay {
            session,
            turn,
            profile,
            effort,
            whole,
        } => {
            let p = TurnReplayParams {
                session,
                turn,
                profile,
                effort,
                scope: whole.then(|| "whole_turn".to_string()),
            };
            replay(conn, json, p).await
        }
        ModelCmd::Catalog => crate::cmd::catalog(conn, json).await,
    }
}

async fn replay(conn: &mut Conn, json: bool, p: TurnReplayParams) -> Result<()> {
    let v = conn
        .request(method::TURN_REPLAY, serde_json::to_value(&p)?)
        .await?;
    output(json, v, |r: TurnReplayResult| {
        for l in replay_lines(&r) {
            println!("{l}");
        }
        Ok(())
    })
}

//! `theseus budgets --by AXIS [--since T] [--until T] [--session S]` (issue 86): what the sessions' own turns
//! cost in a window, grouped by `day`, `place`, `session`, `model`, `person`, `topic` or `part`. One daemon read
//! (`ledger.spend`), the one the agent's `look.theseus spend` and the cockpit use, so their figures are these to the
//! cent; its total is the sum of the sessions' lifetime costs that `theseus budgets` lists.
//!
//! Live spend only: an imported session was never run here and has no cost recorded, which is not zero. Jev's
//! judgments are billed to Jev's own day budget (`theseus judge report`), not to a session.

use anyhow::{bail, Result};
use clap::Args;
use theseus_client::{render, Conn};
use theseus_protocol::{method, now_unix_ms, LedgerSpendParams, LedgerSpendResult};

use crate::cmd::output;

/// The flags of `theseus budgets` that read spend instead of the open executions.
#[derive(Args, Debug, Default)]
pub struct SpendArgs {
    /// Group what the conversations' turns cost: day, place, `session` (one conversation or task), model, person, topic or part (live spend; imported
    /// conversations have no cost recorded). `--since` or `--until` alone groups by day.
    #[arg(long, value_name = "AXIS")]
    pub by: Option<String>,
    /// The window's start: an age (`2h`, `30m`, `1d`), a time of day (`22:00`), `yesterday 22:00`, or an RFC 3339
    /// time. Default: the whole record.
    #[arg(long, value_name = "T")]
    pub since: Option<String>,
    /// The window's end, as --since. Default: now.
    #[arg(long, value_name = "T")]
    pub until: Option<String>,
    /// Only this conversation's turns (its id).
    #[arg(long, value_name = "S")]
    pub session: Option<String>,
    /// At most this many groups, the costliest first (default 20; `day` keeps the newest days).
    #[arg(short = 'n', long, value_name = "N")]
    pub limit: Option<usize>,
}

impl SpendArgs {
    /// Whether the call asks for spend and not for the open executions.
    pub fn asked(&self) -> bool {
        self.by.is_some() || self.since.is_some() || self.until.is_some() || self.session.is_some()
    }

    /// The daemon's params, with the times read against `now`.
    pub fn params(&self, now: u64) -> Result<LedgerSpendParams> {
        let when = |t: &Option<String>| {
            t.as_deref()
                .map(|t| crate::postmortem::when(t, now))
                .transpose()
        };
        let (since_ms, until_ms) = (when(&self.since)?, when(&self.until)?);
        if let (Some(s), Some(u)) = (since_ms, until_ms) {
            if u < s {
                bail!("--until is before --since");
            }
        }
        Ok(LedgerSpendParams {
            since_ms,
            until_ms,
            by: Some(self.by.clone().unwrap_or_else(|| "day".into())),
            session_id: self.session.clone(),
            limit: self.limit,
        })
    }
}

/// `theseus budgets --by …`.
pub async fn run(conn: &mut Conn, json: bool, a: &SpendArgs) -> Result<()> {
    let params = a.params(now_unix_ms())?;
    let v = conn.request(method::LEDGER_SPEND, params).await?;
    output(json, v, |r: LedgerSpendResult| {
        print!("{}", table(&r));
        Ok(())
    })
}

/// The table, and the lines after it.
pub fn table(r: &LedgerSpendResult) -> String {
    if r.building {
        return "the ledger's index is being rebuilt: ask again in a minute\n".into();
    }
    if r.no_cost_recorded {
        return "that conversation is imported: it has no cost recorded (it was never run here), which is not zero\n".into();
    }
    let span = match (r.since_ms, r.until_ms) {
        (Some(s), Some(u)) => format!("from {} to {}", render::fmt_time(s), render::fmt_time(u)),
        (Some(s), None) => format!("since {}", render::fmt_time(s)),
        (None, Some(u)) => format!("until {}", render::fmt_time(u)),
        (None, None) => "over the whole record".into(),
    };
    let part = r.by == "part";
    let what = match part {
        true => "what it was for: places, work and upkeep",
        false => "the conversations' own turns: imported conversations have no cost recorded (never zero); Jev's judgments are on Jev's day budget",
    };
    let mut out = format!("spend by {} {span} · {what}\n", r.by);
    if r.groups.is_empty() {
        out.push_str("no turns\n");
    } else {
        out.push_str(&format!(
            "{:<44} {:>10} {:>7} {:>13}\n",
            "", "spent", "turns", "conversations"
        ));
    }
    for g in &r.groups {
        let name = match &g.part {
            Some(p) => format!("{p:<6} · {}", g.label),
            None if g.key == g.label => g.label.clone(),
            None => format!("{} ({})", g.label, g.key),
        };
        let held = g.held.map_or(String::new(), |h| {
            format!("  holds {h} in all (imported: no cost recorded)")
        });
        out.push_str(&format!(
            "{:<44} {:>10} {:>7} {:>13}{held}\n",
            clip(&name, 44),
            format!("${:.4}", g.usd),
            g.turns,
            g.sessions
        ));
    }
    if r.more > 0 {
        out.push_str(&format!("… and {} more, ${:.4}\n", r.more, r.more_usd));
    }
    out.push_str(&format!(
        "total: ${:.4} over {} turn{} in {} conversation{}{}\n",
        r.total_usd,
        r.turns,
        if r.turns == 1 { "" } else { "s" },
        r.sessions,
        if r.sessions == 1 { "" } else { "s" },
        match r.turns_without_cost {
            0 => String::new(),
            n => format!(" · {n} with no known cost"),
        }
    ));
    match r.beside_usd {
        Some(b) => out.push_str(&format!(
            "beside the turns, upkeep and speech: ${b:.4}; everything: ${:.4}\n",
            r.total_usd + b
        )),
        None if part => out.push_str("upkeep and speech are not in it: they are still being counted, or one conversation or task was asked for\n"),
        None => {}
    }
    if r.overlaps {
        out.push_str("a conversation counts under each topic it holds, so the groups can add to more than the total\n");
    }
    out
}

/// `s` cut to `n` characters, an ellipsis marking the cut.
fn clip(s: &str, n: usize) -> String {
    match s.chars().count() > n {
        true => format!(
            "{}…",
            s.chars().take(n.saturating_sub(1)).collect::<String>()
        ),
        false => s.to_string(),
    }
}

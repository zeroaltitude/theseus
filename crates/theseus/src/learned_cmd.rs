//! `theseus learned`: what Theseus changed about itself by learning (judging packs moved or learned, extensions, corrected
//! routings, syntheses), newest first, each with what, why, its numbers and its undo.

use anyhow::Result;
use theseus_client::{render, Conn};
use theseus_protocol::learned::{LearnedLogParams, LearnedLogResult};
use theseus_protocol::method;

use crate::cmd::output;

/// `7d`, `12h`, `30m`, `2w` in milliseconds.
pub(crate) fn age_ms(s: &str) -> Result<u64> {
    let t = s.trim();
    let (n, unit) = t.split_at(t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len()));
    let bad = || anyhow::anyhow!("`{s}` is no age: write 30m, 12h, 7d, or 2w");
    let n: u64 = n.parse().map_err(|_| bad())?;
    let unit = match unit {
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        "w" => 7 * 86_400_000,
        _ => return Err(bad()),
    };
    Ok(n * unit)
}

pub async fn run(conn: &mut Conn, json: bool, since: Option<String>, limit: usize) -> Result<()> {
    let since_ms = since
        .as_deref()
        .map(age_ms)
        .transpose()?
        .map(|a| theseus_protocol::now_unix_ms().saturating_sub(a));
    let p = LearnedLogParams {
        since_ms,
        limit: Some(limit),
    };
    let v = conn
        .request(method::LEARNED_LOG, serde_json::to_value(&p)?)
        .await?;
    output(json, v, |r: LearnedLogResult| {
        for l in lines(&r) {
            println!("{l}");
        }
        Ok(())
    })
}

/// A row a change, newest first.
fn lines(r: &LearnedLogResult) -> Vec<String> {
    let mut out = vec![];
    if r.building {
        out.push(
            "The ledger's index is still being built after a start: ask again in a minute.".into(),
        );
        return out;
    }
    if r.rows.is_empty() {
        out.push("Theseus has changed nothing about itself in this window.".into());
    }
    for e in &r.rows {
        let mut l = format!(
            "{}  {:<20} {}",
            render::fmt_date(e.at_unix_ms),
            e.kind,
            e.what
        );
        if let Some(w) = &e.why {
            l.push_str(&format!(" ({w})"));
        }
        out.push(l);
        if !e.numbers.is_null() {
            out.push(format!("{:18}numbers: {}", "", e.numbers));
        }
        if let Some(u) = &e.undo {
            out.push(format!("{:18}undo: {u}", ""));
        }
    }
    if r.more {
        out.push("More are older: --limit or --since reads them.".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_age_reads_minutes_hours_days_and_weeks() {
        assert_eq!(age_ms("30m").unwrap(), 1_800_000);
        assert_eq!(age_ms("7d").unwrap(), 7 * 86_400_000);
        assert_eq!(age_ms("2w").unwrap(), 14 * 86_400_000);
        assert!(age_ms("7").is_err() && age_ms("d").is_err() && age_ms("7y").is_err());
    }
}

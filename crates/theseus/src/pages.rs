//! `theseus sessions` and `theseus sessions --state` print a page, not every one
//! (theseus-7bee): the newest 50, a footer naming how to see more, `--before`
//! to page back, and `--all` for the whole list as it always was. A store
//! with a great many sessions costs the page, never every session.

use anyhow::Result;
use clap::Args;
use serde_json::Value;
use theseus_client::render;
use theseus_client::Conn;
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::{
    method, ExecutionListParams, ExecutionListResult, SessionListParams, SessionListResult,
};

use crate::cmd::output;
use crate::print;

/// The rows a list prints without `-n`.
pub const PAGE: usize = 50;

/// A list's page: the newest N, a page back, or all of it.
#[derive(Args, Debug, Clone, Default)]
pub struct PageArgs {
    /// Every one, not a page: it reads them all, so with a great many it is slow.
    #[arg(long, conflicts_with_all = ["before", "n"])]
    pub all: bool,
    /// A page back: only those before this cursor, which the footer of a page names.
    #[arg(long, value_name = "CURSOR")]
    pub before: Option<u64>,
    /// How many rows a page holds (default 50, at most 1000).
    #[arg(short, long, value_name = "N")]
    pub n: Option<usize>,
    /// Each one's execution instead: its state, turns, outstanding actions and budget.
    #[arg(long)]
    pub state: bool,
    /// The drawers to list in place of what is shown now: `done`, `failed`, `dismissed`, `wont-do`, `agents`, `quiet`,
    /// several with commas. `--all` lists every one, whichever it is in.
    #[arg(long, value_name = "DRAWERS", value_delimiter = ',', value_parser = drawer, conflicts_with_all = ["all", "state"])]
    pub show: Vec<Shelf>,
}

/// A drawer by its name.
pub fn drawer(s: &str) -> Result<Shelf, String> {
    let names = || {
        let all = Shelf::ALL.into_iter().filter(|s| !s.is_now());
        all.map(Shelf::typed).collect::<Vec<_>>().join(", ")
    };
    (Shelf::parse(s).filter(|s| !s.is_now())).ok_or_else(|| format!("the drawers are {}", names()))
}

impl PageArgs {
    fn size(&self) -> usize {
        self.n.unwrap_or(PAGE)
    }
}

/// `theseus sessions`: the newest page of sessions, or every one under `--all`.
pub async fn sessions(conn: &mut Conn, json: bool, page: &PageArgs) -> Result<()> {
    if page.state {
        return executions(conn, json, page).await;
    }
    let v = if page.all {
        conn.request(method::SESSION_LIST, Value::Null).await?
    } else {
        // As data it is every one unless a drawer is named: each row says where it is listed (`shelf`). What needs the owner
        // is asked for whatever is shown, and the daemon puts it first.
        let now = || Shelf::ALL.into_iter().filter(|s| s.is_now()).collect();
        let p = SessionListParams {
            n: Some(page.size()),
            before: page.before,
            shelves: match page.show.is_empty() {
                true => (!json).then(now),
                false => Some([&[Shelf::NeedsYou], &page.show[..]].concat()),
            },
            ..Default::default()
        };
        conn.request(method::SESSION_LIST, p).await?
    };
    let names: Vec<&str> = page.show.iter().map(|s| s.as_str()).collect();
    let command = match names.is_empty() {
        true => "sessions".to_string(),
        false => format!("sessions --show {}", names.join(",")),
    };
    output(json, v, |l: SessionListResult| {
        for s in &l.sessions {
            println!("{}", render::session_row(s).text);
        }
        if !page.all && page.show.is_empty() {
            let more = "── what is now; the rest: theseus sessions --show agents,quiet,done  (--all lists every one)";
            println!("{more}");
        }
        print::lines(
            &mut std::io::stdout().lock(),
            &render::sessions::page_footer("conversations", &command, l.older),
        )?;
        Ok(())
    })
}

/// `theseus sessions --state`: the newest page of executions, or every one
/// under `--all`.
async fn executions(conn: &mut Conn, json: bool, page: &PageArgs) -> Result<()> {
    let v = if page.all {
        conn.request(method::EXECUTION_LIST, Value::Null).await?
    } else {
        let p = ExecutionListParams {
            n: Some(page.size()),
            before: page.before,
            ..Default::default()
        };
        conn.request(method::EXECUTION_LIST, p).await?
    };
    output(json, v, |l: ExecutionListResult| {
        if l.executions.is_empty() {
            println!("no executions");
        }
        for e in &l.executions {
            println!("{}", render::execution_row(e).text);
        }
        if let Some(n) = l.skipped {
            println!(
                "{n} execution {} could not be read and {} left out; the rest are listed.",
                if n == 1 { "record" } else { "records" },
                if n == 1 { "was" } else { "were" }
            );
        }
        print::lines(
            &mut std::io::stdout().lock(),
            &render::sessions::page_footer("executions", "sessions --state", l.older),
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_that_names_no_drawer_is_refused_with_the_names() {
        assert_eq!(drawer("Agents"), Ok(Shelf::Agents));
        for said in ["wont-do", "Won't do", "dropped"] {
            assert_eq!(drawer(said), Ok(Shelf::Dropped));
        }
        for none in ["open", "needs_you", "attic"] {
            let said = drawer(none).unwrap_err();
            assert_eq!(
                said,
                "the drawers are done, failed, dismissed, wont-do, agents, quiet"
            );
        }
    }
}

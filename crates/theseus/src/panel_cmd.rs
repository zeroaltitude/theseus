//! `theseus panel ID` (issue 156): one read-only view of a whole panel. On a terminal it becomes `theseus-tui panel ID`,
//! which follows the role at work; in a pipe, with `--once` or with `--json` it prints the panel as it stands. ID is the
//! panel's, or at least the last four characters of it, as `theseus tasks` shows them at the end of a panel's heading; a role's
//! task names its panel too.

use anyhow::Result;
use serde_json::Value;
use theseus_client::render::{short_id, Line, Tag};
use theseus_client::Conn;
use theseus_protocol::method;
use theseus_protocol::term::words::clip_before;
use theseus_protocol::usd;
use theseus_protocol::work::kinds::Kind;
use theseus_protocol::work::panel::lead;
use theseus_protocol::work::panel_show::{PanelInfo, PanelRun, PanelShowParams};

/// `theseus panel`'s arguments.
#[derive(clap::Args, Debug)]
pub struct PanelArgs {
    /// The panel's id, or at least its last four characters (`theseus tasks` shows them); or a role's task's.
    #[arg(value_name = "ID")]
    pub id: String,
    /// Print the panel as it stands and leave, on a terminal too.
    #[arg(long)]
    pub once: bool,
}

async fn show(conn: &mut Conn, id: &str) -> Result<Value> {
    conn.request(method::PANEL_SHOW, PanelShowParams { panel: id.into() })
        .await
}

/// The panel `id` names, if there is one.
pub async fn named(conn: &mut Conn, id: &str) -> Option<PanelInfo> {
    serde_json::from_value(show(conn, id).await.ok()?).ok()
}

/// The printed form.
pub async fn run(conn: &mut Conn, json: bool, a: PanelArgs) -> Result<()> {
    let v = show(conn, a.id.trim()).await?;
    crate::cmd::output(json, v, |p: PanelInfo| {
        let width = theseus_client::render::style::terminal_width();
        for l in lines(&p, width) {
            println!("{}", l.text);
        }
        Ok(())
    })
}

/// A panel as lines: its heading, its rounds, then each role in the order they run with what it does or what came of it.
fn lines(p: &PanelInfo, width: usize) -> Vec<Line> {
    let width = width.max(40);
    let mut out = vec![Line::new(
        Tag::Plain,
        clip_before(&p.heading(), &short_id(&p.id), width),
    )];
    out.extend(
        p.rounds_told()
            .iter()
            // Whole: the review's words are what this is read for.
            .map(|r| Line::new(Tag::Dim, format!("  {}", r.line()))),
    );
    for r in &p.roles {
        let run = |n: &PanelRun| {
            let mark = match n.state.as_str() {
                "complete" => '✓',
                "failed" | "blocked" | "budget_exhausted" => '✗',
                "cancelled" => '○',
                _ => '◐',
            };
            let said = match &n.card {
                Some(c) => c.outcome.clone(),
                None => r.standing(),
            };
            let end = format!("{}  {}", usd(n.spent_usd), short_id(&n.task_id));
            let said = format!(
                "  {mark} {} {}  {said}",
                Kind::Role.sign(),
                lead(&r.role, n.round)
            );
            clip_before(&said, &end, width)
        };
        // What it waits for in this round leads; the rounds it has run are under it.
        if r.runs.is_empty() || !r.waits_for.is_empty() {
            let name = theseus_protocol::work::panel::role_name(&r.role);
            out.push(Line::new(
                Tag::Dim,
                format!("  … {} {name}  {}", Kind::Role.sign(), r.standing()),
            ));
        }
        out.extend(r.runs.iter().map(|n| Line::new(Tag::Plain, run(n))));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_panel_prints_its_heading_its_rounds_and_every_role() {
        let p: PanelInfo = serde_json::from_value(json!({
            "id": "pnl_01abcdef", "title": "Cache design", "session_id": "ses_c", "root_session_id": "ses_c", "round": 2, "rounds": 2, "roles": [
                {"role": "writer", "runs": [
                    {"round": 2, "task_id": "ses_w2w2w2", "execution_id": "exe_2", "state": "running", "spent_usd": 0.1},
                    {"round": 1, "task_id": "ses_w1w1w1", "execution_id": "exe_1", "state": "complete", "spent_usd": 0.2,
                     "card": {"outcome": "One page on the cache.", "changed": "changed nothing"}}]},
                {"role": "reviewer", "check_of": "writer", "waits_for": ["writer"], "runs": [
                    {"round": 1, "task_id": "ses_r1r1r1", "execution_id": "exe_3", "state": "complete", "spent_usd": 0.05,
                     "passed": false, "finding": "a crash loses the set",
                     "card": {"outcome": "Did not pass: a crash loses the set", "changed": "changed nothing"}}]}]
        }))
        .unwrap();
        let got: Vec<String> = lines(&p, 100).into_iter().map(|l| l.text).collect();
        assert_eq!(
            got,
            [
                "⧉ Cache design · round 2 of 2 · Writer · round 2 works · $0.35  …abcdef",
                "  ✗ round 1 · Reviewer did not pass it: a crash loses the set",
                "  ◐ ♙ Writer · round 2  works  $0.10  …w2w2w2",
                "  ✓ ♙ Writer  One page on the cache.  $0.20  …w1w1w1",
                "  … ♙ Reviewer  waits for Writer",
                "  ✓ ♙ Reviewer  Did not pass: a crash loses the set  $0.05  …r1r1r1",
            ]
        );
    }
}

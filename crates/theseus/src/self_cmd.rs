//! `theseus self …` (theseus-pw1q.2, theseus-pw1q.4): self-improvement's
//! kill switch and its ledger. `halt [why]` is anyone's; `resume` is the
//! owner's from their own shell: inside a job it sends the job's
//! `THESEUS_SESSION`, so the daemon refuses it and the refusal is ledgered.
//! `log` lists what Theseus changed about itself, newest first, with what,
//! why, its numbers and its undo; `digest` prints the week's.

use anyhow::Result;
use clap::Subcommand;
use theseus_client::{render, Conn};
use theseus_protocol::method;
use theseus_protocol::rsi::{
    SelfDigestParams, SelfDigestResult, SelfHaltParams, SelfLogParams, SelfLogResult,
    SelfResumeParams, SelfSwitchResult,
};

use crate::cmd::output;

mod backlog;
#[cfg(test)]
mod tests_aside;
#[cfg(test)]
mod tests_pause;

mod branches;

mod exams;

mod handed;

mod narrow;

mod patterns;

mod revert;

mod pipeline;

#[derive(Subcommand, Debug)]
pub enum SelfCmd {
    /// What Theseus changed about itself, newest first: the self steps' rows and today's
    /// self-changes (pack moves, learned packs, extensions, routing corrections, syntheses),
    /// each with what, why, its numbers and its undo, and the kill switch's state.
    Log {
        /// Only changes this recent: `7d`, `12h`, `30m`, `2w`.
        #[arg(long, value_name = "AGE")]
        since: Option<String>,
        /// At most this many rows.
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Set up what self-improvement needs (issue 160): a GitHub key, your fork, a clone, Rust, one proof build and the
    /// settings. It looks first, shows what it would do, and does nothing before your yes; run it again to go on where
    /// it stopped, or with --remove to take it away. It runs `theseusd self-setup`, found beside this binary.
    #[command(disable_help_flag = true)]
    Setup {
        /// Passed on: --plan, --json, --apply, --remove, --key, --root, --dir, --only-report, --help.
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "ARGS"
        )]
        args: Vec<String>,
    },
    /// Halt all self-directed work at once. Anyone may; only the owner resumes.
    Halt {
        /// Why, in a few words.
        why: Vec<String>,
    },
    /// Release the kill switch: the owner's, from their own shell.
    Resume,
    /// Pause new self builds, short of the kill switch (anyone's): nothing new starts until
    /// `unpause`, or until the daemon restarts. Builds under way finish.
    Pause {
        /// Why, in a few words.
        why: Vec<String>,
    },
    /// Clear the pause: the owner's, from their own shell.
    Unpause,
    /// The week's digest: what Theseus changed about itself this week.
    Digest,
    /// Theseus's own backlog, ranked, with each item's evidence.
    Backlog {
        /// Also the items that left: dropped, done or failed.
        #[arg(long)]
        all: bool,
    },
    /// Drop a backlog item: the owner's. Its cause is never filed again.
    Drop {
        /// The item's id, or the end of it.
        item: String,
    },
    /// Set a backlog item aside: the owner's. Nothing starts it, and unlike a drop nothing is
    /// forbidden (its cause is still watched); `bring-back` puts it back.
    #[command(name = "set-aside")]
    SetAside {
        /// The item's id, or the end of it.
        item: String,
        /// Why, in a few words.
        why: Vec<String>,
    },
    /// Move a backlog item to a rank (1 is the top): the owner's. It keeps the rank.
    Move {
        /// The item's id, or the end of it.
        item: String,
        rank: u32,
    },
    /// Queue a failed or set-aside backlog item again (`bring-back`): the owner's. The pipeline starts it on its next free slot.
    /// On an item whose finished change is held at your card by its join, it instead has Theseus check that change again from
    /// the join's first check: it joins only if nothing stops it, is held again with a new card if something does, and is
    /// closed as joined by hand if it is on main already. None of that counts as a try.
    #[command(visible_alias = "bring-back")]
    Retry {
        /// The item's id, or the end of it.
        item: String,
    },
    /// Put a finding of your own on the backlog: the owner's. The item is marked as a person's
    /// choice for good, and the loop picks it up on its next pass. With self-improvement off it
    /// sits and nothing runs.
    File {
        /// The finding, in your own words.
        finding: String,
        /// The one line the backlog lists it by; with none, the finding's first sentence.
        #[arg(long, value_name = "LINE")]
        title: Option<String>,
    },
    /// Hand in a finished, reviewed branch: Theseus looks at it and puts it before the owner as one card. Anyone's; it proves
    /// nothing, and only the owner's press merges it. FILE is one JSON file (`-` reads standard input) with `name`, `commit`,
    /// `title`, `what`, `guarded` (each guarded file as {path, words}), `tests`, `review`, `report`, and the commits as `bundle`
    /// (a git bundle in base64) or the pushed `branch`; with `what_changes` and `why_it_matters`, the two plain lines the card
    /// opens with. `docs/design/handed-in.md` shows one.
    #[command(name = "hand-in")]
    HandIn {
        /// The JSON file, or `-`.
        file: String,
    },
    /// The branches that were handed in, and how each stands.
    Handed,
    /// The self branches Theseus built: each one's tree, gate verdict and frozen report.
    Branches,
    /// The self-exams: counted items by family and half, and today's candidates with their
    /// reviews. A sealed item shows as a number, never as text.
    Exams,
    /// Narrower policies for the hand roles, proposed from what CloudTrail showed them calling.
    /// An IAM change is the owner's: nothing applies without `apply`.
    Narrow {
        #[command(subcommand)]
        cmd: Option<narrow::NarrowCmd>,
    },
    /// Undo a self-join: the owner's veto, from their own shell. Reverts the merge off main
    /// (the gate runs on the revert, so it can take minutes) and drops its backlog item for good.
    Revert {
        /// The self-join's merge commit, as `self log` prints it (7 characters or more).
        merge: String,
    },
    /// The recurring tool-call sequences the pattern miner finds in the last two weeks of the
    /// ledger and the bench: support, scope, cost and the saving a tool would make. Read-only,
    /// the owner's, and it works while self-improvement is off; it writes nothing.
    Patterns {
        /// How many to show, best first.
        #[arg(long, default_value_t = 10)]
        top: u32,
    },
    /// The self pipeline: ready, building, reviewing and joining, what holds the next start
    /// and why, and today's spend and rows. `drop`, `move` and `halt` act on it at once.
    Pipeline {
        /// Also the week's measures: rows a day, the accept rate, regressions, cost a row.
        #[arg(long)]
        week: bool,
    },
}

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

pub async fn run(conn: &mut Conn, json: bool, cmd: SelfCmd) -> Result<()> {
    match cmd {
        SelfCmd::Log { since, limit } => {
            let since_ms = since
                .as_deref()
                .map(age_ms)
                .transpose()?
                .map(|a| theseus_protocol::now_unix_ms().saturating_sub(a));
            let p = SelfLogParams {
                since_ms,
                limit: Some(limit),
            };
            let v = conn
                .request(method::SELF_LOG, serde_json::to_value(&p)?)
                .await?;
            output(json, v, |r: SelfLogResult| {
                for l in log_lines(&r) {
                    println!("{l}");
                }
                Ok(())
            })
        }
        // It connects nothing: `main` made this process `theseusd self-setup` before any connection.
        SelfCmd::Setup { .. } => anyhow::bail!("`theseus self setup` runs from a shell of its own"),
        SelfCmd::Halt { why } => {
            let why = why.join(" ");
            let p = SelfHaltParams {
                why: (!why.trim().is_empty()).then_some(why),
                ..Default::default()
            };
            let v = conn
                .request(method::SELF_HALT, serde_json::to_value(&p)?)
                .await?;
            output(json, v, |r: SelfSwitchResult| {
                println!(
                    "{}",
                    match r.changed {
                        true =>
                            "Self-improvement halted: nothing self-directed runs until the owner \
                                 resumes it (`theseus self resume`)."
                                .to_string(),
                        false => format!("Already halted: {}.", render::self_state_line(&r.state)),
                    }
                );
                Ok(())
            })
        }
        SelfCmd::Pause { why } => backlog::pause(conn, json, false, why).await,
        SelfCmd::Unpause => backlog::pause(conn, json, true, Vec::new()).await,
        SelfCmd::Resume => {
            let p = SelfResumeParams {
                from_job: theseus_client::client::job_session(),
                ..Default::default()
            };
            let v = conn
                .request(method::SELF_RESUME, serde_json::to_value(&p)?)
                .await?;
            output(json, v, |r: SelfSwitchResult| {
                println!(
                    "{}",
                    match r.changed {
                        true => format!(
                            "Self-improvement resumed. {}.",
                            render::self_state_line(&r.state)
                        ),
                        false => format!("Not halted: {}.", render::self_state_line(&r.state)),
                    }
                );
                Ok(())
            })
        }
        SelfCmd::Backlog { all } => backlog::list(conn, json, all).await,
        SelfCmd::Patterns { top } => patterns::run(conn, json, top).await,
        SelfCmd::Drop { item } => backlog::drop_item(conn, json, item).await,
        SelfCmd::SetAside { item, why } => backlog::set_aside(conn, json, item, why).await,
        SelfCmd::Move { item, rank } => backlog::move_item(conn, json, item, rank).await,
        SelfCmd::Retry { item } => backlog::retry_item(conn, json, item).await,
        SelfCmd::File { finding, title } => backlog::file_item(conn, json, finding, title).await,
        SelfCmd::HandIn { file } => handed::hand_in(conn, json, &file).await,
        SelfCmd::Handed => handed::list(conn, json).await,
        SelfCmd::Branches => branches::run(conn, json).await,
        SelfCmd::Exams => exams::run(conn, json).await,
        SelfCmd::Narrow { cmd } => narrow::run(conn, json, cmd).await,
        SelfCmd::Revert { merge } => revert::run(conn, json, merge).await,
        SelfCmd::Pipeline { week } => pipeline::run(conn, json, week).await,
        SelfCmd::Digest => {
            let v = conn
                .request(
                    method::SELF_DIGEST,
                    serde_json::to_value(SelfDigestParams::default())?,
                )
                .await?;
            output(json, v, |r: SelfDigestResult| {
                print!("{}", r.text);
                Ok(())
            })
        }
    }
}

/// `theseus self log`'s lines: the state, then a row a change, newest first.
pub fn log_lines(r: &SelfLogResult) -> Vec<String> {
    let mut out = vec![format!(
        "Self-improvement: {}.",
        render::self_state_line(&r.state)
    )];
    if let Some(b) = &r.budget {
        out.extend(render::budget_lines(b));
    }
    if let Some(j) = &r.last_join {
        out.push(format!("Last join: {j}"));
    }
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

    /// The way back a notice quotes is a verb the CLI has (theseus-o1h3f.6):
    /// the string parses as `self retry <item>`.
    #[test]
    fn the_command_a_dropped_items_notice_quotes_is_the_retry_verb() {
        use clap::Parser;
        let line = theseus_protocol::rsi::retry_command("tsk_sails");
        let cli = crate::Cli::try_parse_from(line.split_whitespace()).unwrap();
        match cli.cmd {
            crate::Cmd::SelfImprove {
                cmd: SelfCmd::Retry { item },
            } => assert_eq!(item, "tsk_sails"),
            other => panic!("`{line}` is not self retry: {other:?}"),
        }
    }

    #[test]
    fn an_age_reads_minutes_hours_days_and_weeks() {
        assert_eq!(age_ms("30m").unwrap(), 1_800_000);
        assert_eq!(age_ms("7d").unwrap(), 7 * 86_400_000);
        assert_eq!(age_ms("2w").unwrap(), 14 * 86_400_000);
        assert!(age_ms("7").is_err() && age_ms("d").is_err() && age_ms("7y").is_err());
    }

    /// `self log` says whether the last join is what runs, beside its rows (issue 20).
    #[test]
    fn the_log_says_whether_the_last_join_is_what_runs() {
        let mut r = SelfLogResult {
            rows: vec![],
            state: Default::default(),
            more: false,
            building: false,
            budget: None,
            last_join: None,
        };
        assert!(!log_lines(&r).iter().any(|l| l.starts_with("Last join")));
        r.last_join = Some("joined at 0123456789ab; installed and running".into());
        assert_eq!(
            log_lines(&r)[1],
            "Last join: joined at 0123456789ab; installed and running"
        );
    }
}

//! `theseus defcon` (issue 87): DEFCON, Theseus-wide and notify only. `theseus defcon` prints the level, who read
//! it, its meaning and risks, the open signals and the newest steps; `defcon history` the steps alone;
//! `defcon ack [SIGNAL] [--all]` is the owner's acknowledgement (no SIGNAL acknowledges every open hard signal): it
//! clears the display and locks nothing; with `--reset` it closes the soft signals too, back to normal; `defcon lock` is the owner's Lock, which sets the display to 1 until he
//! acknowledges it and closes nothing. `ack` and `lock` are the owner's presses: in `client::OPERATORS`, so a job's
//! shell is refused before anything is sent, and the daemon judges them again (the owner in person, never an
//! agent's or a job's process).

use anyhow::Result;
use clap::Subcommand;
use serde::Deserialize;
use serde_json::json;
use theseus_client::Conn;
use theseus_protocol::defcon::{DefconStatus, DefconStep};
use theseus_protocol::human_time::ago;
use theseus_protocol::method;

use crate::cmd::output;

#[derive(Subcommand, Debug)]
pub enum DefconCmd {
    /// The steps alone: each worsening, decay, acknowledgement and Lock, the newest first.
    History,
    /// Acknowledge an open hard signal (its id, as `theseus defcon` lists it), or every open one with no id or
    /// with `--all`. It clears the display, and that is all: nothing is locked or unlocked. Soft signals stay open
    /// and may raise the level again; `--reset` closes them too.
    Ack {
        signal: Option<String>,
        #[arg(long)]
        all: bool,
        /// Back to 4 (normal): acknowledge every open hard signal and close every open soft one, of those DEFCON has
        /// read. One it has not read yet stays open and may hold the level below 4.
        #[arg(long, conflicts_with_all = ["signal", "all"])]
        reset: bool,
    },
    /// The owner's Lock: DEFCON 1 until you acknowledge it. A notice only: it closes nothing.
    Lock,
}

/// `defcon.ack`'s answer.
#[derive(Deserialize)]
struct Acked {
    #[serde(default)]
    acked: Vec<String>,
    level: u8,
    #[serde(default)]
    soft_open: usize,
    #[serde(default)]
    reset: Option<Reset>,
}

/// What a reset did beside the hard signals.
#[derive(Deserialize)]
struct Reset {
    from: u8,
    soft_closed: usize,
}

pub async fn run(conn: &mut Conn, json: bool, cmd: Option<DefconCmd>) -> Result<()> {
    let now = theseus_protocol::now_unix_ms();
    match cmd {
        None => {
            let v = conn.request(method::DEFCON_STATUS, json!({})).await?;
            output(json, v, |s: DefconStatus| {
                println!("{}", status_lines(&s, now).join("\n"));
                Ok(())
            })
        }
        Some(DefconCmd::History) => {
            let v = conn.request(method::DEFCON_STATUS, json!({})).await?;
            output(json, v, |s: DefconStatus| {
                println!("{}", history_lines(&s.history, now).join("\n"));
                Ok(())
            })
        }
        Some(DefconCmd::Ack { signal, all, reset }) => {
            let params = match (&signal, all) {
                _ if reset => json!({"reset": true}),
                (Some(id), false) => json!({"signal": id}),
                _ => json!({"all": true}),
            };
            let v = conn.request(method::DEFCON_ACK, params).await?;
            output(json, v, |a: Acked| {
                println!("{}", acked_lines(&a, reset).join("\n"));
                Ok(())
            })
        }
        Some(DefconCmd::Lock) => {
            let v = conn.request(method::DEFCON_LOCK, json!({})).await?;
            output(json, v, |s: DefconStatus| {
                println!(
                    "Locked: DEFCON {} until you acknowledge it (`theseus defcon ack`). Nothing is closed by it.",
                    s.level
                );
                Ok(())
            })
        }
    }
}

/// `theseus defcon`'s lines.
pub fn status_lines(s: &DefconStatus, now: u64) -> Vec<String> {
    let mut out = vec![format!(
        "DEFCON {} ({}) · read by {} · floor {}",
        s.level, s.name, s.reading, s.floor
    )];
    out.push(s.meaning.clone());
    for r in &s.risks {
        out.push(format!("  risk: {r}"));
    }
    if let Some(p) = &s.problem {
        out.push(format!("  problem: {p}"));
    }
    if s.open.is_empty() {
        out.push("No open signal.".into());
    } else {
        out.push(open_line(s));
        for o in &s.open {
            out.push(format!(
                "  {} {} · {} · `{}` · {}",
                match (o.hard, o.old) {
                    (true, _) => "hard",
                    (false, false) => "soft",
                    (false, true) => "soft (old)",
                },
                o.id,
                o.what,
                o.row,
                ago(now, o.at_ms)
            ));
        }
        if s.hard > 0 {
            out.push(
                "`theseus defcon ack [SIGNAL]` clears the display once you have looked; it locks nothing.".into(),
            );
        }
    }
    if !s.history.is_empty() {
        out.push("Steps:".into());
        out.extend(history_lines(&s.history, now).into_iter().take(5));
    }
    out.push("A notice only: no level closes anything.".into());
    out
}

/// The summary of the open signals: the soft count is the last 72 hours, and the older soft ones still open are
/// counted apart (issue 109).
fn open_line(s: &DefconStatus) -> String {
    let old = s.open.iter().filter(|o| !o.hard && o.old).count();
    match old {
        0 => format!("Open: {} hard, {} soft", s.hard, s.soft),
        n => format!(
            "Open: {} hard, {} soft in the last 72 h, and {n} older soft still open",
            s.hard, s.soft
        ),
    }
}

/// The history's lines, the newest first.
pub fn history_lines(steps: &[DefconStep], now: u64) -> Vec<String> {
    if steps.is_empty() {
        return vec!["No DEFCON step in the last 30 days.".into()];
    }
    steps
        .iter()
        .map(|h| {
            format!(
                "  {} · {} · {} -> {} · {}",
                ago(now, h.at_ms),
                h.kind,
                h.from,
                h.to,
                h.why
            )
        })
        .collect()
}

/// What `defcon ack` prints: the reset or the acknowledgement, then the soft signals left open. A daemon that
/// answers `--reset` with no reset is older than it, and only acknowledged.
fn acked_lines(a: &Acked, asked_reset: bool) -> Vec<String> {
    let mut out = match &a.reset {
        Some(r) => vec![format!(
            "Reset DEFCON from {} to {}: {} hard acknowledged, {} soft closed, all that DEFCON had read (it unlocked nothing). One it had \
             not read yet stays open.",
            r.from,
            a.level,
            a.acked.len(),
            r.soft_closed
        )],
        None => vec![ack_line(&a.acked, a.level)],
    };
    if asked_reset && a.reset.is_none() {
        out.push(
            "This daemon does not know `--reset`: it only acknowledged the hard signals.".into(),
        );
    } else if a.soft_open > 0 {
        let n = a.soft_open;
        out.push(format!(
            "{n} soft signal{} still open and may raise the level again{}",
            if n == 1 { " is" } else { "s are" },
            match a.reset {
                Some(_) => ".",
                None => "; `theseus defcon ack --reset` closes them too.",
            }
        ));
    }
    out
}

/// What an acknowledgement printed.
pub fn ack_line(acked: &[String], level: u8) -> String {
    match acked.len() {
        0 => format!("Nothing to acknowledge; DEFCON {level}."),
        n => format!(
            "Acknowledged {n} signal{}: {}. DEFCON {level} now (it locked and unlocked nothing).",
            if n == 1 { "" } else { "s" },
            acked.join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::defcon::DefconSignalView;

    #[test]
    fn the_status_names_the_level_the_signals_and_the_ack() {
        let s = DefconStatus {
            level: 2,
            name: "Guarded".into(),
            floor: 2,
            meaning: "the code's reading: something tried to answer one of the owner's cards in his place.".into(),
            risks: vec!["a job tried to answer the owner's card in his place".into()],
            reading: "the floor".into(),
            hard: 1,
            soft: 0,
            open: vec![DefconSignalView {
                id: "card_from_job@12".into(),
                kind: "card_from_job".into(),
                hard: true,
                at_ms: 1_000,
                row: "approval.refused".into(),
                session_id: None,
                what: "a job tried to answer a card".into(),
                old: false,
            }],
            history: vec![DefconStep {
                at_ms: 1_000,
                kind: "defcon.raised".into(),
                from: 4,
                to: 2,
                why: "a hard signal sets the floor".into(),
            }],
            problem: None,
        };
        let l = status_lines(&s, 61_000).join("\n");
        assert!(
            l.starts_with("DEFCON 2 (Guarded) · read by the floor · floor 2"),
            "{l}"
        );
        assert!(l.contains("hard card_from_job@12"), "{l}");
        assert!(l.contains("`approval.refused`"), "{l}");
        assert!(l.contains("theseus defcon ack"), "{l}");
        assert!(l.contains("defcon.raised · 4 -> 2"), "{l}");
        assert!(
            l.ends_with("A notice only: no level closes anything."),
            "{l}"
        );
    }

    /// Issue 109: the soft count is the daemon's last 72 hours, and an older open soft signal is listed as old.
    #[test]
    fn an_old_soft_signal_is_listed_as_old_and_counted_apart() {
        let soft = |id: &str, old: bool| DefconSignalView {
            id: id.into(),
            kind: "aws_runaway".into(),
            hard: false,
            at_ms: 1_000,
            row: "aws.runaway".into(),
            session_id: None,
            what: "an account's spend ran away".into(),
            old,
        };
        let s = DefconStatus {
            level: 3,
            name: "Watch".into(),
            floor: 4,
            reading: "jev".into(),
            soft: 1,
            open: vec![soft("aws_runaway@1", true), soft("aws_runaway@9", false)],
            ..Default::default()
        };
        let l = status_lines(&s, 61_000).join("\n");
        assert!(
            l.contains("Open: 0 hard, 1 soft in the last 72 h, and 1 older soft still open"),
            "{l}"
        );
        assert!(l.contains("soft (old) aws_runaway@1"), "{l}");
        assert!(l.contains("  soft aws_runaway@9"), "{l}");
    }

    /// Plain `ack` says the soft signals it leaves open; `--reset` says what it closed, and an older daemon's answer to
    /// it is not read as a reset.
    #[test]
    fn the_ack_says_what_stays_open_and_the_reset_what_it_closed() {
        let say = |v, reset| acked_lines(&serde_json::from_value(v).unwrap(), reset).join("\n");
        let l = say(json!({"acked": [], "level": 3, "soft_open": 58}), false);
        assert!(
            l.contains("58 soft signals are still open and may raise the level again"),
            "{l}"
        );
        assert!(l.contains("theseus defcon ack --reset"), "{l}");
        let l = say(
            json!({"acked": ["a@1"], "level": 4, "reset": {"from": 2, "soft_closed": 58}}),
            true,
        );
        assert_eq!(
            l,
            "Reset DEFCON from 2 to 4: 1 hard acknowledged, 58 soft closed, all that DEFCON had read (it unlocked nothing). \
             One it had not read yet stays open."
        );
        let l = say(json!({"acked": [], "level": 3}), true);
        assert!(l.contains("does not know `--reset`"), "{l}");
    }

    #[test]
    fn a_quiet_status_and_the_ack_line() {
        let s = DefconStatus {
            level: 4,
            name: "normal".into(),
            floor: 4,
            meaning: "No open risk signal.".into(),
            reading: "code".into(),
            ..Default::default()
        };
        let l = status_lines(&s, 0).join("\n");
        assert!(l.contains("No open signal."), "{l}");
        assert!(!l.contains("defcon ack"), "{l}");
        assert_eq!(ack_line(&[], 4), "Nothing to acknowledge; DEFCON 4.");
        assert!(ack_line(&["a@1".into()], 3).starts_with("Acknowledged 1 signal: a@1. DEFCON 3"));
        assert_eq!(
            history_lines(&[], 0),
            vec!["No DEFCON step in the last 30 days."]
        );
    }
}

//! What keeps the signing key locked, said: in the `signing.preset` row, and to the owner when a signature
//! failed for which the daemon could not unlock it. On 2026-12-29 every signature failed for two
//! hours, and the reason stood only in a row nothing printed.
//!
//! Told once while it lasts (`TOLD`, a META mark, so a restart does not tell it again), and once more only when
//! what was going to pass by itself now needs somebody, which the first message says. It is over when the
//! key is next unlocked, by the daemon or by hand. Told after the agent has answered the signature, never before: a
//! key that could not be asked about, or that its owner unlocked at the agent's own question, may have signed. A preset that fails at the daemon's start tells nobody: the key may be
//! unlocked still, and the first signature that finds it locked says so.
//!
//! No passphrase, key material or command line is in it: a job is named by its id and when it started.

use serde_json::json;

use super::before::{Alone, Before, Stage};
use crate::owner_note::{day, detailed, note, Kind};
use crate::wake::local;

/// The META key that holds what the owner was told of the lock that lasts: whether it needed somebody.
const TOLD: &str = "signing:locked_told";

/// Why the key was not unlocked.
#[derive(Debug, Clone)]
pub(super) enum Why {
    /// Jobs of before the last restart still run.
    Jobs(Vec<Before>),
    /// The agent, the passphrase or the vetting refused, or the look at the jobs failed, in its own words.
    Refused(String),
}

/// `12:26`, with its day when that is not today.
fn at(ms: u64) -> String {
    let today = day(theseus_protocol::now_unix_ms());
    match day(ms) {
        d if d == today => local(ms).hm(),
        d => format!("{d} {}", local(ms).hm()),
    }
}

impl Why {
    /// The row's `error`.
    pub(super) fn row(&self) -> String {
        let jobs = match self {
            Why::Refused(e) => return e.clone(),
            Why::Jobs(jobs) => jobs,
        };
        let each: Vec<String> = jobs
            .iter()
            .map(|b| {
                let limit = b
                    .limit_ms
                    .map_or("no limit read".into(), |l| format!("limit {}", at(l)));
                let how = match b.stage {
                    Stage::Runs => "there, with no report that its command ended",
                    Stage::Left => "something of it runs within the limit",
                    Stage::Lost => {
                        "its wrapper was killed, and nothing can say whether something of it runs: waited for"
                    }
                    Stage::Over => "ended, a program it left is still to be stopped",
                    Stage::Stays(Alone::Unproven) => {
                        "past its limit, left alone: no record says how its command ended"
                    }
                    Stage::Stays(Alone::Unmarked) => {
                        "past its limit, left alone: its command ended, and the spool's marks of what it left \
                         are missing or do not agree"
                    }
                    Stage::Stays(Alone::NoLimit) => "left alone: its limit could not be read",
                    Stage::Stays(Alone::View) => {
                        "ended, a program it left is left alone: it is not shown to be out of the \
                         operator's own view"
                    }
                    Stage::Stays(Alone::Deaf) => {
                        "ended, a program it left is left alone: its wrapper stops nothing when asked"
                    }
                    Stage::Stays(Alone::Asked) => {
                        "ended, a program it left was asked to stop and is still there"
                    }
                    Stage::Stays(Alone::Unasked) => {
                        "ended, a program it left is still there: the signal that asks it to stop could not be sent"
                    }
                    Stage::Stays(Alone::Unread) => {
                        "found before and not seen to end, though it could not be read this time"
                    }
                };
                format!("{} from {}: {how}, {limit}", b.job, at(b.at_ms))
            })
            .collect();
        format!(
            "{} job(s) a restart left running are still running ({}); each may hold an older view of \
             the agent, so nothing is preset until they end",
            jobs.len(),
            each.join("; ")
        )
    }

    /// Whether somebody must do something before it passes.
    fn needs_somebody(&self) -> bool {
        match self {
            Why::Refused(_) => true,
            Why::Jobs(jobs) => jobs
                .iter()
                .any(|b| matches!(b.stage, Stage::Stays(_) | Stage::Over)),
        }
    }

    /// The owner's message.
    fn words(&self) -> String {
        let title = "Commits can't be signed: Theseus could not unlock its key";
        let jobs = match self {
            Why::Refused(e) => {
                let said = note(
                    Kind::Action,
                    title,
                    "Theseus tried to unlock the key and could not.",
                    "Ask Theseus to find out why. You are told once, until it works again.",
                );
                return detailed(&said, &[e]);
            }
            Why::Jobs(jobs) => jobs,
        };
        // The one that decides when it passes: what needs somebody, then a command that runs, then what ends last.
        let first = jobs
            .iter()
            .max_by_key(|b| {
                let rank = match b.stage {
                    Stage::Stays(_) | Stage::Over => 2,
                    Stage::Runs => 1,
                    Stage::Left | Stage::Lost => 0,
                };
                (rank, b.limit_ms)
            })
            .expect("a job holds it");
        let since = at(first.at_ms);
        let safe =
            "Theseus unlocks its key only once every job from before its last restart is gone";
        let (kind, what, then) = match first.stage {
            Stage::Runs => (
                Kind::Fyi,
                format!("{safe}, and a job started at {since} is still there."),
                format!("Nothing to do yet: the first commit after that job is gone tries again. Stop the job to have it sooner. {AGAIN}"),
            ),
            Stage::Left => (
                Kind::Fyi,
                format!("{safe}, and something that a job of {since} started is still running."),
                format!(
                    "Nothing to do yet: its time is up at {}, and the first commit after that tries the key again. {AGAIN}",
                    first.limit_ms.map_or("the job's limit".into(), at)
                ),
            ),
            Stage::Lost => (
                Kind::Fyi,
                format!("{safe}, and it can't tell whether something of a job of {since} still runs: what watched over that job was killed."),
                format!(
                    "Nothing to do: the first commit after {} tries the key again.",
                    first.limit_ms.map_or("a while".into(), at)
                ),
            ),
            Stage::Over | Stage::Stays(_) => (
                Kind::Action,
                format!("{safe}, and {}", stays(first.stage, &since)),
                "Ask Theseus what is still running, and to end it if nothing needs it: the next commit then tries the key again.".to_string(),
            ),
        };
        let said = note(kind, title, &what, &then);
        let ids: Vec<&str> = jobs.iter().map(|b| b.job.as_str()).collect();
        detailed(&said, &[&ids.join(", ")])
    }
}

/// What a message that needs nobody yet ends on: one more follows when it comes to need the owner ([`tell`]).
const AGAIN: &str = "You are told again only if it needs you.";

/// What is known of a job of `since` that does not go by itself, and why it was left.
fn stays(stage: Stage, since: &str) -> String {
    let left =
        format!("a program that a job of {since} left behind is still running past its time.");
    match stage {
        Stage::Stays(Alone::Unproven) => format!(
            "a job of {since} is still there past its time. Theseus has no record of how its command ended, so it left it alone."
        ),
        Stage::Stays(Alone::Unmarked) => format!(
            "a job of {since} is still there past its time. Its command ended, but what Theseus noted of the programs it left is missing or does not agree, so it left it alone."
        ),
        Stage::Stays(Alone::NoLimit) => format!(
            "a job of {since} is still there. Theseus can't read when its time is up, so it left it alone."
        ),
        Stage::Stays(Alone::View) => format!(
            "{left} Theseus can't tell whether ending it would also end the key agent your own programs use, so it left it alone."
        ),
        Stage::Stays(Alone::Deaf) => {
            format!("{left} An older version started it, and Theseus can't end it safely, so it left it alone.")
        }
        Stage::Stays(Alone::Asked) => format!("{left} Theseus asked it to end, and it has not."),
        Stage::Stays(Alone::Unasked) => {
            format!("{left} Theseus tried to ask it to end, and could not.")
        }
        Stage::Stays(Alone::Unread) => format!(
            "a job of {since} was running and was never seen to end. Theseus can't read what it is doing now."
        ),
        _ => left,
    }
}

/// A signature failed and the key could not be unlocked for it: the owner is told, once while it lasts.
pub(super) fn tell(core: &crate::Core, why: &Why) {
    theseus_store::blocking(|| tell_now(core, why));
}

fn tell_now(core: &crate::Core, why: &Why) {
    let needs = why.needs_somebody();
    let said = core.store.get_meta::<bool>(TOLD).ok().flatten();
    if said.is_some_and(|t| t || !needs) {
        return;
    }
    let text = core.tools.scrubber.scrub(&why.words()).0;
    let written = core.unless_closed(|| -> anyhow::Result<()> {
        let (post, mut frame) = core
            .outbox
            .stage_to_operator(None, json!({"kind": "notice", "text": text}))?;
        frame.push(theseus_store::NewRecord::json(
            theseus_store::kinds::META,
            Some(TOLD),
            &needs,
        )?);
        core.store.append(&frame)?;
        core.outbox.posted(&post);
        Ok(())
    });
    if let Some(Err(e)) = written {
        tracing::warn!(error = %format!("{e:#}"), "signing: the owner's notice was not written");
    }
}

/// Whether the owner was told of a lock that is not known to be over.
pub(super) fn told(core: &crate::Core) -> bool {
    theseus_store::blocking(|| core.store.get_meta::<bool>(TOLD).ok().flatten().is_some())
}

/// Every part of the key is unlocked: a lock that comes later is told afresh.
pub(super) fn over(core: &crate::Core) {
    if told(core) {
        if let Some(Err(e)) =
            theseus_store::blocking(|| core.unless_closed(|| core.store.delete_meta(TOLD)))
        {
            tracing::warn!(error = %format!("{e:#}"), "signing: the mark of what was told stays");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600_000;

    fn job(stage: Stage, from: u64) -> Before {
        Before {
            proc: theseus_kernel::tree::Proc { pid: 1, start: 1 },
            job: format!("act_{from}"),
            stage,
            at_ms: theseus_protocol::now_unix_ms() - from * HOUR,
            limit_ms: Some(theseus_protocol::now_unix_ms() - from * HOUR + HOUR),
            cgroup: None,
        }
    }

    /// Each job that is left alone is told by its own reason, in the row and to the owner: never that a program was
    /// left by a command nothing shows to have ended, or that one was not stopped which nobody asked.
    #[test]
    fn a_job_left_alone_is_told_by_its_own_reason() {
        for (why, says, row) in [
            (
                Alone::Unproven,
                "no record of how its command ended",
                "no record says how",
            ),
            (Alone::Unmarked, "Its command ended, but", "do not agree"),
            (
                Alone::NoLimit,
                "can't read when its time is up",
                "limit could not be read",
            ),
            (
                Alone::Unasked,
                "tried to ask it to end, and could not",
                "could not be sent",
            ),
            (
                Alone::View,
                "the key agent your own programs use",
                "operator's own view",
            ),
            (
                Alone::Deaf,
                "An older version started it",
                "stops nothing when asked",
            ),
            (
                Alone::Asked,
                "asked it to end, and it has not",
                "was asked to stop",
            ),
            (Alone::Unread, "never seen to end", "not seen to end"),
        ] {
            let held = Why::Jobs(vec![job(Stage::Stays(why), 9)]);
            let t = held.words();
            assert_eq!(crate::owner_note::kind_of(&t), Some(Kind::Action), "{t}");
            assert_eq!(crate::owner_note::jargon(&t), None, "{t}");
            assert!(t.contains(says), "{t}");
            assert!(held.row().contains(row), "{}", held.row());
            assert_eq!(
                t.contains("left behind"),
                matches!(
                    why,
                    Alone::View | Alone::Deaf | Alone::Asked | Alone::Unasked
                ),
                "{t}"
            );
            assert_eq!(
                t.contains("past its time"),
                !matches!(why, Alone::NoLimit | Alone::Unread),
                "{t}"
            );
        }
    }

    /// Every message has the shape of the owner's notes, says what holds the key and whether he must do
    /// anything, and keeps ids to its last line.
    #[test]
    fn the_owner_reads_what_holds_the_key_and_what_to_do() {
        for (why, kind, wants) in [
            (
                Why::Jobs(vec![job(Stage::Runs, 2)]),
                Kind::Fyi,
                "told again only if it needs you",
            ),
            (
                Why::Jobs(vec![job(Stage::Left, 0)]),
                Kind::Fyi,
                "its time is up at",
            ),
            (
                Why::Jobs(vec![job(Stage::Lost, 0)]),
                Kind::Fyi,
                "can't tell whether something of a job",
            ),
            // One that needs somebody decides, whatever else holds it.
            (
                Why::Jobs(vec![
                    job(Stage::Runs, 0),
                    job(Stage::Stays(Alone::View), 9),
                    job(Stage::Left, 0),
                ]),
                Kind::Action,
                "still running past its time",
            ),
            (
                Why::Refused("the agent did not answer: gone".into()),
                Kind::Action,
                "Ask Theseus",
            ),
        ] {
            let t = why.words();
            assert!(crate::owner_note::is_headed(&t), "{t}");
            assert_eq!(crate::owner_note::kind_of(&t), Some(kind), "{t}");
            assert_eq!(crate::owner_note::jargon(&t), None, "{t}");
            assert!(t.contains(wants), "{t}");
            // A job with no report may have ended: its wrapper is there, and no more is known.
            assert!(
                !t.contains("is still running.")
                    || !matches!(&why, Why::Jobs(j) if j[0].stage == Stage::Runs && j.len() == 1),
                "{t}"
            );
            assert_eq!(why.needs_somebody(), kind == Kind::Action, "{t}");
        }
    }
}

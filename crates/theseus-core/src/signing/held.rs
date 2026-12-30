//! What keeps the signing key locked, said: in the `signing.preset` row, and once to the owner when a
//! signature needed the key and the daemon could not unlock it. On 2026-12-29 every signature failed for two
//! hours, and the reason stood only in a row nothing printed.
//!
//! Told once while it lasts (`TOLD`, a META mark, so a restart does not tell it again): it is over when the
//! key is next unlocked, by the daemon or by hand. Told a second time only when what was going to pass
//! by itself now needs somebody. A preset that fails at the daemon's start tells nobody: the key may be
//! unlocked still, and the first signature that finds it locked says so.
//!
//! No passphrase, key material or command line is in it: a job is named by its id and when it started.

use serde_json::json;

use super::before::{Before, Stage};
use crate::owner_note::{day, detailed, note, Kind};
use crate::wake::local;

/// The META key that holds what the owner was told of the lock that lasts: whether it needed somebody.
const TOLD: &str = "signing:locked_told";

/// Why the key was not unlocked.
#[derive(Debug)]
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
                    Stage::Runs => "its command runs",
                    Stage::Left => "ended, a program it left runs within the limit",
                    Stage::Over | Stage::Stays => "ended, a program it left was not stopped",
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
                .any(|b| matches!(b.stage, Stage::Stays | Stage::Over)),
        }
    }

    /// The owner's message.
    fn words(&self) -> String {
        let title = "Commits can't be signed: the signing key is locked";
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
                    Stage::Stays | Stage::Over => 2,
                    Stage::Runs => 1,
                    Stage::Left => 0,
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
                format!("{safe}, and a job started at {since} is still running."),
                "Nothing to do: the first commit after that job ends tries again. Stop the job to have it sooner.".to_string(),
            ),
            Stage::Left => (
                Kind::Fyi,
                format!("{safe}, and a program that a job of {since} left behind is still running."),
                format!(
                    "Nothing to do: its time is up at {}, and the first commit after that tries the key again.",
                    first.limit_ms.map_or("the job's limit".into(), at)
                ),
            ),
            Stage::Over | Stage::Stays => (
                Kind::Action,
                format!("{safe}, and a program that a job of {since} left behind is still running past its time."),
                "Ask Theseus what that program is, and to end it if nothing needs it: the next commit then tries the key again.".to_string(),
            ),
        };
        let said = note(kind, title, &what, &then);
        let ids: Vec<&str> = jobs.iter().map(|b| b.job.as_str()).collect();
        detailed(&said, &[&ids.join(", ")])
    }
}

/// A signature found the key locked and it stays so: the owner is told, once while it lasts.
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

/// Every part of the key is unlocked: a lock that comes later is told afresh. Called with the preset's lock
/// held, as [`tell`] is, so neither undoes the other.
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
                "Nothing to do",
            ),
            (
                Why::Jobs(vec![job(Stage::Left, 0)]),
                Kind::Fyi,
                "its time is up at",
            ),
            // One that needs somebody decides, whatever else holds it.
            (
                Why::Jobs(vec![
                    job(Stage::Runs, 0),
                    job(Stage::Stays, 9),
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
            assert_eq!(why.needs_somebody(), kind == Kind::Action, "{t}");
        }
    }
}

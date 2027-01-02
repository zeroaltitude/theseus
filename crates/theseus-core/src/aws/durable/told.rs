//! What the owner is told of the copy, by the ordinary way of a notice: that his newest settings cannot go into it, and
//! that the whole of it stands still. Each once while it lasts, a restart included (a META mark, in the notice's own
//! frame). The heartbeat looks, a minute apart, at the tender's line as health has it, so a tender that waits for its
//! key, stopped, or never began is seen like one that AWS refuses. A notice that still waits to be sent when it is over
//! is taken back.

use std::time::{Duration, Instant};

use serde_json::json;
use theseus_protocol::AwsDurabilityStatus;
use theseus_store::{kinds, NewRecord};

use crate::owner_note::{detailed, note, Kind};

/// How long the copy stands still before he is told.
const LONG: Duration = Duration::from_secs(3600);
/// The most one look counts: between two that lie further apart the machine slept.
const LOOK: Duration = Duration::from_secs(120);
/// The marks: since when (Unix ms), and the notice's post.
const STAYS: &str = "aws.settings_stay";
const BEHIND: &str = "aws.backup_behind";

/// What the looks found, in memory: after a start the hour begins anew.
#[derive(Default)]
pub struct Looks {
    last: Option<Instant>,
    shipped: Option<u64>,
    /// Since when it stands still, and how long of it Theseus looked on.
    behind: Option<(u64, Duration)>,
    /// The pass whose settings stayed first.
    stays: Option<u64>,
    passes: u64,
}

impl Looks {
    /// Whether the settings stay after another pass too, and since when the copy stands still for too long.
    fn see(&mut self, t: &super::super::Tended, now: Instant, now_ms: u64) -> (bool, Option<u64>) {
        let Some(s) = &t.durability else {
            return (false, None);
        };
        let moved = self.shipped != s.last_shipped_unix_ms;
        // A long pass is on its way, and a log that never rests too. Passes that end soon, each refused at some point,
        // are not, whatever went before it.
        let good = match s.state.as_str() {
            "caught_up" => true,
            "shipping" => moved && s.error.is_none() && self.passes == t.passes,
            "waiting" => moved,
            _ => false,
        };
        let step = self.last.map_or(Duration::ZERO, |l| (now - l).min(LOOK));
        let (since, looked) = self
            .behind
            .map_or((now_ms, Duration::ZERO), |(t, d)| (t, d + step));
        self.behind = (!good).then_some((since, looked));
        let stays = super::settings::stay(&s.settings_left_out).is_some();
        self.stays = stays.then(|| self.stays.unwrap_or(t.passes));
        let twice = self.stays.is_some_and(|first| first != t.passes);
        (self.last, self.shipped, self.passes) = (Some(now), s.last_shipped_unix_ms, t.passes);
        // One that has stopped for good gets no better by waiting.
        let long = looked >= LONG || s.state == "stopped";
        (twice, (!good && long).then_some(since))
    }
}

pub(crate) fn stay_text(line: &str) -> String {
    note(
        Kind::Action,
        "Your newest settings are not in the backup",
        &format!("{line}."),
        "If this machine were lost now, they would not come back as they are. Put that right in the file, and they go \
         within a minute; a key belongs in your vault. You hear of this once, until they are in again.",
    )
}

/// `2027-01-01 22:10`, in the daemon's zone.
fn when(ms: u64) -> String {
    let l = crate::wake::local(ms);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        l.year, l.month, l.day, l.hour, l.minute
    )
}

pub(crate) fn behind_text(since: u64, state: &str, error: &str) -> String {
    let has = |w: &[&str]| w.iter().any(|w| error.contains(w));
    let why = if has(&["HTTP 403", "HTTP 401", "HTTP 400"]) {
        "AWS refuses it: Theseus's key or role there is no longer good, or may not write to the backup."
    } else if has(&["HTTP 404"]) {
        "The place for it in your AWS account is not there any more."
    } else if has(&["not sent", "outcome unknown", "HTTP 5"]) {
        "AWS cannot be reached from this machine, or does not answer."
    } else if has(&["check", "secret"]) {
        "Theseus's key for AWS could not be read or checked."
    } else {
        "Something on this machine or at AWS is in the way."
    };
    let then = match state {
        "stopped" => "It does not go on by itself: it tries again when Theseus is started anew.",
        _ => "Theseus goes on trying, and tells you when it runs again.",
    };
    let title = format!("The backup has stood still since {}", when(since));
    let body = format!("What is new since then is on this machine alone. {then}");
    detailed(&note(Kind::Alert, &title, why, &body), &[error])
}

pub(crate) fn again_text(since: u64) -> String {
    let had = format!(
        "It had stood still since {}. It has caught up.",
        when(since)
    );
    note(Kind::Fyi, "The backup runs again", &had, "")
}

impl crate::Core {
    /// The heartbeat's look at the copy.
    pub(crate) fn watch_backup(&self, now: Instant, now_ms: u64) {
        let accounts = self.tools.aws.iter().flat_map(|a| a.accounts());
        let Some(account) = accounts.into_iter().find(|a| a.cfg.durability) else {
            return;
        };
        let (s, (twice, behind)) = {
            let mut t = account.tended.lock().unwrap();
            let mut looks = std::mem::take(&mut t.looks);
            let seen = looks.see(&t, now, now_ms);
            t.looks = looks;
            let Some(s) = t.durability.clone() else {
                return;
            };
            (s, seen)
        };
        let told = |k| self.store.get_meta::<(u64, String)>(k).ok().flatten();
        let whole = s.state == "caught_up";
        match (super::settings::stay(&s.settings_left_out), told(STAYS)) {
            (Some(line), None) if twice => self.backup_told(STAYS, now_ms, &stay_text(line)),
            (None, Some((_, post))) if whole && s.settings_unix_ms.is_some() => {
                self.backup_over(STAYS, &post, None);
            }
            _ => {}
        }
        match (behind, told(BEHIND)) {
            (Some(since), None) => {
                let error = s.error.as_deref().unwrap_or("no reason given");
                self.backup_told(BEHIND, since, &behind_text(since, &s.state, error));
            }
            (None, Some((since, post))) if whole => {
                self.backup_over(BEHIND, &post, Some(&again_text(since)));
            }
            _ => {}
        }
    }

    /// He is told, and the mark that he was, in one frame.
    fn backup_told(&self, key: &str, since: u64, text: &str) {
        self.backup_frame(Some(text), |post| {
            let post = post.map(|a| a.correlation_id.as_str());
            NewRecord::json(kinds::META, Some(key), &(since, post.unwrap_or_default()))
        });
    }

    /// It is over: the mark goes, and he hears `text` where he had heard of it.
    fn backup_over(&self, key: &str, post: &str, text: Option<&str>) {
        let back = self.unless_closed(|| self.outbox.take_back(post));
        let back = back.is_none_or(|b| b.unwrap_or_default());
        self.backup_frame(text.filter(|_| !back), |_| Ok(NewRecord::delete_meta(key)));
    }

    fn backup_frame(
        &self,
        text: Option<&str>,
        mark: impl FnOnce(Option<&theseus_kernel::Action>) -> anyhow::Result<NewRecord>,
    ) {
        let written = self.unless_closed(|| -> anyhow::Result<()> {
            let (mut frame, mut post) = (Vec::new(), None);
            if let Some(text) = text {
                let text = self.tools.scrubber.scrub(text).0;
                let (a, records) = self
                    .outbox
                    .stage_to_operator(None, json!({"kind": "notice", "text": text}))?;
                frame.extend(records);
                post = Some(a);
            }
            frame.push(mark(post.as_ref())?);
            self.store.append(&frame)?;
            post.iter().for_each(|a| self.outbox.posted(a));
            Ok(())
        });
        if let Some(Err(e)) = written {
            tracing::warn!(error = %format!("{e:#}"), "durability: the owner's notice was not written");
        }
    }
}

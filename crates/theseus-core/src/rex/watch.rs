//! The watch (issue 83, line 1): for each server `[rex.servers]` names with `watch` (the default),
//! the daemon follows `rex events --all --json` and tells the owner, once, in his DM (where his
//! approvals go: `Outbox::to_operator`), when a program in a pane reports that it is blocked (a
//! permission, a question, a sign-in), with the pane's label and the program's own one-line
//! message; and once more when it clears. With no server named, nothing is started.
//!
//! - **Once, by pane.** What was told is kept by server in META (`rex.told.<server>`), written in the
//!   frame of each notice itself (the state once that notice is made), so a failed write leaves
//!   neither and a restart tells nothing twice and drops nothing. A report seen again (the same
//!   record, the listing at a reconnect) is not told again, and a pane whose programs keep several
//!   records is told blocked once and cleared once, when the last of them goes.
//! - **What is blocked now** comes from one Lua listing (`SNAPSHOT_LUA`) at every connect: a pane
//!   blocked before the daemon started is told, and one that cleared while it was down is told
//!   cleared. The listing also gives each pane's label, which a notice names beside its id.
//! - **A server that goes away** (stopped, restarted, not started yet) ends `rex events`; the watch
//!   starts it again after a pause that doubles to [`MAX_PAUSE`], so an absent server costs one
//!   short `rex` call a minute. `--autostart=false`: the watch never starts a server.
//! - **Outside text.** A program's message is its own words: shown as one line, scrubbed of every
//!   secret Theseus knows, cut at [`MSG_CHARS`], and quoted. No pane's screen is read.

use std::collections::BTreeMap;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_store::{kinds, NewRecord};
use tokio::io::AsyncBufReadExt;

use super::events::{self, Record, Seen};
use super::{one_line, Named, Rex, Snapshot};

/// The longest a program's message is shown.
pub const MSG_CHARS: usize = 200;

/// The first pause before `rex events` is started again, and the longest.
pub const FIRST_PAUSE: Duration = Duration::from_secs(2);
pub const MAX_PAUSE: Duration = Duration::from_secs(60);

/// Where what was told is kept: this, then the server's name.
pub const TOLD_KEY: &str = "rex.told.";

/// A blocked report the owner was told of, and not yet told cleared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub session: String,
    pub block: String,
    pub id: String,
    /// The report's time, as Rex gave it.
    pub at: String,
}

/// Why a blocked pane is no longer blocked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// Its program reported another state.
    Reported(String),
    /// Its program cleared its report.
    Cleared,
    /// Its program ended.
    Ended,
    /// The pane closed.
    Closed,
    /// The session ended.
    SessionEnded,
    /// A listing at a reconnect found it no longer blocked.
    NotNow,
}

impl Why {
    pub fn words(&self) -> String {
        match self {
            Why::Reported(s) => format!("its program now reports {}", one_line(s, 24)),
            Why::Cleared => "its program cleared its report".into(),
            Why::Ended => "its program ended".into(),
            Why::Closed => "the pane closed".into(),
            Why::SessionEnded => "its session ended".into(),
            Why::NotNow => "it was no longer blocked when Theseus looked again".into(),
        }
    }
}

/// What the watch tells the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Say {
    Blocked {
        session: String,
        block: String,
        record: Record,
    },
    Cleared {
        block: String,
        why: Why,
    },
}

/// One change of what is told: the notice it makes, if any, and what is told once it is made, which
/// is kept in the notice's own frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub say: Option<Say>,
    pub told: Vec<Told>,
}

/// What the owner was told of one server, by pane and record. A pane is told blocked once, however
/// many of its programs' records report blocked, and cleared once, when the last of them goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Watch {
    told: BTreeMap<(String, String), Told>,
}

impl Watch {
    /// The watch as META kept it.
    pub fn kept(told: Vec<Told>) -> Self {
        let told = told
            .into_iter()
            .map(|t| ((t.block.clone(), t.id.clone()), t))
            .collect();
        Self { told }
    }

    /// What is told now, to keep.
    pub fn told(&self) -> Vec<Told> {
        self.told.values().cloned().collect()
    }

    /// Whether one of the pane's reports is told.
    fn pane_told(&self, block: &str) -> bool {
        self.told.values().any(|t| t.block == block)
    }

    /// A blocked report: kept, and told when its pane had none told.
    fn add(&mut self, steps: &mut Vec<Step>, session: String, block: String, record: Record) {
        let key = (block.clone(), record.id.clone());
        if self.told.contains_key(&key) {
            return;
        }
        let first = !self.pane_told(&block);
        self.told.insert(
            key,
            Told {
                session: session.clone(),
                block: block.clone(),
                id: record.id.clone(),
                at: record.at.clone(),
            },
        );
        let say = first.then_some(Say::Blocked {
            session,
            block,
            record,
        });
        steps.push(Step {
            say,
            told: self.told(),
        });
    }

    /// The pane `block`'s reports `gone` picks, forgotten; told cleared when the pane has none left.
    fn drop_where(
        &mut self,
        steps: &mut Vec<Step>,
        block: &str,
        gone: impl Fn(&Told) -> bool,
        why: Why,
    ) {
        let before = self.told.len();
        self.told.retain(|_, t| !(t.block == block && gone(t)));
        if self.told.len() == before {
            return;
        }
        let say = (!self.pane_told(block)).then(|| Say::Cleared {
            block: block.to_string(),
            why,
        });
        steps.push(Step {
            say,
            told: self.told(),
        });
    }

    /// What one event changes.
    pub fn on(&mut self, seen: Seen) -> Vec<Step> {
        let mut steps = Vec::new();
        match seen {
            Seen::Status {
                session,
                block,
                record,
            } => match record.blocked() {
                true => self.add(&mut steps, session, block, record),
                false => {
                    let id = record.id.clone();
                    self.drop_where(
                        &mut steps,
                        &block,
                        |t| t.id == id,
                        Why::Reported(record.state),
                    );
                }
            },
            Seen::Removed { block, ids, reason } => {
                let why = match reason.as_str() {
                    "child_exited" => Why::Ended,
                    _ => Why::Cleared,
                };
                self.drop_where(&mut steps, &block, |t| ids.contains(&t.id), why);
            }
            Seen::BlockClosed { block } => {
                self.drop_where(&mut steps, &block, |_| true, Why::Closed)
            }
            Seen::SessionGone { session } => {
                let mut blocks: Vec<String> = self
                    .told
                    .values()
                    .filter(|t| t.session == session)
                    .map(|t| t.block.clone())
                    .collect();
                blocks.dedup();
                for b in blocks {
                    self.drop_where(&mut steps, &b, |_| true, Why::SessionEnded);
                }
            }
        }
        steps
    }

    /// What a listing of the server changes: a report blocked now that was not told is kept (its pane
    /// told when none of its reports was), then a report told that is not blocked now is forgotten
    /// (its pane told cleared when none is left).
    pub fn seed(&mut self, snap: &Snapshot) -> Vec<Step> {
        let mut now = BTreeMap::new();
        for (s, p) in snap.panes() {
            for r in p.status.iter().filter(|r| r.blocked()) {
                now.insert((p.id.clone(), r.id.clone()), (s.id.clone(), r.clone()));
            }
        }
        let mut steps = Vec::new();
        let stale: Vec<(String, String)> = self
            .told
            .keys()
            .filter(|k| !now.contains_key(*k))
            .cloned()
            .collect();
        // What is blocked now first, so a pane whose blocked record changed while the watch was away
        // is neither told cleared nor told again: it is still blocked.
        for ((block, _), (session, record)) in now {
            self.add(&mut steps, session, block, record);
        }
        for (block, id) in stale {
            self.drop_where(&mut steps, &block, |t| t.id == id, Why::NotNow);
        }
        steps
    }
}

/// What the owner reads: one line, his server's name first, the pane by its label and session
/// (when a listing has seen them) and its id, and for a blocked pane the program's own message,
/// already scrubbed, in quotes.
pub fn words(server: &str, say: &Say, named: Option<&Named>, msg: &str) -> String {
    let (block, what) = match say {
        Say::Blocked { block, record, .. } => {
            let kind = match record.kind.as_str() {
                "" => String::new(),
                k => format!(" ({})", one_line(k, 24)),
            };
            let app = match record.app.as_str() {
                "" => "its program".to_string(),
                a => one_line(a, 40),
            };
            let said = match one_line(msg, MSG_CHARS) {
                m if m.is_empty() => String::new(),
                m => format!(": \u{201c}{m}\u{201d}"),
            };
            (block, format!("is blocked{kind}; {app} says{said}"))
        }
        Say::Cleared { block, why } => (block, format!("is no longer blocked: {}", why.words())),
    };
    let pane = match named {
        Some(n) => format!(
            "the pane \u{201c}{}\u{201d} of \u{201c}{}\u{201d}",
            one_line(&n.pane, 60),
            one_line(&n.session, 60)
        ),
        None => "a pane".to_string(),
    };
    let mut line = format!("{pane} in Rex {what}.");
    if let Some(first) = line.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    if matches!(say, Say::Blocked { .. }) {
        line.push_str(
            " Answer it there, or tell Theseus what to answer: it asks you before it types.",
        );
    }
    crate::owner_note::detailed(&line, &[&format!("server {server}, pane {block}")])
}

impl crate::rpc::Core {
    /// Start a watch for each server `[rex.servers]` names with `watch`: none when it names none.
    pub fn rex_after_serving(self: &Arc<Self>) {
        for (name, s) in &self.cfg.rex.servers {
            if s.watch {
                tokio::spawn(run(Arc::downgrade(self), name.clone()));
            }
        }
    }

    /// Write `steps` of `server` in order: each notice in the frame that keeps what is told once it is
    /// made, and a change that tells nothing (a pane's second record) as that keep alone.
    fn rex_tell(&self, server: &str, steps: &[Step]) {
        for step in steps {
            let written = (|| -> anyhow::Result<()> {
                let key = format!("{TOLD_KEY}{server}");
                let keep = NewRecord::json(kinds::META, Some(&key), &step.told)?;
                let Some(say) = &step.say else {
                    self.store.append(&[keep])?;
                    return Ok(());
                };
                let (block, msg) = match say {
                    Say::Blocked { block, record, .. } => {
                        (block, self.tools.scrubber.scrub(&record.msg).0)
                    }
                    Say::Cleared { block, .. } => (block, String::new()),
                };
                let named = self.tools.rex.named(server, block);
                let text = self
                    .tools
                    .scrubber
                    .scrub(&words(server, say, named.as_ref(), &msg))
                    .0;
                let (post, mut frame) = self
                    .outbox
                    .stage_to_operator(None, json!({"kind": "notice", "text": text}))?;
                frame.push(keep);
                self.store.append(&frame)?;
                self.outbox.posted(&post);
                Ok(())
            })();
            if let Err(e) = written {
                tracing::warn!(server, error = %format!("{e:#}"), "rex: a pane's notice was not written");
            }
        }
    }
}

/// One server's watch, for as long as the daemon runs.
async fn run(core: Weak<crate::rpc::Core>, server: String) {
    let mut pause = FIRST_PAUSE;
    let mut w = {
        let Some(c) = core.upgrade() else { return };
        let kept: Vec<Told> = c
            .store
            .get_meta(&format!("{TOLD_KEY}{server}"))
            .ok()
            .flatten()
            .unwrap_or_default();
        Watch::kept(kept)
    };
    loop {
        let Some(rex) = core.upgrade().and_then(|c| c.tools.rex.rex(&server)) else {
            return;
        };
        let began = Instant::now();
        follow(&core, &rex, &mut w).await;
        if core.upgrade().is_none() {
            return;
        }
        // A connection that held a while starts again soon; one that keeps failing, slower.
        pause = match began.elapsed() > MAX_PAUSE {
            true => FIRST_PAUSE,
            false => (pause * 2).min(MAX_PAUSE),
        };
        tokio::time::sleep(pause).await;
    }
}

/// One connection: `rex events` started first, so nothing between the listing and the stream is
/// missed; then the listing; then each event as it comes, until the stream ends.
async fn follow(core: &Weak<crate::rpc::Core>, rex: &Rex, w: &mut Watch) {
    let args = ["events", "--all", "--json"].map(String::from);
    let mut cmd = rex.command(&args);
    cmd.stderr(std::process::Stdio::null());
    let Ok(mut child) = rex.start(cmd) else {
        tracing::warn!(server = %rex.name, "rex: the events stream did not start");
        return;
    };
    let Some(out) = child.stdout.take() else {
        return;
    };
    let mut lines = tokio::io::BufReader::new(out).lines();
    match rex.snapshot().await {
        Ok(snap) => {
            let Some(c) = core.upgrade() else { return };
            c.tools.rex.learn(&rex.name, &snap);
            let steps = w.seed(&snap);
            c.rex_tell(&rex.name, &steps);
        }
        Err(e) => {
            tracing::info!(server = %rex.name, error = %e, "rex: the server could not be listed");
            return;
        }
    }
    // A line longer than this is not an event the watch reads: the stream is read on.
    while let Ok(Some(line)) = lines.next_line().await {
        if line.len() > 64 * 1024 {
            continue;
        }
        let Some(seen) = events::parse(&line) else {
            continue;
        };
        let Some(c) = core.upgrade() else { return };
        // A newly blocked pane's names come from a fresh listing (its label may be new).
        if let Seen::Status { record, block, .. } = &seen {
            if record.blocked() && c.tools.rex.named(&rex.name, block).is_none() {
                if let Ok(snap) = rex.snapshot().await {
                    c.tools.rex.learn(&rex.name, &snap);
                }
            }
        }
        let steps = w.on(seen);
        c.rex_tell(&rex.name, &steps);
    }
    let _ = child.kill().await;
}

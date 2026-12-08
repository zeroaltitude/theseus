//! DEFCON (issue 87, slice 4; design note "Work hosts", §4): a Theseus-wide alert that **notifies only**. Levels 4
//! (normal), 3 (Watch), 2 (Guarded) and 1 (Locked); lower is worse, and nothing is locked, closed or switched by
//! any level. No new config key.
//!
//! - **Signals** (`signals.rs`, keel): deterministic code classifies ledger rows into hard and soft signals.
//! - **The floor and the moves** (`floor.rs`, keel): every rule that moves the displayed level.
//! - **The judge**, `defcon.v1` (`judge/defcon.rs`): reads the open signals as fixed words and numbers, and answers
//!   a level and a concern; no text. Asked on a new signal (at most once a minute), after an acknowledgement, and at
//!   start when a signal is open; never with nothing open.
//! - **Words** (`words.rs`): every word said, from fixed strings.
//! - **The tender** (`tend.rs`): reads new rows, applies the rules, writes `defcon.raised`, `defcon.read`,
//!   `defcon.decayed`, `defcon.acked` and `defcon.locked` (hash-chained like every row) with the META cache
//!   [`CACHE_KEY`] in the same frame, and DMs the owner once per worsening.
//! - **Nobody lowers the display but the owner** (his press on the card, `rpc/defcon.rs`) and the decay clock.
//!   There is no RPC that appends a row; the judge cannot write below the floor; its inputs are rows, not words.

pub mod floor;
pub mod signals;
mod tend;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_core;
pub mod words;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use theseus_protocol::defcon::{DefconMark, DefconSignalView, DefconStatus};

use signals::{Row, Signal};
use words::Reading;

pub use tend::{watched, DefconTender};

/// The META key of the cache: the fast answer for the footer, written in the frame of the row that moved it.
pub const CACHE_KEY: &str = "defcon.level";
/// The META key of the ledger walk's last good head.
pub const VERIFIED_KEY: &str = "defcon.verified";
/// How far back the signals are read (design §4.6: bounded to 30 days).
pub const WINDOW_MS: u64 = 30 * 24 * 3_600_000;
/// At most one judge call in this long.
pub const JUDGE_EVERY_MS: u64 = 60_000;

/// The cache, as META keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cache {
    pub level: u8,
    #[serde(default)]
    pub reading: Reading,
    #[serde(default)]
    pub concern: Option<String>,
    /// The newest step that closed the soft signals (a decay to 4, an acknowledgement to 4).
    #[serde(default)]
    pub last_clear_ms: u64,
    /// The newest decay or acknowledgement step: the decay clock counts from it, or from the newest signal.
    #[serde(default)]
    pub last_step_ms: u64,
    #[serde(default)]
    pub at_ms: u64,
    /// The open hard signals, so one older than the window still holds the floor after a restart: a hard signal
    /// holds until the owner acknowledges it, however long that is.
    #[serde(default)]
    pub hard: Vec<KeptSignal>,
}

/// An open hard signal as the cache keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptSignal {
    pub id: String,
    pub kind: String,
    pub at_ms: u64,
    pub row: String,
}

/// What the footer and the context block read: the level at the moment, with its words. Cheap to clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub mark: DefconMark,
    /// The context block's text (`words::block`).
    pub block: String,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            mark: DefconMark {
                level: floor::NORMAL,
                hard: 0,
                soft: 0,
            },
            block: words::NORMAL_LINE.into(),
        }
    }
}

/// DEFCON's state: the rows in the window, the signals they raise, what was acknowledged, and the level.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub level: u8,
    pub reading: Reading,
    pub concern: Option<String>,
    /// The classifier's rows in the window, in ledger order.
    pub rows: Vec<Row>,
    pub signals: Vec<Signal>,
    /// The ids of acknowledged hard signals.
    pub acked: HashSet<String>,
    pub last_clear_ms: u64,
    pub last_step_ms: u64,
    /// The newest ledger position read.
    pub cursor: u64,
    /// Why the level could not be computed, when it could not.
    pub problem: Option<String>,
    /// Open hard signals the cache kept: each still holds once its row has left the window.
    pub kept: Vec<Signal>,
}

impl State {
    /// A state from the cache alone, before anything is read: the cache's level, or normal.
    pub fn from_cache(c: Option<&Cache>) -> Self {
        let mut s = Self {
            level: floor::NORMAL,
            ..Self::default()
        };
        if let Some(c) = c {
            s.level = theseus_protocol::defcon::shown(c.level);
            s.reading = c.reading;
            s.concern.clone_from(&c.concern);
            s.last_clear_ms = c.last_clear_ms;
            s.last_step_ms = c.last_step_ms;
            s.kept = c.hard.iter().filter_map(kept_signal).collect();
            s.signals.clone_from(&s.kept);
        }
        s
    }

    /// The cache for this state.
    pub fn cache(&self, now: u64) -> Cache {
        Cache {
            level: self.level,
            reading: self.reading,
            concern: self.concern.clone(),
            last_clear_ms: self.last_clear_ms,
            last_step_ms: self.last_step_ms,
            at_ms: now,
            hard: self
                .open()
                .iter()
                .filter(|x| x.hard)
                .map(|x| KeptSignal {
                    id: x.id.clone(),
                    kind: x.kind.into(),
                    at_ms: x.at_ms,
                    row: x.row.clone(),
                })
                .collect(),
        }
    }

    /// Take the rows (ledger order, already filtered to the classifier's kinds), dropping what is older than the
    /// window, and classify again.
    pub fn take(&mut self, rows: Vec<Row>, now: u64) {
        // The open hard signals now are kept, so a row leaving the window never drops one.
        let held: Vec<Signal> = self
            .open()
            .into_iter()
            .filter(|x| x.hard)
            .cloned()
            .collect();
        for h in held {
            if !self.kept.iter().any(|k| k.id == h.id) {
                self.kept.push(h);
            }
        }
        for r in rows {
            self.cursor = self.cursor.max(r.position);
            self.rows.push(r);
        }
        let since = now.saturating_sub(WINDOW_MS);
        self.rows.retain(|r| r.at_ms >= since);
        self.signals = signals::classify(&self.rows);
        // A kept hard signal whose row has left the window still holds, until it is acknowledged.
        for k in &self.kept {
            if !self.acked.contains(&k.id) && !self.signals.iter().any(|x| x.id == k.id) {
                self.signals.push(k.clone());
            }
        }
        self.signals.sort_by_key(|x| x.at_ms);
    }

    /// The open signals: hard ones not acknowledged, and soft ones since the last step that closed them.
    pub fn open(&self) -> Vec<&Signal> {
        self.signals
            .iter()
            .filter(|s| {
                if s.hard {
                    !self.acked.contains(&s.id)
                } else {
                    s.at_ms > self.last_clear_ms
                }
            })
            .collect()
    }

    /// The floor the open signals set.
    pub fn floor(&self) -> u8 {
        floor::floor(self.open())
    }

    pub fn counts(&self) -> (usize, usize) {
        let open = self.open();
        let hard = open.iter().filter(|s| s.hard).count();
        (hard, open.len() - hard)
    }

    /// Time since the newest signal of any kind or the last step, whichever is later.
    pub fn quiet_ms(&self, now: u64) -> u64 {
        let newest = self.signals.iter().map(|s| s.at_ms).max().unwrap_or(0);
        now.saturating_sub(newest.max(self.last_step_ms))
    }

    /// The footer's item and the context block's text.
    pub fn snapshot(&self) -> Snapshot {
        let open = self.open();
        let (hard, soft) = self.counts();
        let meaning = words::meaning(self.level, self.reading, self.concern.as_deref(), &open);
        let risks = words::risks(&open);
        Snapshot {
            mark: DefconMark {
                level: self.level,
                hard: hard as u32,
                soft: soft as u32,
            },
            block: words::block(self.level, &meaning, &risks, hard, soft),
        }
    }

    /// `defcon.status`'s answer, without its history.
    pub fn status(&self) -> DefconStatus {
        let open = self.open();
        let (hard, soft) = self.counts();
        DefconStatus {
            level: self.level,
            name: theseus_protocol::defcon::name(self.level).into(),
            floor: floor::floor(open.iter().copied()),
            meaning: words::meaning(self.level, self.reading, self.concern.as_deref(), &open),
            risks: words::risks(&open),
            reading: self.reading.words().into(),
            hard: hard as u32,
            soft: soft as u32,
            open: open.iter().map(|s| view(s)).collect(),
            history: vec![],
            problem: self.problem.clone(),
        }
    }
}

/// A kept hard signal, back as a signal: only a hard kind the judge's closed set knows.
fn kept_signal(k: &KeptSignal) -> Option<Signal> {
    let (word, hard, _) = theseus_judge::builders::defcon::KINDS
        .iter()
        .find(|(w, _, _)| *w == k.kind)?;
    hard.then(|| Signal {
        id: k.id.clone(),
        kind: word,
        hard: true,
        at_ms: k.at_ms,
        row: k.row.clone(),
        session_id: None,
        host: None,
        labels: vec![],
        rows: 1,
    })
}

/// A signal as `defcon.status` lists it.
pub fn view(s: &Signal) -> DefconSignalView {
    DefconSignalView {
        id: s.id.clone(),
        kind: s.kind.into(),
        hard: s.hard,
        at_ms: s.at_ms,
        row: s.row.clone(),
        session_id: s.session_id.clone(),
        what: words::what(s.kind).into(),
    }
}

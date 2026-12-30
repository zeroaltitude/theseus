//! The judge's day budget (design §2.6): what Jev's judgments may spend in a
//! local day, `[judge] limit_usd_per_day`, apart from any session's.
//!
//! The budget is held in blocks: a judgment's reservation draws from the
//! block in memory, and a new block ($0.01) is written to the store before
//! any judgment spends past the last one. What the judgments settle rides
//! in the sink's frames, beside their rows (the same META record,
//! `judge.budget`), and so does the next block once the current one is
//! half spent ([`DayBudget::ahead`], theseus-xkbs), so a judgment seldom
//! needs a frame of its own. So after a crash,
//! today's reserved blocks past what was settled are booked as spent at the
//! next judgment, never before serving: conservative, and never more than
//! two blocks' rest (a block's, before blocks were written ahead).
//!
//! Past the limit a judgment is still made, and the owner is told at the limit
//! and at each multiple of it. One that would pass the day's stop
//! ([`crate::rule_notice::stops_at`]: `[kernel] spend_limit_hard_multiple`
//! times the limit, 0 none) is skipped and counted, never
//! queued, and the first such skip of a day writes one `judge.paused` row.
//! A limit of 0 judges nothing.
//!
//! What the owner was told (the highest multiple, the stop) is marked in this
//! record in the frame of his post, so a restart tells nothing twice. A mark
//! whose frame is not written yet is a claim in memory ([`DayBudget::told`],
//! [`DayBudget::untold`]): no other frame of the record holds it.
//!
//! The next local day starts afresh, and the account never goes back to an
//! earlier one: a caller that read the date before midnight and asks after it
//! is counted on the account's day, as is what a call begun before it cost.
//!
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use theseus_judge::price::Micros;
use theseus_store::{kinds, NewRecord};

use crate::fact::judge::{JudgeBlockBooked, JudgeOverLine, JudgePaused, JudgeResumed};
use crate::fact::Rec;
use crate::store::Store;

/// The META record that holds today's blocks and settled spend.
pub const META_KEY: &str = "judge.budget";

/// One block: $0.01.
pub const BLOCK_MICROS: Micros = 10_000;

/// What the store keeps of the day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub day: String,
    /// Every block reserved today.
    pub reserved_micros: Micros,
    /// What today's judgments settled (and any rest booked after a crash).
    pub spent_micros: Micros,
    /// The highest multiple of the limit told today, and the limit it counts:
    /// a restart does not tell it again. Absent (0) in an older build's record.
    #[serde(default)]
    pub told: u64,
    #[serde(default)]
    pub told_of_micros: Micros,
    /// The stop whose pause was told today; none in an older build's record.
    #[serde(default)]
    pub stopped_of_micros: Option<Micros>,
}

/// What of a day the owner was told, once its frame is written.
#[derive(Debug, Clone, Copy, Default)]
struct Heard {
    told: u64,
    told_of: Micros,
    stopped_of: Option<Micros>,
}

impl Heard {
    fn of(s: &Stored) -> Self {
        Self {
            told: s.told,
            told_of: s.told_of_micros,
            stopped_of: s.stopped_of_micros,
        }
    }

    /// With what `said` tells, too.
    fn and(mut self, said: &[Said]) -> Self {
        for s in said {
            match s {
                Said::OverLine { line, multiple, .. }
                    if self.told_of != *line || *multiple > self.told =>
                {
                    (self.told, self.told_of) = (*multiple, *line);
                }
                Said::Paused { limit, .. } => self.stopped_of = Some(*limit),
                _ => {}
            }
        }
        self
    }
}

#[derive(Debug, Default)]
struct Day {
    /// Read from the store at the first judgment of this process.
    loaded: bool,
    /// The marks in it are the claimed ones; `heard` has the written.
    stored: Stored,
    heard: Heard,
    /// Reserved by judgments in flight.
    in_flight: Micros,
    /// The day's pause said: nothing more is asked today.
    paused_said: bool,
    calls: u64,
    failed: u64,
    skipped: u64,
}

/// A reservation's answer, with the records to write in one frame before
/// anything is sent: a new block, a crash's booked rest, the day's first
/// `judge.paused` row.
#[derive(Debug)]
pub enum Reserve {
    Granted(Vec<NewRecord>, Vec<Said>),
    /// The day's limit is reached: the judgment is skipped, never queued.
    Paused(Vec<NewRecord>, Vec<Said>),
}

/// A fact a reservation's records hold, said once their frame is written
/// (23b: their sentences).
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    Paused {
        day: String,
        limit: Micros,
        spent: Micros,
        needed: Micros,
    },
    Booked {
        day: String,
        reserved: Micros,
        settled: Micros,
    },
    Resumed {
        day: String,
        paused_day: String,
    },
    /// The day reached its limit or a further multiple of it, and judges on.
    OverLine {
        day: String,
        line: Micros,
        multiple: u64,
        /// The highest multiple claimed before it: one step may pass several.
        was: u64,
        /// Where the day stops; `u64::MAX` never.
        stop: Micros,
        spent: Micros,
        /// With what is set aside for the judgments under way, this one's too.
        held: Micros,
    },
}

impl Said {
    /// Its sentences: its row rode in the reservation's frame.
    pub fn announce(&self, rec: &Rec<'_>) {
        match self {
            Said::Paused {
                day,
                limit,
                spent,
                needed,
            } => rec.announce(&JudgePaused {
                day,
                limit_micros: *limit,
                spent_micros: *spent,
                needed_micros: *needed,
            }),
            Said::Booked {
                day,
                reserved,
                settled,
            } => rec.announce(&JudgeBlockBooked {
                day,
                reserved_micros: *reserved,
                settled_micros: *settled,
            }),
            Said::Resumed { day, paused_day } => rec.announce(&JudgeResumed { day, paused_day }),
            Said::OverLine {
                day,
                line,
                multiple,
                was,
                stop,
                spent,
                ..
            } => rec.announce(&JudgeOverLine {
                day,
                line_micros: *line,
                multiple: *multiple,
                was: *was,
                stop_micros: *stop,
                spent_micros: *spent,
            }),
        }
    }
}

pub struct DayBudget {
    limit: Micros,
    /// `[kernel] spend_limit_hard_multiple`: how many times the limit stops
    /// the day, 0 never.
    times: u64,
    day: Mutex<Day>,
    /// The daemon's day ceiling (theseus-kp20), above this budget: a
    /// judgment holds on it as it reserves here, and is skipped when it
    /// refuses; what the judgment settles is spent there too. The hook says
    /// a refusal (outside this budget's lock).
    ceiling: std::sync::OnceLock<(std::sync::Arc<theseus_kernel::DayCeiling>, CeilingHook)>,
}

/// What the core does with a judgment the day ceiling refused.
pub type CeilingHook = Box<dyn Fn(&theseus_kernel::Reached) + Send + Sync>;

/// The judge's key on the day ceiling: it holds and settles by amount.
const CEILING_KEY: &str = "judge";

/// Today's counts, for health.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Today {
    pub day: String,
    pub spent_micros: Micros,
    pub calls: u64,
    pub failed: u64,
    pub skipped: u64,
    pub paused: bool,
}

impl DayBudget {
    pub fn new(limit_usd: f64, times: u64) -> Self {
        Self {
            limit: theseus_judge::price::usd_to_micros(limit_usd),
            times,
            day: Mutex::default(),
            ceiling: std::sync::OnceLock::new(),
        }
    }

    /// Hold every judgment on the daemon's day ceiling, too (once).
    pub fn set_ceiling(
        &self,
        ceiling: std::sync::Arc<theseus_kernel::DayCeiling>,
        hook: CeilingHook,
    ) {
        let _ = self.ceiling.set((ceiling, hook));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Day> {
        self.day.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn limit_micros(&self) -> Micros {
        self.limit
    }

    /// Where the day stops; `u64::MAX` never.
    pub fn hard_cap(&self) -> Micros {
        crate::rule_notice::stops_at(self.limit, self.times)
    }

    /// Which multiple of the limit the day is at with `after` held: 1 at the
    /// limit, 2 at twice it, and so on (0 under it).
    fn multiple(&self, after: Micros) -> u64 {
        match self.limit {
            0 => 0,
            c => after / c,
        }
    }

    /// The highest multiple of this limit claimed on the day of `s`.
    fn claimed(&self, s: &Stored) -> u64 {
        match s.told_of_micros == self.limit {
            true => s.told,
            false => 0,
        }
    }

    /// The highest multiple of `line` the owner was told on `day`, in a frame
    /// that is written.
    pub fn heard(&self, day: &str, line: Micros) -> u64 {
        let d = self.lock();
        match d.stored.day == day && d.heard.told_of == line {
            true => d.heard.told,
            false => 0,
        }
    }

    /// The frame that told `said` is written.
    pub fn told(&self, said: &[Said]) {
        let mut d = self.lock();
        let today = of_day(said, &d.stored.day);
        d.heard = d.heard.and(&today);
    }

    /// The frame that told `said` was not written: what it claimed is still to
    /// be told.
    pub fn untold(&self, said: &[Said]) {
        let mut d = self.lock();
        for s in of_day(said, &d.stored.day) {
            match s {
                Said::OverLine { multiple, .. } if multiple == d.stored.told => {
                    d.stored.told = match d.heard.told_of == d.stored.told_of_micros {
                        true => d.heard.told,
                        false => 0,
                    };
                }
                Said::Paused { .. } => {
                    d.paused_said = false;
                    d.stored.stopped_of_micros = d.heard.stopped_of;
                }
                _ => {}
            }
        }
    }

    /// Whether a reservation of `need` now would ask for a frame: the
    /// first of this process (it may book a crash's rest), a new day's, a
    /// new block's, or the day's first pause (theseus-xkbs). A read of
    /// memory, never the store's.
    pub fn needs_frame(&self, today: &str, need: Micros) -> bool {
        let d = self.lock();
        if !d.loaded || d.stored.day.as_str() < today {
            return true;
        }
        let held = d.stored.spent_micros + d.in_flight;
        if held + need > self.hard_cap() {
            return !d.paused_said;
        }
        if self.multiple(held + need) > self.claimed(&d.stored) {
            return true;
        }
        held + need > d.stored.reserved_micros
    }

    /// The next block, raised in memory for the sink's frame to write with
    /// the record (theseus-xkbs): once less than half of the current block
    /// is left, and while the day's limit allows. The caller writes the
    /// record before any reservation can read the raise (the service's
    /// `blocks` lock). A crash then books up to two blocks' rest.
    pub fn ahead(&self, today: &str) {
        let mut d = self.lock();
        if !d.loaded || d.stored.day.as_str() < today || d.paused_said {
            return;
        }
        let held = d.stored.spent_micros + d.in_flight;
        let left = d.stored.reserved_micros.saturating_sub(held);
        if left * 2 < BLOCK_MICROS && d.stored.reserved_micros < self.limit {
            d.stored.reserved_micros = (d.stored.reserved_micros + BLOCK_MICROS).min(self.limit);
        }
    }

    /// Reserve `need` for a judgment of `today`, or of the account's day where
    /// that is later. Reads the store once per process, at its first use (never
    /// before serving).
    pub fn reserve(&self, store: &Store, today: &str, need: Micros) -> Reserve {
        let mut d = self.lock();
        let mut out = Vec::new();
        let mut said = Vec::new();
        if !d.loaded {
            d.loaded = true;
            if let Ok(Some(s)) = store.get_meta::<Stored>(META_KEY) {
                if s.day.as_str() >= today && s.reserved_micros > s.spent_micros {
                    if let Ok(r) = crate::fact::row(
                        &JudgeBlockBooked {
                            day: &s.day,
                            reserved_micros: s.reserved_micros,
                            settled_micros: s.spent_micros,
                        },
                        None,
                        None,
                    ) {
                        out.push(r);
                        said.push(Said::Booked {
                            day: s.day.clone(),
                            reserved: s.reserved_micros,
                            settled: s.spent_micros,
                        });
                    }
                    d.stored = Stored {
                        spent_micros: s.reserved_micros,
                        ..s
                    };
                } else if s.day.as_str() >= today {
                    d.stored = s;
                }
                d.heard = Heard::of(&d.stored);
                // The day's pause was told by the process before this one.
                d.paused_said = d.stored.stopped_of_micros == Some(self.hard_cap());
            }
        }
        // Never back to an earlier day: that would forget what this one spent.
        if d.stored.day.as_str() < today {
            // The first judgment of a new day after a paused one (23b).
            if d.paused_said && !d.stored.day.is_empty() {
                let resumed = JudgeResumed {
                    day: today,
                    paused_day: &d.stored.day,
                };
                if let Ok(r) = crate::fact::row(&resumed, None, None) {
                    out.push(r);
                    said.push(Said::Resumed {
                        day: today.into(),
                        paused_day: d.stored.day.clone(),
                    });
                }
            }
            *d = Day {
                loaded: true,
                in_flight: d.in_flight,
                stored: Stored {
                    day: today.to_string(),
                    ..Stored::default()
                },
                ..Day::default()
            };
        }
        let held = d.stored.spent_micros + d.in_flight;
        let cap = self.hard_cap();
        if held + need > cap {
            d.skipped += 1;
            if !d.paused_said {
                d.paused_said = true;
                d.stored.stopped_of_micros = Some(cap);
                if let Some((row, say)) = pause(&d.stored, cap, need) {
                    out.push(row);
                    said.push(say);
                }
            }
            if !out.is_empty() {
                out.push(meta(&d.stored));
            }
            return Reserve::Paused(out, said);
        }
        if let Some((r, hook)) = self.ceiling_refuses(need) {
            d.skipped += 1;
            out.extend((!out.is_empty()).then(|| meta(&d.stored)));
            drop(d);
            hook(&r);
            return Reserve::Paused(out, said);
        }
        // Only a reservation that is made passes a line.
        self.say_over_line(&mut d, held + need, &mut out, &mut said);
        if held + need > d.stored.reserved_micros {
            let blocks = (held + need - d.stored.reserved_micros).div_ceil(BLOCK_MICROS);
            d.stored.reserved_micros = (d.stored.reserved_micros + blocks * BLOCK_MICROS)
                .min(self.limit)
                .max(held + need);
            out.push(meta(&d.stored));
        } else if !out.is_empty() {
            out.push(meta(&d.stored));
        }
        d.in_flight += need;
        Reserve::Granted(out, said)
    }

    /// At the limit and at each further multiple of it: one row and one
    /// sentence, and the judgment goes on.
    fn say_over_line(
        &self,
        d: &mut Day,
        after: Micros,
        out: &mut Vec<NewRecord>,
        said: &mut Vec<Said>,
    ) {
        let multiple = self.multiple(after);
        let was = self.claimed(&d.stored);
        if multiple <= was {
            return;
        }
        let (line, stop) = (self.limit, self.hard_cap());
        d.stored.told = multiple;
        d.stored.told_of_micros = line;
        let over = JudgeOverLine {
            day: &d.stored.day,
            line_micros: line,
            multiple,
            was,
            stop_micros: stop,
            spent_micros: d.stored.spent_micros,
        };
        if let Ok(r) = crate::fact::row(&over, None, None) {
            out.push(r);
            said.push(Said::OverLine {
                day: d.stored.day.clone(),
                line,
                multiple,
                was,
                stop,
                spent: d.stored.spent_micros,
                held: after,
            });
        }
    }

    /// Whether the day ceiling refuses a judgment of `need` (it holds it
    /// otherwise), with the hook that says so.
    fn ceiling_refuses(&self, need: Micros) -> Option<(theseus_kernel::Reached, &CeilingHook)> {
        let (c, hook) = self.ceiling.get()?;
        c.hold(c.now(), CEILING_KEY, need).err().map(|r| (r, hook))
    }

    /// A judgment came back: its reservation is released and what it cost
    /// (`spent`) is counted. `called`: it reached Jev; `failed`: it failed
    /// there.
    pub fn settle(&self, today: &str, reserved: Micros, spent: Micros, called: bool, failed: bool) {
        if let Some((c, _)) = self.ceiling.get() {
            c.settle_part(c.now(), CEILING_KEY, reserved, spent);
        }
        let mut d = self.lock();
        d.in_flight = d.in_flight.saturating_sub(reserved);
        // Begun on an earlier day, it is counted on this one, as the day
        // ceiling counts it: that day's account is gone.
        if d.stored.day.as_str() < today {
            return;
        }
        d.stored.spent_micros += spent;
        if called {
            d.calls += 1;
        } else {
            d.skipped += 1;
        }
        if failed {
            d.failed += 1;
        }
    }

    /// Whether today's limit has paused the judge's spend: a read of what
    /// this process knows, never the store's.
    pub fn paused(&self, today: &str) -> bool {
        let d = self.lock();
        d.loaded && d.paused_said && d.stored.day.as_str() >= today
    }

    /// A judgment skipped before it reserved (shed, the breaker, no key,
    /// sampling aside).
    pub fn skipped(&self, today: &str) {
        let mut d = self.lock();
        if d.stored.day.as_str() >= today {
            d.skipped += 1;
        }
    }

    /// The META record as it stands, for the sink's frame: with what the owner
    /// was told, and no claim of a frame not written yet.
    pub fn record(&self) -> Option<NewRecord> {
        self.record_telling(&[])
    }

    /// The same, for the frame that tells `said`.
    pub fn record_telling(&self, said: &[Said]) -> Option<NewRecord> {
        let d = self.lock();
        if !d.loaded || d.stored.day.is_empty() {
            return None;
        }
        let heard = d.heard.and(&of_day(said, &d.stored.day));
        Some(meta(&Stored {
            told: heard.told,
            told_of_micros: heard.told_of,
            stopped_of_micros: heard.stopped_of,
            ..d.stored.clone()
        }))
    }

    /// Today's counts. Before this process's first judgment, the store's
    /// record of today (a read, never a write).
    pub fn today(&self, store: &Store, today: &str) -> Today {
        let d = self.lock();
        if !d.loaded {
            let s = store
                .get_meta::<Stored>(META_KEY)
                .ok()
                .flatten()
                .filter(|s| s.day.as_str() >= today)
                .unwrap_or_default();
            return Today {
                day: today.into(),
                spent_micros: s.spent_micros,
                ..Today::default()
            };
        }
        if d.stored.day.as_str() < today {
            return Today {
                day: today.into(),
                ..Today::default()
            };
        }
        Today {
            day: today.into(),
            spent_micros: d.stored.spent_micros,
            calls: d.calls,
            failed: d.failed,
            skipped: d.skipped,
            paused: d.paused_said,
        }
    }
}

/// What of `said` is of `day`: what a day that is over told marks nothing of this one.
fn of_day(said: &[Said], day: &str) -> Vec<Said> {
    let its = |s: &&Said| match s {
        Said::Paused { day: d, .. } | Said::OverLine { day: d, .. } => d == day,
        _ => false,
    };
    said.iter().filter(its).cloned().collect()
}

/// The day's pause at `cap`, its row and its sentence.
fn pause(s: &Stored, cap: Micros, need: Micros) -> Option<(NewRecord, Said)> {
    let paused = JudgePaused {
        day: &s.day,
        limit_micros: cap,
        spent_micros: s.spent_micros,
        needed_micros: need,
    };
    let row = crate::fact::row(&paused, None, None).ok()?;
    let say = Said::Paused {
        day: s.day.clone(),
        limit: cap,
        spent: s.spent_micros,
        needed: need,
    };
    Some((row, say))
}

fn meta(s: &Stored) -> NewRecord {
    NewRecord::json(kinds::META, Some(META_KEY), s).expect("the budget's record encodes")
}

/// The local day of `unix_ms`, as `2026-10-04`.
pub fn local_day(unix_ms: u64) -> String {
    let l = crate::wake::local(unix_ms);
    format!("{:04}-{:02}-{:02}", l.year, l.month, l.day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(b: &DayBudget) -> Stored {
        serde_json::from_slice(&b.record().unwrap().payload).unwrap()
    }

    /// The sink's frame may be written while the one that tells a line is not
    /// yet: it holds no mark of it, so a crash between the two loses no notice.
    #[test]
    fn a_line_is_marked_only_by_the_frame_that_tells_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store")).unwrap();
        let b = DayBudget::new(0.0002, 10);
        let Reserve::Granted(_, said) = b.reserve(&store, "2026-10-01", 200) else {
            panic!("under the stop")
        };
        assert_eq!(kept(&b).told, 0, "claimed, and not told");
        let telling = b.record_telling(&said).unwrap();
        let telling: Stored = serde_json::from_slice(&telling.payload).unwrap();
        assert_eq!(telling.told, 1);
        b.told(&said);
        assert_eq!(kept(&b).told, 1);
    }
}

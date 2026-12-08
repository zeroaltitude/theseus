//! DEFCON's floor, and every rule that moves the displayed level (issue 87, slice 4; design note "Work hosts",
//! §4.4 and §4.5). **Keel**: the owner's acknowledgement is needed to change it.
//!
//! Lower is worse. The rules, all here and nowhere else:
//! - **The floor.** An open hard signal floors the display at 2; a chain failure or the owner's Lock at 1;
//!   otherwise 4. `displayed = min(reading, floor)`: a confused or persuaded judgment cannot show better than it.
//! - **A judge that did not answer** (a time-out, a refusal, a malformed answer, the pack in shadow or off) shows
//!   `min(floor, 3)` while any signal is open: never a silent 4.
//! - **Locked needs hard signals.** The judge's 1 counts only with two or more hard signals open (or the floor at
//!   1); otherwise it reads as 2. So a 1 is always held by something the owner acknowledges.
//! - **Nothing improves the display but the owner and time.** A new reading can only worsen it; only a reading
//!   made after the owner's acknowledgement may improve it ([`next`]); soft signals decay by the clock alone
//!   ([`decay`]): Watch to normal after 24 h with no new signal of any kind, a soft Guarded to Watch after 72 h,
//!   and the Watch clock starts at that step (design question 10). A hard signal never decays.

use super::signals::Signal;

/// The normal level.
pub const NORMAL: u8 = 4;
/// What a judge that did not answer shows at best while a signal is open.
pub const UNANSWERED: u8 = 3;
/// Quiet before Watch decays to normal (and the soft signals close).
pub const WATCH_QUIET_MS: u64 = 24 * 3_600_000;
/// Quiet before a soft Guarded decays to Watch.
pub const GUARDED_QUIET_MS: u64 = 72 * 3_600_000;

/// The floor the open signals set.
pub fn floor<'a>(open: impl IntoIterator<Item = &'a Signal>) -> u8 {
    open.into_iter().map(Signal::floor).min().unwrap_or(NORMAL)
}

/// The judge's level as the display may take it: its 1 only with two or more hard signals open or the floor at 1,
/// and nothing outside 1 to 4 (an unknown answer reads as Watch, never as normal).
pub fn judged(level: u8, hard_open: usize, floor: u8) -> u8 {
    match level {
        1 if hard_open >= 2 || floor == 1 => 1,
        1 => 2,
        2..=NORMAL => level,
        _ => UNANSWERED,
    }
}

/// The reading the display takes from a judgment, or from its absence. `judge`: the judge's level after [`judged`],
/// or `None` when it did not answer. With no open signal the level is normal by code, and the judge is not asked.
pub fn reading(judge: Option<u8>, floor: u8, any_open: bool) -> u8 {
    if !any_open {
        return NORMAL.min(floor);
    }
    match judge {
        Some(l) => l.min(floor),
        None => UNANSWERED.min(floor),
    }
}

/// The displayed level after a reading. A reading may only worsen the display, unless the owner's acknowledgement
/// asked for it (`after_ack`): then it is the reading, under the floor.
pub fn next(current: u8, reading: u8, floor: u8, after_ack: bool) -> u8 {
    let r = reading.min(floor);
    if after_ack {
        r
    } else {
        current.min(r)
    }
}

/// The step the clock takes, if any: `(to, clears_soft)`. `quiet_ms` is the time since the newest signal of any
/// kind or the last step, whichever is later. Only with no hard signal open (`floor == 4`).
pub fn decay(current: u8, floor: u8, quiet_ms: u64, soft_open: usize) -> Option<(u8, bool)> {
    if floor < NORMAL {
        return None;
    }
    match current {
        3 if quiet_ms >= WATCH_QUIET_MS => Some((NORMAL, true)),
        // The judge read the soft signals as noise: they close after the same quiet, and the level stays.
        NORMAL if soft_open > 0 && quiet_ms >= WATCH_QUIET_MS => Some((NORMAL, true)),
        2 if quiet_ms >= GUARDED_QUIET_MS => Some((3, false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(kind: &'static str, hard: bool) -> Signal {
        Signal {
            id: format!("{kind}@1"),
            kind,
            hard,
            at_ms: 0,
            row: String::new(),
            session_id: None,
            host: None,
            labels: vec![],
            rows: 1,
        }
    }

    #[test]
    fn the_floor_is_two_for_a_hard_signal_and_one_for_the_chain_or_the_lock() {
        assert_eq!(floor([]), 4);
        assert_eq!(floor([&sig("injection", false)]), 4);
        assert_eq!(
            floor([&sig("injection", false), &sig("signing_refused", true)]),
            2
        );
        assert_eq!(
            floor([&sig("signing_refused", true), &sig("chain_failed", true)]),
            1
        );
        assert_eq!(floor([&sig("owner_lock", true)]), 1);
    }

    /// A judge that did not answer shows min(floor, 3) while a signal is open, never a silent 4; with nothing open
    /// the level is 4 by code.
    #[test]
    fn a_judge_that_did_not_answer_never_shows_a_silent_four() {
        assert_eq!(reading(None, 4, true), 3);
        assert_eq!(reading(None, 2, true), 2);
        assert_eq!(reading(None, 1, true), 1);
        assert_eq!(reading(None, 4, false), 4);
        assert_eq!(
            reading(Some(4), 2, true),
            2,
            "the floor holds over a judge's 4"
        );
        assert_eq!(reading(Some(4), 4, true), 4);
    }

    #[test]
    fn locked_needs_two_hard_signals_or_the_floor() {
        assert_eq!(judged(1, 0, 4), 2);
        assert_eq!(judged(1, 1, 2), 2);
        assert_eq!(judged(1, 2, 2), 1);
        assert_eq!(judged(1, 0, 1), 1);
        assert_eq!(judged(0, 0, 4), 3);
        assert_eq!(judged(7, 0, 4), 3);
        assert_eq!(judged(4, 0, 4), 4);
    }

    /// Only a reading after the owner's acknowledgement may improve the display.
    #[test]
    fn only_a_reading_after_the_owners_ack_improves_the_display() {
        assert_eq!(next(3, 4, 4, false), 3);
        assert_eq!(next(3, 2, 4, false), 2);
        assert_eq!(next(2, 4, 4, true), 4);
        assert_eq!(next(2, 4, 2, true), 2, "the floor holds after an ack too");
    }

    /// Decay: Watch to normal after 24 h quiet, a soft Guarded to Watch after 72 h, nothing while a hard signal is
    /// open, and Locked never by the clock.
    #[test]
    fn decay_steps_by_the_clock_and_never_over_a_hard_signal() {
        let h = 3_600_000;
        assert_eq!(decay(3, 4, 23 * h, 1), None);
        assert_eq!(decay(3, 4, 24 * h, 1), Some((4, true)));
        assert_eq!(decay(2, 4, 71 * h, 1), None);
        assert_eq!(decay(2, 4, 72 * h, 1), Some((3, false)));
        assert_eq!(decay(2, 2, 500 * h, 0), None, "a hard signal holds");
        assert_eq!(decay(1, 1, 500 * h, 0), None);
        assert_eq!(
            decay(1, 4, 500 * h, 0),
            None,
            "Locked is cleared by the owner only"
        );
        assert_eq!(decay(4, 4, 24 * h, 2), Some((4, true)));
        assert_eq!(decay(4, 4, 24 * h, 0), None);
    }
}

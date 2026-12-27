//! DEFCON (issue 87, slice 4): a Theseus-wide alert that notifies only. Four levels, lower is worse: 4 normal, 3
//! Watch, 2 Guarded, 1 Locked ("Locked" is the owner's name; nothing is locked by it). The daemon's tender computes
//! it from the signal rows (`theseus-core`'s `defcon/`); these are its wire shapes, and the one wording every client
//! shares for the footer.

use serde::{Deserialize, Serialize};

use crate::DiscordOrigin;

/// The normal level.
pub const NORMAL: u8 = 4;

/// A level's name, as the owner named them: `normal`, `Watch`, `Guarded`, `Locked`. A level outside 1 to 4 reads
/// as the worst, never as normal.
pub fn name(level: u8) -> &'static str {
    match level {
        4 => "normal",
        3 => "Watch",
        2 => "Guarded",
        _ => "Locked",
    }
}

/// A level as shown: 1 to 4 as it is, anything else as 1, the worst (a corrupt or unknown value never reads as
/// normal).
pub fn shown(level: u8) -> u8 {
    if (1..=NORMAL).contains(&level) {
        level
    } else {
        1
    }
}

/// The DEFCON item every reply's footer carries: the level at settle, and how many signals are open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DefconMark {
    /// 1 to 4; lower is worse.
    pub level: u8,
    /// Open hard signals (each held until the owner acknowledges it).
    #[serde(default)]
    pub hard: u32,
    /// Open soft signals of the last 72 hours (issue 109: an older one is still open, and not counted here).
    #[serde(default)]
    pub soft: u32,
}

impl DefconMark {
    /// The footer's words: `DEFCON 4` at the normal level, and `DEFCON 2 · 1 hard` (or `· 2 soft`, or both) when
    /// worse. The same at every client.
    pub fn words(&self) -> String {
        let level = shown(self.level);
        if level == NORMAL {
            return format!("DEFCON {NORMAL}");
        }
        let mut s = format!("DEFCON {level}");
        if self.hard > 0 {
            s.push_str(&format!(" · {} hard", self.hard));
        }
        if self.soft > 0 {
            s.push_str(&format!(" · {} soft", self.soft));
        }
        s
    }
}

/// One open signal, as `defcon.status` lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DefconSignalView {
    /// The signal's id: its kind and the position of the row that raised it (`card_from_job@1234`).
    pub id: String,
    /// Its kind, one of the classifier's words.
    pub kind: String,
    pub hard: bool,
    /// When its row was written.
    pub at_ms: u64,
    /// The kind of the row it came from (`approval.refused`).
    pub row: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub session_id: Option<String>,
    /// What it means, in the classifier's fixed words.
    pub what: String,
    /// A soft signal older than the shown count's 72 hours (issue 109): still open, and not counted in `soft`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub old: bool,
}

/// One step of the history: a worsening, a decay, an acknowledgement or a Lock.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DefconStep {
    pub at_ms: u64,
    /// The row's kind: `defcon.raised`, `defcon.decayed`, `defcon.acked`, `defcon.locked`.
    pub kind: String,
    pub from: u8,
    pub to: u8,
    /// Why, in the tender's fixed words.
    pub why: String,
}

/// `defcon.status`: the level, the reading behind it, the open signals and the history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DefconStatus {
    pub level: u8,
    /// The level's name.
    pub name: String,
    /// The display floor the hard signals set (4 with none).
    pub floor: u8,
    /// One sentence, from fixed strings.
    pub meaning: String,
    /// At most three short lines, from fixed strings.
    #[serde(default)]
    pub risks: Vec<String>,
    /// Who read it: `jev`, `code` (no open signal), `the judge did not answer`, `decay`, `start`.
    pub reading: String,
    #[serde(default)]
    pub hard: u32,
    /// Open soft signals of the last 72 hours; `open` lists the older ones too, each marked `old` (issue 109).
    #[serde(default)]
    pub soft: u32,
    #[serde(default)]
    pub open: Vec<DefconSignalView>,
    /// The newest steps first.
    #[serde(default)]
    pub history: Vec<DefconStep>,
    /// Why the level could not be computed, when it could not (the display then serves 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub problem: Option<String>,
}

impl DefconStatus {
    /// The footer's item for this status.
    pub fn mark(&self) -> DefconMark {
        DefconMark {
            level: self.level,
            hard: self.hard,
            soft: self.soft,
        }
    }
}

/// `defcon.ack`: the owner's press on the acknowledgement card. It clears the display, and that is all: it locks
/// nothing and unlocks nothing. `signal` names one open hard signal (or the owner's Lock); `all` acknowledges every
/// open hard signal the card listed; `reset` closes every open signal the daemon has read, the soft ones too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DefconAckParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub signal: Option<String>,
    #[serde(default)]
    pub all: bool,
    /// The owner's reset to normal: every open signal the daemon has read, hard and soft. Not with `signal` or `signals`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub reset: bool,
    /// The hard signals a surface listed and the owner pressed for (the cockpit's Policy view): exactly these are
    /// acknowledged, and the press fails, writing nothing, if any of them is no longer an open hard signal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(test, ts(optional, type = "Array<string>"))]
    pub signals: Vec<String>,
    /// With `all`: only the hard signals at or before this time, the card's own (its button carries the time it was
    /// made), so a press never clears a signal the owner was not shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, type = "number"))]
    pub before_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

/// `defcon.lock`: the owner's Lock, a press. It sets the display to 1 until he acknowledges it, and closes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DefconLockParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<DiscordOrigin>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The footer says `DEFCON 4` at the normal level and the counts only when worse; a level outside 1 to 4 never
    /// reads as normal.
    #[test]
    fn the_footer_words_at_every_level() {
        let m = |level, hard, soft| DefconMark { level, hard, soft }.words();
        assert_eq!(m(4, 0, 0), "DEFCON 4");
        assert_eq!(m(4, 0, 3), "DEFCON 4");
        assert_eq!(m(3, 0, 2), "DEFCON 3 · 2 soft");
        assert_eq!(m(2, 1, 0), "DEFCON 2 · 1 hard");
        assert_eq!(m(2, 1, 2), "DEFCON 2 · 1 hard · 2 soft");
        assert_eq!(m(1, 3, 0), "DEFCON 1 · 3 hard");
        assert_eq!(m(0, 1, 0), "DEFCON 1 · 1 hard");
        assert_eq!(m(9, 0, 0), "DEFCON 1");
        assert_eq!(name(4), "normal");
        assert_eq!(name(0), "Locked");
        assert_eq!(name(9), "Locked");
    }
}

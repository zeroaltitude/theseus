//! `[discord.calendar]` (theseus-4zc4d; horizon HZ11, owner decision D-H7):
//! the next days of reminders, routine runs and milestones as scheduled events
//! in one guild's Events tab. Off by default, and offered when it lands.
//!
//! A guild's Events tab is a calendar every Discord client already shows, with
//! Discord's own "starting now" notice for anyone marked Interested. The DM has
//! no events, so the calendar lives in a guild the bindings file trusts
//! (`private = true` on its `[[guild]]`): the binding checks that at each pass
//! and, where it is not so, writes nothing and says why in health.
//!
//! The Google calendars the daemon reads are mirrored there too (issue 129),
//! up to `google_events` of them: a personal event by its title and place, a
//! work event as "Busy" and its time alone (`google::mirror`).

use serde::{Deserialize, Serialize};

/// The most events one guild may hold at once (Discord's published limit is
/// 100 active and scheduled); `max_events` stays well under it so the guild's
/// own events keep their room.
pub const GUILD_EVENT_LIMIT: u32 = 100;
/// The most `max_events` may be set to.
pub const MAX_EVENTS: u32 = 50;
/// The longest window, in days.
pub const MAX_DAYS: u32 = 30;
/// The most `google_events` may be set to.
pub const MAX_GOOGLE_EVENTS: u32 = 80;
/// What the calendar leaves of the guild's limit for the guild's own events:
/// `max_events` and `google_events` together stay at or under the limit less
/// this.
pub const GUILD_KEEPS: u32 = 10;

/// `[discord.calendar]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarConfig {
    /// Mirror the agenda into the guild's Events tab. Off by default.
    #[serde(default)]
    pub enabled: bool,
    /// The guild's id, one the bindings file trusts (`private = true`).
    #[serde(default)]
    pub guild: String,
    /// How many whole local days the mirror shows, today first: the window
    /// runs from today's local midnight to the one `days` later, and moves
    /// at midnight.
    #[serde(default = "default_days")]
    pub days: u32,
    /// At most this many events stand at once; the rest wait their turn.
    #[serde(default = "default_max_events")]
    pub max_events: u32,
    /// At most this many of the Google calendars' events stand at once, the
    /// soonest of the same `days` (issue 129): a personal event by its title
    /// and place, a work event as "Busy". 0 mirrors none.
    #[serde(default = "default_google_events")]
    pub google_events: u32,
}

fn default_days() -> u32 {
    7
}
fn default_max_events() -> u32 {
    10
}
/// A week of a full working calendar: about eight a day.
fn default_google_events() -> u32 {
    40
}

impl Default for CalendarConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            guild: String::new(),
            days: default_days(),
            max_events: default_max_events(),
            google_events: default_google_events(),
        }
    }
}

impl CalendarConfig {
    /// Refuse a config that turns the calendar on without a place to put it,
    /// or sizes it past what Discord holds. A section that is off is not
    /// looked at, so a half-written one never stops a daemon.
    pub fn validate(&self) -> anyhow::Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let id_ok =
            (15..=21).contains(&self.guild.len()) && self.guild.bytes().all(|c| c.is_ascii_digit());
        if !id_ok {
            anyhow::bail!(
                "discord.calendar: enabled needs `guild`, the id (15-21 digits, as a string) of a \
                 guild your bindings file trusts (`private = true`): the calendar's events are \
                 read by everyone in that guild, so it goes only where the owner is at home"
            );
        }
        if !(1..=MAX_DAYS).contains(&self.days) {
            anyhow::bail!(
                "discord.calendar: days is 1 to {MAX_DAYS}, not {}",
                self.days
            );
        }
        if !(1..=MAX_EVENTS).contains(&self.max_events) {
            anyhow::bail!(
                "discord.calendar: max_events is 1 to {MAX_EVENTS} (a guild holds {GUILD_EVENT_LIMIT} \
                 at most), not {}",
                self.max_events
            );
        }
        if self.google_events > MAX_GOOGLE_EVENTS {
            anyhow::bail!(
                "discord.calendar: google_events is 0 to {MAX_GOOGLE_EVENTS}, not {}",
                self.google_events
            );
        }
        let room = GUILD_EVENT_LIMIT - GUILD_KEEPS;
        if self.max_events + self.google_events > room {
            anyhow::bail!(
                "discord.calendar: max_events and google_events together are at most {room}, so \
                 the guild keeps {GUILD_KEEPS} of Discord's {GUILD_EVENT_LIMIT} for its own events; \
                 they are {} and {}",
                self.max_events,
                self.google_events
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_off_and_asks_nothing_by_default() {
        let c = CalendarConfig::default();
        assert!(!c.enabled && c.guild.is_empty());
        assert_eq!((c.days, c.max_events, c.google_events), (7, 10, 40));
        c.validate().expect("off needs nothing");
    }

    #[test]
    fn on_without_a_guild_is_refused_saying_why() {
        let c = CalendarConfig {
            enabled: true,
            ..Default::default()
        };
        let e = c.validate().unwrap_err().to_string();
        assert!(
            e.contains("needs `guild`") && e.contains("private = true"),
            "{e}"
        );
    }

    #[test]
    fn sizes_are_bounded() {
        let ok = CalendarConfig {
            enabled: true,
            guild: "100000000000000001".into(),
            ..Default::default()
        };
        ok.validate().unwrap();
        for (days, max) in [(0, 10), (31, 10), (7, 0), (7, 51)] {
            let c = CalendarConfig {
                days,
                max_events: max,
                ..ok.clone()
            };
            assert!(c.validate().is_err(), "{days} days, {max} events");
        }
        // Google's own cap, and the two together leave the guild its room.
        for (max, google, fine) in [
            (50, 40, true),
            (10, 0, true),
            (10, 80, true),
            (10, 81, false),
            (50, 41, false),
        ] {
            let c = CalendarConfig {
                max_events: max,
                google_events: google,
                ..ok.clone()
            };
            assert_eq!(c.validate().is_ok(), fine, "{max} and {google}");
        }
    }
}

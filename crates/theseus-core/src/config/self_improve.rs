//! `[self]` (theseus-pw1q.4, theseus-pw1q.2): self-improvement, off by
//! default. Read at the start, like the AWS lines: a change takes a restart.
//!
//! - `mode`: `"off"` (the default: nothing self-directed runs, whatever the
//!   kill switch says) or `"act"` (self steps run while the owner has
//!   released the kill switch; a store that has never seen the owner's
//!   resume is halted, so `"act"` alone starts nothing).
//! - `digest`: `"weekly"` (the default: with `mode = "act"`, the week's
//!   "What Theseus changed about itself" goes to the owner's DM once a week)
//!   or `"off"`.
//! - `[self.budget]` (theseus-pw1q.3): the one spend account for all
//!   self-improvement. `branch_usd` ($10) is a self-branch's line, `day_usd`
//!   ($30) the local day's, across every self loop together. A line tells the
//!   owner, and the work stops at `[kernel] spend_limit_hard_multiple` times
//!   it. Part of the hard keel: raising either is the owner's.
//! - `[self.sealed]` (`config/self_sealed.rs`): retired with the sealed
//!   holdout sets (issue 124). Every key it had loads as retired and is
//!   ignored (`config/retired_keys.rs`); the section still parses, empty.
//! - `backlog_starts` (unset: the pipeline's free build slots) and
//!   `backlog_max_open` (20): the nightly backlog (`crate::rsi::backlog`,
//!   theseus-pw1q.7) starts at most this many top unmarked items a night
//!   (a value set wins), and keeps at most this many open.
//! - `repo` (theseus-pw1q.8): Theseus's own source checkout, which self
//!   branches are cut from (its `origin/main`). Unset, the default: no self
//!   branches, and `self.propose_change` says so.
//! - `remote` (theseus-pw1q.8): the remote `self/*` branches are pushed to,
//!   with the credential git already has for it (none is read here). Unset,
//!   the default: they stay in the repo. Choosing it is the owner's: a push
//!   needs a credential, and choosing one is a permission change.
//! - `graduate_min_calls` (20) and `graduate_window_days` (14): a loaded
//!   extension called this many times in this many days with no failure
//!   becomes a self item to port it into core (theseus-pw1q.13).
//! - `exams_day_max`: the most exam candidates the nightly exam pass writes
//!   a day (default 10; theseus-pw1q.11).
//! - `reviewer_profile` (theseus-pw1q.9): the profile the self-join's
//!   independent review runs on, `"fable"` by default. Its model must differ
//!   from the branch builder's, or the review is refused with its reason.
//! - `join_lock` (theseus-pw1q.9): the mkdir lock every self-join holds,
//!   `<state>/self/join.lock` when unset. The owner's machine points it at
//!   the outer loop's join lock, so the two never join at once.
//! - `install` (theseus-pw1q.9; issue 22): `"off"`, `"ask"` (the default) or
//!   `"auto"`. `"auto"` (the owner's standing OK) builds and installs a joined
//!   merge on this machine with no card and restarts the daemon onto it,
//!   through a transient `systemd-run --user` unit. The `true` of an older
//!   file is its own value (`Legacy`): `"auto"` where the loop can write the
//!   program directory, as it always was, and `"ask"` on a root-owned layout,
//!   which `true` was written before any helper could install into.
//! - `narrow_every_days` (7), `narrow_days` (14) and `narrow_read_pages`
//!   (400): the narrowing of the hand roles' policies (theseus-pw1q.15): a
//!   role is looked at at most this often, from this many days of CloudTrail,
//!   reading at most this many pages (AWS reads, never model spend).
//! - `revert_window_hours` (theseus-pw1q.10): `24` by default. For this many
//!   hours after a self-join, a red the join caused reverts it on its own
//!   (`rsi::revert`); `0` watches nothing. The owner's veto works at any time.
//! - `pipeline_builds` (theseus-pw1q.16): how many self builds run at once,
//!   1 by default (the owner raises it); the pipeline starts another only
//!   while fewer build and fewer self trees are open.
//! - `min_free_gb` (theseus-pw1q.16): the free space, in GB, the build trees'
//!   filesystem must keep for the pipeline to start a build (40).

use serde::{Deserialize, Deserializer, Serialize};
pub use theseus_protocol::rsi::SelfMode;

pub use super::self_sealed::SelfSealedConfig;

/// `[self]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfImproveConfig {
    #[serde(default, deserialize_with = "mode")]
    pub mode: SelfMode,
    #[serde(default, deserialize_with = "digest")]
    pub digest: SelfDigest,
    #[serde(default)]
    pub budget: SelfBudgetConfig,
    #[serde(default)]
    pub mint: super::self_mint::SelfMintConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// Retired (issue 124): empty, never written back.
    #[serde(default, skip_serializing_if = "SelfSealedConfig::is_default")]
    pub sealed: SelfSealedConfig,
    /// Items the nightly backlog starts a night (0 files and ranks only).
    /// Unset: the pipeline's free build slots ([`Self::night_starts`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backlog_starts: Option<u32>,
    /// Open items the backlog keeps; the lowest-ranked past it are dropped.
    #[serde(default = "default_backlog_max_open")]
    pub backlog_max_open: u32,
    /// The most exam candidates written a night.
    #[serde(default = "default_exams_day_max")]
    pub exams_day_max: u32,
    /// Calls in the window, with no failure, that graduate an extension.
    #[serde(default = "default_graduate_min_calls")]
    pub graduate_min_calls: u32,
    /// The window of that rule, in days.
    #[serde(default = "default_graduate_window_days")]
    pub graduate_window_days: u32,
    /// The self-join's reviewer (theseus-pw1q.9).
    #[serde(default)]
    pub reviewer_profile: Option<String>,
    /// The self-join's lock directory; none: `<state>/self/join.lock`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_lock: Option<String>,
    /// Build, install and restart onto a joined merge (theseus-pw1q.9; issue 22).
    #[serde(default, deserialize_with = "install")]
    pub install: SelfInstall,
    /// A hand role is narrowed at most this often (days).
    #[serde(default = "default_narrow_every_days")]
    pub narrow_every_days: u32,
    /// The window of CloudTrail a narrowing reads (days, 1 to 90).
    #[serde(default = "default_narrow_days")]
    pub narrow_days: u32,
    /// The most CloudTrail pages (50 events each) one narrowing reads.
    #[serde(default = "default_narrow_read_pages")]
    pub narrow_read_pages: u32,
    /// Hours after a self-join in which a red it caused reverts it
    /// (theseus-pw1q.10); 0 watches nothing.
    #[serde(default = "default_revert_window_hours")]
    pub revert_window_hours: u64,
    /// Self builds at once (theseus-pw1q.16).
    #[serde(default = "default_pipeline_builds")]
    pub pipeline_builds: u32,
    /// Free GB the build trees' filesystem keeps before a build starts.
    #[serde(default = "default_min_free_gb")]
    pub min_free_gb: u64,
}

fn default_narrow_every_days() -> u32 {
    7
}

fn default_narrow_days() -> u32 {
    14
}

fn default_narrow_read_pages() -> u32 {
    400
}

/// `[self] revert_window_hours`'s default.
pub const REVERT_WINDOW_HOURS: u64 = 24;

fn default_revert_window_hours() -> u64 {
    REVERT_WINDOW_HOURS
}

fn default_pipeline_builds() -> u32 {
    1
}

fn default_min_free_gb() -> u64 {
    40
}

/// `[self] graduate_min_calls`'s default.
pub const GRADUATE_MIN_CALLS: u32 = 20;
/// `[self] graduate_window_days`'s default.
pub const GRADUATE_WINDOW_DAYS: u32 = 14;

fn default_graduate_min_calls() -> u32 {
    GRADUATE_MIN_CALLS
}

fn default_graduate_window_days() -> u32 {
    GRADUATE_WINDOW_DAYS
}

/// `[self] exams_day_max`'s default.
pub const EXAMS_DAY_MAX: u32 = 10;

fn default_exams_day_max() -> u32 {
    EXAMS_DAY_MAX
}

fn default_backlog_max_open() -> u32 {
    20
}

impl Default for SelfImproveConfig {
    fn default() -> Self {
        Self {
            mode: SelfMode::default(),
            digest: SelfDigest::default(),
            budget: SelfBudgetConfig::default(),
            mint: Default::default(),
            repo: None,
            remote: None,
            sealed: SelfSealedConfig::default(),
            backlog_starts: None,
            backlog_max_open: default_backlog_max_open(),
            exams_day_max: EXAMS_DAY_MAX,
            graduate_min_calls: GRADUATE_MIN_CALLS,
            graduate_window_days: GRADUATE_WINDOW_DAYS,
            reviewer_profile: None,
            join_lock: None,
            install: SelfInstall::default(),
            narrow_every_days: default_narrow_every_days(),
            narrow_days: default_narrow_days(),
            narrow_read_pages: default_narrow_read_pages(),
            revert_window_hours: REVERT_WINDOW_HOURS,
            pipeline_builds: default_pipeline_builds(),
            min_free_gb: default_min_free_gb(),
        }
    }
}

/// `[self] install`: what the loop does with a change it joined.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SelfInstall {
    /// Never install a joined change; the notice says the one step.
    Off,
    /// Ask the owner, on a card, where the install needs the administrator's helper (the default).
    #[default]
    Ask,
    /// Install with no card: the owner's standing word, the only value that does so into a root-owned directory.
    Auto,
    /// The `true` of a file written before the helper: the standing OK to install where the loop can write the
    /// program directory, and `Ask` on a root-owned layout. Never written by a change, never granted by a word.
    Legacy,
}

impl SelfInstall {
    /// The owner's standing OK to install a joined change without asking, where the loop can write the program
    /// directory: what `install = true` was.
    pub fn standing_ok(self) -> bool {
        matches!(self, Self::Auto | Self::Legacy)
    }

    /// Whether a root-owned layout puts a card to the owner: `Ask`, and the legacy `true`, which never meant a
    /// standing word for the administrator's directory.
    pub fn asks(self) -> bool {
        matches!(self, Self::Ask | Self::Legacy)
    }
}

impl Serialize for SelfInstall {
    /// As it is read: the words, and the legacy value as the `true` it came from (so a file printed back reads the same).
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Off => s.serialize_str("off"),
            Self::Ask => s.serialize_str("ask"),
            Self::Auto => s.serialize_str("auto"),
            Self::Legacy => s.serialize_bool(true),
        }
    }
}

/// `[self] digest`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelfDigest {
    #[default]
    Weekly,
    Off,
}

/// `[self.budget]`: the two spend lines (theseus-pw1q.3), read at the start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfBudgetConfig {
    /// The line of one self branch, all its loops together: he is told there.
    #[serde(default = "default_branch_usd")]
    pub branch_usd: f64,
    /// The line of all self-improvement in one local day: he is told there.
    #[serde(default = "default_day_usd")]
    pub day_usd: f64,
}

fn default_branch_usd() -> f64 {
    10.0
}

fn default_day_usd() -> f64 {
    30.0
}

impl Default for SelfBudgetConfig {
    fn default() -> Self {
        Self {
            branch_usd: default_branch_usd(),
            day_usd: default_day_usd(),
        }
    }
}

impl SelfImproveConfig {
    /// What the night may start: `backlog_starts` when set, else the
    /// pipeline's free build slots (`pipeline_builds` less `building`).
    pub fn night_starts(&self, building: usize) -> usize {
        self.backlog_starts.map_or(
            (self.pipeline_builds as usize).saturating_sub(building),
            |n| n as usize,
        )
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the weekly digest is posted: only while self steps may run.
    pub fn posts_digest(&self) -> bool {
        self.mode == SelfMode::Act && self.digest == SelfDigest::Weekly
    }
}

/// One of `allowed`, or an error naming the key and its values.
fn one_of<'de, D: Deserializer<'de>, T: Copy>(
    d: D,
    key: &str,
    allowed: &[(&str, T)],
) -> Result<T, D::Error> {
    let s = String::deserialize(d)?;
    allowed
        .iter()
        .find(|(name, _)| *name == s)
        .map(|(_, v)| *v)
        .ok_or_else(|| {
            let names: Vec<String> = allowed.iter().map(|(n, _)| format!("\"{n}\"")).collect();
            serde::de::Error::custom(format!(
                "[self] {key} must be {}, not \"{s}\"",
                names.join(" or ")
            ))
        })
}

fn mode<'de, D: Deserializer<'de>>(d: D) -> Result<SelfMode, D::Error> {
    one_of(d, "mode", &[("off", SelfMode::Off), ("act", SelfMode::Act)])
}

/// `install` is `"off"`, `"ask"` or `"auto"`; a boolean of an older file reads as `Legacy` (true: the owner's
/// standing OK where the loop can write the program directory, and no more) or `"off"` (false: what the default was).
fn install<'de, D: Deserializer<'de>>(d: D) -> Result<SelfInstall, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Flag(bool),
        Word(String),
    }
    match Either::deserialize(d)? {
        Either::Flag(true) => Ok(SelfInstall::Legacy),
        Either::Flag(false) => Ok(SelfInstall::Off),
        Either::Word(w) => match w.as_str() {
            "off" => Ok(SelfInstall::Off),
            "ask" => Ok(SelfInstall::Ask),
            "auto" => Ok(SelfInstall::Auto),
            other => Err(serde::de::Error::custom(format!(
                "install: {other:?} is not \"off\", \"ask\" or \"auto\""
            ))),
        },
    }
}

fn digest<'de, D: Deserializer<'de>>(d: D) -> Result<SelfDigest, D::Error> {
    one_of(
        d,
        "digest",
        &[("weekly", SelfDigest::Weekly), ("off", SelfDigest::Off)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    /// `[self]` is off by default, the template carries it as the default,
    /// and an unknown mode is refused at load with the key's name.
    #[test]
    fn the_self_section_is_off_by_default_and_refuses_an_unknown_mode() {
        let none = Config::from_toml("").unwrap();
        assert_eq!(none.self_improve, SelfImproveConfig::default());
        assert_eq!(none.self_improve.mode, SelfMode::Off);
        assert_eq!(none.self_improve.digest, SelfDigest::Weekly);
        assert!(!none.self_improve.posts_digest());
        let t = Config::EXAMPLE_TOML;
        assert!(
            t.contains("# [self]\n# mode = \"off\"")
                && t.contains("# digest = \"weekly\"")
                && t.contains("# exams_day_max = 10")
                && t.contains("# [self.budget]")
                && t.contains("# branch_usd = 10.0")
                && t.contains("# day_usd = 30.0"),
            "the template names [self], its two keys and [self.budget]"
        );
        assert_eq!(none.self_improve.budget.branch_usd, 10.0);
        assert_eq!(none.self_improve.budget.day_usd, 30.0);
        let cfg =
            Config::from_toml("[self]\nmode = \"act\"\ndigest = \"off\"\n[self.budget]\n").unwrap();
        assert_eq!(cfg.self_improve.mode, SelfMode::Act);
        assert_eq!(cfg.self_improve.digest, SelfDigest::Off);
        assert!(!cfg.self_improve.posts_digest());
        let act = Config::from_toml("[self]\nmode = \"act\"\n").unwrap();
        assert!(act.self_improve.posts_digest());
        let e = format!(
            "{:#}",
            Config::from_toml("[self]\nmode = \"on\"\n").unwrap_err()
        );
        assert!(
            e.contains("[self] mode must be \"off\" or \"act\", not \"on\""),
            "{e}"
        );
        let e = format!(
            "{:#}",
            Config::from_toml("[self]\ndigest = \"daily\"\n").unwrap_err()
        );
        assert!(e.contains("[self] digest must be"), "{e}");
        assert!(Config::from_toml("[self]\nbudget_usd = 1.0\n").is_err());
        assert_eq!(none.self_improve.exams_day_max, 10);
        let capped = Config::from_toml("[self]\nexams_day_max = 3\n").unwrap();
        assert_eq!(capped.self_improve.exams_day_max, 3);
        let b = Config::from_toml("[self.budget]\nbranch_usd = 4.5\nday_usd = 12.0\n").unwrap();
        assert_eq!(b.self_improve.budget.branch_usd, 4.5);
        assert_eq!(b.self_improve.budget.day_usd, 12.0);
        assert!(Config::from_toml("[self.budget]\nweek_usd = 1.0\n").is_err());
    }

    /// `[self.sealed]` is retired (issue 124): a config that still sets any of
    /// its keys, or the older `[self] sealed_dir`, loads, says each is
    /// retired, and ignores it; the template names none of them.
    #[test]
    fn the_sealed_keys_load_as_retired() {
        let c = Config::from_toml(
            "[self]\nsealed_dir = \"/srv/sealed\"\n[self.sealed]\ndir = \"/srv/sealed\"\n\
             every_branch = true\nitem_usd = 0.5\ndrift_every_days = 3\n",
        )
        .unwrap();
        let names: Vec<&str> = c.ignored_keys.iter().map(|i| i.name.as_str()).collect();
        for k in [
            "self.sealed_dir",
            "self.sealed.dir",
            "self.sealed.every_branch",
            "self.sealed.item_usd",
            "self.sealed.drift_every_days",
        ] {
            assert!(names.contains(&k), "{k} is named retired: {names:?}");
        }
        assert_eq!(c.self_improve.sealed, SelfSealedConfig::default());
        assert!(Config::from_toml("[self.sealed]\nweekly = true\n").is_err());
        assert!(
            !Config::EXAMPLE_TOML.contains("sealed"),
            "the template names no sealed key"
        );
    }

    /// The backlog's two keys default to one start and twenty open items,
    /// the template names them, and a value of the owner's loads.
    #[test]
    fn the_backlog_keys_default_to_one_start_and_twenty_open() {
        let none = Config::from_toml("").unwrap();
        assert_eq!(none.self_improve.backlog_starts, None);
        assert_eq!(none.self_improve.night_starts(0), 1);
        assert_eq!(none.self_improve.backlog_max_open, 20);
        let t = Config::EXAMPLE_TOML;
        assert!(
            t.contains("# backlog_starts = 1") && t.contains("# backlog_max_open = 20"),
            "the template names the backlog's keys with their defaults"
        );
        let cfg = Config::from_toml("[self]\nbacklog_starts = 0\nbacklog_max_open = 5\n").unwrap();
        assert_eq!(cfg.self_improve.backlog_starts, Some(0));
        assert_eq!(cfg.self_improve.backlog_max_open, 5);
        assert!(Config::from_toml("[self]\nbacklog_starts = -1\n").is_err());
        let slots = Config::from_toml("[self]\npipeline_builds = 3\n").unwrap();
        assert_eq!(slots.self_improve.night_starts(1), 2, "free slots, unset");
        assert_eq!(cfg.self_improve.night_starts(1), 0, "a set value wins");
    }

    /// `[self] repo` and `remote` are unset by default (no self branches,
    /// none pushed), the template names both, and each reads as written.
    #[test]
    fn the_self_repo_and_remote_are_unset_by_default() {
        let none = Config::from_toml("").unwrap().self_improve;
        assert_eq!((none.repo, none.remote), (None, None));
        let t = Config::EXAMPLE_TOML;
        assert!(
            t.contains("\n# repo = \"") && t.contains("\n# remote = \"origin\""),
            "the template names [self] repo and remote"
        );
        let cfg =
            Config::from_toml("[self]\nmode = \"act\"\nrepo = \"/srv/ship\"\nremote = \"fleet\"\n")
                .unwrap()
                .self_improve;
        assert_eq!(cfg.repo.as_deref(), Some("/srv/ship"));
        assert_eq!(cfg.remote.as_deref(), Some("fleet"));
    }

    /// The self-join's keys (theseus-pw1q.9): the reviewer is fable, the lock
    /// unset (the state dir's), no install; the template names all three.
    #[test]
    fn the_join_keys_default_to_fable_the_state_dirs_lock_and_no_install() {
        let none = Config::from_toml("").unwrap().self_improve;
        // Unset asks Jev (route.v10, theseus-ej6bj); the template shows the
        // profile it ran on before, as the pin an owner may keep.
        assert_eq!(none.reviewer_profile, None);
        assert_eq!(none.join_lock, None);
        assert!(!none.install.standing_ok());
        assert_eq!(none.install, SelfInstall::Ask);
        let t = Config::EXAMPLE_TOML;
        assert!(
            t.contains("\n# reviewer_profile = \"fable\"")
                && t.contains("\n# join_lock = \"")
                && t.contains("\n# install = \"ask\""),
            "the template names the join's keys with their defaults"
        );
        let cfg = Config::from_toml(
            "[self]\nreviewer_profile = \"opus\"\njoin_lock = \"/srv/joins.lock\"\ninstall = true\n",
        )
        .unwrap()
        .self_improve;
        assert_eq!(cfg.reviewer_profile.as_deref(), Some("opus"));
        assert_eq!(cfg.join_lock.as_deref(), Some("/srv/joins.lock"));
        assert!(cfg.install.standing_ok());
        assert_eq!(
            cfg.install,
            SelfInstall::Legacy,
            "the old boolean is its own value"
        );
        assert!(cfg.install.asks(), "and on a root-owned layout it asks");
        assert!(!SelfInstall::Auto.asks() && !SelfInstall::Off.asks());
        // Printed back, each value reads as it was written: the legacy one as the `true` it came from.
        for (v, want) in [
            (SelfInstall::Legacy, serde_json::json!(true)),
            (SelfInstall::Auto, serde_json::json!("auto")),
            (SelfInstall::Ask, serde_json::json!("ask")),
            (SelfInstall::Off, serde_json::json!("off")),
        ] {
            assert_eq!(serde_json::to_value(v).unwrap(), want);
        }
        let word = |w: &str| {
            Config::from_toml(&format!("[self]\ninstall = {w}\n")).map(|c| c.self_improve.install)
        };
        assert_eq!(word("\"auto\"").unwrap(), SelfInstall::Auto);
        assert_eq!(word("\"off\"").unwrap(), SelfInstall::Off);
        assert_eq!(
            word("false").unwrap(),
            SelfInstall::Off,
            "a flag of an older file"
        );
        assert!(word("\"sometimes\"").is_err());
    }

    /// The narrowing's keys have defaults, are in the template, and take a
    /// value of the owner's.
    #[test]
    fn the_narrowing_keys_have_defaults_and_are_in_the_template() {
        let none = Config::from_toml("").unwrap().self_improve;
        assert_eq!(
            (
                none.narrow_every_days,
                none.narrow_days,
                none.narrow_read_pages
            ),
            (7, 14, 400)
        );
        let t = Config::EXAMPLE_TOML;
        for k in [
            "# narrow_every_days = 7",
            "# narrow_days = 14",
            "# narrow_read_pages = 400",
        ] {
            assert!(t.contains(k), "the template names {k}");
        }
        let c = Config::from_toml("[self]\nnarrow_every_days = 3\nnarrow_days = 30\n").unwrap();
        assert_eq!(
            (c.self_improve.narrow_every_days, c.self_improve.narrow_days),
            (3, 30)
        );
    }

    /// Auto-revert's window (theseus-pw1q.10): a day by default, 0 watches
    /// nothing; the template names it.
    #[test]
    fn the_revert_window_defaults_to_a_day_and_the_template_names_it() {
        let none = Config::from_toml("").unwrap().self_improve;
        assert_eq!(none.revert_window_hours, 24);
        assert!(Config::EXAMPLE_TOML.contains("\n# revert_window_hours = 24"));
        let cfg = Config::from_toml("[self]\nrevert_window_hours = 6\n")
            .unwrap()
            .self_improve;
        assert_eq!(cfg.revert_window_hours, 6);
    }

    /// The pipeline's keys (theseus-pw1q.16): one build at once and 40 GB
    /// kept free by default; the template names both; the owner's load.
    #[test]
    fn the_pipeline_keys_default_to_one_build_and_forty_gb() {
        let none = Config::from_toml("").unwrap().self_improve;
        assert_eq!((none.pipeline_builds, none.min_free_gb), (1, 40));
        let t = Config::EXAMPLE_TOML;
        assert!(
            t.contains("\n# pipeline_builds = 1") && t.contains("\n# min_free_gb = 40"),
            "the template names the pipeline's keys with their defaults"
        );
        let cfg = Config::from_toml("[self]\npipeline_builds = 2\nmin_free_gb = 8\n")
            .unwrap()
            .self_improve;
        assert_eq!((cfg.pipeline_builds, cfg.min_free_gb), (2, 8));
        assert!(Config::from_toml("[self]\npipeline_builds = -1\n").is_err());
    }
}

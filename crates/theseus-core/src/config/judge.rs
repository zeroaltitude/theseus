//! `[judge]` (M5, step 23a; design `m5-judgment.md` §2.15): Jev's judgments,
//! on when the Jev key resolves at the start (theseus-is8t), off without it;
//! `enabled` says it either way. Enabled, every pack this build wires in judges in shadow:
//! each judgment is made, priced, recorded, and acted on by nothing. The
//! config is a ceiling an agent cannot raise: `max_mode` and a pack's own
//! `rung` lower what a pack may do, and never raise it above what the ladder
//! (step 26a) has given it, which in 23a is shadow for every pack.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// What a pack may do, lowest first: the config takes the lowest of its
/// ceilings and the pack's own mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackMode {
    /// Not called.
    Off,
    /// Called and recorded; nothing acts on it.
    Shadow,
    /// Acts for a share of sessions (step 26a).
    Canary,
    /// Acts everywhere (step 26a).
    Live,
}

impl PackMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PackMode::Off => "off",
            PackMode::Shadow => "shadow",
            PackMode::Canary => "canary",
            PackMode::Live => "live",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JudgeConfig {
    /// What the config says: `true`, `false`, or nothing (theseus-is8t).
    /// Nothing is auto: [`Self::resolve`] turns the judge on when its key's
    /// entry resolves at the start, and leaves it off without. Read
    /// `enabled`, never this.
    #[serde(rename = "enabled", default, skip_serializing_if = "Option::is_none")]
    pub enabled_setting: Option<bool>,
    /// Whether the judge is on: the setting, or what auto made of it. Off
    /// means nothing is judged and nothing reaches Jev. Never in a note.
    #[serde(skip)]
    pub enabled: bool,
    /// Why auto decided as it did, for `theseusd check` and health; empty
    /// when the config said `enabled` itself.
    #[serde(skip)]
    pub auto_why: String,
    /// The ceiling of every pack: `off` calls nothing, `shadow` acts on
    /// nothing.
    #[serde(default = "live")]
    pub max_mode: PackMode,
    /// The `[secrets]` entry holding the Jev key, read when a judgment is
    /// made, never before serving.
    #[serde(default = "key_secret")]
    pub key_secret: String,
    /// Jev's endpoint. Tests and the bench point it at a fake.
    #[serde(default = "api_base")]
    pub api_base: String,
    /// Calls in flight at once; a shadow judgment with none free is shed.
    #[serde(default = "max_in_flight")]
    pub max_in_flight: usize,
    #[serde(default = "connect_secs")]
    pub connect_secs: u64,
    /// The whole call, connect included.
    #[serde(default = "total_secs")]
    pub total_secs: u64,
    /// What the judge may spend in a local day, in dollars (§2.6). Shadow
    /// judgments stop at 70% of it, until midnight; live judgments (route,
    /// rerank, the gate's security pack) run on to the whole of it, so the
    /// experiments cannot starve the judging the product acts on.
    #[serde(default = "shadow_limit")]
    pub shadow_limit_usd_per_day: f64,
    /// The local hour (0 to 23) of the nightly learning report (M5 25c): a
    /// night the daemon missed runs once, 10 minutes after the next start.
    #[serde(default = "learning_hour")]
    pub learning_hour: u8,
    /// What one replay (`theseus judge replay`, M5 25d), or one backfill,
    /// may spend, in dollars: a run whose estimate passes it is refused,
    /// with the numbers.
    #[serde(default = "replay_limit")]
    pub replay_limit_usd: f64,
    /// What one audit (`theseus judge audit`) may spend on its model, in
    /// dollars: the run stops before a request would pass it (§2.6).
    #[serde(default = "audit_limit")]
    pub audit_limit_usd: f64,
    /// The owner's consent that a backfill sends his recorded history to
    /// Jev (§2.9; §4). Off by default; it lives in his config note, which
    /// agents can't write (§2.7). Without it `theseus judge backfill` is
    /// refused, naming this line.
    #[serde(default)]
    pub backfill_consent: bool,
    /// The holdout's days (25c's time split): the report's, and the
    /// learning loop's once a pack has 200 labeled judgments in it (25f).
    #[serde(default = "holdout_days")]
    pub holdout_days: u64,
    /// `[judge.learn]`: the learning loop (M5 25f), where the owner's labels
    /// rewrite a pack's text.
    #[serde(default)]
    pub learn: LearnConfig,
    /// The stop nudge (theseus-fh0u, the owner's D8): the loop pack live at a
    /// turn's stop, so a private turn whose last message announced work still
    /// to come goes on once more. `false` keeps the loop pack in shadow, judging
    /// and acting on nothing; `theseus nudge off` lowers it for one session.
    #[serde(default = "yes")]
    pub stop_nudge: bool,
    /// The reversibility classifier (theseus-p5kln, row B6 `theseus-2yowd`):
    /// the undo pack asked on the tool gate's own path, so a call that would lose
    /// something is held and the model re-plans it, and one whose loss no
    /// reshaping could touch waits for the owner. On by default, the owner's
    /// own word (2026-11-12: "i would like it wired and switched on").
    /// `false` keeps the undo pack in shadow: it is still judged and recorded,
    /// and it holds and raises nothing.
    #[serde(default = "yes")]
    pub reversibility: bool,
    /// `[judge.packs."<pack>"]`, by the pack's name (`loop.v1`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub packs: BTreeMap<String, JudgePackConfig>,
    /// `[judge.signals]` was CONTINUE's candidate signals (M5 25b), retired
    /// with `continue.v1`: read, warned of ([`Self::retired`]), ignored and
    /// never written back.
    #[serde(default, skip_serializing)]
    pub(crate) signals: Option<toml::Value>,
}

/// `[judge.learn]` (design §2.17): nightly, after the report, each wired
/// pack version with `min_errors` new errors on its train split has its
/// text rewritten by the writer's profile, checked by a replay, and placed
/// by the numbers. On with the judge; `enabled = false` keeps it off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearnConfig {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The profile that writes the next version's text (a key of
    /// `[profiles]`).
    #[serde(default)]
    pub writer_profile: Option<String>,
    /// What the writer may spend in a local day, in dollars: a proposal
    /// that would pass it is skipped and reported.
    #[serde(default = "writer_limit")]
    pub writer_limit_usd_per_day: f64,
    /// New train errors a pack version needs before it is rewritten.
    #[serde(default = "min_errors")]
    pub min_errors: u32,
    /// Labeled holdout judgments a run needs before its writer is asked:
    /// below it nothing is sent or written and its errors stay new, so no
    /// candidate moves on no held-out evidence.
    #[serde(default = "min_holdout")]
    pub min_holdout: u32,
    /// The most errors the writer reads, newest first.
    #[serde(default = "max_errors")]
    pub max_errors: u32,
    /// At the minimum sample, precision and recall must each rise by this
    /// much on every deciding question.
    #[serde(default = "margin")]
    pub margin: f64,
}

impl Default for LearnConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            writer_profile: None,
            writer_limit_usd_per_day: writer_limit(),
            min_errors: min_errors(),
            min_holdout: min_holdout(),
            max_errors: max_errors(),
            margin: margin(),
        }
    }
}

fn yes() -> bool {
    true
}
fn writer_limit() -> f64 {
    2.0
}
fn min_errors() -> u32 {
    10
}
fn min_holdout() -> u32 {
    5
}
fn max_errors() -> u32 {
    40
}
fn margin() -> f64 {
    0.02
}
fn holdout_days() -> u64 {
    14
}

/// One pack's lines: a lower mode, and its shadow sampling share.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JudgePackConfig {
    /// A ceiling on the pack's rung: it lowers, never raises.
    #[serde(default, rename = "rung", skip_serializing_if = "Option::is_none")]
    pub mode: Option<PackMode>,
    /// The share of eligible events judged in shadow, 0 to 1 (the pack's
    /// own share when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<f64>,
    /// The gate pack's live notices (step 24's notices): on by default
    /// with the judge; `false` keeps the pack in shadow. Refused on any other
    /// pack but the ones asked before it (`security.v5`, `security.v4`,
    /// `security.v3`: [`PREVIOUS_NOTICES_PACKS`]), whose lines still switch them when the
    /// pack's own says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notices: Option<bool>,
}

/// The one pack whose line may say `notices`: the gate's, whatever its
/// version, so a new one cannot leave the switch on a pack nothing asks.
pub const NOTICES_PACK: &str = crate::judge::gate::SECURITY_PACK;

/// The packs the gate asked before its own, newest first (`security.v5` from
/// issue 77, `security.v4` from issue 72, `security.v3` before it; the gate's
/// `PREVIOUS`): an operator's
/// line for one (`rung`, `sample`, `notices`) still loads, and each of its keys
/// still stands for the gate's pack while that pack's own line does not set it,
/// the newest line that sets it first ([`JudgeConfig::field`]); the config's
/// check says once to move each such line ([`JudgeConfig::moved`]).
pub const PREVIOUS_NOTICES_PACKS: &[&str] = crate::judge::gate::PREVIOUS;

/// The pack `stop_nudge` switches: the wired loop pack, whose learned
/// versions its line binds too (`JudgeService::capped_by_root`). The judge's
/// own constant, so a new version cannot leave the switch on a retired one.
pub const STOP_PACK: &str = crate::judge::LOOP_PACK;

/// The pack `reversibility` switches: `undo.v3` (issue 97; `undo.v2` with a post
/// the calling account can itself take back told apart from a send that arrives
/// for good, and a `sends` question for the card's words), whose learned versions
/// its line binds too (`JudgeService::capped_by_root`). The learning loop leaves
/// it alone (`judge::lineage::LEFT_ALONE`).
pub const UNDO_PACK: &str = "undo.v3";

fn live() -> PackMode {
    PackMode::Live
}
fn key_secret() -> String {
    "jev_api_key".into()
}
fn api_base() -> String {
    theseus_judge::client::DEFAULT_API_BASE.into()
}
fn max_in_flight() -> usize {
    8
}
fn connect_secs() -> u64 {
    2
}
fn total_secs() -> u64 {
    5
}
fn shadow_limit() -> f64 {
    1.0
}
fn learning_hour() -> u8 {
    3
}
fn replay_limit() -> f64 {
    0.5
}
fn audit_limit() -> f64 {
    5.0
}

impl Default for JudgeConfig {
    fn default() -> Self {
        Self {
            enabled_setting: None,
            enabled: false,
            auto_why: String::new(),
            max_mode: live(),
            key_secret: key_secret(),
            api_base: api_base(),
            max_in_flight: max_in_flight(),
            connect_secs: connect_secs(),
            total_secs: total_secs(),
            shadow_limit_usd_per_day: shadow_limit(),
            learning_hour: learning_hour(),
            replay_limit_usd: replay_limit(),
            audit_limit_usd: audit_limit(),
            backfill_consent: false,
            stop_nudge: true,
            reversibility: true,
            holdout_days: holdout_days(),
            learn: LearnConfig::default(),
            packs: BTreeMap::new(),
            signals: None,
        }
    }
}

impl JudgeConfig {
    /// Settles `enabled` as the config loads (theseus-is8t). The config's
    /// own word stands. With none, the judge is on exactly when its key's
    /// entry is one that can resolve: an `env:` variable that is set, a
    /// `file:` that reads, or an `op://` reference that is not still a
    /// placeholder. The vault is never asked here (the start does not wait
    /// for it): a reference it cannot answer leaves the judge on with its
    /// key unresolved, which health says, as `enabled = true` does.
    pub fn resolve(&mut self, secrets: &BTreeMap<String, String>) {
        if let Some(on) = self.enabled_setting {
            self.enabled = on;
            self.auto_why.clear();
            return;
        }
        let (on, why) = auto(&self.key_secret, secrets);
        self.enabled = on;
        self.auto_why = why;
    }

    /// Why the judge is off, for health and `theseusd check`; empty when it
    /// is on.
    pub fn off_why(&self) -> String {
        if self.enabled {
            String::new()
        } else if self.enabled_setting == Some(false) {
            "[judge] enabled = false".into()
        } else if self.auto_why.is_empty() {
            "off".into()
        } else {
            self.auto_why.trim_start_matches("off: ").into()
        }
    }

    /// The checks as the config loads. Pack names and figures are checked
    /// whether or not the judge is enabled; the key's entry only when it is.
    pub fn validate(&self, secrets: &BTreeMap<String, String>) -> Result<()> {
        if self.enabled && !secrets.contains_key(&self.key_secret) {
            anyhow::bail!(
                "judge.key_secret = {:?} has no matching entry under [secrets]",
                self.key_secret
            );
        }
        if self.max_in_flight == 0 {
            anyhow::bail!("judge.max_in_flight must be at least 1");
        }
        if self.connect_secs == 0 || self.total_secs < self.connect_secs {
            anyhow::bail!(
                "judge.connect_secs must be at least 1, and judge.total_secs at least connect_secs"
            );
        }
        let limit = self.shadow_limit_usd_per_day;
        if !limit.is_finite() || limit < 0.0 {
            anyhow::bail!("judge.shadow_limit_usd_per_day must be zero or more, in dollars");
        }
        for (name, usd) in [
            ("replay_limit_usd", self.replay_limit_usd),
            ("audit_limit_usd", self.audit_limit_usd),
        ] {
            if !usd.is_finite() || usd < 0.0 {
                anyhow::bail!("judge.{name} must be zero or more, in dollars");
            }
        }
        let l = &self.learn;
        if !l.writer_limit_usd_per_day.is_finite() || l.writer_limit_usd_per_day < 0.0 {
            anyhow::bail!("judge.learn.writer_limit_usd_per_day must be zero or more, in dollars");
        }
        if l.min_errors == 0 || l.max_errors < l.min_errors {
            anyhow::bail!(
                "judge.learn.min_errors must be at least 1, and judge.learn.max_errors at least it"
            );
        }
        if !(0.0..1.0).contains(&l.margin) {
            anyhow::bail!("judge.learn.margin must be at least 0 and below 1");
        }
        if self.holdout_days == 0 {
            anyhow::bail!("judge.holdout_days must be at least 1");
        }
        if self.learning_hour > 23 {
            anyhow::bail!("judge.learning_hour must be a local hour, 0 to 23");
        }
        for (name, p) in &self.packs {
            if theseus_judge::pack::by_name(name).is_none() && !retired_pack(name) {
                anyhow::bail!(
                    "judge.packs.{name:?} is no pack this build has (packs are named as `loop.v1`)"
                );
            }
            if let Some(s) = p.sample {
                if !(0.0..=1.0).contains(&s) {
                    anyhow::bail!("judge.packs.{name:?}.sample must be between 0 and 1");
                }
            }
            if p.notices.is_some()
                && name != NOTICES_PACK
                && !PREVIOUS_NOTICES_PACKS.contains(&name.as_str())
            {
                anyhow::bail!("judge.packs.{name:?}.notices: only {NOTICES_PACK:?} posts notices");
            }
        }
        Ok(())
    }

    /// A key of `pack`'s line: its own, or, for the gate's pack, while its own
    /// line does not set it, the first previous gate pack's line that does,
    /// newest first (issues 72 and 77), so an operator's ceiling, share or
    /// switch on `security.v4`, or on `security.v3` behind a silent v4 line,
    /// holds for v5.
    pub fn field<T>(&self, pack: &str, key: impl Fn(&JudgePackConfig) -> Option<T>) -> Option<T> {
        self.packs.get(pack).and_then(&key).or_else(|| {
            (pack == NOTICES_PACK)
                .then(|| {
                    PREVIOUS_NOTICES_PACKS
                        .iter()
                        .find_map(|p| self.packs.get(*p).and_then(&key))
                })
                .flatten()
        })
    }

    /// The config check's word on the previous gate packs' lines (issues 72
    /// and 77): one sentence for each line that sets a key, newest first, saying
    /// its keys stand for the gate's pack where that pack's line is silent and
    /// that it is best moved there. Empty without such a line.
    pub fn moved(&self) -> Vec<String> {
        PREVIOUS_NOTICES_PACKS
            .iter()
            .filter_map(|p| {
                let line = self.packs.get(*p)?;
                let set = line.mode.is_some() || line.sample.is_some() || line.notices.is_some();
                set.then(|| {
                    format!(
                        "[judge.packs.\"{p}\"] stands for {NOTICES_PACK} wherever [judge.packs.\"{NOTICES_PACK}\"] does not set a key: move it there (issue 77)"
                    )
                })
            })
            .collect()
    }

    /// What `pack` may do: the lowest of the ladder's mode for it (`given`),
    /// `max_mode`, and its own line ([`Self::field`]): its `mode`, and for the
    /// gate's pack its `notices`, whose `false` keeps it in shadow (step 24's
    /// notices; read here so the ladder's answer, health and the gate agree,
    /// 26a). Off whenever the judge is.
    pub fn mode_of(&self, pack: &str, given: PackMode) -> PackMode {
        if !self.enabled {
            return PackMode::Off;
        }
        let own = self.field(pack, |p| p.mode).unwrap_or(PackMode::Live);
        let said = self.field(pack, |p| p.notices);
        let notices = match said {
            Some(false) => PackMode::Shadow,
            _ => PackMode::Live,
        };
        // The loop pack's one action is the stop nudge (theseus-fh0u): its switch.
        let nudge = match (pack, self.stop_nudge) {
            (STOP_PACK, false) => PackMode::Shadow,
            _ => PackMode::Live,
        };
        // The undo pack's actions are the hold and the raise (theseus-p5kln): its
        // switch, which leaves the judgment and takes only the acting.
        let undo = match (pack, self.reversibility) {
            (UNDO_PACK, false) => PackMode::Shadow,
            _ => PackMode::Live,
        };
        given
            .min(self.max_mode)
            .min(own)
            .min(notices)
            .min(nudge)
            .min(undo)
    }

    /// Whether the gate pack's notices are switched on: its line's
    /// `notices`, else a previous pack's ([`Self::field`]), on by default. Its
    /// mode still decides ([`Self::mode_of`]).
    pub fn notices_on(&self) -> bool {
        self.field(NOTICES_PACK, |p| p.notices).unwrap_or(true)
    }

    /// The share of `pack`'s eligible events judged in shadow: its line's
    /// ([`Self::field`]), else the pack's own.
    pub fn sample_of(&self, pack: &str, own: f64) -> f64 {
        self.field(pack, |p| p.sample)
            .unwrap_or(own)
            .clamp(0.0, 1.0)
    }
}

impl JudgeConfig {
    /// The retired keys this section sets, by the name the config gives
    /// them: what [`crate::Config::parse`] warns of, once. A retired pack's
    /// table is one: it loads, and nothing reads it.
    pub fn retired(&self) -> Vec<String> {
        let mut out: Vec<String> = (self.packs.keys())
            .filter(|name| retired_pack(name))
            .map(|name| format!("judge.packs.{name:?}"))
            .collect();
        if self.signals.is_some() {
            out.push("judge.signals".into());
        }
        out
    }
}

/// A pack this build retired whose table a config may still hold.
fn retired_pack(name: &str) -> bool {
    theseus_judge::pack::RETIRED.contains(&name)
}

/// What the judge does with no `enabled` line, and why: the key's entry
/// decides ([`JudgeConfig::resolve`]).
fn auto(key: &str, secrets: &BTreeMap<String, String>) -> (bool, String) {
    let Some(reference) = secrets.get(key) else {
        return (false, format!("off: no {key} entry under [secrets]"));
    };
    if reference.contains('<') && reference.contains('>') {
        return (false, format!("off: {key} is still a placeholder"));
    }
    if crate::secrets::is_local(reference) {
        return match crate::secrets::local_value(reference) {
            Some(Ok(_)) => (true, format!("on: {key} resolves ({reference})")),
            Some(Err(e)) => (false, format!("off: {key} does not resolve: {e}")),
            None => (false, format!("off: {key} is no local reference")),
        };
    }
    (true, format!("on: {key} is a vault reference"))
}

/// The template's `[judge]`, un-commented (`config.rs`'s
/// `example_template_uncommented_still_parses`): off, with its key's entry
/// in `[secrets]`, and the commented pack lines real.
#[cfg(test)]
pub(crate) fn the_templates_judge_section(cfg: &crate::Config) {
    let j = &cfg.judge;
    assert!(!j.enabled, "the template's judge line says off");
    assert!(cfg.secrets.contains_key(&j.key_secret));
    assert_eq!(j.packs["loop.v2"].mode, Some(PackMode::Off));
    assert_eq!(j.packs["loop.v2"].sample, Some(0.5));
    assert!(j.retired().is_empty(), "the template sets no retired key");
    assert_eq!(j.packs["rerank.v1"].mode, Some(PackMode::Off));
    assert_eq!(j.packs[NOTICES_PACK].notices, Some(true));
    assert_eq!(j.learning_hour, 3);
    assert_eq!(j.holdout_days, 14);
    assert!(
        j.stop_nudge,
        "the stop nudge is on by default (theseus-fh0u)"
    );
    // Un-commented, the template's writer line pins `opus`, the profile the key
    // ran on before Jev chose (theseus-ej6bj); as written, it is the default.
    assert_eq!(
        j.learn,
        LearnConfig {
            writer_profile: Some("opus".into()),
            ..LearnConfig::default()
        }
    );
    assert_eq!(crate::Config::example().judge.learn, LearnConfig::default());
    j.validate(&cfg.secrets).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table as the loader reads it: parsed, then settled
    /// ([`JudgeConfig::resolve`], with no `[secrets]`: only an `enabled` line
    /// turns it on here).
    fn cfg(text: &str) -> Result<JudgeConfig> {
        let mut j = toml::from_str::<JudgeConfig>(text)?;
        j.resolve(&BTreeMap::new());
        Ok(j)
    }

    /// Without a key's entry the judge is off, and the template's defaults
    /// are these: its placeholder key leaves it off too.
    #[test]
    fn the_judge_is_off_without_a_key_and_the_template_says_so() {
        let d = JudgeConfig::default();
        assert!(!d.enabled && d.enabled_setting.is_none());
        assert_eq!(d.mode_of("loop.v2", PackMode::Shadow), PackMode::Off);
        let example = crate::Config::example().judge;
        assert!(!example.enabled);
        assert!(
            example.off_why().contains("still a placeholder"),
            "{}",
            example.off_why()
        );
        assert_eq!(example.shadow_limit_usd_per_day, 1.0);
        assert_eq!(example.key_secret, "jev_api_key");
        let t = crate::Config::EXAMPLE_TOML;
        assert!(t.contains("[judge]") && t.contains("[judge.packs."));
    }

    /// The config lowers a pack's mode and never raises it: a pack line or
    /// `max_mode` of `live` leaves a shadow pack in shadow, and `off` or a
    /// `shadow` ceiling lowers it.
    #[test]
    fn the_config_lowers_a_packs_mode_and_never_raises_it() {
        let on = |extra: &str| cfg(&format!("enabled = true\n{extra}")).unwrap();
        let shadow = PackMode::Shadow;
        assert_eq!(on("").mode_of("loop.v2", shadow), shadow);
        let raise = on("max_mode = \"live\"\n[packs.\"loop.v2\"]\nrung = \"live\"");
        assert_eq!(raise.mode_of("loop.v2", shadow), shadow, "never raised");
        let canary = on("[packs.\"loop.v2\"]\nrung = \"canary\"");
        assert_eq!(canary.mode_of("loop.v2", shadow), shadow);
        let off = on("[packs.\"loop.v2\"]\nrung = \"off\"");
        assert_eq!(off.mode_of("loop.v2", shadow), PackMode::Off);
        assert_eq!(
            off.mode_of("security.v1", shadow),
            shadow,
            "one pack's line"
        );
        let capped = on("max_mode = \"shadow\"");
        assert_eq!(capped.mode_of("loop.v2", PackMode::Live), shadow);
        let none = on("max_mode = \"off\"");
        assert_eq!(none.mode_of("loop.v2", shadow), PackMode::Off);
    }

    /// `stop_nudge` (theseus-fh0u): on by default, so loop.v2 acts as the
    /// ladder gives it; off, it is held in shadow, its learned versions with
    /// it, and every other pack is as it was.
    #[test]
    fn the_stop_nudges_switch_holds_loop_v1_in_shadow() {
        let on = |extra: &str| cfg(&format!("enabled = true\n{extra}")).unwrap();
        assert!(JudgeConfig::default().stop_nudge);
        let live = PackMode::Live;
        assert_eq!(on("").mode_of(STOP_PACK, live), live);
        let off = on("stop_nudge = false");
        assert_eq!(off.mode_of(STOP_PACK, live), PackMode::Shadow);
        assert_eq!(
            off.mode_of("route.v3", live),
            live,
            "loop.v2's switch alone"
        );
        let quiet = on("stop_nudge = false\n[packs.\"loop.v2\"]\nrung = \"off\"");
        assert_eq!(quiet.mode_of(STOP_PACK, live), PackMode::Off);
    }

    /// The switch lowers the loop pack the judge asks, whatever its version:
    /// `STOP_PACK` is the wired loop pack, so a new version of it cannot leave
    /// `stop_nudge = false` lowering a retired name while the new one acts
    /// (issue 46).
    #[test]
    fn the_stop_nudge_switch_lowers_the_wired_loop_pack() {
        let off = cfg("enabled = true\nstop_nudge = false").unwrap();
        let loop_pack = crate::judge::LOOP_PACK;
        assert_eq!(off.mode_of(loop_pack, PackMode::Live), PackMode::Shadow);
        assert_eq!(crate::judge::wired_mode(loop_pack), PackMode::Live);
    }

    /// `reversibility` (theseus-p5kln): on by default, the owner's own word,
    /// so the undo pack acts as the ladder gives it; off, it is held in shadow,
    /// judging and holding nothing, and every other pack is as it was.
    #[test]
    fn the_reversibility_switch_holds_undo_v1_in_shadow() {
        let on = |extra: &str| cfg(&format!("enabled = true\n{extra}")).unwrap();
        assert!(
            JudgeConfig::default().reversibility,
            "the owner's word, 2026-11-12: wired and switched on"
        );
        let live = PackMode::Live;
        assert_eq!(on("").mode_of(UNDO_PACK, live), live);
        let off = on("reversibility = false");
        assert_eq!(off.mode_of(UNDO_PACK, live), PackMode::Shadow);
        assert_eq!(
            off.mode_of(STOP_PACK, live),
            live,
            "the undo pack's switch alone, and not the stop nudge's"
        );
        assert_eq!(off.mode_of("route.v3", live), live);
        let quiet = on(&format!(
            "reversibility = false\n[packs.\"{UNDO_PACK}\"]\nrung = \"off\""
        ));
        assert_eq!(quiet.mode_of(UNDO_PACK, live), PackMode::Off);
    }

    /// The loader's checks: an unknown key, a pack this build lacks, a
    /// sample outside 0 to 1, and an enabled judge with no key entry.
    #[test]
    fn the_judges_lines_are_checked_as_the_config_loads() {
        let secrets: BTreeMap<String, String> =
            [("jev_api_key".to_string(), "op://v/i/f".to_string())].into();
        assert!(cfg("enable = true").is_err(), "an unknown key");
        let bad = cfg("[packs.\"nope.v9\"]\nrung = \"off\"").unwrap();
        assert!(format!("{:#}", bad.validate(&secrets).unwrap_err()).contains("nope.v9"));
        let bad = cfg("[packs.\"loop.v2\"]\nsample = 1.5").unwrap();
        assert!(bad.validate(&secrets).is_err());
        let on = cfg("enabled = true").unwrap();
        on.validate(&secrets).unwrap();
        let e = on.validate(&BTreeMap::new()).unwrap_err();
        assert!(format!("{e:#}").contains("jev_api_key"));
        assert!(cfg("shadow_limit_usd_per_day = -1.0")
            .unwrap()
            .validate(&secrets)
            .is_err());
        assert_eq!(cfg("").unwrap().learning_hour, 3);
        cfg("learning_hour = 23")
            .unwrap()
            .validate(&secrets)
            .unwrap();
        assert!(cfg("learning_hour = 24")
            .unwrap()
            .validate(&secrets)
            .is_err());
        let notices = cfg("enabled = true\n[packs.\"security.v6\"]\nnotices = false").unwrap();
        notices.validate(&secrets).unwrap();
        assert!(!notices.notices_on());
        assert_eq!(
            notices.mode_of(NOTICES_PACK, PackMode::Live),
            PackMode::Shadow
        );
        assert!(cfg("").unwrap().notices_on(), "on by default");
        let e = cfg("[packs.\"security.v1\"]\nnotices = true")
            .unwrap()
            .validate(&secrets)
            .unwrap_err();
        assert!(format!("{e:#}").contains("only \"security.v6\""), "{e:#}");
        let s = cfg("[packs.\"loop.v2\"]\nsample = 0.25").unwrap();
        assert_eq!(s.sample_of("loop.v2", 1.0), 0.25);
        assert_eq!(s.sample_of("security.v1", 1.0), 1.0);
        // A retired pack's table (security.v1 is no longer asked, theseus-rwpbg.6)
        // still loads while the build embeds the pack: it names a pack nothing wires.
        cfg("[packs.\"security.v1\"]\nrung = \"shadow\"")
            .unwrap()
            .validate(&secrets)
            .unwrap();
        // A pack the build no longer embeds (route.v2 and the others the trim
        // deleted, theseus-rwpbg.9) is refused by name, as any pack it lacks is.
        let e = cfg("[packs.\"route.v2\"]\nrung = \"shadow\"")
            .unwrap()
            .validate(&secrets)
            .unwrap_err();
        assert!(
            format!("{e:#}").contains("\"route.v2\" is no pack this build has"),
            "{e:#}"
        );
    }

    /// Issues 72, 77 and 105: an operator's line for `security.v5`, the gate's pack
    /// before v6, still loads and still stands for v6 key by key (its notices
    /// switch, its rung's ceiling, its sample), unless v6's own line sets that
    /// key; the config's check says to move it, and nothing calls it retired.
    #[test]
    fn the_previous_gate_packs_line_stands_for_the_gate_pack_key_by_key() {
        let secrets: BTreeMap<String, String> =
            [("jev_api_key".to_string(), "op://v/i/f".to_string())].into();
        // An operator's switch on security.v5, set before issue 105, still loads and
        // still switches the notices, unless the gate pack's own line says otherwise.
        let old = cfg("enabled = true\n[packs.\"security.v5\"]\nnotices = false").unwrap();
        old.validate(&secrets).unwrap();
        assert!(!old.notices_on());
        assert_eq!(old.mode_of(NOTICES_PACK, PackMode::Live), PackMode::Shadow);
        assert!(old.retired().is_empty(), "it is read: not retired");
        let said = old.moved();
        assert_eq!(said.len(), 1, "one sentence for its one line: {said:?}");
        assert!(
            said[0].starts_with("[judge.packs.\"security.v5\"]")
                && said[0].ends_with("move it there (issue 77)"),
            "{said:?}"
        );
        assert_eq!(
            cfg("").unwrap().moved(),
            Vec::<String>::new(),
            "no line, no word"
        );
        let both = cfg(
            "enabled = true\n[packs.\"security.v5\"]\nnotices = false\n[packs.\"security.v6\"]\nnotices = true",
        )
        .unwrap();
        assert!(both.notices_on());
        assert_eq!(both.mode_of(NOTICES_PACK, PackMode::Live), PackMode::Live);
        // Issue 72's review round 1 (finding 5), with v5 now the previous line: its ceiling and
        // share hold for v6 too, key by key, and v6's own line wins where it speaks; a pack other
        // than the gate's inherits nothing.
        for (rung, want) in [("shadow", PackMode::Shadow), ("off", PackMode::Off)] {
            let c = cfg(&format!(
                "enabled = true\n[packs.\"security.v5\"]\nrung = \"{rung}\"\nsample = 0.25"
            ))
            .unwrap();
            c.validate(&secrets).unwrap();
            assert_eq!(c.mode_of(NOTICES_PACK, PackMode::Live), want, "{rung}");
            assert!(
                (c.sample_of(NOTICES_PACK, 1.0) - 0.25).abs() < 1e-9,
                "{rung}"
            );
            assert_eq!(
                c.mode_of("loop.v2", PackMode::Live),
                PackMode::Live,
                "{rung}"
            );
        }
        let over = cfg(
            "enabled = true\n[packs.\"security.v5\"]\nrung = \"off\"\n[packs.\"security.v6\"]\nrung = \"live\"",
        )
        .unwrap();
        assert_eq!(
            over.mode_of(NOTICES_PACK, PackMode::Live),
            PackMode::Live,
            "v6's own line wins"
        );
    }

    /// Issue 77: a line for `security.v4`, the gate's pack before v5, still
    /// stands for v6 key by key where v6's and v5's lines are both silent; where
    /// v5's line sets a key, v5's stands, the newer first; v6's own line wins
    /// over both; and the config's check says to move each line, one sentence a
    /// line, newest first.
    #[test]
    fn an_older_gate_packs_line_stands_behind_silent_newer_ones() {
        let secrets: BTreeMap<String, String> =
            [("jev_api_key".to_string(), "op://v/i/f".to_string())].into();
        // A v4 line alone: no v5 or v6 line says anything, so each of its keys stands for v6.
        let v4 =
            cfg("enabled = true\n[packs.\"security.v4\"]\nnotices = false\nsample = 0.25").unwrap();
        v4.validate(&secrets).unwrap();
        assert!(!v4.notices_on());
        assert_eq!(v4.mode_of(NOTICES_PACK, PackMode::Live), PackMode::Shadow);
        assert!((v4.sample_of(NOTICES_PACK, 1.0) - 0.25).abs() < 1e-9);
        assert!(v4.retired().is_empty(), "it is read: not retired");
        // A v5 line that sets a key stands before v4's for that key, and v4's still
        // stands for the key v5's leaves unset.
        let both = cfg(
            "enabled = true\n[packs.\"security.v4\"]\nnotices = false\nsample = 0.25\n[packs.\"security.v5\"]\nnotices = true",
        )
        .unwrap();
        both.validate(&secrets).unwrap();
        assert!(both.notices_on(), "v5's line, the newer, stands");
        assert_eq!(both.mode_of(NOTICES_PACK, PackMode::Live), PackMode::Live);
        assert!(
            (both.sample_of(NOTICES_PACK, 1.0) - 0.25).abs() < 1e-9,
            "v4's share, where v5's line is silent"
        );
        let said = both.moved();
        assert_eq!(said.len(), 2, "one sentence a line: {said:?}");
        assert!(
            said[0].starts_with("[judge.packs.\"security.v5\"] stands for security.v6")
                && said[1].starts_with("[judge.packs.\"security.v4\"] stands for security.v6"),
            "newest first: {said:?}"
        );
        assert!(
            said.iter().all(|w| w.ends_with("move it there (issue 77)")),
            "{said:?}"
        );
        // v6's own line wins over both.
        let own = cfg(
            "enabled = true\n[packs.\"security.v4\"]\nnotices = false\n[packs.\"security.v5\"]\nnotices = false\n[packs.\"security.v6\"]\nnotices = true",
        )
        .unwrap();
        own.validate(&secrets).unwrap();
        assert!(own.notices_on(), "v6's own line wins");
        assert_eq!(own.mode_of(NOTICES_PACK, PackMode::Live), PackMode::Live);
    }
}

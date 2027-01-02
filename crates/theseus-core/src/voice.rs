//! Voice (rows 77 and 78): `[voice]`, speech in a Discord voice channel
//! through Deepgram.
//!
//! - **`[voice]`** is off by default, and every key is optional. Deepgram
//!   does both directions on one key, which only Theseus reads: health and
//!   `theseusd check` name it among the harness-only keys, and a job is never
//!   handed it unless `[broker]` names it.
//! - **Speech is spend** (45b). Its prices are the code's
//!   ([`crate::catalog::speech_price`]): speech to text by the minute heard,
//!   synthesis by the thousand characters. A speech call is no turn's, so it
//!   has no turn to reserve under (the kernel's `book_spend` says why): before
//!   a call, the binding asks whether its estimate fits the session's limit
//!   ([`Core::speech_fits`]); after it, the call is booked to the session's
//!   execution with its row, in one frame ([`Core::book_speech`]).

use std::time::Duration;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::{micros_to_usd, Micros};
use theseus_protocol::LedgerKind;

mod flux;

pub use flux::{is_flux, FLUX_ENGLISH};

use crate::catalog::speech_price;
use crate::rpc::Core;
use crate::session::SessionRecord;

/// Deepgram's API.
pub const DEEPGRAM_API: &str = "https://api.deepgram.com";

/// `[voice]`: speech in a Discord voice channel, through Deepgram.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceConfig {
    /// `/join` answers only when this is on.
    #[serde(default)]
    pub enabled: bool,
    /// The `[secrets]` entry holding the Deepgram key.
    #[serde(default = "default_key_secret")]
    pub key_secret: String,
    /// The speech-to-text model: Flux English by default (the owner,
    /// 2026-10-24); `nova-3` is the fallback by config (the pause rules).
    #[serde(default = "default_stt_model")]
    pub stt_model: String,
    /// The language spoken, as Deepgram names it.
    #[serde(default = "default_language")]
    pub language: String,
    /// The synthesis voice: an Aura model id.
    #[serde(default = "default_tts_voice")]
    pub tts_voice: String,
    /// Deepgram's API, or a local stand-in's (tests and scratch daemons).
    #[serde(default = "default_api_base")]
    pub api_base: String,
    /// A joined call that hears nothing a listed speaker sends this long
    /// after its join is deaf, and rejoins once (theseus-d93y).
    #[serde(default = "default_deaf_after_secs")]
    pub deaf_after_secs: u64,
    /// While joined, the voice channel's status reads the task counts
    /// (theseus-arp9l); a bound channel may set its own (`voice_status`).
    #[serde(default = "default_status")]
    pub status: bool,
    /// What `/join` says first, in the persona's voice (theseus-slvl.7):
    /// `{name}` is the persona's name. Empty: nothing is said.
    #[serde(default = "default_greeting")]
    pub greeting: String,
    /// In a call in a private place, a task's new question and its end are
    /// said at the next pause, and "approve" or "stop it" answers
    /// (theseus-bh3t.3).
    #[serde(default = "default_status")]
    pub speak_tasks: bool,
    /// A short or unclear sound before the greeting finished is no turn
    /// (the join's chime back through a microphone), and one or two words
    /// of a sentence's head or tail heard in its tail are its echo
    /// (theseus-yf9ct).
    #[serde(default = "default_status")]
    pub join_guard: bool,
    /// While Theseus speaks, a barge-in is judged on what the listener sends
    /// once its own voice, as it sent it, is taken out, so its echo on
    /// speakers never stops it (theseus-yaxcp). False judges the raw stream.
    #[serde(default = "default_status")]
    pub echo_cancel: bool,
    /// A short or unclear transcript that the rules would make a turn of,
    /// heard over Theseus's speech, just after it or at the join, is asked of
    /// Jev (`heard.v1`) first: speech to answer, Theseus's own echo, or noise
    /// (theseus-s3dwj). `false` restores the rules alone.
    #[serde(default = "default_status")]
    pub judge_unclear: bool,
}

// A call's timings are the code's (issue 46), in milliseconds. Flux ends a turn by its own defaults, with no early
// end of turn.
/// How long an unclear transcript waits for Jev; past it the rules decide.
pub const JUDGE_MS: u64 = 250;
/// How long a quiet listener closes an utterance (the pause rules). A natural pause inside a sentence runs 0.7 to
/// 1.2 s.
pub const PAUSE_MS: u64 = 1_200;
/// The silence sent before the first clip of a speaking spell, so the head of a greeting isn't eaten.
pub const LEAD_IN_MS: u64 = 600;
/// The silence sent before a later sentence of a reply that nothing kept warm.
pub const GAP_LEAD_IN_MS: u64 = 200;
/// How long an utterance with no terminal punctuation waits for the same speaker's next one (the pause rules); the
/// two are one turn.
pub const MERGE_MS: u64 = 1_500;

/// `[voice] greeting`'s default, with `{name}` for the persona's name.
pub const DEFAULT_GREETING: &str = "{name} here. Go ahead.";

fn default_greeting() -> String {
    DEFAULT_GREETING.into()
}

fn default_status() -> bool {
    true
}

fn default_key_secret() -> String {
    "deepgram_api_key".into()
}
fn default_stt_model() -> String {
    FLUX_ENGLISH.into()
}
fn default_language() -> String {
    "en-US".into()
}
fn default_tts_voice() -> String {
    "aura-2-andromeda-en".into()
}
fn default_api_base() -> String {
    DEEPGRAM_API.into()
}
fn default_deaf_after_secs() -> u64 {
    10
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            key_secret: default_key_secret(),
            stt_model: default_stt_model(),
            language: default_language(),
            tts_voice: default_tts_voice(),
            api_base: default_api_base(),
            deaf_after_secs: default_deaf_after_secs(),
            status: default_status(),
            greeting: default_greeting(),
            speak_tasks: default_status(),
            join_guard: default_status(),
            echo_cancel: default_status(),
            judge_unclear: default_status(),
        }
    }
}

impl VoiceConfig {
    /// Nothing set: `theseusd config` leaves the section out.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

impl crate::config::Config {
    /// `[voice]`: each name non-empty, and the API an http(s) address.
    pub(crate) fn validate_voice(&self) -> Result<()> {
        let v = &self.voice;
        for (key, value) in [
            ("key_secret", &v.key_secret),
            ("stt_model", &v.stt_model),
            ("language", &v.language),
            ("tts_voice", &v.tts_voice),
        ] {
            if value.trim().is_empty() {
                bail!("voice.{key} is empty");
            }
        }
        if v.deaf_after_secs == 0 {
            bail!("voice.deaf_after_secs = 0: a call needs time to hear (10 is the default)");
        }
        if !(v.api_base.starts_with("https://") || v.api_base.starts_with("http://")) {
            bail!(
                "voice.api_base = {:?} must be an http(s) address",
                v.api_base
            );
        }
        v.validate_flux()
    }

    /// The voice key's `[secrets]` name, when Theseus may read it: voice is
    /// on, or `[secrets]` holds an entry by that name. Harness-only.
    pub fn voice_key_secret(&self) -> Option<&str> {
        let v = &self.voice;
        (v.enabled || self.secrets.contains_key(&v.key_secret)).then_some(v.key_secret.as_str())
    }
}

/// Which way a speech call went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechKind {
    /// Speech to text: an utterance.
    Transcribed,
    /// Text to speech: a sentence.
    Synthesized,
}

impl SpeechKind {
    fn ledger(self) -> LedgerKind {
        match self {
            SpeechKind::Transcribed => LedgerKind::SpeechTranscribed,
            SpeechKind::Synthesized => LedgerKind::SpeechSynthesized,
        }
    }
}

/// A speech call (45b), as the binding books it.
#[derive(Debug, Clone)]
pub struct SpeechCall<'a> {
    pub kind: SpeechKind,
    pub provider: &'a str,
    pub model: &'a str,
    /// The audio heard, or made.
    pub audio: Duration,
    /// The characters heard, or made into speech.
    pub chars: usize,
    pub latency: Duration,
    /// The row's own words: the speaker, what was said.
    pub detail: Value,
}

impl SpeechCall<'_> {
    /// What it costs, when its model has a price.
    pub fn cost(&self) -> Option<Micros> {
        speech_price(self.provider, self.model).map(|p| p.cost_micros(self.audio, self.chars))
    }
}

/// What a booking did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booked {
    /// What the call cost, when its model has a price.
    pub cost: Option<Micros>,
    /// The execution it was booked to, when the session has one.
    pub execution: Option<String>,
}

impl Core {
    fn execution_of(&self, session_id: &str) -> Result<Option<String>> {
        Ok(self
            .store
            .get_session::<SessionRecord>(session_id)?
            .and_then(|r| r.execution_id))
    }

    /// Whether a speech call that would cost about `estimate` fits its
    /// session's spend limit now: what its execution may still reserve. A
    /// call that does not fit is not made, and the reason says how to go on.
    pub fn speech_fits(&self, session_id: &str, estimate: Micros) -> Result<(), String> {
        // The daemon's day ceiling first (theseus-kp20): no mode stops it.
        let ceiling = self.kernel.day_ceiling();
        if let Err(r) = ceiling.fits(ceiling.now(), estimate) {
            self.runner.day_refused(&r, "speech", Some(session_id));
            return Err(r.to_string());
        }
        let execution = self
            .execution_of(session_id)
            .map_err(|e| format!("reading the conversation: {e:#}"))?;
        let Some(e) = execution.and_then(|id| self.kernel.execution(&id).ok().flatten()) else {
            return Ok(());
        };
        let b = &e.budget;
        // A limit that notifies stops no speech (theseus-usei); a
        // conversation's counts its spend in the window (issue 75).
        if self.kernel.room(&e) >= estimate || self.kernel.overdraws(&e) {
            return Ok(());
        }
        let counts = match self.kernel.limit_window_ms(&e) {
            0 => String::new(),
            w => format!(" (it counts the last {})", theseus_kernel::window_words(w)),
        };
        Err(format!(
            "this conversation is at its spend limit ({} of {} spent): reset its spend to go on{counts}",
            crate::narrative::dollars(self.kernel.limit_spent(&e)),
            crate::narrative::dollars(b.limit_micros)
        ))
    }

    /// Book a speech call to its session after the call: its cost to the
    /// execution's spend, and its row (`speech.transcribed` or
    /// `speech.synthesized`), in one frame. A model with no price, or a
    /// session with no execution, gets its row alone, which says why.
    pub fn book_speech(&self, session_id: &str, call: &SpeechCall<'_>) -> Result<Booked> {
        let cost = call.cost();
        let mut data = json!({
            "provider": call.provider,
            "model": call.model,
            "seconds": (call.audio.as_secs_f64() * 1000.0).round() / 1000.0,
            "chars": call.chars,
            "latency_ms": call.latency.as_millis() as u64,
        });
        if let (Value::Object(m), Value::Object(d)) = (&mut data, &call.detail) {
            m.extend(d.clone());
        }
        let execution = self.execution_of(session_id)?;
        match (cost, &execution) {
            (Some(cost), Some(id)) => {
                self.kernel.book_spend(id, cost, call.kind.ledger(), data)?;
            }
            _ => {
                if let Some(c) = cost {
                    let ceiling = self.kernel.day_ceiling();
                    ceiling.book(ceiling.now(), c);
                }
                data["cost_usd"] = cost.map_or(Value::Null, |c| micros_to_usd(c).into());
                data["unbooked"] = match cost {
                    None => "no price for this model".into(),
                    Some(_) => "the conversation has no execution".into(),
                };
                self.binding_ledger(call.kind.ledger(), Some(session_id), data);
            }
        }
        Ok(Booked { cost, execution })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    /// A config with no `[voice]`, as the owner's note has none until he pastes
    /// one: voice is off, its key is no secret Theseus reads, and `theseusd config` says it is off.
    #[test]
    fn a_config_without_voice_has_it_off() {
        let cfg = Config::example();
        assert!(!cfg.voice.enabled);
        assert!(cfg.voice.is_default());
        assert_eq!(cfg.voice_key_secret(), None);
        let printed = toml::to_string(&cfg).unwrap();
        assert!(printed.contains("[voice]\nenabled = false\n"), "{printed}");
    }

    /// The switches a call reads are on in a config with no `[voice]` section
    /// (theseus-sa4m5): that config gets `VoiceConfig::default()`, not the
    /// serde field defaults the section's keys fall back to, so the two are held
    /// together here. `echo_cancel` once read false there, unseen by every test.
    #[test]
    fn a_config_without_voice_has_every_switch_on_as_the_section_would() {
        let none = Config::example().voice;
        for (name, on) in [
            ("join_guard", none.join_guard),
            ("echo_cancel", none.echo_cancel),
            ("judge_unclear", none.judge_unclear),
            ("speak_tasks", none.speak_tasks),
            ("status", none.status),
        ] {
            assert!(on, "{name} is on without a [voice] section");
        }
        assert_eq!(super::JUDGE_MS, 250);
        let (empty, _) = Config::parse(&format!("{}\n[voice]\n", Config::EXAMPLE_TOML)).unwrap();
        assert_eq!(empty.voice, none, "an empty section is the absent one");
    }

    #[test]
    fn a_voice_section_reads_and_each_key_is_optional() {
        let with = |section: &str| {
            Config::parse(&format!("{}\n{section}\n", Config::EXAMPLE_TOML)).map(|(c, _)| c)
        };
        let cfg = with("[voice]\nenabled = true").unwrap();
        assert!(cfg.voice.enabled);
        assert_eq!(cfg.voice.stt_model, "flux-general-en");
        assert_eq!(cfg.voice.language, "en-US");
        assert_eq!(cfg.voice.tts_voice, "aura-2-andromeda-en");
        assert_eq!(cfg.voice.api_base, super::DEEPGRAM_API);
        // On, its key is the harness's, whether or not [secrets] has it yet.
        assert_eq!(cfg.voice_key_secret(), Some("deepgram_api_key"));
        assert!(cfg.voice.echo_cancel, "on by default");
        let cfg = with("[voice]\necho_cancel = false").unwrap();
        assert!(!cfg.voice.echo_cancel);
        let cfg = with("[voice]\ntts_voice = \"aura-2-thalia-en\"\nlanguage = \"en-GB\"").unwrap();
        assert!(!cfg.voice.enabled);
        assert_eq!(
            (cfg.voice.tts_voice.as_str(), cfg.voice.language.as_str()),
            ("aura-2-thalia-en", "en-GB")
        );
        let e = with("[voice]\nstt_model = \" \"").unwrap_err();
        assert!(
            format!("{e:#}").contains("voice.stt_model is empty"),
            "{e:#}"
        );
        let e = with("[voice]\napi_base = \"ftp://example.invalid\"").unwrap_err();
        assert!(format!("{e:#}").contains("http(s)"), "{e:#}");
        assert!(
            with("[voice]\nvolume = 11").is_err(),
            "an unknown key fails"
        );
    }

    /// The judge of unclear transcripts is on at 250 ms by default, `judge_unclear
    /// = false` is its rollback (theseus-s3dwj), and its wait is the code's
    /// (issue 46): a file that still sets one loads with the key named retired.
    #[test]
    fn the_judge_of_unclear_transcripts_is_on_by_default_and_bounded() {
        let with = |section: &str| {
            Config::parse(&format!("{}\n{section}\n", Config::EXAMPLE_TOML)).map(|(c, _)| c)
        };
        let cfg = with("[voice]\nenabled = true").unwrap();
        assert_eq!((cfg.voice.judge_unclear, super::JUDGE_MS), (true, 250));
        let cfg = with("[voice]\njudge_unclear = false\njudge_ms = 400").unwrap();
        assert_eq!(
            (cfg.voice.judge_unclear, cfg.ignored_keys.len()),
            (false, 1)
        );
        for bad in ["0", "2001"] {
            let cfg = with(&format!("[voice]\njudge_ms = {bad}")).unwrap();
            assert!(
                cfg.ignored_keys.iter().any(|i| i.name == "voice.judge_ms"),
                "{bad}: {:?}",
                cfg.ignored_keys
            );
        }
    }

    /// The ledger rows of `kind` in the session, oldest first.
    fn rows(core: &Core, sid: &str, kind: &str) -> Vec<Value> {
        // A booking's row rides the next frame, or the store's own within a
        // second (theseus-ht8b): this reader is a test and wants it now.
        core.store.flush_waiting();
        let rows: Vec<(u64, crate::ledger::LedgerRow)> = core.store.ledger_tail(1000).unwrap();
        rows.into_iter()
            .filter(|(_, r)| r.kind == kind && r.session_id.as_deref() == Some(sid))
            .map(|(_, r)| r.data)
            .collect()
    }

    /// Speech is spend (45b): each call is booked to its session's
    /// execution after it, with its row and its cost from the code's prices;
    /// a call that would pass the limit does not fit, but one already made is
    /// booked in full; a model with no price gets its row alone.
    #[tokio::test]
    async fn speech_is_booked_to_its_session_and_a_call_past_the_limit_does_not_fit() {
        let d = tempfile::tempdir().unwrap();
        let mut cfg = Config::example();
        cfg.server.state_dir = d.path().to_string_lossy().into_owned();
        cfg.kernel.session_limit_usd = Some(0.001);
        cfg.kernel.spend_limit_mode = crate::config::SpendLimitMode::Ask;
        let store = crate::store::Store::open(&d.path().join("store")).unwrap();
        let model = std::sync::Arc::new(crate::provider::FakeProvider::scripted(vec![]));
        let core = Core::build(crate::rpc::Parts::for_tests(cfg, model, store)).unwrap();
        let sid = core
            .open_session(theseus_protocol::SessionOpenParams::default())
            .unwrap()
            .session_id;
        // 3 s heard on nova-3: 3,000 ms × 4,300 µ$ a minute / 60,000 = 215 µ$.
        let heard = SpeechCall {
            kind: SpeechKind::Transcribed,
            provider: "deepgram",
            model: "nova-3",
            audio: Duration::from_secs(3),
            chars: 41,
            latency: Duration::from_millis(250),
            detail: json!({"speaker": "7"}),
        };
        assert_eq!(heard.cost(), Some(215));
        assert_eq!(core.speech_fits(&sid, 215), Ok(()));
        let booked = core.book_speech(&sid, &heard).unwrap();
        assert_eq!(booked.cost, Some(215));
        let id = booked.execution.expect("the session's execution");
        let spent = |core: &Core| {
            core.kernel
                .execution(&id)
                .unwrap()
                .unwrap()
                .budget
                .spent_micros
        };
        assert_eq!(spent(&core), 215);
        let row = &rows(&core, &sid, "speech.transcribed")[0];
        assert_eq!(
            (
                row["model"].as_str(),
                row["seconds"].as_f64(),
                row["speaker"].as_str()
            ),
            (Some("nova-3"), Some(3.0), Some("7"))
        );
        assert_eq!(row["cost_usd"].as_f64(), Some(0.000215));
        assert_eq!(row["latency_ms"], 250);
        // 30 characters on Aura-2: 30 × 30 µ$ = 900 µ$, past the 785 left.
        let said = SpeechCall {
            kind: SpeechKind::Synthesized,
            provider: "deepgram",
            model: "aura-2-andromeda-en",
            audio: Duration::from_millis(1960),
            chars: 30,
            latency: Duration::from_millis(640),
            detail: json!({"what": "reply 0"}),
        };
        assert_eq!(said.cost(), Some(900));
        let refused = core.speech_fits(&sid, 900).unwrap_err();
        assert!(
            refused.contains("at its spend limit ($0.0002 of $0.001 spent)"),
            "{refused}"
        );
        // A call already made is booked in full: a real cost is never hidden.
        core.book_speech(&sid, &said).unwrap();
        assert_eq!(spent(&core), 1_115);
        assert_eq!(
            rows(&core, &sid, "speech.synthesized")[0]["spent_usd"].as_f64(),
            Some(0.001115)
        );
        // A model with no price: its row alone, saying so; nothing booked.
        let odd = SpeechCall {
            model: "whisper-9",
            ..heard
        };
        assert_eq!(core.book_speech(&sid, &odd).unwrap().cost, None);
        assert_eq!(spent(&core), 1_115);
        let row = &rows(&core, &sid, "speech.transcribed")[1];
        assert_eq!(row["unbooked"], "no price for this model");
        assert!(row["cost_usd"].is_null());
    }
}

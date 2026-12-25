//! The judge (M5, step 23a; design `m5-judgment.md` §2.1): where the core
//! asks Jev its typed questions, through `theseus-judge`, and records every
//! answer. In 23a one pack judges, `loop.v1`, in shadow: at each turn the
//! baseline ended with no tool calls, after the turn, and nothing acts on it.
//! In 25a two more, `classify.v1` and `role.v1`, judge each message a person
//! sends, in one request (`inbound`).
//! M6's 32c adds `rerank.v1` in shadow, after a turn's recall (`rerank`).
//!
//! - **Off the start path.** `JudgeService::new` reads nothing and sends
//!   nothing. The client, its breaker, and its sink's task are built by the
//!   first judgment, and the key is read from the secret board at each call
//!   (a key not yet settled skips the judgment: `no_key`).
//! - **Off the turn's path.** The turn's end spawns the judgment and returns
//!   ([`JudgeService::at_loop_end`]); everything else (the transcript's read,
//!   the state's build, its blob, the reservation, the call, the record) is
//!   the spawned task's. A slow, failing, or rate-limited Jev changes no
//!   turn's request bytes or result.
//! - **Recorded.** Every judgment, answered, skipped, or failed, is a
//!   `judge.call` row keyed by its id and scoped `judge:<pack id>`, written in
//!   the sink's batched frames (`sink`), with its state in a blob written
//!   before the row.
//! - **Priced, inside the shadow budget** (`spend`): an unpriced model is
//!   never called, and a judgment that would pass the day's limit is skipped
//!   and counted, never queued.
//! - **At the gate** (step 24, `gate`): the gate's pack, `security.v6` since
//!   issue 105 (v3's questions and issue 72's labels, `labels`, with their own
//!   act bars, `concealed` reworded), asked of every call that acts once the gate has
//!   decided; the call never waits on it. It is live as notices (`notice`,
//!   the owner's decision of 2026-10-04): after an open call it is sure was
//!   risky, the owner hears of it, under the `security` pack's brake; and
//!   after a call that ran unanswered with a label it is sure of, under the
//!   same rules on a day of their own. `security.v4` is unwired since issue
//!   77, `security.v3` since issue 72, and `security.v1` since
//!   theseus-rwpbg.6.

pub mod allow_said;
pub mod call_kind;
pub mod categorize;
pub mod compare;
pub mod content;
pub mod created;
pub mod defcon;
pub mod delay;
pub mod families;
pub mod filing;
pub mod focus;
pub mod gate;
pub mod heard;
pub mod inbound;
pub(crate) mod job;
pub mod labels;
pub mod ladder;
pub mod lineage;
pub mod loop_end;
pub mod mark;
pub mod notice;
pub mod offer;
mod one;
pub mod onto;
pub mod people;
pub mod quick;
pub mod rerank;
pub(crate) mod route_facts;
pub mod rubrics;
pub mod same_fault;
pub mod sink;
pub mod small_talk;
pub mod spend;
pub mod stop;
pub mod stuck;
pub mod task_words;
#[cfg(test)]
mod tests_ahead;
#[cfg(test)]
mod tests_content;
#[cfg(test)]
mod tests_heard;
#[cfg(test)]
mod tests_quotes;
#[cfg(test)]
mod tests_reserve;
#[cfg(test)]
mod tests_route_facts;
#[cfg(test)]
mod tests_warm_picks;
pub mod tool_picks;
pub mod undo;
pub mod warm;

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use serde_json::json;
use theseus_judge::breaker::{BreakerConfig, Status};
use theseus_judge::{
    Ask, ClientConfig, DecisionPoint, Input, JevClient, JevJudge, JevPrice, Judge, KeySource, Mode,
    Outcome, Pack, Recording, Urgency,
};
use theseus_protocol::judge::JudgeHealth;
use zeroize::Zeroizing;

use crate::config::{JudgeConfig, PackMode};
use crate::scrub::Scrubber;
use crate::secrets::SecretBoard;
use crate::store::Store;

pub use loop_end::LoopEnd;
pub use mark::Dispatch;
use spend::{Class, Reserve, ShadowBudget};

/// The packs this build wires in, and the line each stands at on the
/// ladder before a `pack.mode` row of its own (26a): every pack in shadow
/// but the three the owner put live on 2026-10-04, which the ladder adopts
/// as his promotions (`ladder::adopt`): the route pack (`route.v1` then,
/// `route.v2` from 2026-10-07, theseus-3okf, `route.v3` since that
/// evening, theseus-qe3v, and `route.v4` since 2026-10-11, theseus-p8dy),
/// `rerank.v1`, and
/// the gate's security pack (`security.v3` then, `security.v4` from issue
/// 72, `security.v5` from issue 77, `security.v6` since issue 105) as notices while its
/// `[judge.packs."<pack>"] notices` is on
/// ([`crate::config::JudgeConfig::mode_of`]); and `loop.v1`, live at a
/// turn's stop while `[judge] stop_nudge` is on (`stop`, theseus-fh0u, the
/// owner's D8 of 2026-10-10: live, not shadow).
pub const WIRED: &[(&str, PackMode)] = &[
    (LOOP_PACK, PackMode::Live),
    (gate::SECURITY_PACK, PackMode::Live),
    (inbound::CLASSIFY_PACK, PackMode::Live),
    (inbound::SPLIT_PACK, PackMode::Shadow),
    (inbound::ROUTE_PACK, PackMode::Live),
    (inbound::DIRECTIVE_PACK, PackMode::Live),
    (onto::ONTO_PACK, PackMode::Live),
    (onto::judged::SAME_PACK, PackMode::Live),
    (onto::judged::SPLIT_PACK, PackMode::Live),
    (onto::judged::KIND_PACK, PackMode::Live),
    (onto::judged::NAME_PACK, PackMode::Live),
    (categorize::PACK, PackMode::Shadow),
    (rerank::RERANK_PACK, PackMode::Live),
    (families::FAMILIES_PACK, PackMode::Live),
    // Which tools a message needs (issue 137): live on landing, the owner's word of 2026-12-19.
    (tool_picks::PACK, PackMode::Live),
    (compare::COMPARE_PACK, PackMode::Shadow),
    (heard::PACK, PackMode::Live),
    (people::PACK, PackMode::Live),
    (people::seen::SEEN_PACK, PackMode::Live),
    (content::PACK, PackMode::Live),
    (delay::PACK, PackMode::Live),
    // The reversibility classifier (theseus-p5kln): live is the owner's own
    // word, 2026-11-12, "i would like it wired and switched on". `[judge]
    // reversibility = false` lowers it to shadow without a build.
    (undo::PACK_NAME, PackMode::Live),
    // DEFCON's judge (issue 87): it notifies only, and nothing reads its answer but the display, under the floor.
    (defcon::PACK, PackMode::Live),
    // What a program call does beyond this machine (issue 98): a steering line, and the groups the owner allows.
    // It lowers nothing by itself; `[judge.packs."call_kind.v1"] rung = "off"` turns both off without a build.
    (call_kind::PACK, PackMode::Live),
    // Whether a turn whose checks keep failing is getting anywhere (issue 174): it decides from the day it lands,
    // in the place of a comparison of the failures' words.
    (stuck::PACK, PackMode::Live),
    // Which project a new task of his belongs to (issue 157): it decides from the day it lands, and each move has its Undo.
    (filing::PACK, PackMode::Live),
    // Whether the shared Theseus has a fix already (issue 160): asked before one is built here.
    (same_fault::PACK, PackMode::Live),
];

/// Whether `name` is `root` itself or a version learned or drafted in `root`'s classification (numbered in the
/// learned range), which a point asks in `root`'s place while it is placed there (issue 118): code reads such a
/// version's answers as it reads the root's. An older shipped version (security.v5 beside security.v6) is not the root.
pub fn of_root(name: &str, root: &str) -> bool {
    if name == root {
        return true;
    }
    let (Some((id, v)), Some((rid, _))) = (name.rsplit_once(".v"), root.rsplit_once(".v")) else {
        return false;
    };
    id == rid
        && v.parse::<u32>()
            .is_ok_and(theseus_judge::propose::is_learned)
}

/// Whether code reads `j`'s answers as `root`'s: a judgment of the root itself, as always, or of a version DRAFTED
/// from the classifications tool in its place ([`of_root`], `context.drafted`) that the owner's press made act (a
/// canary or live). A drafted version placed in shadow is asked and recorded, never read (bundle 246, review r1). A
/// version the nightly learning loop wrote and moved is read by nothing, as before bundle 246: the loop moves its own
/// versions without the owner, so they never act through this.
pub fn reads_as(j: &theseus_judge::Judgment, root: &str) -> bool {
    j.pack == root
        || (of_root(&j.pack, root)
            && j.mode != theseus_judge::Mode::Shadow
            && j.context["drafted"] == true)
}

/// The roots a point asks in their place (issue 118, bundle 246): for each, the point asks the version standing in
/// its place, else the root itself (`JudgeService::placed` at the seven points that asked placed versions before,
/// `placed_draft`, a version drafted on the owner's turn, at the rest), and code reads a drafted one's answers as
/// the root's once it acts ([`reads_as`]). So a version drafted from the classifications tool
/// can stand in any of these places, the owner's press deciding when it acts. The build's other classifications
/// (`citation.v1`, `precedence.v1`, the probe, and older shipped versions) are asked at no point.
pub const ASKED_IN_PLACE: [&str; 32] = [
    inbound::CLASSIFY_PACK,
    inbound::ROUTE_PACK,
    inbound::EFFORT_PACK,
    inbound::WORK_PACK,
    inbound::DIRECTIVE_PACK,
    inbound::SPLIT_PACK,
    onto::ONTO_PACK,
    focus::FOCUS_PACK,
    families::FAMILIES_PACK,
    tool_picks::PACK,
    gate::SECURITY_PACK,
    allow_said::PACK,
    call_kind::PACK,
    task_words::PACK,
    filing::PACK,
    crate::config::UNDO_PACK,
    content::PACK,
    LOOP_PACK,
    stuck::PACK,
    same_fault::PACK,
    categorize::PACK,
    people::PACK,
    people::seen::SEEN_PACK,
    rerank::RERANK_PACK,
    onto::judged::SAME_PACK,
    onto::judged::SPLIT_PACK,
    onto::judged::KIND_PACK,
    onto::judged::NAME_PACK,
    compare::COMPARE_PACK,
    heard::PACK,
    delay::PACK,
    defcon::PACK,
];

/// The mode `WIRED` gives `pack` (shadow for one it does not list).
pub fn wired_mode(pack: &str) -> PackMode {
    WIRED
        .iter()
        .find(|(p, _)| *p == pack)
        .map_or(PackMode::Shadow, |(_, m)| *m)
}

/// JUDGE_STOP (§2.4), at `loop_end`: `loop.v3` since issue 174, which asks what
/// three lists of phrases read before: a promise, a re-ask, a doubt.
pub const LOOP_PACK: &str = "loop.v3";

/// The sink writes its frame at most this long after a judgment lands.
pub const FLUSH_EVERY: Duration = Duration::from_secs(2);

/// The key, read from the secret board at each call: the daemon settles
/// secrets after it serves.
struct BoardKey {
    secrets: Arc<SecretBoard>,
    name: String,
}

impl KeySource for BoardKey {
    fn key(&self) -> Option<Zeroizing<String>> {
        let s = self.secrets.get(&self.name)?;
        let k = s.expose().trim();
        (!k.is_empty()).then(|| Zeroizing::new(k.to_string()))
    }
}

/// The core's scrubber, as the builders take it: every state is scrubbed of
/// the board's values (verbatim and encoded; no shape is guessed) before it
/// leaves.
struct ScrubWith(Arc<Scrubber>);

impl theseus_judge::Scrub for ScrubWith {
    fn scrub(&self, text: &str) -> String {
        self.0.scrub(text).0
    }
}

/// What the first judgment builds: the judge (client, breaker, and the
/// recording that hands each judgment to the sink). It holds no store.
pub(crate) struct Built {
    judge: Recording<JevJudge, sink::Channel>,
}

impl Built {
    /// The judge's client and breaker, unrecorded: the owner's runs (25d)
    /// write their own rows, in their own frames and scopes.
    pub(crate) fn jev(&self) -> &JevJudge {
        self.judge.inner()
    }
}

pub struct JudgeService {
    cfg: JudgeConfig,
    store: Store,
    secrets: Arc<SecretBoard>,
    scrubber: Arc<Scrubber>,
    budget: ShadowBudget,
    built: OnceLock<Arc<Built>>,
    flush: Duration,
    prices: BTreeMap<String, JevPrice>,
    /// Judgments minted at their dispatch whose rows the sink has not yet
    /// written (or that never went out): a press finds them here first.
    pending: Mutex<HashSet<String>>,
    /// The states of the judgments a turn waits on, by blob digest, until
    /// the sink writes each blob just before the first row naming it
    /// (theseus-otny): its two syncs stay off the call's path.
    staged_blobs: Mutex<std::collections::HashMap<String, Arc<[u8]>>>,
    /// Held while staged blobs are written (`write_staged_blobs`).
    blob_puts: Mutex<()>,
    /// Held while the budget's record is raised and written (`reserve`,
    /// the sink's frame): a reservation that fits a block raised by another
    /// finds it written (theseus-xkbs).
    blocks: Mutex<()>,
    /// `categorize.v1`'s point (28b): the core it reads, and its decisions.
    categorize: categorize::Point,
    /// `people.v1`'s live point (theseus-wy7y): its decisions.
    pub(crate) people: people::live::Point,
    /// `content.v2`'s queues, one a session (theseus-9ymz0).
    pub(crate) content: content::Point,
    /// The card's exchange-end observer: its decisions (theseus-6f8t0).
    pub(crate) observing: crate::card::observe::Point,
    rerank_deadline: rerank::RerankDeadline,
    /// Route verdicts sent on to their turns, for a test that waits for one to
    /// have come before it lets the turn go on (theseus-1b2zm).
    #[cfg(test)]
    pub(crate) route_answers: std::sync::atomic::AtomicU64,
    /// `focus.v1` is asked in this test (issue 107). Off by default in tests: its shadow request would be one
    /// more call for every test that counts a point's requests or questions, and the tests that are about it
    /// turn it on ([`Self::focus_in_tests`]).
    #[cfg(test)]
    pub(crate) focus_tests: std::sync::atomic::AtomicBool,
    /// How long each model's prompt cache lives (`route_facts::CacheTtls`): the
    /// route facts name no warm model past it (route.v13). The core sets it from
    /// its config ([`Self::set_cache_ttls`]); a service built without one keeps
    /// the default TTL for every model.
    cache_ttls: std::sync::RwLock<route_facts::CacheTtls>,
    /// Set by a test of a pinned turn's record: the turn waits for its verdict
    /// as a live one does, so the verdict is in when the record is made, and
    /// the test never rests on a verdict beating the compile (theseus-fpvn8).
    /// Nothing but a test sets it.
    pins_wait: std::sync::atomic::AtomicBool,
    /// `route.v1` verdicts that came after their turn's wait, by session:
    /// each applies from the session's next message (25e).
    late: Mutex<std::collections::HashMap<String, crate::routing::Verdict>>,
    /// Each session's last routed turn, when and on what profile: a pin of
    /// another profile within 10 minutes after it is `route.v1`'s ladder
    /// event (26a's `pins_per_day`). In memory, as `late` is.
    routed: Mutex<std::collections::HashMap<String, (u64, String)>>,
    /// The route pack's `model` answers, every option's probability in the question's order, by judgment id,
    /// the newest [`inbound::ODDS_KEPT`]: what `route.decided` copies beside its pick (issue 101, part 2), so
    /// "why this model?" is answered from the ledger alone. In memory, as `late` is: the judgment's own row
    /// holds the same numbers durably, and a row whose judgment fell out of this list says none.
    odds: Mutex<std::collections::VecDeque<(String, inbound::Odds)>>,
    /// Turns whose message `classify.v3` found to be deferrable work, each
    /// with its brief, until the turn's reply takes it; and the replies
    /// written before their batch landed (theseus-bh3t.5, `offer.rs`).
    offers: Mutex<offer::Book>,
    /// `onto.v1`'s footers and naming calls (theseus-xzxqv).
    pub(crate) onto: onto::Point,
    /// The owner's corrections of routing, and the live layer (theseus-q31l).
    pub corrections: crate::correction::Corrections,
    /// A test's judge in Jev's place for the rerank (a channel for Jev).
    #[cfg(test)]
    rerank_judge: OnceLock<Arc<dyn Judge>>,
    /// A test's pack in a name's place (`stand_in`): a test's route pack
    /// takes `ROUTE_PACK`'s name, so every name the daemon compares keeps
    /// meaning what it means.
    #[cfg(test)]
    stand_ins: Mutex<BTreeMap<String, Arc<Pack>>>,
    /// The gate pack's notices' brake (`notice`): today's notices and
    /// noise labels, and a pause, of `risky`'s notices and of the labels'.
    brake: notice::Brake,
    me: Weak<JudgeService>,
    /// Where the judge's facts say their sentences, and their metrics go
    /// (23b): set by the core as it builds, and as its telemetry is built.
    narrator: OnceLock<Arc<crate::narrative::Narrator>>,
    telemetry: OnceLock<crate::telemetry::Telemetry>,
    /// Each pack's mode (26a): read at the first read after serving, then
    /// kept.
    ladder: ladder::Ladder,
    /// Learned versions (25f), read with the ladder, then kept.
    lineage: lineage::Lineage,
    /// Classifications created at run time (issue 118), read with the ladder, then kept.
    created: created::Asked,
    /// The daemon's running turns: the sink writes between them
    /// (theseus-0j2.8; `sink::run`).
    between: OnceLock<Arc<crate::memory_pass::turns::Turns>>,
    /// The judgments settled and not yet written (`sink::Queue`): the
    /// sink's writer takes its frames from it, and a clean stop the rest.
    queue: Arc<sink::Queue>,
    /// Held by the one run of the history filed under topics (issue 46;
    /// `onto::history`): a second is refused while it goes.
    history: tokio::sync::Mutex<()>,
    /// The history's answers received and not yet written, by turn, each
    /// with its judgment's id (issue 46; `onto::history`): kept across a run
    /// that returned before its row was written, so a new run waits for
    /// them, or is refused, and never asks the same exchange again. An
    /// entry goes once its id has left `pending`: its row is written.
    history_unwritten: Mutex<std::collections::HashMap<String, String>>,
    /// A test's wait for a stop's and a stall's answer, so a loaded host loses no verdict; else unset.
    pub(crate) stop_wait: OnceLock<Duration>,
    /// A test's shorter bounds for the sink's waits.
    #[cfg(test)]
    pub(crate) sink_timing: OnceLock<crate::memory_pass::Timing>,
    /// A test's shorter bounds for the history's waits: for its answer's
    /// row, and a new run's for an earlier run's rows.
    #[cfg(test)]
    pub(crate) history_bounds: OnceLock<(Duration, Duration)>,
    /// A test's client that cannot be built (`built` fails as a failed
    /// build fails).
    #[cfg(test)]
    pub(crate) unbuilt: std::sync::atomic::AtomicBool,
}

impl JudgeService {
    /// The most a turn waits at a stop or a stall for the judge's answer (`stop::WAIT`).
    pub(crate) fn stop_wait(&self) -> Duration {
        self.stop_wait.get().copied().unwrap_or(stop::WAIT)
    }

    /// How long `model`'s prompt cache lives, for the route facts (route.v13).
    pub(crate) fn cache_ttl_for(&self, model: Option<&str>) -> u64 {
        self.cache_ttls
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .of(model)
    }

    /// How long a session's conversation cache on `model` lives, for its
    /// warmth (route.v13): the model's TTL ([`Self::cache_ttl_for`]), and at
    /// most five minutes in a task's session, whose conversation is cached for
    /// five minutes whatever its profile says (`RequestSpec::conversation_ttl`).
    /// The route facts and the turn's warm-cache guard both read it.
    pub(crate) fn warm_ttl(&self, model: Option<&str>, task: bool) -> u64 {
        let ttl = self.cache_ttl_for(model);
        if task {
            ttl.min(crate::config::CacheTtl::FiveMinutes.ms())
        } else {
            ttl
        }
    }

    /// A test's cache lifetime for every model, in ms: short enough that a
    /// session's cache goes cold between two turns (issue 106's tests).
    #[cfg(test)]
    pub(crate) fn set_cache_ttl_ms(&self, ms: u64) {
        *self
            .cache_ttls
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = route_facts::CacheTtls {
            global_ms: ms,
            by_model: Default::default(),
        };
    }

    /// The config's cache lifetimes, which the route facts read (route.v13):
    /// `[cache] ttl`, and each model's shortest among the profiles that run it.
    pub fn set_cache_ttls(&self, cfg: &crate::Config) {
        let table = route_facts::CacheTtls::of_config(cfg);
        *self
            .cache_ttls
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = table;
    }

    /// The service, built with the core: nothing read, built, or sent.
    pub fn new(
        cfg: JudgeConfig,
        store: Store,
        secrets: Arc<SecretBoard>,
        scrubber: Arc<Scrubber>,
    ) -> Arc<Self> {
        Self::with_parts(
            cfg,
            store,
            secrets,
            scrubber,
            FLUSH_EVERY,
            crate::catalog::judge_prices(),
        )
    }

    /// The same, with the sink's window and the prices (tests shorten the
    /// one and empty the other).
    pub fn with_parts(
        cfg: JudgeConfig,
        store: Store,
        secrets: Arc<SecretBoard>,
        scrubber: Arc<Scrubber>,
        flush: Duration,
        prices: BTreeMap<String, JevPrice>,
    ) -> Arc<Self> {
        let budget = ShadowBudget::new(cfg.shadow_limit_usd_per_day);
        let ladder = ladder::Ladder::new(store.clone());
        Arc::new_cyclic(|me| Self {
            cfg,
            ladder,
            lineage: lineage::Lineage::default(),
            created: created::Asked::default(),
            store,
            secrets,
            scrubber,
            budget,
            built: OnceLock::new(),
            flush,
            prices,
            pending: Mutex::new(HashSet::new()),
            staged_blobs: Mutex::default(),
            blob_puts: Mutex::default(),
            blocks: Mutex::default(),
            categorize: Default::default(),
            people: Default::default(),
            observing: Default::default(),
            content: Default::default(),
            rerank_deadline: rerank::RerankDeadline::default(),
            #[cfg(test)]
            route_answers: Default::default(),
            pins_wait: Default::default(),
            cache_ttls: std::sync::RwLock::new(route_facts::CacheTtls {
                global_ms: crate::config::CacheTtl::default().ms(),
                by_model: Default::default(),
            }),
            late: Mutex::default(),
            routed: Mutex::default(),
            odds: Mutex::default(),
            offers: Mutex::default(),
            onto: onto::Point::default(),
            corrections: Default::default(),
            #[cfg(test)]
            rerank_judge: OnceLock::new(),
            #[cfg(test)]
            stand_ins: Mutex::default(),
            brake: notice::Brake::default(),
            me: me.clone(),
            narrator: OnceLock::new(),
            telemetry: OnceLock::new(),
            between: OnceLock::new(),
            queue: Arc::default(),
            history: tokio::sync::Mutex::new(()),
            history_unwritten: Mutex::default(),
            stop_wait: OnceLock::new(),
            #[cfg(test)]
            sink_timing: OnceLock::new(),
            #[cfg(test)]
            history_bounds: OnceLock::new(),
            #[cfg(test)]
            unbuilt: Default::default(),
            #[cfg(test)]
            focus_tests: Default::default(),
        })
    }

    /// `focus.v1` is asked from here on in this test (issue 107).
    #[cfg(test)]
    pub(crate) fn focus_in_tests(&self) {
        self.focus_tests
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// A test's judge in Jev's place for the rerank's call.
    #[cfg(test)]
    pub(crate) fn rerank_with(&self, judge: Arc<dyn Judge>) {
        let _ = self.rerank_judge.set(judge);
    }

    /// The narrative the judge's facts speak in (the core's).
    pub fn narrate_to(&self, narrator: Arc<crate::narrative::Narrator>) {
        let _ = self.narrator.set(narrator);
        let me = self.me.clone();
        self.ladder.say_to(Arc::new(move |row| {
            if let Some(svc) = me.upgrade() {
                svc.announce(None, None, &crate::fact::ladder::PackModeSet { row });
            }
        }));
    }

    /// The ladder (26a): each pack version's mode.
    pub fn ladder(&self) -> &ladder::Ladder {
        &self.ladder
    }

    /// The warm read (theseus-289c): the ladder and the learned versions,
    /// read now on the caller's thread, and nothing written (the adoptions
    /// are `Ladder::adopt`'s). `Core::warm_ladder` runs it after serving on
    /// the blocking pool; an RPC or a test that needs the read ladder at
    /// once may call it.
    pub fn read_ladder(&self) {
        self.ladder.read();
        self.lineage.read(&self.store);
        self.created.read(&self.store);
    }

    /// The classifications created at run time (issue 118): what each point asks of them.
    pub fn created(&self) -> &created::Asked {
        &self.created
    }

    /// Whether the warm read has happened: until it has, every point
    /// answers from the wired lines and the roots, reading nothing.
    pub fn ladder_read(&self) -> bool {
        self.ladder.is_loaded() && self.lineage.is_loaded()
    }

    /// What `pack` does in `session` (26a): off, shadow, or live, and the
    /// arm its judgment records. Every point asks this one function. The
    /// ladder's mode under the config's ceiling (`mode_of`: it lowers, never
    /// raises); a canary acts in its canary arm and judges the control in
    /// shadow.
    pub fn mode_for(&self, pack: &str, session: &str) -> ladder::Given {
        if !self.cfg.enabled {
            return ladder::Given::OFF;
        }
        let given = self.ladder.given(&self.cfg, pack, session);
        self.capped_by_root(pack, given)
    }

    /// Whether `pack` is on at all (`mode_for`, whose `off` is no session's).
    pub fn pack_on(&self, pack: &str) -> bool {
        self.mode_for(pack, "").on()
    }

    /// The mode a judgment of `pack` is asked in, its arm written into its
    /// context beside the session the context names.
    pub fn ask_mode(&self, pack: &str, context: &mut serde_json::Value) -> Mode {
        let session = context["session"].as_str().unwrap_or_default().to_string();
        let given = self.mode_for(pack, &session);
        let drafted = self.drafted(pack);
        if let Some(o) = context.as_object_mut() {
            o.insert("pack_arm".into(), json!(given.arm.as_str()));
            if drafted {
                o.insert("drafted".into(), json!(true));
            }
        }
        given.judge_mode()
    }

    /// Whether `pack` is a version drafted from the classifications tool on the owner's own turn (issue 118), which
    /// stands anywhere only by his press. Its judgments say so (`context.drafted`), and code reads them as its root's
    /// once they act ([`reads_as`]); a version the learning loop wrote is read by nothing, as ever.
    pub fn drafted(&self, pack: &str) -> bool {
        theseus_judge::pack::by_name(pack).is_none()
            && self
                .lineage
                .get(&self.store, pack)
                .is_some_and(|l| l.proposal.starts_with(lineage::DRAFTED_ON))
    }

    /// Today, the ladder's local day (`2026-10-04`).
    pub fn today(&self) -> String {
        spend::local_day(self.ladder.now())
    }

    /// An operator's label on one of `pack`'s judgments, as its rules count
    /// it: a label in words (`noise`, `useful`, `wrong role`) only.
    pub fn land_label(&self, pack: &str, label: &serde_json::Value) {
        if let Some(l) = label.as_str() {
            let day = self.today();
            self.land(
                pack,
                theseus_judge::learn::CanaryEvent::Label {
                    day,
                    label: l.into(),
                },
            );
        }
    }

    /// An event `pack`'s rollback rules count (26a): kept, then the rules
    /// checked. Nothing with the judge off.
    pub fn land(&self, pack: &str, event: theseus_judge::learn::CanaryEvent) {
        if self.cfg.enabled {
            self.ladder.land(pack, event);
        }
    }

    /// The telemetry its metrics go to, once the core has built it.
    pub fn export_to(&self, telemetry: crate::telemetry::Telemetry) {
        let _ = self.telemetry.set(telemetry);
    }

    /// Say a fact whose row is written: its sentences, as `session`'s and
    /// `turn`'s (none: the judge's own), to no one's notification.
    pub(crate) fn announce<F: crate::fact::Fact>(
        &self,
        session: Option<&str>,
        turn: Option<&str>,
        f: &F,
    ) {
        if let Some(n) = self.narrator.get() {
            self.rec(n, session, turn).announce(f);
        }
    }

    fn rec<'a>(
        &'a self,
        narrator: &'a crate::narrative::Narrator,
        session: Option<&'a str>,
        turn: Option<&'a str>,
    ) -> crate::fact::Rec<'a> {
        crate::fact::Rec {
            narrator,
            session,
            turn,
            to: crate::fact::To::Nobody,
            store: &self.store,
        }
    }

    pub fn config(&self) -> &JudgeConfig {
        &self.cfg
    }

    /// The client, the breaker, and the sink's task, on the first judgment.
    /// The client's config: `[judge]`'s, with the share of permits kept back
    /// for awaited calls (`Urgency::Awaited`).
    fn client_config(&self) -> ClientConfig {
        ClientConfig {
            api_base: self.cfg.api_base.clone(),
            connect: Duration::from_secs(self.cfg.connect_secs),
            total: Duration::from_secs(self.cfg.total_secs),
            max_in_flight: self.cfg.max_in_flight,
            // With content judging off, or the pack itself off, nothing
            // makes an awaited call, so a share kept back would sit idle
            // against every other call (theseus-prejoin-k, review K's K-5).
            reserved: (self.content_is_off()
                || !self.pack_on(&self.placed_draft(content::PACK, "")))
            .then_some(0),
        }
    }

    fn built(&self) -> anyhow::Result<Arc<Built>> {
        #[cfg(test)]
        if self.unbuilt.load(std::sync::atomic::Ordering::SeqCst) {
            anyhow::bail!("a test's client that is not built");
        }
        if let Some(b) = self.built.get() {
            return Ok(b.clone());
        }
        let client = JevClient::new(
            self.client_config(),
            Arc::new(BoardKey {
                secrets: self.secrets.clone(),
                name: self.cfg.key_secret.clone(),
            }),
        )?;
        // Rerank's failures and timeouts move only its own breaker (32d):
        // five slow answers in a row stop no other pack.
        let judge = JevJudge::new(client, self.prices.clone(), BreakerConfig::default())
            .with_breaker(
                rerank::BREAKER,
                &[rerank::RERANK_PACK],
                BreakerConfig::default(),
            );
        let channel = sink::Channel::new(self.queue.clone());
        let b = Arc::new(Built {
            judge: Recording::new(judge, channel),
        });
        if self.built.set(b.clone()).is_ok() {
            tokio::spawn(sink::run(self.queue.clone(), self.me.clone(), self.flush));
        }
        Ok(self.built.get().cloned().unwrap_or(b))
    }

    /// The client, the breaker, and the sink's task, built as the first
    /// judgment builds them: for the owner's runs (25d).
    pub(crate) fn jev(&self) -> anyhow::Result<Arc<Built>> {
        self.built()
    }

    /// The scrubber every state is built with.
    pub(crate) fn scrub(&self) -> impl theseus_judge::Scrub {
        ScrubWith(self.scrubber.clone())
    }

    /// Whether `loop.v1` judges a turn that ended so, decided before its
    /// last frame (23b): pure, from the config, the pack's sample, and the
    /// turn's id, with the judgment's id minted now. `None`: not judged.
    pub fn plan_loop_end(
        &self,
        stop_reason: &str,
        turn_id: &str,
        session_id: &str,
    ) -> Option<Dispatch> {
        if stop_reason != "no_tool_calls" {
            return None;
        }
        let (d, share) = self.loop_dispatch(session_id)?;
        sampled(turn_id, share).then_some(d)
    }

    /// The loop pack's dispatch in `session_id` as its mode stands, and the share of turns it judges in shadow, which
    /// says nothing of one that acts.
    fn loop_dispatch(&self, session_id: &str) -> Option<(Dispatch, f64)> {
        // The version standing in loop.v1's place (25f).
        let name = self.placed(LOOP_PACK, session_id);
        let given = self.mode_for(&name, session_id);
        if !given.on() {
            return None;
        }
        let pack = self.pack(&name)?;
        let d = Dispatch::new(&name, "loop_end", given.judge_mode());
        Some((d, self.cfg.sample_of(LOOP_PACK, pack.sample)))
    }

    /// Mark the turn's trace with `loop.v1`'s dispatch, when it judges the
    /// turn: at its end, before its last frame, which carries the trace. The
    /// judgment is spawned after that frame (`after_turn`), with this id.
    /// A stop the turn judged live (`judged`, `stop`) is not judged again;
    /// after the turn nothing acts, so the mark says shadow.
    pub fn mark_turn_end(
        &self,
        trace: &mut crate::trace::Trace,
        res: &theseus_protocol::TurnSubmitResult,
        task: bool,
        judged: bool,
    ) {
        let planned = self.plan_loop_end(&res.stop_reason, &res.turn_id, &res.session_id);
        if let Some(mut d) = planned.filter(|_| !judged) {
            d.mode = Mode::Shadow;
            let class = loop_end::class(task, res.tool_calls);
            d.mark(
                trace,
                json!({"loop": res.loops.saturating_sub(1), "class": class}),
            );
        }
    }

    /// A turn that ended: one the baseline ended with no tool calls goes to
    /// `loop.v1` (`at_loop_end`), with the id its trace's mark names, and a
    /// conversation's to `categorize.v1`'s decision (`at_exchange_end`, 28b);
    /// any other is not judged.
    pub fn after_turn(&self, res: &theseus_protocol::TurnSubmitResult, task: bool) {
        if res.stop_reason != "no_tool_calls" {
            return;
        }
        self.at_exchange_end(
            categorize::ExchangeEnd {
                session_id: res.session_id.clone(),
                execution_id: res.execution_id.clone().unwrap_or_default(),
                turn_id: res.turn_id.clone(),
            },
            task,
        );
        // The last stop's mark: one judged live at the stop (`stop::POINT`)
        // is not judged again.
        let last = res
            .trace
            .as_ref()
            .map(mark::marks)
            .unwrap_or_default()
            .into_iter()
            .rfind(|d| d.point == "loop_end" || d.point == stop::POINT);
        if last.as_ref().is_some_and(|d| d.point == stop::POINT) {
            return;
        }
        let marked = last.filter(|d| of_root(&d.pack, LOOP_PACK)).map(|d| d.id);
        self.at_loop_end(
            LoopEnd {
                session_id: res.session_id.clone(),
                execution_id: res.execution_id.clone().unwrap_or_default(),
                turn_id: res.turn_id.clone(),
                task,
                output: res.output.clone(),
                loops: res.loops,
                cost_usd: res.cost_usd,
                tool_calls: res.tool_calls,
                agreed: None,
            },
            marked,
        );
    }

    /// A turn the baseline ended with no tool calls: `loop.v1` judges it in
    /// shadow, in a task of its own, as `id` when the turn's trace marked one
    /// (else a fresh id). Returns at once, whatever Jev does.
    pub fn at_loop_end(&self, end: LoopEnd, id: Option<String>) {
        let Some(d) = self.plan_loop_end("no_tool_calls", &end.turn_id, &end.session_id) else {
            return;
        };
        let Some(pack) = self.pack(&d.pack) else {
            return;
        };
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        rt.spawn(judge_loop(self.me.clone(), pack, end, id.unwrap_or(d.id)));
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn pending_insert(&self, ids: impl IntoIterator<Item = String>) {
        self.pending().extend(ids);
    }

    fn pending_has(&self, id: &str) -> bool {
        self.pending().contains(id)
    }

    fn pending_remove(&self, ids: &[String]) {
        let mut p = self.pending();
        for id in ids {
            p.remove(id);
        }
    }

    /// The blocking half before the call: the transcript's read, the state's
    /// build and blob, and the reservation. `None`: nothing to send.
    fn prepare_loop(&self, pack: Arc<Pack>, end: &LoopEnd, id: String) -> Option<Prepared> {
        let (state, blob) = self.loop_state(&pack, end)?;
        let built = self
            .built()
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the Jev client was not built"))
            .ok()?;
        let mut context = json!({
            "session": end.session_id, "execution": end.execution_id, "turn": end.turn_id,
            "loops": end.loops, "baseline": "until_no_tool_calls", "decision": "no_tool_calls",
            "class": end.class(), "blob": blob, "on_path_ms": 0,
        });
        // The arm in its context; after the turn nothing acts (theseus-fh0u).
        let _ = self.ask_mode(&pack.name(), &mut context);
        let mut ask = Ask::new(pack, &state, Mode::Shadow, context);
        ask.id = Some(id);
        let need = built
            .judge
            .inner()
            .reserve_micros(std::slice::from_ref(&ask))
            .unwrap_or(0);
        Some(Prepared { built, ask, need })
    }

    /// `loop.v1`'s state from the session's nodes, scrubbed and capped, and
    /// its blob, written before any row names it.
    fn loop_state(&self, pack: &Pack, end: &LoopEnd) -> Option<(theseus_judge::Prepared, String)> {
        let nodes: Vec<_> = self
            .store
            .session_nodes(&end.session_id)
            .map_err(|e| tracing::warn!(error = %format!("{e:#}"), "judge: the session's nodes were not read"))
            .ok()?
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        let input = Input::Loop(loop_end::input(
            &nodes,
            end,
            theseus_protocol::now_unix_ms(),
        ));
        let scrub = ScrubWith(self.scrubber.clone());
        let state = theseus_judge::prepare(pack, &input, &scrub).ok()?;
        self.created_beside(pack, &input, &end.session_id, &end.turn_id);
        let blob = self
            .store
            .blobs()
            .put(state.state.json.as_bytes())
            .map_err(|e| tracing::warn!(error = %e, "judge: the state's blob was not written; not judged"))
            .ok()?;
        Some((state, blob))
    }

    /// Reserve `need` from the shadow budget, writing what the reservation
    /// asks for (a new block, a crash's booked rest, the day's pause) first,
    /// at once: a gate's judgment, whose notice never waits for its turn's
    /// end (theseus-xkbs). A judgment
    /// no turn waits on reserves between turns instead ([`reserve_between`]).
    /// False: paused at the limit, or the frame was not written.
    fn reserve(&self, today: &str, need: theseus_judge::price::Micros, class: Class) -> bool {
        let _blocks = self.blocks.lock().unwrap_or_else(|e| e.into_inner());
        let (granted, records, said) = match self.budget.reserve(&self.store, today, need, class) {
            Reserve::Granted(r, s) => (true, r, s),
            Reserve::Paused(r, s) => (false, r, s),
        };
        if records.is_empty() {
            return granted;
        }
        match self.write_budget(&records, &said) {
            true => granted,
            false => {
                if granted {
                    self.budget.settle(today, need, 0, false, false);
                }
                false
            }
        }
    }

    /// The budget's frame (a new block, a crash's booked rest, the day's
    /// pause), then its sentences. False: not written.
    fn write_budget(&self, records: &[theseus_store::NewRecord], said: &[spend::Said]) -> bool {
        match self.store.append(records) {
            Ok(_) => {
                if let Some(n) = self.narrator.get() {
                    let rec = self.rec(n, None, None);
                    said.iter().for_each(|s| s.announce(&rec));
                }
                self.rule_told(said);
                true
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge: the budget's frame was not written");
                false
            }
        }
    }

    /// The owner is told of the day's first skip, with the rule and the
    /// figure (theseus-3i6d1, D1): a `Said::Paused` is written once a day a
    /// class, so this speaks once a day too.
    fn rule_told(&self, said: &[spend::Said]) {
        let Some(core) = self.core() else { return };
        for s in said {
            if let spend::Said::Paused {
                class,
                day,
                limit,
                spent,
                needed,
            } = s
            {
                core.outbox.notify_rule(
                    None,
                    crate::rule_notice::Notice {
                        rule: crate::rule_notice::Rule::D1,
                        limit_usd: theseus_kernel::micros_to_usd(*limit),
                        spent_usd: theseus_kernel::micros_to_usd(*spent),
                        or_held: true,
                        next_usd: theseus_kernel::micros_to_usd(*needed),
                        scope: &format!("{day}:{class:?}"),
                        ids: &format!("the {class:?} class"),
                        ..crate::rule_notice::Notice::default()
                    },
                );
            }
        }
    }

    /// `reserve`, for a judgment a turn waits on (route.v1's, a live
    /// rerank's; theseus-otny): the reservation is made in memory at once,
    /// and its frame, when it asks for one (the first judgment after a
    /// start, each new block), is left to `Beside::write`, beside the call,
    /// so the turn's verdict never waits on that sync. Every sink frame
    /// writes the budget's record too. `None`: paused at the day's limit (its
    /// frame written now, as `reserve` writes it), and nothing is sent.
    fn reserve_beside(
        &self,
        today: &str,
        need: theseus_judge::price::Micros,
        class: Class,
    ) -> Option<Beside> {
        let _blocks = self.blocks.lock().unwrap_or_else(PoisonError::into_inner);
        match self.budget.reserve(&self.store, today, need, class) {
            Reserve::Granted(records, said) => Some(Beside { records, said }),
            Reserve::Paused(records, said) => {
                if !records.is_empty() {
                    self.write_budget(&records, &said);
                }
                None
            }
        }
    }

    /// A state's blob, for a judgment a turn waits on (theseus-otny): its
    /// digest now, and the bytes kept until the sink writes the blob, just
    /// before the first row that names it (`write_staged_blobs`), so its
    /// two syncs (the file's and its directory's) stay off the call's path.
    /// A blob already stored is not kept.
    pub(crate) fn stage_blob(&self, bytes: &[u8]) -> String {
        let d = crate::blobs::digest(bytes);
        if !self.store.blobs().path(&d).exists() {
            self.staged_blobs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(d.clone())
                .or_insert_with(|| Arc::from(bytes));
        }
        d
    }

    /// Every staged blob of `digests`, written (theseus-ehkp: the sink's
    /// writer calls it before it waits for a moment between turns, and its
    /// frame again just before the rows, for any that landed since), in one
    /// batch whose files are synced together and its directory once
    /// (`Blobs::put_many`). A blob stays staged until the batch returns, and
    /// the batches go one caller at a time, so a caller that finds a blob
    /// gone finds it written: no row names a blob another thread is still
    /// writing. One that fails is logged, and its row still names it, as a
    /// judgment's whose blob was lost.
    fn write_staged_blobs<'a>(&self, digests: impl IntoIterator<Item = &'a str>) {
        let _puts = self.blob_puts.lock().unwrap_or_else(|e| e.into_inner());
        let staged: Vec<(String, Arc<[u8]>)> = {
            let s = self.staged_blobs.lock().unwrap_or_else(|e| e.into_inner());
            digests
                .into_iter()
                .filter_map(|d| Some((d.to_string(), s.get(d)?.clone())))
                .collect()
        };
        if staged.is_empty() {
            return;
        }
        let bytes: Vec<&[u8]> = staged.iter().map(|(_, b)| &b[..]).collect();
        for (r, (d, _)) in self.store.blobs().put_many(&bytes).into_iter().zip(&staged) {
            if let Err(e) = r {
                tracing::warn!(error = %e, blob = %d, "judge: a judged state's blob was not written");
            }
        }
        let mut s = self.staged_blobs.lock().unwrap_or_else(|e| e.into_inner());
        for (d, _) in &staged {
            s.remove(d);
        }
    }

    /// A person's message arrived (theseus-otny): with the judge on and the
    /// inbound point or the rerank on, Jev's client is built and two
    /// connections opened now, unless one answered within its pool's idle
    /// time, so the message's judgments (route.v1's batch and a live
    /// rerank, at once) find them open after its admission's frames. The
    /// warm-up is a HEAD of the judge's path: no key, nothing billed.
    pub fn warm_on_message(&self) {
        if !self.cfg.enabled {
            return;
        }
        let on =
            inbound::PACKS.iter().any(|p| self.pack_on(p)) || self.pack_on(rerank::RERANK_PACK);
        if !on || self.built.get().is_some_and(|b| b.jev().client().warm()) {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let me = self.me.clone();
        rt.spawn(async move {
            let Some(built) = me.upgrade().and_then(|s| s.built().ok()) else {
                return;
            };
            if let Some((took, warm)) = built.jev().client().warm_up(warm::CONNECTIONS).await {
                tracing::debug!(
                    ms = took.as_millis() as u64,
                    warm,
                    "judge: Jev's connections warmed as a message arrived"
                );
            }
        });
    }

    /// Whether a turn that does not wait for its verdict (a pin) waits for it
    /// anyway: never, but in a test that has called `pins_wait_for_verdicts`.
    pub(crate) fn pins_wait(&self) -> bool {
        self.pins_wait.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// A test's pins wait for their verdicts (theseus-fpvn8).
    #[cfg(test)]
    pub(crate) fn pins_wait_for_verdicts(&self) {
        self.pins_wait
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether Jev is known unreachable now (theseus-otny): its last try,
    /// a call or a warm-up, failed to connect or timed out, and nothing has
    /// answered since. A turn does not wait for a verdict then.
    pub fn jev_unreachable(&self) -> bool {
        self.built
            .get()
            .is_some_and(|b| b.jev().client().unreachable())
    }

    /// Health's `judge` block: what the config says, the breaker, and
    /// today's counts. A read at most; nothing is built or written.
    pub fn health(&self) -> JudgeHealth {
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        // Off, nothing is counted and the store is not read.
        let t = match self.cfg.enabled {
            true => self.budget.today(&self.store, &today),
            false => spend::Today {
                day: today,
                ..spend::Today::default()
            },
        };
        let key = match self.secrets.state_of(&self.cfg.key_secret) {
            Some(crate::secrets::SecretState::Ready(_)) => "ready".to_string(),
            Some(crate::secrets::SecretState::Resolving) => "resolving".to_string(),
            Some(crate::secrets::SecretState::Failed(why)) => format!("failed: {why}"),
            None => "not configured".to_string(),
        };
        let shed = self
            .built
            .get()
            .map_or(0, |b| b.judge.inner().client().shed_total());
        let words = |s: Status| match s {
            Status::Closed { .. } => "closed".to_string(),
            Status::Open { secs_left } => format!("open ({secs_left}s left)"),
            Status::HalfOpen => "half_open".to_string(),
        };
        let (breaker, breakers, in_flight) = match self.built.get() {
            Some(b) => {
                let j = b.judge.inner();
                let own = j
                    .own_breakers()
                    .into_iter()
                    .map(|(name, s)| format!("{name}: {}", words(s)))
                    .collect();
                (
                    words(j.breaker_status()),
                    own,
                    j.client().in_flight() as u64,
                )
            }
            None => (
                "idle".to_string(),
                vec![format!("{}: idle", rerank::BREAKER)],
                0,
            ),
        };
        let notices = self.notices_state();
        JudgeHealth {
            enabled: self.cfg.enabled,
            why: self.cfg.off_why(),
            max_mode: self.cfg.max_mode.as_str().into(),
            packs: self.pack_lines(),
            breaker,
            breakers,
            in_flight,
            day: t.day,
            calls_today: t.calls,
            failed_today: t.failed,
            skipped_today: t.skipped,
            spend_today_usd: theseus_judge::price::micros_to_usd(t.spent_micros),
            shadow_limit_usd: theseus_judge::price::micros_to_usd(self.budget.limit_micros()),
            paused: t.paused,
            shed,
            key,
            notices,
        }
    }
}

impl JudgeService {
    /// Health's line per wired pack (26a): its mode, share and why
    /// (`route.v1: live (owner: decision of 2026-10-04)`), or what the
    /// config caps it at. Before the ladder's first read, what each pack
    /// does then (`Ladder::unread`): its wired line under the config, one
    /// that would act in shadow until the read (theseus-289c). Health never
    /// reads the ladder itself.
    pub fn pack_lines(&self) -> Vec<String> {
        let loaded = self.cfg.enabled && self.ladder.is_loaded();
        self.ladder
            .wired_packs()
            .iter()
            .map(|(p, wired)| {
                if !loaded {
                    let line = self.cfg.mode_of(p, *wired);
                    let now = match self.cfg.enabled {
                        true => self.ladder.unread(&self.cfg, p),
                        false => line,
                    };
                    return match now == line {
                        true => format!("{p}: {}", line.as_str()),
                        false => format!(
                            "{p}: {} (until the ladder is read; wired {})",
                            now.as_str(),
                            line.as_str()
                        ),
                    };
                }
                let s = self.ladder.standing(p);
                let acts = self.cfg.mode_of(p, s.rung.acts_as());
                if s.why == ladder::WIRED_WHY {
                    // No row: the wired line under the config, as before 26a.
                    format!("{p}: {}", acts.as_str())
                } else if acts == s.rung.acts_as() {
                    format!("{p}: {}", s.words())
                } else {
                    format!(
                        "{p}: {} (the config's ceiling; on the ladder: {})",
                        acts.as_str(),
                        s.words()
                    )
                }
            })
            .collect()
    }
}

/// A judgment ready to send.
struct Prepared {
    built: Arc<Built>,
    ask: Ask,
    need: theseus_judge::price::Micros,
}

/// The shadow budget's frame for a judgment a turn waits on, written beside
/// its call (`JudgeService::reserve_beside`).
pub(crate) struct Beside {
    records: Vec<theseus_store::NewRecord>,
    said: Vec<spend::Said>,
}

impl Beside {
    /// Write it on a blocking thread, beside the call; awaited after the
    /// call, before the reservation is settled.
    fn spawn(mut self, me: &Weak<JudgeService>) -> Option<tokio::task::JoinHandle<()>> {
        if self.records.is_empty() {
            return None;
        }
        let me = me.clone();
        Some(tokio::task::spawn_blocking(move || {
            if let Some(svc) = me.upgrade() {
                let _blocks = svc.blocks.lock().unwrap_or_else(PoisonError::into_inner);
                // The deferred frame may follow a newer checkpoint. Keep its facts,
                // but never put an older budget snapshot back in the store.
                self.records.retain(|r| {
                    !(r.kind == theseus_store::kinds::META
                        && r.key.as_deref() == Some(spend::META_KEY))
                });
                self.records.extend(svc.budget.record());
                svc.write_budget(&self.records, &self.said);
            }
        }))
    }
}

/// `JudgeService::reserve`, for a judgment that no turn waits on, in a task
/// that is no turn's own (theseus-xkbs): when the reservation would write a
/// frame (the first after a start, a new block, the day's pause), it waits
/// for a moment between turns, as the sink's frames do, and writes it
/// there, before the call. The sink's frames write the next block ahead
/// (`ShadowBudget::ahead`), so most reservations write nothing. The service
/// is held only for the write, never across the wait. False: paused at the
/// limit, the frame was not written, or the service is gone.
pub(crate) async fn reserve_between(
    me: &Weak<JudgeService>,
    today: &str,
    need: theseus_judge::price::Micros,
    class: Class,
) -> bool {
    let (turns, timing) = match me.upgrade() {
        Some(s) if s.budget.needs_frame(today, need, class) => {
            (s.between.get().cloned(), s.sink_timing())
        }
        Some(_) => (None, Default::default()),
        None => return false,
    };
    let _writing = match turns {
        Some(t) => Some(t.between(tokio::time::Instant::now(), &timing).await),
        None => None,
    };
    let Some(svc) = me.upgrade() else {
        return false;
    };
    let today = today.to_string();
    tokio::task::spawn_blocking(move || svc.reserve(&today, need, class))
        .await
        .unwrap_or(false)
}

/// One `loop.v1` judgment, in its own task. The service is held only
/// around the blocking halves, never across the call: a stop never waits on
/// Jev to let the store go.
async fn judge_loop(me: Weak<JudgeService>, pack: Arc<Pack>, end: LoopEnd, id: String) {
    let today = spend::local_day(theseus_protocol::now_unix_ms());
    let Some(svc) = me.upgrade() else { return };
    let prepared = tokio::task::spawn_blocking(move || svc.prepare_loop(pack, &end, id))
        .await
        .ok()
        .flatten();
    let Some(Prepared { built, ask, need }) = prepared else {
        return;
    };
    if !reserve_between(&me, &today, need, Class::of(ask.mode)).await {
        return;
    }
    let t0 = Instant::now();
    let judgments = built
        .judge
        .judge(DecisionPoint {
            asks: vec![ask],
            urgency: Urgency::Shadow,
        })
        .await;
    tracing::debug!(
        ms = t0.elapsed().as_millis() as u64,
        "judge: loop.v1 judged"
    );
    let Some(svc) = me.upgrade() else { return };
    for j in &judgments {
        let (called, failed, unknown) = match &j.outcome {
            Outcome::Answered => (true, false, false),
            Outcome::Failed { usage_unknown, .. } => (true, true, *usage_unknown),
            Outcome::Skipped { .. } => (false, false, false),
        };
        // A call whose usage is unknown (a timeout after the send) is booked
        // at its reservation, conservatively.
        let spent = j.cost_micros.unwrap_or(if unknown { need } else { 0 });
        svc.budget.settle(&today, need, spent, called, failed);
    }
}

/// Whether a turn is in the pack's shadow sample: the first 8 bytes of the
/// SHA-256 of its id, read as a fraction, under `share`.
pub(crate) fn sampled(turn_id: &str, share: f64) -> bool {
    if share >= 1.0 {
        return true;
    }
    use sha2::Digest;
    let h = sha2::Sha256::digest(turn_id.as_bytes());
    let x = u64::from_be_bytes(h[..8].try_into().expect("8 bytes")) as f64 / u64::MAX as f64;
    x < share
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_samples_about_its_part_and_none_samples_nothing() {
        let ids: Vec<String> = (0..2000).map(|i| format!("turn_{i}")).collect();
        let n = |s: f64| ids.iter().filter(|i| sampled(i, s)).count();
        assert_eq!(n(1.0), 2000);
        assert_eq!(n(0.0), 0);
        let half = n(0.5);
        assert!((850..1150).contains(&half), "{half}");
        assert!(
            ids.iter().all(|i| sampled(i, 0.5) == sampled(i, 0.5)),
            "sticky"
        );
    }
}

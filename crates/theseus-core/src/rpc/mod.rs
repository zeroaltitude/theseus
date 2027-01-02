//! The protocol server (spec §3.18): JSON-RPC 2.0 over newline-delimited
//! JSON on any `AsyncRead + AsyncWrite` pair (stdio, a Unix socket). One
//! task per connection; notifications for a connection flow through its own
//! channel so a streaming turn never blocks another client.
//!
//! `Core` is the server's state, built here from its `Parts`. Its jobs have a
//! file each: serving connections and routing each method by name (`server`),
//! the methods (`methods`), the protocol's views of records (`info`), pending
//! confirms and their answers (`confirms`), "should have asked" and its undo
//! (`policy`), what the harness loop drives (`driver`), and channel bindings
//! (`bindings`).

pub(crate) mod answer;
mod ask_again;
mod aws;
mod bindings;
mod boats;
mod books;
mod brief;
mod budgets;
mod cache_health;
mod calendar;
mod chat_answer;
mod cites;
mod confirms;
#[cfg(test)]
pub(crate) use confirms::Rides;
mod budget_card;
mod context;
pub(crate) mod google;
mod hosts;
mod inspect;
mod mcp_card;
mod press_card;
mod sudo_card;
mod views;
pub(crate) use mcp_card::agent_input_key;
mod question_waits;
pub(crate) use answer::offer;
pub(crate) use confirms::{budget_turn, expired_answer, Act, EXPIRY};
pub(crate) use question_waits::held_past_life;
pub(crate) use undo_allow::Taken;
mod config_history;
mod config_whole;
mod disk_watch;
mod driver;
mod exchanges;
mod exec_list;
mod explain;
mod fork;
mod import;
mod import_sync;
mod index_rebuild;
mod info;
mod initiative;
pub(crate) mod judge;
mod judge_runs;
mod learned;
pub(crate) mod learning;
mod ledger_rows;
mod ledger_verify;
mod mcp;
mod mcp_login;
#[cfg(test)]
pub(crate) use mcp_login::TEST_WSL;
mod fleet;
mod log;
mod memory;
mod methods;
mod modes;
pub(crate) mod own_file;
mod own_words;
mod owner_input;
mod owner_press;
mod owner_proof;
mod partners;
mod proof_gate;
mod ship;
mod spend;
mod spend_part;
pub(crate) mod vault_keep;
mod vault_keep_waiting;
pub(crate) use methods::ledger_tags;
pub(crate) use spend::AXES as SPEND_AXES;
mod agenda;
mod call_groups;
mod card;
mod defcon;
mod digest;
#[cfg(test)]
pub(crate) use digest::Raw;
mod digest_flagged;
mod digest_google;
mod digest_promises;
mod digest_told;
mod forecast;
mod grants;
pub mod hold;
mod judge_latency;
mod list_clear;
mod look;
mod memory_read;
mod money;
mod never;
mod next;
pub(crate) mod ontology;
pub(crate) mod ontology_kinds;
pub(crate) mod ontology_machine;
pub(crate) mod ordered;
pub(crate) mod packs;
mod packs_ahead;
mod pages;
mod panel_show;
mod peek;
mod people;
mod people_cands;
mod people_same;
mod persona;
mod persona_import;
mod persona_view;
mod persona_write;
mod plan;
mod planning;
mod policy;
mod profile_pins;
mod project_attach;
pub(crate) mod project_close;
mod project_items;
pub(crate) mod project_look;
mod project_trust;
mod projects;
mod proposal_groups;
mod proposals;
pub(crate) use proposals::PersonProposal;
mod publish;
mod retry;
mod rewind;
mod route_correct;
mod routines;
pub(crate) mod routines_watch;
mod server;
mod session_dir;
mod session_find;
mod session_profile;
mod sessions;
mod standing;
mod stop_all;
mod task_budget;
mod task_history;
mod task_not_this;
pub(crate) mod task_pause;
mod task_rehome;
mod task_reschedule;
pub(crate) mod task_start;
mod threads;
mod today;
pub mod told;
mod undo_allow;
mod unit_cost;
mod voice_pick;
mod wake_owner;
mod watch;
mod work_board;
#[cfg(test)]
pub(crate) use server::write_item;
pub(crate) mod content;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cached_layers;
#[cfg(test)]
mod tests_exec_list;
#[cfg(test)]
mod tests_fleet;
#[cfg(test)]
mod tests_health_counts;
#[cfg(test)]
mod tests_health_imported;
#[cfg(test)]
mod tests_history;
#[cfg(test)]
mod tests_import_sync_deadline;
#[cfg(test)]
mod tests_imported;
#[cfg(test)]
#[cfg(test)]
mod tests_inspect;
#[cfg(test)]
mod tests_ledger;
#[cfg(test)]
mod tests_ledger_rows;
#[cfg(test)]
mod tests_ledger_verify;
#[cfg(test)]
mod tests_list_clear;
#[cfg(test)]
mod tests_lists;
#[cfg(test)]
mod tests_live_pin;
#[cfg(test)]
mod tests_live_release;
#[cfg(test)]
mod tests_log;
#[cfg(test)]
mod tests_log_asks;
#[cfg(test)]
mod tests_look;
#[cfg(test)]
mod tests_money;
#[cfg(test)]
mod tests_node_names;
#[cfg(test)]
mod tests_ordered;
#[cfg(test)]
mod tests_peek;
#[cfg(test)]
mod tests_persona_import;
#[cfg(test)]
mod tests_pin_footer;
#[cfg(test)]
mod tests_place_digest;
#[cfg(test)]
mod tests_restart;
#[cfg(test)]
mod tests_rewind;
#[cfg(test)]
mod tests_scratch;
#[cfg(test)]
#[cfg(test)]
mod tests_session_find;
#[cfg(test)]
mod tests_session_states;
#[cfg(test)]
mod tests_ship;
#[cfg(test)]
mod tests_spend;
#[cfg(test)]
mod tests_spend_part;
#[cfg(test)]
mod tests_stop_all;
#[cfg(test)]
mod tests_store_status;
#[cfg(test)]
mod tests_submit_deadline;
#[cfg(test)]
mod tests_surface;
#[cfg(test)]
mod tests_task_costs;
#[cfg(test)]
mod tests_thread_list;
#[cfg(test)]
mod tests_thread_recall;
#[cfg(test)]
mod tests_thread_surface;
#[cfg(test)]
mod tests_typing;
#[cfg(test)]
mod tests_voice_pick;
#[cfg(test)]
mod tests_window;
mod typing;
mod window;

pub use bindings::BindingBoard;

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::Instant;
use theseus_protocol::LedgerKind;

use anyhow::{Context, Result};
use serde_json::{json, Value};

use crate::bus::SessionBus;
use crate::catalog::Catalog;
use crate::config_gate::ConfigGate;
use crate::ledger::LedgerRow;
use crate::narrative::{narrate, Narrator};
use crate::provider::{Anthropic, Provider};
use crate::scrub::Scrubber;
use crate::secrets::{SecretBoard, SecretState};
use crate::startup::StartupLog;
use crate::store::Store;
use crate::telemetry::Telemetry;
use crate::toolrun::{JobLauncher, ToolRuntime, WrapperLauncher};
use crate::turn::TurnRunner;
use crate::Config;
use theseus_kernel::job::WrapperEvidence;
use theseus_kernel::{Kernel, Spool};
use theseus_protocol::ConfigRestart;

pub struct Core {
    pub cfg: Arc<Config>,
    pub store: Store,
    /// The durable kernel (M2), sharing the store's WAL and index.
    pub kernel: Arc<Kernel>,
    /// Completion spool beside the store (`<state>/spool`).
    pub spool: Spool,
    /// Woken when a turn ends or an execution changes (admission waiters).
    pub admission: Arc<tokio::sync::Notify>,
    /// The last startup report, as JSON, for health.
    pub startup_report: Value,
    pub catalog: Arc<Catalog>,
    pub bus: Arc<SessionBus>,
    pub tools: Arc<ToolRuntime>,
    pub runner: TurnRunner,
    /// Each secret's state. The daemon serves before they resolve, and each
    /// consumer waits for its own (theseus-qa0).
    pub secrets: Arc<SecretBoard>,
    /// The vault's values as the exits substitute them: the provider request,
    /// the Discord courier (`[privacy] redact_outbound`, theseus-gyjyo R7b).
    pub exits: Arc<crate::exits::Exits>,
    /// The last start's phases, for health and the Observatory.
    pub startup_log: Arc<StartupLog>,
    /// The export pipeline, once built after serving, when its headers
    /// secret resolves (`install_telemetry`). Until then nothing is exported.
    telemetry: std::sync::OnceLock<Telemetry>,
    telemetry_off: Telemetry,
    /// The narrative: live lines and a bounded tail.
    pub narrator: Arc<Narrator>,
    started: Instant,
    provider_errors: AtomicU64,
    /// What was paid beside the turns, kept by the hour (342).
    pub(crate) beside: crate::beside::Beside,
    /// The live profile and where it came from ("config" | "runtime").
    live: std::sync::RwLock<(String, String)>,
    pub shutdown: tokio::sync::Notify,
    /// Channel bindings: their status, for health.
    pub bindings: BindingBoard,
    /// What must reach a channel, written when it becomes true; a binding
    /// only delivers it (theseus-q4v).
    pub outbox: Arc<crate::outbox::Outbox>,
    /// Where the config came from, and what the vault said of the copy a
    /// start served from (theseus-2fo, theseus-zmgb).
    pub config_gate: Arc<ConfigGate>,
    /// Set once the daemon is to restart onto the vault's changed note.
    restart: tokio::sync::watch::Sender<Option<ConfigRestart>>,
    /// What the web UI refused: not its own page or address (theseus-70f).
    web_refusals: Arc<crate::webui::Refusals>,
    /// The socket's connections and the descriptor limits (theseus-7vtp).
    pub conns: Arc<crate::conns::Connections>,
    /// The spool's last sweep since the daemon started (theseus-2ij).
    last_sweep: std::sync::Mutex<Option<theseus_protocol::SpoolSweep>>,
    /// Every owner-card proposal write is serialised here (theseus-kxb8d).
    /// Taken by `Core::card_frame` and nowhere else.
    pub(crate) card_writes: std::sync::Mutex<()>,
    /// Serializes the complete persona read/check/file/metadata transaction.
    pub(crate) persona_writes: std::sync::Mutex<()>,
    #[cfg(test)]
    pub(crate) check_persona_serialization: std::sync::atomic::AtomicBool,
    /// The owner's second proof (issue 22): the authenticator's file, the
    /// check of a code and its limit, and the windows a good code opens.
    pub(crate) proofs: crate::owner_proof::Proofs,
    /// The push (theseus-in3): one view per execution, seeded on first need.
    pub push: crate::push::Push,
    /// The index tender's supervisor (roadmap row 51): the socket daemon runs
    /// it after serving; health and `index.*` ask the tender through it.
    pub index: Arc<crate::tender::IndexTender>,
    /// The MCP servers `[mcp.servers]` attaches (M7 36b): started after
    /// serving; their stored lists are offered from the start.
    pub mcp: Arc<crate::mcp::McpBoard>,
    /// The newest crash a start found (Review 2's consideration 1), for
    /// health: set after serving (`report_crash`).
    crash: std::sync::Mutex<Option<theseus_protocol::CrashStatus>>,
    /// Set as the stop writes its last checkpoint (theseus-81kk). From then on
    /// a row that work after serving writes on its own time (the secrets as
    /// they settle) is dropped, since the next start would replay it. A write
    /// holds it to read, so the checkpoint waits for one in progress.
    closed: std::sync::RwLock<bool>,
    /// The MCP server's health block, as its listener sets it (step 41b).
    pub mcp_server: crate::mcp_server::Board,
    /// Who this Theseus is to another one, once the start has looked (372).
    pub identity: std::sync::OnceLock<crate::identity::Standing>,
    /// The servers this one is paired with (374).
    pub partners: crate::partners::Board,
    /// The imported episodes' projection for `import.sessions`
    /// (theseus-7n3e), built on a read that finds the import changed.
    pub episodes: crate::import::catalog::Cache,
    /// The daemon's own memory: work's marks, the trims after them, and
    /// health's block (theseus-9lxe).
    pub resident: crate::resident::Resident,
    /// What finished work on Theseus himself is on its way to main.
    pub landing: crate::landing::Board,
    /// What it has of its work on itself.
    pub improve: crate::improve::Board,
    /// What it has of finished work that nobody landed.
    pub unlanded: crate::unlanded::Board,
    /// The morning note's day (theseus-slvl.9).
    pub initiative: crate::initiative::State,
    /// The day what is late or stuck was looked at last (`project/told.rs`).
    pub(crate) told_day: std::sync::Mutex<Option<String>>,
    /// How links of his tasks stood when they were last looked at (`next.rs`): a minute, in memory.
    links: std::sync::Mutex<
        std::collections::HashMap<String, (u64, theseus_protocol::plan_more::LinkState)>,
    >,
    /// What a first keystroke warmed, and the sessions' idle spells
    /// (theseus-tnky).
    pub warmth: crate::warm::Warmth,
    /// The open watches, in memory (theseus-f2r2b; `watch.rs`).
    pub watches: Arc<crate::watch::Board>,
    /// The sync on demand (theseus-ievo3, S29-1): the one run at a time that
    /// `import.sync.request` starts, and what starts it. One seat, so a
    /// second request while one runs is told rather than served.
    pub on_demand: crate::import::sync_run::OnDemand,
    /// As [`Parts::ladder_writer`].
    pub ladder_writer: bool,
}

/// The socket daemon's store, in the state dir: `<state>/store`.
pub const STORE_DIR: &str = "store";

/// A `--stdio` daemon's own store: `<state>/store-stdio`. The store is
/// single-process, so a spawned stdio server must not fight a running daemon
/// for the same directory (`theseusd`'s `store_dir`), and the name is
/// deliberate design, not an accident.
pub const STORE_DIR_STDIO: &str = "store-stdio";

/// Every store directory a daemon can serve, by name, in one list — because
/// the tool floor reads it too, and it has to name the pair actually in use.
/// The floor held the bare literals `store` and `spool` while a `--stdio`
/// daemon served `store-stdio` and `spool-stdio`, so under that mode **the
/// pair in use was not floored and a pair not in use was**: a tool call
/// naming the owner's own `--stdio` session history ran at the tool's own
/// posture instead of waiting for him, and an L1 job's view showed it
/// (theseus-0h9f3 L21). One list with two readers — `store_dir` here and
/// `toolrun::guarded::guarded_paths` — or a fifth mode diverges them again,
/// which is the ruling this project already made one level up for the state
/// dir itself (theseus-3i6d1, the floor review's F2).
///
/// ⚠ **This file is not a keel file** (`scripts/keel-guard.py`'s
/// `KEEL_FILES`), so narrowing this list needs no ack from anybody — while the
/// tool floor it feeds is built in `toolrun::guarded`, which IS one. What
/// stops a narrowing here from quietly unflooring a store is test coverage,
/// not the keel: measured 2026-11-11 (theseus-rq78r), dropping
/// `STORE_DIR_STDIO` from this list goes **5 red** in two crates —
/// `toolrun::guarded`'s three floor tests, `tests_floor_stdio`, and
/// `theseusd`'s `stdio_floor` over a really-spawned `--stdio` daemon. If you
/// shorten this list, that is what you will see, and it is not a flake.
pub const STORE_DIR_NAMES: [&str; 2] = [STORE_DIR, STORE_DIR_STDIO];

/// The store directory a mode serves, under the state dir in use. The
/// daemon resolves its own store through this (`theseusd`, before it opens
/// the store), and the floor floors every name of `STORE_DIR_NAMES`, so the
/// two cannot name different directories.
pub fn store_dir(state_dir: &std::path::Path, stdio: bool) -> std::path::PathBuf {
    state_dir.join(if stdio { STORE_DIR_STDIO } else { STORE_DIR })
}

/// A store's completion spool, the directory beside it: `store` → `spool`,
/// `store-stdio` → `spool-stdio`.
pub fn spool_dir(store_dir: &std::path::Path) -> std::path::PathBuf {
    let name = store_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "store".into());
    store_dir.with_file_name(name.replacen("store", "spool", 1))
}

/// What a `Core` is built from. `Core::new` builds these from the config and
/// the secret board; tests start from `Parts::for_tests`.
pub struct Parts {
    pub cfg: Config,
    pub providers: BTreeMap<String, Arc<dyn Provider>>,
    pub store: Store,
    /// Each secret's state; values stay in it, and the providers, the
    /// scrubber, and the bindings read their own there.
    pub secrets: Arc<SecretBoard>,
    pub startup_log: Arc<StartupLog>,
    /// `None`: built by `install_telemetry` once its headers secret resolves.
    pub telemetry: Option<Telemetry>,
    pub scrubber: Arc<Scrubber>,
    pub launcher: Arc<dyn JobLauncher>,
    pub config_gate: Arc<ConfigGate>,
    /// Toollets registered after the config's, so one may stand in for a
    /// built-in (tests: one that takes a known time). The daemon adds none.
    pub toollets: Vec<Arc<dyn theseus_tools::Tool>>,
    /// The CPU pool's permits for the in-process toollets (tests: more than the
    /// host's cores, so a test of seven calls at once holds on a four-core host).
    /// The daemon sets none: a permit per core.
    pub cpu_cores: Option<usize>,
    /// Whether an exchange's end starts the ladder's writer (`ladder::build`). The daemon's does; a
    /// test's does not unless it asks, so the writer's model calls never take a rig's scripted answers.
    pub ladder_writer: bool,
}

const META_LIVE_PROFILE: &str = "live_profile";

/// This very image, for the children that run it in a role (a job's wrapper,
/// an MCP server's L1 holder): after an in-place upgrade (copy, then rename
/// over the old file) the path on disk is a newer binary, or `current_exe()`
/// names a deleted file; `/proc/self/exe` is still us.
fn self_exe() -> std::path::PathBuf {
    match std::path::Path::new("/proc/self/exe") {
        p if p.exists() => p.to_path_buf(),
        _ => std::env::current_exe().unwrap_or_else(|_| "/proc/self/exe".into()),
    }
}

/// How old the last whole check of the WAL's history may be before a start
/// checks the whole log again, not only what was written since
/// (theseus-0dq): a day, for what rots where nothing writes.
pub const HISTORY_WHOLE_EVERY_MS: u64 = 24 * 60 * 60 * 1000;

/// Keys a stretch of the index's terms build reads and writes at once
/// (theseus-lv2): a few milliseconds of work, so a stop waits for little.
const TERMS_STRETCH: usize = 512;

/// Records a stretch of the index's shape build reads (theseus-vm3n.5).
const SHAPE_STRETCH: usize = 2048;

#[cfg(test)]
thread_local! {
    static TEST_CLOCK: std::cell::RefCell<Option<Arc<dyn theseus_kernel::Clock>>> =
        const { std::cell::RefCell::new(None) };
}

/// The kernel's clock: a test's (`Core::build_with_clock`), taken once, else the wall clock.
fn clock_for_build() -> Arc<dyn theseus_kernel::Clock> {
    #[cfg(test)]
    if let Some(c) = TEST_CLOCK.with(|c| c.borrow_mut().take()) {
        return c;
    }
    Arc::new(theseus_kernel::RealClock)
}

impl Core {
    /// The daemon's core, from its config and the secret board, which may
    /// still be resolving: nothing here waits for a secret (theseus-qa0).
    /// Each provider and the scrubber read their values from the board. The
    /// telemetry pipeline is built after serving (`install_telemetry`), once
    /// its headers secret resolves, so its client stays off the start path.
    pub fn new(
        cfg: Config,
        secrets: Arc<SecretBoard>,
        store: Store,
        startup_log: Arc<StartupLog>,
        config_gate: Arc<ConfigGate>,
    ) -> Result<Arc<Self>> {
        let t = Instant::now();
        let mut providers: BTreeMap<String, Arc<dyn Provider>> = BTreeMap::new();
        for (name, pc) in cfg.all_providers() {
            let timeouts = pc
                .timeouts
                .clone()
                .unwrap_or_else(|| cfg.model.timeouts.clone());
            // The provider's `kind` picks its wire protocol (theseus-bq73s).
            // One construction site, so a third arm is one more match arm and
            // nothing else in the start path changes.
            let p: Arc<dyn Provider> = match pc.kind {
                crate::config::ProviderKind::AnthropicMessages => Arc::new(Anthropic::new(
                    &pc.api_base,
                    secrets.clone(),
                    &pc.api_key_secret,
                    timeouts,
                )?),
                crate::config::ProviderKind::OpenAiResponses => {
                    Arc::new(crate::provider::openai::OpenAi::new(
                        &pc.api_base,
                        secrets.clone(),
                        &pc.api_key_secret,
                        timeouts,
                    )?)
                }
                crate::config::ProviderKind::OpenAiChat => {
                    Arc::new(crate::provider::openai::OpenAi::chat(
                        &pc.api_base,
                        secrets.clone(),
                        &pc.api_key_secret,
                        timeouts,
                    )?)
                }
            };
            providers.insert(name.clone(), p);
        }
        let scrubber = Arc::new(Scrubber::from_board(secrets.clone()));
        // Wrappers run this very image (`self_exe`).
        let self_exe = self_exe();
        let launcher: Arc<dyn JobLauncher> = Arc::new(WrapperLauncher { self_exe });
        // The start path's phases follow one another: providers, kernel, core.
        startup_log.record("providers", false, t, json!({"providers": providers.len()}));
        Self::build(Parts {
            cfg,
            providers,
            store,
            secrets,
            startup_log,
            telemetry: None,
            scrubber,
            launcher,
            config_gate,
            toollets: vec![],
            cpu_cores: None,
            ladder_writer: true,
        })
    }

    /// The telemetry headers secret, when an export would carry it.
    fn telemetry_headers(cfg: &Config) -> Option<String> {
        cfg.telemetry
            .headers_secret
            .clone()
            .filter(|_| cfg.telemetry.endpoint().is_some())
    }

    /// Where the core's own facts go, outside a turn (`crate::fact`), for
    /// `session` or for none: their rows are written now, and their
    /// notifications go to the session's watchers (none: to no one).
    pub(crate) fn rec<'a>(&'a self, session: Option<&'a str>) -> crate::fact::Rec<'a> {
        crate::fact::Rec {
            narrator: &self.narrator,
            session,
            turn: None,
            to: session.map_or(crate::fact::To::Nobody, |s| {
                crate::fact::To::Session(&self.bus, s)
            }),
            store: &self.store,
        }
    }

    /// A session's own facts, outside a turn (`rec`).
    pub(crate) fn session_rec<'a>(&'a self, session: &'a str) -> crate::fact::Rec<'a> {
        self.rec(Some(session))
    }

    /// The export pipeline, or a disabled one until it is built.
    pub fn telemetry(&self) -> &Telemetry {
        self.telemetry.get().unwrap_or(&self.telemetry_off)
    }

    /// Telemetry for health: the pipeline's own status once it is built;
    /// before that, `off` without an endpoint, or `waiting` and for what.
    pub fn telemetry_status(&self) -> theseus_protocol::TelemetryStatus {
        if let Some(t) = self.telemetry.get() {
            return t.status();
        }
        let Some(endpoint) = self.cfg.telemetry.endpoint() else {
            return theseus_protocol::TelemetryStatus::off();
        };
        let detail = match Self::telemetry_headers(&self.cfg) {
            Some(name) => match self.secrets.state_of(&name) {
                Some(SecretState::Failed(why)) => {
                    format!("its headers secret {name} did not resolve: {why}")
                }
                _ => format!("its headers secret {name} is resolving"),
            },
            None => "starting".to_string(),
        };
        theseus_protocol::TelemetryStatus {
            otlp_endpoint: Some(endpoint.to_string()),
            state: "waiting".into(),
            detail: Some(detail),
            ..Default::default()
        }
    }

    /// Build the pipeline, or keep why it could not be built.
    fn build_telemetry(&self, headers: Option<&crate::secrets::Secret>) -> Result<(), String> {
        let (t, out) = match Telemetry::from_config(&self.cfg.telemetry, headers) {
            Ok(t) => (t, Ok(())),
            Err(e) => {
                let why = format!("{e:#}");
                tracing::error!(error = %why, "telemetry: building the exporter failed; nothing is exported");
                let endpoint = self.cfg.telemetry.endpoint().unwrap_or_default();
                (Telemetry::failed(endpoint, why.clone()), Err(why))
            }
        };
        self.runner.judge.export_to(t.clone());
        self.runner.memory.export_to(t.clone());
        self.runner.tools.stops.export_to(t.clone());
        self.runner.tools.sandbox.export_to(t.clone());
        self.runner.tools.defer.export_to(t.clone());
        let _ = self.telemetry.set(t);
        out
    }

    /// Build the telemetry pipeline after serving, once its headers secret
    /// resolves. Fail closed: nothing is exported without its headers, and a
    /// failure waits for the secret's retry.
    pub async fn install_telemetry(self: Arc<Self>) {
        let Some(name) = Self::telemetry_headers(&self.cfg) else {
            if self.telemetry.get().is_none() {
                let _ = self.build_telemetry(None);
            }
            return;
        };
        let t0 = std::time::Instant::now();
        let phase = self.startup_log.begin("telemetry.headers", true, t0);
        let mut rx = self.secrets.subscribe();
        // A failure is said once per reason, not on every change to the board.
        let mut said: Option<String> = None;
        loop {
            drop(rx.borrow_and_update());
            let state = self.secrets.state_of(&name);
            match state {
                Some(SecretState::Ready(headers)) => {
                    let detail = match self.build_telemetry(Some(&headers)) {
                        Ok(()) => {
                            json!({"secret": name, "waited_ms": t0.elapsed().as_millis() as u64, "outcome": "ready", "enabled": self.telemetry().enabled()})
                        }
                        Err(why) => json!({"secret": name, "outcome": "error", "error": why}),
                    };
                    self.startup_log.end(phase, detail);
                    return;
                }
                Some(SecretState::Failed(why)) if said.as_deref() != Some(why.as_str()) => {
                    tracing::error!(secret = %name, error = %why, "telemetry: its headers secret did not resolve; nothing is exported until it does");
                    self.startup_log.end(
                        phase,
                        json!({"secret": name, "waited_ms": t0.elapsed().as_millis() as u64, "outcome": "failed", "error": why}),
                    );
                    said = Some(why);
                }
                // Config validation keeps an unknown name out of a daemon.
                None => return,
                _ => {}
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    }

    /// Ledger the secrets as they settle (theseus-qa0): the first round's
    /// outcome, then each retry that makes one ready. Closes the `secrets`
    /// startup phase.
    pub async fn watch_secrets(self: Arc<Self>) {
        let start = self
            .secrets
            .started_at()
            .unwrap_or_else(std::time::Instant::now);
        let phase = self.startup_log.begin("secrets", true, start);
        let mut rx = self.secrets.subscribe();
        self.secrets.settle_all().await;
        let st = self.secrets.status();
        let failed: Vec<&str> = st.failed.iter().map(|f| f.name.as_str()).collect();
        self.startup_log.end(
            phase,
            json!({"state": st.state, "method": st.method, "ready": st.ready.len(), "failed": failed}),
        );
        let row = if st.failed.is_empty() {
            LedgerRow::new(
                LedgerKind::SecretsResolved,
                None,
                None,
                json!({"names": st.ready, "ms": st.settled_ms, "method": st.method, "rounds": st.rounds}),
            )
        } else {
            LedgerRow::new(
                LedgerKind::SecretsFailed,
                None,
                None,
                json!({"failed": st.failed, "ready": st.ready, "ms": st.settled_ms, "method": st.method, "rounds": st.rounds, "retry_in_ms": st.retry_in_ms}),
            )
        };
        self.ledger_unless_closed(&row);
        let mut ready: std::collections::BTreeSet<String> = st.ready.into_iter().collect();
        while self.secrets.status().state == "failed" && rx.changed().await.is_ok() {
            let newly: Vec<String> = self
                .secrets
                .ready_names()
                .into_iter()
                .filter(|n| !ready.contains(n))
                .collect();
            if newly.is_empty() {
                continue;
            }
            let st = self.secrets.status();
            tracing::info!(secrets = ?newly, rounds = st.rounds, "secrets resolved on a retry");
            let row = LedgerRow::new(
                LedgerKind::SecretsResolved,
                None,
                None,
                json!({"names": newly, "ms": self.startup_log.us(std::time::Instant::now()) / 1000, "method": st.method, "rounds": st.rounds, "still_failed": st.failed}),
            );
            self.ledger_unless_closed(&row);
            ready.extend(newly);
        }
    }

    /// Ledger `row`, unless the stop has written its last checkpoint
    /// (theseus-81kk): then it is dropped with a debug line, since a row
    /// after that checkpoint is replayed by the next start, and a clean
    /// stop leaves nothing to replay.
    pub(crate) fn ledger_unless_closed(&self, row: &LedgerRow) {
        let write = || {
            if let Err(e) = self.store.append_ledger(row) {
                tracing::warn!(error = %e, "ledger append failed");
            }
        };
        if self.unless_closed(write).is_none() {
            tracing::debug!(kind = %row.kind, "the stop's last checkpoint is written: a row after it is dropped");
        }
    }

    /// `write`, unless the stop has written its last checkpoint: then none.
    pub(crate) fn unless_closed<T>(&self, write: impl FnOnce() -> T) -> Option<T> {
        let closed = self
            .closed
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (!*closed).then(write)
    }

    /// The stop's last checkpoint is next: from now on `ledger_unless_closed`
    /// writes nothing, and a write in progress ends first.
    pub(crate) fn close_late_rows(&self) {
        theseus_store::blocking(|| {
            *self
                .closed
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        });
    }

    /// `build` with the kernel on `clock`, which the effort refusal mark reads through `now_ms`,
    /// so a test drives an hour with a `VirtualClock` (theseus-2ix1k). `Parts` stays as it is:
    /// the clock waits in a thread-local for the one `build` this thread makes next.
    #[cfg(test)]
    pub(crate) fn build_with_clock(
        parts: Parts,
        clock: Arc<dyn theseus_kernel::Clock>,
    ) -> Result<Arc<Self>> {
        TEST_CLOCK.with(|c| *c.borrow_mut() = Some(clock));
        Self::build(parts)
    }

    /// Build a core from its parts: the kernel opened on the store and started
    /// (its spool beside the store), then the catalog, the tool runtime, and
    /// the turn runner.
    #[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
    #[expect(clippy::too_many_lines, reason = "shape budget: split it")]
    pub fn build(parts: Parts) -> Result<Arc<Self>> {
        let Parts {
            cfg,
            providers,
            store,
            secrets,
            startup_log,
            telemetry,
            scrubber,
            launcher,
            config_gate,
            toollets,
            cpu_cores,
            ladder_writer,
        } = parts;
        let k0 = std::time::Instant::now();
        let clock = clock_for_build();
        let cfg = Arc::new(cfg);
        // The kernel shares the store. Its spool sits beside the store dir.
        let spool = Spool::open(&spool_dir(store.dir())).context("opening completion spool")?;
        let kernel = Arc::new(Kernel::new(store.shared(), clock, {
            let mut kc = cfg.kernel.to_kernel_config();
            kc.wakes.max_routines = cfg.routines.max_routines;
            kc
        }));
        // What he holds is known before anything an earlier process left is queued again.
        let held: hold::Held = store.get_meta(hold::KEY)?.unwrap_or_default();
        kernel.hold_all(held.on.then_some(held.at_ms));
        kernel.day_ceiling().require_seed();
        let day_seed_through = store.last_position();
        let startup = kernel
            .startup(
                Some(&spool),
                &crate::toolrun::behind::Evidence {
                    of: &crate::aws::hands::overdue::Evidence(&WrapperEvidence {
                        spool: spool.clone(),
                    }),
                    store: &store,
                    board: None,
                },
            )
            .context("kernel startup")?;
        startup_log.record(
            "kernel",
            false,
            k0,
            json!({"steps": startup.steps.iter().map(|s| json!({"name": s.name, "us": s.elapsed_us})).collect::<Vec<_>>()}),
        );
        let c0 = std::time::Instant::now();
        for st in &startup.steps {
            tracing::info!(step = st.step, name = %st.name, us = st.elapsed_us, "kernel startup step");
        }
        tracing::info!(
            requeued_interrupted = startup.requeued_interrupted.len(),
            spool_drained = startup.spool_drained,
            spool_malformed = startup.spool_quarantined,
            spool_recovered = startup.spool_recovered,
            woke_due = startup.reconcile.woke_due.len(),
            marked_unknown = startup.reconcile.marked_unknown.len(),
            settled_from_evidence = startup.reconcile.settled_from_evidence.len(),
            total_us = startup.elapsed_us,
            spool = %spool.dir().display(),
            "kernel accepting events"
        );
        let admission = Arc::new(tokio::sync::Notify::new());
        let catalog = Arc::new(Catalog::configured(&cfg.catalog, cfg.all_providers()));
        // Every provider sends the vault's values substituted.
        let exits = crate::exits::Exits::new(secrets.clone(), cfg.privacy.redact_outbound);
        let providers = crate::exits::wrap(providers, &exits, &store);
        for (name, p) in cfg.all_profiles() {
            if catalog.get(&p.model).is_none() {
                tracing::warn!(profile = %name, model = %p.model, "model is not in the catalog: it runs, but cost is unknown and limits are defaults");
            }
        }
        let bus = Arc::new(SessionBus::default());
        let narrator = Arc::new(Narrator::new(true));
        let mut tools = crate::toolrun::build_runtime(
            &cfg,
            Some(spool.clone()),
            scrubber,
            launcher,
            secrets.clone(),
        )?;
        for t in toollets {
            tools.registry.register(t);
        }
        if let Some(n) = cpu_cores {
            tools.cpu = crate::cpu::CpuPool::new(n);
        }
        let tools = Arc::new(tools);
        // The MCP servers' stored lists, one META key each, offered at once;
        // nothing starts until after serving (M7 36b).
        let mcp = crate::mcp::McpBoard::new(
            &cfg.mcp,
            tools.mcp.clone(),
            tools.broker.clone(),
            secrets.clone(),
            Arc::new(crate::mcp::Spawn {
                log_dir: crate::mcp::log_dir(store.dir()),
                cwd: tools.ctx.cwd.clone(),
                base_env: tools.proc_env.clone(),
                older: Default::default(),
                l1: crate::mcp::l1::L1Spawn {
                    exe: self_exe(),
                    sandbox: tools.sandbox.clone(),
                    umask: tools.ctx.umask,
                },
            }),
            |name| crate::mcp::read_stored(&store, name),
        );
        // Where a server that signs in keeps what its sign-in gave (issue 55):
        // inside the store directory, which the floor holds.
        mcp.set_oauth_dir(crate::mcp::oauth::dir(store.dir()));
        // The prompts' stored lists, and each prompt's definition as last
        // used (36c): the same, one key each.
        mcp.seed_prompts(
            |name| crate::mcp::prompts::read_stored(&store, name),
            |name| crate::mcp::prompts::read_used(&store, name),
        );
        // "Should have asked" presses are the store's, not the config's.
        tools
            .tightened
            .load(&store)
            .context("reading the tool tightenings")?;
        tracing::info!(
            tools = tools.registry.len(),
            roots = ?tools.ctx.roots,
            enforcement = tools.policy.enforcement.as_str(),
            overrides = ?tools.policy.tools,
            mcp = ?tools.policy.mcp,
            tightened = ?tools.tightened.all().iter().map(|t| t.tool.as_str()).collect::<Vec<_>>(),
            floor = ?tools.policy.floor_paths,
            catalog = %catalog.version,
            "tools and catalog"
        );
        // Read from the store on its first use, never on the start path.
        let outbox = Arc::new(crate::outbox::Outbox::new(store.clone(), kernel.clone()));
        // Nothing starts, and nothing is looked for, until after serving.
        let index = Arc::new(crate::tender::IndexTender::new(
            cfg.index.clone(),
            store.dir(),
            None,
            Arc::new(crate::tender::ChildrenOs),
        ));
        let memory = Arc::new(crate::recall::Memory::new(
            cfg.memory.clone(),
            Some(index.clone()),
        ));
        // The heat cache's bound and the science that orders its eviction
        // (step 33): the store's read path, with memory off too. It fills as
        // reads happen, never on the start path.
        store.node_cache().set_mb(cfg.memory.node_cache_mb);
        store.node_cache().set_science(memory.science_owned());
        // Builds nothing until its first judgment (FAST).
        let judge = crate::judge::JudgeService::new(
            cfg.judge.clone(),
            cfg.kernel.spend_limit_hard_multiple,
            store.clone(),
            secrets.clone(),
            tools.scrubber.clone(),
        );
        judge.set_cache_ttls(&cfg);
        let runner = TurnRunner {
            day_seed_through,
            day_read_failure: Default::default(),
            // Reads nothing and starts nothing until a turn ends (FAST).
            pass: crate::memory_pass::MemoryPass::new(
                memory.clone(),
                store.clone(),
                Some(index.clone()),
            ),
            memory,
            outbox: outbox.clone(),
            cfg: cfg.clone(),
            providers,
            store: store.clone(),
            kernel: kernel.clone(),
            admission: admission.clone(),
            catalog: catalog.clone(),
            tools: tools.clone(),
            bus: bus.clone(),
            narrator: narrator.clone(),
            // Empty: nothing is read until a turn compiles (FAST).
            context_files: Default::default(),
            secrets: secrets.clone(),
            startup_log: startup_log.clone(),
            stops: Default::default(),
            latest_stops: Default::default(),
            admit_waiting: Default::default(),
            // Told by the binding as it starts (the place rule).
            place_rule: {
                let rule = crate::places::PlaceRule::default();
                if !cfg.discord.enabled {
                    rule.keep_local();
                }
                rule
            },
            // Built after serving, by one META scan (theseus-8kk.1).
            ontology: Default::default(),
            own_words: Default::default(),
            persona: Default::default(),
            threads: Default::default(),
            run_compiles: Default::default(),
            failed_turns: Default::default(),
            reconsiders: Default::default(),
            spend_marks: Default::default(),
            effort_refusals: Default::default(),
            yes_facts: Default::default(),
            exchanges: Default::default(),
            defcon: Default::default(),
            plans_heard: Default::default(),
            last_request: Default::default(),
            judge,
            // Read at a routed session's first turn, never on the start path.
            live_switched: Default::default(),
        };
        // Every call that acts goes to the judge at its gate (M5 step 24).
        let _ = runner.tools.judge.set(runner.judge.clone());
        let telemetry_cell = std::sync::OnceLock::new();
        // The judge's facts speak in the narrative, and count in telemetry (23b).
        runner.judge.narrate_to(narrator.clone());
        runner.judge.content_from(
            theseus_judge::builders::DataNames {
                open: vec![],
                private: cfg.privacy.sensitive_names.clone(),
            },
            cfg.content_based_security.session_flags,
            cfg.content_based_security.max_pieces,
        );
        if let Some(t) = telemetry {
            runner.judge.export_to(t.clone());
            runner.memory.export_to(t.clone());
            runner.tools.stops.export_to(t.clone());
            runner.tools.sandbox.export_to(t.clone());
            runner.tools.defer.export_to(t.clone());
            let _ = telemetry_cell.set(t);
        }
        // A persisted runtime switch wins over config, if it still names a profile.
        let profiles = cfg.all_profiles();
        let live = match store.get_meta::<String>(META_LIVE_PROFILE)? {
            // A release (`profile.release`) stores an empty word: the config's again.
            Some(released) if released.is_empty() => (cfg.model.live.clone(), "config".to_string()),
            Some(name) if profiles.contains_key(&name) => (name, "runtime".to_string()),
            Some(stale) => {
                let why = crate::config::renamed::renamed_profile(&stale)
                    .unwrap_or_else(|| "it is no longer configured".to_string());
                tracing::warn!(profile = %stale, "persisted live profile {stale:?} not used ({why}); using the config's {:?}", cfg.model.live);
                (cfg.model.live.clone(), "config".to_string())
            }
            None => (cfg.model.live.clone(), "config".to_string()),
        };
        tracing::info!(profile = %live.0, source = %live.1, "live profile");
        let watches = tools.watches.clone();
        // The owner's second proof (issue 22), over the state dir the floor holds.
        let proofs = crate::owner_proof::Proofs::open(
            &theseus_tools::paths::canonical_best_effort(&cfg.state_dir()),
            store.clone(),
            {
                let kernel = kernel.clone();
                Arc::new(move || kernel.now_ms())
            },
            cfg.owner_proof.window_hours,
        );
        let core = Arc::new(Self {
            cfg,
            store,
            kernel,
            spool,
            admission,
            startup_report: serde_json::to_value(&startup).unwrap_or(Value::Null),
            catalog,
            bus,
            tools,
            runner,
            secrets,
            exits,
            startup_log,
            telemetry: telemetry_cell,
            telemetry_off: Telemetry::disabled(),
            narrator,
            started: Instant::now(),
            provider_errors: AtomicU64::new(0),
            beside: Default::default(),
            live: std::sync::RwLock::new(live),
            shutdown: tokio::sync::Notify::new(),
            bindings: BindingBoard::default(),
            outbox,
            config_gate,
            restart: tokio::sync::watch::Sender::new(None),
            web_refusals: Arc::default(),
            conns: Arc::default(),
            last_sweep: Default::default(),
            card_writes: Default::default(),
            persona_writes: Default::default(),
            #[cfg(test)]
            check_persona_serialization: Default::default(),
            proofs,
            push: crate::push::Push::default(),
            index,
            mcp,
            crash: Default::default(),
            closed: Default::default(),
            mcp_server: Default::default(),
            identity: Default::default(),
            partners: Default::default(),
            episodes: Default::default(),
            resident: Default::default(),
            landing: Default::default(),
            improve: Default::default(),
            unlanded: Default::default(),
            initiative: Default::default(),
            told_day: Default::default(),
            links: Default::default(),
            warmth: Default::default(),
            watches,
            on_demand: Default::default(),
            ladder_writer,
        });
        // The tender's rows and the language servers' (L2) go one way, in order.
        let rows = ledger_rows::ordered(&core);
        core.index.set_ledger(rows.clone());
        core.mcp.attach(Arc::downgrade(&core));
        if let Some(lsp) = &core.tools.lsp {
            lsp.set_ledger(rows);
            lsp.attach_runtime(Arc::downgrade(&core.tools));
        }
        core.tools.extend.attach(&core.mcp);
        core.tools.extend.attach_core(Arc::downgrade(&core));
        core.tools.history.attach(&core);
        core.tools.task_ask.attach(&core);
        core.tools.look.attach(&core);
        core.tools.profile.attach(&core);
        core.tools.card_observed.attach(&core);
        core.tools.config_change.attach(&core);
        core.tools.policy.prompt.attach(&core);
        core.tools.chat_acts.attach(&core);
        core.tools.jobs.attach(&core);
        core.tools
            .admission
            .set_notice(crate::turn::admission::notice_to_operator(&core));
        core.runner.threads.attach(&core);
        core.runner.judge.attach(&core);
        // The two seams between the content pack's ask and the operator's
        // surfaces (theseus-9ymz0). Both are set here because the judge service
        // holds no core and the turn runner holds no judge.
        //
        // An item that seems to steer Theseus is told to the owner once, in the frame that writes its label.
        {
            let (stage, posted) = (Arc::downgrade(&core), Arc::downgrade(&core));
            core.runner.judge.told_by(
                move |session, label| {
                    (stage.upgrade())
                        .ok_or_else(|| anyhow::anyhow!("the core is gone"))?
                        .stage_steering(session, label)
                },
                move |post| {
                    if let Some(core) = posted.upgrade() {
                        core.outbox.posted(post);
                    }
                },
            );
        }
        // What content.v3's state says about where an item sits: the operator's
        // config (read once) and the session's place and directory (read from the
        // core as each item is prepared). Same holder as the seam above: the judge
        // service holds no core.
        core.runner
            .judge
            .content_around(crate::content_scene::Around::from_config(&core.cfg));
        {
            let scene = Arc::downgrade(&core);
            core.runner.judge.content_scene(move |session| {
                scene.upgrade().map_or(
                    crate::content_scene::Scene {
                        place: None,
                        dir: None,
                    },
                    |core| core.content_scene(session),
                )
            });
        }
        // Asks that failed twice are told to the owner, once, in the session's
        // place (theseus-gyjyo.7): the row `content.unjudged` is the record,
        // and this is the notice.
        {
            let told = Arc::downgrade(&core);
            core.runner.judge.unjudged_told(move |session, text| {
                if let Some(core) = told.upgrade() {
                    if let Err(e) = core.tell_unjudged(session, text) {
                        tracing::warn!(error = %format!("{e:#}"), "an unjudged notice was not told");
                    }
                }
            });
        }
        // The judge's sink writes between turns, as the pass does.
        core.runner
            .judge
            .write_between(core.runner.pass.turns().clone());
        // The loaded extensions (M7 43b): one META key, and each one's
        // stored list, offered at once; each starts after serving.
        if let Err(e) = core.seed_extensions() {
            tracing::warn!(error = %format!("{e:#}"), "the loaded extensions did not read");
        }
        // Who attached which MCP server by asking (issue 22): one META key.
        if let Err(e) = core.seed_attached() {
            tracing::warn!(error = %format!("{e:#}"), "who attached which MCP server did not read");
        }
        // `[personas]`, read once (theseus-utfnl): one frame at the first
        // start that has them, nothing after.
        if let Err(e) = core.migrate_personas() {
            tracing::warn!(error = %format!("{e:#}"), "the personas were not migrated");
        }
        // The loaded flows (theseus-pw1q.21.4): one META key, and each one's
        // frozen copy read back and checked against its digest.
        if let Err(e) = core.seed_flows() {
            tracing::warn!(error = %format!("{e:#}"), "the loaded flows did not read");
        }
        // The day ceiling's total so far today (theseus-kp20): one bounded
        // read of today's rows, before serving.
        let d0 = Instant::now();
        let seeded = core.runner.seed_day_ceiling();
        core.startup_log.record(
            "day_ceiling",
            false,
            d0,
            json!({"rows": seeded.rows, "later": seeded.later}),
        );
        if seeded.later {
            core.seed_day_ceiling_later();
        } else {
            core.keep_day_total();
        }
        // An index gap is told to the owner once (theseus-lu5n).
        core.tell_ledger_gap();
        // `server.started` waits for `announce_serving`: nothing on the start
        // path needs it durable, and its frame is an fsync (theseus-qa0).
        core.startup_log.record("core", false, c0, Value::Null);
        // Startup's step 2 gave the open sessions a changed spend limit
        // (theseus-3pj).
        core.said_limits_followed(&startup.limits_followed);
        Ok(core)
    }

    /// Once the socket answers: the kernel's startup report and the binary's
    /// build (`server.started`, theseus-9o5n) and the start path's phases
    /// (`server.serving`),
    /// in one frame, off the start path (theseus-qa0). When the store's open
    /// found an index that was not a database, moved it aside, and built it
    /// again from the WAL, `store.index_replaced` says so in the same frame
    /// (theseus-0b8).
    pub fn announce_serving(&self, serving_us: u64) {
        let phases: Vec<_> = self
            .startup_log
            .snapshot()
            .into_iter()
            .filter(|p| !p.background)
            .collect();
        let mut rows = vec![
            LedgerRow::new(
                LedgerKind::ServerStarted,
                None,
                None,
                json!({"startup": self.startup_report, "build": crate::build()}),
            ),
            LedgerRow::new(
                LedgerKind::ServerServing,
                None,
                None,
                json!({"serving_us": serving_us, "phases": phases}),
            ),
        ];
        if let Ok(st) = self.store.stats() {
            if let Some(m) = st.index_moved_aside {
                rows.push(LedgerRow::new(
                    LedgerKind::StoreIndexReplaced,
                    None,
                    None,
                    json!({"moved_aside": m.path, "bytes": m.bytes, "why": m.why,
                           "replayed_into_index": st.replayed_into_index,
                           "last_position": st.last_position}),
                ));
            }
        }
        let frame: Result<Vec<_>> = rows
            .iter()
            .map(|r| theseus_store::NewRecord::json(theseus_store::kinds::LEDGER, None, r))
            .collect();
        if let Err(e) = frame.and_then(|f| self.store.append(&f)) {
            tracing::warn!(error = %e, "ledger append failed");
        }
    }

    /// The WAL's history, which the store's open left unchecked
    /// (theseus-8ni): checked once, after serving, on a thread of its own at
    /// about 5 % of one core (it sleeps 19 times each stretch's work), and
    /// waiting before each next stretch while the machine is busy
    /// (theseus-tood; `yielded_ms`). The background startup phase
    /// `store.verify` carries the outcome to health and the Observatory. A
    /// corrupt frame is loud: an error in the log, a `store.corrupt` ledger
    /// row, and its records' reads refused.
    ///
    /// It starts where the last check proved the log to (theseus-0dq): that
    /// check's last frame, checked again, then only what was written since.
    /// The whole log is checked again when the last whole check is a day
    /// old (`HISTORY_WHOLE_EVERY_MS`), for what rots where nothing writes.
    /// Its mark goes to the store's next checkpoint.
    ///
    /// The thread holds neither the core nor the store, only the check, the
    /// mark's slot, and a weak reference, so a daemon that stops meanwhile
    /// still drops its store and closes the index cleanly.
    pub fn check_store_history(self: &Arc<Self>) -> Option<std::thread::JoinHandle<()>> {
        let phase = self.startup_log.begin("store.verify", true, Instant::now());
        let inner = self.store.inner();
        let now = theseus_protocol::now_unix_ms();
        let mark = inner
            .verified()
            .filter(|v| now.saturating_sub(v.full_at_unix_ms) < HISTORY_WHOLE_EVERY_MS);
        let check = inner.history_check().from_mark(mark);
        let slot = inner.verified_slot();
        let log = self.startup_log.clone();
        let core = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("store-verify".into())
            .spawn(move || {
                use theseus_store::pressure::{quiet_blocking, BOUND};
                let mut yielded = std::time::Duration::ZERO;
                let checked = check.run(|took| {
                    std::thread::sleep(took * 19);
                    yielded += quiet_blocking(BOUND);
                });
                let detail = match checked {
                    Ok(h) => {
                        if let Some(v) = h.verified {
                            slot.set(v);
                        }
                        json!({
                            "outcome": "ok",
                            "segments": h.segments,
                            "frames": h.frames,
                            "records": h.records,
                            "bytes": h.bytes,
                            "busy_ms": (h.busy_ms * 10.0).round() / 10.0,
                            "peak_bytes": h.peak_bytes,
                            "yielded_ms": yielded.as_millis() as u64,
                            "checked_at_open": h.checked_at_open,
                            "from_position": h.from_position,
                        })
                    }
                    Err(e) => {
                        tracing::error!(
                            error = %e,
                            "store: the WAL's history does not check; reads from the corrupt frame on are refused"
                        );
                        let row = LedgerRow::new(
                            LedgerKind::StoreCorrupt,
                            None,
                            None,
                            json!({"error": e.to_string()}),
                        );
                        if let Some(core) = core.upgrade() {
                            if let Err(e) = core.store.append_ledger(&row) {
                                tracing::warn!(error = %e, "ledger append failed");
                            }
                        }
                        json!({"outcome": "corrupt", "error": e.to_string()})
                    }
                };
                log.end(phase, detail);
            });
        match spawned {
            Ok(h) => Some(h),
            Err(e) => {
                self.startup_log
                    .end(phase, json!({"outcome": "not run", "error": e.to_string()}));
                None
            }
        }
    }

    /// The index's terms, built again after serving when the store's open
    /// found them not whole: a store an older build wrote last
    /// (theseus-lv2). A stretch of `TERMS_STRETCH` keys at a time on the
    /// blocking pool, so a stop waits for one stretch at most, and each next
    /// stretch waits while the machine is busy (theseus-tood); until the
    /// last, the kernel's readers by state read every record, as before. The
    /// background startup phase `store.terms` says how many stretches, and
    /// how long. Then the index's shape, the same way (`build_store_shape`).
    /// Nothing when both are whole.
    pub fn build_store_terms(self: &Arc<Self>) {
        let store = self.store.inner();
        if store.terms_whole() && store.shaped() {
            return;
        }
        let core = Arc::downgrade(self);
        let log = self.startup_log.clone();
        let terms = (!store.terms_whole())
            .then(|| self.startup_log.begin("store.terms", true, Instant::now()));
        tokio::spawn(async move {
            if let Some(phase) = terms {
                let outcome = Self::build_terms_stretches(&core).await;
                log.end(phase, outcome);
            }
            let Some(c) = core.upgrade() else { return };
            c.build_store_shape();
        });
    }

    async fn build_terms_stretches(core: &std::sync::Weak<Self>) -> Value {
        let t0 = Instant::now();
        let (mut at, mut stretches) = (None, 0u64);
        let mut yielded = std::time::Duration::ZERO;
        loop {
            // Each next stretch waits while the machine is busy, holding
            // nothing (theseus-tood).
            if stretches > 0 {
                yielded += crate::pace::quiet().await;
            }
            let Some(store) = core.upgrade().map(|c| c.store.inner().clone()) else {
                break json!({"outcome": "stopped", "stretches": stretches});
            };
            let from = at.take();
            match tokio::task::spawn_blocking(move || store.build_terms(from, TERMS_STRETCH)).await
            {
                Ok(Ok(Some(next))) => {
                    at = Some(next);
                    stretches += 1;
                }
                Ok(Ok(None)) => {
                    // Its stretches' garbage is the allocator's to give back.
                    if let Some(c) = core.upgrade() {
                        c.resident.mark();
                    }
                    break json!({"outcome": "whole", "stretches": stretches,
                                 "ms": (t0.elapsed().as_secs_f64() * 1000.0).round(),
                                 "yielded_ms": yielded.as_millis() as u64});
                }
                Ok(Err(e)) => {
                    tracing::warn!(error = %format!("{e:#}"), "store: building the index's terms failed; the kernel reads every record");
                    break json!({"outcome": "failed", "error": format!("{e:#}")});
                }
                Err(e) => break json!({"outcome": "failed", "error": e.to_string()}),
            }
        }
    }

    /// The index's shape (its counts, clocks, and tags), built again after
    /// serving when an older build wrote the index last (theseus-vm3n.5): a
    /// stretch of `SHAPE_STRETCH` records at a time on the blocking pool, so
    /// a stop waits for one stretch at most. Until the last, the counts walk
    /// and `ledger.tail`'s filtered reads scan, as before. The background
    /// startup phase `store.shape` says how many stretches, and how long.
    pub fn build_store_shape(self: &Arc<Self>) {
        if self.store.inner().shaped() {
            return;
        }
        let phase = self.startup_log.begin("store.shape", true, Instant::now());
        let log = self.startup_log.clone();
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            let t0 = Instant::now();
            let (mut at, mut stretches) = (None, 0u64);
            let mut yielded = std::time::Duration::ZERO;
            let outcome = loop {
                // As the terms' stretches (theseus-tood).
                if stretches > 0 {
                    yielded += crate::pace::quiet().await;
                }
                let Some(store) = core.upgrade().map(|c| c.store.inner().clone()) else {
                    break json!({"outcome": "stopped", "stretches": stretches});
                };
                let from = at.take();
                match tokio::task::spawn_blocking(move || store.build_shape(from, SHAPE_STRETCH))
                    .await
                {
                    Ok(Ok(Some(next))) => {
                        at = Some(next);
                        stretches += 1;
                    }
                    Ok(Ok(None)) => {
                        if let Some(c) = core.upgrade() {
                            c.resident.mark();
                        }
                        break json!({"outcome": "whole", "stretches": stretches,
                                     "ms": (t0.elapsed().as_secs_f64() * 1000.0).round(),
                                     "yielded_ms": yielded.as_millis() as u64});
                    }
                    Ok(Err(e)) => {
                        tracing::warn!(error = %format!("{e:#}"), "store: building the index's shape failed; its counts walk");
                        break json!({"outcome": "failed", "error": format!("{e:#}")});
                    }
                    Err(e) => break json!({"outcome": "failed", "error": e.to_string()}),
                }
            };
            log.end(phase, outcome);
        });
    }

    /// Sweep the spool's raw job output (theseus-2ij), then say so: a
    /// `spool.swept` row, never content, for a sweep that removed a file, and
    /// for the first sweep of a start that found any; and health's last
    /// sweep, always. An empty spool writes nothing, and neither does an
    /// hourly sweep that only keeps what a turn may still read.
    pub fn sweep_spool(&self, first: bool) -> theseus_protocol::SpoolSweep {
        let s = crate::sweep::sweep(
            &self.kernel,
            &self.store,
            &self.spool,
            std::time::SystemTime::now(),
        );
        if s.removed > 0 || (first && s.kept > 0) {
            let row = LedgerRow::new(
                LedgerKind::SpoolSwept,
                None,
                None,
                serde_json::to_value(&s).unwrap_or(Value::Null),
            );
            if let Err(e) = self.store.append_ledger(&row) {
                tracing::warn!(error = %e, "ledger append failed");
            }
        }
        if s.removed > 0 {
            tracing::info!(
                removed = s.removed,
                bytes = s.removed_bytes,
                kept = s.kept,
                "the spool's sweep removed raw job output no result will absorb"
            );
        }
        *self.last_sweep.lock().unwrap() = Some(s.clone());
        s
    }

    /// The spool's last sweep, for health.
    pub fn spool_status(&self) -> theseus_protocol::SpoolStatus {
        theseus_protocol::SpoolStatus {
            last_sweep: self.last_sweep.lock().unwrap().clone(),
        }
    }

    /// The store's refused reads, for health (R4, theseus-15g): the records
    /// list reads skipped because their frame is corrupt, and what repairs it.
    pub fn store_status(&self) -> theseus_protocol::StoreStatus {
        let st = self.store.stats().ok();
        let refused_records = st.as_ref().map_or(0, |s| s.refused_records);
        let index_gap = st.as_ref().and_then(|s| s.index_gap);
        theseus_protocol::StoreStatus {
            refused_records,
            index_gap,
            refused_positions: st.map(|s| s.refused_positions).unwrap_or_default(),
            repair: (refused_records > 0).then(|| crate::restore::REPAIR.into()),
            node_cache: Some(self.store.node_cache().health()),
        }
    }

    /// The crash file the last run left (Review 2's consideration 1), taken
    /// after serving: moved into `crashes/`, said in the log and in a
    /// `server.crashed` row, and kept for health. A start that finds none
    /// keeps the newest one an earlier start found, for health.
    pub fn report_crash(&self, state_dir: &std::path::Path, mode: &str) {
        let status = |c: &crate::crash::Crash, file: &std::path::Path, this_start: bool| {
            theseus_protocol::CrashStatus {
                at_unix_ms: c.at_unix_ms,
                pid: c.pid,
                version: c.version.clone(),
                thread: c.thread.clone(),
                location: c.location.clone(),
                file: file.display().to_string(),
                this_start,
            }
        };
        let found = crate::crash::take(state_dir, mode).unwrap_or_else(|e| {
            tracing::warn!(error = %format!("{e:#}"), "the last run's crash file could not be read");
            None
        });
        let kept = match found {
            Some((c, file)) => {
                tracing::warn!(at_unix_ms = c.at_unix_ms, pid = c.pid, thread = %c.thread,
                    location = %c.location, file = %file.display(),
                    "the last run crashed: a panic; its crash file is kept");
                self.rec(None).record(&crate::fact::start::CrashFound {
                    crash: &c,
                    file: &file.display().to_string(),
                });
                Some(status(&c, &file, true))
            }
            None => crate::crash::last(state_dir, mode).map(|(c, f)| status(&c, &f, false)),
        };
        *self.crash.lock().unwrap() = kept;
    }

    /// The newest crash a start found, for health.
    pub fn crash_status(&self) -> Option<theseus_protocol::CrashStatus> {
        self.crash.lock().unwrap().clone()
    }

    /// The spool's sweeps as a tender after serving (theseus-2ij), never on
    /// the start path: the first now, then one every hour, each on the
    /// blocking pool. Between sweeps it holds the core only weakly, so a
    /// stopped daemon's core is dropped as before.
    pub fn sweep_spool_after_serving(self: &Arc<Self>) {
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut first = true;
            loop {
                let Some(c) = core.upgrade() else {
                    return;
                };
                // And the kept outputs past their keep (theseus-v73m).
                let _ =
                    tokio::task::spawn_blocking(move || (c.sweep_spool(first), c.sweep_outputs()))
                        .await;
                first = false;
                tokio::time::sleep(crate::sweep::EVERY).await;
            }
        });
    }

    /// The temporary blob files a dead writer left (theseus-vipg;
    /// `Blobs::sweep`), swept once after serving, on a thread of its own: it
    /// lists the blobs' directory, so neither the start path nor a stop
    /// waits on it. Only a writer that died before this start leaves them.
    pub fn sweep_blobs_after_serving(&self) {
        let blobs = Arc::downgrade(&self.store.blobs_handle());
        let spawned = std::thread::Builder::new()
            .name("blob-sweep".into())
            .spawn(move || {
                let Some(blobs) = blobs.upgrade() else {
                    return;
                };
                let t0 = Instant::now();
                let s = blobs.sweep();
                if s.removed > 0 {
                    tracing::info!(
                        removed = s.removed,
                        bytes = s.bytes,
                        kept = s.kept,
                        ms = t0.elapsed().as_millis() as u64,
                        "blobs: the temporary files a dead writer left were swept"
                    );
                }
            });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "blobs: the sweep's thread was not started");
        }
    }

    pub fn live_profile(&self) -> (String, String) {
        self.live.read().unwrap().clone()
    }

    /// Restart onto the vault's changed config note (theseus-2fo): the clean
    /// shutdown path runs, and `theseusd` execs its own image with its own
    /// arguments once it sees `restart_requested`. A turn the stop interrupts
    /// resumes after it, as after any stop (theseus-zmgb).
    pub fn restart_onto(&self, r: ConfigRestart) {
        tracing::warn!(
            reference = %r.reference,
            tables = %r.tables.join(", "),
            copy_sha256 = %r.copy_sha256,
            vault_sha256 = %r.vault_sha256,
            "the vault's config note changed since the copy; restarting onto it"
        );
        narrate!(
            self.narrator,
            Config,
            None,
            None,
            "The vault's config note changed since the copy this daemon started from ({}). \
             The daemon restarts onto the vault's version.",
            r.tables.join(", ")
        );
        self.stop_to_restart(r);
    }

    /// Restart onto a change to the settings the owner approved, or back off
    /// one that did not come up (issue 22, `config_change::restart`): the same
    /// clean stop and exec as `restart_onto`, with the marker's path as its
    /// reference.
    pub(crate) fn restart_for(&self, r: ConfigRestart) {
        self.stop_to_restart(r);
    }

    /// The clean stop of a restart in place, for `r`. The stop begins, its row and checkpoint
    /// written, before anyone hears of the restart: the serving loop ends on it at once, and the
    /// runtime's end after that loop could come first, on a fast host, while this thread was still on
    /// its way to the stop. A join that end cut then dropped its lock as a crash does, no stop having
    /// begun, and the next image found the lock held. The `shutdown` wake comes after the restart is
    /// told, so that a loop it ends finds what to exec for.
    fn stop_to_restart(&self, r: ConfigRestart) {
        self.config_gate.restarting(r.clone());
        self.stopping();
        self.restart.send_replace(Some(r));
        self.shutdown.notify_waiters();
    }

    /// The restart asked for, if any.
    pub fn restart_requested(&self) -> Option<ConfigRestart> {
        self.restart.borrow().clone()
    }

    /// Resolves once a restart is asked for: the serving loops end on it.
    pub async fn restart_asked(&self) {
        let mut rx = self.restart.subscribe();
        let _ = rx.wait_for(Option::is_some).await;
    }
}

#[cfg(test)]
impl Parts {
    /// Parts for tests: one provider (a `FakeProvider`) under the config's
    /// default provider name, no secrets, no telemetry, and jobs run on a thread.
    /// A job that runs `theseus` by name runs a stand-in that writes down what it
    /// was asked (`test_support::stub_cli`), so no test reaches the developer's own
    /// daemon, whatever `HOME` and `PATH` the suite was started with.
    ///
    /// Tools are not deferred in a test's core unless it turns `[tools.defer]` on
    /// after this (`tests_defer`): a stand-in model that calls a tool of a family
    /// the place does not load by default would be answered with the search's
    /// words (theseus-7m7w.2), and most tests are not about that.
    pub fn for_tests(mut cfg: Config, provider: Arc<dyn Provider>, store: Store) -> Self {
        cfg.tools.defer.enabled = false;
        crate::test_support::stub_cli::first_on_path(&mut cfg);
        // No posted digest in a test unless it asks (theseus-ss36w).
        cfg.discord.digest_at = vec![];
        // No date or git block in a test's request unless it asks: the tests
        // that read a request's tail exactly would each carry it.
        cfg.project.tail_facts.get_or_insert(false);
        let mut providers = BTreeMap::new();
        providers.insert(cfg.model.provider.clone(), provider);
        Self {
            cfg,
            providers,
            store,
            secrets: SecretBoard::empty(),
            startup_log: Arc::default(),
            telemetry: Some(Telemetry::disabled()),
            scrubber: Arc::new(Scrubber::default()),
            launcher: Arc::new(crate::toolrun::InlineLauncher),
            config_gate: ConfigGate::file("test"),
            toollets: vec![],
            cpu_cores: None,
            ladder_writer: false,
        }
    }
}

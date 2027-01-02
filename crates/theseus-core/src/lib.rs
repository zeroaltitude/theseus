//! Theseus kernel. See `docs/the-ship-of-theseus.md`.
//!
//! M0 First light: config and secrets from 1Password, a turn runner with an
//! empty tool list, an Advancer (the turn's today is `UntilNoToolCalls`).
//! (M0's hook events, defined but never handled, came out in theseus-hco.)
//! M1 Keel: the WAL store. M2 Kernel: executions, actions, completions, the
//! spool, admission, budgets, the harness loop (`theseus-kernel` + `harness`).

pub mod advancer;
pub mod answered;
pub mod approval;
pub mod arrangement;
pub mod ask;
pub mod at_once;
pub mod attach;
pub mod aws;
pub mod bench;
mod beside;
pub mod binary;
pub mod blobs;
pub mod books;
pub mod broker;
pub mod bus;
pub mod call_groups;
pub mod cancel;
pub mod card;
pub mod catalog;
pub mod category_recall;
pub mod ceiling;
pub mod census;
pub mod cgroup;
pub mod chat_acts;
pub mod check;
pub mod commitments;
pub mod compiler;
pub mod config;
pub mod config_change;
pub mod config_copy;
pub mod config_gate;
pub mod conns;
pub mod consolidate;
pub mod content;
pub mod content_scene;
pub mod context_files;
pub mod context_parts;
pub mod copies;
pub mod correction;
pub mod cpu;
pub mod crash;
pub mod day_ceiling;
mod day_unbooked;
pub mod defcon;
pub mod disk;
pub mod draft;
pub mod egress;
pub mod engage;
pub mod exchange;
pub mod exits;
pub mod extend;
pub mod external;
pub mod fact;
pub mod features;
pub mod file_read;
pub mod first_request;
pub mod flow;
pub mod forecast;
pub mod fork;
pub mod generic_folder;
pub mod github;
pub mod github_acts;
pub mod glide;
pub mod google;
pub mod graph;
pub mod harness;
pub mod history_tool;
pub mod hosts;
pub mod identity;
pub mod import;
pub mod improve;
pub mod initiative;
pub mod item_labels;
pub(crate) mod job_model;
pub mod jobs_left;
pub mod judge;
pub mod ladder;
pub mod landing;
pub mod last_request;
pub mod learning;
pub mod ledger;
pub mod ledger_gap;
pub mod ledger_pin;
pub mod look;
pub mod lsp;
mod machine_status;
pub mod mcp;
pub mod mcp_server;
pub mod memory_lookup;
pub mod memory_pass;
pub mod moved;
pub mod named_sum;
pub mod names;
pub mod narrative;
pub mod native;
mod needs_rows;
pub mod needs_you;
pub mod node;
pub mod node_cache;
pub(crate) mod once;
pub mod one_call;
pub mod one_shot;
pub mod ontology;
pub mod outbound;
pub mod outbox;
pub mod outputs;
pub mod owed_call;
pub mod own_bench;
pub mod owner_acts;
pub mod owner_note;
pub mod owner_proof;
pub mod owner_words;
mod pace;
pub mod pacer;
pub mod pack_names;
pub mod page_images;
pub mod parked;
mod part;
pub mod partner_tools;
pub mod partners;
pub mod payload;
pub mod peer;
pub mod peer_proc;
pub mod persona;
pub mod persona_import;
pub mod persona_recall;
pub mod personas;
pub mod place_warnings;
pub mod places;
pub mod planning;
pub mod policy;
pub mod prefix;
pub mod profile_tool;
pub mod project;
pub mod project_context;
pub mod project_tool;
pub mod proposal_cards;
pub mod proposals_offer;
pub mod provider;
pub mod pursuit;
mod pursuit_end;
pub mod pursuit_lines;
pub mod push;
pub mod quoted;
pub mod quotes;
pub mod reach;
pub mod recall;
pub mod release;
pub mod resident;
pub mod restore;
pub mod retract;
pub mod rewind;
pub mod rex;
pub mod routine;
pub mod routine_tool;
pub mod routing;
pub mod rpc;
pub mod rule_notice;
pub mod sandbox;
pub mod scrub;
pub mod secrets;
pub mod self_card;
pub mod server_name;
pub mod session;
pub(crate) mod shelves;
pub mod signing;
pub mod standing;
mod started;
pub mod startup;
pub mod store;
pub mod stub;
pub mod succession;
pub mod sudo;
pub mod surface;
pub mod sweep;
pub mod sweep_notice;
pub mod taken;
pub mod task;
mod task_card;
pub mod task_fan_out;
pub mod task_graph;
mod task_home;
pub mod task_lineage;
pub mod task_message;
pub mod task_panel;
mod task_review;
pub mod task_self;
pub mod task_start;
pub mod task_wait;
pub mod telemetry;
pub mod tender;
pub mod term;
pub mod thread_recall;
pub mod threads;
pub mod tighten;
pub mod tool_allow;
pub mod tool_set;
pub mod tool_words;
pub mod toolrun;
pub mod tools_defer;
pub mod trace;
pub mod transcripts;
pub mod turn;
pub mod unlanded;
pub mod verdict_form;
pub mod view;
pub mod view_gate;
pub mod voice;
pub mod wake;
pub mod wake_home;
pub mod wake_tools;
pub mod wake_when;
pub mod warm;
pub mod watch;
pub mod watch_tool;
pub mod web;
pub mod webui;
mod work_now;
mod work_phase;
mod wrapper_lost;
/// What the harness did with the owner's yes, for the turn it starts (theseus-2yowd).
pub mod yes_fact;

pub use config::Config;
pub use rpc::Core;

pub const NAME: &str = "theseus";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The commit the running binary was built from (theseus-9o5n): a constant
/// of the binary that serves, which names it once, before its core is built
/// (theseusd's build script takes it at compile time). The core is a library
/// of that binary, so the binary says it; a core in a test has none.
static COMMIT: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Name the binary's commit, once: a later call changes nothing. An empty
/// commit (a build outside a git checkout) is none.
pub fn set_commit(commit: &'static str) {
    if !commit.is_empty() {
        let _ = COMMIT.set(commit);
    }
}

/// This binary's build, as health and `server.started` name it.
pub fn build() -> theseus_protocol::Build {
    theseus_protocol::Build {
        version: VERSION.into(),
        commit: COMMIT.get().map(|c| (*c).to_string()),
    }
}

pub fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::now_v7().simple())
}

/// When [`new_id`] minted `id`, in Unix milliseconds: a UUIDv7's first 48
/// bits. None for an id of any other shape.
pub fn id_ms(id: &str) -> Option<u64> {
    let (_, tail) = id.rsplit_once('_')?;
    let u = uuid::Uuid::try_parse(tail).ok()?;
    (u.get_version_num() == 7).then(|| (u.as_u128() >> 80) as u64)
}

/// The shared shape for a list that must be complete (theseus-3i6d1):
/// `crates/complete.rs`, one file included by each crate that needs it
/// rather than a dependency of its own. `outbox::tests` uses it to hold
/// `outbox::OPERATOR_KINDS` against a walk of this crate's own operator
/// call sites, and `aws::tests_secret_shapes` to hold `MARKED` against a
/// walk of the catalog.
#[cfg(test)]
mod complete {
    include!("../../complete.rs");
}
#[cfg(test)]
mod scratch;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests_act_open;
#[cfg(test)]
mod tests_actor;
#[cfg(test)]
mod tests_approvals;
#[cfg(test)]
mod tests_arrangement;
#[cfg(test)]
mod tests_arrangement_quote;
#[cfg(test)]
mod tests_ask;
#[cfg(test)]
mod tests_at_once;
#[cfg(test)]
mod tests_audit;
#[cfg(test)]
mod tests_backfill;
#[cfg(test)]
mod tests_behind;
#[cfg(test)]
mod tests_binding;
#[cfg(test)]
mod tests_binding_routed;
#[cfg(test)]
mod tests_books;
#[cfg(test)]
mod tests_bot_turns;
#[cfg(test)]
mod tests_budget_loop;
#[cfg(test)]
mod tests_budgets;
#[cfg(test)]
mod tests_call;
#[cfg(test)]
mod tests_call_ids;
#[cfg(test)]
mod tests_cancel;
#[cfg(test)]
mod tests_cancelled_turn;
#[cfg(test)]
mod tests_ceilings;
#[cfg(test)]
mod tests_census;
#[cfg(test)]
mod tests_chat_acts;
#[cfg(test)]
mod tests_check;
#[cfg(test)]
mod tests_check_view;
#[cfg(test)]
mod tests_checkpoint_effort;
#[cfg(test)]
mod tests_checkpoint_open;
#[cfg(test)]
mod tests_children_complete;
#[cfg(test)]
mod tests_cite;
#[cfg(test)]
mod tests_classify_before;
#[cfg(test)]
mod tests_code;
#[cfg(test)]
mod tests_code_by_name;
#[cfg(test)]
mod tests_code_pointers;
#[cfg(test)]
mod tests_code_read_gap;
#[cfg(test)]
mod tests_code_read_offer;
#[cfg(test)]
mod tests_code_unoutlined;
#[cfg(test)]
mod tests_coding_hint;
#[cfg(test)]
mod tests_coding_offer;
#[cfg(test)]
mod tests_commitments;
#[cfg(test)]
mod tests_concealed;
#[cfg(test)]
mod tests_config;
#[cfg(test)]
mod tests_content_items;
#[cfg(test)]
mod tests_content_kind;
#[cfg(test)]
mod tests_content_late;
#[cfg(test)]
mod tests_content_owner;
#[cfg(test)]
mod tests_content_race;
#[cfg(test)]
mod tests_context;
#[cfg(test)]
mod tests_context_held;
#[cfg(test)]
mod tests_continuations;
#[cfg(test)]
mod tests_cut_last;
#[cfg(test)]
mod tests_cut_sites;
#[cfg(test)]
mod tests_cut_stored;
#[cfg(test)]
mod tests_day_ceiling;
#[cfg(test)]
mod tests_day_notify;
#[cfg(test)]
mod tests_day_total;
#[cfg(test)]
mod tests_defer;
#[cfg(test)]
mod tests_detour;
#[cfg(test)]
mod tests_disk_watch;
#[cfg(test)]
mod tests_dispatch;
#[cfg(test)]
mod tests_drive;
#[cfg(test)]
mod tests_effort_beta;
#[cfg(test)]
mod tests_effort_lapse;
#[cfg(test)]
mod tests_effort_memory;
#[cfg(test)]
mod tests_effort_sticky;
#[cfg(test)]
mod tests_egress;
#[cfg(test)]
mod tests_end_note;
#[cfg(test)]
mod tests_engage;
#[cfg(test)]
mod tests_exchange_end;
#[cfg(test)]
mod tests_explain;
#[cfg(test)]
mod tests_failures;
#[cfg(test)]
mod tests_fallback;
#[cfg(test)]
mod tests_families;
#[cfg(test)]
mod tests_fan_out_cue;
#[cfg(test)]
mod tests_fan_out_ops;
#[cfg(test)]
mod tests_find_sticks;
#[cfg(test)]
mod tests_first_request;
#[cfg(test)]
mod tests_fit;
#[cfg(test)]
mod tests_floor_config_copies;
#[cfg(test)]
mod tests_floor_crash;
#[cfg(test)]
mod tests_floor_shapes;
#[cfg(test)]
mod tests_floor_stdio;
#[cfg(test)]
mod tests_focus;
#[cfg(test)]
mod tests_focus_route;
#[cfg(test)]
mod tests_fork;
#[cfg(test)]
mod tests_fresh_recall;
#[cfg(test)]
mod tests_given;
#[cfg(test)]
mod tests_glide;
#[cfg(test)]
mod tests_grants;
#[cfg(test)]
mod tests_harness;
#[cfg(test)]
mod tests_history_raw;
#[cfg(test)]
mod tests_history_reach;
#[cfg(test)]
mod tests_hold_compile;
#[cfg(test)]
mod tests_hold_pin;
#[cfg(test)]
mod tests_horizon;
#[cfg(test)]
mod tests_imports;
#[cfg(test)]
mod tests_inbound;
#[cfg(test)]
mod tests_initiative;
#[cfg(test)]
mod tests_injection_tiers;
#[cfg(test)]
mod tests_issue73;
#[cfg(test)]
mod tests_item_labels;
#[cfg(test)]
mod tests_job_ask;
#[cfg(test)]
mod tests_job_handles;
#[cfg(test)]
mod tests_job_sites;
#[cfg(test)]
mod tests_job_wait_unnamed;
#[cfg(test)]
mod tests_jobcap;
#[cfg(test)]
mod tests_jobs;
#[cfg(test)]
mod tests_judge;
#[cfg(test)]
mod tests_judge_budget;
#[cfg(test)]
mod tests_judge_reads;
#[cfg(test)]
mod tests_judge_surfaces;
#[cfg(test)]
mod tests_kept;
#[cfg(test)]
mod tests_label_keys;
#[cfg(test)]
mod tests_label_notices;
#[cfg(test)]
mod tests_ladder;
#[cfg(test)]
mod tests_ladder_route_v10;
#[cfg(test)]
mod tests_ladder_unread;
#[cfg(test)]
mod tests_layouts;
#[cfg(test)]
mod tests_leaks;
#[cfg(test)]
mod tests_learn_loop;
#[cfg(test)]
mod tests_learning;
#[cfg(test)]
mod tests_limits_notify;
#[cfg(test)]
mod tests_lsp;
#[cfg(test)]
mod tests_lsp_again;
#[cfg(test)]
mod tests_lsp_deps;
#[cfg(test)]
mod tests_lsp_edits;
#[cfg(test)]
mod tests_lsp_late;
#[cfg(test)]
mod tests_lsp_life;
#[cfg(test)]
mod tests_lsp_mirror;
#[cfg(test)]
mod tests_lsp_nav;
#[cfg(test)]
mod tests_lsp_overlay;
#[cfg(test)]
mod tests_lsp_unanswered;
#[cfg(test)]
mod tests_lsp_view;
#[cfg(test)]
mod tests_m3;
#[cfg(test)]
mod tests_manifest_harness;
#[cfg(test)]
mod tests_marker;
#[cfg(test)]
mod tests_mask;
#[cfg(test)]
mod tests_mcp_history;
#[cfg(test)]
mod tests_mcp_memory;
#[cfg(test)]
mod tests_memory_arm;
#[cfg(test)]
mod tests_message_refusal;
#[cfg(test)]
mod tests_money;
#[cfg(test)]
mod tests_names;
#[cfg(test)]
mod tests_names_label;
#[cfg(test)]
mod tests_native_hint;
#[cfg(test)]
mod tests_next;
#[cfg(test)]
mod tests_notice_book;
#[cfg(test)]
mod tests_notices;
#[cfg(test)]
mod tests_observability;
#[cfg(test)]
mod tests_offer;
#[cfg(test)]
mod tests_old_store;
#[cfg(test)]
mod tests_old_threads;
#[cfg(test)]
mod tests_one_call;
#[cfg(test)]
mod tests_one_hour;
#[cfg(test)]
mod tests_one_turn;
#[cfg(test)]
mod tests_onto;
#[cfg(test)]
mod tests_onto_class;
#[cfg(test)]
mod tests_onto_digest;
#[cfg(test)]
mod tests_onto_judged;
#[cfg(test)]
mod tests_onto_mint;
#[cfg(test)]
mod tests_onto_names;
#[cfg(test)]
mod tests_onto_notice;
#[cfg(test)]
mod tests_onto_other;
#[cfg(test)]
mod tests_onto_sweep;
#[cfg(test)]
#[cfg(test)]
mod tests_ontology;
#[cfg(test)]
mod tests_ontology_bind;
#[cfg(test)]
mod tests_ontology_undo;
#[cfg(test)]
mod tests_open_task;
#[cfg(test)]
mod tests_output;
#[cfg(test)]
mod tests_outside_text;
#[cfg(test)]
mod tests_overflow;
#[cfg(test)]
mod tests_own_file;
#[cfg(test)]
mod tests_own_file_accept;
#[cfg(test)]
mod tests_own_file_start;
#[cfg(test)]
mod tests_own_words;
#[cfg(test)]
mod tests_owner_acts;
#[cfg(test)]
mod tests_owner_note;
#[cfg(test)]
mod tests_pace;
#[cfg(test)]
mod tests_panels;
#[cfg(test)]
mod tests_payload;
#[cfg(test)]
mod tests_persona;
#[cfg(test)]
mod tests_persona_layer;
#[cfg(test)]
mod tests_persona_recall;
#[cfg(test)]
mod tests_personas;
#[cfg(test)]
mod tests_places;
#[cfg(test)]
mod tests_places_lock;
#[cfg(test)]
mod tests_plain_cuts;
#[cfg(test)]
mod tests_plan_doors;
#[cfg(test)]
mod tests_priced_off_peak;
#[cfg(test)]
mod tests_private_view;
#[cfg(test)]
mod tests_proc_cap;
#[cfg(test)]
mod tests_profile_list;
#[cfg(test)]
mod tests_progress;
#[cfg(test)]
mod tests_project_close;
#[cfg(test)]
mod tests_project_context;
#[cfg(test)]
mod tests_project_tasks;
#[cfg(test)]
mod tests_projects;
#[cfg(test)]
mod tests_promise_guard;
#[cfg(test)]
mod tests_pursuit;
#[cfg(test)]
mod tests_pursuit_ends;
#[cfg(test)]
mod tests_push;
#[cfg(test)]
mod tests_push_once;
#[cfg(test)]
mod tests_reach;
#[cfg(test)]
mod tests_reask;
#[cfg(test)]
mod tests_rebase_view;
#[cfg(test)]
mod tests_recall;
#[cfg(test)]
mod tests_recall_deadline;
#[cfg(test)]
mod tests_recall_loading;
#[cfg(test)]
mod tests_recall_neighbour;
#[cfg(test)]
mod tests_recall_node;
#[cfg(test)]
mod tests_recall_plain;
#[cfg(test)]
mod tests_recall_precision;
#[cfg(test)]
mod tests_recall_share;
#[cfg(test)]
mod tests_recall_standin;
#[cfg(test)]
mod tests_recall_words;
#[cfg(test)]
mod tests_refused;
#[cfg(test)]
mod tests_registry;
#[cfg(test)]
mod tests_reminders;
#[cfg(test)]
mod tests_replay;
#[cfg(test)]
mod tests_rerank;
#[cfg(test)]
mod tests_rerank_labels;
#[cfg(test)]
mod tests_rerank_links;
#[cfg(test)]
mod tests_rerank_live;
#[cfg(test)]
mod tests_resident_peak;
#[cfg(test)]
mod tests_retired_reads;
#[cfg(test)]
mod tests_retract;
#[cfg(test)]
mod tests_retry;
#[cfg(test)]
mod tests_rex;
#[cfg(test)]
mod tests_route;
#[cfg(test)]
mod tests_route_base;
#[cfg(test)]
mod tests_route_cliff;
#[cfg(test)]
mod tests_route_cold;
#[cfg(test)]
mod tests_route_correct;
#[cfg(test)]
mod tests_route_data;
#[cfg(test)]
mod tests_route_defer;
#[cfg(test)]
mod tests_route_effort;
#[cfg(test)]
mod tests_route_family;
#[cfg(test)]
mod tests_route_late;
#[cfg(test)]
mod tests_route_measure;
#[cfg(test)]
mod tests_route_model;
#[cfg(test)]
mod tests_route_model_open;
#[cfg(test)]
mod tests_route_open;
#[cfg(test)]
mod tests_route_unsure;
#[cfg(test)]
mod tests_route_vocab;
#[cfg(test)]
mod tests_route_wait;
#[cfg(test)]
mod tests_route_warm;
#[cfg(test)]
mod tests_routine_stop;
#[cfg(test)]
mod tests_routine_task;
#[cfg(test)]
mod tests_routine_trust;
#[cfg(test)]
mod tests_routines;
#[cfg(test)]
mod tests_sandbox;
#[cfg(test)]
mod tests_security;
#[cfg(test)]
mod tests_self_card;
#[cfg(test)]
mod tests_send_path;
#[cfg(test)]
mod tests_session_dir;
#[cfg(test)]
mod tests_shelves;
#[cfg(test)]
mod tests_signing;
#[cfg(test)]
mod tests_sink_backlog;
#[cfg(test)]
mod tests_sink_between;
#[cfg(test)]
mod tests_sink_blobs;
#[cfg(test)]
mod tests_sink_busy;
#[cfg(test)]
mod tests_sink_flush;
#[cfg(test)]
mod tests_situation;
#[cfg(test)]
mod tests_small_core;
#[cfg(test)]
mod tests_spend_window;
#[cfg(test)]
mod tests_split;
#[cfg(test)]
mod tests_stack;
#[cfg(test)]
mod tests_standing_history;
#[cfg(test)]
mod tests_status_cache;
#[cfg(test)]
mod tests_steer;
#[cfg(test)]
mod tests_steps;
#[cfg(test)]
mod tests_stop_nudge;
#[cfg(test)]
mod tests_stopping;
#[cfg(test)]
mod tests_stub_kinds;
#[cfg(test)]
mod tests_sudo;
#[cfg(test)]
mod tests_task_brief;
#[cfg(test)]
mod tests_task_budget;
#[cfg(test)]
mod tests_task_checkpoint;
#[cfg(test)]
mod tests_task_claim_refusal;
#[cfg(test)]
mod tests_task_claims;
#[cfg(test)]
mod tests_task_close;
#[cfg(test)]
mod tests_task_create_refusal;
#[cfg(test)]
mod tests_task_fan_out;
#[cfg(test)]
mod tests_task_graph;
#[cfg(test)]
mod tests_task_informs;
#[cfg(test)]
mod tests_task_join;
#[cfg(test)]
mod tests_task_layers;
#[cfg(test)]
mod tests_task_lineage;
#[cfg(test)]
mod tests_task_report;
#[cfg(test)]
mod tests_task_reports_of;
#[cfg(test)]
mod tests_task_search;
#[cfg(test)]
mod tests_task_self;
#[cfg(test)]
mod tests_task_start;
#[cfg(test)]
mod tests_task_stopping;
#[cfg(test)]
mod tests_task_view;
#[cfg(test)]
mod tests_task_wait;
#[cfg(test)]
mod tests_task_wakes;
#[cfg(test)]
mod tests_tasks;
#[cfg(test)]
mod tests_tasks_deferred;
#[cfg(test)]
mod tests_tasks_wake;
#[cfg(test)]
mod tests_tender;
#[cfg(test)]
mod tests_term;
#[cfg(test)]
mod tests_terse_offer;
#[cfg(test)]
mod tests_thinking_writer;
#[cfg(test)]
mod tests_tier_manifest;
#[cfg(test)]
mod tests_tier_work;
#[cfg(test)]
mod tests_tiering;
#[cfg(test)]
mod tests_todo;
#[cfg(test)]
mod tests_told_here;
#[cfg(test)]
mod tests_tool_recall;
#[cfg(test)]
mod tests_tool_words;
#[cfg(test)]
mod tests_trim_tokens;
#[cfg(test)]
mod tests_trivial_tools;
#[cfg(test)]
mod tests_turn_checkpoint;
#[cfg(test)]
mod tests_turn_effort;
#[cfg(test)]
mod tests_turn_effort_open;
#[cfg(test)]
mod tests_turn_progress;
#[cfg(test)]
mod tests_turn_reserve;
#[cfg(test)]
mod tests_turn_retry;
#[cfg(test)]
mod tests_unread_logs;
#[cfg(test)]
mod tests_view_between;
#[cfg(test)]
mod tests_view_compile;
#[cfg(test)]
mod tests_view_everywhere;
#[cfg(test)]
mod tests_view_gate;
#[cfg(test)]
mod tests_view_hand_backs;
#[cfg(test)]
mod tests_view_memory;
#[cfg(test)]
mod tests_view_memory_r2;
#[cfg(test)]
mod tests_view_people;
#[cfg(test)]
mod tests_view_recall;
#[cfg(test)]
mod tests_view_record;
#[cfg(test)]
mod tests_view_resume;
#[cfg(test)]
mod tests_view_since;
#[cfg(test)]
mod tests_view_sources;
#[cfg(test)]
mod tests_view_topic;
#[cfg(test)]
mod tests_view_unread;
#[cfg(test)]
mod tests_wait_cost;
#[cfg(test)]
mod tests_waiting_split;
#[cfg(test)]
mod tests_wake_note;
#[cfg(test)]
mod tests_wake_route;
#[cfg(test)]
mod tests_wakes;
#[cfg(test)]
mod tests_web_offer;
#[cfg(test)]
mod tests_who_am_i;
#[cfg(test)]
mod tests_work;
#[cfg(test)]
mod tests_work_doing;

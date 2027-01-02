//! The Discord binding (spec P5, M3): one guild, direct messages and one text
//! channel. It runs in the daemon's process, beside the core, and reaches the
//! core two ways (theseus-0g4).
//!
//! - **What a person does goes through the protocol**, over an in-process
//!   connection (`rpc_client.rs`) on the Discord surface, so the core judges it
//!   as it judges the web UI's and the CLI's: a message is a `turn.submit`, a
//!   button press an `action.confirm`, `/stop` an `execution.stop`, "should
//!   have asked" a `policy.tighten`, `/trust` a `content.clear` an item, and the
//!   listings and cancels of `/tasks`, `/wakes`, and `/cancel` theirs too. It
//!   watches the sessions behind its places the same way (`session.watch`),
//!   for live progress: a streamed reply as edited messages, the tool calls as
//!   they run.
//! - **What it delivers and reports, it reads and writes in the core
//!   directly**: the outbox, whose posts it delivers in order per place and
//!   once (the courier, theseus-q4v), the question behind each card, the
//!   place rule (who the owner is, and which places are private), its state
//!   on the bindings board and its ledger rows, and at its start the secrets
//!   and the startup log.
//!
//! What is Discord's alone stays here: the gateway, the rendering, the confirm
//! button, and the slash commands.

pub mod bindings;
mod courier;
mod desk;
mod diskwords;
mod files;
pub mod pair;
mod policy;
pub mod render;
pub mod rpc_client;
mod runtime;
#[cfg(test)]
mod tests_board;
#[cfg(test)]
mod tests_cite;
#[cfg(test)]
mod tests_default_forum;
#[cfg(test)]
mod tests_dm_flow_golden;
#[cfg(test)]
mod tests_fold;
#[cfg(test)]
mod tests_fold_default;
#[cfg(test)]
mod tests_fold_note;
#[cfg(test)]
mod tests_fold_outage;
#[cfg(test)]
mod tests_fold_press;
#[cfg(test)]
mod tests_forum_archive;
#[cfg(test)]
mod tests_gate_rig;
#[cfg(test)]
mod tests_gateway;
#[cfg(test)]
mod tests_his_words;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_notify_channel;
#[cfg(test)]
mod tests_outbox;
#[cfg(test)]
mod tests_owner_note;
#[cfg(test)]
mod tests_places_awaited;
#[cfg(test)]
mod tests_planning;
#[cfg(test)]
mod tests_plans;
#[cfg(test)]
mod tests_process;
#[cfg(test)]
mod tests_project_file;
#[cfg(test)]
mod tests_project_items;
#[cfg(test)]
mod tests_sched;
#[cfg(test)]
mod tests_show;
#[cfg(test)]
mod tests_silent;
#[cfg(test)]
mod tests_task_channels;
#[cfg(test)]
mod tests_task_home;
#[cfg(test)]
mod tests_task_owed;
#[cfg(test)]
mod tests_task_threads;
#[cfg(test)]
mod tests_task_untold;
#[cfg(test)]
mod tests_task_watch;
#[cfg(test)]
mod tests_typing;
#[cfg(test)]
mod tests_walk1b;
#[cfg(test)]
mod tests_war_room;
pub mod viewers;

pub use bindings::{Bindings, EXAMPLE_BINDINGS};
pub use courier::{nonce, NONCE_WINDOW_MS};
pub use runtime::run;

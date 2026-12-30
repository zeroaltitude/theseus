//! The holds a store still has on trusted repositories, ended (build 316).
//!
//! Until then a conversation that carried the `injection` label held every
//! trusted repository (`project.held.<repo_id>`): no conversation read a
//! changed instruction file there until the owner trusted the repository
//! again. No label holds one any more, and nothing reads these records. This
//! takes them out at the first start and tells the owner, once, which files
//! are read again: the note's records and the end of the holds are one frame.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use serde_json::json;
use theseus_store::{kinds, Store as _};

use super::change::{self, Seen};
use super::trust::Grants;
use crate::config::OnChange;
use crate::rpc::Core;

/// The META key prefix of a hold, by `flow::spec::repo_id`.
pub const HELD_PREFIX: &str = "project.held.";

/// How many files the note names of one repository.
const NAMED: usize = 8;

/// What a hold kept back in one repository.
struct Freed {
    root: String,
    files: Vec<String>,
}

impl Core {
    /// After serving: end the holds, off the runtime's workers.
    pub fn let_repositories_go(self: &Arc<Self>) {
        let core = self.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(e) = core.end_repository_holds() {
                tracing::warn!(error = %format!("{e:#}"),
                    "the holds on trusted repositories were not taken out: tried again at the next start");
            }
        });
    }

    /// End every hold the store has, and tell the owner which files are read again, when any is. How many ended.
    pub fn end_repository_holds(&self) -> Result<usize> {
        let held: Vec<String> = (self.store.inner())
            .latest_with_prefix(kinds::META, HELD_PREFIX)?
            .into_iter()
            .filter_map(|r| r.key)
            .collect();
        if held.is_empty() {
            return Ok(0);
        }
        let grants = Grants::read(&self.store)?;
        let mut freed = Vec::new();
        for key in &held {
            let id = &key[HELD_PREFIX.len()..];
            // A repository no longer trusted is not read, held or not.
            let Some(g) = grants.repos.get(id) else {
                continue;
            };
            let root = Path::new(&g.root);
            let now = change::grant(
                &self.runner.context_files,
                root,
                root,
                theseus_protocol::now_unix_ms(),
            );
            let was = Seen::read(&self.store, id).unwrap_or_default();
            let files: Vec<String> = (change::diff(&was, &now).iter())
                .filter(|c| !c.is_gone())
                .map(|c| c.path.clone())
                .collect();
            if !files.is_empty() {
                freed.push(Freed {
                    root: g.root.clone(),
                    files,
                });
            }
        }
        let mut frame: Vec<_> = (held.iter())
            .map(|k| theseus_store::NewRecord::delete_meta(k))
            .collect();
        let mut told = None;
        if !freed.is_empty() {
            let text = note(&freed, self.cfg.project.on_change());
            let (post, records) = self
                .outbox
                .stage_to_operator(None, json!({"kind": "notice", "text": text}))?;
            frame.extend(records);
            told = Some(post);
        }
        self.store.append(&frame)?;
        if let Some(post) = told {
            self.outbox.posted(&post);
        }
        Ok(held.len())
    }
}

/// The owner's note.
fn note(freed: &[Freed], posture: OnChange) -> String {
    let mut said = String::from(
        "Until now, text that looked like an attempt to steer me kept changed instruction files of your trusted \
         repositories from being read, in every conversation. That hold is gone.",
    );
    said.push_str(match posture {
        OnChange::Ask => {
            " You have me ask before a change there is read, so these still wait for you:"
        }
        OnChange::Notice => " These changed while it stood, and are read again from now on:",
    });
    for f in freed {
        let more = f.files.len().saturating_sub(NAMED);
        let mut names: Vec<String> = (f.files.iter().take(NAMED))
            .map(|p| format!("`{p}`"))
            .collect();
        if more > 0 {
            names.push(format!("{more} more"));
        }
        said.push_str(&format!("\n- in `{}`: {}", f.root, names.join(", ")));
    }
    crate::owner_note::detailed(
        &crate::owner_note::note(
            crate::owner_note::Kind::Fyi,
            "Changed instruction files are read again",
            "",
            &said,
        ),
        &["`theseus project untrust PATH` stops the reading of a repository's files"],
    )
}

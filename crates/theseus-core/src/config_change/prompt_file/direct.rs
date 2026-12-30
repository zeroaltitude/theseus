//! A line for the owner's own instruction file that he keeps by a press on another card of his: the owner card's Keep
//! (`rpc/card.rs`). That press is the yes, so no second card is asked, and it is held to what a yes to
//! `config.propose_file` is: the same write (`Core::write_prompt_file`), which accepts the text it writes; the same
//! refusal while another text lies on disk (`put::held_base`); the same row, copy and undo.

use serde_json::json;
use theseus_protocol::own_file::OwnFileState;
use theseus_protocol::{LedgerKind, StandingKind, StandingScope};
use theseus_store::{kinds, NewRecord};

use super::{own_path, put, resolve, text_of, tools, KIND};
use crate::config_change::answer::one_write;
use crate::config_change::shown;
use crate::config_change::write::{self, Kept};
use crate::ledger::LedgerRow;
use crate::project_context::own_file::Look;
use crate::rpc::Core;

/// What he is told when the file on disk is not the version he accepted: nothing is written, and his question waits.
pub const ACCEPT_FIRST: &str =
    "your own instruction file on disk is not the version you accepted, so nothing was written and this \
     question stays open. Accept your file first (tell Theseus it is accepted and press Approve on its card, or \
     `theseus own-file accept` at your terminal), then answer again";

/// Where a line holds, in words after it: nothing for everywhere. One file holds for every place, so a line for one
/// place says so itself.
pub fn only_in(scope: &StandingScope) -> String {
    match scope {
        StandingScope::Everywhere => String::new(),
        StandingScope::Session(s) => format!(" (only in the conversation {s})"),
        StandingScope::Place(p) => format!(" (only in the place {p})"),
        StandingScope::Surface(s) => format!(" (only when he writes through {s})"),
        StandingScope::Persona(p) => format!(" (only when you speak as the persona {p})"),
    }
}

/// `text` as one line of the file, a list item.
pub fn line_of(text: &str) -> String {
    format!(
        "- {}",
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}

/// The line a standing record's words become: a fact and a preference are about the owner, an order is the rule itself.
pub fn line_for(kind: StandingKind, text: &str, scope: &StandingScope) -> String {
    let about = match kind {
        StandingKind::Order => "",
        StandingKind::Preference | StandingKind::Fact => "About the owner: ",
    };
    line_of(&format!("{about}{text}{}", only_in(scope)))
}

/// The change a kept line made: none when the file already said it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Added(pub Option<u32>);

impl Core {
    /// The lines of the owner's own instruction file as he accepted it, without their list marks; none of the empty
    /// ones and no heading.
    pub(crate) fn own_lines(&self) -> Vec<String> {
        let look = Look::of(&self.cfg, &self.store, &self.runner.context_files);
        look.accepted_text()
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().trim_start_matches(['-', '*']).trim())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect()
    }

    /// Put `line` at the end of the owner's own instruction file, on his press through `via` that `asked` names, and
    /// accept the text written. A file that already holds the line is left as it is, so an answer made again after a
    /// crash settles. Why not, else, in words for him.
    pub(crate) fn add_own_line(
        &self,
        line: &str,
        asked: &str,
        by: &str,
        via: &str,
    ) -> Result<Added, String> {
        let state = &self.tools.config_change.state;
        let _one = one_write(&self.tools.config_change)?;
        let named = resolve(self, &own_path(&self.cfg).display().to_string())?;
        let before = text_of(&named)?;
        if let Some(why) = put::held_base(self, &self.carried_as(&named.path), &before) {
            return Err(match self.own_file_show().state {
                OwnFileState::Differs
                | OwnFileState::Gone
                | OwnFileState::New
                | OwnFileState::NotAccepted => ACCEPT_FIRST.into(),
                _ => why,
            });
        }
        if before.lines().any(|l| l.trim_end() == line) {
            return Ok(Added(None));
        }
        let after = tools::added(&before, line)?;
        let keep = |kind, text: &str| {
            write::keep_text(state, kind, text)
                .map_err(|e| format!("the text could not be kept: {e}"))
        };
        let (base, new) = (keep(Kept::FileBase, &before)?, keep(Kept::FileNew, &after)?);
        let facts = |t: &str| {
            let f = shown::facts(t);
            json!({"bytes": f.bytes, "lines": f.lines, "fingerprint": f.fingerprint})
        };
        let diff = shown::diff(&before, &after);
        let args = json!({
            "kind": KIND,
            "file": {
                "path": named.path.display().to_string(), "who": named.words(),
                "before": facts(&before), "after": facts(&after),
                "added": diff.added, "removed": diff.removed, "own": true,
            },
            "base_sha256": base,
            "candidate_sha256": new,
        });
        let wrote = self.write_prompt_file(&args, by, via);
        self.forget_kept(&args);
        let (previous, digest_before, digest_after) = wrote?;
        let row = LedgerRow::new(
            LedgerKind::ConfigChanged,
            None,
            None,
            json!({
                "source": "owner", "question": asked, "paths": [], "asked_by": {},
                "approved_by": by, "via": via,
                "digest_before": digest_before, "digest_after": digest_after,
                "previous_copy": previous, "restart": false, "restart_only": false,
                "file": args["file"],
            }),
        );
        let kept = NewRecord::json(kinds::LEDGER, None, &row).and_then(|r| self.store.append(&[r]));
        if let Err(e) = kept {
            // The file is written and accepted; only its place in the settings' history is lost.
            tracing::error!(error = %format!("{e:#}"), "a kept line's row was not written");
        }
        Ok(Added(Some(previous)))
    }
}

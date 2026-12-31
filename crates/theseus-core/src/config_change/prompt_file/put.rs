//! Put a prompt file's change to the owner as one card (issue 23). Both the
//! proposal (`tools.rs`) and an undo (`undo.rs`) come here and nowhere else, so
//! an undo is held to everything a proposal is.

use std::path::PathBuf;

use serde_json::{json, Value};
use theseus_kernel::Proposal;

use super::{card, Named, KIND, MAX_FILE_BYTES};
use crate::config_change::proof_seam::Needs;
use crate::config_change::shown;
use crate::config_change::undo::Undoes;
use crate::config_change::write::{self, Kept};
use crate::project_context::own_file::Whose;
use crate::rpc::Core;
use crate::toolrun::TurnCtx;

/// What is asked.
pub struct Ask<'a> {
    pub named: &'a Named,
    /// The file as it is now.
    pub before: &'a str,
    /// The text it would become.
    pub after: &'a str,
    pub reason: &'a str,
    /// An undo: what it undoes.
    pub undoes: Option<&'a Undoes>,
    /// The daemon's own lines at the card's head: an undo's, an offer's.
    pub preface: Option<String>,
}

/// Why `after` may not be the text of `named`, or `None`: nothing changes, it
/// is larger than a prompt file is, or a persona's soul over its cap grows.
pub fn refusal(core: &Core, named: &Named, before: &str, after: &str) -> Option<String> {
    if before == after {
        return Some("that would change nothing: the file already says that".into());
    }
    if after.len() > MAX_FILE_BYTES {
        return Some(format!(
            "the file would be {} KiB, more than the {} KiB a prompt file may be: the owner edits \
             it by hand",
            after.len().div_ceil(1024),
            MAX_FILE_BYTES / 1024
        ));
    }
    let cap = core.cfg.context.persona_cap();
    let tokens = crate::personas::soul::tokens(after);
    // A soul already over its cap is carried whole; it may shrink, never grow.
    (named.is_persona() && tokens > cap && after.len() > before.len()).then(|| {
        format!(
            "that makes the persona's file {tokens} tokens, over the cap of {cap} ([context] \
             persona_max_tokens): a persona is one small file, so trim the text"
        )
    })
}

/// Why a change may not be asked, or written, on `before`, the text of
/// `named`: it is a context file and `before` is not its accepted version
/// (`held::base_refusal`). Asked at the proposal (and an undo's) and again at
/// the yes.
///
/// The owner's own instruction file is held to the same rule. `as_these` is
/// what the file is carried as (`Core::carried_as`), read once by the caller:
/// the yes accepts the text for exactly what is checked here.
pub fn held_base(core: &Core, as_these: &[(PathBuf, Whose)], before: &str) -> Option<String> {
    use crate::project_context::held;
    let (cfg, store, files) = (&core.cfg, &core.store, &core.runner.context_files);
    let (own, named): (Vec<_>, Vec<_>) = as_these.iter().partition(|(_, w)| *w == Whose::Own);
    let named: Vec<PathBuf> = named.into_iter().map(|(p, _)| p.clone()).collect();
    (!own.is_empty())
        .then(|| held::own_base_refusal(cfg, store, files, before))
        .flatten()
        .or_else(|| held::base_refusal(store, files, &named, before))
}

/// Who asks: a turn, or the daemon by itself (`offer.rs`).
#[derive(Default)]
pub struct By {
    /// `asked_by`, as the question holds it.
    pub asked_by: Value,
    /// The turn read outside text since the owner's last message; and Theseus's own check says it steers.
    pub outside: bool,
    pub steered: crate::config_change::card::Steer,
}

/// The question of `a`: its two texts kept for the card, its card, and what the yes is held to; with the kept text's
/// digest, and whether the changed lines are on the card whole.
pub fn proposal(core: &Core, a: &Ask<'_>, by: By) -> Result<(Proposal, String, bool), String> {
    if let Some(why) = refusal(core, a.named, a.before, a.after) {
        return Err(why);
    }
    if let Some(why) = held_base(core, &core.carried_as(&a.named.path), a.before) {
        return Err(why);
    }
    let w = &core.tools.config_change;
    let (before, after) = (shown::facts(a.before), shown::facts(a.after));
    let diff = shown::diff(a.before, a.after);
    let path = a.named.path.display().to_string();
    let who = a.named.words();
    let (question, whole) = card::question(&card::Facts {
        path: &path,
        who: &who,
        public: a.named.public,
        before: &before,
        after: &after,
        diff: &diff,
        outside_text: by.outside,
        steered: by.steered,
        reason: a.reason,
        preface: a.preface.as_deref(),
        undoing: a.undoes.map(|u| u.number),
        own: a.named.is_own(),
    });
    let kept = |kind, text: &str| {
        write::keep_text(&w.state, kind, text)
            .map_err(|e| format!("the text could not be kept for the card: {e}"))
    };
    let base_sha = kept(Kept::FileBase, a.before)?;
    let new_sha = kept(Kept::FileNew, a.after)?;
    let facts = |f: &shown::Facts| json!({"bytes": f.bytes, "lines": f.lines, "fingerprint": f.fingerprint});
    let proposal = Proposal {
        tool: crate::config_change::ACK.into(),
        args: json!({
            "question": question,
            "settled": crate::config_change::words::file(
                &path,
                diff.added,
                diff.removed,
                a.undoes.map(|u| u.number),
                a.named.is_own(),
            ),
            "kind": KIND,
            "whole": true,
            "file": {
                "path": path, "who": who, "before": facts(&before), "after": facts(&after),
                "added": diff.added, "removed": diff.removed, "shown_whole": whole,
                "own": a.named.is_own(),
            },
            "base_sha256": base_sha,
            "candidate_sha256": new_sha,
            "paths": Vec::<String>::new(),
            "restart": false,
            "undoes": a.undoes.map(Undoes::args),
            "needs_fresh_proof": false,
            "reason": a.reason,
            "outside_text": by.outside || by.steered != crate::config_change::card::Steer::No,
            "asked_by": by.asked_by,
        }),
        resource: Some("prompt-file".into()),
        policy_context: json!({}),
    };
    Ok((proposal, new_sha, whole))
}

/// Build the card, keep the two texts for it, and ask the owner.
pub fn put_file(
    tc: &TurnCtx<'_>,
    core: &Core,
    correlation_id: &str,
    a: Ask<'_>,
) -> Result<(String, Value), String> {
    let (outside, steered) = crate::config_change::care_of(tc, correlation_id);
    let by = By {
        asked_by: json!({
            "session_id": tc.session_id,
            "execution_id": tc.execution_id,
            "turn_id": tc.turn_id,
            "place": tc.outbox.target(tc.session_id),
        }),
        outside,
        steered,
    };
    let (proposal, new_sha, whole) = proposal(core, &a, by)?;
    let question = proposal.args["question"].as_str().unwrap_or_default();
    let reply = match a.named.is_own() {
        true => " (a reply to the card itself that says yes is one)",
        false => "",
    };
    let said = format!(
        "Asked the owner:\n{question}Nothing changes until they say yes on the card, from a \
         private place; the daemon then writes the file itself, and that yes accepts it too. What \
         they write to you in the conversation is no yes{reply}. If they decline, or do not answer in time, \
         nothing is written.\n{}\n{}",
        crate::config_change::waiting::FILE_CHECKED,
        crate::config_change::waiting::waiting(tc)
    );
    crate::config_change::ask(tc, proposal, correlation_id, &said, Needs::Card)?;
    Ok((
        said,
        json!({
            "file": a.named.path.display().to_string(), "candidate": new_sha, "shown_whole": whole,
        }),
    ))
}

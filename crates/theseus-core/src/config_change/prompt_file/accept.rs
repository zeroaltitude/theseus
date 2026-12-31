//! What lies on disk of an instruction file, put to the owner for his accept
//! (build 315): his own file (`<state_dir>/AGENTS.md`), or a context file the
//! settings name, that somebody changed by hand. `config.propose_file` with
//! `on_disk` asks it, behind the same wall and as the same kind of card as a
//! change Theseus proposes; `theseus own-file accept` at a terminal stays.
//!
//! - **The card** shows the text on disk whole, with what changes against the
//!   version carried now marked, when it fits; else the changed lines; else a
//!   summary that says it is one. The whole is always there to read
//!   (`config.whole`).
//! - **The yes is the owner's own**, judged as every settings card's
//!   ([`takes_reply`] has the one difference). The model asks; it never accepts.
//! - **Only what was shown is accepted**: the question holds the digest of the
//!   disk, the text itself, and the number of the version it was compared with.
//!   At the yes each must still be so, or nothing is accepted.
//! - Nothing is written to the disk. The record is the accept's own
//!   (`own_file.accepted`), as the terminal's.

use serde_json::{json, Value};
use theseus_kernel::{Action, Proposal};

use super::KIND;
use crate::config_change::proof_seam::Needs;
use crate::config_change::shown::{self, Diff, Facts as Text};
use crate::config_change::write::{self, Kept};
use crate::config_copy::sha256;
use crate::node::{Node, Origin};
use crate::project_context::own_file::{Accepted, Look, Whose, UNCONFIRMED};
use crate::rpc::Core;
use crate::toolrun::{ToolRuntime, TurnCtx};

/// How long the block of the text may be, in characters: a chat draws a card
/// longer than one message as several, whole.
pub const ROOM: usize = 5_500;

/// Whether `args` are the card of an accept.
pub fn is_card(args: &Value) -> bool {
    args["kind"] == KIND && args["accept"].is_object()
}

/// Whether a yes written as a reply to the card itself counts for `a`: an
/// accept, and a change of the owner's own instruction file, which is its
/// accept too. It is the owner's own hand on one card, which shows him what
/// he accepts; every other settings card takes a press.
pub fn takes_reply(a: &Action) -> bool {
    let args = a.proposal.as_ref().map(|p| &p.args);
    a.tool == crate::config_change::ACK
        && args.is_some_and(|args| {
            is_card(args) || (args["kind"] == KIND && args["file"]["own"] == true)
        })
}

/// The number of the version that stands, as the card and the yes compare it.
fn number(a: &Accepted) -> Option<u64> {
    match a {
        Accepted::Some(n) | Accepted::Damaged(n) => Some(n.seq),
        _ => None,
    }
}

/// Why there is nothing of `look` to accept, or `None`.
fn nothing(look: &Look) -> Option<String> {
    let path = look.path.display();
    if look.disk.found.is_some() && look.disk.digest.is_none() {
        return Some(format!(
            "{path} cannot be read, so it cannot be shown or accepted"
        ));
    }
    match &look.accepted {
        Accepted::Unknown => Some(UNCONFIRMED.into()),
        Accepted::Unreadable => Some(format!(
            "the record of which version of {path} is accepted cannot be read from the store, so \
             no version can be accepted over it"
        )),
        Accepted::Some(n) if !look.differs() => Some(format!(
            "there is nothing to accept: {path} on disk is the version accepted on {}, and it is \
             what is carried",
            crate::owner_note::day(n.at_ms)
        )),
        Accepted::Some(_) => None,
        _ => look
            .disk
            .found
            .is_none()
            .then(|| format!("there is no file at {path}, so there is nothing to accept")),
    }
}

/// What is carried now, for the card.
fn now_carried(look: &Look) -> String {
    match &look.accepted {
        Accepted::Some(n) if n.digest.is_some() => format!(
            "Carried now: the version accepted on {}.",
            crate::owner_note::day(n.at_ms)
        ),
        Accepted::Some(n) => format!(
            "Carried now: nothing of it (no file was accepted on {}).",
            crate::owner_note::day(n.at_ms)
        ),
        Accepted::Damaged(_) => {
            "Carried now: nothing of it (the accepted version cannot be read from the store)."
                .into()
        }
        _ => "Carried now: nothing of it (no version is accepted yet).".into(),
    }
}

/// What the card says.
pub struct Facts<'a> {
    pub path: &'a str,
    pub whose: Whose,
    /// [`now_carried`]'s line.
    pub now: &'a str,
    /// The text on disk; none when the file is gone from it.
    pub disk: Option<&'a Text>,
    pub before: &'a str,
    pub after: &'a str,
    /// The file is longer than is carried of one.
    pub cut: bool,
    pub outside_text: bool,
    pub steered: crate::config_change::card::Steer,
    pub reason: &'a str,
}

/// The text as the card shows it, and whether that is all of it.
fn body(before: &str, after: &str, gone: bool) -> (String, bool) {
    let all = before.lines().count() + after.lines().count() + 1;
    let whole = shown::diff_with(before, after, all);
    if whole.hunks.is_empty() {
        return (
            "The words are the same as the version carried now: only blank space at the end \
             differs.\n"
                .into(),
            true,
        );
    }
    let unseen = |d: &Diff| match d.unseen {
        0 => String::new(),
        n => format!(
            "Characters you cannot see in it: {n}, written \\u{{..}}; a backslash is doubled.\n"
        ),
    };
    if let Some(block) = whole.fenced(ROOM) {
        let head = match (gone, before.is_empty()) {
            (true, _) => "What goes out, whole:",
            (_, true) => "The text on disk, whole:",
            _ => "The text on disk, whole, with what changes marked (+ comes in, - goes out):",
        };
        return (format!("{head}\n{block}{}", unseen(&whole)), true);
    }
    let near = shown::diff(before, after);
    let how = "Read it whole before you answer: Details on this card in Discord, `theseus config \
               show`, or this question in the web UI.\n";
    match near.fenced(ROOM) {
        Some(block) => (
            format!(
                "The text is too long for a card, so these are only the lines that change (+ \
                 comes in, - goes out), with two lines around each:\n{block}{}{how}",
                unseen(&near)
            ),
            false,
        ),
        None => (
            format!(
                "The text is too long for a card, and so are its changes: this is a summary and \
                 not the text. They are in {}.\n{how}",
                near.places()
            ),
            false,
        ),
    }
}

/// The card, and whether the text is on it whole.
pub fn question(f: &Facts<'_>) -> (String, bool) {
    let (path, _) = shown::escape_line(f.path);
    let (which, carried) = match f.whose {
        Whose::Own => (
            "your own instruction file",
            "It goes into every conversation, task and persona.",
        ),
        Whose::Context => ("your context file", "It goes into every prompt."),
    };
    let mut out = match f.disk {
        Some(d) => format!(
            "Accept what is on disk as {which}?\n{path}: {}.\n{carried} {}\n",
            d.words(),
            f.now
        ),
        None => format!(
            "Accept that {which} is gone?\n{path} is not on disk any more. {} A yes means nothing \
             of it is carried.\n",
            f.now
        ),
    };
    if f.cut {
        out.push_str(&format!(
            "The file is longer than Theseus carries: this is about its first {} bytes, and \
             nothing after them is carried.\n",
            crate::narrative::thousands(crate::context_files::MAX_BYTES as u64)
        ));
    }
    let (body, whole) = body(f.before, f.after, f.disk.is_none());
    out.push_str(&body);
    out.push_str(
        "Your yes accepts exactly this version. It takes effect with the next message; no \
         restart.\n",
    );
    out.push_str(&crate::config_change::card::care_lines(
        f.outside_text,
        f.steered,
    ));
    let why = crate::config_change::card::reason_line(f.reason);
    if !why.is_empty() {
        out.push_str(&format!("Theseus's reason, in its own words: \"{why}\"\n"));
    }
    (out, whole)
}

/// The file `given` names, the owner's own without one or by its own path.
fn look_of(core: &Core, given: Option<&str>) -> Result<(Look, Whose), String> {
    let own = super::own_path(&core.cfg);
    let given = given
        .map(str::trim)
        .filter(|g| !g.is_empty() && crate::config::expand(g) != own);
    core.own_file_look(given).map_err(|e| format!("{e:#}"))
}

/// Put what is on disk of the file `given` names to the owner: one card.
pub fn put(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    core: &Core,
    correlation_id: &str,
    given: Option<&str>,
    reason: &str,
) -> Result<(String, Value), String> {
    let (look, whose) = look_of(core, given)?;
    if let Some(why) = nothing(&look) {
        return Err(why);
    }
    let before = look.accepted_text().unwrap_or_default();
    let after = look.disk.text.clone().unwrap_or_default();
    let (b, a) = (shown::facts(&before), shown::facts(&after));
    let diff = shown::diff(&before, &after);
    let (outside, steered) = crate::config_change::care_of(tc, correlation_id);
    let path = look.path.display().to_string();
    let (question, whole) = question(&Facts {
        path: &path,
        whose,
        now: &now_carried(&look),
        disk: look.disk.found.as_ref().map(|_| &a),
        before: &before,
        after: &after,
        cut: look.disk.cut,
        outside_text: outside,
        steered,
        reason,
    });
    let state = &rt.config_change.state;
    let kept = |kind, text: &str| {
        write::keep_text(state, kind, text)
            .map_err(|e| format!("the text could not be kept for the card: {e}"))
    };
    let base_sha = kept(Kept::FileBase, &before)?;
    let new_sha = kept(Kept::FileNew, &after)?;
    let facts =
        |f: &Text| json!({"bytes": f.bytes, "lines": f.lines, "fingerprint": f.fingerprint});
    let digest = look.disk.digest.clone().unwrap_or_default();
    let proposal = Proposal {
        tool: crate::config_change::ACK.into(),
        args: json!({
            "question": question,
            "settled": crate::config_change::words::accept(&path, whose, diff.added, diff.removed),
            "kind": KIND,
            "whole": true,
            "accept": {
                "file": (whose == Whose::Context).then_some(&path),
                "digest": digest, "seq": number(&look.accepted),
            },
            "file": {
                "path": path, "before": facts(&b), "after": facts(&a),
                "added": diff.added, "removed": diff.removed, "shown_whole": whole,
            },
            "base_sha256": base_sha,
            "candidate_sha256": new_sha,
            "paths": Vec::<String>::new(),
            "restart": false,
            "needs_fresh_proof": false,
            "reason": reason,
            "outside_text": outside || steered != crate::config_change::card::Steer::No,
            "asked_by": {
                "session_id": tc.session_id,
                "execution_id": tc.execution_id,
                "turn_id": tc.turn_id,
                "place": tc.outbox.target(tc.session_id),
            },
        }),
        resource: Some("prompt-file".into()),
        policy_context: json!({}),
    };
    let said = format!(
        "Asked the owner, on a card in this conversation:\n{question}Nothing is accepted yet. He \
         accepts it on the card: Approve, or a reply to the card that says yes. What he writes to \
         you, before or after, never accepts it, so if he only says yes here, point him to the \
         card. You are told when it is settled.\n{}",
        crate::config_change::waiting::waiting(tc)
    );
    crate::config_change::ask(tc, proposal, correlation_id, &said, Needs::Card)?;
    Ok((
        said,
        json!({"file": path, "digest": digest, "shown_whole": whole}),
    ))
}

/// What a yes is told when the disk is not what its card showed.
pub const CHANGED: &str = "the file changed after this card was made, so nothing was accepted: \
                           ask to see it again";

impl Core {
    /// The file the card `args` shows, when the disk and the accepted version
    /// are still what it showed; else why not.
    pub(crate) fn still_as_shown(&self, args: &Value) -> Result<(Look, Whose), String> {
        let a = &args["accept"];
        let (look, whose) = self
            .own_file_look(a["file"].as_str())
            .map_err(|e| format!("{e:#}, so nothing was accepted"))?;
        let digest = a["digest"].as_str().unwrap_or_default();
        let text = look.disk.text.as_deref().unwrap_or_default();
        let same = look.disk.digest.as_deref().unwrap_or_default() == digest
            && look.disk.found.is_some() != digest.is_empty()
            && args["candidate_sha256"] == sha256(text).as_str();
        if !same {
            return Err(CHANGED.into());
        }
        if number(&look.accepted) == a["seq"].as_u64() {
            return Ok((look, whose));
        }
        Err(
            match matches!(look.accepted, Accepted::Some(_)) && !look.differs() {
                true => "this version is accepted already, so there was nothing left to do".into(),
                false => "another version was accepted after this card was made, so nothing was \
                          accepted: ask to see it again"
                    .into(),
            },
        )
    }

    /// The yes to the card `args`, by `by` through `via`: what is on disk is
    /// the accepted version from now on, or why nothing was accepted.
    pub(crate) fn accept_shown(&self, args: &Value, by: &str, via: &str) -> Result<(), String> {
        let (look, whose) = self.still_as_shown(args)?;
        // What Details and `config.whole` read must be there to have been read.
        let state = &self.tools.config_change.state;
        for (kind, k) in [
            (Kept::FileBase, "base_sha256"),
            (Kept::FileNew, "candidate_sha256"),
        ] {
            write::read_kept(state, kind, args[k].as_str().unwrap_or_default())
                .map_err(|e| format!("{e}, so nothing was accepted: ask to see it again"))?;
        }
        self.own_file_take(&look, whose, by, via)
            .map(drop)
            .map_err(|e| format!("{e:#}"))
    }
}

/// The note the conversation that asked reads when the card `a` is settled, as
/// `how` ended: all it was given before is that the card waits. None for any
/// other question.
pub fn told(a: &Action, how: &str) -> Option<Node> {
    let args = &a.proposal.as_ref()?.args;
    is_card(args).then(|| {
        let path = args["file"]["path"].as_str().unwrap_or_default();
        let text = format!(
            "The card that asked the owner to accept {path} is settled and no longer waits: {how}."
        );
        Node::relayed(&a.session_id, None, Origin::Harness, "own-file", &text)
    })
}

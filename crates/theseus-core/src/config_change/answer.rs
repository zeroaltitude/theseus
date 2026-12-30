//! The owner's answer to a proposed change (issue 22, line 1 step 4):
//! `action.confirm` on its `config.ack` question, judged by the place rule
//! before it gets here (`Core::confirm_action_with`'s `judge_act`).
//!
//! A yes writes the config, and only if everything is as the card showed it:
//! the file is byte for byte the one the candidate was built on, the kept
//! candidate is the one the card names and still loads, and no sensitive
//! setting is in it without the second proof. Else nothing is written, the
//! question settles declined with the reason, and `config.declined` says so.
//! A decline, or no answer in the question's time, writes nothing and is
//! recorded the same way. Each is one frame: the answer's row, the ledger row
//! and the question's settlement. None wakes the proposing execution.

use anyhow::Result;
use serde_json::{json, Value};
use theseus_kernel::Action;
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord};

use super::restart::{self, Pending, Stage};
use super::{diff, proof_seam, write};
use crate::config_copy::sha256;
use crate::fact::answer::CallAnswered;
use crate::ledger::LedgerRow;
use crate::outbox::Closed;
use crate::rpc::Core;
use crate::turn::OPERATOR;

/// How a question ended.
pub(crate) enum Answer<'a> {
    Yes,
    No(Option<&'a str>),
    /// Nobody answered by its time.
    Expired(&'a str),
}

impl Answer<'_> {
    /// How the question's card closes: approved when the yes wrote, else
    /// expired or declined with the reason.
    fn closed(&self, written: bool, by: &str, note: Option<&str>) -> Closed {
        match (written, self) {
            (true, _) => Closed::new("approved", Some(by)),
            (false, Answer::Expired(why)) => Closed {
                note: Some((*why).to_string()),
                ..Closed::new("expired", None)
            },
            (false, _) => Closed {
                note: note.map(str::to_string),
                ..Closed::new("declined", Some(by))
            },
        }
    }
}

/// What a yes did.
enum Yes {
    /// A file was written.
    Wrote(Box<Applied>),
    /// What is on disk of an instruction file is accepted, and nothing was
    /// written: the record is the accept's own (`own_file.accepted`).
    Accepted,
}

/// What a yes wrote.
struct Applied {
    previous: u32,
    before: String,
    after: String,
    restart: bool,
    /// The marker the restart follows, kept before the file was written.
    pending: Option<Pending>,
}

/// Who asked the question, and where, as a ledger row names it.
fn asked_by(a: &Action, args: &Value) -> Value {
    json!({"session_id": a.session_id, "execution_id": a.execution_id,
           "turn_id": args["asked_by"]["turn_id"], "place": args["asked_by"]["place"]})
}

/// The note a keep card's conversation reads when its card ends here (declined, or expired): none for
/// any other question, or for a yes.
fn keep_note(a: &Action, answer: &Answer<'_>, note: Option<&str>) -> Result<Option<NewRecord>> {
    let told = match answer {
        Answer::No(_) => "the owner declined it. Nothing was kept.".to_string(),
        Answer::Expired(why) => format!("it expired: {why}. Nothing was kept."),
        Answer::Yes => note.unwrap_or_default().to_string(),
    };
    super::vault_keep::told(a, &told)
        .map(|n| n.record())
        .transpose()
}

/// The ledger's row of an answer that wrote settings or a file, or of one that did nothing; none for an
/// accept, whose record is its own.
fn done_row(
    a: &Action,
    args: &Value,
    who: &Value,
    (by, via): (&str, &str),
    answer: &Answer<'_>,
    (done, note): (&Option<Yes>, &Option<String>),
) -> Option<LedgerRow> {
    let session = Some(a.session_id.as_str());
    let corr = a.correlation_id.as_str();
    match done {
        Some(Yes::Accepted) => None,
        Some(Yes::Wrote(d)) => Some(LedgerRow::new(
            LedgerKind::ConfigChanged,
            session,
            None,
            json!({
                "source": "owner", "question": corr, "paths": args["paths"],
                "asked_by": who, "approved_by": by, "via": via,
                "digest_before": d.before, "digest_after": d.after,
                "previous_copy": d.previous, "restart": d.restart,
                "restart_only": args["restart_only"].as_bool().unwrap_or(false),
                "file": args["file"],
            }),
        )),
        None => Some(LedgerRow::new(
            LedgerKind::ConfigDeclined,
            session,
            None,
            json!({
                "question": corr, "paths": args["paths"], "asked_by": who,
                "answered_by": by, "via": via, "file": args["file"],
                "outcome": match answer { Answer::Yes => "refused", Answer::No(_) => "declined", Answer::Expired(_) => "expired" },
                "why": note,
            }),
        )),
    }
}

/// The note the conversation reads when a card for an instruction file's accept ends: none for any other
/// question.
fn accept_note(
    a: &Action,
    answer: &Answer<'_>,
    accepted: bool,
    note: Option<&str>,
) -> Result<Option<NewRecord>> {
    let said = note.map(|n| format!(": {n}")).unwrap_or_default();
    let how = match answer {
        _ if accepted => "the owner accepted it, and it is carried from your next request".into(),
        Answer::Yes => format!("the owner said yes, and it did not go through{said}"),
        Answer::No(_) => format!("the owner declined it, and nothing was accepted{said}"),
        Answer::Expired(_) => format!("it expired, and nothing was accepted{said}"),
    };
    super::prompt_file::accept::told(a, &how)
        .map(|n| n.record())
        .transpose()
}

/// The `config.undone` record a yes to an undo writes beside `config.changed`:
/// none for any other question, or for an answer that wrote nothing.
fn undone_row(
    a: &Action,
    approve: bool,
    args: &Value,
    who: &Value,
    by: &str,
    via: &str,
) -> Result<Option<NewRecord>> {
    let Some(u) = args.get("undoes").filter(|u| approve && u.is_object()) else {
        return Ok(None);
    };
    let row = super::undo::undone_row(&a.session_id, &a.correlation_id, u, args, who, by, via);
    Ok(Some(NewRecord::json(kinds::LEDGER, None, &row)?))
}

/// The settings' one writer: held across a write's re-read, keep and write, so two writes never
/// both pass the digest check before either writes; and none while a change is still being
/// applied.
pub(crate) fn one_write(w: &super::Where) -> Result<std::sync::MutexGuard<'_, ()>, String> {
    let one = w
        .writes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(p) = restart::load_checked(&restart::marker_path(&w.state))
        .map_err(|_| "the pending restart record is unreadable; no settings will be changed")?
    {
        if matches!(p.stage, Stage::Restarting | Stage::Started) {
            return Err(
                "another change is still being applied (Theseus restarts first): ask again once \
                 it is back"
                    .into(),
            );
        }
    }
    Ok(one)
}

impl Core {
    /// The yes to a restart the owner asked for in words: nothing is written,
    /// but the marker is, so the start that follows says it is back. An unhealthy
    /// plain restart never restores a settings file or authorizes another retry.
    fn plan_plain_restart(
        &self,
        a: &Action,
        file: &std::path::Path,
        by: &str,
        via: &str,
    ) -> Result<Applied, String> {
        let w = &self.tools.config_change;
        let now = std::fs::read_to_string(file)
            .map_err(|e| format!("the settings file cannot be read: {e}"))?;
        let (previous, copy) = write::keep_previous(&w.state, &now)
            .map_err(|e| format!("the settings could not be kept, so nothing restarts: {e}"))?;
        let sha = sha256(&now);
        let args = a
            .proposal
            .as_ref()
            .map(|p| p.args.clone())
            .unwrap_or_default();
        let p = Pending {
            id: a.correlation_id.clone(),
            file: file.to_path_buf(),
            previous: copy,
            previous_sha256: sha.clone(),
            digest_before: sha.clone(),
            digest_after: sha.clone(),
            paths: vec![],
            session_id: a.session_id.clone(),
            place: args["asked_by"]["place"].as_str().map(str::to_string),
            approved_by: by.to_string(),
            via: via.to_string(),
            requested_ms: theseus_protocol::now_unix_ms(),
            stage: Stage::Restarting,
            restart_only: true,
            took_ms: None,
            why: None,
        };
        restart::save(&restart::marker_path(&w.state), &p).map_err(|e| {
            format!("the restart's marker could not be kept, so nothing restarts: {e}")
        })?;
        Ok(Applied {
            previous,
            before: sha.clone(),
            after: sha,
            restart: true,
            pending: Some(p),
        })
    }

    /// The yes: accept what is on disk, or write what the card showed; or say
    /// why not.
    fn do_change(&self, a: &Action, args: &Value, by: &str, via: &str) -> Result<Yes, String> {
        if super::prompt_file::accept::is_card(args) {
            let _one = one_write(&self.tools.config_change)?;
            return self.accept_shown(args, by, via).map(|()| Yes::Accepted);
        }
        self.write_change(a, args, by, via)
            .map(|d| Yes::Wrote(Box::new(d)))
    }

    /// Write the candidate the card showed, or say why not.
    fn write_change(
        &self,
        a: &Action,
        args: &Value,
        by: &str,
        via: &str,
    ) -> Result<Applied, String> {
        let w = &self.tools.config_change;
        let _one = one_write(w)?;
        // A prompt file is changed in its own way: no restart, its own copies.
        if super::prompt_file::write::is_card(args) {
            let (previous, before, after) = self.write_prompt_file(args, by, via)?;
            return Ok(Applied {
                previous,
                before,
                after,
                restart: false,
                pending: None,
            });
        }
        let file = w
            .file
            .clone()
            .ok_or("the settings are not a file this daemon can change")?;
        if args["restart_only"].as_bool() == Some(true) {
            return self.plan_plain_restart(a, &file, by, via);
        }
        let want_base = args["base_sha256"].as_str().unwrap_or_default();
        let sha = args["candidate_sha256"].as_str().unwrap_or_default();
        let now = std::fs::read_to_string(&file)
            .map_err(|e| format!("the settings file cannot be read: {e}"))?;
        if sha256(&now) != want_base {
            return Err(
                "the settings file changed after this card was made, so nothing was written: \
                 ask for the change again"
                    .into(),
            );
        }
        let candidate = write::read_candidate(&w.state, sha)?;
        super::loads(&now, &candidate)?;
        let settings = diff::between(&now, &candidate)?;
        let was = crate::Config::parse(&now)
            .map(|(c, _)| c)
            .map_err(|e| format!("the settings file as it is now does not load: {e:#}"))?;
        let used = args["secret"]["name"].as_str().map(|n| (&was, n));
        let sens = super::sensitive_of(&[], &settings, used);
        // An attached or removed MCP server is judged by its own rule
        // (`mcp_attach::needs`), and only its own table may change.
        let server = super::mcp_attach::at_yes(args, &settings)?;
        // The second wall: the answer's code was judged where it became a
        // decision; a change that needs the proof is written only if its
        // question was asked with the mark its settings call for (the same
        // rule the card was asked by: `Needs::of`, or the server's own).
        // A use of a vault secret keeps main's requirement exactly
        // (`sensitive_of`); every other change is read by the code table.
        let needs = match (server, used.is_some()) {
            (true, _) => super::mcp_attach::needs(args, &settings),
            (false, true) => proof_seam::Needs::of_main(!sens.is_empty(), &settings),
            (false, false) => proof_seam::Needs::of(&settings),
        };
        proof_seam::at_yes(&self.store, &a.correlation_id, needs)?;
        // The owner's own press (D-A): the settings that really change, read again here.
        super::press::at_yes(args, &settings)?;
        let (previous, copy) = write::keep_previous(&w.state, &now).map_err(|e| {
            format!("the previous settings could not be kept, so nothing was written: {e}")
        })?;
        let restart = args["restart"].as_bool().unwrap_or(true);
        // The restart's memory is kept before the file changes, so a start
        // that cannot load the new settings can find its way back.
        let pending = restart.then(|| Pending {
            id: a.correlation_id.clone(),
            file: file.clone(),
            previous: copy,
            previous_sha256: sha256(&now),
            digest_before: sha256(&now),
            digest_after: sha256(&candidate),
            paths: args["paths"]
                .as_array()
                .map(|v| {
                    v.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            session_id: a.session_id.clone(),
            place: args["asked_by"]["place"].as_str().map(str::to_string),
            approved_by: by.to_string(),
            via: via.to_string(),
            requested_ms: theseus_protocol::now_unix_ms(),
            stage: Stage::Restarting,
            restart_only: false,
            took_ms: None,
            why: None,
        });
        let marker = restart::marker_path(&w.state);
        if let Some(p) = &pending {
            restart::save(&marker, p).map_err(|e| {
                format!("the restart's marker could not be kept, so nothing was written: {e}")
            })?;
        }
        if let Err(e) = write::write_config(&file, &candidate) {
            let _ = std::fs::remove_file(&marker);
            return Err(format!("the settings could not be written: {e}"));
        }
        Ok(Applied {
            previous,
            before: sha256(&now),
            after: sha256(&candidate),
            restart,
            pending,
        })
    }

    /// Forget the texts kept for a settled card, but for what a waiting one
    /// shows too; with the waiting cards unread, every copy stays.
    pub(super) fn forget_kept(&self, args: &Value) {
        let Ok(waiting) = self.kernel.pending_confirms() else {
            return;
        };
        let waiting: Vec<Value> = waiting
            .into_iter()
            .filter_map(|w| w.proposal.map(|p| p.args))
            .collect();
        super::prompt_file::write::drop_kept(&self.tools.config_change.state, args, &waiting);
    }

    /// The answer to `a`, a `config.ack` question still waiting, by `by`
    /// through `via`.
    pub(crate) fn answer_config_change(
        &self,
        a: &Action,
        answer: Answer<'_>,
        by: &str,
        via: &str,
    ) -> Result<theseus_protocol::ActionConfirmResult> {
        let args = a
            .proposal
            .as_ref()
            .map(|p| p.args.clone())
            .unwrap_or_default();
        let state = self.tools.config_change.state.clone();
        let (done, note): (Option<Yes>, Option<String>) = match answer {
            Answer::Yes => match self.do_change(a, &args, by, via) {
                Ok(done) => (Some(done), None),
                Err(why) => (None, Some(why)),
            },
            Answer::No(n) => (None, n.map(str::to_string)),
            Answer::Expired(why) => (None, Some(why.to_string())),
        };
        let approve = done.is_some();
        let session = Some(a.session_id.as_str());
        let corr = a.correlation_id.as_str();
        let who = asked_by(a, &args);
        let row = done_row(a, &args, &who, (by, via), &answer, (&done, &note));
        let answered = CallAnswered {
            action: a,
            approve,
            note: note.as_deref(),
            by,
            via,
            option: (by != crate::rpc::EXPIRY).then_some(if approve {
                "approve"
            } else {
                "decline"
            }),
        };
        let mut rows = vec![crate::fact::row(&answered, session, None)?];
        if let Some(row) = &row {
            rows.push(NewRecord::json(kinds::LEDGER, None, row)?);
        }
        rows.extend(accept_note(a, &answer, approve, note.as_deref())?);
        // An undo that was written names the change it undid.
        rows.extend(undone_row(a, approve, &args, &who, by, via)?);
        rows.extend(keep_note(a, &answer, note.as_deref())?);
        // A server attached or removed by asking: who did it rides in the frame.
        let live = match approve {
            true => self.mcp_prepare(&args, by, via, &a.session_id)?,
            false => None,
        };
        if let Some(l) = &live {
            rows.push(l.record()?);
        }
        let proposal = a.proposal.clone().unwrap_or_default();
        self.kernel.frame(&[&a.execution_id], |k| {
            match approve {
                true => k.bind_confirm(corr, OPERATOR, &proposal).map(drop)?,
                false => {
                    let n = note.as_deref().unwrap_or("the owner declined");
                    k.decline_action(corr, by, n).map(drop)?;
                }
            }
            k.stage(&rows)
        })?;
        if let Some(sha) = args["candidate_sha256"].as_str() {
            write::drop_candidate(&state, sha);
        }
        self.forget_kept(&args);
        self.session_rec(&a.session_id).announce(&answered);
        self.card_closed(corr, answer.closed(approve, by, note.as_deref()));
        // The board takes the server on, or lets it go, with no restart.
        if let Some(l) = live {
            self.mcp_apply(l);
        }
        // Written and answered: now the restart, which waits for a running
        // turn to end for a stated time and then cuts it.
        let pending = match &done {
            Some(Yes::Wrote(d)) => d.pending.as_ref(),
            _ => None,
        };
        if let Some(p) = pending {
            self.restart_for_change(p, std::time::Duration::from_secs(super::RESTART_WAIT_SECS));
        }
        Ok(theseus_protocol::ActionConfirmResult {
            correlation_id: corr.into(),
            approved: approve,
            session_id: a.session_id.clone(),
            execution_id: a.execution_id.clone(),
            resumes: false,
        })
    }
}

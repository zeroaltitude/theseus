//! `vault.use`'s run form (issue 64): the owner's own turn names a vault item for one variable
//! of one run of one program, and nothing stays. No card, no code, no settings, no restart.
//!
//! - **The wall is the card form's** (`wall.rs`), and a routine never has the tool.
//! - **It asks first** at the gate, before anything is read, when the turn has read text from
//!   outside since the owner's last message (at both `outside` settings), when the session is
//!   flagged, or when the owner's own message did not begin the turn (a wake, a task's report, a
//!   note the harness wrote): [`ask_first`]. Approved, it runs as below.
//! - **The program** is resolved when the form is called: a bare name on the daemon's PATH, as
//!   a configured grant's is, or a path with a `/` in the turn's working directory, to its
//!   canonical file. What it does with the variable is the program's own.
//! - **The item** is found and read as the card form's is (`check.rs`), and the value is kept,
//!   not read twice. Of the keys Theseus itself runs on, a model provider's and the judge's are
//!   lent, and the owner's note says so; any other goes by the card form (`service.rs`: by what
//!   reads its name in the settings, and by value).
//! - **The value** is held on the board from the moment it is read, so every exit masks it, and
//!   the broker gives it to the next run of that file in this turn by its own argv
//!   (`broker/once.rs`). The run's stored result is scrubbed of it.
//! - **The owner is told** in one FYI note: the item, the field and the vault by the names the
//!   vault listed, the program's file name, the variable and the conversation's short id; none
//!   of the model's words.

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::Plan;
use theseus_tools::parse;

use super::check::{self, Read};
use super::service::{self, Service};
use super::USE;
use crate::broker::{Judged, OnceGrant};
use crate::node::{Body, Origin};
use crate::toolrun::{ToolRuntime, TurnCtx};

/// The answer for a key Theseus itself runs on that is not one it lends.
pub const RUNS_ON: &str = "this item is a key Theseus itself runs on, so it is not given to a \
     program for one run: use `vault.use` with `name` (and `also`) instead, which puts it to the \
     owner on a card, as today";

/// The hold's words when the owner's own message did not begin the turn.
pub const NOT_BEGUN: &str = "this turn was not begun by your own message (a wake, a task's \
     report or a note began it)";

/// The answer when outside text reached the conversation after the gate judged this call.
pub const AGAIN: &str = "text from outside reached this conversation after this call was \
     checked, so nothing was read from the vault: call `vault.use` again, on its own, and the \
     owner is asked first";

/// Why a run is not given a key made ready before outside text, a flag or a changed settings file
/// came: judged again as it is handed over ([`handover`]).
pub const SINCE_OUTSIDE: &str = "text from outside reached this conversation after the key was \
     made ready, so it was not handed over: use `vault.use` again, and the owner is asked first";
/// [`SINCE_OUTSIDE`], for the settings.
pub const SINCE_SETTINGS: &str =
    "Theseus's settings file changed, or could not be read, after the \
     key was made ready, so it was not handed over: use `vault.use` again";

/// The answer when the owner's note could not be written: it stands in the card's place.
pub const UNTOLD: &str = "the owner could not be told that the key would be used, so it was not \
     made ready: nothing was given";

/// The answer for a variable that steers how a program is found or started ([`steers`]).
pub const STEERS: &str = "`run.variable` may not be PATH, a loader's variable (LD_*, DYLD_*), a \
     shell's start file (BASH_ENV, ENV) or a name Theseus keeps for itself (THESEUS*): choose another name for the variable the program reads";

/// The answer for a value too short to be masked.
pub const SHORT: &str = "the field's value is too short for Theseus to mask wherever it could \
     be shown (under 8 characters), so it is not given to a program";

/// What the run form asks to do, as the hold says it.
const WHAT: &str = "give a key from Theseus's vault to a program for one run";

/// The longest a variable's name may be.
const MAX_VARIABLE: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    vault: String,
    item: String,
    field: String,
    #[serde(default)]
    section: Option<String>,
    run: Run,
    reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    program: String,
    variable: String,
}

/// Whether a call is the run form.
pub(crate) fn is_run(input: &Value) -> bool {
    input.get("run").is_some()
}

/// The run form's plan: what it gives to which program.
pub(super) fn plan(input: &Value) -> Result<Plan, String> {
    let i: Input = parse(input)?;
    let clean = crate::secrets::look::clean;
    Ok(Plan {
        summary: format!(
            "use the vault's item {} as {} for one run of {}",
            clean(&i.item),
            clean(&i.run.variable),
            clean(&i.run.program)
        ),
        ..Default::default()
    })
}

/// The gate's hold on the run form, at both `outside` settings: outside text since the owner's
/// last message, the session's flag, or a turn the owner's own message did not begin.
pub(crate) fn ask_first(tc: &TurnCtx<'_>, plan: Plan) -> Plan {
    ask_first_for(tc, WHAT, &|_| false, plan)
}

/// [`ask_first`] for the call that asks to do `what`, with the results `skip` names not counted
/// as outside text (`http.request`'s earlier answers from the same host with the same item).
pub(crate) fn ask_first_for(
    tc: &TurnCtx<'_>,
    what: &str,
    skip: &dyn Fn(&crate::node::Node) -> bool,
    mut plan: Plan,
) -> Plan {
    if let Some(said) = hold_reason_for(tc, what, skip) {
        plan.authority = Some(said);
    }
    plan
}

/// Why the run form is put to the owner first, or None: outside text since the owner's own last
/// message ([`outside_since_owners_message`]), the session's flag, or a turn the owner's own
/// typed input did not begin ([`begun_by_owner`]). Read at the gate, and again when the call
/// runs (`run`).
fn hold_reason(tc: &TurnCtx<'_>) -> Option<String> {
    hold_reason_for(tc, WHAT, &|_| false)
}

/// [`hold_reason`] for the call that asks to do `what`, with the results `skip` names not
/// counted as outside text.
pub(super) fn hold_reason_for(
    tc: &TurnCtx<'_>,
    what: &str,
    skip: &dyn Fn(&crate::node::Node) -> bool,
) -> Option<String> {
    let outside = match tc.store.session_nodes(tc.session_id) {
        Ok(nodes) => outside_since_owners_message(&nodes, skip),
        Err(_) => true,
    };
    let (_, steered) = crate::config_change::outside_text(tc);
    let way = crate::config_change::flag_way(tc);
    crate::config_change::hold_words(what, outside, steered, &way)
        .or_else(|| (!begun_by_owner(tc)).then(|| format!("{what}: {NOT_BEGUN}")))
}

/// Whether any result after the owner's own last message is marked as outside text. The owner's
/// message is the latest message of his that is not the harness's own words (`content::
/// harness_own`: its clock, its progress, a helper's fixed note), so such a note does not end the
/// window; a result whose call the owner approved with "Approve and clear" counts as his message,
/// as `hold::span` counts it.
fn outside_since_owners_message(
    nodes: &[(u64, crate::node::Node)],
    skip: &dyn Fn(&crate::node::Node) -> bool,
) -> bool {
    let at = nodes.iter().rposition(|(_, n)| match &n.body {
        Body::UserMessage { .. } => {
            n.origin == Origin::Operator
                && !crate::content::harness_own(n.origin, n.author.as_deref())
        }
        Body::ToolResult { meta, .. } => {
            meta[crate::config_change::hold::CLEARED].as_bool() == Some(true)
        }
        _ => false,
    });
    let from = match at {
        Some(i) if matches!(nodes[i].1.body, Body::UserMessage { .. }) => i + 1,
        Some(i) => i,
        None => 0,
    };
    nodes[from..]
        .iter()
        .any(|(_, n)| crate::external::is_outside(n) && !skip(n))
}

/// Whether the owner's own typed input began this turn: the latest message of the session that
/// is not the harness's own words is a person's, written by this turn as its opening input, and
/// this turn's submission was judged the owner's own (`EventSink::owner`, from
/// `Core::owner_input`: the owner, in a private place, and not a job's or a prompt's). A wake's,
/// a task's report, any other note the harness relays, a later continuation (a job that ended)
/// and a job's or an agent's submission are not. A session whose history cannot be read is not.
fn begun_by_owner(tc: &TurnCtx<'_>) -> bool {
    // An identified agent's submission through the command line or the web is not the owner's
    // typing, though the place rule lets it be his input (`EventSink::agent`).
    if !tc.sink.owner || tc.sink.agent.is_some() {
        return false;
    }
    let Ok(nodes) = tc.store.session_nodes(tc.session_id) else {
        return false;
    };
    let Some(n) = began(&nodes) else {
        return false;
    };
    // The turn's opening input, not a message steered into it.
    let opening = nodes.iter().map(|(_, m)| m).find(|m| {
        m.turn_id.as_deref() == Some(tc.turn_id)
            && matches!(m.body, Body::UserMessage { .. })
            && !crate::content::harness_own(m.origin, m.author.as_deref())
    });
    n.origin == Origin::Operator
        && n.turn_id.as_deref() == Some(tc.turn_id)
        && opening.is_some_and(|m| m.id == n.id)
}

/// The message that began the latest turn of `nodes`: the latest that is not the harness's own
/// words. A continuation an answer to a card began has none of its own.
fn began(nodes: &[(u64, crate::node::Node)]) -> Option<&crate::node::Node> {
    nodes.iter().rev().map(|(_, n)| n).find(|n| {
        matches!(n.body, Body::UserMessage { .. })
            && !crate::content::harness_own(n.origin, n.author.as_deref())
    })
}

/// A turn of `session` ended: its one-run grants end too, except one whose program's file a run
/// waiting on the owner's answer names (a `proc.run` the gate asked about), as its spawn will
/// match it, which the continuation his answer begins may still take.
pub(crate) fn turn_ended(rt: &ToolRuntime, kernel: &theseus_kernel::Kernel, session: &str) {
    if !rt.broker.has_once(session) {
        return;
    }
    // Each waiting run's file, found as its spawn will find it: `argv[0]` in the call's working
    // directory (the gate's, joined with the call's own `cwd`), on the job's PATH.
    let waiting: Vec<PathBuf> = kernel
        .pending_confirms()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.session_id == session && a.tool == "proc.run")
        .filter_map(|a| {
            let p = a.proposal?;
            let first = p.args.pointer("/argv/0")?.as_str()?.to_string();
            let base = PathBuf::from(p.policy_context["cwd"].as_str()?);
            let cwd = p
                .args
                .get("cwd")
                .and_then(Value::as_str)
                .map_or(base.clone(), |c| base.join(c));
            rt.broker.once_file_of(&first, &cwd, rt.proc_path())
        })
        .collect();
    rt.broker.once_keep_only(session, &waiting);
}

/// A call of the turn `tc`: the session's one-run grants that another turn left end.
fn end_other_turns(rt: &ToolRuntime, tc: &TurnCtx<'_>) {
    if rt.broker.has_once(tc.session_id) {
        rt.broker.once_turn(tc.session_id, &turn_of(tc));
    }
}

/// [`turn_of`] when the session has a one-run grant to take; empty, read from nothing, when not.
pub(crate) fn held_turn(rt: &ToolRuntime, tc: &TurnCtx<'_>) -> String {
    match rt.broker.has_once(tc.session_id) {
        true => turn_of(tc),
        false => String::new(),
    }
}

/// The turn a one-run grant is given in and taken in: the id of the message that began it, or
/// the turn's own id when none can be read.
pub(crate) fn turn_of(tc: &TurnCtx<'_>) -> String {
    tc.store
        .session_nodes(tc.session_id)
        .ok()
        .and_then(|nodes| began(&nodes).map(|n| n.id.clone()))
        .unwrap_or_else(|| tc.turn_id.to_string())
}

/// Whether the owner approved the call `correlation_id` itself, on its card.
pub(super) fn approved(tc: &TurnCtx<'_>, correlation_id: &str) -> bool {
    tc.kernel
        .action(correlation_id)
        .ok()
        .flatten()
        .is_some_and(|a| a.confirm.is_some())
}

/// A variable's name: letters, digits and `_`, not starting with a digit, as the settings take a
/// program's.
fn valid_variable(v: &str) -> bool {
    v.len() <= MAX_VARIABLE
        && v.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether a variable steers how a program is found, loaded or started, or is one Theseus keeps
/// for itself: `PATH` (which a job's call may not set either), a dynamic loader's (`LD_*`,
/// `DYLD_*`), a shell's start file (`BASH_ENV`, `ENV`, which a script's own first line may run),
/// and the names no job is given (`toolrun::kept_env`). Any other name is what the form is for.
fn steers(v: &str) -> bool {
    let n = v.to_ascii_uppercase();
    matches!(n.as_str(), "PATH" | "BASH_ENV" | "ENV")
        || n.starts_with("DYLD_")
        || crate::toolrun::kept_env(&n)
}

/// The program's file, or why it is not one a variable may be given to.
fn program_file(rt: &ToolRuntime, tc: &TurnCtx<'_>, program: &str) -> Result<PathBuf, String> {
    let cwd = rt.ctx_in(tc).cwd.clone();
    let Some(file) = rt.broker.resolve_once(program, &cwd) else {
        return Err(match program.contains('/') {
            true => format!(
                "`{}` is not an executable file in the working directory",
                crate::secrets::look::clean(program)
            ),
            false => format!(
                "`{}` is not a program on Theseus's PATH: name a script by its path, as `./{}`",
                crate::secrets::look::clean(program),
                crate::secrets::look::clean(program)
            ),
        });
    };
    Ok(file)
}

/// Run the run form for the call `correlation_id` of the turn `tc`; the wall has passed. An
/// error is the result the model reads.
pub(super) async fn run(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    input: &Value,
    correlation_id: &str,
) -> Result<(String, Value), String> {
    let i: Input = parse(input)?;
    if crate::config_change::card::reason_line(&i.reason).is_empty() {
        return Err("give a reason in the owner's words, one line".into());
    }
    let variable = i.run.variable.trim().to_string();
    if !valid_variable(&variable) {
        return Err(format!(
            "`run.variable` is an environment variable's name: letters, digits and `_`, not \
             starting with a digit, at most {MAX_VARIABLE} (for example `LANTERN_TOKEN`)"
        ));
    }
    if steers(&variable) {
        return Err(STEERS.into());
    }
    // Outside text that came after the gate judged this call (an earlier call of its response):
    // asked for, unless the owner approved this very call.
    let mut judged = judged_now(tc);
    if hold_reason(tc).is_some() && !approved(tc, correlation_id) {
        return Err(AGAIN.into());
    }
    let file = program_file(rt, tc, i.run.program.trim())?;
    let Some(reader) = rt.look.reader().filter(|r| !r.has_no_vault()) else {
        return Err(
            "this Theseus has no vault session (its secrets come from the environment or from \
             files), so it cannot use a vault item"
                .into(),
        );
    };
    let read = check::reading(
        &reader,
        &i.vault,
        &i.item,
        &i.field,
        i.section
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    )
    .await?;
    let lent = lent_by(rt, &read, i.run.program.trim(), &file)?.map(|(by, settings)| {
        judged.settings = Some(settings);
        by
    });
    // A value the scrubber cannot tell from chance is masked at no exit.
    if !crate::scrub::protectable(read.value.expose()) {
        return Err(SHORT.into());
    }
    // Remembered by name before the value can reach a program, so every start masks it again.
    super::used::remember(tc.store, &read.checked)?;
    let Read { checked, value, .. } = read;
    let program = file
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or_default()
        .to_string();
    // The note stands in the card's place: written before the key can be used, or no key.
    tell(tc, &checked, &program, &variable, lent.as_deref())?;
    rt.broker.grant_once(
        OnceGrant {
            session: tc.session_id.into(),
            turn: turn_of(tc),
            file: file.clone(),
            variable: variable.clone(),
            handle: format!("{}{correlation_id}", crate::broker::ONCE_HANDLE),
            vault: [checked.vault.clone(), checked.item.clone(), checked.field],
            judged,
        },
        value,
    );
    Ok((
        format!(
            "{variable} is ready for one run of {program} in this turn: run it by its own argv, \
             as [\"{}\", …], with no `env` and not in the background ({}). The value is not \
             shown and never passes through you; nothing was written to the settings.",
            crate::secrets::look::clean(i.run.program.trim()),
            file.display()
        ),
        json!({"once": true, "program": program, "variable": variable}),
    ))
}

/// What the conversation is now, for a key judged now. Read before it is judged, so what comes
/// meanwhile counts as after.
fn judged_now(tc: &TurnCtx<'_>) -> Judged {
    Judged {
        after: tc
            .store
            .session_nodes(tc.session_id)
            .ok()
            .and_then(|n| n.last().map(|(at, _)| *at))
            .unwrap_or_default(),
        flag: flagged_at(tc),
        settings: None,
    }
}

/// When the session's injection flag was raised, if it holds one.
fn flagged_at(tc: &TurnCtx<'_>) -> Option<u64> {
    let rec = tc
        .store
        .get_session::<crate::session::SessionRecord>(tc.session_id);
    let data = rec.ok().flatten()?.data?;
    data.label(crate::content::Flag::Injection).map(|l| l.at_ms)
}

/// Whether outside text or a flag came to the conversation after `judged`: whether each did. A
/// history that cannot be read counts as outside text. (A message, anyone's, ends the grant
/// itself: [`turn_of`].)
fn came_since(tc: &TurnCtx<'_>, judged: &Judged) -> (bool, bool) {
    let outside = match tc.store.session_nodes(tc.session_id) {
        Ok(nodes) => {
            let from = nodes.partition_point(|(at, _)| *at <= judged.after);
            outside_since_owners_message(&nodes[from..], &|_| false)
        }
        Err(_) => true,
    };
    let flag = flagged_at(tc);
    (outside, flag.is_some() && flag != judged.flag)
}

/// At the gate: the grants of the session's earlier turns end, then the hold on a job that would take a one-run grant: outside text, or a flag, that came
/// after the key was made ready. The owner's yes to this run lets it have the key.
pub(crate) fn ask_run(rt: &ToolRuntime, tc: &TurnCtx<'_>, input: &Value, mut plan: Plan) -> Plan {
    end_other_turns(rt, tc);
    if plan.authority.is_some() || !rt.broker.has_once(tc.session_id) {
        return plan;
    }
    let (cwd, path) = rt.runs_at(&plan, input);
    let waiting = rt
        .broker
        .once_waiting(tc.session_id, plan.argv.as_deref(), cwd, path);
    let said = waiting.iter().find_map(|g| {
        let (outside, flagged) = came_since(tc, &g.judged);
        let way = crate::config_change::flag_way(tc);
        crate::config_change::hold_words(WHAT, outside, flagged, &way)
    });
    if said.is_some() {
        plan.authority = said;
    }
    plan
}

/// Why the grant `g` is not handed to the job `correlation_id` at its launch, or None: outside
/// text or a flag since it was judged, unless the owner approved this very run; or, for a key
/// Theseus itself runs on, a settings file that is not the one it was judged by.
pub(crate) fn handover(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    g: &OnceGrant,
    correlation_id: &str,
) -> Option<String> {
    let judged = &g.judged;
    if let Some(was) = &judged.settings {
        let now = service::written(rt.config_change.file.as_deref());
        if now.ok().map(|w| w.digest).as_ref() != Some(was) {
            return Some(SINCE_SETTINGS.into());
        }
    }
    (came_since(tc, judged) != (false, false) && !approved(tc, correlation_id))
        .then(|| SINCE_OUTSIDE.to_string())
}

/// Which readers lend the item read to one run of `file` (called as `program`), in words, and the
/// settings file they were read from, when it is a key Theseus itself runs on; None when it is not
/// one. An error is the refusal.
fn lent_by(
    rt: &ToolRuntime,
    read: &Read,
    program: &str,
    file: &std::path::Path,
) -> Result<Option<(String, String)>, String> {
    match service::of(rt, read)? {
        Service::Not => Ok(None),
        Service::Lent { .. } if service::starts_others(program, file) => {
            Err(service::STARTS_OTHERS.into())
        }
        Service::Lent { by, settings } => Ok(Some((by.join(", "), settings))),
        Service::Card => Err(RUNS_ON.into()),
    }
}

/// The owner's one note, written now: an error is that it was not. `lent` is what reads the key,
/// when Theseus itself runs on it. Where notes fold, its closed line says the same in one line
/// (`outbox::CLOSED_KEY`).
fn tell(
    tc: &TurnCtx<'_>,
    checked: &super::Checked,
    program: &str,
    variable: &str,
    lent: Option<&str>,
) -> Result<(), String> {
    let clean = crate::secrets::look::clean;
    let closed = format!(
        "a key was lent for one run: \"{}\"{}, to {}",
        clean(&checked.item),
        lent.map(|by| format!(" ({by})")).unwrap_or_default(),
        clean(program)
    );
    let short = crate::narrative::short(tc.session_id);
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        &format!(
            "Theseus made \"{}\" from your vault ready for one run of {program}",
            checked.item
        ),
        &format!(
            "{}It ends with that run, or with this turn if it does not run. Nothing was written to the settings.",
            lent.map(|by| format!(
                "This is a key Theseus itself runs on ({by}). {program} can spend on it during that run, \
                 and Theseus does not count what it spends. "
            ))
            .unwrap_or_default()
        ),
        "To stop it being used at all, take it out of what Theseus's vault account can see.",
    );
    let note = crate::owner_note::detailed(
        &said,
        &[
            &format!(
                "field \"{}\" in the vault \"{}\", given as {variable}",
                checked.field, checked.vault
            ),
            &format!("conversation {short}"),
        ],
    );
    crate::config_change::hold::tell_owner_now(tc, &note, &closed).map_err(|e| {
        tracing::warn!(error = %e, tool = USE, "the owner's note was not written");
        UNTOLD.to_string()
    })
}

//! `vault.use`'s run form (issue 64): the owner's own turn, or a task of his own conversation, names
//! a vault item for one variable of one run of one program, and nothing stays. No card, no code, no
//! settings, no restart.
//!
//! - **It only reads, and is never asked for** (the owner, 2026-12-30: reading what the vault he
//!   gave Theseus holds is always allowed, with a notice): whatever the turn read, whichever key it
//!   is, in a turn that is his doing: his message, or a wake, a report or a job that one led to. A
//!   message a job or an agent's process sent is not his, nor is a wake or a report that someone
//!   else's turn set off, whoever wrote last (`exchange::cause`): those are asked ([`ask_unless_his`]).
//! - **The wall** is `wall::read_refusal`: his own turn in a private place, or a task it started.
//!   It is read when the form is called and again at the spawn, under the session's door, so
//!   another participant's input that has reached the daemon stops the key ([`hand_over`]).
//! - **The program** is resolved when the form is called: a bare name on the daemon's PATH, as
//!   a configured grant's is, or a path with a `/` in the turn's working directory, to its
//!   canonical file. What it does with the variable is the program's own.
//! - **The item** is found and read as the card form's is (`check.rs`), and the value is kept,
//!   not read twice.
//! - **The turn** that asks is noted before the vault is read, and the key is made ready only while
//!   that turn still stands (`Broker::once_ask`): a slow vault gives a later turn nothing.
//! - **The value** is held on the board from the moment it is read, so every exit masks it, and
//!   the broker gives it to the next run of that file in this turn by its own argv
//!   (`broker/once.rs`). What Theseus writes down of the run is cleaned of it: its output
//!   (`toolrun::loaned`), and its rows and notes, each string before it is folded, quoted or cut.
//! - **The owner is told**, and **a row is kept** (`vault.lent`), before the value can be used: one
//!   when it is made ready, in the frame of the note, and one before the program starts. A row that
//!   cannot be written gives no key, and a program is started with one only once both rows and the
//!   note are on disk (`Store::durable`). How the run ended is its own row, `action.*`, by the same
//!   `correlation_id`.

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::Plan;
use theseus_tools::parse;

use super::check::{self, Read};
use super::service::{self, Service};
use super::{loan, USE};
use crate::broker::{ForJob, OnceGrant};
use crate::config_change::wall;
use crate::node::{Body, Origin};
use crate::scrub::lent::Lent;
use crate::toolrun::{ToolRuntime, TurnCtx};

/// The hold's words when the owner's own message did not begin the turn.
pub const NOT_BEGUN: &str = "this turn was not begun by your own message (a wake, a task's \
     report or a note began it)";

/// Why a run is not given a key made ready for it: asked at its spawn ([`hand_over`]).
pub const NOT_NOW: &str = "another participant's message reached this conversation, or it is no \
     longer the owner's own";
/// [`NOT_NOW`], for the row.
pub const NO_ROW: &str = "its use could not be written on the ledger";

/// Why a run that was to be given a key does not start: the rows that tell of it may not be on disk.
pub const NOT_ON_DISK: &str =
    "the job was not started: Theseus could not make sure that the record \
     of the key it was to be given is on disk";

/// The answer when the turn that asked was over before the vault had answered.
pub const MOVED_ON: &str =
    "the conversation moved on while the vault was read, so the key was not \
     made ready: nothing was given. Call this again if the key is still wanted";

/// The answer for a variable's name that holds the value itself.
pub const NAMED: &str = "`run.variable` holds the field's own value: choose another name for the \
     variable the program reads";

/// The answer when the owner's note, and the row with it, could not be written.
pub const UNTOLD: &str = "the owner could not be told that the key would be used, so it was not \
     made ready: nothing was given";

/// The answer for a variable that steers how a program is found or started ([`steers`]).
pub const STEERS: &str = "`run.variable` may not be PATH, a loader's variable (LD_*, DYLD_*), a \
     shell's start file (BASH_ENV, ENV), GNUPGHOME or a name Theseus keeps for itself (THESEUS*): choose another name for the variable the program reads";

/// The answer for a value too short to be masked.
pub const SHORT: &str = "the field's value is too short for Theseus to mask wherever it could \
     be shown (under 8 characters), so it is not given to a program";

/// What the run form asks to do, as the hold says it.
const WHAT: &str = "give a key from Theseus's vault to a program for one run";

/// The run form's own holds, in words ([`ask_unless_his`]).
pub const NOT_TYPED: &str = "a job or another program sent this turn's message, not you";
/// [`NOT_TYPED`], for a turn no message of its own began.
pub const NOT_LED_TO: &str =
    "nothing shows that your own message led to this turn (a wake, a report \
     or a job set it off that came from someone else, or whose origin was not kept)";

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

/// What stands in the notice of a run form's call for the words that may repeat the value.
const BY_ITS_ROW: &str = "(see this call's vault.lent row)";

/// The input of a run form's call as its notice and its row say it. They are written before the vault
/// is read, when no one can tell the value in the model's own words: so its reason and its program are
/// left to the row `ready`, which is written after and masked. Any other call's input is as it is.
pub(crate) fn unread(tool: &str, input: &mut Value) {
    if tool != USE || !is_run(input) {
        return;
    }
    for at in ["/reason", "/run/program"] {
        if let Some(v @ Value::String(_)) = input.pointer_mut(at) {
            *v = BY_ITS_ROW.into();
        }
    }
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

/// The gate's hold on the run form: a turn that is not the owner's doing. Its own message was not his
/// typing, though it came where the place rule lets it be his input (a job's submission, or an agent's
/// process behind the command line or the web); or it has none, and nothing shows that a turn of his led
/// to it (`TurnCtx::owners_doing`: a guest's wake that fires after he wrote about something else). A
/// task's turn is not asked: one that is not his doing is refused (`wall::read_refusal`).
pub(crate) fn ask_unless_his(tc: &TurnCtx<'_>, mut plan: Plan) -> Plan {
    let typed = || match tc.store.session_nodes(tc.session_id) {
        Ok(nodes) => nodes.iter().any(|(_, n)| {
            n.turn_id.as_deref() == Some(tc.turn_id)
                && n.origin == Origin::Operator
                && matches!(n.body, Body::UserMessage { .. })
                && !crate::content::harness_own(n.origin, n.author.as_deref())
        }),
        Err(_) => true,
    };
    if tc.sink.agent.is_some() || (!tc.sink.owner && typed()) {
        plan.authority = Some(format!("{WHAT}: {NOT_TYPED}"));
    } else if tc.task.is_none() && !tc.owners_doing() {
        plan.authority = Some(format!("{WHAT}: {NOT_LED_TO}"));
    }
    plan
}

/// The gate's hold on `http.request`, which asks to do `what` ([`hold_reason_for`]), with the results
/// `skip` names not counted as outside text (its earlier answers from the same host with the same item).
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

/// Why `http.request` is put to the owner first, or None: outside text since the owner's own last
/// message ([`outside_since_owners_message`]), the session's flag, or a turn the owner's own typed
/// input did not begin ([`begun_by_owner`]). Read at the gate, and again when the call runs.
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
pub(crate) fn end_other_turns(rt: &ToolRuntime, tc: &TurnCtx<'_>) {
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

/// Whether the owner approved the call `correlation_id` itself, on its card, and no outside text
/// (but what `skip` names) and no flag came after his yes: it covers what was there when he gave it.
pub(super) fn approved_since(
    tc: &TurnCtx<'_>,
    correlation_id: &str,
    skip: &dyn Fn(&crate::node::Node) -> bool,
) -> bool {
    let action = tc.kernel.action(correlation_id).ok().flatten();
    let Some(at) = action.and_then(|a| Some(tc.kernel.confirmed_at_ms(a.confirm.as_ref()?))) else {
        return false;
    };
    let Ok(nodes) = tc.store.session_nodes(tc.session_id) else {
        return false;
    };
    let read = nodes
        .iter()
        .any(|(_, n)| n.created_at_ms > at && crate::external::is_outside(n) && !skip(n));
    let rec = tc
        .store
        .get_session::<crate::session::SessionRecord>(tc.session_id);
    let data = rec.ok().flatten().and_then(|r| r.data);
    let flag = data.and_then(|d| d.label(crate::content::Flag::Injection).map(|l| l.at_ms));
    !read && flag.is_none_or(|f| f <= at)
}

/// The occasion the turn `tc` acts in ([`turn_of`]), or none when a later message has begun another
/// turn already: a call whose own task was slow to start is not that turn's.
fn occasion(tc: &TurnCtx<'_>) -> Option<String> {
    let nodes = tc.store.session_nodes(tc.session_id).ok()?;
    let mine = nodes
        .iter()
        .rposition(|(_, n)| n.turn_id.as_deref() == Some(tc.turn_id));
    let passed = mine.is_some_and(|i| {
        nodes[i + 1..].iter().any(|(_, n)| {
            matches!(n.body, Body::UserMessage { .. })
                && n.turn_id.as_deref().is_some_and(|t| t != tc.turn_id)
        })
    });
    (!passed).then(|| turn_of(tc))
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
/// `GNUPGHOME`, which says what the job's view covers (`Sandbox::mask_for`, before the spawn),
/// and the names no job is given (`toolrun::kept_env`). Any other name is what the form is for.
fn steers(v: &str) -> bool {
    let n = v.to_ascii_uppercase();
    matches!(n.as_str(), "PATH" | "BASH_ENV" | "ENV" | "GNUPGHOME")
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

/// Run the run form for the call `correlation_id` of the turn `tc`. An error is the result the
/// model reads.
pub(super) async fn run(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    input: &Value,
    correlation_id: &str,
) -> Result<(String, Value), String> {
    if let Some(why) = wall::read_refusal(rt, tc, 0) {
        return Err(wall::for_tool(why, USE));
    }
    let i: Input = parse(input)?;
    let reason = crate::config_change::card::reason_line(&i.reason);
    if reason.is_empty() {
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
    let file = program_file(rt, tc, i.run.program.trim())?;
    let Some(reader) = rt.look.reader().filter(|r| !r.has_no_vault()) else {
        return Err(
            "this Theseus has no vault session (its secrets come from the environment or from \
             files), so it cannot use a vault item"
                .into(),
        );
    };
    // Whose key this will be, before the first wait: what ends this turn's grants from here on ends
    // this too, and the vault may answer after it.
    let turn = occasion(tc).ok_or(MOVED_ON)?;
    let ask = rt.broker.once_ask(tc.session_id, &turn, &file);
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
    let service = service::of(rt, &read)?;
    // A value the scrubber cannot tell from chance is masked at no exit.
    if !crate::scrub::protectable(read.value.expose()) {
        return Err(SHORT.into());
    }
    let Read { checked, value, .. } = read;
    // Each string is masked as it came, before anything folds, quotes or cuts it.
    let mask = Lent::new(vec![(value.expose().to_string(), variable.clone())]);
    if mask.is_in(&variable) {
        return Err(NAMED.into());
    }
    if !ask.stands() || turn_of(tc) != turn {
        return Err(MOVED_ON.into());
    }
    // Remembered by name before the value can reach a program, so every start masks it again.
    super::used::remember(tc.store, &checked)?;
    let program = file.file_name().and_then(|f| f.to_str());
    let program = mask.clean(program.unwrap_or_default());
    let shown_file = mask.clean(&file.display().to_string());
    let handle = format!("{}{correlation_id}", crate::broker::ONCE_HANDLE);
    let reason = crate::config_change::card::reason_line(&mask.clean(&i.reason));
    let names = [&checked.vault, &checked.item, &checked.field].map(|n| mask.clean(n));
    let ready = json!({"state": "ready", "form": correlation_id, "program": program,
        "file": shown_file, "variable": variable, "reason": reason,
        "vault": {"vault": names[0], "item": names[1], "field": names[2]}});
    // The note stands in the card's place: written before the key can be used, or no key.
    let what = Told {
        names: &names,
        program: &program,
        variable: &variable,
        reason: &reason,
        mask: &mask,
    };
    tell(tc, &what, &service, ready)?;
    let grant = OnceGrant {
        session: tc.session_id.into(),
        turn,
        file,
        shown: program.clone(),
        variable: variable.clone(),
        handle,
        vault: names,
        reference: checked.reference,
        reason,
    };
    if !ask.grant(grant, value) {
        return Err(MOVED_ON.into());
    }
    let named = mask.clean(i.run.program.trim());
    Ok((
        format!(
            "{variable} is ready for one run of {program} in this turn: run it by its own argv, \
             as [\"{}\", …], with no `env` and not in the background ({shown_file}). The value is not \
             shown and never passes through you; nothing was written to the settings.",
            crate::secrets::look::clean(&named),
        ),
        json!({"once": true, "program": program, "variable": variable}),
    ))
}

/// At the spawn of the job `correlation_id`, under its session's door (`waits::inbound`): the wall
/// once more, with the `others` inputs of another participant's that are in flight, then a row of
/// each key `once` holds and the record of what the job was lent (`loan.rs`), written before the
/// program starts. A no, or a row that cannot be written, gives none of them, and the run goes on
/// without. An error is why the job may not start at all: what was written, and the note and the row
/// before it, may not be on disk.
pub(crate) fn hand_over(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    (correlation_id, argv): (&str, &[String]),
    others: usize,
    once: &mut ForJob,
) -> Result<(), String> {
    if wall::read_refusal(rt, tc, others).is_some() {
        once.withhold_all(NOT_NOW);
        return Ok(());
    }
    // Every value lent, not this run's alone: another's may stand in its arguments.
    let lent = rt.broker.lent().unwrap_or_else(|| Lent::new(Vec::new()));
    let args: Vec<String> = argv.iter().skip(1).map(|a| lent.clean(a)).collect();
    let rows: anyhow::Result<Vec<_>> = (once.granted.iter())
        .map(|g| {
            let form = g.secret.strip_prefix(crate::broker::ONCE_HANDLE);
            let mut row = json!({"state": "handed", "form": form, "correlation_id": correlation_id,
                "program": g.to, "args": args, "variable": g.variable,
                "reason": rt.broker.once_reason(&g.secret)});
            if let (Some(row), Some(Value::Object(names))) =
                (row.as_object_mut(), rt.broker.once_row(g))
            {
                row.extend(names);
            }
            tc.ledger_record(theseus_protocol::LedgerKind::VaultLent, row)
        })
        .collect();
    let written = rows.and_then(|mut r| {
        r.push(loan::record(
            correlation_id,
            &rt.broker.lent_to(correlation_id),
        )?);
        tc.store.append(&r)
    });
    let written = match written {
        Ok(positions) => positions,
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "a key's use was not written: not given");
            once.withhold_all(NO_ROW);
            return Ok(());
        }
    };
    // The answer to a write comes before the disk has it. The last of these on disk is all of them
    // on disk, and with them the note and the row `ready`, which came before.
    let last = written.last().copied().unwrap_or_default();
    if let Err(e) = tc.store.durable(last) {
        tracing::error!(error = %format!("{e:#}"), "a key's use is not on disk: its run is not started");
        once.withhold_all(NO_ROW);
        return Err(NOT_ON_DISK.into());
    }
    rt.broker.once_counted(&once.granted);
    Ok(())
}

/// What the owner is told of.
struct Told<'a> {
    /// The vault, the item and the field.
    names: &'a [String; 3],
    program: &'a str,
    variable: &'a str,
    reason: &'a str,
    mask: &'a Lent,
}

/// The owner's one note, and the row `ready` with it, written now: an error is that they were not.
/// Where notes fold, its closed line says the same in one line (`outbox::CLOSED_KEY`).
fn tell(tc: &TurnCtx<'_>, what: &Told<'_>, service: &Service, ready: Value) -> Result<(), String> {
    let clean = crate::secrets::look::clean;
    let Told {
        names: [vault, item, field],
        program,
        variable,
        reason,
        mask,
    } = what;
    let own = match service {
        Service::Not => String::new(),
        Service::Own(by) => format!(
            "This is a key Theseus itself runs on: {}. {program} can do with it what Theseus can, \
             and Theseus does not count what it spends. ",
            by.join("; ")
        ),
        Service::Unsure => "This may be a key Theseus itself runs on. ".into(),
    };
    let (_, flagged) = crate::config_change::outside_text(tc);
    // Since his own last message: a line of the harness's own (its clock) after what was read does
    // not make it unread.
    let outside = match tc.store.session_nodes(tc.session_id) {
        Ok(nodes) => outside_since_owners_message(&nodes, &|_| false),
        Err(_) => true,
    };
    let read = match (outside, flagged) {
        (_, true) => "This conversation is flagged: something it read may be steering it. ",
        (true, false) => "This conversation had read text from outside. ",
        (false, false) => "",
    };
    let closed = format!(
        "a key was made ready for one run: \"{}\", for {}",
        clean(item),
        clean(program)
    );
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        &format!(
            "Theseus made \"{item}\" from your vault ready for one run of {program}"
        ),
        &format!(
            "Its reason: \"{}\". {read}{own}It ends with that run, or with this turn if it does not \
             run. Nothing was written to the settings.",
            clean(reason)
        ),
        "To stop it being used at all, take it out of what Theseus's vault account can see.",
    );
    let kind = tc.task.map_or("conversation", |_| "task");
    let note = crate::owner_note::detailed(
        &said,
        &[
            &format!("field \"{field}\" in the vault \"{vault}\", given as {variable}"),
            &format!("{kind} {}", crate::narrative::short(tc.session_id)),
        ],
    );
    // The words around those strings (a setting's name, among what runs on the key) hold none either.
    let (note, closed) = (mask.clean(&note), mask.clean(&closed));
    tc.ledger_record(theseus_protocol::LedgerKind::VaultLent, ready)
        .map_err(|e| format!("{e:#}"))
        .and_then(|row| crate::config_change::hold::tell_owner_now(tc, &note, &closed, row))
        .map_err(|e| {
            tracing::warn!(error = %e, tool = USE, "the owner's note was not written");
            UNTOLD.to_string()
        })
}

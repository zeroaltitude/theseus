//! Looking is not asking (issue 26): Theseus reads itself, and the names its
//! vault holds, with a tool of its own, so the owner's turn has no reason to
//! reach for the shell.
//!
//! Asked whether a model's profile was set up and whether its key was in the
//! vault, a turn ran Theseus's own command line and the vault's program in the
//! shell. Each was a card the owner had to press, and the vault's program in a
//! shell has no session by design (the daemon's token is never given to a
//! command a turn runs), so it could not have answered. Since 2026-12-05 no
//! security decision reads a command line, so such a command is judged by its
//! posture like any other; it still cannot answer. These tools are the way to
//! look:
//!
//! - **`look.theseus`** (`look/theseus.rs`): the profiles and the live one,
//!   each provider and whether its key resolved, the daemon's health, the
//!   build. No secret's value.
//! - **`look.vault`** (`look/vault.rs`, `secrets/look.rs`): who the daemon's
//!   token is, the vaults, the titles of the items, one item's field names and
//!   kinds, and which setting reads which item. Never a value or a note.
//! - **`look.work`** (`look/work.rs`, issue 28): Theseus's work whole: what
//!   runs, every conversation's tasks, what waits on the owner, projects,
//!   routines and what is coming, this conversation's first; and this
//!   conversation's last messages, never another's.
//! - **`look.classifications`** (`look/classifications.rs`, issue 118): Jev's
//!   classifications by lifecycle stage, their stored rubrics, and a search of
//!   their past judgments (`docs/design/judge-rubrics.md`).
//!
//! **The wall** is `config.show`'s: the owner's own turn, in a private place
//! (`config_change::wall`; another participant's turn there, a job, a task, the
//! self loop, a session an MCP client opened and a shared place are refused in
//! their own words), told and not asked in a clean turn, and **asked first** when the
//! turn has read text from outside since the owner's last message: a turn that
//! was tricked must not list the vault's names, or map what Theseus runs on,
//! unasked ([`ask_if_outside`]).
//!
//! The whole design, and why no value can reach a turn: `docs/design/look-tools.md`.

use std::sync::{Arc, OnceLock, Weak};

use serde_json::{json, Value};
use theseus_protocol::Plan;
use theseus_tools::{
    AsyncMediaRun, Backend, Registry, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use crate::config_change::{flag_way, hold_words, outside_text, wall};
use crate::secrets::OpReader;
use crate::toolrun::TurnCtx;
use crate::Core;

pub(crate) mod classifications;
pub(crate) mod classifications_change;
pub(crate) mod machine;
mod theseus;
mod vault;
pub(crate) mod view;
pub(crate) mod work;

/// A `since` (a span such as `2h`, or a UTC time) as unix milliseconds: one parser for `look.theseus`, `look.work` and
/// `config.history`.
pub(crate) use theseus::journal::since_ms;

/// The two programs `look.theseus`'s `process` and `log` parts ask, which a test points at stand-ins.
#[cfg(test)]
pub(crate) use theseus::System;
pub(crate) use vault::vault_named;
pub(crate) use work::clip1;

pub const THESEUS: &str = "look.theseus";
pub const VAULT: &str = "look.vault";
pub const WORK: &str = "look.work";
pub const CLASSIFICATIONS: &str = "look.classifications";
/// The family the tools' names give them, and the deferred family's name.
pub const FAMILY: &str = "look";
/// The tools' names, as the config's `[policy.tools]` checks them.
pub const NAMES: [&str; 4] = [THESEUS, VAULT, WORK, CLASSIFICATIONS];

/// Whether `name` is a look: the four above, and the two that look at the machine (`machine.rs`), which keep their wall.
pub fn is_look(name: &str) -> bool {
    NAMES.contains(&name) || machine::is(name)
}

/// Register the three tools, in a daemon that was started from a config: a file
/// (`config_file`) or the vault's note (`config_copy`), either of which a start
/// sets and no TOML can. A default test config has neither, so no request a
/// test builds carries them, as it carries none of the settings tools
/// (`config_change::register`): the tests that tune a window to the size of the
/// tools block, and the ones that bound a request's estimate, are not moved by
/// a tool a real daemon always has. The gate and the wall decide who may call
/// them.
pub fn register(cfg: &crate::Config, r: &mut Registry) {
    if cfg.config_file.is_some() || cfg.config_copy.is_some() {
        r.register(Arc::new(LookTheseus));
        r.register(Arc::new(LookVault));
        r.register(Arc::new(LookWork));
        r.register(Arc::new(LookClassifications));
        // What runs on this machine, and what the machine is: the looks' wall (`machine.rs`).
        r.register(Arc::new(machine::ProcList));
        r.register(Arc::new(machine::HostInfo));
    }
}

/// What each tool is about, in the words a refusal and a card use.
fn about(tool: &str) -> &'static str {
    match tool {
        VAULT => "read the names in Theseus's vault",
        WORK => "read what work Theseus has going: its tasks, questions, projects, routines and reminders",
        CLASSIFICATIONS => "read or change Jev's classifications",
        machine::PROC_LIST => "list the processes on this machine",
        machine::HOST_INFO => "read this machine's facts: its time, host, load, memory and disks",
        _ => "look at what Theseus runs as",
    }
}

/// Why this call may not look, or `None` when it may: the wall `config.show`
/// keeps, in this tool's own words.
pub(crate) fn refusal(tc: &TurnCtx<'_>, tool: &str) -> Option<String> {
    worded(wall::refusal(tc), tool)
}

/// The wall's refusal, in this tool's own words.
pub(crate) fn worded(why: Option<&'static str>, tool: &str) -> Option<String> {
    Some(wall::words(why?, tool, about(tool)))
}

/// The gate's hold on a look that is not free: when the turn has read text
/// from outside since the owner's last message, the call is put to the owner
/// as any call that asks is, whatever its posture.
pub(crate) fn ask_if_outside(tc: &TurnCtx<'_>, name: &str, plan: Plan) -> Plan {
    if !is_look(name) {
        return plan;
    }
    let (outside, steered) = outside_text(tc);
    held(name, outside, steered, &flag_way(tc), plan)
}

/// [`ask_if_outside`], on the facts it reads: each cause in its own words, with `way` to clear
/// the session's flag. The look at work is named short, so the words fit the card whole.
fn held(name: &str, outside: bool, steered: bool, way: &str, mut plan: Plan) -> Plan {
    let what = match name {
        WORK => "read what work Theseus has going",
        n => about(n),
    };
    if is_look(name) {
        if let Some(said) = hold_words(what, outside, steered, way) {
            plan.authority = Some(said);
        }
    }
    plan
}

/// `look.theseus`.
pub struct LookTheseus;

impl Tool for LookTheseus {
    fn name(&self) -> &str {
        THESEUS
    }

    fn description(&self) -> &str {
        "Look at Theseus itself: its model profiles and which is live, each provider and whether its key \
         resolved, its health and the build that runs; `process`: the daemon as a process (pid, uptime, \
         memory, binary, unit state); `log`: its journal (`since`, `match`, `limit`); when asked for \
         (`ontology`), its kinds, categories \
         and pending proposals, and the people it holds by name; `proposals`: Jev's waiting ones, paged, \
         a person once, to go through with the owner; `person`: one person's record; `standing`; `sessions`. Use this for such questions; Theseus's \
         own command line in a shell is not the way. Never a key's value. Changes \
         nothing. Offered only to the owner, in a private place."
    }

    fn input_schema(&self) -> Value {
        theseus::schema()
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let parts = theseus::parts_of(input)?;
        theseus::ask_of(input)?;
        Ok(Plan {
            summary: format!("look at Theseus: {}", parts.join(", ")),
            ..Default::default()
        })
    }

    fn run_async(&self, _input: &Value, _ctx: &ToolCtx) -> theseus_tools::AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "look.theseus runs through the runtime, which reads Theseus",
        ))))
    }
}

/// `look.vault`.
pub struct LookVault;

impl Tool for LookVault {
    fn name(&self) -> &str {
        VAULT
    }

    fn description(&self) -> &str {
        "Look at what Theseus's vault holds, by name: the account the daemon's token is, the vaults, the \
         titles of the items (a vault and part of a title narrow it; the cap is said), for one item (`fields_of`) \
         the names and kinds of its fields, and which setting reads which item, resolved or not. The daemon \
         asks, with its own token. Never a value, a field or a note; for one item (`fields_of`) only the names \
         and kinds of its fields. A secret is used by its name (`vault.use`), never asked for or shown. The vault's program in a shell has no session by design and is not to be \
         tried; neither is Theseus's own command line. Changes nothing. Offered only to the owner, in a \
         private place."
    }

    fn input_schema(&self) -> Value {
        vault::schema()
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let ask = vault::ask_of(input)?;
        Ok(Plan {
            summary: format!("read the vault's names: {}", ask.summary()),
            ..Default::default()
        })
    }

    fn run_async(&self, _input: &Value, _ctx: &ToolCtx) -> theseus_tools::AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "look.vault runs through the runtime, which asks the vault",
        ))))
    }
}

/// `look.work`.
pub struct LookWork;

impl Tool for LookWork {
    fn name(&self) -> &str {
        WORK
    }

    fn description(&self) -> &str {
        "All there is to do and what goes on: the owner's own tasks (his projects and Inbox, with the id and version an \
         edit names), what runs, what waits on him, routines, reminders. `scope: here`: this conversation's. \
         Messages: this one's only (another's: `theseus history SESSION`). \
         `digest` (named): changes since `since`. tasks: words, since, ended; projects: all, id; routines: \
         routine, runs. Owner only, private place."
    }

    fn input_schema(&self) -> Value {
        work::schema()
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let ask = work::ask_of(input)?;
        Ok(Plan {
            summary: format!("look at Theseus's work: {}", ask.summary()),
            ..Default::default()
        })
    }

    fn run_async(&self, _input: &Value, _ctx: &ToolCtx) -> theseus_tools::AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "look.work runs through the runtime, which reads Theseus's work",
        ))))
    }
}

/// `look.classifications`.
pub struct LookClassifications;

impl Tool for LookClassifications {
    fn name(&self) -> &str {
        CLASSIFICATIONS
    }

    fn description(&self) -> &str {
        "Jev's classifications, by the moment in the loop each judges (after_user_message, before_tool_call, \
         after_tool_call, after_model_answer, after_exchange, at_recall, background, watch): each one's questions, \
         categories, bars, mode and stored rubric versions (`stages`); one rubric whole (`show`); past judgments by \
         time, channel, session, turn, call, classification or rubric, question and answer, band, the owner's label, \
         or words of the input sent to Jev (`search`). Writes: a new version, its whole TOML (`update`); a new \
         classification, asked in shadow after_user_message and acted on by nothing (`create`); `remove`; a move \
         (`place`): making a version act, or turning off or loosening one that acts, is a card the owner presses in \
         his DM. Owner only, private place."
    }

    fn input_schema(&self) -> Value {
        classifications::schema()
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let ask = classifications::ask_of(input)?;
        Ok(Plan {
            summary: format!("look at Jev's classifications: {}", ask.summary()),
            ..Default::default()
        })
    }

    fn run_async(&self, _input: &Value, _ctx: &ToolCtx) -> theseus_tools::AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "look.classifications runs through the runtime, which reads the store",
        ))))
    }
}

/// `look.theseus`'s `person` part, in its own task: the record is read through the turn's lens on the blocking
/// pool (the store, as a history page), and what it quotes of other people marks the result as text from outside.
/// The wall has passed (`Board::run`), so this is the owner's own private read, which alone may show a person's
/// handles and guidance.
fn person_run(core: Arc<Core>, tc: &TurnCtx<'_>, ask: theseus::PersonAsk) -> AsyncMediaRun {
    let fail =
        |why: String| -> AsyncMediaRun { Box::pin(std::future::ready(Err(ToolFailure::new(why)))) };
    if let Some(why) = theseus::person_refused_in(tc.class) {
        return fail(why.to_string());
    }
    let full = refusal(tc, THESEUS).is_none();
    let (session, turn) = (tc.session_id.to_string(), tc.turn_id.to_string());
    let (dir, class) = (tc.dir.map(str::to_string), tc.class);
    Box::pin(async move {
        let read = tokio::task::spawn_blocking(move || {
            let lens =
                crate::history_tool::turn_lens(&core, (&session, &turn), dir.as_deref(), class)?;
            theseus::person_read(&core, &lens, &ask, full)
        })
        .await
        .map_err(|e| ToolFailure::new(format!("the person could not be read: {e}")))?
        .map_err(ToolFailure::new)?;
        let outside = read.outside;
        let (text, parts) = read.written.into_parts();
        let mut out = output(text, THESEUS);
        out.meta[crate::copies::KEY] = json!(read.sources);
        out.meta[crate::history_tool::written::PARTS] = json!(parts);
        let external = outside.then(|| theseus_tools::External {
            url: "look.theseus:person".to_string(),
        });
        Ok((out, external, None))
    })
}

/// `look.classifications`, in its own task: the store is read on the blocking pool. The input sent to Jev is
/// conversation content, some of it from outside, so a result that may show it is marked as text from outside.
fn classifications_run(core: Arc<Core>, tc: &TurnCtx<'_>, input: &Value) -> AsyncMediaRun {
    let ask = match classifications::ask_of(input) {
        Ok(a) => a,
        Err(e) => return Box::pin(std::future::ready(Err(ToolFailure::new(e)))),
    };
    let (session, turn) = (tc.session_id.to_string(), tc.turn_id.to_string());
    Box::pin(async move {
        let inputs = !ask.writes() && (ask.show_input || ask.text.is_some());
        let said = tokio::task::spawn_blocking(move || {
            classifications::words(&core, &ask, &session, &turn)
        })
        .await
        .map_err(|e| ToolFailure::new(format!("the classifications could not be read: {e}")))?
        .map_err(ToolFailure::new)?;
        let external = inputs.then(|| theseus_tools::External {
            url: "look.classifications:input".to_string(),
        });
        Ok((output(said, CLASSIFICATIONS), external, None))
    })
}

/// What a look gives the model: its words, and which look it was.
fn output(text: String, look: &str) -> ToolOutput {
    ToolOutput {
        text,
        meta: json!({ "look": look }),
    }
}

/// What the tools read: the core, and the daemon's vault reader, each given
/// once it exists.
#[derive(Default)]
pub struct Board {
    core: OnceLock<Weak<Core>>,
    vault: OnceLock<Arc<OpReader>>,
    /// Where `look.theseus`'s `process` and `log` parts find the two programs they ask: the system's, unless a
    /// test says otherwise.
    system: OnceLock<theseus::System>,
}

impl Board {
    pub fn attach(&self, core: &Arc<Core>) {
        let _ = self.core.set(Arc::downgrade(core));
    }

    /// The daemon's own reader of the vault, token and all. A turn never has
    /// it: it is read here, in the daemon, for the look alone.
    pub fn set_vault(&self, op: Arc<OpReader>) {
        let _ = self.vault.set(op);
    }

    /// Point the `process` and `log` parts at other programs (a test's stand-ins).
    #[cfg(test)]
    pub(crate) fn set_system(&self, system: theseus::System) {
        let _ = self.system.set(system);
    }

    fn system(&self) -> theseus::System {
        self.system.get().cloned().unwrap_or_default()
    }

    /// The daemon's reader of the vault, for the one other thing that checks an
    /// item before it names it (`vault.use`): the daemon's own code,
    /// never a turn.
    pub(crate) fn reader(&self) -> Option<Arc<OpReader>> {
        self.vault.get().cloned()
    }

    fn core(&self) -> Option<Arc<Core>> {
        self.core.get().and_then(Weak::upgrade)
    }

    /// The core, for the one tool outside this family that reads it
    /// (`proposals_offer`).
    pub(crate) fn core_handle(&self) -> Option<Arc<Core>> {
        self.core()
    }

    /// The call, in its own task, behind the wall.
    pub fn run(&self, tc: &TurnCtx<'_>, name: &str, input: &Value) -> AsyncMediaRun {
        let fail = |why: String| -> AsyncMediaRun {
            Box::pin(std::future::ready(Err(ToolFailure::new(why))))
        };
        if let Some(why) = refusal(tc, name) {
            // The wall's "no" is the look's own answer, and no fault of ours: its ledger row is marked
            // `refused`, so the nightly read files no cause for a task that asked for what it may not read.
            return Box::pin(std::future::ready(Err(ToolFailure::refusal(why))));
        }
        let Some(core) = self.core() else {
            return fail(format!("{name} is not ready: the core is not built"));
        };
        let target = tc.target.cloned();
        let class = tc.class;
        match name {
            THESEUS => {
                let parts = match theseus::parts_of(input) {
                    Ok(p) => p,
                    Err(e) => return fail(e),
                };
                let ask = match theseus::ask_of(input) {
                    Ok(a) => a,
                    Err(e) => return fail(e),
                };
                // The person is read alone, with the turn's lens (`person_run`), after the call is checked whole.
                match theseus::person_ask_of(input) {
                    Ok(Some(ask)) => return person_run(core, tc, ask),
                    Ok(None) => {}
                    Err(e) => return fail(e),
                }
                let (session, turn) = (tc.session_id.to_string(), tc.turn_id.to_string());
                // What the parts that run a program need: where they are, the input, and the scrubber and its
                // cuts for the journal's lines (as `proc.list`'s rows).
                let (system, input) = (self.system(), input.clone());
                let (scrubber, cuts) = (core.tools.scrubber.clone(), tc.scrubber.cuts());
                Box::pin(async move {
                    let mut said = theseus::words(&core, target.as_ref(), &parts, &ask);
                    let (more, log, titled) =
                        theseus::programs(&core, &system, &parts, &input, scrubber, cuts, class)
                            .await;
                    said.push_str(&more);
                    if parts.contains(&"view") {
                        // Its proof walks the store: on the blocking pool, as the owner's `view.show`.
                        let read = tokio::task::spawn_blocking(move || {
                            view::words(&core, &session, &turn)
                        });
                        said.push_str(
                            &read.await.unwrap_or_else(|e| {
                                format!("this turn's view cannot be read: {e}\n")
                            }),
                        );
                    }
                    let mut out = output(said, THESEUS);
                    if let Some(counts) = log {
                        out.meta["log"] = counts;
                    }
                    // A session's title is the first words of a first prompt: text from outside.
                    let external = titled.then(|| theseus_tools::External {
                        url: "look.theseus:sessions".to_string(),
                    });
                    Ok((out, external, None))
                })
            }
            WORK => {
                let ask = match work::ask_of(input) {
                    Ok(a) => a,
                    Err(e) => return fail(e),
                };
                let (session, turn) = (tc.session_id.to_string(), tc.turn_id.to_string());
                // One snapshot of the values the runtime's scrubber knows, for every cut of this call.
                let cuts = tc.scrubber.cuts();
                Box::pin(async move {
                    let who = work::Caller {
                        session: &session,
                        turn: &turn,
                    };
                    work::words(&core, &who, &ask, &cuts)
                        .await
                        .map(|(said, shown)| {
                            // The messages it shows: its result's edges to them (`copies`); and the answer
                            // as parts, which the runtime keeps in place of its words.
                            let (said, parts) = said.into_parts();
                            let mut o = output(said, WORK);
                            o.meta[crate::copies::KEY] = json!(shown);
                            o.meta[crate::history_tool::written::PARTS] = json!(parts);
                            (o, None, None)
                        })
                        .map_err(ToolFailure::new)
                })
            }
            CLASSIFICATIONS => classifications_run(core, tc, input),
            machine::PROC_LIST => machine::run_list(&core, tc, input),
            machine::HOST_INFO => machine::run_host(input),
            _ => {
                let ask = match vault::ask_of(input) {
                    Ok(a) => a,
                    Err(e) => return fail(e),
                };
                let op = self.vault.get().cloned();
                Box::pin(async move {
                    vault::run(core, op, ask)
                        .await
                        .map(|said| (output(said, VAULT), None, None))
                        .map_err(ToolFailure::new)
                })
            }
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_classifications;
#[cfg(test)]
mod tests_classifications_change;
#[cfg(test)]
mod tests_classifications_every;

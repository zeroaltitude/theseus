//! `import.notes` (issue 127): importing an agent's notes directory into memory is something the owner does, each
//! time, by his own press; it was a standing setting (`[import.notes]`, retired). His words of 2026-12-13: "yep a
//! command/tool please". The command is `theseus import notes DIR` (a preview; `--write` from his own terminal).
//!
//! - **Prepared in his own conversation** ([`refusal`]): the settings' wall (`config_change::wall`: a private place,
//!   not a task, the operator's own execution, not another participant's turn), and no agent's input; asked again
//!   where the approved call runs. A shared place is never offered it.
//! - **The directory is a read the gate judges** (the plan's resource), and a directory that is, or holds, a path
//!   on the floor (Theseus's own state, the vault's token, the prompt files) is refused outright ([`floor_held`]).
//! - **The card is the preview** ([`preview`]): every note the walk takes (`notes_dir`), each with what the
//!   durable-versus-run-state rule (`docs/design/agent-notes-rule.md`) reads it as and whether the write takes it,
//!   and what the walk left out. It is made once and kept under the call's id ([`CARD_KEY`]) with each note's path
//!   and sha256, so what the owner reads cannot move under him.
//! - **The press is his** ([`crate::rpc::Core::judge_notes_card`]): Approve counts only from the owner in person
//!   (his DM, his own terminal or the web UI; never an agent's process or a channel), and a yes in words is refused
//!   ([`BY_PRESS`]). The call asks at every posture ([`asks`]).
//! - **Exactly the card's notes, once** ([`run`]): the directory is walked again and a note is written only when
//!   its path and its sha256 are the card's; one that changed or went since the card is skipped and named. A call
//!   whose card already ran never runs again ([`RAN_KEY`]). The write is the import's own (`import.episodes`'s
//!   gated batch), so the rule decides again at the write and the import's tag takes it all back.
//!
//! Registered only on a daemon started from a settings file, and deferred everywhere (the `owner-runs` family): it
//! adds nothing to a first request.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::Action;
use theseus_protocol::import::{ImportEpisodesParams, ImportLine};
use theseus_protocol::ConfirmPreview;
use theseus_tools::{Access, Backend, Plan, Resource, Retry, Tool, ToolClass, ToolCtx};

use super::{episode, notes, notes_dir};
use crate::approval::Answerer;
use crate::policy::{Decision, Posture};
use crate::toolrun::TurnCtx;

/// The tool's name; the model calls it `import_notes`.
pub const TOOL: &str = "import.notes";
/// Its wire name.
pub const WIRE: &str = "import_notes";
/// The names it adds, for the config's check of `[policy.tools]`.
pub const NAMES: [&str; 1] = [TOOL];

/// The most notes one card lists: a bigger directory is the terminal's (`theseus import notes`), whose preview
/// prints every one.
pub const MAX_CARD_NOTES: usize = 300;

/// What a yes from words is told: the write is the owner's own press.
pub const BY_PRESS: &str =
    "importing agent notes into memory is the owner's own press of Approve on its card, or `theseus import notes \
     --write` from his own terminal: a yes in words does not count";

/// What it does, for the wall's words.
const WHAT: &str = "import agent notes into memory";

/// Why the approved call does not act: no press of the owner's was kept for it.
pub const NOT_PRESSED: &str =
    "Refused: import_notes writes only on the owner's own press of Approve on its card, and none was found for \
     this call. Nothing was written; call import_notes again for a fresh card";

/// Why the approved call does not act: its card was not kept, so what the owner saw is not known.
pub const NO_CARD: &str =
    "Refused: what this call's card showed was not kept, so nothing was written; call import_notes again for a \
     fresh card";

/// Why a second press of one card writes nothing.
pub const RAN_ONCE: &str =
    "Refused: this card's write has already run once; nothing more was written. Call import_notes again for a \
     fresh card";

/// Where a call's card is kept in META: this, then the call's id.
pub const CARD_KEY: &str = "import.notes_card.";
/// Where a call's write is marked as started in META: this, then the call's id.
pub const RAN_KEY: &str = "import.notes_ran.";

/// Why the gate asks, at every posture.
const ASKS: &str = "a write of agent notes into memory, the owner's own press";

/// One note as the card listed it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardNote {
    /// Its path under the directory.
    pub rel: String,
    /// Its text's sha256, as the card read it.
    pub sha256: String,
    /// Whether the write takes it.
    pub takes: bool,
}

/// A card as it was first drawn: the directory, the say, the tag, every note and its words. Kept in the store, so a
/// restart between the card and the press leaves the press acting on exactly this.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub dir: String,
    pub keep_run_state: bool,
    pub tag: String,
    pub notes: Vec<CardNote>,
    pub body: String,
}

/// The card kept for the call `call`, if one was.
pub fn card_of(store: &crate::store::Store, call: &str) -> Option<Card> {
    store.get_meta(&format!("{CARD_KEY}{call}")).ok().flatten()
}

/// One card frozen, or one write marked, at a time in the daemon.
static ONCE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The call `call`'s card, frozen once: the kept card if there is one, else `make`'s, kept, then returned. None
/// when it cannot be kept.
pub fn freeze(
    store: &crate::store::Store,
    call: &str,
    make: impl FnOnce() -> Card,
) -> Option<Card> {
    let _one = ONCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(c) = card_of(store, call) {
        return Some(c);
    }
    let card = make();
    store.put_meta(&format!("{CARD_KEY}{call}"), &card).ok()?;
    Some(card)
}

/// Mark the call `call`'s write as started: true the first time only (and false when the mark cannot be kept, so a
/// write never starts without it).
pub fn first_run(store: &crate::store::Store, call: &str) -> bool {
    let _one = ONCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let key = format!("{RAN_KEY}{call}");
    match store.get_meta::<u64>(&key) {
        Ok(None) => store
            .put_meta(&key, &theseus_protocol::now_unix_ms())
            .is_ok(),
        _ => false,
    }
}

/// Registered on a daemon started from a settings file, as the owner's other tools are.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.config_file.is_some() || cfg.config_copy.is_some() {
        r.register(Arc::new(ImportNotes));
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    dir: String,
    #[serde(default)]
    keep_run_state: bool,
}

fn parse(input: &Value) -> Result<Input, String> {
    let i: Input =
        serde_json::from_value(input.clone()).map_err(|e| format!("invalid input: {e}"))?;
    let d = i.dir.trim();
    if d.is_empty() || !(d.starts_with('/') || d.starts_with("~/")) || d.len() > 4096 {
        return Err("invalid input: `dir` is the notes directory's whole path, such as ~/notes or /srv/notes".into());
    }
    Ok(i)
}

/// The directory `i` names, its `~` expanded (not yet resolved).
fn dir_of(i: &Input) -> PathBuf {
    crate::config::expand(i.dir.trim())
}

/// The floor path `dir` is, or holds, or lies under, if any: such a directory is never walked.
pub fn floor_held(cfg: &crate::Config, dir: &Path) -> Option<PathBuf> {
    crate::toolrun::floor_paths(cfg)
        .into_iter()
        .find(|f| f.starts_with(dir) || dir.starts_with(f))
}

/// `import.notes`, the toollet: its schema and its plan. The harness runs it ([`run`]).
pub struct ImportNotes;

impl Tool for ImportNotes {
    fn name(&self) -> &'static str {
        TOOL
    }

    fn description(&self) -> &'static str {
        "Import an agent's notes directory into the owner's memory: in his own private conversation, on his own \
         press. He gets a card that lists every note with what the durable-versus-run-state rule reads it as and \
         whether the write takes it (the durable ones; the run-state ones too with keep_run_state); his press of \
         Approve writes exactly those, once, and Decline writes nothing. Not in a task or a shared place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "dir": {"type": "string", "description": "The notes directory's whole path, such as ~/notes."},
                "keep_run_state": {"type": "boolean", "description": "Write the notes the rule reads as run state too (off: only the durable ones)."}
            },
            "required": ["dir"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = parse(input)?;
        let dir = theseus_tools::paths::canonical_best_effort(&dir_of(&i));
        Ok(Plan {
            summary: summary(&i),
            resources: vec![Resource {
                path: dir,
                access: Access::Read,
            }],
            authority: Some(ASKS.into()),
            ..Default::default()
        })
    }
}

fn summary(i: &Input) -> String {
    format!(
        "import the agent notes of {}{} into memory",
        i.dir.trim(),
        if i.keep_run_state {
            " (run state too)"
        } else {
            ""
        }
    )
}

/// The decision for a call of `tool`: for `import.notes`, `approve` whatever came before, with its own reason; any
/// other call's, as it was.
pub fn asks(tool: &str, d: Decision, summary: &str) -> Decision {
    if tool != TOOL {
        return d;
    }
    Decision {
        posture: Posture::Approve,
        reason: format!("{summary}: {TOOL} — approve ({ASKS})"),
        notify: None,
        floor: false,
        granted: None,
        outside: d.outside,
        own_text: d.own_text,
    }
}

/// Why this turn may not call `tool`, or none: always none for any other tool. For `import.notes`, the settings'
/// wall, then an agent's input.
pub fn refusal(tc: &TurnCtx<'_>, tool: &str) -> Option<String> {
    if tool != TOOL {
        return None;
    }
    match crate::config_change::wall::refusal(tc) {
        Some(why) => Some(crate::config_change::wall::words(why, TOOL, WHAT)),
        None => agents_input(tc),
    }
}

/// The refusal of a turn whose input came through an agent's process, or none.
fn agents_input(tc: &TurnCtx<'_>) -> Option<String> {
    let kept = tc
        .store
        .get_meta::<String>(&crate::rpc::agent_input_key(tc.session_id))
        .ok()
        .flatten();
    tc.sink.agent.clone().or(kept).map(|agent| {
        format!(
            "{TOOL} is the owner's own act, and this message came through a process that is not his own hand \
             ({agent}): it is not offered. The owner asks in his own words, from a DM, his own terminal or the web UI"
        )
    })
}

/// The walk of `dir` for the card or the write: refused when it is a floor path's, or not a directory, or a link, or
/// not where it was (a directory on its way swapped for a link), or past the card's size. The walk follows no link
/// (`notes_dir::walk_open`).
fn walked(cfg: &crate::Config, dir: &Path) -> anyhow::Result<notes_dir::Walked> {
    let guarded = |at: &Path| {
        floor_held(cfg, at).map(|f| {
            anyhow::anyhow!(
                "{} is, or holds, a path Theseus guards ({}): no note of it is read",
                at.display(),
                f.display()
            )
        })
    };
    if let Some(e) = guarded(dir) {
        return Err(e);
    }
    let (top, real) = notes_dir::open_root(dir).map_err(|e| {
        anyhow::anyhow!(
            "{} could not be opened as a directory without following a link ({e})",
            dir.display()
        )
    })?;
    if real != dir {
        anyhow::bail!(
            "{} is not where it was (it is {} now): nothing is read",
            dir.display(),
            real.display()
        );
    }
    if let Some(e) = guarded(&real) {
        return Err(e);
    }
    let w = notes_dir::walk_open(&top)?;
    if w.cut || w.notes.len() > MAX_CARD_NOTES {
        anyhow::bail!(
            "{} holds more than {MAX_CARD_NOTES} notes, more than one card lists: `theseus import notes {}` from your \
             own terminal previews and writes it",
            dir.display(),
            dir.display()
        );
    }
    Ok(w)
}

/// What the rule reads `note` as, exactly as the import's gate reads its episode, and whether `keep_run_state`'s
/// write takes it.
fn reading(
    note: &notes_dir::Note,
    tag: &str,
    keep_run_state: bool,
) -> anyhow::Result<(notes::Reading, bool)> {
    let e = episode::parse(&notes_dir::episode(note, tag).to_string())
        .map_err(|b| anyhow::anyhow!("{}: {}", note.rel, b.why))?;
    let (name, text) = notes::note_of(&e);
    let r = notes::read(&name, &text);
    let takes = r.verdict == notes::Verdict::Durable || keep_run_state;
    Ok((r, takes))
}

/// The card for the canonical `dir` under `keep_run_state`, made at `at_ms`.
fn card_for(
    cfg: &crate::Config,
    dir: &Path,
    keep_run_state: bool,
    at_ms: u64,
) -> anyhow::Result<Card> {
    let w = walked(cfg, dir)?;
    let tag = format!("notes-{}", notes_dir::day(at_ms));
    let mut notes = Vec::with_capacity(w.notes.len());
    let mut lines = Vec::with_capacity(w.notes.len());
    for n in &w.notes {
        let (r, takes) = reading(n, &tag, keep_run_state)?;
        lines.push(format!(
            "- {}: {}, {}",
            n.rel,
            r.line(),
            if takes { "written" } else { "not written" }
        ));
        notes.push(CardNote {
            rel: n.rel.clone(),
            sha256: n.sha256(),
            takes,
        });
    }
    let taken = notes.iter().filter(|n| n.takes).count();
    let mut body = format!(
        "Import the agent notes of {} into your memory (tag {tag}). The durable-versus-run-state rule ({}) reads \
         each note:",
        dir.display(),
        notes::RULE_DOC
    );
    if lines.is_empty() {
        body.push_str("\n(no note)");
    }
    for l in lines {
        body.push('\n');
        body.push_str(&l);
    }
    body.push_str(&format!(
        "\nLeft out by the walk: {} too big, {} empty, {} unreadable, {} named like a secret.",
        w.too_big, w.empty, w.unreadable, w.secret_name
    ));
    if taken == 0 {
        body.push_str("\nNothing would be written: Approve writes nothing.");
    } else {
        body.push_str(&format!(
            "\nApprove writes exactly the {taken} marked written, once; a note changed since this card is skipped. \
             Decline writes nothing. `theseus import erase --tag {tag}` takes them back."
        ));
    }
    Ok(Card {
        dir: dir.display().to_string(),
        keep_run_state,
        tag,
        notes,
        body,
    })
}

/// The card's preview for the call `call`, made at `requested_at_ms`: the kept card when there is one, else every
/// note the walk takes with its reading (or why it cannot run), kept as the call's card before it is shown. A `post`
/// preview, so no surface cuts it.
pub fn preview(
    core: Option<&crate::rpc::Core>,
    input: &Value,
    call: &str,
    requested_at_ms: u64,
) -> Option<ConfirmPreview> {
    let core = core?;
    let i = parse(input).ok()?;
    let dir = theseus_tools::paths::canonical_best_effort(&dir_of(&i));
    let card = freeze(&core.store, call, || {
        card_for(&core.cfg, &dir, i.keep_run_state, requested_at_ms).unwrap_or_else(|e| Card {
            body: format!("{e:#}. Approve writes nothing."),
            ..Card::default()
        })
    })?;
    Some(ConfirmPreview {
        kind: ConfirmPreview::POST.into(),
        body: card.body,
    })
}

/// The card's plain words.
pub fn plain(input: &Value) -> String {
    parse(input).map_or_else(|_| "import agent notes into memory".into(), |i| summary(&i))
}

/// The approved call `call_id`, where it runs: the owner's press taken back, the wall asked again over the input
/// since the call, the card's write marked once, and exactly the card's notes written whose path and sha256 still
/// match. `approved` is false unless it ran on an Approve.
pub fn run(
    core: Option<Arc<crate::rpc::Core>>,
    tc: &TurnCtx<'_>,
    pressed: Option<Answerer>,
    input: &Value,
    (call_id, tool_use_id): (&str, &str),
    approved: bool,
) -> Result<(String, Value), String> {
    parse(input)?;
    if !approved {
        return Err(NOT_PRESSED.into());
    }
    if let Some(why) = crate::config_change::wall::refusal_since(tc, Some(tool_use_id)) {
        return Err(format!(
            "Refused: {}",
            crate::config_change::wall::words(why, TOOL, WHAT)
        ));
    }
    if let Some(why) = agents_input(tc) {
        return Err(format!("Refused: {why}"));
    }
    // The confirm refused an agent's process; this is the second look, at the act.
    let who = pressed.filter(|w| w.agent.is_none()).ok_or(NOT_PRESSED)?;
    let _action: Action = tc
        .kernel
        .action(call_id)
        .ok()
        .flatten()
        .filter(|a| a.tool == TOOL && a.session_id == tc.session_id)
        .ok_or(NOT_PRESSED)?;
    let core =
        core.ok_or("Refused: memory is not reachable from this runtime; nothing was written")?;
    let card = card_of(&core.store, call_id).ok_or(NO_CARD)?;
    if !card.notes.iter().any(|n| n.takes) {
        return Ok((
            "Nothing was written: the card listed no note to write.".into(),
            json!({"written": 0}),
        ));
    }
    if !first_run(&core.store, call_id) {
        return Err(RAN_ONCE.into());
    }
    write_card(&core, &card, &who, call_id)
        .map_err(|e| format!("Refused: {e:#}; nothing more was written"))
}

/// The card's notes written: the directory walked again, each note the card marked written taken when its path and
/// its sha256 are the card's, the rest named as skipped.
fn write_card(
    core: &Arc<crate::rpc::Core>,
    card: &Card,
    who: &Answerer,
    call_id: &str,
) -> anyhow::Result<(String, Value)> {
    let w = walked(&core.cfg, Path::new(&card.dir))?;
    let mut lines = Vec::new();
    let mut changed = Vec::new();
    for c in card.notes.iter().filter(|n| n.takes) {
        match w.notes.iter().find(|n| n.rel == c.rel) {
            Some(n) if n.sha256() == c.sha256 => lines.push(ImportLine {
                line: lines.len() as u64 + 1,
                text: notes_dir::episode(n, &card.tag).to_string(),
            }),
            _ => changed.push(c.rel.clone()),
        }
    }
    let p = ImportEpisodesParams {
        file: format!("{WIRE} {}", card.dir),
        lines,
        ..Default::default()
    };
    let gate = notes::Gate::open(card.keep_run_state);
    let cuts = core.tools.scrubber.cuts();
    let by = format!("{} (press:{call_id})", who.label);
    let b = super::write::import_batch_gated(
        &core.store,
        &p,
        &by,
        || core.outbox.stopping(),
        (&gate, &cuts),
    )?;
    let r = &b.result;
    let mut text = format!(
        "Written on the owner's press: {} note{} into memory (tag {}; `theseus import erase --tag {}` takes them back).",
        r.imported,
        if r.imported == 1 { "" } else { "s" },
        card.tag,
        card.tag
    );
    if r.skipped > 0 {
        text.push_str(&format!(" {} were in memory already.", r.skipped));
    }
    if !changed.is_empty() {
        text.push_str(&format!(
            " Skipped, changed or gone since the card: {}.",
            changed.join(", ")
        ));
    }
    if !r.rejected.is_empty() {
        text.push_str(&format!(" Refused at the write: {}.", r.rejected.len()));
    }
    if b.stopped {
        text.push_str(
            " The daemon stopped between two frames: call import_notes again for the rest.",
        );
    }
    Ok((
        text,
        json!({"written": r.imported, "skipped": r.skipped, "changed": changed, "tag": card.tag}),
    ))
}

impl crate::rpc::Core {
    /// `Err` when `who` may not approve `a`, an `import.notes` call's card (issue 127): the owner in person, as
    /// DEFCON's acknowledgement is. An agent's or a job's process, and a channel, are refused, and the card keeps
    /// waiting; a no is anyone's that the place rule lets answer at all. A yes in words is refused by
    /// `judge_typed_settings` ([`BY_PRESS`]).
    pub(crate) fn judge_notes_card(
        &self,
        who: &Answerer,
        a: &Action,
        approve: bool,
    ) -> anyhow::Result<()> {
        if !approve || a.tool != TOOL {
            return Ok(());
        }
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "writing agent notes into memory is the owner's own press",
            "agent notes are written",
        );
        let Err(why) = verdict else {
            return Ok(());
        };
        let r = crate::approval::Refusal {
            who: who.who(),
            via: who.via(),
            why,
        };
        self.refused(crate::rpc::Act::Answer { action: a, approve }, who, &r)?;
        Err(r.into())
    }
}

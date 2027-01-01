//! A night's last two steps: the top unmarked items start, each in a session
//! of its own under the reserved `"self"` principal, and the owner is told.
//! A started item whose execution has ended is closed first, so its cause can
//! be filed again if it still shows.

use anyhow::Result;
use serde_json::json;
use theseus_kernel::ExecState;
use theseus_protocol::tasks::{TaskEvidence, TaskState};
use theseus_protocol::SessionOpenParams;

use super::{gate, Gate, Night, Started, Work, PRINCIPAL};
use crate::fact::rsi_backlog::{BacklogStarted, Spoken};
use crate::rpc::Core;
use crate::rsi::mint::kind::Choice;
use crate::rsi::tree;
use theseus_protocol::rsi::SelfMode;

/// The evidence entry that names a started item's execution.
const EXECUTION: &str = "execution:";

/// How a minted item ended (`backlog_mint_settle`).
pub(crate) enum Settled {
    /// Every tier passed, for the spec of this digest.
    Passed(String),
    /// A tier failed, or the mint could not run: why.
    Failed(String),
    /// The model never called the tool: the motif is real, the tool's shape
    /// or description is wrong. The evidence goes back with the item.
    Back(String),
}

/// A fix item that did not start because its tree could not be opened (the
/// pipeline holds the next start and says why; theseus-qh2tt).
#[derive(Debug)]
pub(crate) struct NoTree(pub String);

impl std::fmt::Display for NoTree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NoTree {}

impl Core {
    /// The item's tree, open before its first turn (theseus-qh2tt): the one
    /// open already (a halted build's), else a new one, as
    /// `self.propose_change` opens it. Blocking: git and the disk.
    fn self_tree_open(&self, item: &str, now_ms: u64) -> Result<tree::Tree> {
        let repo = self.cfg.self_improve.repo.clone().ok_or_else(|| {
            anyhow::anyhow!("[self] repo is unset, so there is no tree to build in")
        })?;
        let place = self.tools.self_pr.place(&repo);
        match tree::find(&place, item) {
            Some(t) => Ok(t),
            None => tree::open(&place, item, now_ms),
        }
    }

    /// Close the started items whose executions ended: `done` when it
    /// completed, else `failed`.
    pub(super) fn backlog_sweep(&self, w: &mut Work) {
        let ended: Vec<(String, TaskState)> = w
            .tasks
            .values()
            .filter(|t| t.state == TaskState::InProgress)
            .filter_map(|t| {
                // The item's latest start: an earlier one is over, and ended (`pipeline::parked`).
                let id = t
                    .evidence
                    .iter()
                    .rev()
                    .find_map(|e| e.identity.strip_prefix(EXECUTION))?;
                let e = self.kernel.execution(id).ok().flatten()?;
                e.state.is_terminal().then(|| {
                    let state = match e.state {
                        ExecState::Complete => TaskState::Done,
                        _ => TaskState::Failed,
                    };
                    (t.id.clone(), state)
                })
            })
            .collect();
        for (id, state) in ended {
            if let Some(t) = w.tasks.get_mut(&id) {
                t.state = state;
                t.version += 1;
                t.updated_at_ms = w.now;
                t.evidence.push(TaskEvidence {
                    node: None,
                    identity: format!("ended:{}", state.as_str()),
                    note: Some("its session ended".into()),
                    by: "self-backlog".into(),
                    at_ms: w.now,
                });
                w.touch(&id);
            }
        }
    }

    /// Start one proposed item now, whatever its rank: the self pipeline's
    /// start (theseus-pw1q.16), under the backlog's lock as a night's is.
    /// None when it is not proposed (dropped, started, or held meanwhile).
    pub(crate) fn backlog_start_item(&self, id: &str) -> Result<Option<Started>> {
        let _one = self
            .rsi
            .backlog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut w = self.backlog_work()?;
        let mut night = Night::default();
        self.backlog_start(&mut w, 1, &mut night, Some(id))?;
        match night.held.pop() {
            Some((_, why)) => Err(NoTree(why).into()),
            None => Ok(night.started.pop()),
        }
    }

    /// Start up to `n` of the top unmarked items (or `only` that one), one
    /// frame each.
    pub(super) fn backlog_start(
        &self,
        w: &mut Work,
        n: usize,
        night: &mut Night,
        only: Option<&str>,
    ) -> Result<()> {
        // A pause starts nothing, the night's own start included (`rsi::pause`).
        if self.no_self_build().is_some() {
            return Ok(());
        }
        let mut top: Vec<(u32, String)> = w
            .tasks
            .values()
            .filter(|t| t.state == TaskState::Proposed)
            // Not before a minute after its note is written, by any start (issue 57).
            .filter(|t| !self.rsi.pipeline.chat_holds.held(t))
            .filter(|t| only.is_none_or(|o| o == t.id))
            // A pattern is minted by a later step, never started as a fix.
            .filter(|t| w.st.items.get(&t.id).is_some_and(|m| m.pattern.is_none()))
            .filter_map(|t| w.st.items.get(&t.id).map(|m| (m.rank, t.id.clone())))
            .filter(|(rank, _)| *rank > 0 || only.is_some())
            .collect();
        top.sort();
        for (rank, id) in top.into_iter().take(n) {
            if gate(&self.self_ctx()) != Gate::Allowed {
                break;
            }
            let Some(title) = w.tasks.get(&id).map(|t| t.title.clone()) else {
                continue;
            };
            // Its tree first, so the session works in it from its first turn.
            let tree = match self.self_tree_open(&id, w.now) {
                Ok(t) => t,
                Err(e) => {
                    let why = format!("the tree for {id} could not be opened: {e:#}");
                    tracing::warn!(item = %id, %why, "self backlog: not started");
                    night.held.push((id, why));
                    continue;
                }
            };
            // The builder's role rides in the frame that opens its session (`rsi::roles`): a builder reads at
            // the widest, and a self session with no role recorded does not.
            let builder = crate::rsi::roles::Role::Builder;
            let rec = self.open_session_with(
                SessionOpenParams {
                    label: Some(format!("self: {title}")),
                    dir: Some(tree.dir.to_string_lossy().into_owned()),
                    ..SessionOpenParams::default()
                },
                (
                    theseus_kernel::Authority {
                        principal: PRINCIPAL.into(),
                        ..Default::default()
                    },
                    None,
                ),
                &|rec| Ok(vec![builder.record(&rec.session_id)?]),
            )?;
            let session = rec.session_id.clone();
            let Some(t) = w.tasks.get_mut(&id) else {
                continue;
            };
            // Read before this start's own `session:` evidence is written.
            let moved = (super::brief::asked(t))
                .or_else(|| super::brief::red_on_merge(t))
                .or_else(|| super::brief::main_moved(t));
            let moved = moved.map(|m| format!("\n\n{m}"));
            t.session = Some(session.clone());
            t.state = TaskState::InProgress;
            t.version += 1;
            t.updated_at_ms = w.now;
            for identity in [
                format!("session:{session}"),
                format!("{EXECUTION}{}", rec.execution_id.unwrap_or_default()),
            ] {
                t.evidence.push(TaskEvidence {
                    node: None,
                    identity,
                    note: None,
                    by: "self-backlog".into(),
                    at_ms: w.now,
                });
            }
            let objective = format!(
                "{}\n\n{}\n\nYour tree is {} on branch {}; read and edit there, by absolute path.{}{}",
                super::brief::rules_now(&self.cfg, super::attempts::MAX_ATTEMPTS),
                t.objective,
                tree.dir.display(),
                tree.branch,
                moved.unwrap_or_default(),
                crate::rsi::evidence::briefing(&self.tools.self_pr.state, &id),
            );
            if let Some(m) = w.st.items.get_mut(&id) {
                m.rank = 0;
            }
            w.said.push(Spoken::Started(BacklogStarted {
                item: id.clone(),
                title: title.clone(),
                session: session.clone(),
                rank,
            }));
            w.touch(&id);
            self.backlog_write(w)?;
            night.started.push(Started {
                item: id,
                title,
                session_id: session,
                objective,
                mint: None,
            });
        }
        Ok(())
    }

    /// The mint start, beside the fix start with a cap of its own
    /// (`[self.mint] per_night`, so neither starves the other): the top pattern
    /// items that the kind rule lets be minted start in a `"self"` session, whose
    /// first turn is the writer's brief, made from the build half of the
    /// motif's occurrences alone. Nothing starts with `[self.mint] mine`
    /// off, the mode not `act`, or `rsi::gate` not allowing. A motif is minted
    /// at most once: one whose pending record exists is not started again.
    /// A skeleton that would need the network or a secret is not minted: its
    /// item waits for the owner's word (`waiting_human`, an `owner-card:` item, which the release of keel-marked
    /// items since issue 111 leaves waiting).
    pub(super) fn backlog_mint_start(&self, w: &mut Work, night: &mut Night) -> Result<()> {
        let mint = &self.cfg.self_improve.mint;
        if !mint.mine
            || mint.per_night == 0
            || self.cfg.self_improve.mode != SelfMode::Act
            || gate(&self.self_ctx()) != Gate::Allowed
        {
            return Ok(());
        }
        let mut top: Vec<(u32, String, String)> = w
            .tasks
            .values()
            .filter(|t| t.state == TaskState::Proposed)
            .filter_map(|t| {
                let m = w.st.items.get(&t.id)?;
                (m.pattern.is_some() && m.rank > 0).then(|| (m.rank, t.id.clone(), m.cause.clone()))
            })
            .collect();
        if top.is_empty() {
            return Ok(());
        }
        top.sort();
        let mined = match self.mine_run(w.now, false) {
            Ok(n) => n.mined,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "self mint: the motifs were not read");
                return Ok(());
            }
        };
        let mut started = 0u32;
        for (rank, id, cause) in top {
            if started >= mint.per_night || gate(&self.self_ctx()) != Gate::Allowed {
                break;
            }
            let Some(motif) = mined.motifs.iter().find(|m| m.cause_key() == cause) else {
                continue;
            };
            if self.mint_pending_exists(motif) {
                continue;
            }
            match self.mint_choice(motif) {
                Choice::NotAllowed(_) => {}
                Choice::OwnerCard { why } => Self::mint_owner_card(w, &id, why),
                Choice::Mint(kind) => {
                    match self.mint_open(w, (&id, rank), motif, kind) {
                        Ok(Some(s)) => {
                            night.started.push(s);
                            started += 1;
                        }
                        Ok(None) => {}
                        // A motif that cannot be prepared (its skeleton is no
                        // valid flow, its check half could not be written)
                        // fails its own item, saying why, and nothing else:
                        // the night's fix starts still run.
                        Err(e) => Self::mint_unprepared(w, &id, &format!("{e:#}")),
                    }
                }
            }
        }
        Ok(())
    }

    /// An item the owner decides: the tool would need the network or a secret.
    fn mint_owner_card(w: &mut Work, id: &str, why: &str) {
        let now = w.now;
        let Some(t) = w.tasks.get_mut(id) else {
            return;
        };
        t.state = TaskState::WaitingHuman;
        t.version += 1;
        t.updated_at_ms = now;
        t.evidence.push(TaskEvidence {
            node: None,
            identity: format!("owner-card:{why}"),
            note: Some(format!(
                "{why}: a minted tool never asks for either on its own"
            )),
            by: "self-mint".into(),
            at_ms: now,
        });
        w.touch(id);
    }

    /// An item whose mint could not be prepared: `failed`, with the reason.
    /// A later night does not try it again (the owner can reopen it).
    fn mint_unprepared(w: &mut Work, id: &str, why: &str) {
        tracing::warn!(item = %id, %why, "self mint: not started");
        let now = w.now;
        let Some(t) = w.tasks.get_mut(id) else {
            return;
        };
        t.state = TaskState::Failed;
        t.version += 1;
        t.updated_at_ms = now;
        t.evidence.push(TaskEvidence {
            node: None,
            identity: "mint:failed".into(),
            note: Some(format!("the mint could not be prepared: {why}")),
            by: "self-mint".into(),
            at_ms: now,
        });
        w.touch(id);
    }

    /// Start one minted item: its brief, its check half, and a `"self"`
    /// session of its own for the writer. None when the item is gone.
    fn mint_open(
        &self,
        w: &mut Work,
        (id, rank): (&str, u32),
        motif: &crate::rsi::mine::Motif,
        kind: crate::rsi::mint::kind::Kind,
    ) -> Result<Option<Started>> {
        let (pending, brief) = self.mint_prepare(id, motif, kind)?;
        let title = w.tasks.get(id).map(|t| t.title.clone()).unwrap_or_default();
        let rec = self.open_session_as(
            SessionOpenParams {
                label: Some(format!("self mint: {title}")),
                ..SessionOpenParams::default()
            },
            theseus_kernel::Authority {
                principal: PRINCIPAL.into(),
                ..Default::default()
            },
            None,
        )?;
        let session = rec.session_id.clone();
        let now = w.now;
        let Some(t) = w.tasks.get_mut(id) else {
            return Ok(None);
        };
        t.session = Some(session.clone());
        t.state = TaskState::InProgress;
        t.version += 1;
        t.updated_at_ms = now;
        t.objective.clone_from(&brief);
        for identity in [
            format!("session:{session}"),
            format!("{EXECUTION}{}", rec.execution_id.unwrap_or_default()),
            format!("mint:{}", pending.placeholder),
        ] {
            t.evidence.push(TaskEvidence {
                node: None,
                identity,
                note: None,
                by: "self-mint".into(),
                at_ms: now,
            });
        }
        if let Some(m) = w.st.items.get_mut(id) {
            m.rank = 0;
        }
        w.said.push(Spoken::Started(BacklogStarted {
            item: id.into(),
            title: title.clone(),
            session: session.clone(),
            rank,
        }));
        w.touch(id);
        self.backlog_write(w)?;
        Ok(Some(Started {
            item: id.into(),
            title,
            session_id: session,
            objective: brief,
            mint: Some(pending.placeholder),
        }))
    }

    /// A minted item's end: a pass closes it `done`, a failure `failed`, and a
    /// tool the model never called goes back to `proposed` with that evidence.
    /// Under the backlog's lock, as every change to it is.
    pub(crate) fn backlog_mint_settle(&self, item: &str, outcome: Settled) -> Result<()> {
        let _one = self
            .rsi
            .backlog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut w = self.backlog_work()?;
        let (state, identity, note) = match outcome {
            Settled::Passed(digest) => (
                TaskState::Done,
                format!("validated:{digest}"),
                "its open replays passed".to_string(),
            ),
            Settled::Failed(why) => (TaskState::Failed, "mint:failed".into(), why),
            Settled::Back(evidence) => (TaskState::Proposed, "mint:back".into(), evidence),
        };
        if let Some(t) = w.tasks.get_mut(item) {
            t.state = state;
            t.version += 1;
            t.updated_at_ms = w.now;
            t.evidence.push(TaskEvidence {
                node: None,
                identity,
                note: Some(note),
                by: "self-mint".into(),
                at_ms: w.now,
            });
            w.touch(item);
            self.backlog_write(&mut w)?;
        }
        Ok(())
    }

    /// One line to the owner's DM (the digest's path) when the night filed,
    /// started, trimmed or holds something for the owner. The builds the
    /// pipeline started since the last note are listed in it, in the night's
    /// own words, so they are told once and in one place.
    pub(super) fn backlog_tell(&self, w: &Work, night: &Night) {
        if !self.runner.place_rule.owner_dm_bound() {
            return;
        }
        let folded = self.folded_read();
        let mut said = night.clone();
        said.started.extend(folded.as_started(&night.started));
        said.started_more += folded.more as usize;
        said.ended.extend(folded.as_ended());
        if said.said_nothing() {
            return;
        }
        let text = night_text(&said, |id| Item {
            title: w.tasks.get(id).map_or_else(
                || {
                    folded
                        .started
                        .iter()
                        .find(|p| p.item == id)
                        .map_or_else(|| id.to_string(), |p| p.title.clone())
                },
                |t| t.title.clone(),
            ),
            count: w.st.items.get(id).map_or(0, |m| m.count),
            since_ms: w.tasks.get(id).map_or(0, |t| t.created_at_ms),
        });
        if self.stage_self_digest(&text) {
            self.folded_told(&folded);
        }
    }

    /// One `self_digest` post to the owner's DM; a failure is logged, never
    /// raised (the night's and the pipeline's tick's lines share it). Whether
    /// the post was written.
    pub(crate) fn stage_self_digest(&self, text: &str) -> bool {
        if !self.runner.place_rule.owner_dm_bound() {
            return false;
        }
        let written = (|| -> Result<()> {
            let (a, frame) = self
                .outbox
                .stage_to_operator(None, json!({"kind": "self_digest", "text": text}))?;
            self.store.append(&frame)?;
            self.outbox.posted(&a);
            Ok(())
        })();
        if let Err(e) = &written {
            tracing::warn!(error = %format!("{e:#}"), "self backlog: the owner's note was not written");
        }
        written.is_ok()
    }

    /// A pipeline tick that started builds says nothing at once: they are
    /// recorded, `(item, title)` in order, and the next note that goes out
    /// (the night's, or the morning's) lists them with the rest. Five ticks
    /// in two and a half hours were five "1 started" lines, each the same
    /// note about a different pack (the owner, 2026-11-09). A note that waits
    /// for the owner's word (an `Action`) is the night's, and posts at once.
    pub(crate) fn pipeline_tell(&self, started: &[(String, String)]) {
        self.folded_add(started);
    }
}

impl Night {
    /// Whether the night did nothing the owner is told of.
    pub(crate) fn said_nothing(&self) -> bool {
        self.filed.is_empty()
            && self.started.is_empty()
            && self.started_more == 0
            && self.ended.is_empty()
            && self.trimmed.is_empty()
            && self.retired.is_empty()
            && self.kept_out == 0
            // A failed source is news even on a night with nothing else to
            // say: silence would make a missing source look like no work
            // (theseus-dl4pu).
            && self.issues_failed.is_none()
    }
}

/// One item of a night's note: its title, how often its cause showed, and
/// since when.
pub(crate) struct Item {
    pub title: String,
    pub count: u64,
    pub since_ms: u64,
}

/// The night's note to the owner (theseus-x8b9k): what was filed, started or
/// dropped, each in a line of plain words, then the commands.
/// The night's counts, as its note's title says them: each kind it did, or what it kept out when it did
/// nothing else.
fn counts_of(night: &Night) -> Vec<String> {
    let mut counts = vec![];
    for (n, what) in [
        (night.filed.len(), "new"),
        (night.started.len() + night.started_more, "started"),
        (night.ended.len(), "ended"),
        (night.trimmed.len(), "dropped"),
        (night.retired.len(), "retired"),
        (night.cleared.len(), "closed"),
    ] {
        if n > 0 {
            counts.push(format!("{n} {what}"));
        }
    }
    if counts.is_empty() && night.kept_out > 0 {
        counts.push(format!("{} kept out", night.kept_out));
    }
    counts
}

pub(crate) fn night_text(night: &Night, item: impl Fn(&str) -> Item) -> String {
    use crate::owner_note::{note, Kind};
    let line = |id: &str| {
        let i = item(id);
        let seen = match i.count {
            0 => String::new(),
            1 => format!(": seen once on {}", crate::owner_note::day(i.since_ms)),
            n => format!(
                ": seen {n} times since {}",
                crate::owner_note::day(i.since_ms)
            ),
        };
        format!("{}{seen} (item {id})", i.title)
    };
    let mut body = String::new();
    for s in &night.started {
        body.push_str(&format!("- started work on: {}\n", line(&s.item)));
    }
    if night.started_more > 0 {
        body.push_str(&format!("- and {} more started\n", night.started_more));
    }
    // How the builds ended, beside what started (theseus-1eemp): a note that
    // says only that work started is the whole trace a red build leaves.
    for e in &night.ended {
        body.push_str(&format!("- {} (item {})\n", e.line(), e.item));
    }
    for id in night.filed.iter().take(10) {
        // A keel mark holds nothing (issue 111): it says what the publish card will name.
        let marked = night.waiting.contains(id);
        body.push_str(&format!(
            "- new{}: {}\n",
            if marked {
                " (you are asked before it goes in)"
            } else {
                ""
            },
            line(id)
        ));
    }
    if night.filed.len() > 10 {
        body.push_str(&format!("- and {} more new\n", night.filed.len() - 10));
    }
    for id in &night.trimmed {
        body.push_str(&format!("- dropped for size: {}\n", line(id)));
    }
    for (ids, said) in [
        (&night.retired, "retired, seen once and not again"),
        (
            &night.cleared,
            "closed, its red is gone (main's whole suite ran it at a join)",
        ),
    ] {
        for id in ids {
            body.push_str(&format!("- {said}: {}\n", line(id)));
        }
    }
    if night.kept_out > 0 {
        body.push_str(&format!(
            "- {} kept out: you dropped them, or their build never ran (`theseus self backlog --all` lists them, `theseus self retry <item>` puts one back)\n",
            night.kept_out
        ));
    }
    // A source that failed is said, because a source that fails must not look
    // like a source that is empty (theseus-dl4pu): a backlog quietly missing
    // the repository's issues looks exactly like a backlog with none.
    if let Some(why) = &night.issues_failed {
        body.push_str(&format!(
            "- the repository's open issues were NOT read tonight, so any work only they hold is missing from this list: {why}\n"
        ));
    }
    body.push_str("-# Details: `theseus self backlog` lists them, `theseus self move <item> <rank>` and `theseus self drop <item>` change it");
    let counts = counts_of(night);
    // Nothing on the backlog waits for the owner's word (issue 111): his word is the publish card.
    let (kind, title) = (
        Kind::Fyi,
        format!(
            "What Theseus means to improve in itself: {}",
            counts.join(", ")
        ),
    );
    note(
        kind,
        &title,
        "From last night's look at what failed and what was slow.",
        &body,
    )
}

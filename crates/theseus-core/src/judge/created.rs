//! Classifications created at run time (issue 118, line Create; `docs/design/judge-rubrics.md`, section 5).
//!
//! - **A record of the creation.** A `rubric.created` ledger row, scoped [`SCOPE`] and keyed `rc_<classification>`,
//!   names the new classification and the stage it is asked at. Its versions are `rubric.version` records in its own
//!   scope (`rubric:<classification>`), source [`CREATED`], as every other rubric's are; a removal is a `rubric.live`
//!   row whose mode is `retired`. Nothing is updated or deleted.
//! - **Asked and recorded, nothing more.** A created classification is asked in shadow at its stage, its newest
//!   version, beside the packs that point already asks, and its judgments are recorded as every judgment is. No code
//!   reads its answers: acting on them takes code written for it, so it cannot be placed in a canary or live.
//! - **Where it can be asked** is [`ASKED_AT`]: every point the build asks a classification at, on the state that point
//!   already builds (issue 118, bundle 246: every lifecycle stage). The inbound batch asks one beside its packs
//!   ([`super::JudgeService::created_inbound`]); every other point hands the input it built for its own classification
//!   to [`super::JudgeService::created_beside`], which asks each created classification of the same point and state in
//!   shadow, in a task of its own, and records it. The point's own call never waits on them.
//! - **Read with the ladder** (`JudgeService::read_ladder`), after serving, then kept, and read again as the tool
//!   writes. A point never reads the store (theseus-289c): until the warm read none is asked.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use anyhow::Result;
use serde_json::json;
use theseus_judge::builders::Input;
use theseus_judge::pack::{Builder, Pack, Point};
use theseus_judge::price::Micros;
use theseus_judge::Mode;
use theseus_judge::{DecisionPoint, Judge, Outcome, Urgency};

use crate::config::PackMode;
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord};

use super::rubrics::{self, Rubric};
use crate::ledger::LedgerRow;
use crate::store::Store;

/// The scope of the creations' rows.
pub const SCOPE: &str = "rubric.created";
/// The source of a created classification's versions.
pub const CREATED: &str = "created";

/// Where a created classification can be asked: each point the build asks a classification at, and the state (the
/// builder) that point builds, so a created one sees what the build's own classification there sees. Its stage is
/// `Point::stage`. A text naming any other point or state is refused, saying which it can name.
pub const ASKED_AT: &[(Point, Builder)] = &[
    // after_user_message: the inbound batch's shared input, in each of its slices; the focus and the families asks.
    (Point::Inbound, Builder::Inbound),
    (Point::Inbound, Builder::Route),
    (Point::Inbound, Builder::Effort),
    (Point::Inbound, Builder::Work),
    (Point::Inbound, Builder::Focus),
    (Point::Inbound, Builder::Families),
    // before_tool_call: the gate's security read, the said-allow, the call kind, the task words, the undo.
    (Point::Gate, Builder::Security2),
    (Point::Gate, Builder::AllowSaid),
    (Point::Gate, Builder::CallKind),
    (Point::Gate, Builder::TaskWords),
    (Point::Gate, Builder::Undo),
    // after_exchange: a new task and the open projects.
    (Point::ExchangeEnd, Builder::Filing),
    // after_tool_call: an item that entered a session.
    (Point::Item, Builder::Content),
    // after_model_answer: a turn's stop.
    (Point::LoopEnd, Builder::Loop),
    (Point::LoopEnd, Builder::Stuck),
    // after_exchange: the categories, the people, the people seen.
    (Point::ExchangeEnd, Builder::Categorize),
    (Point::ExchangeEnd, Builder::People),
    (Point::ExchangeEnd, Builder::PeopleSeen),
    // at_recall: recall's notes.
    (Point::Recall, Builder::Rerank),
    // background: the ontology's consolidation questions, and a replay's comparison.
    (Point::Consolidation, Builder::SameThing),
    (Point::Consolidation, Builder::TwoThings),
    (Point::Consolidation, Builder::SameKind),
    (Point::Consolidation, Builder::NameIt),
    // Whether the root mended a fault already, before a self build (issue 160).
    (Point::Consolidation, Builder::Rerank),
    (Point::Replay, Builder::Compare),
    // watch: a voice call's transcript, a delayed piece of work, DEFCON.
    (Point::Voice, Builder::Heard),
    (Point::Delay, Builder::Delay),
    (Point::Defcon, Builder::Defcon),
];

/// Whether a created classification may be asked at `point` on `builder`'s state.
pub fn can_ask(point: Point, builder: Builder) -> bool {
    ASKED_AT.iter().any(|(p, b)| *p == point && *b == builder)
}

/// The stages a created classification can be asked at, in the loop's order.
pub fn stages() -> Vec<&'static str> {
    theseus_judge::pack::STAGES
        .into_iter()
        .filter(|s| ASKED_AT.iter().any(|(p, _)| p.stage() == *s))
        .collect()
}

/// What a stage offers, as `create` says it: each point and state a created classification there may name.
pub fn offered(stage: &str) -> Vec<String> {
    ASKED_AT
        .iter()
        .filter(|(p, _)| p.stage() == stage)
        .map(|(p, b)| {
            format!(
                "point = {} with state = {}",
                serde_json::json!(p),
                serde_json::json!(b)
            )
        })
        .collect()
}

/// A creation's row key.
pub fn key(classification: &str) -> String {
    format!("rc_{classification}")
}

/// One created classification, read back.
#[derive(Debug, Clone, PartialEq)]
pub struct Creation {
    pub classification: String,
    pub stage: String,
    pub at_ms: u64,
}

/// Every created classification, oldest first.
pub fn read(store: &Store) -> Result<Vec<Creation>> {
    let mut out = Vec::new();
    for r in store.scope_after(SCOPE, 0)? {
        let Ok(row) = r.decode::<LedgerRow>() else {
            continue;
        };
        if !row.is_kind(LedgerKind::RubricCreated.as_str()) {
            continue;
        }
        let d = &row.data;
        if let (Some(c), Some(s)) = (d["classification"].as_str(), d["stage"].as_str()) {
            out.push(Creation {
                classification: c.to_string(),
                stage: s.to_string(),
                at_ms: row.at_unix_ms,
            });
        }
    }
    Ok(out)
}

/// A creation's record, for the frame that writes its first version beside it.
pub fn record(classification: &str, stage: &str) -> Result<NewRecord> {
    Ok(NewRecord::json(
        kinds::LEDGER,
        Some(&key(classification)),
        &LedgerRow::new(
            LedgerKind::RubricCreated,
            None,
            None,
            json!({"classification": classification, "stage": stage}),
        ),
    )?
    .scoped(SCOPE))
}

/// Whether the newest live row of `stored` retires it.
pub fn retired(stored: &rubrics::Stored) -> bool {
    stored.newest_live().is_some_and(|l| l.mode == "retired")
}

/// The version each created classification asks now: its newest record, unless removed. Oldest creation first.
pub fn asked(store: &Store) -> Result<Vec<(Rubric, Arc<Pack>)>> {
    let mut out = Vec::new();
    for c in read(store)? {
        let stored = rubrics::read(store, &c.classification)?;
        if retired(&stored) {
            continue;
        }
        let Some(r) = stored.rubrics.iter().rev().find(|r| r.source == CREATED) else {
            continue;
        };
        match r.pack() {
            Some(p) => out.push((r.clone(), Arc::new(p))),
            None => {
                tracing::warn!(rubric = %r.id, "judge: a created classification's version does not load; it is not asked")
            }
        }
    }
    Ok(out)
}

/// The created versions a point asks, kept after the warm read.
#[derive(Default)]
pub struct Asked {
    loaded: Mutex<Option<Vec<Arc<Pack>>>>,
}

impl Asked {
    /// Read them from the store now (the warm read's, and again after the tool writes).
    pub fn read(&self, store: &Store) {
        let read = match asked(store) {
            Ok(v) => v.into_iter().map(|(_, p)| p).collect(),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge: the created classifications cannot be read; none is asked");
                Vec::new()
            }
        };
        *self.loaded.lock().unwrap_or_else(PoisonError::into_inner) = Some(read);
    }

    /// The versions asked at `point`, from what is loaded: none before the warm read.
    pub fn at(&self, point: Point) -> Vec<Arc<Pack>> {
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|v| v.iter().filter(|p| p.point == point).cloned().collect())
            .unwrap_or_default()
    }

    /// A loaded version by name.
    pub fn get(&self, name: &str) -> Option<Arc<Pack>> {
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()?
            .iter()
            .find(|p| p.name() == name)
            .cloned()
    }

    /// Whether `name` is a created classification's version asked now.
    pub fn is_created(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

impl super::JudgeService {
    /// The created classifications asked beside `asked` (issue 118): each whose point and state are `asked`'s, on the
    /// same `input`, in shadow, under the config's ceiling for its name and its own sample (keyed by `key`), and
    /// recorded. Spawned, so the point's own call never waits on them, and nothing reads their answers. Nothing with
    /// the judge off, before the warm read, or outside a runtime.
    pub(crate) fn created_beside(&self, asked: &Pack, input: &Input, session: &str, key: &str) {
        if !self.cfg.enabled {
            return;
        }
        let packs: Vec<Arc<Pack>> = self
            .created()
            .at(asked.point)
            .into_iter()
            .filter(|p| p.builder == asked.builder)
            .filter(|p| self.cfg.mode_of(&p.name(), PackMode::Shadow) != PackMode::Off)
            .filter(|p| super::sampled(key, self.cfg.sample_of(&p.name(), p.sample)))
            .collect();
        if packs.is_empty() {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let me = self.me.clone();
        let input = input.clone();
        let session = session.to_string();
        rt.spawn(async move {
            for pack in packs {
                ask_created(me.clone(), pack, input.clone(), session.clone()).await;
            }
        });
    }

    /// The blocking half of one created classification's ask: the state, its blob, the ask in shadow and the
    /// reservation on the shadow budget. `None`: nothing to send (the state does not build, the client is not built,
    /// the budget is spent).
    fn prepare_created(
        &self,
        pack: Arc<Pack>,
        input: &Input,
        session: &str,
        today: &str,
    ) -> Option<(Arc<super::Built>, theseus_judge::judge::Ask, Micros)> {
        let state = theseus_judge::prepare(&pack, input, &self.scrub()).ok()?;
        let blob = theseus_store::blocking(|| self.store.blobs().put(state.state.json.as_bytes()))
            .map_err(|e| tracing::warn!(error = %e, "judge: a created classification's state blob was not written"))
            .ok()?;
        let built = self.built().ok()?;
        let mut context = json!({
            "session": session, "purpose": "created", "baseline": "none", "decision": "none",
            "blob": blob, "on_path_ms": 0, "point": pack.point, "stage": pack.point.stage(),
        });
        let _ = self.ask_mode(&pack.name(), &mut context);
        let mut ask = theseus_judge::judge::Ask::new(pack, &state, Mode::Shadow, context);
        ask.id = Some(theseus_judge::judge::new_id());
        let need = built
            .judge
            .inner()
            .reserve_micros(std::slice::from_ref(&ask))
            .unwrap_or(0);
        if !self.reserve(today, need, super::spend::Class::of(Mode::Shadow)) {
            return None;
        }
        Some((built, ask, need))
    }
}

/// One created classification asked and recorded, in its own task; the service held only around the blocking half.
async fn ask_created(
    me: Weak<super::JudgeService>,
    pack: Arc<Pack>,
    input: Input,
    session: String,
) {
    let today = super::spend::local_day(theseus_protocol::now_unix_ms());
    let Some(svc) = me.upgrade() else { return };
    let day = today.clone();
    let prepared =
        tokio::task::spawn_blocking(move || svc.prepare_created(pack, &input, &session, &day))
            .await
            .ok()
            .flatten();
    let Some((built, ask, need)) = prepared else {
        return;
    };
    let judgments = built
        .judge
        .judge(DecisionPoint {
            asks: vec![ask],
            urgency: Urgency::Shadow,
        })
        .await;
    let Some(svc) = me.upgrade() else { return };
    if judgments.is_empty() {
        svc.budget.settle(&today, need, 0, false, false);
    }
    for j in &judgments {
        let (called, failed, unknown) = match &j.outcome {
            Outcome::Answered => (true, false, false),
            Outcome::Failed { usage_unknown, .. } => (true, true, *usage_unknown),
            Outcome::Skipped { .. } => (false, false, false),
        };
        let spent = j.cost_micros.unwrap_or(if unknown { need } else { 0 });
        svc.budget.settle(&today, need, spent, called, failed);
    }
}

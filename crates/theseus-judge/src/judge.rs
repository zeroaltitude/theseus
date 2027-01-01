//! The `Judge` trait (spec §3.7), its one implementation over the Jev client,
//! and the `Recording` decorator that hands every judgment to a
//! [`JudgmentSink`], the spec's "every call recorded".
//!
//! A decision point asks some packs about their states. The judge prices
//! them, batches the ones that share a
//! state, checks the breaker, sends the batches concurrently, and returns one
//! [`Judgment`] per ask, in the asks' order, whatever happened: answered,
//! skipped (shed, the breaker open, no key), or failed with a
//! classified error. Each answer carries its band. A judgment whose answer
//! came from another version of Jev than was asked is marked `model_drift` and is
//! never acted on: calibration does not transfer between models.
//!
//! What the core adds at the wire-in (23a) rides in `context`, opaque here:
//! session, execution, turn, loop, the arm, the baseline's decision, the
//! workload class.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::band::{band, confidence_band, Band, Banded, Thresholds};
use crate::batch::{self, Batch, Part};
use crate::breaker::{self, Breaker, BreakerConfig, Status, Transition};
use crate::builders::Prepared;
use crate::client::{Answer, CallError, JevClient, JevError, Timing, Urgency, Usage};
use crate::pack::{Asked, Pack, Point};
use crate::price::{JevPrice, Micros, JEV_MODEL};
use crate::state::BuiltState;

/// The pack's mode when the judgment was taken (the core's ladder decides).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Asked by a run that measures a version (a replay, a backfill, a probe), never by a turn: no turn reads it.
    /// Rows from before issue 176 say `shadow`, of a judgment that was asked beside a turn and decided nothing.
    #[serde(alias = "shadow")]
    Measured,
    /// It decides in its canary's share of the sessions.
    Canary,
    Live,
}

/// One pack asked about one state.
#[derive(Debug, Clone)]
pub struct Ask {
    pub pack: Arc<Pack>,
    pub state: Arc<BuiltState>,
    pub asked: Vec<Asked>,
    /// The images the state refers to, sent beside it.
    pub assets: Arc<Vec<crate::client::Asset>>,
    pub mode: Mode,
    /// The core's own fields, echoed into the judgment untouched.
    pub context: Value,
    /// The judgment's id, when the core minted it at its dispatch (23b: the
    /// turn's trace marks it before the call); `None`, minted here.
    pub id: Option<String>,
}

/// A new judgment's id: `jdg_<uuid v7>`.
pub fn new_id() -> String {
    format!("jdg_{}", uuid::Uuid::now_v7().simple())
}

impl Ask {
    pub fn new(pack: Arc<Pack>, prepared: &Prepared, mode: Mode, context: Value) -> Self {
        let asked = pack.ask(&prepared.dynamic);
        Self {
            pack,
            state: prepared.state.clone(),
            asked,
            assets: Arc::new(prepared.dynamic.assets.clone()),
            mode,
            context,
            id: None,
        }
    }
}

/// Everything asked at one decision point, and how urgently.
#[derive(Debug, Clone)]
pub struct DecisionPoint {
    pub asks: Vec<Ask>,
    pub urgency: Urgency,
}

/// Why a judgment never reached Jev.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    /// Every in-flight permit was taken, and nobody waits for the answer.
    Shed,
    /// The breaker is open: nothing is sent.
    CircuitOpen,
    /// The version of Jev had no price. Rows from before issue 179 only: the version and its price stand together
    /// now ([`crate::price`]).
    Unpriced,
    /// The key has not settled.
    NoKey,
    /// The state left the pack nothing to ask (an `only_when` source empty).
    NoQuestions,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Answered,
    Skipped {
        reason: Skip,
    },
    Failed {
        error: JevError,
        class: String,
        transient: bool,
        usage_unknown: bool,
    },
}

impl Outcome {
    fn failed(error: JevError) -> Self {
        Outcome::Failed {
            class: error.class().to_string(),
            transient: error.is_transient(),
            usage_unknown: error.usage_unknown(),
            error,
        }
    }
}

/// What the record keeps of a state; its JSON goes to a blob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateRecord {
    pub sha256: String,
    pub bytes: usize,
    pub tokens: u64,
    pub cap_tokens: u64,
    pub builder: String,
    pub builder_version: u32,
    pub truncated: Vec<String>,
    pub dropped: Vec<String>,
}

impl From<&BuiltState> for StateRecord {
    fn from(s: &BuiltState) -> Self {
        Self {
            sha256: s.sha256.clone(),
            bytes: s.bytes,
            tokens: s.tokens,
            cap_tokens: s.cap_tokens,
            builder: s.builder.clone(),
            builder_version: s.builder_version,
            truncated: s.truncated.clone(),
            dropped: s.dropped.clone(),
        }
    }
}

/// One answer, with its band and the default its question declared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnswerRecord {
    pub question: String,
    /// The definition it came from (differs for a per-item Noul).
    pub def: String,
    pub about: Option<String>,
    pub answer: Answer,
    pub band: Banded,
    /// The question's declared `no_match`, copied from the pack that was
    /// asked. [`AnswerRecord::ran`] is the only thing that reads it, and it is
    /// here so that no caller has to find the pack again: a pack loaded from a
    /// file or learned by the loop carries its default as the embedded ones do.
    /// A record written before theseus-ig13o has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_match: Option<String>,
}

impl AnswerRecord {
    /// What this answer actually runs: the option Jev chose when its band
    /// reached the question's `confirm` bar, else the question's own declared
    /// `no_match`.
    ///
    /// **This is the one place a declared default is read.** Before
    /// theseus-ig13o nothing on the live path read one: `effort.v1`'s was
    /// honoured by a constant hand-copied into Rust, `route.v10`'s `model`
    /// default was ignored outright, and the replay graded under-bar answers
    /// by a second reading of the pack. A default that is only decoration
    /// makes the claim that Jev's behaviour comes from one reviewable table
    /// false wherever a pack falls through.
    ///
    /// `None` for a Noul or a Score (neither declares a default), and for a
    /// Choice under its bar whose question declares none - which
    /// `every_choice_question_declares_a_no_match` holds cannot happen in a
    /// pack we ship.
    pub fn ran(&self) -> Option<&str> {
        let Answer::Choice { choice, .. } = &self.answer else {
            return None;
        };
        match self.band.band == crate::band::Band::Escalate {
            true => self.no_match.as_deref(),
            false => Some(choice.as_str()),
        }
    }
}

/// The call a judgment rode in, shared with the other judgments of a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallRecord {
    pub id: String,
    pub packs: usize,
    pub questions: usize,
    /// Jev refused an image and the call went again without them
    /// (theseus-und4g): the answers are the text's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub images_dropped: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Judgment {
    /// `jdg_<uuid v7>`, the ledger row's key.
    pub id: String,
    /// `loop.v1`.
    pub pack: String,
    pub version: u32,
    pub pack_sha256: String,
    pub point: Point,
    pub mode: Mode,
    /// The version of Jev asked, and the one that answered.
    pub model: String,
    pub answered_by: Option<String>,
    pub model_drift: bool,
    pub state: StateRecord,
    pub questions: usize,
    pub answers: Vec<AnswerRecord>,
    pub call: Option<CallRecord>,
    pub timing: Timing,
    /// This judgment's share of the call's usage and cost (by question
    /// count), or none when it never ran or its usage is unknown.
    pub usage: Option<Usage>,
    pub cost_micros: Option<Micros>,
    /// This judgment's share of the call's reservation (none when nothing was to be sent).
    pub reserve_micros: Option<Micros>,
    pub outcome: Outcome,
    /// A breaker change this call caused (`judge.circuit`).
    pub circuit: Option<Transition>,
    pub rate_limit: BTreeMap<String, String>,
    pub context: Value,
}

impl Judgment {
    fn pending(ask: &Ask, model: &str) -> Self {
        Self {
            id: ask.id.clone().unwrap_or_else(new_id),
            pack: ask.pack.name(),
            version: ask.pack.version,
            pack_sha256: ask.pack.sha256.clone(),
            point: ask.pack.point,
            mode: ask.mode,
            model: model.to_string(),
            answered_by: None,
            model_drift: false,
            state: StateRecord::from(ask.state.as_ref()),
            questions: ask.asked.len(),
            answers: Vec::new(),
            call: None,
            timing: Timing::default(),
            usage: None,
            cost_micros: None,
            reserve_micros: None,
            outcome: Outcome::Skipped {
                reason: Skip::NoQuestions,
            },
            circuit: None,
            rate_limit: BTreeMap::new(),
            context: ask.context.clone(),
        }
    }

    /// Answered by the version that was asked: the only kind the core may act on.
    pub fn actionable(&self) -> bool {
        self.outcome == Outcome::Answered && !self.model_drift
    }

    pub fn answer(&self, question: &str) -> Option<&AnswerRecord> {
        self.answers.iter().find(|a| a.question == question)
    }
}

/// Every judgment goes here (the core's sink writes ledger rows and state
/// blobs in batched frames, from its own task; it must not block).
pub trait JudgmentSink: Send + Sync {
    fn record(&self, judgment: &Judgment);
}

/// Keeps judgments in memory (tests, and the probe).
#[derive(Debug, Default)]
pub struct MemorySink(Mutex<Vec<Judgment>>);

impl MemorySink {
    pub fn judgments(&self) -> Vec<Judgment> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl JudgmentSink for MemorySink {
    fn record(&self, judgment: &Judgment) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(judgment.clone());
    }
}

impl<S: JudgmentSink + ?Sized> JudgmentSink for Arc<S> {
    fn record(&self, judgment: &Judgment) {
        (**self).record(judgment);
    }
}

pub trait Judge: Send + Sync {
    /// One judgment per ask, in the asks' order. Never fails as a whole.
    fn judge(&self, point: DecisionPoint) -> BoxFuture<'_, Vec<Judgment>>;
}

/// Records every judgment its inner judge returns.
pub struct Recording<J, S> {
    inner: J,
    sink: S,
}

impl<J, S> Recording<J, S> {
    pub fn new(inner: J, sink: S) -> Self {
        Self { inner, sink }
    }

    pub fn inner(&self) -> &J {
        &self.inner
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }
}

impl<J: Judge, S: JudgmentSink> Judge for Recording<J, S> {
    fn judge(&self, point: DecisionPoint) -> BoxFuture<'_, Vec<Judgment>> {
        Box::pin(async move {
            let judgments = self.inner.judge(point).await;
            for j in &judgments {
                self.sink.record(j);
            }
            judgments
        })
    }
}

/// The judge over TypeSafe Jev.
pub struct JevJudge {
    client: JevClient,
    /// The version asked ([`JEV_MODEL`]; a probe may measure another).
    model: String,
    price: JevPrice,
    /// Jev's last word on `model` was that it is unknown: its maker has taken it away.
    gone: AtomicBool,
    /// The shared breaker: every pack's but those with one of their own.
    breaker: Mutex<Breaker>,
    /// Breakers of their own (32d: `rerank`), each with the packs it
    /// serves. Their outcomes move only them; the client, its in-flight
    /// permits and its shed count, stays shared.
    own: Vec<OwnBreaker>,
}

struct OwnBreaker {
    name: String,
    packs: Vec<String>,
    breaker: Mutex<Breaker>,
}

/// A pack's id: what stands before its version in its name (`recall_cross`
/// of `recall_cross.v1`). A pack's name is its id, `.v`, and its version
/// (`Pack::name`), and a pack's id is a snake id: `Pack::parse` refuses any
/// other (`pack::snake_id`: a lower-case letter first, then lower-case
/// letters, digits and `_`), and every version, compiled or learned, loads
/// through it. So an id holds no dot and the first one in a name ends it; a
/// string with no dot is an id already. (Not `pack::safe_id`, which does
/// allow a dot: it vets a question's option ids and keys, never a pack's id,
/// so its looser rule does not reach here.)
fn pack_id(pack: &str) -> &str {
    pack.split('.').next().unwrap_or(pack)
}

impl JevJudge {
    pub fn new(client: JevClient, breaker: BreakerConfig) -> Self {
        Self {
            client,
            model: JEV_MODEL.to_string(),
            price: JevPrice::jev(),
            gone: AtomicBool::new(false),
            breaker: Mutex::new(Breaker::new(breaker)),
            own: Vec::new(),
        }
    }

    /// The same judge over another version of Jev: a probe's, to measure the next one before [`JEV_MODEL`] moves.
    pub fn over(mut self, model: &str) -> Self {
        self.model = model.to_string();
        self
    }

    /// The version asked, when Jev last said it no longer knows it; an answer since takes that back.
    pub fn gone(&self) -> Option<&str> {
        self.gone
            .load(Ordering::Relaxed)
            .then_some(self.model.as_str())
    }

    /// A breaker of its own, `name`, for `packs` (by name, `rerank.v1`):
    /// their failures and timeouts move it alone, and the shared one's
    /// don't stop them. A pack is matched by its **id**, so the whole
    /// lineage a name belongs to answers here, learned versions included
    /// (theseus-zbttu).
    pub fn with_breaker(mut self, name: &str, packs: &[&str], config: BreakerConfig) -> Self {
        self.own.push(OwnBreaker {
            name: name.to_string(),
            packs: packs.iter().map(|p| p.to_string()).collect(),
            breaker: Mutex::new(Breaker::new(config)),
        });
        self
    }

    pub fn client(&self) -> &JevClient {
        &self.client
    }

    /// The shared breaker's status (route.v1 reads it).
    pub fn breaker_status(&self) -> Status {
        self.breaker().status(Instant::now())
    }

    /// The name of the breaker `pack` answers to, when it has one of its
    /// own; `None`, the shared one.
    pub fn breaker_of(&self, pack: &str) -> Option<&str> {
        self.own_of(pack).map(|o| o.name.as_str())
    }

    /// Each breaker of its own, by name, with its status.
    pub fn own_breakers(&self) -> Vec<(String, Status)> {
        let now = Instant::now();
        self.own
            .iter()
            .map(|o| (o.name.clone(), lock(&o.breaker).status(now)))
            .collect()
    }

    /// The breaker `pack` answers to, matched by pack **id**, not by the
    /// whole versioned name (theseus-zbttu): the learning loop writes new
    /// versions of a root at run time (`recall_cross.v101` of
    /// `recall_cross.v1`), and on an exact-name match every one of them
    /// fell through to the shared breaker, where one slow lineage could
    /// open the breaker of every other pack at once and no `breaker_of`
    /// could name it.
    fn own_of(&self, pack: &str) -> Option<&OwnBreaker> {
        let id = pack_id(pack);
        self.own
            .iter()
            .find(|o| o.packs.iter().any(|p| pack_id(p) == id))
    }

    fn breaker(&self) -> std::sync::MutexGuard<'_, Breaker> {
        lock(&self.breaker)
    }

    /// The breaker a batch answers to: its first pack's (a batch's packs
    /// share a state, and a pack with a breaker of its own has a state of
    /// its own).
    fn breaker_for(&self, b: &Batch) -> std::sync::MutexGuard<'_, Breaker> {
        let own = b.parts.first().and_then(|p| self.own_of(&p.pack.name()));
        match own {
            Some(o) => lock(&o.breaker),
            None => self.breaker(),
        }
    }

    /// What the asks would reserve, batched as they would go out. The core's live spend reserves this up front.
    pub fn reserve_micros(&self, asks: &[Ask]) -> Micros {
        let parts: Vec<Part> = asks
            .iter()
            .enumerate()
            .filter(|(_, a)| !a.asked.is_empty())
            .map(|(i, a)| part(i, a))
            .collect();
        batch::plan(parts, &self.model)
            .iter()
            .map(|b| self.price.reserve_request(&b.request))
            .sum()
    }

    async fn run(&self, b: Batch, urgency: Urgency, out: &mut [Option<Judgment>]) {
        let call_id = format!("jcl_{}", uuid::Uuid::now_v7().simple());
        let counts: Vec<usize> = b.parts.iter().map(|p| p.asked.len()).collect();
        let reserve = batch::shares(self.price.reserve_request(&b.request), &counts);
        for (k, p) in b.parts.iter().enumerate() {
            if let Some(j) = out[p.tag].as_mut() {
                j.call = Some(CallRecord {
                    id: call_id.clone(),
                    packs: b.parts.len(),
                    questions: counts.iter().sum(),
                    images_dropped: false,
                });
                j.reserve_micros = Some(reserve[k]);
            }
        }
        if !self.breaker_for(&b).admit(Instant::now()) {
            for p in &b.parts {
                if let Some(j) = out[p.tag].as_mut() {
                    j.outcome = Outcome::Skipped {
                        reason: Skip::CircuitOpen,
                    };
                }
            }
            return;
        }
        let called = self.client.call(&b.request, urgency).await;
        let counted = match &called.result {
            Ok(_) => breaker::Outcome::Answered,
            Err(CallError::Jev(e)) if e.counts_for_breaker() => breaker::Outcome::Transient,
            Err(CallError::Jev(_)) => breaker::Outcome::Answered,
            Err(CallError::Shed | CallError::NoKey) => breaker::Outcome::NotSent,
        };
        match &called.result {
            Ok(_) => self.gone.store(false, Ordering::Relaxed),
            Err(CallError::Jev(JevError::ModelGone { .. })) => {
                self.gone.store(true, Ordering::Relaxed);
            }
            Err(_) => {}
        }
        let circuit = self.breaker_for(&b).record(Instant::now(), counted);
        // The usage the call billed, when known, split by question count.
        let billed = match &called.result {
            Ok(r) => Some(r.usage),
            Err(CallError::Jev(JevError::Malformed { usage, .. })) => *usage,
            Err(_) => None,
        };
        let usages: Option<Vec<Usage>> = billed.map(|u| {
            let ins = batch::shares(u.input_tokens, &counts);
            let outs = batch::shares(u.output_tokens, &counts);
            ins.into_iter()
                .zip(outs)
                .map(|(input_tokens, output_tokens)| Usage {
                    input_tokens,
                    output_tokens,
                })
                .collect()
        });
        let costs: Option<Vec<Micros>> =
            billed.map(|u| batch::shares(self.price.cost_micros(&u), &counts));
        let split = match &called.result {
            Ok(r) => Some((r.model.clone(), batch::split(&b, r))),
            Err(_) => None,
        };
        for (k, p) in b.parts.iter().enumerate() {
            let Some(j) = out[p.tag].as_mut() else {
                continue;
            };
            j.timing = called.timing;
            if let Some(c) = j.call.as_mut() {
                c.images_dropped = called.images_dropped;
            }
            j.rate_limit = called.rate_limit.clone();
            j.usage = usages.as_ref().map(|u| u[k]);
            j.cost_micros = costs.as_ref().map(|c| c[k]);
            if k == 0 {
                j.circuit = circuit;
            }
            j.outcome = match &called.result {
                Ok(_) => Outcome::Answered,
                Err(CallError::Shed) => Outcome::Skipped { reason: Skip::Shed },
                Err(CallError::NoKey) => Outcome::Skipped {
                    reason: Skip::NoKey,
                },
                Err(CallError::Jev(e)) => Outcome::failed(e.clone()),
            };
            if let Some((model, split)) = &split {
                j.answered_by = Some(model.clone());
                j.model_drift = *model != j.model;
                j.answers = recorded(&split[k]);
            }
        }
    }
}

/// An answer's band, and what runs where the band does not reach the bar: the question's `no_match`, except for a
/// pick of an option with a bar of its own ([`crate::pack::OwnBar`]) that reached the question's bar and not its
/// own, which runs what the option says. The one place both are read, for the live path and a replay alike.
pub(crate) fn settled(
    answer: &Answer,
    t: Thresholds,
    no_match: Option<&String>,
    own: &crate::pack::OwnBars,
) -> (Banded, Option<String>) {
    let banded = band(answer, t);
    if let (
        Answer::Choice {
            choice, confidence, ..
        },
        true,
    ) = (answer, banded.band != Band::Escalate)
    {
        let bar = |c| Thresholds { act: c, confirm: c };
        if let Some(own) = (own.get(choice))
            .filter(|o| confidence_band(*confidence, bar(o.confirm)) == Band::Escalate)
        {
            let band = Band::Escalate;
            return (Banded { band, ..banded }, Some(own.under.clone()));
        }
    }
    (banded, no_match.cloned())
}

/// One judgment's answers, banded and carrying each question's own declared
/// `no_match` (theseus-ig13o). An unanswered question records nothing.
fn recorded(answered: &[(crate::pack::Asked, Option<Answer>)]) -> Vec<AnswerRecord> {
    answered
        .iter()
        .filter_map(|(asked, answer)| {
            let answer = answer.clone()?;
            let (band, no_match) = settled(
                &answer,
                asked.thresholds,
                asked.no_match.as_ref(),
                &asked.own_bars,
            );
            Some(AnswerRecord {
                question: asked.id.clone(),
                def: asked.def.clone(),
                about: asked.about.clone(),
                band,
                no_match,
                answer,
            })
        })
        .collect()
}

fn lock(m: &Mutex<Breaker>) -> std::sync::MutexGuard<'_, Breaker> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn part(tag: usize, a: &Ask) -> Part {
    Part {
        tag,
        pack: a.pack.clone(),
        state: a.state.clone(),
        asked: a.asked.clone(),
        assets: a.assets.clone(),
    }
}

impl Judge for JevJudge {
    fn judge(&self, point: DecisionPoint) -> BoxFuture<'_, Vec<Judgment>> {
        Box::pin(async move {
            let mut out: Vec<Option<Judgment>> = point
                .asks
                .iter()
                .map(|a| Some(Judgment::pending(a, &self.model)))
                .collect();
            let mut parts = Vec::new();
            for (i, a) in point.asks.iter().enumerate() {
                if !a.asked.is_empty() {
                    parts.push(part(i, a));
                }
            }
            let batches = batch::plan(parts, &self.model);
            // Each batch fills only its own parts' slots, so the batches run
            // concurrently over disjoint slices of the output.
            let mut slots: Vec<Vec<Option<Judgment>>> = Vec::with_capacity(batches.len());
            for b in &batches {
                slots.push(
                    out.iter_mut()
                        .enumerate()
                        .map(|(i, j)| {
                            if b.parts.iter().any(|p| p.tag == i) {
                                j.take()
                            } else {
                                None
                            }
                        })
                        .collect(),
                );
            }
            let runs = batches
                .into_iter()
                .zip(slots.iter_mut())
                .map(|(b, slot)| self.run(b, point.urgency, slot));
            futures_util::future::join_all(runs).await;
            for slot in slots {
                for (i, j) in slot.into_iter().enumerate() {
                    if j.is_some() {
                        out[i] = j;
                    }
                }
            }
            out.into_iter()
                .map(|j| j.expect("every ask has its judgment"))
                .collect()
        })
    }
}

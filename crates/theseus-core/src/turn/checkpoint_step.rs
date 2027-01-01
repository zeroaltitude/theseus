//! A running task's checkpoints (theseus-ypnxt.9), and a routed turn's
//! (theseus-a1wvq): the turn's side. The task a person started with no
//! profile, or a conversation's turn the route placed, asks the route pack
//! about its recent state at a loop's end when its work calls for it
//! (`routing::checkpoint::Tally`: it keeps failing, stalls, changes phase, or
//! is about to report), and the verdict, applied at the first later loop
//! boundary that finds it come (never waited for), moves its model up, or
//! back down to its base, by the rule in `routing::checkpoint`.
//!
//! - **Which turns**: a task's started with no profile (the brief's mark,
//!   `brief_step::marked`), or a conversation's turn the route placed (not
//!   pinned, not a detour), while routing acts live and the judge is on. A
//!   "set up X" message reads routine and turns out deep: its turn's first
//!   guess was the only one until v1 patch1. A task started with a profile,
//!   or a turn on the owner's pin, asks nothing; a turn of one loop pays one
//!   `match`.
//! - **The switch** is a refusal's fallback's shape (`fallback_step`): a
//!   slot of its own per move ([`Slots`]), the spec
//!   rebuilt as `route_to` builds it, the provider resolved as the first
//!   compile's switch resolves it, and the next compile made on the new
//!   model (a model change strips the thinking). "A turn routes once" stays
//!   true of the inbound route: the checkpoint has its own slots.
//! - **Never waited on**: one checkpoint in flight at a time, the answer read
//!   with `try_recv`; a flight a window old is dropped, so a late answer is
//!   never applied after the next ask.
//! - **Effort without a move** (theseus-53ujg.3): a verdict that keeps the
//!   profile and asks more effort than the turn runs at raises it, by the
//!   rule a move's effort takes (`route_effort`: Jev's level, or the pack's
//!   `no_match` under its bar), on the spec for the loop about to run, with no slot. The sticky rule never holds a checkpoint's raise: the
//!   work's evidence is what it waits for, so the top-level effort changes
//!   and the messages' cache is written once. A model that takes per-message
//!   effort cannot be given a level mid-turn: there the row says not applied
//!   and nothing changes. A checkpoint never lowers a turn's effort.
//! - **Its cost** is the task's (`Kernel::charge_execution`, from the judge
//!   when the call settles); a task whose budget cannot cover it skips the
//!   ask, recorded as reason `budget`.

use super::route_step::EffortAt;
use super::*;
use crate::config::Effort;
use crate::config::PackMode;
use crate::judge::inbound::{author_of, place_kind, Inbound, PersonaCtx, RouteWait};
use crate::routing::checkpoint::{self as cp, LoopLine, Seen, Tally, Trigger};
use crate::routing::effort::{self, EffortDecision};
use crate::routing::{self, Ask, Decision, Hold, HoldNext, Verdict};
use theseus_protocol::modes::PlanState;
use theseus_protocol::route::TurnRoute;

/// The `source` of a task's checkpoint's `route.decided` row.
pub const SOURCE: &str = "task checkpoint";
/// The `source` of a routed turn's checkpoint's row (theseus-a1wvq).
pub const TURN_SOURCE: &str = "turn checkpoint";

/// The slots a turn holds for its checkpoints' moves, one each. Jev decides
/// (theseus-ej6bj), so there is no policy cap, and the slots are a structural
/// bound past any real turn: a move past them is recorded as the verdict and
/// not applied.
pub(super) const SLOTS: usize = 32;
pub(super) type Slots = [OnceLock<Target>; SLOTS];

/// A turn's slots.
pub(super) fn slots() -> Slots {
    Default::default()
}

/// What a checkpoint's judgment may need of its task's budget, in
/// micro-dollars: a route pack request's worst case, with room. A task with less
/// left asks nothing.
const RESERVE_MICROS: u64 = 30_000;

/// What a turn holds of its task's checkpoints.
#[derive(Default)]
pub(super) struct Checkpoints {
    /// A tool result of the loop being run was an error as the runner marks
    /// one (`ResultStatus::is_error`), set as its calls answer.
    pub(super) failed: bool,
    /// What the loop's commands did (`progress_step`), taken at its end.
    pub(super) commands: super::progress_step::Commands,
    /// The progress check's and the clock's state, begun at the turn's first
    /// loop and gone with the turn.
    pub(super) progress: Option<super::progress_step::State>,
    state: State,
}

impl Checkpoints {
    /// A call of `tool` ended as `outcome`: any tool's error marks the loop
    /// failed for the checkpoint, and a command's result is the loop's check.
    pub(super) fn answered(
        &mut self,
        tool: &crate::provider::ToolUse,
        outcome: &crate::toolrun::CallOutcome,
    ) {
        use crate::toolrun::CallOutcome::{AwaitingConfirm, Background, Done};
        let result = match outcome {
            Done { status } => Some(status.is_error()),
            Background { .. } => None,
            AwaitingConfirm { .. } => return,
        };
        self.failed |= result.unwrap_or(false);
        self.commands.note_use(tool, result);
    }

    /// The profile a task runs on when a checkpoint has moved it off its
    /// base: what its `loop.ended` rows say, so the board's line does.
    pub(super) fn moved_to(&self, on: &str) -> Option<String> {
        match &self.state {
            State::On(a) if a.base != on => Some(on.to_string()),
            _ => None,
        }
    }
}

#[derive(Default)]
enum State {
    /// Not read yet: the first loop's end decides.
    #[default]
    Unread,
    /// Not a task's, pinned, or off.
    Off,
    On(Box<Active>),
}

/// One task's, or one routed turn's, checkpoints in a turn.
struct Active {
    /// A task's (else a conversation's turn's).
    task: bool,
    /// The task's base: its brief's pick or its parent's; a turn's, where
    /// its route put it.
    base: String,
    tally: Tally,
    /// Slots used.
    used: usize,
    /// What the last checkpoint's verdict left held.
    hold: Option<Hold>,
    flight: Option<Flight>,
    /// The last loops' lines, for the text.
    loops: Vec<LoopLine>,
    said: Option<String>,
    /// The plan as last read: each step's title and state.
    plan: Vec<(String, PlanState)>,
    brief: String,
    /// The last compile's estimate.
    est: u64,
    /// The last compile's request as the context fit weighs it (issue 131): its upper bound and plain estimate, and
    /// its bytes, so each pick weighs it at its own model's figures (`route_step::Weight`).
    weight: super::route_step::Weight,
    /// The universal prefix of that compile, in tokens: what the cache hold
    /// leaves out of `est` (`TurnRunner::fixed_prefix_tokens`, theseus-ataas).
    fixed: u64,
    /// The effort evidence the text carries (theseus-ujzuh): the level the
    /// last loop ran at and where a checkpoint raised it, and the count of
    /// checkpoints asked and of those in a row that found the work failing.
    evidence: cp::Evidence,
}

impl Active {
    /// The level a loop's request carried, and where it rose above the last.
    fn note_effort(&mut self, request: &crate::provider::ProviderRequest, index: u32) {
        let level = request
            .output_config
            .as_ref()
            .and_then(|o| o["effort"].as_str());
        let Some(level) = level.and_then(effort::parse) else {
            return;
        };
        self.evidence.note(level, index);
    }

    /// Its rows' `source`.
    fn source(&self) -> &'static str {
        if self.task {
            SOURCE
        } else {
            TURN_SOURCE
        }
    }
}

/// A checkpoint asked and not yet answered.
struct Flight {
    rx: RouteWait,
    trigger: Trigger,
    asked: u32,
}

/// What the loop that just ended showed the step.
pub(super) struct Ended<'r> {
    pub(super) compiled: &'r Compiled,
    pub(super) resp: &'r ModelResponse,
    pub(super) uses: &'r [ToolUse],
    pub(super) index: u32,
    /// The turn goes on to another loop.
    pub(super) more: bool,
}

/// A plan step's place: the first one doing, else the first todo.
fn current(plan: &[(String, PlanState)]) -> Option<&str> {
    let open = |s: &&(String, PlanState)| matches!(s.1, PlanState::Todo | PlanState::Doing);
    plan.iter()
        .filter(open)
        .find(|s| s.1 == PlanState::Doing)
        .or_else(|| plan.iter().find(open))
        .map(|s| s.0.as_str())
}

fn done_in(plan: &[(String, PlanState)]) -> usize {
    plan.iter().filter(|s| s.1 == PlanState::Done).count()
}

/// The plan's signals between two reads: a step done, the current step moved,
/// the last open step done.
fn plan_seen(before: &[(String, PlanState)], now: &[(String, PlanState)]) -> Seen {
    let (was, is) = (current(before), current(now));
    Seen {
        advanced: done_in(now) > done_in(before),
        phase: match (was, is) {
            (Some(a), Some(b)) if a != b => Some((a.to_string(), b.to_string())),
            _ => None,
        },
        report: was.is_some() && is.is_none() && done_in(now) > 0,
        ..Seen::default()
    }
}

/// A call that may move the plan: the plan and task tools.
fn touches_plan(uses: &[ToolUse]) -> bool {
    uses.iter()
        .any(|u| u.name.starts_with("plan_") || u.name.starts_with("task_"))
}

/// A model as the text names it: the route pack's option for it (`Opus`), else its id.
fn named(model: &str) -> String {
    let Some(option) = routing::model::option_of(model) else {
        return model.to_string();
    };
    let mut c = option.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

impl TurnRunner {
    /// The turn's state, read once a turn: none for a turn the route did not
    /// place (pinned, a detour, unrouted), a pinned task, routing or the judge
    /// off, or checkpoints off.
    fn checkpoints_for(&self, t: &Turn<'_>, session: &SessionRecord) -> Option<Box<Active>> {
        #[cfg(test)]
        {
            let mut reads = crate::tests_turn_checkpoint::READS.lock().unwrap();
            *reads.entry(t.tc.session_id.to_string()).or_default() += 1;
        }
        let cfg = &self.cfg.routing;
        let sid = t.tc.session_id;
        let task = t.tc.task.is_some();
        if !cfg.task_checkpoints.enabled
            || !self.judge.config().enabled
            || self.route_mode(t.target, sid) == PackMode::Off
        {
            return None;
        }
        let (brief, base) = if task {
            if !super::brief_step::marked(t.tc.store, sid) {
                return None;
            }
            let brief = match crate::task::brief(t.tc.store, sid) {
                Ok(Some(n)) => match n.body {
                    Body::UserMessage { text, .. } => {
                        crate::task_lineage::work_of(&text).to_string()
                    }
                    _ => String::new(),
                },
                _ => String::new(),
            };
            // A task a checkpoint moved before keeps its base in `routed.from`.
            let base = session
                .routed
                .as_ref()
                .and_then(|r| r.from.clone())
                .unwrap_or_else(|| t.target.profile.clone());
            (brief, base)
        } else {
            if !Self::placed_by_route(t) {
                return None;
            }
            (t.route.ask.clone(), t.target.profile.clone())
        };
        Some(Box::new(Active {
            task,
            base,
            tally: Tally::default(),
            used: 0,
            hold: None,
            flight: None,
            loops: Vec::new(),
            said: None,
            plan: Self::plan_of(t),
            brief,
            est: 0,
            weight: super::route_step::Weight::default(),
            fixed: 0,
            evidence: cp::Evidence::default(),
        }))
    }

    /// A conversation's turn the route placed: routing read it (a verdict, or
    /// none, on the base), and neither the owner's pin nor the owner's
    /// correction placed it (a corrected turn stays where the owner said, as a
    /// pinned one does).
    fn placed_by_route(t: &Turn<'_>) -> bool {
        t.route
            .result
            .as_ref()
            .is_some_and(|r| r.source.as_deref() != Some("correction"))
            && t.target.chosen.is_none()
    }

    fn plan_of(t: &Turn<'_>) -> Vec<(String, PlanState)> {
        crate::task_graph::plan::view(t.tc.store, t.tc.session_id)
            .into_iter()
            .map(|p| (p.title, p.state))
            .collect()
    }

    /// What the loops' results say, read from the tail of the transcript when a checkpoint is asked and not at each
    /// loop: how many were errors, the first line of the first of them, and the newest result's last line. Each result
    /// is masked whole before a line is taken, since a part of a known value is no value the exits know. Outside text
    /// is never quoted, so no page speaks beside the loops' facts; a background job's late result is no call of the
    /// loop it arrived in.
    fn results_of(&self, t: &Turn<'_>, loops: &mut [LoopLine]) {
        let (Some(first), Ok(nodes)) = (
            loops.first().map(|l| l.index),
            t.tc.store.transcript(t.tc.session_id),
        ) else {
            return;
        };
        for l in loops.iter_mut() {
            (l.errors, l.failed, l.last) = (0, None, None);
        }
        // Newest first: a loop's last line is the first met, its first error the last.
        for (_, n) in nodes.iter().rev() {
            let n: &crate::node::Node = n;
            if n.turn_id.as_deref() != Some(t.tc.turn_id) {
                continue;
            }
            let Some(index) = n.loop_index else { continue };
            if index < first {
                break;
            }
            let (
                Some(l),
                Body::ToolResult {
                    is_error,
                    content,
                    external,
                    late: false,
                    ..
                },
            ) = (loops.iter_mut().find(|l| l.index == index), &n.body)
            else {
                continue;
            };
            l.errors += u32::from(*is_error);
            if external.is_some() || (l.last.is_some() && !is_error) {
                continue;
            }
            let (said, _) = self.tools.scrubber.scrub(content);
            if l.last.is_none() {
                l.last = cp::last_line(&said).map(str::to_string);
            }
            if *is_error {
                let line = said.lines().map(str::trim).find(|l| !l.is_empty());
                l.failed = line.map(str::to_string);
            }
        }
    }

    /// A loop ended: take what it showed, and ask a checkpoint when the task's
    /// work calls for one. Quiet for a turn that is not a task's.
    pub(super) fn checkpoint_ended(&self, t: &mut Turn<'_>, session: &SessionRecord, e: Ended<'_>) {
        let mut a = match std::mem::take(&mut t.checkpoint.state) {
            State::Off => {
                t.checkpoint.state = State::Off;
                return;
            }
            State::Unread => match self.checkpoints_for(t, session) {
                Some(a) => {
                    // The brief's verdict was the first loop's: later
                    // switches are the checkpoints' own.
                    t.route.brief = false;
                    a
                }
                None => {
                    t.checkpoint.state = State::Off;
                    return;
                }
            },
            State::On(a) => a,
        };
        let failed = std::mem::take(&mut t.checkpoint.failed);
        let mut seen = Seen {
            failed,
            ..Seen::default()
        };
        if e.index > 0 && touches_plan(e.uses) {
            let now = Self::plan_of(t);
            let plan = plan_seen(&a.plan, &now);
            (seen.advanced, seen.phase, seen.report) = (plan.advanced, plan.phase, plan.report);
            a.plan = now;
        }
        let say = (!e.uses.is_empty())
            .then(|| super::advance_step::say_of(&e.resp.text, &self.tools.scrubber))
            .flatten();
        if say.is_some() && say != a.said {
            seen.advanced = true;
            a.said = say.clone();
        }
        a.loops.push(LoopLine {
            index: e.index,
            say,
            calls: LoopLine::count(e.uses.iter().map(|u| u.name.as_str())),
            ..LoopLine::default()
        });
        cp::note_ran(&mut a.evidence.ran, &named(&t.target.model), failed);
        a.loops
            .drain(..a.loops.len().saturating_sub(cp::LOOP_LINES));
        a.est = e.compiled.est_tokens;
        a.weight = self.weight_in(t, e.compiled, false);
        a.fixed = self.fixed_prefix_tokens(&t.target.model, e.compiled);
        a.note_effort(&e.compiled.request, e.index);
        let window = self.cfg.routing.task_checkpoints.min_loops_between;
        // A flight a window old is given up: its late answer is dropped.
        if a.flight
            .as_ref()
            .is_some_and(|f| e.index.saturating_sub(f.asked) >= window)
        {
            a.flight = None;
        }
        let trigger = a.tally.observe(
            &self.cfg.routing.task_checkpoints,
            &seen,
            a.flight.is_some(),
        );
        if let (Some(trigger), true) = (trigger, e.more) {
            self.checkpoint_ask(t, &mut a, trigger, e.index);
        }
        t.checkpoint.state = State::On(a);
    }

    /// Ask the route pack about the turn's recent state, unless the judge cannot
    /// answer or the task's budget cannot cover it.
    fn checkpoint_ask(&self, t: &mut Turn<'_>, a: &mut Active, trigger: Trigger, index: u32) {
        if self.judge.breaker_open() || !self.judge.reachable() || self.judge.jev_unreachable() {
            return;
        }
        let sid = t.tc.session_id;
        let left = self
            .kernel
            .execution(t.tc.execution_id)
            .ok()
            .flatten()
            .map_or(u64::MAX, |e| self.kernel.room(&e));
        if left < RESERVE_MICROS {
            self.record_checkpoint(t, a, Skipped(&trigger), index);
            return;
        }
        let plan: Vec<(String, &str)> = a.plan.iter().map(|(n, s)| (n.clone(), s.name())).collect();
        a.evidence.checkpoints += 1;
        a.evidence.failing = match trigger {
            Trigger::Failing(_) => a.evidence.failing + 1,
            _ => 0,
        };
        self.results_of(t, &mut a.loops);
        let text = cp::text_with(&a.brief, &plan, &a.loops, &trigger, &a.evidence);
        let class = t.tc.class;
        let place = self.outbox.try_target(sid).ok().flatten();
        let route = self.route_mode(t.target, sid);
        let rx = self.judge.at_checkpoint(
            &mut t.trace,
            Inbound {
                session_id: sid.into(),
                execution_id: t.tc.execution_id.into(),
                turn_id: t.tc.turn_id.into(),
                node_id: String::new(),
                text,
                place_kind: place_kind(place.as_deref(), "harness", class),
                author: author_of(class).into(),
                kernel: self.kernel.clone(),
                route,
                helpers: false,
                placed: false,
                joined: false,
                task: a.task,
                own: false,
                persona: PersonaCtx::default(),
                todo: false,
                data_names: self.cfg.privacy.data_names(),
                attachments: Vec::new(),
            },
        );
        a.flight = rx.map(|rx| Flight {
            rx,
            trigger,
            asked: index,
        });
    }

    /// At a loop boundary: the answer of the checkpoint in flight, if it has
    /// come. A verdict is recorded, and a move is made now, so the loop about
    /// to run is on the new model. A `Failure` is the data floor's: no
    /// profile of US origin is left to run the task on.
    pub(super) fn checkpoint_apply<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        provider: &mut Option<Arc<dyn Provider>>,
        slots: &'a Slots,
    ) -> Result<Option<Failure>> {
        let mut a = match std::mem::take(&mut t.checkpoint.state) {
            State::On(a) => a,
            other => {
                // `Off` stays read: a turn of many loops pays one `match`.
                t.checkpoint.state = other;
                return Ok(None);
            }
        };
        let came = a.flight.as_mut().map(|f| f.rx.try_recv());
        let out = match came {
            Some(Ok(answered)) => {
                let f = a.flight.take().expect("a flight came");
                match answered.verdict {
                    Some(v) => self.checkpoint_verdict(
                        t,
                        session,
                        (spec, provider),
                        slots,
                        &mut a,
                        (&v, &f, answered.cost_micros),
                    ),
                    None => Ok(None),
                }
            }
            Some(Err(tokio::sync::oneshot::error::TryRecvError::Closed)) => {
                a.flight = None;
                Ok(None)
            }
            _ => Ok(None),
        };
        t.checkpoint.state = State::On(a);
        out
    }

    /// The verdict's decision, its row, and the move it makes.
    fn checkpoint_verdict<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        (spec, provider): (&mut RequestSpec, &mut Option<Arc<dyn Provider>>),
        slots: &'a Slots,
        a: &mut Active,
        (v, f, cost): (&Verdict, &Flight, u64),
    ) -> Result<Option<Failure>> {
        let own = Self::own_base(session, t).to_string();
        let d = self.checkpoint_decision(t, a, v, &own);
        match &d.hold {
            HoldNext::Keep => {}
            HoldNext::Clear => a.hold = None,
            HoldNext::Set(h) => a.hold = Some(h.clone()),
        }
        let from = t.target.profile.clone();
        let keeps = d.profile == from;
        let target = (!keeps && a.used < SLOTS)
            .then(|| {
                let to = self
                    .resolve_target(&from, Some(&d.profile), None, None)
                    .ok()?;
                let to = to.speaking_as(t.target);
                let p = self.providers.get(&to.provider).cloned()?;
                Some((to, p))
            })
            .flatten();
        let at = EffortAt::checkpoint();
        let effort = (keeps || target.is_some())
            .then(|| self.route_effort(t, v, Some(&d), (&*spec, a.est), at))
            .flatten();
        let applied = match keeps {
            true => effort.and_then(|e| self.raised(spec, e)),
            false => effort
                .filter(EffortDecision::applied)
                .and_then(|e| e.sent.or(e.ran)),
        };
        let cold = target.as_ref().map(|(to, _)| self.cold_of(a.est, to));
        self.record_checkpoint(
            t,
            a,
            Verdicted {
                v,
                d: &d,
                trigger: &f.trigger,
                effort: effort.as_ref(),
                applied,
                cold,
                cost,
                moved: target.is_some(),
            },
            f.asked + 1,
        );
        let Some((to, p)) = target else {
            if let Some(e) = applied {
                spec.effort = Some(e);
                Self::checkpoint_routed(t, a, (v, f), &d, from, (effort.as_ref(), applied));
            }
            return Ok(None);
        };
        let slot = &slots[a.used];
        a.used += 1;
        self.route_to(t, session, spec, slot, to, &d)?;
        *provider = Some(p);
        if let Some(e) = effort.filter(EffortDecision::applied) {
            let entry = self.catalog.get(&spec.model);
            if crate::compiler::effort::takes(spec, entry, &spec.model) {
                spec.turn_effort = e.ran;
            } else {
                spec.effort = e.sent.or(e.ran);
            }
        }
        Self::checkpoint_routed(t, a, (v, f), &d, from, (effort.as_ref(), applied));
        Ok(None)
    }

    /// The level a checkpoint that keeps its profile raises the turn to:
    /// the decided level, when it is above the one the turn runs at (none
    /// set: the API's default, `high`) on a model whose level is the
    /// request's top-level one. A model that takes per-message effort places
    /// a turn's level only before its user message, so none mid-turn.
    fn raised(&self, spec: &RequestSpec, e: EffortDecision) -> Option<Effort> {
        let level = e.applied().then(|| e.sent.or(e.ran)).flatten()?;
        let entry = self.catalog.get(&spec.model);
        let now = spec.effort.unwrap_or(Effort::High);
        (level > now && !crate::compiler::effort::takes(spec, entry, &spec.model)).then_some(level)
    }

    /// What the turn's result says of a checkpoint that changed it.
    fn checkpoint_routed(
        t: &mut Turn<'_>,
        a: &Active,
        (v, f): (&Verdict, &Flight),
        d: &Decision,
        from: String,
        (effort, applied): (Option<&EffortDecision>, Option<Effort>),
    ) {
        let had = t.route.result.take();
        // Why the turn runs where it does now, in the checkpoint's phrase (build 259).
        let why = super::route_step::why::words(&super::route_step::why::Placed {
            reason: d.reason.as_str(),
            switch: d.switch && t.target.profile != from,
            pick: v.model.as_ref().map(|m| m.choice.as_str()),
            profile: &t.target.profile,
            trigger: Some(f.trigger.key()),
            ..Default::default()
        });
        t.route.result = Some(TurnRoute {
            mode: Some(v.mode.clone()),
            reason: d.reason.as_str().into(),
            from,
            source: Some(format!("{}: {}", a.source(), f.trigger.key())),
            effort: v.effort.as_ref().map(|e| e.level.clone()),
            effort_reason: effort.map(|e| e.reason.as_str().into()),
            effort_applied: applied.map(|e| effort::name(e).into()),
            persona: had.and_then(|r| r.persona),
            why: Some(why),
        });
    }

    /// The rule's answer (`routing::decide`: Jev decides at each trigger, the
    /// owner: "I categorically disagree with caps"; the verdict's pick is where
    /// the task goes, up or down, and the cache hold is the one hysteresis),
    /// weighing the task's own context as `decide_route` weighs a session's:
    /// the estimate less the universal prefix (theseus-ataas). route.v14's
    /// unsure rule and warm return apply as on a person's message, with the
    /// session's own base read as `decide_route` reads it (`own_base`: the
    /// base a move kept in `routed.from`, else the turn's own profile), at
    /// this checkpoint: `Active::base` is the profile the turn began on, which
    /// for a conversation is already the inbound verdict's (the first
    /// review's B2). A task's brief's pick is its base, kept the same way.
    fn checkpoint_decision(&self, t: &Turn<'_>, a: &Active, v: &Verdict, own: &str) -> Decision {
        // A model whose window cannot take the task's request as it stands is no pick (issue 131).
        let profiles = self.route_profiles_for(a.weight);
        let ask = Ask {
            verdict: v,
            base: &t.target.profile,
            context_tokens: a.est.saturating_sub(a.fixed),
            hold: a.hold.as_ref(),
            images: t.route.images,
        };
        let d = routing::decide(&self.cfg.routing, &profiles, &ask);
        let lives = |model: &str| self.warm_on(t, model);
        // A task's base is Jev's own pick or its parent's, never a place the owner put it: it keeps no task on Fable.
        let put = (!a.task).then_some(own);
        let d = routing::model::leave_dear(&self.cfg.routing, d, &ask, put, &profiles, &lives);
        let d = match a.task {
            true => routing::model::unsure_up(&self.cfg.routing, d, &ask, own, &profiles, &lives),
            // In a conversation no checkpoint takes the turn below the floor; an unsure one leaves it where it is.
            false => {
                let bases = (ask.base, own);
                routing::model::floor(d, bases, true, t.route.images, &profiles).0
            }
        };
        routing::model::warm_return(d, own, &profiles, &lives)
    }

    /// What a move to `to` writes cold: the whole estimate, and its price at
    /// `to`'s catalog cache-write rate.
    fn cold_of(&self, est: u64, to: &Target) -> (u64, f64) {
        let tokens = est;
        let per_mtok = self
            .catalog
            .get(&to.model)
            .map_or(0.0, |e| match to.cache_ttl {
                crate::config::CacheTtl::OneHour => e.cache_write_1h_per_mtok,
                crate::config::CacheTtl::FiveMinutes => e.cache_write_per_mtok,
            });
        (tokens, tokens as f64 * per_mtok / 1e6)
    }

    /// The checkpoint's one `route.decided` row.
    fn record_checkpoint(&self, t: &mut Turn<'_>, a: &Active, what: impl Row, loop_index: u32) {
        let (v, d, trigger, (ef, applied), cold, cost, moved) = what.parts();
        let cur = t.target.profile.clone();
        let profile = d.map_or(cur.as_str(), |d| d.profile.as_str());
        let profile = if moved { profile } else { cur.as_str() };
        let answer = v.and_then(|v| v.effort.as_ref());
        let reason = d.map_or("budget", |d| d.reason.as_str());
        let switch = moved && d.is_some_and(|d| d.switch);
        // The checkpoint's phrase (build 259), as its turn's result says it.
        let why = super::route_step::why::words(&super::route_step::why::Placed {
            reason,
            switch,
            pick: v.and_then(|v| v.model.as_ref()).map(|m| m.choice.as_str()),
            profile,
            trigger: Some(trigger.key()),
            ..Default::default()
        });
        t.record(&fact::route::RouteDecided {
            mode: v.map(|v| v.mode.as_str()),
            confidence: v.map(|v| v.confidence),
            judgment: v.map(|v| v.judgment.as_str()),
            from: &cur,
            profile,
            reason,
            switch,
            detour: false,
            why: Some(why),
            est_tokens: a.est,
            wait_ms: 0,
            late: false,
            answered_ms: None,
            source: Some(a.source()),
            follows: None,
            effort: answer.map(|x| x.level.as_str()),
            effort_confidence: answer.map(|x| x.confidence),
            effort_reason: ef.map(|e| e.reason.as_str()),
            effort_applied: applied.is_some(),
            effort_ran: ef.and_then(|e| e.ran).map(effort::name),
            effort_sent: ef.and_then(|e| e.sent).map(effort::name),
            checkpoint: Some(fact::route::Checkpointed {
                trigger: trigger.key(),
                loop_index,
                cold,
                cost_usd: cost as f64 / 1e6,
            }),
            injection: None,
            ran: self.ran_of(profile),
            open: self.checkpoint_open(a, v, d),
            model_probabilities: v.and_then(|v| self.judge.odds(&v.judgment)),
        });
    }
}

impl TurnRunner {
    /// What a checkpoint's row says of a pick the fit refused (issue 131): the limit that bound it, in the words
    /// `theseus why` gives an inbound turn's (`too_big_words`), and never the plan's tokens a minute called a window.
    /// None for any other decision.
    fn checkpoint_open(
        &self,
        a: &Active,
        v: Option<&Verdict>,
        d: Option<&Decision>,
    ) -> Option<fact::route::RouteOpen> {
        let m = v?.model.as_ref()?;
        if d?.reason != routing::Reason::Fallback {
            return None;
        }
        let model = routing::model::model_of(&m.choice)?;
        let profiles = self.route_profiles_for(a.weight);
        let name = routing::model::profile_for(&m.choice, &profiles)?;
        let why = profiles[name]
            .unusable
            .filter(|w| matches!(*w, routing::model::TOO_BIG | routing::model::PER_MINUTE))?;
        Some(fact::route::RouteOpen {
            pack: crate::judge::inbound::ROUTE_PACK.into(),
            pick: Some(m.choice.clone()),
            pick_confidence: Some(m.confidence),
            block: None,
            detail: Some(self.too_big_words(name, model, why, a.weight)),
        })
    }
}

/// A checkpoint skipped for the task's budget.
struct Skipped<'a>(&'a Trigger);

/// A checkpoint's verdict and what became of it.
struct Verdicted<'a> {
    v: &'a Verdict,
    d: &'a Decision,
    trigger: &'a Trigger,
    effort: Option<&'a EffortDecision>,
    /// The level the checkpoint put on the turn, if any.
    applied: Option<Effort>,
    cold: Option<(u64, f64)>,
    cost: u64,
    moved: bool,
}

type Parts<'a> = (
    Option<&'a Verdict>,
    Option<&'a Decision>,
    &'a Trigger,
    (Option<&'a EffortDecision>, Option<Effort>),
    Option<(u64, f64)>,
    u64,
    bool,
);

/// What a checkpoint's row is made from.
trait Row {
    fn parts(&self) -> Parts<'_>;
}

impl Row for Skipped<'_> {
    fn parts(&self) -> Parts<'_> {
        (None, None, self.0, (None, None), None, 0, false)
    }
}

impl Row for Verdicted<'_> {
    fn parts(&self) -> Parts<'_> {
        (
            Some(self.v),
            Some(self.d),
            self.trigger,
            (self.effort, self.applied),
            self.cold,
            self.cost,
            self.moved,
        )
    }
}

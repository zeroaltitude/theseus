//! The turn's routing step (M5 25e; `crate::routing`): the route pack's
//! verdict (`route.v3` since theseus-qe3v), asked at `inbound` beside
//! `classify.v1` and `role.v1`, decides which profile the turn runs on, and
//! at what effort.
//!
//! - **Beside the first compile, never before it** ([`beside`]): the call
//!   started at `inbound`, so the turn compiles on the session's profile,
//!   then waits at most `[routing] max_wait_ms` more. A verdict later than
//!   that applies to the next message alone (theseus-6n5j), and this turn says `late`. The
//!   judge off, Jev's breaker open, a slash command or a continuation: no wait. A
//!   turn whose model a person chose waits so for the split alone, which is asked
//!   there without the route (issue 176). Two continuations are asked, and
//!   wait as a message does: a task's first turn about its brief (`brief_step`)
//!   and a conversation's wake turn about the wake's line (`wake_step`, issue 79).
//! - **A switch** rebuilds the spec and compiles again on the routed profile;
//!   the first compile's compilation is persisted, and its `context.compiled`
//!   and `loop.started` recorded, only when the call uses it (theseus-d13v).
//! - **The effort** (route.v3, `routing::effort`): decided with the route,
//!   for the profile the turn moves to, and set on the spec and the first
//!   loop's request once the compile the call uses is made (`apply_effort`),
//!   so every loop of the turn carries it; the next turn starts from its
//!   profile's own again.
//! - **Recorded** as one `route.decided` row, in the turn's next frame, and
//!   on the turn's result (`TurnSubmitResult.route`).
//! - **No pick sends a smaller request** (the detour, retired at 1.0.4): every
//!   turn compiles the whole working context, and the recall's row, held until
//!   the route is known, is recorded then (`TurnRunner::recall_routed`). A
//!   conversation's wake turn starts from a smaller one whatever the pick
//!   (`wake_step`, issue 79).
//! - **The trace's root follows the move** (theseus-490i): `route_to` sets
//!   its `profile`, `provider` and `model` to the routed target's, so the
//!   exported root and the turn's metrics name the model the call went to.
//! - **Only while it acts** (theseus-9yyr): a session routing moved runs
//!   there while `route.v1` acts live for it, and goes back to its own
//!   profile, its `routed` cleared, once it does not, or once the owner
//!   switches the live profile ([`TurnRunner::route_base`]).
//! - **The owner's correction first** (theseus-q31l, [`correct`]): a turn
//!   the owner's correction or the live layer steers runs there. The route is
//!   not asked, as for a pin (issue 176); the split alone is, and waited for.

mod correct;
mod fan_out_cue;
mod quick;
pub(super) use quick::QuickFrom;
#[cfg(test)]
mod tests_fit;
pub(super) mod why;
/// The cue's line, for the harness's block beside the message (`now_step`).
pub(super) use fan_out_cue::LINE as FAN_OUT_LINE;

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use theseus_protocol::route::TurnRoute;

use super::*;
use crate::config::PackMode;
use crate::correction::{RoutedTurn, Steer, Steering};
use crate::judge::inbound::{Answered, RouteWait, ROUTE_PACK};
use crate::routing::effort::{self, EffortDecision};
use crate::routing::{self, Decision, HoldNext, Reason, Verdict};

/// What a turn holds of routing, from its inbound point to its end.
#[derive(Default)]
pub(super) struct RouteState {
    /// The route lane's channel, until the first compile takes it.
    pub(super) wait: Option<RouteWait>,
    /// The turn's inbound point was reached with the judge on: its first compile decides the route, waits
    /// for what the lane was asked, and says where the turn ran.
    pub(super) asked: bool,
    /// Whether the route was asked for the turn: off for a pin.
    pub(super) mode: Option<PackMode>,
    /// Jev's breaker was open as the turn's asks were begun, read before any of
    /// them went out (`Early::breaker_open`). A message makes five calls to Jev
    /// or more (route, effort, work, split, the batch), and five transient
    /// failures in a row open the breaker, so a turn's own failures can open it
    /// within a millisecond or two of its first compile: read there, the same
    /// turn acted or did not by which side of the fifth failure the read fell on. A turn that asked live is live to its end ([`Self::live`]).
    pub(super) breaker_open: bool,
    /// The mode `route_base` read at the turn's start, which the inbound
    /// point takes rather than reading it again.
    pub(super) read: Option<PackMode>,
    /// The turn's input carries an image.
    pub(super) images: bool,
    /// Routing is deciding: the first compile does not persist its
    /// compilation (only the one the call uses is).
    pub(super) defer_persist: bool,
    /// The first compile's rows, recorded only when the call uses it
    /// (theseus-d13v).
    pub(super) deferred: Option<Box<super::compile_step::Deferred>>,
    /// What the turn's result says.
    pub(super) result: Option<TurnRoute>,
    /// What the turn injects, fixed at the pack or with `result` (theseus-d9je7).
    pub(super) injection: Option<super::tier::InjectionBudget>,
    /// The admission ceiling the turn's tools settled at (`defer_tools`), none
    /// until they have. They settle at the turn's start, before any verdict has
    /// landed, so this says whether a verdict read later earned a deeper
    /// ceiling than they took (`tier`'s `tools_behind`, theseus-a2kh6).
    pub(super) tools_ceiling: Option<f64>,
    /// Where the owner's correction, or the layer, steers the turn ahead of
    /// the verdict (theseus-q31l).
    pub(super) steer: Option<Steering>,
    /// The message's text, its first characters: what a model without tool
    /// search is given the tools for (theseus-jpjcd).
    pub(super) ask: String,
    /// The turn is the owner's correction itself: a later correction finds
    /// the turn it corrected, not this one.
    pub(super) correcting: bool,
    /// route.v3's effort for the turn (theseus-qe3v), once decided.
    pub(super) effort: Option<EffortDecision>,
    /// The turn's persona choices, prior and address (theseus-c1uz), while
    /// two or more personas could answer; and the persona once decided.
    pub(super) engage: Option<super::persona_engage::Engage>,
    pub(super) persona: Option<crate::engage::Engaged>,
    /// A persona correction placing the persona ahead of Jev's pick (theseus-c1uz).
    pub(super) persona_steer: Option<Steering>,
    /// The turn is a task's first, and the verdict on its brief picks the
    /// task's base (theseus-ypnxt.7, `brief_step`).
    pub(super) brief: bool,
    /// Jev's families judgment of the message, pending or taken (theseus-xlri5).
    pub(super) families: super::families_step::Judged,
    /// Jev's tool picks for the message, pending or taken (issue 137).
    pub(super) picks: super::picks_step::Picked,
    /// The static fan-out cue fired for this turn (theseus-z9mze.4), so its tail line rides.
    pub(super) fan_out: bool,
    /// The session's prompt cache was cold and that changed the decision: the
    /// turn was routed fresh (issue 106, `routing::model::fresh`), and its row
    /// says `cold`.
    pub(super) cold: Option<Cold>,
    /// The first compile's request as the context fit weighs each profile against it (issue 131,
    /// [`TurnRunner::route_profiles_for`]): its upper bound for the window, its plain estimate for a plan's tokens a
    /// minute. Nothing weighed until the first compile is decided on, which fits anywhere.
    pub(super) request: Weight,
    /// The turn is a quick reply's one-turn detour to another model (issue 131, part 3, `routing::model::detour`):
    /// the session's own model, its routing record and its last target stay as they were.
    pub(super) detour: bool,
    /// The reply's shape this turn's own verdict answered, where it may act (issue 131, `quick`).
    pub(super) shape: Option<crate::judge::quick::Shape>,
    /// The turn is a quick reply, compiled small and without tools (`quick`), and the history it leans on.
    pub(super) quick: Option<crate::judge::quick::History>,
    /// The phrase a one-turn detour sent back to the session's model (a 429 or a refused compile) ends with
    /// (`why::back`), which the turn's `turn.ended` row carries over its `route.decided` row's (build 259).
    pub(super) back: Option<String>,
    /// The reply only reads (issue 132, route.v23's `tools = reads`), where it may act (`quick::reads_for`): its
    /// request offers `tool_allow::READS` alone.
    pub(super) reads: bool,
    /// The tools the turn may be offered, where something narrowed them (issue 132, `narrow_step`): set where its
    /// tools settle, read by the calls (`not_offered`) and `theseus why`.
    pub(super) allowed: Option<crate::tool_allow::Allowed>,
}

/// What the context fit weighs a pick against (issue 131): the first compile's request at its upper bound
/// (`compiler::Estimate::upper`, the window's hard fit) and at its plain estimate (`compiler::Estimate::tokens`, the
/// plan's per-minute soft fit), as counted for the model it was compiled for, with the bytes it was counted from, so
/// that each pick weighs it as its own compile would ([`Weight::at`]), less what that compile is credited with
/// cutting. All 0 weighs nothing, which fits anywhere.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Weight {
    pub(crate) upper: u64,
    pub(crate) plain: u64,
    /// The request's bytes by class and the figures it was counted at; none: the counts stand for every model.
    pub(crate) census: Option<(crate::provider::Census, crate::catalog::TokenRates)>,
    /// The request's pictures, in tokens (they are not in the census).
    pub(crate) images: u64,
    /// What the pick's compile is credited with cutting, in the counted tokens: from the upper bound, and from the
    /// plain estimate (`TurnRunner::least_request`).
    pub(crate) cut: (u64, u64),
    /// A quick reply (`quick`): its upper bound is its own small request's, the plain estimate left after the cut
    /// with the compiler's margin on it, never the whole request's bound less the cut.
    pub(crate) quick: bool,
    /// The bytes of the request's tool definitions (issue 132).
    pub(crate) tools_bytes: u64,
    /// The bytes a pick whose profile names no `tools` would carry, at most (issue 132): the request's own, unless a
    /// profile's `tools` or a `reads` answer narrowed it, then the turn's set without the profile's narrowing
    /// (`TurnRunner::tools_base`).
    pub(crate) tools_base: u64,
    /// The bytes the pick's own compile carries (issue 132, `TurnRunner::picked`): set per pick, and weighed against
    /// `tools_bytes` at the pick's own JSON figure in [`Weight::at`], apart from the census's scaling. None: as the
    /// request.
    pub(crate) pick_tools: Option<u64>,
}

impl Weight {
    /// A weight counted for every model alike, with nothing cut (the tests' fit at given counts).
    #[cfg(test)]
    pub(crate) fn counted(upper: u64, plain: u64) -> Self {
        Self {
            upper,
            plain,
            ..Self::default()
        }
    }

    /// The whole request `compiled` carries, counted at `rates` (its model's), with nothing cut.
    pub(crate) fn of(compiled: &Compiled, rates: crate::catalog::TokenRates) -> Self {
        let e = &compiled.estimate;
        Self {
            upper: e.upper,
            plain: e.tokens,
            census: Some((e.census, rates)),
            images: compiled.request.image_tokens,
            tools_bytes: tools_json_bytes(&compiled.request.tools),
            tools_base: tools_json_bytes(&compiled.request.tools),
            ..Self::default()
        }
    }

    /// The tokens the pick's tools add to the request (positive) or take from it (negative) at the pick's own JSON
    /// figure (issue 132): the tool definitions are JSON, so the census's mixed scaling never weighs them. A quick
    /// reply carries none, whatever the pick.
    fn tools_delta(&self, rates: crate::catalog::TokenRates) -> i64 {
        let Some(pick) = self.pick_tools.filter(|_| !self.quick) else {
            return 0;
        };
        let json = rates.json.max(1.0);
        let tokens = |b: u64| (b as f64 / json).ceil() as i64;
        match pick >= self.tools_bytes {
            true => tokens(pick - self.tools_bytes),
            false => -((self.tools_bytes - pick) as f64 / json).floor() as i64,
        }
    }

    /// The weight at `rates`, a pick's own figures, as `(upper, plain)`. At the figures it was counted at, the counts
    /// stand (a provider's own count included). At another tokenizer's, the request is weighed as a compile for the
    /// pick would first estimate it, from its bytes at the pick's figures with the compiler's margin
    /// (`compiler::estimate`, `MARGIN_PERCENT`), never as a count made by another model scaled (issue 131:
    /// gpt-oss-120b reads Theseus's tool definitions in about half the tokens Claude does). The credited cut is scaled
    /// to the pick's figures and taken off; a quick reply's upper bound is its plain estimate with the margin.
    pub(crate) fn at(self, rates: crate::catalog::TokenRates) -> (u64, u64) {
        let margin = |n: u64| n + (n * crate::compiler::MARGIN_PERCENT).div_ceil(100);
        let (upper, plain, was, now) = match self.census {
            Some((c, from)) if from != rates => {
                let fresh = c.tokens(rates) + self.images;
                (margin(fresh), fresh, c.tokens(from), c.tokens(rates))
            }
            _ => (self.upper, self.plain, 1, 1),
        };
        let scale = |n: u64| match was {
            0 => n,
            _ => u64::try_from((u128::from(n) * u128::from(now)).div_ceil(u128::from(was)))
                .unwrap_or(u64::MAX),
        };
        let plain = plain.saturating_sub(scale(self.cut.1));
        let upper = match self.quick {
            true => margin(plain),
            false => upper.saturating_sub(scale(self.cut.0)),
        };
        // The pick's own tools (issue 132): more than the request carries weighs more, with the margin on the bound;
        // fewer weighs less, the margin on them kept (the safe side).
        match self.tools_delta(rates) {
            0 => (upper, plain),
            d if d > 0 => {
                let d = d.unsigned_abs();
                (upper + margin(d), plain + d)
            }
            d => {
                let d = d.unsigned_abs();
                (upper.saturating_sub(d), plain.saturating_sub(d))
            }
        }
    }
}

/// The bytes of a request's tool definitions, as the fit weighs them (issue 132).
pub(crate) fn tools_json_bytes(tools: &[serde_json::Value]) -> u64 {
    tools.iter().map(|d| d.to_string().len() as u64).sum()
}

/// A cold cache, as the turn read it (issue 106): how long since the session's
/// newest reply, and how long that reply's model's cache lives. Both in ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cold {
    pub(super) idle_ms: u64,
    pub(super) ttl_ms: u64,
}

impl Cold {
    /// The words of the row's detail: `the cache was cold (3 days idle, past
    /// its 1 h life): routed fresh`, and where it went.
    fn words(self, from: &str, d: &Decision) -> String {
        let head = format!(
            "the cache was cold ({} idle, past its {} life): routed fresh",
            span(self.idle_ms),
            span(self.ttl_ms)
        );
        match d.switch {
            true => format!("{head}, {from} to {}", d.profile),
            false => format!("{head}, with no agreeing turn waited for"),
        }
    }
}

/// A span in the words a person reads: minutes under two hours, hours under
/// two days, else days.
fn span(ms: u64) -> String {
    const MIN: u64 = 60_000;
    match ms / MIN {
        m if m < 120 => format!("{m} min"),
        m if m < 48 * 60 => format!("{} h", m / 60),
        m => format!("{} days", m / (24 * 60)),
    }
}

impl RouteState {
    /// `route.v1` acts for the turn: its pack is on, and Jev's breaker was
    /// closed when the turn asked. The turn's own failed calls do not change it.
    pub(super) fn live(&self) -> bool {
        self.mode == Some(PackMode::Live) && !self.breaker_open
    }
}

/// Where an effort is decided: whether the verdict acts, and whether it is a
/// checkpoint's, whose raise the sticky rule does not hold (theseus-53ujg.3).
#[derive(Clone, Copy)]
pub(super) struct EffortAt {
    acts: bool,
    checkpoint: bool,
}

impl EffortAt {
    /// The inbound point's: `acts` when the turn reads a live verdict.
    pub(super) fn inbound(acts: bool) -> Self {
        Self {
            acts,
            checkpoint: false,
        }
    }

    /// A checkpoint's, which acts.
    pub(super) fn checkpoint() -> Self {
        Self {
            acts: true,
            checkpoint: true,
        }
    }
}

impl RouteState {
    /// The first compile has still to decide where the turn runs, and may be made again.
    pub(super) fn deciding(&self) -> bool {
        self.asked || self.defer_persist
    }
}

/// What came of the wait.
#[derive(Debug, Clone, PartialEq)]
pub enum Got {
    /// The verdict, or none (Jev gave none, or nothing was sent).
    Verdict(Option<Verdict>),
    /// The wait ended first.
    Late,
}

/// What came of the wait, how long it took after the compile, and when
/// `route.v1`'s request came back, if it had (theseus-ddbi).
pub struct Waited {
    pub got: Got,
    pub waited: Duration,
    pub answered: Option<tokio::time::Instant>,
    /// The reply's shape the verdict's judgment answered (issue 131).
    pub shape: Option<crate::judge::quick::Shape>,
    /// What the split was answered.
    pub split: Option<crate::routing::Pick>,
}

/// The row's times (theseus-ddbi), and the compile's estimate it was made at.
#[derive(Default)]
pub(super) struct Timed {
    est_tokens: u64,
    waited: Duration,
    late: bool,
    answered_ms: Option<u64>,
}

impl Timed {
    /// The times of a turn that waited `w` for its verdict from `started`.
    fn of(w: &Waited, late: bool, started: std::time::Instant) -> Self {
        let answered = w
            .answered
            .map(|at| at.into_std().saturating_duration_since(started));
        Self {
            est_tokens: 0,
            waited: w.waited,
            late,
            answered_ms: answered.map(|d| d.as_millis() as u64),
        }
    }
}

/// What a test runs on the turn's thread just before the turn's first compile
/// (`compile_routed`), once the turn's route calls are out.
#[cfg(test)]
type Hook = Box<dyn FnOnce() + Send>;

/// A test's seam, as [`super::admit_hook`] is at the input's frame: what runs
/// just before the first compile of the next turn of a session, once. It holds
/// the turn where it reads Jev's breaker, so a test can settle what its own
/// calls did to the breaker first.
#[cfg(test)]
static BEFORE_FIRST_COMPILE: std::sync::Mutex<Vec<(String, Hook)>> =
    std::sync::Mutex::new(Vec::new());

/// Run `f` just before the first compile of the next turn of `session_id`.
#[cfg(test)]
pub(crate) fn first_compile_hook(session_id: &str, f: Hook) {
    BEFORE_FIRST_COMPILE
        .lock()
        .unwrap()
        .push((session_id.to_string(), f));
}

#[cfg(test)]
fn before_first_compile(session_id: &str) {
    let hook = {
        let mut hooks = BEFORE_FIRST_COMPILE.lock().unwrap();
        hooks
            .iter()
            .position(|(s, _)| s == session_id)
            .map(|i| hooks.remove(i).1)
    };
    if let Some(f) = hook {
        f();
    }
}

/// Run `compile`, then wait for the verdict at most `max_wait` after it
/// ends (not waiting at all when `wait` is false): the verdict's call
/// started before the compile, so its time runs beside it.
pub async fn beside<F: Future>(
    compile: F,
    rx: &mut Option<RouteWait>,
    max_wait: Duration,
    wait: bool,
) -> (F::Output, Waited) {
    let out = compile.await;
    let t0 = tokio::time::Instant::now();
    let came = match (rx.as_mut(), wait) {
        (None, _) => Some(None),
        (Some(rx), true) => match tokio::time::timeout(max_wait, rx).await {
            Ok(Ok(a)) => Some(Some(a)),
            Ok(Err(_)) => Some(None),
            Err(_) => None,
        },
        (Some(rx), false) => match rx.try_recv() {
            Ok(a) => Some(Some(a)),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => Some(None),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => None,
        },
    };
    let waited = t0.elapsed();
    let (got, answered, shape, split) = match came {
        Some(Some(a)) => (Got::Verdict(a.verdict), Some(a.at), a.shape, a.split),
        Some(None) => (Got::Verdict(None), None, None, None),
        None => (Got::Late, None, None, None),
    };
    (
        out,
        Waited {
            got,
            waited,
            answered,
            shape,
            split,
        },
    )
}

impl TurnRunner {
    /// Whether `route.v1` is asked for a turn: `[routing]` over the judge's ladder, and
    /// never for a turn whose profile the owner chose, whose choice stands (issue 176).
    pub(super) fn route_mode(&self, target: &Target, session: &str) -> PackMode {
        let m = self.cfg.routing.pack_mode(
            self.judge
                .mode_for(&self.judge.placed(ROUTE_PACK, session), session)
                .mode,
        );
        match target.chosen {
            Some(_) => PackMode::Off,
            None => m,
        }
    }

    /// Where a turn starts, routing's state read (theseus-9yyr). A person's
    /// message runs on the session's routed profile only while `route.v1`
    /// acts live for it: `[routing]` on and live, the judge on, the ladder's
    /// rung not rolled back, and Jev reachable. Once it does not, or once the
    /// owner has switched the live profile since the session's last turn
    /// began (`profile.use`, a turn of any kind), the session's `routed` is
    /// cleared, in the turn's own session write (no frame of its own), and the
    /// turn runs on its own profile, as if routing had never moved it. A
    /// message the owner pinned (`-P`, `-p`, `-m`) runs where it names and
    /// changes nothing.
    ///
    /// A held turn (the session's hold, a pin since 2026-12-02) is the
    /// owner's later word for the session. Every one, a continuation's too,
    /// tells route.v1's ladder that the routed turn before it is no longer the
    /// session's last (`JudgeService::held`), so a pin after it is no pin
    /// after a routed turn. A conversation's held message also clears the
    /// move, as a switched live profile does, so letting go starts it from
    /// its own base (a held message cleared it while a hold was routed,
    /// through `same_base`); its base is resolved again for each message. A
    /// held continuation, and every turn of a task, keeps the move and its
    /// `from`, as continuations always have: a task's base lives nowhere
    /// else, and its checkpoints read it again once the hold is let go.
    /// Returns the mode it read, which the inbound point takes rather than
    /// reading it again.
    pub(super) fn route_base(
        &self,
        session: &mut SessionRecord,
        target: Target,
        input: bool,
    ) -> (Target, Option<PackMode>) {
        let held = target.chosen.as_deref().is_some_and(Target::is_held);
        if held {
            self.judge.held(&session.session_id);
        }
        if session.routed.is_none() {
            return (target, None);
        }
        let clears = held && input && session.task.is_none();
        if clears || self.switched_since(session) {
            session.routed = None;
            return (target, None);
        }
        if !input || target.chosen.is_some() {
            return (target, None);
        }
        if !Self::same_base(session, &target) {
            session.routed = None;
            return (target, None);
        }
        let mode = self.route_mode(&target, &session.session_id);
        if mode == PackMode::Off || !self.judge.reachable() {
            // Before the ladder's warm read route.v1 is not asked
            // (theseus-289c): this turn runs at its base, and the move is
            // kept for the read ladder to answer.
            if self.judge.ladder().is_loaded() || !self.judge.config().enabled {
                session.routed = None;
            }
            return (target, Some(mode));
        }
        let routed = session.routed.as_ref().and_then(|r| r.profile.as_deref());
        let target = match routed {
            Some(p) if p != target.profile => self
                .resolve_target(&target.profile, Some(p), None, None)
                .map(|moved| self.look_target(&session.session_id, moved.speaking_as(&target)))
                .unwrap_or(target),
            _ => target,
        };
        (target, Some(mode))
    }

    /// The turn's base is the one routing moved the session from
    /// (theseus-0j2.17). `target` is where the message runs without routing:
    /// the place's profile or the live one, or the profile the pane carried,
    /// which `turn_submit` reads as the session's `from` when it is only the
    /// routed one. Compared by the profile's name, as a session unrouted
    /// follows its profile: a model changed under the name reaches it there.
    /// A record from before `from` takes the turn's base as it, so it reads
    /// as before.
    fn same_base(session: &mut SessionRecord, target: &Target) -> bool {
        let Some(r) = session.routed.as_mut().filter(|r| r.profile.is_some()) else {
            return true;
        };
        r.from.get_or_insert_with(|| target.profile.clone()) == &target.profile
    }

    /// The owner switched the live profile after the session's last turn
    /// began: routing's move was made before the owner's latest word.
    fn switched_since(&self, session: &SessionRecord) -> bool {
        let at = self.live_switched.at(&self.store);
        at > 0
            && session
                .last_turn_id
                .as_deref()
                .and_then(crate::id_ms)
                .is_none_or(|began| began < at)
    }

    /// The inbound point's answer: the verdict's channel, kept for the first
    /// compile, and whether Jev's breaker was open as the asks were begun.
    pub(super) fn route_asked(
        t: &mut Turn<'_>,
        wait: Option<RouteWait>,
        mode: PackMode,
        images: bool,
        breaker_open: bool,
    ) {
        t.route.asked = wait.is_some() || t.target.chosen.is_some() || t.route.steer.is_some();
        t.route.wait = wait;
        t.route.mode = Some(mode);
        t.route.images = images;
        t.route.breaker_open = breaker_open;
    }

    /// Every configured profile, as routing weighs it: usable when its
    /// provider is built, its key settled (or not on the board), and its
    /// model priced.
    pub(super) fn route_profiles(&self) -> routing::Profiles {
        self.route_profiles_for(Weight::default())
    }

    /// [`Self::route_profiles`], each weighed against the request `w` at its model's own figures (issue 131): a
    /// profile whose model's window, with the profile's output and the compiler's headroom beside it, cannot take the
    /// request at its upper bound is unusable for it (`routing::model::TOO_BIG`, the hard fit); one whose plan's
    /// tokens a minute cannot take its plain estimate and the output even in a fresh minute is unusable too
    /// (`routing::model::PER_MINUTE`, the soft fit). The floor falls back from a pick of either as from any profile
    /// that cannot run the turn. Nothing weighed fits anywhere.
    pub(super) fn route_profiles_for(&self, w: Weight) -> routing::Profiles {
        // A provider whose key names no item (the template's placeholder) has
        // no key, so a pick on it falls back at pick time.
        self.cfg
            .all_profiles()
            .iter()
            .map(|(name, p)| {
                let entry = self.catalog.get(&p.model);
                let key = self
                    .cfg
                    .all_providers()
                    .get(&p.provider)
                    .map(|pr| pr.api_key_secret.clone());
                let unusable = if !self.providers.contains_key(&p.provider) {
                    Some("provider")
                } else if key.is_some_and(|k| {
                    !matches!(
                        self.secrets.state_of(&k),
                        None | Some(crate::secrets::SecretState::Ready(_))
                    )
                }) || self.cfg.provider_without_key(&p.provider).is_some()
                {
                    Some("key")
                } else if entry.is_none() {
                    Some("unpriced")
                } else {
                    entry.and_then(|e| self.too_big(name, p, e, w))
                };
                (
                    name.clone(),
                    routing::Profile {
                        provider: p.provider.clone(),
                        model: p.model.clone(),
                        unusable,
                        short_cost: entry.map(routing::short_cost),
                        vision: entry.is_some_and(|e| e.vision),
                    },
                )
            })
            .collect()
    }

    /// Why `w` does not fit profile `name` running `e`'s model, if it does not (issue 131): the window, weighed hard
    /// (the upper bound and the compiler's headroom, `view_step::CALL_HEADROOM`), or the plan's tokens a minute,
    /// weighed soft (the plain estimate and the output alone).
    pub(super) fn too_big(
        &self,
        name: &str,
        p: &crate::config::ProfileConfig,
        e: &crate::catalog::CatalogEntry,
        w: Weight,
    ) -> Option<&'static str> {
        // The request as compiled with the pick's own tools (issue 132).
        let w = self.picked(p, w);
        let (upper, plain) = w.at(e.bytes_per_token);
        let limit = self.working_limit(name, &p.model);
        let need = match upper {
            0 => 0,
            n => n + super::view_step::CALL_HEADROOM,
        };
        if !routing::model::fits_within(e, p.max_output_tokens, limit, need) {
            return Some(routing::model::TOO_BIG);
        }
        let minute = self.minute_limit(&p.model)?;
        // The output a call on the profile reserves: its own cap, else the model's.
        let out = p.max_output_tokens.unwrap_or(e.max_output_tokens);
        (!routing::model::fits_minute(minute, Some(out), plain))
            .then_some(routing::model::PER_MINUTE)
    }

    /// The loop's compile, routed: on the first loop of a turn that asked
    /// `route.v1`, the compile, the wait beside it, and the decision, then
    /// what the turn's recall becomes (`recall_routed`); else the compile.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn compile_routed<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        provider: &mut Option<Arc<dyn Provider>>,
        slot: &'a OnceLock<Target>,
        force: bool,
        strip: Option<&'static str>,
        overflow: Option<&Overflowed>,
        i: u32,
    ) -> Result<Result<Compiled, Failure>> {
        // The compile step's future is boxed (situations' join fix, 35a):
        // inline, the turn's future overflowed a 2 MiB stack in debug builds.
        let (asked, rx) = (std::mem::take(&mut t.route.asked), t.route.wait.take());
        if !asked || i != 0 {
            return Box::pin(self.compile_step(t, session, spec, force, strip, overflow, i)).await;
        }
        #[cfg(test)]
        before_first_compile(t.tc.session_id);
        let mut compiled = self
            .compile_first(
                t, session, spec, provider, slot, force, strip, overflow, i, rx,
            )
            .await;
        if let Ok(Ok(c)) = &mut compiled {
            self.apply_effort(t, spec, c);
        }
        Self::recall_routed(t);
        compiled
    }

    /// Jev's effort, when it applies, on the spec (every later loop's
    /// compile) and on the request the first compile made (theseus-qe3v). A
    /// model that takes per-message effort keeps the top-level one, and the
    /// cache of the messages with it: the turn's level is a message before
    /// the turn's own (theseus-o719).
    fn apply_effort(&self, t: &Turn<'_>, spec: &mut RequestSpec, c: &mut Compiled) {
        let Some(e) = t.route.effort.filter(EffortDecision::applied) else {
            return;
        };
        let entry = self.catalog.get(&c.request.model);
        if crate::compiler::effort::takes(spec, entry, &c.request.model) {
            spec.turn_effort = e.ran;
            crate::compiler::effort::retarget(&mut c.request, spec, entry);
            c.messages = c.request.messages.len();
        } else {
            // `sent` is the previous request's level when the sticky rule held it.
            spec.effort = e.sent.or(e.ran);
            c.request.output_config = crate::compiler::output_config(entry, spec.effort);
        }
        // The request changed after its compile: what the turn records of it,
        // and the overflow retry's "same request" check, read its digest.
        c.digest = c.request.digest();
    }

    /// The effort rule for the profile the turn moves to (or its own), from
    /// the route pack's `effort` answer: none when the verdict has none.
    pub(super) fn route_effort(
        &self,
        t: &Turn<'_>,
        v: &Verdict,
        d: Option<&Decision>,
        (spec, tokens): (&RequestSpec, u64),
        at: EffortAt,
    ) -> Option<EffortDecision> {
        let answer = v.effort.as_ref()?;
        let profiles = self.cfg.all_profiles();
        let name = d.map_or(t.target.profile.as_str(), |d| d.profile.as_str());
        let (own, model) = match profiles.get(name).filter(|_| name != t.target.profile) {
            Some(p) => (p.effort, p.model.as_str()),
            None => (t.target.effort, t.target.model.as_str()),
        };
        let carried = v.turn != t.tc.turn_id;
        // Jev's level, or the pack's `no_match` under its bar; no bounds, gate or floor.
        // The sticky rule below is a cache rule and stays.
        let runs = effort::OpenRuns {
            own,
            takes: self.catalog.get(model).is_some_and(|e| e.effort),
        };
        let decided = effort::decide_open(runs, answer, at.acts, carried);
        Some(self.stick(t, spec, decided, answer, (model, tokens), at.checkpoint))
    }

    /// The effort a turn's request carries when no decision of Jev's set it (a
    /// pinned turn, which is asked none): the profile's own, as the compiler puts
    /// it on the wire (`compiler::effort::on_wire`: none for a model whose catalog
    /// row takes no effort, and a three-level model's nearest level), recorded
    /// only (`EffortReason::Recorded`).
    fn own_effort(&self, t: &Turn<'_>) -> EffortDecision {
        let entry = self.catalog.get(&t.target.model);
        EffortDecision {
            reason: effort::EffortReason::Recorded,
            ran: crate::compiler::effort::on_wire(entry, t.target.effort),
            sent: None,
        }
    }

    /// The first loop's compile, the wait for the verdict beside it, and the
    /// decision: the first compile kept, or a switch's compile.
    #[allow(clippy::too_many_arguments)]
    async fn compile_first<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        provider: &mut Option<Arc<dyn Provider>>,
        slot: &'a OnceLock<Target>,
        force: bool,
        strip: Option<&'static str>,
        overflow: Option<&Overflowed>,
        i: u32,
        mut rx: Option<RouteWait>,
    ) -> Result<Result<Compiled, Failure>> {
        let live = t.route.live();
        // Jev known unreachable (its last try failed to connect, and nothing
        // has answered since): no verdict will come in time, so the turn
        // does not wait for one (theseus-otny).
        let unreachable = self.judge.jev_unreachable();
        // A steered turn runs where the owner said: its wait, if any, is for the split alone.
        let steering = t.route.steer.take();
        let routes = live && steering.is_none();
        t.route.defer_persist = true;
        let max_wait = Duration::from_millis(self.cfg.routing.max_wait_ms);
        let wait = rx.is_some() && !unreachable && !t.route.breaker_open;
        let compile = Box::pin(self.compile_step(t, session, spec, force, strip, overflow, i));
        let (compiled, w) = beside(compile, &mut rx, max_wait, wait).await;
        // Missed: the turn decides without its own verdict (theseus-ddbi).
        let late = routes && w.got == Got::Late;
        if routes {
            self.judge.record_route_wait(w.waited, late);
        }
        // The row's times are the route's own; a turn that asked no route waited, if at all, for the split.
        let timed = match routes {
            true => Timed::of(&w, late, t.started),
            false => Timed::default(),
        };
        let (got, shape, split) = (w.got, w.shape, w.split);
        t.route.defer_persist = false;
        let compiled = match compiled? {
            Ok(c) => c,
            Err(f) => {
                let seen = (got, live, live && unreachable);
                let held = self.held(t, f, seen, rx, session, (timed, steering.as_ref()));
                return Ok(Err(held));
            }
        };
        let base = t.target.profile.clone();
        let (verdict, reason) = self.read_verdict(
            t,
            got,
            live,
            rx,
            session.last_turn_id.as_deref(),
            live && unreachable,
        );
        let ask = (&steering, &verdict, reason);
        let at = EffortAt::inbound(reason.is_none());
        // The cache the warm-cache guard weighs, read now (`warm_now`), so a
        // verdict carried from an earlier message is weighed against the cache
        // as it is: the turn's own model's, and only where staying keeps it
        // (`stay_keeps_cache`). Read for a cheap-tier pick alone, the one pick
        // the guard weighs.
        let cheap = verdict
            .as_ref()
            .and_then(|v| v.model.as_ref())
            .and_then(|m| m.ran())
            .is_some_and(|c| routing::model::CHEAP_TIER.contains(&c));
        let warm = cheap.then(|| self.warm_now(t)).flatten().filter(|m| {
            *m == t.target.model
                && self.stay_keeps_cache(t, spec, verdict.as_ref(), compiled.est_tokens, at)
        });
        // The fit weighs a pick by the request as it would be compiled for it (issue 131, `quick`).
        self.shaped(t, shape, (&steering, verdict.as_ref(), reason), &compiled);
        // Jev's tool picks (issue 137), where the route's wait ends (`picks_after_route`).
        // A turn that asked no route waits for them itself.
        self.picks_after_route(t, wait && routes).await;
        let (decision, cold, detour) = self.decide(t, session, ask, &compiled, warm.as_deref());
        t.route.cold = cold;
        t.route.detour = detour;
        t.route.quick = decision
            .as_ref()
            .and_then(|d| self.quick_for(t, d.profile != base));
        t.route.reads = (decision.as_ref()).is_some_and(|d| self.reads_for(t, d.profile != base));
        t.route.effort = verdict.as_ref().and_then(|v| {
            self.route_effort(t, v, decision.as_ref(), (&*spec, compiled.est_tokens), at)
        });
        // The turn's tools settled before this verdict landed, at the ordinary
        // ceiling (`turn::defer_tools`). Fix the budget from the verdict if no
        // pack fixed one, then give it the deep tier's ceiling where it earns
        // one, so the route row and the fan-out cue below both read the ceiling
        // the turn really admits at; the settle itself is `keep_first`'s for a
        // turn that stays on its own model, and `route_to`'s for a switch
        // (theseus-a2kh6).
        self.injection_read(t, verdict.as_ref(), reason);
        self.raise_tools(t, verdict.as_ref().filter(|_| reason.is_none()));
        self.engage_verdict(t, verdict.as_ref());
        let est_tokens = compiled.est_tokens;
        let timed = Timed {
            est_tokens,
            ..timed
        };
        let read = (verdict.as_ref(), decision.as_ref(), reason);
        self.routed(t, read, timed, steering.as_ref());
        let ran = decision.as_ref().map_or(&base, |d| &d.profile);
        self.fan_out_cue(t, spec, split.as_ref(), ran);
        // Who answers, the coding hint and the fan-out cue, now decided, in the harness's block beside the
        // message: a block that changed is laid again, and the first compile is not the call's.
        let relaid = self.now_relaid(t, spec)?;
        if routes {
            // A routed turn: the owner's pin of another profile within 10
            // minutes after it counts on route.v1's ladder (26a).
            self.judge.set_routed(t.tc.session_id, ran);
        } else if live {
            // His correction answered the routed turn before it.
            self.judge.held(t.tc.session_id);
        }
        let again = (force, strip, overflow);
        let Some(d) = decision else {
            return self
                .stays_on_its_own(t, session, spec, compiled, (again, relaid), i)
                .await;
        };
        Self::hold_next(session, &d.hold);
        let Some((target, p)) = self.switch_target(t, &base, &d) else {
            return self
                .stays_or_quick(t, session, spec, compiled, (again, relaid), i)
                .await;
        };
        // The first compile is not the call's: its rows go with it.
        Self::drop_first(t);
        let from = QuickFrom::of(t.target, session);
        self.routed_to(t, session, spec, slot, target, &d).await?;
        *provider = Some(p);
        self.quick_moved(t, spec, from)?;
        Box::pin(self.compile_step(t, session, spec, force, strip, overflow, i)).await
    }

    /// Where a decision sends the turn: the target its profile resolves to,
    /// speaking as the turn's own, and the provider that serves it. None where
    /// the turn stays on its own: the decision names the session's own
    /// profile (`base`), one that does not resolve, or one with no provider.
    fn switch_target(
        &self,
        t: &Turn<'_>,
        base: &str,
        d: &Decision,
    ) -> Option<(Target, Arc<dyn Provider>)> {
        if d.profile == base {
            return None;
        }
        let target = match self.resolve_target(base, Some(&d.profile), None, None) {
            Ok(tg) => self.look_target(t.tc.session_id, tg.speaking_as(t.target)),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), profile = %d.profile, "routing: the profile did not resolve; the session's own runs");
                return None;
            }
        };
        let p = self.providers.get(&target.provider).cloned()?;
        Some((target, p))
    }

    /// The decision's hold on the session's routed record, which goes once it
    /// holds nothing.
    fn hold_next(session: &mut SessionRecord, hold: &HoldNext) {
        let routed = session.routed.get_or_insert_with(Default::default);
        match hold {
            HoldNext::Keep => {}
            HoldNext::Clear => routed.hold = None,
            HoldNext::Set(h) => routed.hold = Some(h.clone()),
        }
        if session.routed.as_deref() == Some(&Default::default()) {
            session.routed = None;
        }
    }

    /// A compile failed (every failure comes here): the verdict is read, and
    /// `f` goes on as it was.
    /// The turn is still counted in the route's books (theseus-qiyxq): its
    /// `route.decided` row (no decision, so the profile it would have run on
    /// and a reason of the verdict's absence or kind; the wait, `late`,
    /// `answered_ms` and the steering are the turn's own, theseus-m1a51) and
    /// the correction memory's note, so route stats count these turns. Not the
    /// persona: no persona answers the fixed line.
    fn held(
        &self,
        t: &mut Turn<'_>,
        f: Failure,
        (got, live, unreachable): (Got, bool, bool),
        rx: Option<RouteWait>,
        session: &SessionRecord,
        (timed, steering): (Timed, Option<&Steering>),
    ) -> Failure {
        let last = session.last_turn_id.as_deref();
        let (verdict, reason) = self.read_verdict(t, got, live, rx, last, unreachable);
        self.routed(t, (verdict.as_ref(), None, reason), timed, steering);
        f
    }

    /// The turn in the route's books: its `route.decided` row, and the correction memory's note. None for a turn
    /// that had no route to decide: routing off, and nobody chose its model.
    fn routed(
        &self,
        t: &mut Turn<'_>,
        (verdict, decision, reason): (Option<&Verdict>, Option<&Decision>, Option<Reason>),
        timed: Timed,
        steering: Option<&Steering>,
    ) {
        let on = self.cfg.routing.pack_mode(PackMode::Live) == PackMode::Live;
        if t.route.mode != Some(PackMode::Live) && !(on && t.target.chosen.is_some()) {
            return;
        }
        self.record_route(t, verdict, decision, reason, timed, steering);
        self.note_routed(t, verdict, decision);
    }

    /// The verdict the turn reads, or why it has none: its own, else a late
    /// one of the session's last message. A wait that ended first leaves the verdict to the next message.
    /// Every message takes the session's late verdict, and keeps it only when
    /// it was asked for `last_turn`, the session's turn just before this one:
    /// a late verdict applies to the next message alone, never to a later one
    /// (theseus-6n5j). Under route.v10 every pick carries: there is no detour.
    fn read_verdict(
        &self,
        t: &Turn<'_>,
        got: Got,
        live: bool,
        rx: Option<RouteWait>,
        last_turn: Option<&str>,
        unreachable: bool,
    ) -> (Option<Verdict>, Option<Reason>) {
        let sid = t.tc.session_id;
        let stale = self.judge.take_late(sid);
        let late = || stale.filter(|v| Some(v.turn.as_str()) == last_turn);
        let unasked = match t.target.chosen {
            Some(_) => Reason::Pinned,
            None => Reason::NoVerdict,
        };
        match (got, live) {
            (_, false) => (None, Some(unasked)),
            (Got::Verdict(Some(v)), true) => (Some(v), None),
            (Got::Verdict(None), true) => match late() {
                Some(v) => (Some(v), None),
                None => (None, Some(Reason::NoVerdict)),
            },
            (Got::Late, true) => {
                let judge = self.judge.clone();
                let s = sid.to_string();
                // A brief's late verdict picks nothing, now or for a later message.
                let keep = !t.route.brief;
                tokio::spawn(async move {
                    let Some(rx) = rx else { return };
                    if let Ok(Answered {
                        verdict: Some(v), ..
                    }) = rx.await
                    {
                        if keep {
                            judge.set_late(&s, v);
                        }
                    }
                });
                match late() {
                    Some(v) => (Some(v), None),
                    None if unreachable => (None, Some(Reason::Unreachable)),
                    None => (None, Some(Reason::Late)),
                }
            }
        }
    }

    /// The decision the turn's verdict (or steer) makes.
    fn decide(
        &self,
        t: &Turn<'_>,
        session: &SessionRecord,
        (steering, verdict, reason): (&Option<Steering>, &Option<Verdict>, Option<Reason>),
        compiled: &Compiled,
        warm: Option<&str>,
    ) -> (Option<Decision>, Option<Cold>, bool) {
        let fixed = self.fixed_prefix_tokens(&t.target.model, compiled);
        let context = compiled.est_tokens.saturating_sub(fixed);
        match (steering, verdict, reason) {
            (Some(s), _, _) => (Some(self.decide_steer(t, session, s)), None, false),
            (None, Some(v), None) => match self.detour(t, v) {
                Some(d) => (Some(d), None, true),
                None => {
                    let (d, cold) =
                        self.decide_route(t, session, v, (context, compiled.est_tokens), warm);
                    (Some(d), cold, false)
                }
            },
            _ => (None, None, false),
        }
    }

    /// A quick reply's one-turn detour (issue 131, part 3; the owner, 2026-12-16 22:27: trivial messages should go
    /// to Cerebras), where the turn's shape says quick and Jev's sure pick names another model that can run it
    /// (`routing::model::detour`): the move goes at once, past the cache hold and the warm-cache guard, and leaves
    /// the session where it was. Not for a task's brief, which picks the task's base.
    ///
    /// A sure pick of a `routing::model::ONE_TURN` option (gpt_oss) is a detour whatever the shape (build 259): on
    /// 2026-12-17 a quick message on a long DM had `history` under its bar (`recent` at 0.40), so its shape was not
    /// quick, and the cache hold kept a 0.96 pick of gpt_oss waiting for an agreeing turn. Such a reply is compiled
    /// whole for the pick (tools and history), where the fit weighs it so.
    fn detour(&self, t: &Turn<'_>, v: &Verdict) -> Option<Decision> {
        if t.route.brief {
            return None;
        }
        let quick = t.route.shape.and_then(|s| s.quick()).is_some();
        if !quick && !routing::model::one_turn(v) {
            return None;
        }
        let profiles = self.route_profiles_for(t.route.request);
        let ask = routing::Ask {
            verdict: v,
            base: &t.target.profile,
            context_tokens: 0,
            hold: None,
            images: t.route.images,
        };
        routing::model::detour(&self.cfg.routing, &profiles, &ask)
    }

    /// What routing's cache hold leaves out of what it weighs (theseus-ataas):
    /// the request's universal prefix, the tool definitions and the header
    /// block, in tokens at the model's own figures. Every session of every
    /// place class carries it identically, before a word is said and after a
    /// thousand, so it is no measure of what a conversation has accumulated —
    /// and weighing it put an ordinary turn within single tokens of
    /// `cold_switch_tokens`, where eighteen characters of the model-facing
    /// tools note decided which model answered.
    ///
    /// The looser of the model's two figures (bytes a token) converts it, so a
    /// mixed prefix of tool JSON and header text is under-counted rather than
    /// over-counted: the hold keeps a little of the prefix rather than none of
    /// it.
    pub(crate) fn fixed_prefix_tokens(&self, model: &str, compiled: &Compiled) -> u64 {
        let bytes = compiled.cache.universal_prefix_bytes();
        let rates = self.catalog.get(model).map_or_else(
            || crate::catalog::TokenRates::of(model),
            |e| e.bytes_per_token,
        );
        (bytes as f64 / rates.json.max(rates.text).max(1.0)) as u64
    }

    /// The switch rule over the usable profiles: Jev's pick, under the data
    /// rule's floor, the cache hold and the warm-cache guard. `context` is the
    /// session's own, the estimate less the universal prefix
    /// ([`Self::fixed_prefix_tokens`]); `prefix` is the whole estimate, what a
    /// switch would write cold. The profiles are weighed against the turn's
    /// request ([`Self::route_profiles_for`], issue 131). `warm` is the model the session's cache is warm
    /// on ([`Self::warm_now`]: its last reply's, while the cache lives), never
    /// read from the session record, whose target the turn's start already
    /// moved; the caller gives it only where it is the turn's own model and
    /// staying keeps that cache (`stay_keeps_cache`).
    ///
    /// On a conversation whose cache has gone cold ([`Self::cold`]) the turn is
    /// routed fresh instead (issue 106, `routing::model::fresh`), and the
    /// [`Cold`] comes back only where that changed the decision, so the row
    /// says `cold` only when the cold cache is why the turn went where it did.
    fn decide_route(
        &self,
        t: &Turn<'_>,
        session: &SessionRecord,
        v: &Verdict,
        (context, prefix): (u64, u64),
        warm: Option<&str>,
    ) -> (Decision, Option<Cold>) {
        if t.route.brief {
            return (self.decide_brief(t, v), None);
        }
        let usual = self.decide_warm(t, session, v, (context, prefix), warm);
        let Some(cold) = self.cold(t) else {
            return (usual, None);
        };
        let ask = routing::Ask {
            verdict: v,
            base: &t.target.profile,
            context_tokens: context,
            hold: None,
            images: t.route.images,
        };
        let own = Self::own_base(session, t);
        let profiles = self.route_profiles_for(t.route.request);
        let d = routing::model::fresh(&self.cfg.routing, &profiles, &ask, own);
        let changed = d.profile != usual.profile
            || d.switch != usual.switch
            || matches!(usual.hold, HoldNext::Set(_));
        match changed {
            true => (d, Some(cold)),
            false => (usual, None),
        }
    }

    /// Whether the session's prompt cache has gone cold (issue 106): a
    /// conversation that has replied before, whose newest reply is older than
    /// its model's cache lifetime (`JudgeService::warm_ttl`, the lifetime the
    /// warm-cache rules read, from `[cache] ttl` and the profiles'). None for a
    /// task's session (its `parent` is its parent's model, which the cold rule
    /// leaves alone), and for a session's first message, which is routed as a
    /// new conversation already.
    fn cold(&self, t: &Turn<'_>) -> Option<Cold> {
        if t.tc.task.is_some() {
            return None;
        }
        // The turn's own model's cache still lives: a quick reply's detour since (issue 131, part 3) left it warm,
        // however short the detour model's own cache life.
        if self.warm_on(t, &t.target.model) {
            return None;
        }
        let nodes = t.tc.store.transcript(t.tc.session_id).ok()?;
        let (_, last) = nodes
            .iter()
            .rev()
            .find(|(_, s)| s.is(crate::stub::Kind::AssistantMessage))?;
        let reply = last.node();
        let crate::node::Body::AssistantMessage { model, .. } = &reply.body else {
            return None;
        };
        let ttl_ms = self.judge.warm_ttl(Some(model), false);
        let idle_ms = theseus_protocol::now_unix_ms().saturating_sub(reply.created_at_ms);
        (idle_ms > ttl_ms).then_some(Cold { idle_ms, ttl_ms })
    }

    /// The switch rule on a warm or first-message session: [`Self::decide_route`]'s
    /// usual path.
    fn decide_warm(
        &self,
        t: &Turn<'_>,
        session: &SessionRecord,
        v: &Verdict,
        (context, prefix): (u64, u64),
        warm: Option<&str>,
    ) -> Decision {
        let profiles = self.route_profiles_for(t.route.request);
        let hold = session.routed.as_ref().and_then(|r| r.hold.clone());
        let ask = routing::Ask {
            verdict: v,
            base: &t.target.profile,
            context_tokens: context,
            hold: hold.as_ref(),
            images: t.route.images,
        };
        let d = routing::decide(&self.cfg.routing, &profiles, &ask);
        // route.v14: an unsure answer leans up to the mode model from a session
        // routing moved below it, and a held move back to it, or to the
        // session's own base, goes at once while that model's cache lives.
        let own = Self::own_base(session, t);
        let lives = |model: &str| self.warm_on(t, model);
        let d =
            routing::model::leave_dear(&self.cfg.routing, d, &ask, Some(own), &profiles, &lives);
        let d = routing::model::unsure_up(&self.cfg.routing, d, &ask, own, &profiles, &lives);
        let d = routing::model::warm_return(d, own, &profiles, &lives);
        // A move back to a model whose cache lives reads that cache: the guard
        // below prices a cheap-tier move as a cold one, so it does not weigh it.
        if routing::model::returns_warm(&d, own, &profiles, &lives) {
            return d;
        }
        let choice = v.model.as_ref().and_then(|m| m.ran()).unwrap_or_default();
        let warm = warm.map(|model| routing::model::Warm {
            model,
            prefix_tokens: prefix,
            period: crate::catalog::price_period_at(theseus_protocol::now_unix_ms()),
            catalog: &self.catalog,
        });
        routing::model::warm_guard(d, choice, &t.target.profile, &profiles, warm.as_ref())
    }

    /// The profile the session runs on without routing (route.v14's `own`): the
    /// base a move kept in `routed.from`, else the turn's own profile, which
    /// routing has not moved.
    pub(super) fn own_base<'s>(session: &'s SessionRecord, t: &'s Turn<'_>) -> &'s str {
        session
            .routed
            .as_ref()
            .filter(|r| r.profile.is_some())
            .and_then(|r| r.from.as_deref())
            .unwrap_or(&t.target.profile)
    }

    /// Whether `model`'s prompt cache still lives for the session: its newest
    /// reply from that model is no older than the cache's life for it
    /// (`JudgeService::warm_ttl`), the rule [`Self::warm_now`] reads for the
    /// last reply alone. Replies are in order, so the walk back stops at the
    /// first one older than that life.
    pub(super) fn warm_on(&self, t: &Turn<'_>, model: &str) -> bool {
        let Ok(nodes) = t.tc.store.transcript(t.tc.session_id) else {
            return false;
        };
        let ttl = self.judge.warm_ttl(Some(model), t.tc.task.is_some());
        let now = theseus_protocol::now_unix_ms();
        for (_, s) in nodes.iter().rev() {
            if !s.is(crate::stub::Kind::AssistantMessage) {
                continue;
            }
            let reply = s.node();
            if now.saturating_sub(reply.created_at_ms) > ttl {
                return false;
            }
            if matches!(&reply.body, crate::node::Body::AssistantMessage { model: m, .. } if m == model)
            {
                return true;
            }
        }
        false
    }

    /// The model the session's prompt cache is warm on now: its last reply's,
    /// while that reply is no older than the cache's life for its model
    /// (`JudgeService::warm_ttl`, at most five minutes in a task's session),
    /// the rule the route facts read. Read from the turn's own transcript at
    /// the decision, so a verdict carried from an earlier message is weighed
    /// against the cache as it is now; a request that failed wrote no reply,
    /// so it warms nothing.
    fn warm_now(&self, t: &Turn<'_>) -> Option<String> {
        // A quick reply's detour (issue 131, part 3) wrote the newest reply on another model, and left the turn's own
        // model's cache as warm as it was: staying reads it.
        if self.warm_on(t, &t.target.model) {
            return Some(t.target.model.clone());
        }
        let nodes = t.tc.store.transcript(t.tc.session_id).ok()?;
        let (_, last) = nodes
            .iter()
            .rev()
            .find(|(_, s)| s.is(crate::stub::Kind::AssistantMessage))?;
        let reply = last.node();
        let crate::node::Body::AssistantMessage { model, .. } = &reply.body else {
            return None;
        };
        let ttl = self.judge.warm_ttl(Some(model), t.tc.task.is_some());
        let age = theseus_protocol::now_unix_ms().saturating_sub(reply.created_at_ms);
        (age <= ttl).then(|| model.clone())
    }

    /// The `route.decided` row, and what the turn's result says.
    pub(super) fn record_route(
        &self,
        t: &mut Turn<'_>,
        verdict: Option<&Verdict>,
        decision: Option<&Decision>,
        reason: Option<Reason>,
        timed: Timed,
        steering: Option<&Steering>,
    ) {
        self.injection_read(t, verdict, reason);
        let base = t.target.profile.clone();
        let reason = decision.map_or(reason.unwrap_or(Reason::NoVerdict), |d| d.reason);
        // A decision the cold cache changed says so (issue 106); the reason
        // the rule would otherwise name stays in the open row's detail.
        let said = match (decision, t.route.cold) {
            (Some(_), Some(_)) => "cold",
            _ => reason.as_str(),
        };
        let source = steering
            .map(|_| "correction")
            .or(t.route.brief.then_some("task brief"));
        let profile = decision.map_or(base.clone(), |d| d.profile.clone());
        let answer = verdict.and_then(|v| v.effort.as_ref());
        let e = t.route.effort;
        let applied = e
            .filter(EffortDecision::applied)
            .and_then(|e| e.sent.or(e.ran));
        // A pinned turn is asked no effort, so it holds no decision: the row
        // says the profile's own that its request carries, as a recorded-only decision would.
        let row_effort = e.or_else(|| (reason == Reason::Pinned).then(|| self.own_effort(t)));
        let ran = self.ran_of(&profile);
        let open = self.open_row(t, verdict, reason, decision);
        let switch = decision.is_some_and(|d| d.switch);
        // Why it ran there, in one phrase, for every surface that prints the model (build 259).
        let why = why::words(&why::Placed {
            reason: said,
            switch,
            detour: t.route.detour && switch,
            quick: t.route.quick.is_some(),
            held: decision.is_some_and(|d| matches!(d.hold, HoldNext::Set(_))),
            pick: verdict
                .and_then(|v| v.model.as_ref())
                .map(|m| m.choice.as_str()),
            profile: &profile,
            source,
            trigger: None,
        });
        t.record(&fact::route::RouteDecided {
            mode: verdict.map(|v| v.mode.as_str()).filter(|m| !m.is_empty()),
            confidence: verdict.map(|v| v.confidence),
            judgment: verdict.map(|v| v.judgment.as_str()),
            from: &base,
            profile: &profile,
            reason: said,
            switch,
            detour: t.route.detour && switch,
            why: Some(why.clone()),
            est_tokens: timed.est_tokens,
            wait_ms: timed.waited.as_millis() as u64,
            late: timed.late,
            answered_ms: timed.answered_ms,
            source,
            follows: steering.map(|s| s.follows.as_str()),
            effort: answer.map(|a| a.level.as_str()),
            effort_confidence: answer.map(|a| a.confidence),
            effort_reason: row_effort.map(|e| e.reason.as_str()),
            effort_applied: applied.is_some(),
            effort_ran: row_effort.and_then(|e| e.ran).map(effort::name),
            effort_sent: row_effort.and_then(|e| e.sent).map(effort::name),
            checkpoint: None,
            injection: t
                .route
                .injection
                .as_ref()
                .map(super::tier::InjectionBudget::row),
            ran,
            open,
            model_probabilities: verdict
                .filter(|v| v.model.is_some())
                .and_then(|v| self.judge.odds(&v.judgment)),
        });
        let prior = t.route.result.take();
        let persona_shown = prior.and_then(|r| r.persona);
        t.route.result = Some(TurnRoute {
            mode: verdict.map(|v| v.mode.clone()).filter(|m| !m.is_empty()),
            reason: said.into(),
            from: base,
            source: source.map(str::to_string),
            effort: answer.map(|a| a.level.clone()),
            effort_reason: e.map(|e| e.reason.as_str().into()),
            effort_applied: applied.map(|e| effort::name(e).into()),
            persona: persona_shown,
            why: Some(why),
        });
    }

    /// route.v10's part of the row: the acting pack, Jev's pick and the block it
    /// picked (the pack's own words), and the words that qualify
    /// the reason, so `theseus why` can name it honestly in every case.
    fn open_row(
        &self,
        t: &Turn<'_>,
        verdict: Option<&Verdict>,
        reason: Reason,
        d: Option<&Decision>,
    ) -> Option<fact::route::RouteOpen> {
        let pack = self.judge.route_pack()?;
        let m = verdict.and_then(|v| v.model.as_ref());
        let block = m.and_then(|m| {
            let q = pack.questions.iter().find(|q| q.id == "model")?;
            let o = q.options.iter().find(|o| o.id == m.choice)?;
            o.means.clone()
        });
        let cold = d
            .zip(t.route.cold)
            .map(|(d, c)| c.words(&t.target.profile, d));
        let detail = cold.or_else(|| match reason {
            // route.v14: an unsure answer that moved the session up says so.
            Reason::Unsure => d.filter(|d| d.switch).map(|d| {
                let (from, to) = (&t.target.profile, &d.profile);
                match m.and_then(|m| Some((m, m.ran()?))) {
                    // A pick under its option's own bar (build 324).
                    Some((m, ran)) if ran != routing::model::PARENT => {
                        format!("{} under its own bar runs {ran}", m.choice)
                    }
                    _ if routing::model::option_of(&t.target.model)
                        == Some(routing::model::DEAR) =>
                    {
                        format!("an unsure answer keeps nothing on {from}: to {to}")
                    }
                    _ => format!("an unsure answer leans up: {from} to {to}, the mode model"),
                }
            }),
            Reason::Pinned => t.target.chosen.as_deref().map(routing::pin_words),
            Reason::Fallback => m.map(|m| self.fallback_words(t, &m.choice)),
            Reason::CacheHold => d.and_then(|d| match &d.hold {
                HoldNext::Set(h) => Some(format!("waits one agreeing turn for {}", h.mode)),
                // The warm-cache guard's stay (route.v13): it holds nothing.
                _ => m.map(|m| {
                    format!(
                        "{} costs more than {}'s warm cache for this message",
                        m.choice, t.target.model
                    )
                }),
            }),
            _ => None,
        });
        // The plan the answering model's key is on, and a quick reply's shape (issue 131).
        let profiles = self.cfg.all_profiles();
        let model = (d.and_then(|d| profiles.get(&d.profile)))
            .map_or(t.target.model.as_str(), |p| p.model.as_str());
        let detour = (t.route.detour).then_some(t.target.profile.as_str());
        let detail = match (detail, self.quick_words(model, t.route.quick, detour)) {
            (Some(a), Some(b)) => Some(format!("{a}; {b}")),
            (a, b) => a.or(b),
        };
        Some(fact::route::RouteOpen {
            pack: pack.name(),
            pick: m.map(|m| m.choice.clone()),
            pick_confidence: m.map(|m| m.confidence),
            block,
            detail,
        })
    }

    /// Why a pick could not run, in the words `theseus why` prints: no model
    /// for the option, no profile that runs it, its provider without a key
    /// (the whole message is `deepseek: no key`, never a reference), a model
    /// that cannot read the turn's images, or a request its window cannot take
    /// with the profile's output beside it (issue 131).
    fn fallback_words(&self, t: &Turn<'_>, pick: &str) -> String {
        let Some(model) = routing::model::model_of(pick) else {
            return format!("no model is named {pick}");
        };
        let profiles = self.route_profiles_for(t.route.request);
        let Some(name) = routing::model::profile_for(pick, &profiles) else {
            return format!("no profile runs {model}");
        };
        let p = &profiles[name];
        match p.unusable {
            Some("key" | "provider") => self
                .cfg
                .provider_without_key(&p.provider)
                .unwrap_or_else(|| format!("{}: no key", p.provider)),
            Some("unpriced") => format!("{model} is not priced"),
            Some(why @ (routing::model::TOO_BIG | routing::model::PER_MINUTE)) => {
                self.too_big_words(name, model, why, t.route.request)
            }
            _ if t.route.images && !p.vision => format!("{model} cannot read the images"),
            _ => format!("{name} cannot run it"),
        }
    }

    /// Why a request does not fit a profile, in words that name the limit that bound it (issue 131; the owner's rule
    /// that a report must not mislead): the model's window, weighed at the upper bound with the output and the
    /// compiler's headroom, or the plan's tokens a minute, weighed at the plain estimate with the output alone and
    /// never called a window. Shared by `theseus why`, a task's brief and a checkpoint.
    pub(super) fn too_big_words(&self, name: &str, model: &str, why: &str, w: Weight) -> String {
        let n = crate::narrative::thousands;
        let entry = self.catalog.get(model);
        let profile = self.cfg.all_profiles().get(name);
        let w = profile.map_or(w, |p| self.picked(p, w));
        let (upper, plain) = entry.map_or((w.upper, w.plain), |e| w.at(e.bytes_per_token));
        let out = (profile.and_then(|p| p.max_output_tokens))
            .map(u64::from)
            .or(entry.map(|e| u64::from(e.max_output_tokens)))
            .unwrap_or(0);
        let plan = self.catalog.plan(model);
        match why {
            routing::model::PER_MINUTE => {
                let tpm = (plan.and_then(|u| u.limits.tokens_per_minute)).unwrap_or(0);
                let which = plan.map_or(String::new(), |u| {
                    format!(" ({} plan {})", u.provider, u.plan)
                });
                format!(
                    "{model} cannot take this request in a minute: about {} tokens as compiled for it and {} of \
                     {name}'s output, more than the plan's {} tokens a minute{which}, which no fresh minute holds; \
                     its window is not what bound it",
                    n(plain),
                    n(out),
                    n(tpm)
                )
            }
            _ => {
                let window = entry.map_or(0, |e| {
                    let limit = self.working_limit(name, model);
                    limit.map_or(e.context_window, |l| l.min(e.context_window))
                });
                format!(
                    "{model} cannot take this request: about {} tokens at the estimate's upper bound, with {} of \
                     {name}'s output and {} of headroom, more than its {}-token window",
                    n(upper),
                    n(out),
                    n(super::view_step::CALL_HEADROOM),
                    n(window)
                )
            }
        }
    }

    /// Where the session's record says it runs: where it ran before a
    /// refusal's fallback (theseus-7gir.18), else the turn's.
    pub(super) fn ran_on(t: &Turn<'_>) -> TargetRef {
        let before = t.fallback.as_ref().map(|f| f.ran_on.clone());
        before.unwrap_or_else(|| TargetRef::from(t.target))
    }

    /// The first compile is not the call's: its deferred rows go (theseus-i4y7l).
    fn drop_first(t: &mut Turn<'_>) {
        t.route.deferred = None;
    }

    /// The turn runs on its own model: the first compile kept, or made again
    /// because the verdict earned its tools a deeper ceiling than they settled
    /// at (theseus-a2kh6).
    ///
    /// The tools settle once, at the turn's start, before any verdict has
    /// landed, so they settle at the ordinary ceiling whatever the turn turns
    /// out to be. A switch settles them again on its routed spec and compiles
    /// again anyway (`route_to`); a pick that stays on the session's model had
    /// no second settle at all, so a deep turn's call carried the ordinary set
    /// and its every loop admitted at the ordinary ceiling, whatever its route
    /// row said. Now such a turn drops its first compile and makes the call's
    /// request at the tier's ceiling, exactly as a switch does. Nothing else
    /// pays for it: a turn whose verdict had landed before its tools settled,
    /// and every ordinary turn, keeps its first compile.
    ///
    /// `again` is what a compile made again is made with, as `compile_step`
    /// takes it: the recompile the turn carries, the thinking a retry strips,
    /// and the window a request overflowed. `relaid`: the harness's block
    /// beside the message changed with the route (`now_relaid`), so the first
    /// compile does not carry what the call must.
    async fn stays_on_its_own<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        compiled: Compiled,
        (again, relaid): ((bool, Option<&'static str>, Option<&Overflowed>), bool),
        i: u32,
    ) -> Result<Result<Compiled, Failure>> {
        let behind = self.tools_behind(t) || self.picks_behind(t);
        if !relaid && !behind {
            return Self::keep_first(t, session, compiled, spec, i);
        }
        let (force, strip, overflow) = again;
        Self::drop_first(t);
        if behind {
            self.defer_tools(t, spec);
        }
        Box::pin(self.compile_step(t, session, spec, force, strip, overflow, i)).await
    }

    /// The turn stays on its own model ([`Self::switch_target`] found no move): a quick reply on that model's cold
    /// cache is compiled small (issue 131, `quick`), and any other turn is [`Self::stays_on_its_own`]'s.
    async fn stays_or_quick<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        compiled: Compiled,
        (again, relaid): ((bool, Option<&'static str>, Option<&Overflowed>), bool),
        i: u32,
    ) -> Result<Result<Compiled, Failure>> {
        let cold = self.warm_now(t).is_none();
        t.route.reads &= cold;
        let Some(h) = t.route.quick.filter(|_| cold) else {
            t.route.quick = None;
            if t.route.reads {
                return self.stays_reading(t, session, spec, again, i).await;
            }
            return self
                .stays_on_its_own(t, session, spec, compiled, (again, relaid), i)
                .await;
        };
        let (force, strip, overflow) = again;
        Self::drop_first(t);
        self.quick_shaped(t, spec, h)?;
        Box::pin(self.compile_step(t, session, spec, force, strip, overflow, i)).await
    }

    /// The first compile is the one the call uses: persist it, and record
    /// its rows, as the compile step would have.
    fn keep_first(
        t: &mut Turn<'_>,
        session: &mut SessionRecord,
        mut compiled: Compiled,
        spec: &RequestSpec,
        i: u32,
    ) -> Result<Result<Compiled, Failure>> {
        if compiled.new_compilation
            && session.compilation_id.as_deref() != Some(&compiled.compilation.id)
        {
            Self::keep_blocks(t, &mut compiled);
            Self::persist_compilation(t.tc.store, &compiled, session)?;
            super::view_step::kept::record_kept(t, &compiled);
        }
        if let Some(d) = t.route.deferred.take() {
            Self::compiled_rows(t, &d.summary, &compiled, spec, (d.c0, d.c1), i);
        }
        // Its compile carries the recall's drops (theseus-3urn).
        t.recall.drops.clear();
        Ok(Ok(compiled))
    }

    /// Move the turn to `target`: its spec, and for a switch the session's
    /// routed profile and `last_target`.
    pub(super) fn route_to<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        slot: &'a OnceLock<Target>,
        target: Target,
        d: &Decision,
    ) -> Result<()> {
        if slot.set(target).is_err() {
            anyhow::bail!("a turn routes once");
        }
        let base = t.target.profile.clone();
        let target = slot.get().expect("set");
        t.target = target;
        t.tc.target = Some(target);
        // The root names where the call goes, as the call's own span does:
        // the turn's metrics read its model (theseus-490i).
        t.trace.set_root(json!({
            "profile": target.profile,
            "provider": target.provider,
            "model": target.model,
        }));
        *spec = self.spec_for(t, session, target);
        // A quick reply's detour moves this turn alone: the session's model, routing record and last target stay.
        if d.switch && !t.route.detour {
            session.last_target = Some(TargetRef::from(target));
            if t.route.brief {
                // The class's profile is the task's base, not a move from
                // its parent's model (theseus-ypnxt.7).
                session.routed = None;
                return Ok(());
            }
            // The base it was moved from, kept through later switches; a
            // switch back to it ends the move (theseus-0j2.17).
            let r = session.routed.get_or_insert_with(Default::default);
            if r.from.get_or_insert(base) == &target.profile {
                (r.profile, r.from) = (None, None);
            } else {
                r.profile = Some(target.profile.clone());
            }
            if session.routed.as_deref() == Some(&Default::default()) {
                session.routed = None;
            }
        }
        Ok(())
    }
}

impl TurnRunner {
    /// The spec a turn's request takes on `target`: its profile's, with the session's block, the walk,
    /// a helper's part and the tools settled for it (`route_to`, and a quick reply's way back,
    /// `quick_rate_limited`).
    pub(super) fn spec_for(
        &self,
        t: &mut Turn<'_>,
        session: &SessionRecord,
        target: &Target,
    ) -> RequestSpec {
        let (mut s, _) = self.request_spec(target, session.kind, t.tc.place());
        (s.session_text, t.own_file) = self.session_block_and_own(t.tc.dir, t.tc.place());
        s.walk = self.walk(t.tc.session_id, t.tc.place().class);
        if self.input_alone(t.tc.session_id) {
            Self::alone(&mut s);
        }
        self.helper_spec(&mut s, t.tc.session_id);
        self.defer_tools(t, &mut s);
        if t.route.fan_out {
            self.defer_cued(t, &mut s);
        }
        s
    }
}

/// The META key of the owner's last switch of the live profile, in Unix
/// milliseconds (`profile.use`, theseus-9yyr). A new key: no store format.
pub const SWITCHED: &str = "live_profile.switched_ms";

/// The owner's last switch of the live profile, 0 for none: read from
/// [`SWITCHED`] at the first turn of a routed session after a start (never
/// on the start path), and moved by each switch once its record is written.
#[derive(Default)]
pub struct LiveSwitched(OnceLock<AtomicU64>);

impl LiveSwitched {
    pub fn at(&self, store: &crate::store::Store) -> u64 {
        self.0
            .get_or_init(|| {
                let read = store.get_meta::<u64>(SWITCHED);
                AtomicU64::new(read.ok().flatten().unwrap_or(0))
            })
            .load(Ordering::Relaxed)
    }

    pub fn moved(&self, ms: u64) {
        self.0
            .get_or_init(|| AtomicU64::new(ms))
            .store(ms, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(mode: &str) -> Verdict {
        Verdict {
            mode: mode.into(),
            confidence: 0.9,
            effort: None,
            judgment: "jdg_1".into(),
            turn: "turn_1".into(),
            persona: None,
            model: None,
            work: None,
        }
    }

    /// The compile takes 100 ms; the verdict comes at `at` ms after the
    /// turn's start, or never. Returns when the call is released, in ms.
    async fn release(at: Option<u64>) -> (u64, Got) {
        let t0 = tokio::time::Instant::now();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut rx = Some(rx);
        tokio::spawn(async move {
            match at {
                Some(ms) => {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    let _ = tx.send(Answered {
                        verdict: Some(v("chat")),
                        shape: None,
                        split: None,
                        at: tokio::time::Instant::now(),
                        cost_micros: 0,
                    });
                }
                None => {
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    drop(tx);
                }
            }
        });
        let compile = tokio::time::sleep(Duration::from_millis(100));
        let (_, w) = beside(compile, &mut rx, Duration::from_millis(200), true).await;
        if let Some(ms) = at.filter(|_| w.got != Got::Late) {
            let came = w.answered.map(|a| (a - t0).as_millis() as u64);
            assert_eq!(came, Some(ms), "when the verdict came");
        }
        (t0.elapsed().as_millis() as u64, w.got)
    }

    /// On tokio's paused clock: a verdict that never comes releases the call
    /// exactly `max_wait_ms` after the compile ends; one 50 ms after the
    /// compile, then; one during the compile delays nothing.
    #[tokio::test(start_paused = true)]
    async fn the_wait_runs_beside_the_compile_and_never_past_its_bound() {
        assert_eq!(release(None).await, (300, Got::Late));
        assert_eq!(
            release(Some(150)).await,
            (150, Got::Verdict(Some(v("chat"))))
        );
        assert_eq!(
            release(Some(40)).await,
            (100, Got::Verdict(Some(v("chat"))))
        );
        assert_eq!(release(Some(299)).await.0, 299);
        assert_eq!(release(Some(301)).await, (300, Got::Late));
    }

    /// A dropped sender (nothing sent: the day's limit, a failed prepare)
    /// ends the wait at once; not waiting reads only what is there.
    #[tokio::test(start_paused = true)]
    async fn nothing_sent_waits_for_nothing() {
        let t0 = tokio::time::Instant::now();
        let (tx, rx) = tokio::sync::oneshot::channel::<Answered>();
        let mut rx = Some(rx);
        drop(tx);
        let (_, w) = beside(async {}, &mut rx, Duration::from_millis(200), true).await;
        assert_eq!((t0.elapsed().as_millis(), w.got), (0, Got::Verdict(None)));
        assert!(w.answered.is_none());
        let (_tx, rx) = tokio::sync::oneshot::channel::<Answered>();
        let mut rx = Some(rx);
        let (_, w) = beside(async {}, &mut rx, Duration::from_millis(200), false).await;
        assert_eq!((t0.elapsed().as_millis(), w.got), (0, Got::Late));
    }

    /// An id's time is when `new_id` minted it, which `switched_since` reads
    /// from the session's last turn's id.
    #[test]
    fn an_ids_time_is_when_new_id_minted_it() {
        let before = theseus_protocol::now_unix_ms();
        let id = crate::new_id("turn");
        let after = theseus_protocol::now_unix_ms();
        let ms = crate::id_ms(&id).unwrap();
        assert!((before..=after).contains(&ms), "{before} {ms} {after}");
        assert_eq!(crate::id_ms("turn_c3"), None);
        assert_eq!(crate::id_ms("ses_old2"), None);
    }
}

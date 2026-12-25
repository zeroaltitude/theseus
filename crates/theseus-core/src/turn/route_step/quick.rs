//! A quick reply (issue 131, the owner's design of 2026-12-16 16:20): route.v23 answers, beside the model, whether
//! the reply needs a tool and how much of the conversation it leans on (`judge::quick`). A reply that needs neither
//! is compiled for the model that answers it with a small history budget and no tools:
//!
//! - **Its view** is assembled again with slot G (the window and the ladder) held to [`QUICK_HERE_TOKENS`] for a
//!   reply that leans on the last exchange or two, and to none for one that stands alone: the floor (the newest
//!   exchanges' words, the frame and the message) stays, as it does for any view (`view::budget`, rule 8).
//! - **No tool is offered**: the request carries no tool definitions.
//! - **Only where it saves**: on a switch to another model, whose cache is cold for this conversation anyway, or on
//!   the session's own model when its cache is cold. A turn that stays on a warm cache keeps its request whole,
//!   because dropping the tools would change the cached prefix and write it again.
//! - **Only an answer that acts**: this turn's own verdict, from a route pack that acts, each answer at its bar; a
//!   pinned or steered turn, a late verdict, and an unsure answer change nothing.
//!
//! The context fit weighs a pick by the request as it would be compiled for it ([`TurnRunner::least_request`]): the
//! first compile's upper bound less what its view may cut for a smaller window, and for a quick reply less its
//! tools and all but its small history too. A pick that cannot fit even so falls back (`routing::model::TOO_BIG`).
//!
//! A quick reply routed to another model that answers `429` is made again on the session's own model, its request
//! compiled as any turn's ([`TurnRunner::quick_rate_limited`]): a rate limit on the quick model never fails the turn.

use super::*;
use crate::judge::quick::{History, Shape};
use crate::view::record::Room;
use crate::view::select::Band;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_detour;
#[cfg(test)]
mod tests_one_turn;
#[cfg(test)]
mod tests_reads;

/// Slot G's allowance for a quick reply that leans on the last exchange or two, in tokens.
pub(crate) const QUICK_HERE_TOKENS: u64 = 4_000;

/// The share of what a view may cut that the fit counts on its cutting, in quarters: the view's count and the
/// request's estimate are not the same measure, so the fit credits three quarters of it (the safe side).
const CUT_CREDIT_QUARTERS: u64 = 3;

/// The `LoopCut` decision of a quick reply made again on the session's model after a `429`.
pub(crate) const QUICK_RATE_LIMITED: &str = "quick_rate_limited";

/// The `LoopCut` decision of a quick reply made again on the session's model after its own compile came to more than
/// the quick model's window or its plan's minute (issue 131, part 3).
pub(crate) const QUICK_REFUSED: &str = "quick_refused";

/// Where a quick reply moved from (issue 131): the turn's target, and the session's routed record and last target as
/// they stood before the move, which a `429` puts back whole ([`TurnRunner::quick_rate_limited`]).
pub(in crate::turn) struct QuickFrom<'a> {
    target: &'a Target,
    routed: Option<Box<crate::routing::Routed>>,
    last_target: Option<TargetRef>,
}

impl<'a> QuickFrom<'a> {
    pub(in crate::turn) fn of(target: &'a Target, session: &SessionRecord) -> Self {
        Self {
            target,
            routed: session.routed.clone(),
            last_target: session.last_target.clone(),
        }
    }
}

/// The view's room for a quick reply's history.
pub(crate) fn quick_room(h: History) -> Room {
    let here = match h {
        History::None => 0,
        History::Recent | History::Much => QUICK_HERE_TOKENS,
    };
    Room {
        here: Some(here),
        keep: Some(0),
        ..Room::default()
    }
}

impl TurnRunner {
    /// The target a quick reply's one-turn detour left (issue 131, part 3), which the session's record keeps as its
    /// last: none for any other turn, and none once a 429 sent the turn back there (`quick_rate_limited`).
    pub(in crate::turn) fn detoured_from(t: &Turn<'_>) -> Option<TargetRef> {
        let from = t.quick_from.as_ref().filter(|_| t.route.detour)?;
        Some(TargetRef::from(from.target))
    }

    /// The shape this turn may act on: its own fresh verdict's (the verdict is for this turn), live (no reason it
    /// does not act), neither pinned nor steered, and not a task's brief (a task's first turn is work, compiled
    /// whole).
    pub(super) fn shape_now(
        t: &Turn<'_>,
        shape: Option<Shape>,
        steering: &Option<Steering>,
        (verdict, reason): (Option<&Verdict>, Option<Reason>),
    ) -> Option<Shape> {
        let own = verdict.is_some_and(|v| v.turn == t.tc.turn_id);
        let free =
            steering.is_none() && t.target.chosen.is_none() && reason.is_none() && !t.route.brief;
        shape.filter(|_| own && free)
    }

    /// The turn's shape and the request the fit weighs (issue 131): [`Self::shape_now`]'s shape, and
    /// [`Self::least_request`] for a quick reply where the shape says one.
    pub(super) fn shaped(
        &self,
        t: &mut Turn<'_>,
        shape: Option<Shape>,
        (steering, verdict, reason): (&Option<Steering>, Option<&Verdict>, Option<Reason>),
        compiled: &Compiled,
    ) {
        t.route.shape = Self::shape_now(t, shape, steering, (verdict, reason));
        // He was asked what to do about something he mentioned, and "Saturday" is an answer that takes a tool (issue 167).
        if (self.tools.chat_acts).help_offered(t.tc.session_id, t.tc.turn_id) {
            t.route.shape = None;
        }
        let quick = t.route.shape.and_then(|s| s.quick());
        t.route.request = self.least_request(t, compiled, quick);
    }

    /// A quick reply the turn moved to another model (from `from`): compiled small, and sent back to `from` on a 429.
    /// A one-turn detour that is not compiled quick (a sure pick of `routing::model::ONE_TURN` whose shape is not
    /// quick, build 259) keeps `from` too: the turn's end keeps the session's own target as its last
    /// ([`Self::detoured_from`]), and a 429 or a refused compile there goes back to it, as a quick reply's does.
    pub(super) fn quick_moved<'a>(
        &self,
        t: &mut Turn<'a>,
        spec: &mut RequestSpec,
        from: QuickFrom<'a>,
    ) -> Result<()> {
        let Some(h) = t.route.quick else {
            if t.route.detour {
                t.quick_from = Some(from);
            }
            return Ok(());
        };
        t.quick_from = Some(from);
        self.quick_shaped(t, spec, h)
    }

    /// The least a request can come to when compiled for a model other than the one the first compile was for: its
    /// upper bound (the window's hard fit) and its plain estimate (a plan's per-minute soft fit, cut only for a quick
    /// reply), each less three quarters of what its view may cut (every piece but the frame, the harness's block and the message, and the
    /// floor's exchanges), counted by the view. For a quick reply, its tool definitions go too, and its history is at
    /// most [`QUICK_HERE_TOKENS`]. With no view record the estimate stands. It carries the request's bytes and the
    /// figures it was counted at, so a pick weighs it at its own model's figures (`Weight::at`).
    pub(super) fn least_request(
        &self,
        t: &Turn<'_>,
        compiled: &Compiled,
        quick: Option<History>,
    ) -> Weight {
        // A reply that only reads (issue 132) is weighed with `tool_allow::READS` alone, at each pick's own figures.
        let reads = quick.is_none() && t.route.shape.is_some_and(|s| s.reads());
        let whole = self.weight_in(t, compiled, reads);
        let view = (t.view.as_ref())
            .filter(|f| f.turn_id == t.tc.turn_id)
            .and_then(|f| f.record.as_ref());
        let Some(v) = view else {
            return whole;
        };
        let kept = |b: Band| matches!(b, Band::Frame | Band::Now | Band::Floor);
        let cuttable: u64 = (v.shown.iter())
            .filter(|s| !kept(s.piece.band))
            .map(|s| s.tokens)
            .sum();
        let (cut, tools) = match quick {
            None => (cuttable, 0),
            Some(h) => {
                let here = quick_room(h).here.unwrap_or(0);
                (cuttable.saturating_sub(here), self.tools_tokens(compiled))
            }
        };
        match quick {
            // The view cuts a whole request only to fit a pick's window, so its upper bound is credited three
            // quarters of what the view may cut (the safe side: the view's count is not the estimate's), and its
            // plain estimate nothing: a plan's tokens a minute cuts nothing (`over_the_minute`).
            None => Weight {
                cut: (cut * CUT_CREDIT_QUARTERS / 4, 0),
                ..whole
            },
            // A quick reply's compile drops its tools and all of its history but the quick room, whatever the pick's
            // window: the whole of it is credited, and its upper bound is what is left with the compiler's margin
            // (`Weight::at`). A long conversation's quarter kept back would otherwise refuse the quick model a
            // greeting (the review of build 256). Should the compile come to more after all, the detour goes back to
            // the session's model (`quick_refused`).
            Some(_) => Weight {
                cut: (cut + tools, cut + tools),
                quick: true,
                ..whole
            },
        }
    }

    /// The whole request `compiled` carries, as the fit weighs it, at its model's figures (issue 131).
    pub(in crate::turn) fn weight_of(&self, compiled: &Compiled) -> Weight {
        let model = &compiled.request.model;
        let rates = (self.catalog.get(model)).map_or_else(
            || crate::catalog::TokenRates::of(model),
            |e| e.bytes_per_token,
        );
        Weight::of(compiled, rates)
    }

    /// The request's tool definitions, in tokens at its model's figures.
    fn tools_tokens(&self, compiled: &Compiled) -> u64 {
        let model = &compiled.request.model;
        let rates = (self.catalog.get(model)).map_or_else(
            || crate::catalog::TokenRates::of(model),
            |e| e.bytes_per_token,
        );
        let bytes: usize = (compiled.request.tools.iter())
            .map(|d| d.to_string().len())
            .sum();
        (bytes as f64 / rates.json.max(1.0)) as u64
    }

    /// Whether a reply that only reads (issue 132, route.v23's `reads`) is offered `tool_allow::READS` alone for the
    /// decision: the shape says so, and, as for a quick reply, the turn moves to another model (`switches`) or stays
    /// on a cold cache (on a warm stay, dropping tools would write the cached prefix again).
    pub(super) fn reads_for(&self, t: &Turn<'_>, switches: bool) -> bool {
        let reads = t.route.quick.is_none() && t.route.shape.is_some_and(|s| s.reads());
        reads && (switches || self.warm_now(t).is_none())
    }

    /// The turn stays on its own model's cold cache with a reply that only reads (issue 132): its tools settle again,
    /// narrowed to `tool_allow::READS` (`narrow_step`), and the first compile is not the call's.
    pub(super) async fn stays_reading<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        (force, strip, overflow): (bool, Option<&'static str>, Option<&Overflowed>),
        i: u32,
    ) -> Result<Result<Compiled, Failure>> {
        Self::drop_first(t);
        self.defer_tools(t, spec);
        Box::pin(self.compile_step(t, session, spec, force, strip, overflow, i)).await
    }

    /// Whether a quick reply is compiled small for the decision: the shape says quick, and the turn moves to
    /// another model (`switches`) or stays on a cold cache.
    pub(super) fn quick_for(&self, t: &Turn<'_>, switches: bool) -> Option<History> {
        let h = t.route.shape.and_then(|s| s.quick())?;
        (switches || self.warm_now(t).is_none()).then_some(h)
    }

    /// Shape the turn's request as a quick reply: no tool offered, and its view assembled again with the small
    /// history, on a new chain. The turn's next compile is the call's.
    pub(super) fn quick_shaped(
        &self,
        t: &mut Turn<'_>,
        spec: &mut RequestSpec,
        h: History,
    ) -> Result<()> {
        spec.tools = crate::tool_set::Tools::from(Vec::new());
        spec.defer = None;
        // No tool is offered, so no menu of tools to load either (issue 137): the header is as it was before it.
        spec.system_text = crate::tools_defer::menu::without(&spec.system_text);
        t.route.quick = Some(h);
        if t.view.as_ref().is_some_and(|f| f.turn_id == t.tc.turn_id) {
            self.view_refrozen(t, spec, Some(quick_room(h)))?;
            Self::view_reset(t, &[]);
        }
        Ok(())
    }

    /// A quick reply routed to another model was refused `429`: the turn goes back to the model it was on before the
    /// move ([`Self::quick_back`]). False for any other failure, and for a turn that was not a quick reply moved to
    /// another model. Once a turn: a second 429 there goes on as any failure does.
    pub(in crate::turn) fn quick_rate_limited<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        routed_to: &mut Option<Arc<dyn Provider>>,
        f: &Failure,
    ) -> bool {
        f.class == "rate_limited"
            && self.quick_back(t, session, spec, routed_to, QUICK_RATE_LIMITED)
    }

    /// A quick reply routed to another model whose own compile came to more than that model's window or its plan's
    /// minute after all (issue 131, part 3: routing's fit is a forecast of that compile, and the compile is the
    /// judge): the turn goes back to the model it was on before the move, as on a `429`, rather than failing a
    /// greeting. False for any other failure or turn.
    pub(in crate::turn) fn quick_refused<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        routed_to: &mut Option<Arc<dyn Provider>>,
        f: &Failure,
    ) -> bool {
        (f.class == super::super::WINDOW_CLASS || f.class == super::super::MINUTE_CLASS)
            && self.quick_back(t, session, spec, routed_to, QUICK_REFUSED)
    }

    /// The turn goes back to the model it was on before a quick reply's move, its request compiled as any turn's
    /// (whole history, its tools), and the loop calls again; the session's routed record and last target are put back
    /// as they stood before the move, so the move leaves no trace on where the session's next turn starts. False for
    /// a turn that was not a quick reply moved to another model, or one already sent back.
    fn quick_back<'a>(
        &self,
        t: &mut Turn<'a>,
        session: &mut SessionRecord,
        spec: &mut RequestSpec,
        routed_to: &mut Option<Arc<dyn Provider>>,
        decision: &'static str,
    ) -> bool {
        let Some(QuickFrom {
            target: from,
            routed,
            last_target,
        }) = t.quick_from.take()
        else {
            return false;
        };
        t.record(&fact::turn::LoopCut { decision });
        // The turn's phrase says where it ends, not the detour it left (build 259): the result's for Discord's
        // footer and `theseus ask`, the turn's `turn.ended` row's for the cockpit.
        let back = super::why::back(&t.target.profile, decision);
        if let Some(r) = t.route.result.as_mut() {
            r.why = Some(back.clone());
        }
        t.route.back = Some(back);
        t.target = from;
        t.tc.target = Some(from);
        t.trace.set_root(json!({
            "profile": from.profile,
            "provider": from.provider,
            "model": from.model,
        }));
        *spec = self.spec_for(t, session, from);
        *routed_to = None;
        t.route.quick = None;
        // The next compile assembles the view afresh for the session's model, at its whole room.
        t.view = None;
        (session.routed, session.last_target) = (routed, last_target);
        true
    }

    /// What `theseus why` adds for the model the turn runs (issue 131): that the reply was compiled quick, and as a
    /// one-turn detour from the session's own profile (`detour`), the plan its provider's key is on, where it sells it
    /// more than one way, and how the plan's two limits are weighed: the window holds one request, the tokens a minute
    /// refill each minute.
    pub(super) fn quick_words(
        &self,
        model: &str,
        quick: Option<History>,
        detour: Option<&str>,
    ) -> Option<String> {
        let plan = self.catalog.plan(model).map(|u| {
            let rule = match u.limits.tokens_per_minute {
                Some(_) => "; the window bounds one request, and the tokens a minute refill each minute (a request \
                            that fits a fresh minute is sent, and a 429 waits for the next)",
                None => "",
            };
            format!("{}{rule}", u.words())
        });
        let quick = quick.map(|h| {
            let what = match h {
                History::None => "a quick reply: no tools, no history",
                _ => "a quick reply: no tools, a small history",
            };
            match detour {
                Some(own) => format!("{what}, a one-turn detour: the session stays on {own}"),
                None => what.to_string(),
            }
        });
        let parts: Vec<String> = quick.into_iter().chain(plan).collect();
        (!parts.is_empty()).then(|| parts.join("; "))
    }
}

//! Jev picks the tools a turn's message needs (issue 137, `judge::tool_picks`): one classification a prompt,
//! started at the inbound point beside the route pack, taken where the route's own wait ends, and loaded before the
//! turn's first request.
//!
//! - **Inside the existing wait**: a turn the route pack routes takes the answer once the route's wait is over (the
//!   first compile, then at most `[routing] max_wait_ms`), never waiting longer for it; a turn with no route wait
//!   waits for it at most `[routing] max_wait_ms` from the inbound point. A late or failed answer leaves the turn
//!   with the menu alone.
//! - **The rule** (`tools_defer::picks::chosen`): the tools at `[tools.defer] pick_floor` or more, most probable first,
//!   until their sum reaches `pick_cut`, at most `pick_max`; none when route's `tools` answer says no tool at its act
//!   bar. A pick already loaded (by its group, or one by one earlier in the session) loads nothing new.
//! - **Natively**: without the provider's tool search a pick joins the request's tools, appended after the tools
//!   already there; with it (Anthropic's `defer_loading`) the harness writes a `tools_find` call naming the picks and
//!   its result before the first request, and the render carries a `tool_reference` for each, which surfaces the
//!   deferred tools with no change to the tools array, so the cached prefix holds
//!   (`docs/design/tool-menu.md`, the probe's numbers).

use std::time::Duration;

use serde_json::{json, Value};
use theseus_judge::builders::ToolOption;
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::{Turn, TurnRunner};
use crate::config::PackMode;
use crate::judge::tool_picks::{Picks, Probs, PACK};
use crate::node::{Body, Node, ResultStatus};
use crate::tools_defer::{family, picks, Mechanism, FIND};

/// How a turn takes its picks ([`TurnRunner::picks_take`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Take {
    Wait,
    Peek,
    Last,
}

/// A turn's tool picks: the answer it waits for, and its probabilities once taken.
#[derive(Default)]
pub(super) struct Picked {
    pending: Option<(oneshot::Receiver<Probs>, Instant)>,
    /// Jev's probabilities, once taken (empty: none, late or failed).
    probs: Option<Probs>,
    /// The tools settled with the picks taken: a later take that adds some settles them again.
    applied: bool,
    /// The tools the harness's `tools_find` pairs of this turn surfaced: a later pair names only others, so a second
    /// settle repeats none, and one that adds some is written.
    surfaced: Vec<String>,
    /// How many pairs it wrote where its tools settled, and at a later loop, after a call read code, or edited or built
    /// it (issue 142, `defer_step::defer_coded`): a pair's id counts them.
    pairs: (u32, u32),
}

impl TurnRunner {
    /// The inbound point's part: ask which tools the message needs, with every tool the turn's place may use.
    pub(super) fn picks_start(&self, t: &mut Turn<'_>, route: PackMode) {
        let cfg = &self.cfg.tools.defer;
        if !cfg.enabled || !cfg.judge_tools || cfg.pick_max == 0 || t.route.ask.trim().is_empty() {
            return;
        }
        if self.keeps_its_set(t, route) {
            return;
        }
        let tools = self.pick_options(t);
        let ask = Picks {
            session_id: t.tc.session_id.to_string(),
            turn_id: t.tc.turn_id.to_string(),
            message: t.route.ask.clone(),
            tools,
        };
        if let Some(rx) = self.judge.tools_start(&mut t.trace, ask) {
            let deadline = Instant::now() + Duration::from_millis(self.cfg.routing.max_wait_ms);
            t.route.picks.pending = Some((rx, deadline));
        }
    }

    /// Whether the turn is offered a set of its own whatever its message says (`narrow_tools`), so there is nothing to
    /// pick: its profile's where it stays on it, or its task's.
    pub(super) fn keeps_its_set(&self, t: &Turn<'_>, route: PackMode) -> bool {
        let own = || crate::tool_allow::task_list(t.tc.store, t.tc.session_id).is_some();
        (route == PackMode::Off && self.allowed_for(t, &t.target.profile).is_some())
            || (t.tc.task.is_some() && own())
    }

    /// Take the answer where the route's wait ends: if it is in by then, never waited for past it (`Take::Last`); a
    /// turn whose route did not wait (`waited` false: a pin, a steer, routing off) waits for it as long as the route
    /// would have, from the inbound point (`Take::Wait`).
    pub(super) async fn picks_after_route(&self, t: &mut Turn<'_>, waited: bool) {
        let take = match waited {
            true => Take::Last,
            false => Take::Wait,
        };
        self.picks_take(t, take).await;
    }

    /// Take the answer, once a turn: `Take::Wait` waits for it until its deadline (a turn with no route wait of its
    /// own); `Take::Peek` takes it only if it is in, and keeps waiting for it otherwise (a turn whose route waits,
    /// at its start); `Take::Last` takes it if it is in, and otherwise goes on with the menu alone (where the
    /// route's wait ends).
    pub(super) async fn picks_take(&self, t: &mut Turn<'_>, how: Take) {
        let Some((mut rx, deadline)) = t.route.picks.pending.take() else {
            return;
        };
        let t0 = t.trace.now_us();
        let got = match how {
            Take::Wait => tokio::time::timeout_at(deadline, &mut rx)
                .await
                .ok()
                .and_then(Result::ok),
            Take::Peek | Take::Last => match rx.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) if how == Take::Peek => {
                    t.route.picks.pending = Some((rx, deadline));
                    return;
                }
                got => got.ok(),
            },
        };
        t.trace.record(
            "judge",
            "wait",
            t0,
            t.trace.now_us(),
            json!({"pack": PACK, "point": "inbound", "mode": "live", "answered": got.is_some()}),
        );
        t.route.picks.probs = Some(got.unwrap_or_default());
    }

    /// The picks the rule loads for this turn: none without an answer, and none when route's `tools` answer says
    /// no tool at its act bar.
    pub(super) fn picks_chosen(&self, t: &Turn<'_>) -> Vec<(String, f64)> {
        let cfg = &self.cfg.tools.defer;
        let Some(probs) = t.route.picks.probs.as_ref().filter(|p| !p.is_empty()) else {
            return Vec::new();
        };
        if t.route.shape.is_some_and(|s| s.no_tools_acts) {
            return Vec::new();
        }
        picks::chosen(probs, cfg.pick_floor, cfg.pick_cut, cfg.pick_max)
    }

    /// Whether picks taken since the tools settled must settle them again (`tier`'s `tools_behind`).
    pub(super) fn picks_behind(&self, t: &Turn<'_>) -> bool {
        !t.route.picks.applied && !self.picks_chosen(t).is_empty()
    }

    /// The tools settled with the picks as they are now.
    pub(super) fn picks_applied(t: &mut Turn<'_>) {
        t.route.picks.applied = t.route.picks.probs.is_some();
    }

    /// Every tool the turn's place may use, as the pack's options: the most used groups first (the ledger's
    /// counts for the place's kind), each group's tools by name, with the first sentence of each description.
    /// `tools_find` and `tools_describe` are not among them.
    fn pick_options(&self, t: &Turn<'_>) -> Vec<ToolOption> {
        let kind = self.place_kind(t.tc.session_id, t.tc.task.is_some());
        let stats = self.tools.defer.stats(kind);
        let used = stats.sum_since(0, |d| &d.used);
        let defs = self.tools.definitions_for(t.tc.place());
        let mut out: Vec<(u32, String, ToolOption)> = defs
            .iter()
            .filter_map(|d| {
                let name = d.get("name").and_then(Value::as_str)?;
                let fam = family::of_wire(name);
                if fam == family::TOOLS || name == FIND {
                    return None;
                }
                let desc = d.get("description").and_then(Value::as_str).unwrap_or("");
                let first = desc.split_inclusive(". ").next().unwrap_or(desc).trim();
                let n = used.get(&fam).copied().unwrap_or(0);
                Some((
                    n,
                    name.to_string(),
                    ToolOption {
                        name: name.to_string(),
                        does: first.to_string(),
                    },
                ))
            })
            .collect();
        out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        if out.len() > theseus_judge::builders::TOOL_OPTIONS_MAX {
            tracing::info!(
                tools = out.len(),
                kept = theseus_judge::builders::TOOL_OPTIONS_MAX,
                "tools.v1: the place has more tools than a Choice holds; the most used groups are asked about"
            );
        }
        out.into_iter().map(|(_, _, o)| o).collect()
    }

    /// With the provider's tool search, the harness's own `tools_find` call naming `picks` and its result, before the
    /// turn's first request: the result's `tool_reference`s surface them (issue 137).
    ///
    /// The `code` tools coding work loads by rule (issue 142, `coding`) ride in the same pair, after the picks.
    pub(super) fn picks_written(
        t: &mut Turn<'_>,
        mechanism: Mechanism,
        picks: &[String],
        coding: &[String],
    ) -> anyhow::Result<()> {
        let fresh = |l: &[String]| -> Vec<String> {
            let had = &t.route.picks.surfaced;
            l.iter().filter(|w| !had.contains(w)).cloned().collect()
        };
        let (picks, coding) = (fresh(picks), fresh(coding));
        let new: Vec<String> = picks.iter().chain(&coding).cloned().collect();
        if mechanism != Mechanism::Search || new.is_empty() {
            return Ok(());
        }
        let (content, by) = match (picks.is_empty(), coding.is_empty()) {
            (_, true) => (
                format!(
                    "Loaded for this message (the harness's picks): {}. Call them as any other tool.",
                    new.join(", ")
                ),
                "jev",
            ),
            (true, false) => (
                format!(
                    "Loaded for coding work (the harness's rule): {}. Call them as any other tool.",
                    new.join(", ")
                ),
                "coding",
            ),
            (false, false) => (
                format!(
                    "Loaded for this message (the harness's picks): {}; and for coding work (the harness's rule): {}. \
                     Call them as any other tool.",
                    picks.join(", "),
                    coding.join(", ")
                ),
                "jev, coding",
            ),
        };
        Self::loads_pair(t, ("picks", t.route.picks.pairs.0, 0), &new, content, by)?;
        t.route.picks.pairs.0 += 1;
        t.route.picks.surfaced.extend(new);
        Ok(())
    }

    /// With the provider's tool search, the harness's own `tools_find` call naming `coding` and its result, written
    /// after a loop's results and before the next request of the turn that made the place a coding place (issue
    /// 142, `defer_step::defer_coded`), or read code in it, at loop `at`. The render carries the result as the
    /// `tool_reference`s alone (its meta's `loads`), which surface them.
    pub(super) fn coding_written(
        t: &mut Turn<'_>,
        mechanism: Mechanism,
        coding: &[String],
        at: u32,
    ) -> anyhow::Result<()> {
        if mechanism != Mechanism::Search || coding.is_empty() {
            return Ok(());
        }
        let content = format!(
            "Loaded for coding work (the harness's rule): {}. Call them as any other tool.",
            coding.join(", ")
        );
        Self::loads_pair(
            t,
            ("coding", t.route.picks.pairs.1, at),
            coding,
            content,
            "coding",
        )?;
        t.route.picks.pairs.1 += 1;
        t.route.picks.surfaced.extend(coding.iter().cloned());
        Ok(())
    }

    /// The harness's `tools_find` call naming `new` and its result, `content` with meta `loads` and `by`, at loop
    /// `at` of the turn, its id `toolu_{what}_{turn}`, and `toolu_{what}_{turn}_{nth}` for one after the first (`nth`
    /// 0): each names only tools not loaded before it, so each must be written for them to be surfaced.
    fn loads_pair(
        t: &Turn<'_>,
        (what, nth, at): (&str, u32, u32),
        new: &[String],
        content: String,
        by: &str,
    ) -> anyhow::Result<()> {
        let (sid, turn) = (t.tc.session_id, t.tc.turn_id);
        let mut id = format!("toolu_{what}_{}", turn.trim_start_matches("turn_"));
        if nth > 0 {
            id.push_str(&format!("_{nth}"));
        }
        let call = Node::assistant(
            sid,
            turn,
            at,
            Body::AssistantMessage {
                blocks: vec![
                    json!({"type": "tool_use", "id": id, "name": FIND, "input": {"names": new}}),
                ],
                model: t.target.model.clone(),
                provider: t.target.provider.clone(),
                stop_reason: Some("tool_use".into()),
                usage: Default::default(),
                cost_usd: None,
                catalog_version: None,
                request_id: None,
                correlation_id: None,
                compilation_id: None,
                request_digest: None,
                effort: None,
            },
        );
        let result = Node::tool_result(
            sid,
            Some(turn),
            Some(at),
            Body::ToolResult {
                tool_use_id: id,
                tool: crate::tools_defer::find::TOOL.into(),
                status: ResultStatus::Ok,
                is_error: false,
                content,
                correlation_id: None,
                bytes_total: 0,
                truncated: false,
                full_ref: None,
                duration_ms: None,
                late: false,
                meta: json!({ crate::tools_defer::find::LOADS: new, "by": by }),
                image: None,
                external: None,
                payload: None,
                parts: Vec::new(),
            },
        );
        t.tc.store.append(&[call.record()?, result.record()?])?;
        Ok(())
    }
}

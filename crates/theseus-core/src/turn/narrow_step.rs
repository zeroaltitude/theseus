//! A turn's narrowed tool set (issue 132, `crate::tool_allow`): what its profile's `tools`, its task's own list and
//! Jev's `reads` answer leave of the tools its place offers, applied where the turn's tools settle
//! (`defer_tools`), and the calls outside it answered, not run.

use super::*;
use crate::provider::ToolUse;
use crate::tool_allow::{Allowed, By, READS};

impl TurnRunner {
    /// The set the turn on `profile` may be offered, or None for the whole set: the profile's `tools`, then the task's
    /// own list, then a `reads` reply's [`READS`], each narrowing the one before.
    pub(super) fn allowed_for(&self, t: &Turn<'_>, profile: &str) -> Option<Allowed> {
        let (store, sid, task) = (t.tc.store, t.tc.session_id, t.tc.task.is_some());
        let mut a = crate::tool_allow::persisted(&self.cfg, store, sid, Some(profile), task);
        if t.route.reads {
            a = Allowed::within(a, READS, By::Reads);
        }
        a
    }

    /// The tool a definition's wire name names, by its canonical name.
    pub(super) fn canonical_of(&self, wire: &str) -> Option<String> {
        self.tools.tool_by_wire(wire).map(|t| t.name().to_string())
    }

    /// Narrow the spec's tools to the turn's set, if it has one: the definitions outside it go, and nothing is
    /// deferred (the set is offered whole). True when the set was narrowed; the turn keeps it, for the calls
    /// ([`Self::not_offered`]) and the words of `theseus why`.
    pub(super) fn narrow_tools(&self, t: &mut Turn<'_>, spec: &mut RequestSpec) -> bool {
        let profile = t.target.profile.clone();
        t.route.allowed = self.allowed_for(t, &profile);
        t.route.narrowed.clear();
        let Some(a) = t.route.allowed.take() else {
            return false;
        };
        spec.tools = a.narrow(&spec.tools, |w| self.canonical_of(w));
        t.route.allowed = Some(a.held(&spec.tools, |w| self.canonical_of(w)));
        t.route.narrowed = (spec.tools.iter())
            .filter_map(|d| d["name"].as_str().map(str::to_string))
            .collect();
        spec.defer = None;
        true
    }

    /// The calls of a response that can run: one to a tool outside the turn's narrowed set is answered with words
    /// naming the set and why, and not run. Returns the rest, and how many were answered here.
    pub(super) fn not_offered(
        &self,
        t: &Turn<'_>,
        tc: &crate::toolrun::TurnCtx<'_>,
        uses: Vec<ToolUse>,
    ) -> anyhow::Result<(Vec<ToolUse>, u32)> {
        let Some(a) = &t.route.allowed else {
            return Ok((uses, 0));
        };
        let (mut rest, mut answered) = (Vec::with_capacity(uses.len()), 0);
        for u in uses {
            // A name that is no tool goes on to the gate, which says so (`unknown_tool`).
            let Some(name) = self.canonical_of(&u.name) else {
                rest.push(u);
                continue;
            };
            if a.has(&name) {
                rest.push(u);
                continue;
            }
            self.tools.not_run(tc, &u, &a.refusal(&name))?;
            answered += 1;
        }
        Ok((rest, answered))
    }

    /// The whole request `compiled` carries, as the fit weighs it (`weight_of`), with what a pick whose profile names
    /// no `tools` would carry (`Weight::tools_base`, issue 132): the request's own tools, unless the turn's profile
    /// narrowed them or the reply only reads (`reads`); then the place's catalog for this turn, within the task's own
    /// list and, for `reads`, the read set, no more than the request where only `reads` narrows it. The place's
    /// catalog holds every tool a deferral would hide, so a broader pick is never weighed lighter than its compile.
    pub(super) fn weight_in(
        &self,
        t: &Turn<'_>,
        compiled: &crate::compiler::Compiled,
        reads: bool,
    ) -> super::route_step::Weight {
        let w = self.weight_of(compiled);
        let by_profile = (t.route.allowed.as_ref())
            .is_some_and(|a| a.by.iter().any(|b| matches!(b, By::Profile(_))));
        if !by_profile && !reads {
            return w;
        }
        let task = (t.tc.task.is_some())
            .then(|| crate::tool_allow::task_list(t.tc.store, t.tc.session_id))
            .flatten();
        let keep = |n: &str| {
            task.as_ref().is_none_or(|l| l.iter().any(|x| x == n)) && (!reads || READS.contains(&n))
        };
        let all = self.tools.definitions_for(t.tc.place());
        let base: u64 = (all.iter())
            .filter(|d| {
                (d["name"].as_str())
                    .and_then(|wire| self.canonical_of(wire))
                    .is_some_and(|n| keep(&n))
            })
            .map(|d| d.to_string().len() as u64)
            .sum();
        let base = match by_profile {
            true => base,
            false => base.min(w.tools_bytes),
        };
        super::route_step::Weight {
            tools_base: base,
            ..w
        }
    }

    /// `w` for the pick `p` (issue 132): the bytes of the tools its compile carries, its profile's `tools` at their
    /// widest (`allowed_bytes`) within what a profile with none would carry (`Weight::tools_base`).
    pub(super) fn picked(
        &self,
        p: &crate::config::ProfileConfig,
        w: super::route_step::Weight,
    ) -> super::route_step::Weight {
        let pick = match &p.tools {
            Some(l) => self.allowed_bytes(l).min(w.tools_base),
            None => w.tools_base,
        };
        super::route_step::Weight {
            pick_tools: Some(pick),
            ..w
        }
    }

    /// The bytes of the definitions a profile's allowlist could offer, at most: each named tool's definition in the
    /// private place's catalog (the widest), so a narrowed pick is never weighed lighter than its compile will be.
    pub(super) fn allowed_bytes(&self, names: &[String]) -> u64 {
        let all = self
            .tools
            .definitions_for(crate::places::PlaceClass::Private.into());
        (all.iter())
            .filter(|d| {
                (d["name"].as_str())
                    .and_then(|w| self.canonical_of(w))
                    .is_some_and(|n| names.contains(&n))
            })
            .map(|d| d.to_string().len() as u64)
            .sum()
    }
}

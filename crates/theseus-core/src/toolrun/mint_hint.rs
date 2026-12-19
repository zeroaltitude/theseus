//! The self-made tool's hint at the call that runs (issue 123): the rule and
//! its words are `rsi::mint::hint`'s; this is where a call's shapes join the
//! session's trail and where the line waits for the call's result.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{ToolRuntime, TurnCtx};
use crate::rsi::mint::hint::{self, Live, Trail};
use crate::rsi::mint::kind::Kind;

/// How long the list of candidates is kept before it is read again.
const FRESH: Duration = Duration::from_secs(60);

/// The hint's state in a runtime: the sessions' trails, the lines waiting for
/// their results, and the candidates as last read.
#[derive(Default)]
pub struct Hints {
    trails: Mutex<HashMap<String, Trail>>,
    /// A line by the call's tool-use id, for the result that answers it.
    board: Mutex<HashMap<String, String>>,
    live: Mutex<Option<(Instant, Arc<Vec<Live>>)>>,
    /// The repository root of each directory a call ran in, as the miner reads it.
    roots: Mutex<HashMap<String, Option<String>>>,
}

impl Hints {
    /// The line waiting for the result of `tool_use_id`, taken.
    pub(crate) fn take(&self, tool_use_id: &str) -> Option<String> {
        self.board
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(tool_use_id)
    }
}

impl ToolRuntime {
    /// Whether the hint is on: `[self.mint] hint`, read through the daemon.
    fn mint_hint_on(&self) -> Option<Arc<crate::rpc::Core>> {
        let core = self.jobs.core()?;
        core.cfg.self_improve.mint.hint.then_some(core)
    }

    /// The candidates, read at most once a minute: the live minted tools whose
    /// mint record holds a seed long enough to match.
    fn mint_hint_live(&self, core: &crate::rpc::Core) -> Arc<Vec<Live>> {
        let mut slot = self
            .mint_hints
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((at, live)) = slot.as_ref() {
            if at.elapsed() < FRESH {
                return live.clone();
            }
        }
        let mut out = Vec::new();
        for (kind, name, _) in core.mint_live().unwrap_or_default() {
            let Some(p) = core.mint_pending_for(&name) else {
                continue;
            };
            let seed: Vec<String> = p.motif.seed.iter().map(|s| s.text.clone()).collect();
            if seed.len() < hint::LEAD {
                continue;
            }
            let tools: Vec<(String, String)> = match kind {
                Kind::Flow => vec![(
                    format!("{}{name}", crate::flow::tool::PREFIX),
                    format!("{}{name}", crate::flow::tool::WIRE_PREFIX),
                )],
                Kind::Mcp => {
                    let server = format!("ext-{name}");
                    self.mcp
                        .all()
                        .iter()
                        .filter(|t| t.server() == server)
                        .map(|t| (t.canonical.clone(), theseus_tools::wire_name(&t.canonical)))
                        .collect()
                }
                Kind::Rust => vec![],
            };
            out.extend(tools.into_iter().map(|(canonical, wire)| Live {
                wire,
                canonical,
                seed: seed.clone(),
            }));
        }
        let live = Arc::new(out);
        *slot = Some((Instant::now(), live.clone()));
        live
    }

    /// Whether `l` is offered in this turn's place: the place rule and its
    /// ceiling, and for a flow its repositories and kinds of place.
    fn mint_hint_offered(&self, tc: &TurnCtx<'_>, l: &Live) -> bool {
        let view = crate::ceiling::PlaceView {
            class: tc.class,
            ceiling: tc.ceiling,
            voice: false,
            chat: false,
            coding: tc.coding,
        };
        if !view.offered(&l.canonical, &self.public_roots) {
            return false;
        }
        match l.canonical.strip_prefix(crate::flow::tool::PREFIX) {
            Some(name) => self
                .flows
                .get(name)
                .is_some_and(|e| self.flow_scope(tc, &e.spec).is_ok()),
            None => true,
        }
    }

    /// A call about to run: its shapes join the session's trail, and when the
    /// trail now matches an offered candidate the session has had no hint for,
    /// the line waits for this call's result. Nothing is read or computed with
    /// the hint off or no minted tool live.
    pub(super) fn mint_hint_call(
        &self,
        tc: &TurnCtx<'_>,
        tool_use_id: &str,
        tool: &str,
        input: &Value,
    ) {
        let Some(core) = self.mint_hint_on() else {
            return;
        };
        let live = self.mint_hint_live(&core);
        if live.is_empty() {
            return;
        }
        let shapes = if live.iter().any(|l| l.canonical == tool) {
            vec![None]
        } else {
            hint::shapes_of(tool, input, self.mint_hint_root(tc))
        };
        let found = {
            let mut trails = self
                .mint_hints
                .trails
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let trail = trails.entry(tc.session_id.to_string()).or_default();
            trail.push(shapes);
            hint::matched(&live, trail, |l| self.mint_hint_offered(tc, l)).cloned()
        };
        let Some(l) = found else { return };
        if !hint::first_time(tc.store, tc.session_id, &l.canonical) {
            return;
        }
        self.mint_hints
            .board
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(tool_use_id.to_string(), hint::line(&l.wire, l.seed.len()));
    }

    /// The repository root of the session's directory, as the miner reads it.
    fn mint_hint_root(&self, tc: &TurnCtx<'_>) -> Option<String> {
        let dir = self.ctx_in(tc).cwd.display().to_string();
        self.mint_hints
            .roots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(dir.clone())
            .or_insert_with(|| crate::rsi::mine::read::scope_of(&dir).1)
            .clone()
    }
}

//! The tools a place is offered, built once (theseus-nsp9l.2). Every turn made the catalog again, each tool's
//! description and schema as JSON, 100 KB of it, before its request could leave; a place's catalog changes only when
//! the registry, the MCP servers' tools, the loaded flows, the public roots or the wait cap do, so it is kept under
//! those. The MCP list and the flows are shared lists that a change swaps whole, so a kept catalog names the lists it
//! was made from, which keeps them alive, and a swap cannot be mistaken for the old one.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{json, Value};
use theseus_tools::Tool;

use super::{jobs_tools, ToolRuntime};
use crate::ceiling::PlaceView;
use crate::flow;
use crate::mcp::McpTool;
use crate::places::PlaceClass;
use crate::tool_set::Tools;
use crate::tools_defer::terse::Terse;

/// The catalogs kept: a private place, a shared one, a private coding place (build 263), and the few that have a
/// ceiling.
const KEPT: usize = 8;

/// What a place's catalog was made from.
struct Key {
    class: PlaceClass,
    /// A ceiling is leaked once and never freed, so its address names it.
    ceiling: usize,
    mcp: Arc<Vec<Arc<McpTool>>>,
    flows: Vec<Arc<flow::load::Entry>>,
    roots: Vec<PathBuf>,
    wait_cap: u64,
    registered: usize,
    /// A coding place's catalog lists the `code` family in brief (build 263).
    coding: bool,
}

impl Key {
    fn is(&self, other: &Key) -> bool {
        self.class == other.class
            && self.ceiling == other.ceiling
            && Arc::ptr_eq(&self.mcp, &other.mcp)
            && self.flows.len() == other.flows.len()
            && self
                .flows
                .iter()
                .zip(&other.flows)
                .all(|(a, b)| Arc::ptr_eq(a, b))
            && self.roots == other.roots
            && self.wait_cap == other.wait_cap
            && self.registered == other.registered
            && self.coding == other.coding
    }
}

/// The catalogs a runtime has made, newest last, the groups each lists in brief (`[tools] terse`, issue 135), and
/// the groups a fresh context loads in full, which the menu leaves out (`[tools.defer] always_loaded`, issue 137).
#[derive(Default)]
pub struct Catalogs {
    kept: Mutex<Vec<(Key, Tools)>>,
    built: AtomicU64,
    terse: Terse,
    loaded: BTreeSet<String>,
    menu: bool,
}

impl Catalogs {
    pub fn with(cfg: &crate::config::ToolsConfig) -> Self {
        Self {
            terse: Terse::of(cfg),
            loaded: cfg.defer.always_loaded.iter().cloned().collect(),
            menu: cfg.defer.enabled,
            ..Self::default()
        }
    }

    /// How many catalogs this runtime has made (a test's count: a plain turn makes none that exists already).
    pub fn built(&self) -> u64 {
        self.built.load(Ordering::Relaxed)
    }
}

impl ToolRuntime {
    /// Keep what this turn found of `session` (`wall::never`), for its view.
    pub(crate) fn set_background(&self, session: &str, is: bool) {
        let mut all = (self.background.lock()).unwrap_or_else(PoisonError::into_inner);
        match is {
            true => all.insert(session.to_string()),
            false => all.remove(session),
        };
    }

    pub(crate) fn background(&self, session: &str) -> bool {
        let all = (self.background.lock()).unwrap_or_else(PoisonError::into_inner);
        all.contains(session)
    }

    /// The tools a place is offered (the place rule, narrowed by its
    /// ceiling): its model never sees one it may not use.
    pub fn definitions_for(&self, place: PlaceView) -> Tools {
        let key = self.key_of(place);
        let mut kept = self
            .catalogs
            .kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((_, t)) = kept.iter().find(|(k, _)| k.is(&key)) {
            return t.clone();
        }
        let mut defs = self.built_for(place, &key);
        // The groups listed in brief (issue 135): cut once here, so every path offers the same bytes. `tools_describe`
        // is offered wherever the menu is (issue 137: deferral on, so tools are named and not loaded), and else only
        // where a tool is in brief: with deferral off and no terse group a place's catalog is what it was. A coding
        // place lists the `code` family in brief too (build 263), after its class and ceiling chose the tools.
        let terse = self.catalogs.terse.at(place.coding);
        terse.apply(&mut defs, |wire| {
            (self.registry.by_wire(wire).map(|t| t.name().to_string())).or_else(|| {
                key.mcp
                    .iter()
                    .find(|t| t.wire == wire)
                    .map(|t| t.canonical.clone())
            })
        });
        if !self.catalogs.menu && !terse.any(&defs) {
            defs.retain(|d| d["name"] != crate::tools_defer::describe::WIRE);
        }
        // `task.message` and `task.panel` (issue 148) are offered where the menu is, by name, and load as any
        // deferred tool does: with deferral off a place's catalog is what it was.
        if !self.catalogs.menu {
            defs.retain(|d| {
                !(d["name"].as_str()).is_some_and(|w| crate::task_wait::MENU_ONLY.contains(&w))
            });
        }
        let tools = Tools::from(defs);
        self.catalogs.built.fetch_add(1, Ordering::Relaxed);
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push((key, tools.clone()));
        tools
    }

    /// `tools_describe` (issue 135): the full text of a tool or a group, from the catalog of the call's own place
    /// before any cut, so it never shows a tool that place may not use.
    pub(super) fn describe(
        &self,
        tc: &super::TurnCtx<'_>,
        input: &Value,
    ) -> theseus_tools::AsyncMediaRun {
        let place = tc.place();
        let key = self.key_of(place);
        let full = self.built_for(place, &key);
        // An MCP tool's wire name is the catalog's to say (`mcp:<server>/<tool>` is not always `mcp__<server>__<tool>`).
        let wire_of = |name: &str| {
            key.mcp
                .iter()
                .find(|t| t.canonical == name)
                .map(|t| t.wire.clone())
        };
        let wire = input["name"]
            .as_str()
            .map(str::trim)
            .map(|n| wire_of(n).unwrap_or_else(|| n.to_string()));
        let r = crate::tools_defer::describe::run(input, &full, wire_of).map(|mut o| {
            // Issue 137: describing a tool the conversation's request hides loads it, as naming it to tools_find does.
            if let Some(w) = wire {
                self.defer.described(tc.session_id, &w);
                let loaded =
                    self.defer
                        .load_named(tc.session_id, std::slice::from_ref(&w), "describe");
                if !loaded.is_empty() {
                    o.text.push_str(
                        "\n\nIt is loaded for this conversation now: call it in your next step.",
                    );
                    o.meta[crate::tools_defer::find::LOADS] = json!(loaded);
                }
            }
            (o, None, None)
        });
        Box::pin(std::future::ready(r))
    }

    /// An MCP tool's whole definition for what a request sent for it in brief (issue 135): a provider's 400 is about
    /// the tool the catalog offers when its definition, cut, is what was sent. `None` for anything else.
    pub(crate) fn whole_of_brief(&self, sent: &Value) -> Option<Value> {
        let wire = sent["name"]
            .as_str()
            .filter(|w| self.catalogs.terse.has(w))?;
        let all = self.mcp.all();
        let t = all.iter().find(|t| t.wire == wire)?;
        let whole = json!({
            "name": t.wire,
            "description": t.description,
            "input_schema": Tool::input_schema(t.as_ref()),
        });
        self.catalogs
            .terse
            .sent_as(sent, &whole, Some(&t.canonical))
            .then_some(whole)
    }

    /// `[tools] terse` and `shorts`: the groups listed in brief (issue 135).
    pub fn terse(&self) -> &Terse {
        &self.catalogs.terse
    }

    /// The tools note's sentence on the tools in brief, when this place's catalog lists one, and the menu of the
    /// tools a fresh context does not load (issue 137, `tools_defer::menu`).
    pub(super) fn terse_note(&self, place: PlaceView) -> String {
        let terse = self.catalogs.terse.at(place.coding);
        let defs = self.definitions_for(place);
        let brief = match terse.families().is_empty() {
            true => "",
            false => terse.note(&defs),
        };
        if !self.catalogs.menu {
            return brief.to_string();
        }
        let shown: BTreeSet<String> = self
            .catalogs
            .loaded
            .union(terse.families())
            .cloned()
            .collect();
        let gloss = |wire: &str, d: &Value| {
            let name = self.registry.by_wire(wire).map(|t| t.name().to_string());
            let short = name.and_then(|n| {
                crate::tools_defer::terse::SHORTS
                    .iter()
                    .find(|(k, _)| *k == n)
                    .map(|(_, s)| (*s).to_string())
            });
            Some(short.unwrap_or_else(|| {
                crate::tools_defer::terse::cut_line(d["description"].as_str().unwrap_or_default())
            }))
        };
        brief.to_string() + &crate::tools_defer::menu::lines(&defs, &shown, gloss)
    }

    fn key_of(&self, place: PlaceView) -> Key {
        Key {
            class: place.class,
            ceiling: place.ceiling.map_or(0, |c| std::ptr::from_ref(c) as usize),
            mcp: self.mcp.all(),
            flows: self.flows.all(),
            roots: self.public_roots.clone(),
            wait_cap: self.job_wait_max_secs,
            registered: self.registry.len(),
            coding: place.coding,
        }
    }

    fn built_for(&self, place: PlaceView, key: &Key) -> Vec<Value> {
        let offered = |name: &str| place.offered(name, &self.public_roots);
        // A chat act is never kept (chat-acts-are-tools, S43-1): a catalog is
        // shared by every session of a place, and those three are true of ONE
        // session at one moment. `turn::defer_step` puts in the ones that apply.
        let mut defs = self.registry.definitions_of(true, |n| {
            offered(n)
                && crate::tools_defer::listed(n)
                && !crate::chat_acts::conditional(n)
                && n != crate::verdict_form::TOOL
        });
        jobs_tools::say_wait_cap(&mut defs, self.job_wait_max_secs);
        super::proc_cap::say_proc_cap(
            &mut defs,
            self.ctx.proc_timeout_secs,
            self.ctx.proc_timeout_max_secs,
        );
        // The MCP servers' tools, after the built-ins, by canonical name (the
        // catalog's order): none in a shared place (the place rule), and in a
        // place with a ceiling only its `mcp:<server>` entries' (38a).
        if self.enabled() {
            defs.extend(key.mcp.iter().filter(|t| offered(&t.canonical)).map(|t| {
                json!({
                    "name": t.wire,
                    "description": t.description,
                    "input_schema": Tool::input_schema(t.as_ref()),
                })
            }));
            // The loaded flows' tools, in their own deferred families; the
            // turn leaves out those not in its directory's scope.
            defs.extend(
                key.flows
                    .iter()
                    .filter(|e| offered(e.tool.name()))
                    .map(|e| {
                        json!({
                            "name": e.tool.wire_name(),
                            "description": e.tool.description(),
                            "input_schema": e.tool.input_schema(),
                        })
                    }),
            );
        }
        defs
    }
}

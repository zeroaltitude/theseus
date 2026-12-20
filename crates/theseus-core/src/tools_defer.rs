//! Deferred tools (theseus-7m7w.2): the families a request does not need
//! load on demand.
//!
//! Every model call reads the whole tool set. Most places use a few families
//! of it, so a request declares the rest *deferred*:
//!
//! - **On Anthropic's API**, for a model whose catalog entry says
//!   `tool_search`, a hidden family's tools go out with `defer_loading: true`
//!   (a constant 93 tokens in the context however many there are) and the tool
//!   search tool (BM25) is added; the model searches, the API surfaces the
//!   tools it finds, and it calls them as any other.
//! - **Anywhere else** the hidden tools are left out and `tools_find {query}`
//!   is offered; what it finds loads in the same turn, at its next request.
//!
//! What loads is a stable set per place kind (`select`), from committed
//! defaults and the ledger's use. The cache holds because the set is fixed
//! per compilation: an append takes the set the current compilation recorded
//! (`Manifest.loaded`), and only a recompile, a clearing pass or a compaction
//! (the compile's `recompiled` spec) takes the fresh one. A call to a hidden
//! tool that no search surfaced is answered with words naming the search and
//! counted (`tools.missed`); a search is counted too (`tools.searched`), and a
//! turn's row (`tools.used`) feeds the next selection.
//!
//! The module's parts: `family` (the families and place kinds), `select`
//! (the pure choice), `want` (the families a message names, for a model
//! without tool search), `board` (the counts and the conversations' notes, in
//! memory), `find` (the fallback tool and the words), `scan` (a response's
//! searches), and `warm` (the ledger read after serving).

use std::borrow::Cow;
use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::compiler::{CompileInput, RequestSpec};

pub mod board;
pub mod describe;
pub mod family;
pub mod find;
pub mod fit;
pub mod list;
pub mod menu;
pub mod picks;
pub mod scan;
pub mod select;
pub mod terse;
pub mod want;
pub mod warm;

pub use board::{Board, HiddenTool};
pub use family::PlaceKind;

/// `tools_find`'s wire name, and its family.
pub const FIND: &str = "tools_find";
pub const FAMILY: &str = "tools";
/// The family of the plan's two tools (theseus-lyxy): loaded while the
/// conversation is in plan mode, deferred everywhere else.
pub const PLAN_FAMILY: &str = "plan";
/// The provider's tool search tool: its name and its type.
pub const SEARCH_TOOL: &str = "tool_search_tool_bm25";
pub const SEARCH_TYPE: &str = "tool_search_tool_bm25_20251119";

/// What the provider charges for deferring tools, measured on Theseus's own
/// request by the tool-tree lane (theseus-0nnk, 2026-10-06): the declared tools
/// cost a constant 93 tokens however many there are, and the search tool 264.
pub const DEFERRED_TOKENS: u64 = 93;
pub const SEARCH_TOKENS: u64 = 264;
/// The same in bytes of tool JSON at Claude's rate (2.4 bytes a token), which
/// is what a request's estimate counts them as.
pub const DEFERRED_BYTES: u64 = 223;
pub const SEARCH_BYTES: u64 = 634;

/// How a request reaches the tools it hides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mechanism {
    /// The provider's: `defer_loading` and its tool search tool.
    Search,
    /// The harness's: the hidden tools are left out and `tools_find` is offered.
    Find,
}

impl Mechanism {
    pub fn as_str(self) -> &'static str {
        match self {
            Mechanism::Search => "search",
            Mechanism::Find => "find",
        }
    }
}

/// What a request defers: the families it loads, and how it reaches the rest.
/// On a spec from the turn it is the fresh choice over the whole catalog
/// (`resolved` false); `compile` resolves it into the spec's tools.
#[derive(Debug, Clone, PartialEq)]
pub struct Deferral {
    pub mechanism: Mechanism,
    pub loaded: BTreeSet<String>,
    pub resolved: bool,
    /// Families a `tools_find` of this turn asked for, already in `loaded`
    /// (theseus-342qy). An append takes them on top of the families its
    /// compilation recorded, so its tools differ from that compilation's and
    /// the compile recompiles with them (`tools_changed`): the next request
    /// of the turn carries the found tools, and the new compilation records
    /// them for the turns after.
    pub added: BTreeSet<String>,
    /// Families the fresh choice does not load that a compilation recorded because a turn with
    /// no person's input loaded them (theseus-o1h3f.3). An append drops them, so the tools
    /// differ from that compilation's and the compile recompiles without them: a person's turn
    /// after a wake costs what a person's turn has always cost.
    pub dropped: BTreeSet<String>,
    /// The families admitted past the place's budget for this turn's message
    /// (theseus-xlri5), when any were: the fresh choice's alone, so an append
    /// over a recorded set raises nothing.
    pub raised: Option<theseus_protocol::route::ToolsRaised>,
    /// The groups listed in brief (`[tools] terse`, issue 135): never hidden, whatever loads.
    pub terse: BTreeSet<String>,
    /// What loads tool by tool, and in what order (issue 137).
    pub loads: Loads,
}

/// What a session loads tool by tool beyond its families, and in what order (issue 137, the owner's "We never
/// repeat a tool that the model already has seen"): a tool once loaded stays loaded for the session, and is never
/// sent twice.
///
/// - **Without the provider's tool search** a request lists the `base` families' tools first, sorted (the groups
///   every fresh context loads), and then every other tool it loads in the order the session first loaded it
///   (`appended`, as the compilation recorded it, then this turn's new ones): never re-sorted, so a newly loaded
///   tool joins the end of the list and the cached prefix before it holds.
/// - **With it** (Anthropic's `defer_loading`) the tools array never changes for a load: a tool Jev picks, or the
///   model names to `tools_find`, is surfaced by a `tool_reference` in a `tools_find` result in the conversation
///   (`referenced`), and stays deferred in the array. A tool a request without search loaded earlier in the
///   session (`appended`) is sent whole.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loads {
    /// The families listed first, sorted (the groups a fresh context loads; `other` and `tools`, which never hide).
    pub base: BTreeSet<String>,
    /// The tools listed after them, in the order the session loaded them (wire names).
    pub appended: Vec<String>,
    /// The tools a reference in the conversation surfaces (wire names), in the order the session loaded them.
    pub referenced: Vec<String>,
    /// This turn's picks by Jev, with their probabilities (`tools.v1`), for the turn's row: new ones only.
    pub picks: Vec<(String, f64)>,
    /// The `code` tools this turn loads by rule, not by a pick (issue 142): coding work (a code file edited, a
    /// build or a test run) or a self build. New ones only, for the turn's row.
    pub coding: Vec<String>,
}

impl Loads {
    /// The tools the session loaded tool by tool, in the order it loaded them.
    pub fn every(&self) -> impl Iterator<Item = &String> {
        self.appended.iter().chain(
            self.referenced
                .iter()
                .filter(|r| !self.appended.contains(r)),
        )
    }

    /// Whether the session has loaded `wire` tool by tool.
    pub fn has(&self, wire: &str) -> bool {
        self.appended
            .iter()
            .chain(&self.referenced)
            .any(|w| w == wire)
    }

    /// These loads after the session's recorded ones (`m`): the recorded order first, then whatever these add.
    pub fn after(&self, m: &crate::compiler::Manifest) -> Loads {
        let join = |rec: &Option<Vec<String>>, new: &[String]| {
            let mut out: Vec<String> = rec.clone().unwrap_or_default();
            for w in new {
                if !out.contains(w) {
                    out.push(w.clone());
                }
            }
            out
        };
        Loads {
            base: self.base.clone(),
            appended: join(&m.appended, &self.appended),
            referenced: join(&m.referenced, &self.referenced),
            picks: self.picks.clone(),
            coding: self.coding.clone(),
        }
    }
}

impl Deferral {
    /// This deferral over the families a compilation recorded loaded, plus
    /// the ones a find added since.
    fn over(&self, recorded: &[String]) -> Deferral {
        Deferral {
            loaded: recorded
                .iter()
                .filter(|f| !self.dropped.contains(*f))
                .cloned()
                .chain(self.added.iter().cloned())
                .collect(),
            resolved: false,
            raised: None,
            ..self.clone()
        }
    }

    /// [`Self::over`] a compilation's record `m`: its families, and the tools it loaded one by one (issue 137).
    fn over_record(&self, recorded: &[String], m: &crate::compiler::Manifest) -> Deferral {
        Deferral {
            loads: self.loads.after(m),
            ..self.over(recorded)
        }
    }

    /// This fresh choice with the tools the session loaded one by one before it (issue 137): a new chain, a
    /// recompile or a compaction keeps them.
    fn with_session(&self, current: Option<&crate::compiler::Manifest>) -> Deferral {
        match current {
            Some(m) => Deferral {
                loads: self.loads.after(m),
                ..self.clone()
            },
            None => self.clone(),
        }
    }
}

/// The raise of a request whose base is `base` tokens and whole `whole` with
/// the `admitted` families (theseus-xlri5): the families that took it past the
/// budget, in the order admitted; one admitted under the budget is not named.
pub fn raised(
    fit: &fit::Fit,
    base: u64,
    whole: u64,
    admitted: &[want::Admitted],
) -> theseus_protocol::route::ToolsRaised {
    let mut at = base;
    let families = admitted
        .iter()
        .filter_map(|a| {
            at += a.tokens;
            (at > fit.budget).then(|| theseus_protocol::route::RaisedFamily {
                family: a.family.clone(),
                tokens: a.tokens,
                by: a.by.as_str().to_string(),
            })
        })
        .collect();
    theseus_protocol::route::ToolsRaised {
        budget: fit.budget,
        ceiling: fit.ceiling,
        tokens: whole,
        families,
    }
}

/// What a request's tools cost in bytes of tool JSON, as its estimate counts
/// them: a deferred tool is a constant for all of them, the search tool its own.
pub fn tools_bytes(tools: &[Value]) -> u64 {
    let len = |v: &Value| serde_json::to_string(v).map_or(0, |s| s.len() as u64);
    let mut bytes = 0;
    let mut deferred = false;
    for t in tools {
        if t.get("defer_loading") == Some(&Value::Bool(true)) {
            deferred = true;
        } else if t["name"] == SEARCH_TOOL {
            bytes += SEARCH_BYTES;
        } else {
            bytes += len(t);
        }
    }
    bytes + if deferred { DEFERRED_BYTES } else { 0 }
}

/// The tools a request on `spec` would send after the compilation
/// `current` (an append's): its recorded loaded set, or with none the whole
/// catalog; with no compilation the spec's fresh choice. `context.explain`
/// says the parts of the request this way.
pub fn sent_tools(spec: &RequestSpec, current: Option<&crate::compiler::Manifest>) -> Vec<Value> {
    let Some(fresh) = spec.defer.as_ref().filter(|d| !d.resolved) else {
        return spec.tools.to_vec();
    };
    match current {
        None => resolve(&spec.tools, fresh),
        Some(m) => match &m.loaded {
            Some(l) => resolve(&spec.tools, &fresh.over_record(l, m)),
            None => spec
                .tools
                .iter()
                .filter(|t| t["name"] != FIND)
                .cloned()
                .collect(),
        },
    }
}

/// The families a spec's request loaded, as its manifest records them.
pub fn loaded_of(spec: &RequestSpec) -> Option<Vec<String>> {
    spec.defer
        .as_ref()
        .map(|d| d.loaded.iter().cloned().collect())
}

/// The tools a spec's request loaded one by one, listed and referenced, as its manifest records them (issue 137);
/// none when it loaded none that way.
pub fn loads_of(spec: &RequestSpec) -> (Option<Vec<String>>, Option<Vec<String>>) {
    let some = |v: &Vec<String>| (!v.is_empty()).then(|| v.clone());
    spec.defer.as_ref().map_or((None, None), |d| {
        (some(&d.loads.appended), some(&d.loads.referenced))
    })
}

/// Whether a tool is listed in the catalog the model is offered: `tools_find`
/// is not, since it joins a request only where something is deferred.
pub fn listed(canonical: &str) -> bool {
    canonical != "tools.find"
}

/// Register `tools_find` and `tools_describe` (issue 135).
pub fn register(r: &mut theseus_tools::Registry) {
    r.register(std::sync::Arc::new(find::FindTool));
    r.register(std::sync::Arc::new(describe::DescribeTool));
}

/// `tools_find`'s definition, as it goes out.
pub fn find_definition() -> Value {
    use theseus_tools::Tool;
    let t = find::FindTool;
    json!({
        "name": FIND,
        "description": t.description(),
        "input_schema": t.input_schema(),
    })
}

fn family_of(def: &Value) -> String {
    def.get("name")
        .and_then(Value::as_str)
        .map(family::of_wire)
        .unwrap_or_else(|| family::OTHER.to_string())
}

/// The families of a catalog's tools.
pub fn families_of(tools: &[Value]) -> BTreeSet<String> {
    tools.iter().map(family_of).collect()
}

/// The tools a request sends: `tools` (the whole catalog the place is
/// offered) with every tool of a family outside `d.loaded` deferred or left
/// out. Nothing is hidden when that would leave nothing loaded (the API
/// refuses a request whose tools are all deferred).
///
/// A tool the session loaded one by one (`d.loads`, issue 137) is never hidden by its family. Without the
/// provider's tool search the list is the `base` families' tools, sorted, and then the rest in the order the
/// session loaded them (`Loads::appended`, then `Loads::referenced`), a tool not loaded that way yet after those,
/// sorted: [`tooled`] records the order sent, so the next request lists them the same way. With it, the array is
/// the catalog's own order with `tools_find` among it; a referenced tool stays deferred (its reference loads it).
pub fn resolve(tools: &[Value], d: &Deferral) -> Vec<Value> {
    let plain: Vec<&Value> = tools
        .iter()
        .filter(|t| t.get("name").and_then(Value::as_str) != Some(FIND))
        .collect();
    let name = |t: &Value| {
        t.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let by_family = |t: &Value| {
        let f = family_of(t);
        family::hideable(&f) && !d.loaded.contains(&f) && !d.terse.contains(&f)
    };
    let hidden = |t: &Value| {
        by_family(t)
            && match d.mechanism {
                Mechanism::Search => !d.loads.appended.contains(&name(t)),
                Mechanism::Find => !d.loads.has(&name(t)),
            }
    };
    let any_loaded = plain.iter().any(|t| !hidden(t));
    let any_hidden = plain.iter().any(|t| hidden(t));
    if !any_hidden || !any_loaded {
        return plain.into_iter().cloned().collect();
    }
    match d.mechanism {
        Mechanism::Search => {
            let mut out = vec![json!({"type": SEARCH_TYPE, "name": SEARCH_TOOL})];
            let mut rest: Vec<Value> = plain
                .into_iter()
                .map(|t| {
                    let mut t = t.clone();
                    if hidden(&t) {
                        t["defer_loading"] = Value::Bool(true);
                    }
                    t
                })
                .collect();
            // `tools_find` loads a tool by name, and carries the references that surface it (issue 137).
            rest.push(find_definition());
            rest.sort_by(|a, b| {
                a.get("name")
                    .and_then(Value::as_str)
                    .cmp(&b.get("name").and_then(Value::as_str))
            });
            out.extend(rest);
            out
        }
        Mechanism::Find => {
            let by_name = |a: &Value, b: &Value| {
                a.get("name")
                    .and_then(Value::as_str)
                    .cmp(&b.get("name").and_then(Value::as_str))
            };
            let is_base = |t: &Value| d.loads.base.contains(&family_of(t));
            let mut base: Vec<Value> = plain
                .iter()
                .filter(|t| !hidden(t) && is_base(t))
                .map(|t| (*t).clone())
                .chain([find_definition()].into_iter().filter(is_base))
                .collect();
            base.sort_by(by_name);
            let mut rest: Vec<Value> = plain
                .iter()
                .filter(|t| !hidden(t) && !is_base(t))
                .map(|t| (*t).clone())
                .chain([find_definition()].into_iter().filter(|t| !is_base(t)))
                .collect();
            let order: Vec<&String> = d.loads.every().collect();
            let at = |t: &Value| {
                let n = name(t);
                order.iter().position(|w| **w == n).unwrap_or(usize::MAX)
            };
            rest.sort_by(|a, b| at(a).cmp(&at(b)).then_with(|| by_name(a, b)));
            base.extend(rest);
            base
        }
    }
}

/// The tools of a resolved list sent after its base families', in order (issue 137): what the next request
/// lists after the base the same way.
fn appended_order(sent: &[Value], d: &Deferral) -> Vec<String> {
    sent.iter()
        .filter(|t| !d.loads.base.contains(&family_of(t)))
        .filter_map(|t| t.get("name").and_then(Value::as_str))
        .filter(|n| *n != FIND && *n != SEARCH_TOOL)
        .map(str::to_string)
        .collect()
}

/// `spec` with its tools resolved by `d` (none: whole, `tools_find` out).
fn tooled<'a>(spec: Cow<'a, RequestSpec>, d: Option<&Deferral>) -> Cow<'a, RequestSpec> {
    let mut s = spec.into_owned();
    match d {
        Some(d) => {
            s.tools = s.tools.resolved(d, |all| resolve(all, d));
            let mut loads = d.loads.clone();
            // Without search the order sent is what the next request keeps (issue 137); with it, the tools
            // listed in full stay as the session loaded them.
            if d.mechanism == Mechanism::Find && !d.loads.base.is_empty() {
                loads.appended = appended_order(&s.tools, d);
                loads.referenced.retain(|r| !loads.appended.contains(r));
            }
            s.defer = Some(Deferral {
                resolved: true,
                loads,
                ..d.clone()
            });
        }
        None => {
            let plain = |t: &&Value| t.get("name").and_then(Value::as_str) != Some(FIND);
            s.tools = s
                .tools
                .iter()
                .filter(plain)
                .cloned()
                .collect::<Vec<_>>()
                .into();
            s.defer = None;
        }
    }
    Cow::Owned(s)
}

/// The two specs a compile renders from: the one an append renders and the
/// one a recompile does (`compile_with`'s `appended` and `recompiled`). An
/// append keeps the walk's recorded memberships and the loaded set the
/// current compilation recorded, so its request is byte for byte the last
/// one's; a recompile (and the clearing and ring passes, which render from
/// it) takes the current memberships and the spec's fresh selection. `None`
/// for the first means the two are one spec.
pub fn forks<'a>(input: &CompileInput<'a>) -> (Option<Cow<'a, RequestSpec>>, Cow<'a, RequestSpec>) {
    let spec = input.spec;
    let (guided_rec, guided_app) = match spec.walk.as_deref() {
        None => (Cow::Borrowed(spec), None),
        Some(walk) => (
            crate::ontology::guided(spec, walk.compose(&walk.current)),
            input.current.map(|c| {
                crate::ontology::guided(
                    spec,
                    walk.compose(&crate::ontology::recorded(&c.manifest.memberships)),
                )
            }),
        ),
    };
    let Some(fresh) = spec.defer.as_ref().filter(|d| !d.resolved) else {
        return (guided_app, guided_rec);
    };
    let app = input.current.map(|c| {
        let sticky = c
            .manifest
            .loaded
            .as_ref()
            .map(|l| fresh.over_record(l, &c.manifest));
        let base = guided_app.unwrap_or_else(|| guided_rec.clone());
        tooled(base, sticky.as_ref())
    });
    // A new chain keeps what the session loaded tool by tool (issue 137).
    let fresh = fresh.with_session(input.current.map(|c| &c.manifest));
    (app, tooled(guided_rec, Some(&fresh)))
}

/// `spec` with the tools the compilation of `current` recorded sending: its
/// loaded set exactly (a turn's request rebuilt, own-benchmark's replay).
/// With deferral off now, `spec` as it is.
///
/// The fresh choice decides only the mechanism here. Its `added` and
/// `dropped` are a *later* turn's business — what an append would put on or
/// take off that set (`Deferral::over`) — and reading them here rebuilt a
/// request nobody sent: a turn that admitted a family its words asked for
/// recorded it, and the fresh choice made with no words dropped it again, so
/// the rebuilt tools digested to something else and the replay was refused
/// (theseus-6su0y, found when a private place began admitting the tasks on
/// every turn).
pub fn as_recorded(spec: RequestSpec, current: &crate::compiler::Manifest) -> RequestSpec {
    let Some(fresh) = spec.defer.clone().filter(|d| !d.resolved) else {
        return spec;
    };
    let sticky = current.loaded.as_ref().map(|l| Deferral {
        mechanism: fresh.mechanism,
        loaded: l.iter().cloned().collect(),
        resolved: false,
        added: BTreeSet::new(),
        dropped: BTreeSet::new(),
        raised: None,
        terse: fresh.terse.clone(),
        loads: Loads {
            base: fresh.loads.base.clone(),
            appended: current.appended.clone().unwrap_or_default(),
            referenced: current.referenced.clone().unwrap_or_default(),
            picks: Vec::new(),
            coding: Vec::new(),
        },
    });
    tooled(Cow::Owned(spec), sticky.as_ref()).into_owned()
}

/// The tools a request hides, for the conversation's notes: those it sends
/// with `defer_loading`, and those of the catalog it leaves out.
pub fn hidden_of(catalog: &[Value], sent: &[Value]) -> Vec<HiddenTool> {
    let sent_names: BTreeSet<&str> = sent
        .iter()
        .filter_map(|t| t.get("name").and_then(Value::as_str))
        .collect();
    let deferred = |name: &str| {
        sent.iter().any(|t| {
            t.get("name").and_then(Value::as_str) == Some(name)
                && t.get("defer_loading") == Some(&Value::Bool(true))
        })
    };
    let cuts = crate::scrub::Cuts::live();
    catalog
        .iter()
        .filter_map(|t| {
            let name = t.get("name").and_then(Value::as_str)?;
            if name == FIND || (sent_names.contains(name) && !deferred(name)) {
                return None;
            }
            let desc = t.get("description").and_then(Value::as_str).unwrap_or("");
            let line = desc.split_inclusive(". ").next().unwrap_or(desc).trim();
            Some(HiddenTool {
                wire: name.to_string(),
                family: family::of_wire(name),
                line: crate::scrub::safe::head_with(&cuts, line, 160)
                    .0
                    .to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;

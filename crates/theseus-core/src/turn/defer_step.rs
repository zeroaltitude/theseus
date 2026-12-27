//! The turn's side of deferred tools (theseus-7m7w.2): the fresh choice of
//! the families a request loads (made once a turn, from the board's counts
//! in memory), what the compile sent, a response's searches, a call to a tool
//! the request did not load, and the turn's row at its end.
//!
//! The choice is the spec's `defer`; whether it applies is the compile's
//! (`tools_defer::forks`): an append keeps the loaded set its compilation
//! recorded, a recompile takes this one.

use std::collections::BTreeSet;

use theseus_protocol::modes::SessionMode;

use super::{Turn, TurnRunner};
use crate::catalog::TokenRates;
use crate::compiler::{Compiled, RequestSpec};
use crate::fact::tools_defer::{ToolsMissed, ToolsSearched, ToolsUsed};
use crate::provider::{ModelResponse, ToolUse};
use crate::tools_defer::board::{Miss, Offer};
use crate::tools_defer::fit::Fit;
use crate::tools_defer::{self, scan, Deferral, Mechanism, PlaceKind};

/// What a turn's message says about its tools: its text, the families Jev judged relevant to it,
/// and the prompt tier's admission ceiling (`admit_ceiling` without one), and whether the turn has no input of a person's, so
/// the work it sees is work Theseus noticed itself (theseus-o1h3f.3).
#[derive(Default, Clone, Copy)]
struct Said<'a> {
    ask: &'a str,
    jev: &'a [(String, f64)],
    ceiling: Option<f64>,
    noticed: bool,
    /// Whether this choice stands for a request the session will really send: a turn's, or the
    /// keep-warm read and `context.explain`, which must say what the next turn sends. False for
    /// the census, whose number is the place's first-request budget: what a request costs
    /// *before* anything is admitted (`first_request`). Only the standing admissions of a place
    /// read it; a message's own are the census's blind spot either way, since it has no message.
    acting: bool,
    /// The place is a coding place (build 263): the `code` family is listed in brief, outside the
    /// deferral as a terse group is. The view the spec's catalog was built for says it.
    coding: bool,
    /// The work is about code though nothing was edited or built: a code file was read here, or the turn's verdict says
    /// so. The code tools that only read load.
    reads_code: bool,
    /// Jev's picks for the message (issue 137, `turn::picks_step`), most probable first.
    picks: &'a [(String, f64)],
    /// The turn is Theseus's own self-improvement pipeline's (`is_self`): it loads the `self` family, which those
    /// sessions call in about half their turns (issue 137's measurement).
    self_run: bool,
}

/// The family of Theseus's own development tools.
const SELF: &str = "self";

/// Theseus's own self-improvement turns load the `self` family (issue 137): over 30 days those sessions called it in
/// 58 of their 123 turns, and every one of its 16 misses was theirs; no other session called it.
fn self_loads(self_run: bool, known: &BTreeSet<String>) -> BTreeSet<String> {
    (self_run && known.contains(SELF))
        .then(|| SELF.to_string())
        .into_iter()
        .collect()
}

/// Which of the `code` family's tools a turn loads by rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeSet {
    /// Those that only read (`lsp::READS`): work about code in which nothing was edited or built.
    Reads,
    /// All of them: coding work, and a self run (whose role's ceiling has taken out what it may not use).
    All,
}

impl CodeSet {
    /// The set for a turn that is `coding` work (or a self run), or else only `reads` code.
    fn of(coding: bool, reads: bool) -> Option<Self> {
        match (coding, reads) {
            (true, _) => Some(Self::All),
            (false, true) => Some(Self::Reads),
            (false, false) => None,
        }
    }

    fn has(self, wire: &str) -> bool {
        self == Self::All || (crate::lsp::READS.iter()).any(|n| theseus_tools::wire_name(n) == wire)
    }
}

/// The `code` family's tools of a place's deferrable catalog that `set` holds, sorted by wire name, unless the family is
/// loaded whole already (issue 142): what work on code loads tool by tool.
fn coding_loads(
    deferrable: &[serde_json::Value],
    loaded: &BTreeSet<String>,
    set: CodeSet,
) -> Vec<String> {
    let code = tools_defer::terse::CODING;
    if loaded.contains(code) {
        return Vec::new();
    }
    let mut out: Vec<String> = deferrable
        .iter()
        .filter_map(|d| d["name"].as_str())
        .filter(|w| tools_defer::family::of_wire(w) == code && set.has(w))
        .map(String::from)
        .collect();
    out.sort();
    out
}

impl Said<'_> {
    /// The choice a request that will be sent makes with no message of its own.
    fn acting() -> Said<'static> {
        Said {
            acting: true,
            ..Said::default()
        }
    }
}

/// Whether a turn's author is Theseus's own pipeline (`self:backlog`, `self:mint`, `self:review`):
/// a prefix, so a stage added later is covered.
pub(super) fn is_self(author: &str) -> bool {
    author.starts_with("self:")
}

/// `tools` with the chat acts `more` in it, each once, sorted by wire name with the rest, so the
/// request's tool list is deterministic byte for byte (`Registry::definitions_of`'s order).
///
/// **Each once**: the tools of a turn settle twice when a verdict that lands after the first settle
/// makes the turn deep (`tier`'s `tools_behind`, theseus-a2kh6), on the spec the first settle left.
/// The acts offered then are in it already, and the offer for the same turn is the same acts again.
/// A request that names a tool twice is refused whole by the provider (400, "Tool names must be
/// unique"), and the turn with it: seen on the owner's machine, 2026-11-18. So an act offered now
/// replaces the one of its name that is there, and never joins it.
fn with_offered(
    tools: &[serde_json::Value],
    more: Vec<serde_json::Value>,
) -> Vec<serde_json::Value> {
    let offered: BTreeSet<String> = more
        .iter()
        .filter_map(|d| d["name"].as_str().map(str::to_string))
        .collect();
    let mut defs: Vec<serde_json::Value> = tools
        .iter()
        .filter(|d| d["name"].as_str().is_none_or(|n| !offered.contains(n)))
        .cloned()
        .chain(more)
        .collect();
    defs.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    defs
}

/// The last word before a spec's tools settle: no name twice. Nothing reaches here with one today
/// ([`with_offered`] is why); if something ever does, the first of a name is kept, the fault is
/// logged as the error it is, and the turn is sent rather than refused whole.
fn named_once(spec: &mut RequestSpec) {
    if let Some((kept, twice)) = once(&spec.tools) {
        tracing::error!(
            tools = ?twice,
            "a request's tools named a tool twice; the first of each is kept (this is a fault: say so)"
        );
        spec.tools = kept.into();
    }
}

/// `tools` with the first of each name, and the names that came twice; `None` when none did.
fn once(tools: &[serde_json::Value]) -> Option<(Vec<serde_json::Value>, Vec<String>)> {
    let mut seen = BTreeSet::new();
    let mut twice = Vec::new();
    let kept: Vec<serde_json::Value> = tools
        .iter()
        .filter(|d| match d["name"].as_str() {
            Some(n) if !seen.insert(n.to_string()) => {
                twice.push(n.to_string());
                false
            }
            _ => true,
        })
        .cloned()
        .collect();
    (!twice.is_empty()).then_some((kept, twice))
}

impl TurnRunner {
    /// The kind of place a session's turn speaks in, for the loaded set.
    pub(crate) fn place_kind(&self, session_id: &str, task: bool) -> PlaceKind {
        PlaceKind::of(
            task,
            self.outbox.target(session_id).as_deref(),
            !self.failed_turns.driver_retries(),
        )
    }

    /// Settle the spec's deferral for this turn: the families its place kind
    /// loads now, and how the model reaches the rest. Nothing when
    /// `[tools.defer]` is off.
    ///
    /// The ceiling it settled at is kept on the turn, so a verdict that lands
    /// after this can say whether the tools must settle again (`tier`'s
    /// [`TurnRunner::tools_behind`], theseus-a2kh6): the first settle is at the
    /// turn's start, before any verdict has landed, so a deep turn settles its
    /// tools at the ordinary ceiling.
    pub(super) fn defer_tools(&self, t: &mut Turn<'_>, spec: &mut RequestSpec) {
        self.chat_acts_offered(t, spec);
        self.form_offered(t, spec);
        self.flows_in_scope(t, spec);
        named_once(spec);
        // A narrowed set (issue 132) is offered whole: nothing of it is deferred.
        if self.narrow_tools(t, spec) {
            t.route.tools_ceiling = None;
            return;
        }
        let kind = self.place_kind(t.tc.session_id, t.tc.task.is_some());
        let ceiling = t.route.injection.as_ref().map(|b| b.admit_ceiling);
        let chosen = self.picks_chosen(t);
        let said = Said {
            ask: &t.route.ask,
            jev: t.route.families.relevant.as_deref().unwrap_or_default(),
            ceiling,
            // The turn's own read of "no input" (`Turn::continuation`: the wake, the task
            // report, the routine's run) or its author's (the pipeline's own turns carry an
            // objective as input), never the session's kind: a task session's typed turn is a
            // person's (theseus-lmyvl).
            noticed: t.continuation || t.self_authored,
            acting: true,
            coding: t.tc.coding,
            reads_code: self.reads_code(t),
            picks: &chosen,
            self_run: t.self_authored,
        };
        spec.defer = self.deferral_in(t.tc.session_id, kind, spec, said);
        Self::picks_applied(t);
        self.picks_loaded(t, spec);
        t.route.tools_ceiling = spec
            .defer
            .is_some()
            .then(|| ceiling.unwrap_or(self.cfg.tools.defer.admit_ceiling));
    }

    /// Whether the turn's work is about code, edited or not: its verdict says so, or its session has read a code file.
    fn reads_code(&self, t: &Turn<'_>) -> bool {
        t.route.code_work
            || t.route.injection.as_ref().is_some_and(|b| b.coding)
            || self.tools.defer.reading(t.tc.session_id)
    }

    /// Whether the turn's verdict said its work is code after its tools had settled, and some of the code tools that
    /// only read are not loaded yet: they settle again, as for a deeper ceiling (`tier`'s `tools_behind`). False once the
    /// session has them, so a conversation about code settles twice once.
    pub(super) fn code_behind(&self, t: &Turn<'_>, spec: &RequestSpec) -> bool {
        let Some(d) = spec.defer.as_ref().filter(|_| self.reads_code(t)) else {
            return false;
        };
        let deferrable = self.tools.terse().deferrable(&spec.tools);
        coding_loads(&deferrable, &d.loaded, CodeSet::Reads)
            .iter()
            .any(|w| !d.loads.has(w))
    }

    /// This turn's new picks (issue 137): with the provider's tool search, the harness's `tools_find` pair that
    /// surfaces them; and the turn's row's record of each. A pair that cannot be written loads nothing by reference.
    fn picks_loaded(&self, t: &mut Turn<'_>, spec: &mut RequestSpec) {
        let Some(d) = spec.defer.as_mut() else {
            return;
        };
        if d.loads.picks.is_empty() && d.loads.coding.is_empty() {
            return;
        }
        let new: Vec<String> = d.loads.picks.iter().map(|(w, _)| w.clone()).collect();
        if let Err(e) = Self::picks_written(t, d.mechanism, &new, &d.loads.coding) {
            tracing::warn!(error = %format!("{e:#}"), "tools.v1: the picks' tools_find pair was not written; they stay in the menu");
            d.loads
                .referenced
                .retain(|w| !new.contains(w) && !d.loads.coding.contains(w));
            d.loads.picks.clear();
            d.loads.coding.clear();
            return;
        }
        self.tools.defer.picked(t.tc.session_id, &d.loads.picks);
        self.code_tools_loaded(t, &d.loads.coding);
    }

    /// The code tools `new` are loaded for the turn's session: kept, and its project's servers are connected to
    /// (`Board::near`, issue 162).
    fn code_tools_loaded(&self, t: &Turn<'_>, new: &[String]) {
        self.tools.defer.coding_loaded(t.tc.session_id, new);
        if let Some(board) = self.tools.lsp.as_ref().filter(|_| !new.is_empty()) {
            board.near(self.tools.cwd_for(t.tc.dir));
        }
    }

    /// **The chat acts this turn is offered** (chat-acts-are-tools, S43-1):
    /// the tool that answers the question waiting HERE, the one that lets the
    /// call held HERE run as it was first proposed, and the one that asks for
    /// an import sync. None of the three is in the place's kept catalog
    /// (`chat_acts::conditional`), because each is true of one session at one
    /// moment; this is where the ones that apply go in, with a description
    /// naming what is waiting or held. A turn with nothing waiting is offered
    /// no answer tool at all.
    ///
    /// It also **binds the message that started this turn** to the turn, which
    /// is the structural rule the allow tool takes: a continuation — a wake, a
    /// task's report, Theseus's own pipeline — claims nothing and is offered
    /// nothing, so a message the owner meant for the turn before cannot be
    /// taken by the one after it.
    ///
    /// With nothing waiting, nothing held and no import configured this reads
    /// one lock and changes nothing.
    fn chat_acts_offered(&self, t: &Turn<'_>, spec: &mut RequestSpec) {
        let more = self.tools.chat_acts.offers(
            t.tc.session_id,
            t.tc.turn_id,
            t.arrived,
            t.tc.class,
            t.continuation || t.self_authored,
        );
        if more.is_empty() {
            return;
        }
        spec.tools = with_offered(&spec.tools, more).into();
    }

    /// The form a session owes its verdict on (`verdict_form`): in no place's catalog, since it is true of one
    /// session, and with the answers that one may give.
    fn form_offered(&self, t: &Turn<'_>, spec: &mut RequestSpec) {
        if let Some(o) = crate::verdict_form::owes(&self.tools, &t.tc) {
            spec.tools = with_offered(&spec.tools, vec![crate::verdict_form::definition(o)]).into();
        }
    }

    /// A loaded flow's tool stays in the request only where the flow is
    /// offered: its repository holds the session's directory, and its kinds
    /// of place include this one (theseus-pw1q.21.4). With no flow loaded
    /// this reads one lock and changes nothing.
    fn flows_in_scope(&self, t: &Turn<'_>, spec: &mut RequestSpec) {
        let flows = &self.tools.flows;
        if !flows.any() {
            return;
        }
        let kind = self.place_kind(t.tc.session_id, t.tc.task.is_some());
        let cwd = self.tools.cwd_for(t.tc.dir);
        let keep = |d: &serde_json::Value| {
            let Some(name) = d["name"]
                .as_str()
                .and_then(|n| n.strip_prefix(crate::flow::tool::WIRE_PREFIX))
            else {
                return true;
            };
            flows
                .get(name)
                .is_some_and(|e| crate::flow::tool::in_scope(&e.spec, &cwd, kind))
        };
        if spec.tools.iter().any(|d| !keep(d)) {
            spec.tools = spec
                .tools
                .iter()
                .filter(|d| keep(d))
                .cloned()
                .collect::<Vec<_>>()
                .into();
        }
    }

    /// The fresh choice for a session's next request on `spec`, with no message of its own: the
    /// keep-warm read, whose request must be the next turn's prefix, and `context.explain`, which
    /// says what that request carries. Both stand for a request that will be sent, so the place's
    /// standing admissions are in it.
    pub(crate) fn deferral(&self, sid: &str, task: bool, spec: &RequestSpec) -> Option<Deferral> {
        let said = Said {
            coding: self.view_of(sid).coding,
            reads_code: self.tools.defer.reading(sid),
            ..Said::acting()
        };
        self.deferral_in(sid, self.place_kind(sid, task), spec, said)
    }

    /// The same for a census, which counts a *fresh* first request against the place's budget and
    /// admits nothing (`first_request`): a fresh session's first request on a kind of place the
    /// daemon has no session in is counted with that kind's families, not the CLI's.
    pub(crate) fn census_deferral(
        &self,
        sid: &str,
        task: bool,
        fresh: Option<&str>,
        spec: &RequestSpec,
    ) -> Option<Deferral> {
        let kind = fresh
            .and_then(PlaceKind::parse)
            .unwrap_or_else(|| self.place_kind(sid, task));
        // A fresh session's first request is never a coding place's: nothing has been edited yet.
        let said = Said {
            coding: fresh.is_none() && self.view_of(sid).coding,
            reads_code: fresh.is_none() && self.tools.defer.reading(sid),
            ..Said::default()
        };
        self.deferral_in(sid, kind, spec, said)
    }

    /// Admit the families `[tools.defer] always_admitted_private` names into a private place's
    /// request — the owner's own cli, terminal UI, web UI or DM — before the message is read
    /// (theseus-6su0y), so no discovery step stands between the owner and them. Whatever the
    /// message says, whatever the ledger says, and whichever model answers.
    ///
    /// The 1.0.4 release smoke started a task in one run of three. The words were the same every
    /// time and `want::asks_for_task` caught them every time, but `want::extra` admits nothing
    /// once the fresh choice is already past the place's budget, and in the two that failed it
    /// was. So the model was offered no task tool, said it had none, and then described work it
    /// had never done.
    ///
    /// Each rides past the budget by exactly its own size, as a noticed turn's tasks do, and is
    /// held to the place's ceiling as a named family is (`want::fits`). The first request's
    /// budget is what a request costs before anything is admitted, which is what the census
    /// measures, and is why only a request that will be sent reads this (`Said::acting`).
    fn admit_standing(
        &self,
        known: &BTreeSet<String>,
        fit: &mut Fit,
        extra: &mut BTreeSet<String>,
        loaded: &mut BTreeSet<String>,
        offer: &impl Fn(&BTreeSet<String>, &Fit) -> BTreeSet<String>,
    ) {
        for fam in &self.cfg.tools.defer.always_admitted_private {
            if !known.contains(fam)
                || loaded.contains(fam)
                || !tools_defer::want::fits(fit, loaded, fam)
            {
                continue;
            }
            let whole = fit.total(&*loaded) + fit.tokens(fam);
            fit.raised = fit.raised.max(whole.saturating_sub(fit.budget));
            extra.insert(fam.clone());
            *loaded = offer(extra, fit);
        }
    }

    /// The fresh choice in a kind of place for a turn whose message said
    /// `ask`: where the model has no tool search, the families the message
    /// names load too (`tools_defer::want`, theseus-jpjcd), and those Jev
    /// judged relevant to it (`jev`, theseus-xlri5), up to the prompt tier's
    /// `ceiling` (`admit_ceiling` without one).
    fn deferral_in(
        &self,
        sid: &str,
        kind: PlaceKind,
        spec: &RequestSpec,
        Said {
            ask,
            jev,
            ceiling,
            noticed,
            acting,
            coding,
            reads_code,
            picks,
            self_run,
        }: Said<'_>,
    ) -> Option<Deferral> {
        let cfg = &self.cfg.tools.defer;
        if !cfg.enabled {
            return None;
        }
        let row = self.catalog.get(&spec.model);
        let mechanism = match row {
            Some(e) if e.tool_search => Mechanism::Search,
            _ => Mechanism::Find,
        };
        // A group listed in brief (issue 135), or `code` in a coding place (build 263), is never weighed or hidden.
        let terse = self.tools.terse().at(coding);
        let deferrable = terse.deferrable(&spec.tools);
        let known = tools_defer::families_of(&deferrable);
        let now = self.kernel.now_ms();
        let board = &self.tools.defer;
        let mut extra = self.extra_in(sid, kind, self_run, &known);
        // Learned families stay inside the place's budget (theseus-buz3h).
        let rates = row.map_or_else(|| TokenRates::of(&spec.model), |e| e.bytes_per_token);
        let multiple = ceiling.unwrap_or(cfg.admit_ceiling);
        let mut fit = Fit::of(kind, spec, rates, mechanism, multiple);
        let offer = |extra: &BTreeSet<String>, fit: &Fit| {
            board
                .select(
                    sid,
                    kind,
                    cfg,
                    now,
                    &Offer {
                        known: &known,
                        extra,
                        fit: Some(fit),
                    },
                )
                .loaded()
        };
        let mut loaded = offer(&extra, &fit);
        if acting && kind.private() {
            self.admit_standing(&known, &mut fit, &mut extra, &mut loaded, &offer);
        }
        // A message that asks for a task loads the tasks family whichever way the model reaches
        // the rest (theseus-gg78p), held to the ceiling as `want::extra` holds it. Left out, it
        // stays deferred and searchable (theseus-s48k6).
        if mechanism == Mechanism::Search
            && known.contains(tools_defer::family::TASKS)
            && tools_defer::want::asks_for_task(ask)
            && !loaded.contains(tools_defer::family::TASKS)
            && tools_defer::want::fits(&fit, &loaded, tools_defer::family::TASKS)
        {
            extra.insert(tools_defer::family::TASKS.to_string());
            loaded = offer(&extra, &fit);
        }
        // A turn with no person's input loads the tasks too: no budget was promised to a person
        // there, and the model cannot start work it noticed from a tool it cannot see
        // (theseus-o1h3f.3). Not held to the place's ceiling: the ceiling is the owner's promise about
        // what a person's turn costs, and 13,290 tokens of tasks alone would break it.
        if noticed
            && known.contains(tools_defer::family::TASKS)
            && !loaded.contains(tools_defer::family::TASKS)
        {
            // It rides past the place's budget by exactly its own size, as an admitted family does
            // (`fit.rs`): the learned families stay held to the budget plus that raise, so admitting
            // the tasks evicts none of them.
            let whole = fit.total(&loaded) + fit.tokens(tools_defer::family::TASKS);
            fit.raised = fit.raised.max(whole.saturating_sub(fit.budget));
            extra.insert(tools_defer::family::TASKS.to_string());
            loaded = offer(&extra, &fit);
        }
        // An append keeps the families its compilation recorded, so the family joins as a find's
        // does (`Deferral::over`): the request changes once, where the wake's turn is.
        let mut added: BTreeSet<String> = (noticed && loaded.contains(tools_defer::family::TASKS))
            .then(|| tools_defer::family::TASKS.to_string())
            .into_iter()
            .collect();
        // The place's own admissions join an append the same way, so a conversation that
        // compiled before this was its place's rule carries them from its next turn rather than
        // from its next recompile (theseus-6su0y). Once that compilation records them, the
        // appended set and the fresh one agree again and nothing recompiles for this.
        if acting && kind.private() {
            added.extend(
                cfg.always_admitted_private
                    .iter()
                    .filter(|f| loaded.contains(*f))
                    .cloned(),
            );
        }
        let mut raised = None;
        if mechanism == Mechanism::Find {
            // A family the message names, or Jev judged relevant, is held to the whole request, as
            // the learned loads are (`fit`), and may raise it past the budget to the ceiling
            // (theseus-xlri5); the learned families stay held to the budget plus that raise.
            let wanted = tools_defer::want::extra(ask, jev, &deferrable, &loaded, &fit);
            if !wanted.is_empty() {
                let base = fit.total(&loaded);
                let whole = base + wanted.iter().map(|a| a.tokens).sum::<u64>();
                fit.raised = whole.saturating_sub(fit.budget);
                raised = (fit.raised > 0).then(|| tools_defer::raised(&fit, base, whole, &wanted));
                extra.extend(wanted.into_iter().map(|a| a.family));
                loaded = offer(&extra, &fit);
            }
        }
        // The converse of `added`: a person's turn drops a family only the loosening loaded, so the
        // append's tools differ from the compilation's and it recompiles without it. Read after the
        // message's own admissions, so a family this turn loads is never dropped.
        let dropped: BTreeSet<String> = (!noticed && !loaded.contains(tools_defer::family::TASKS))
            .then(|| tools_defer::family::TASKS.to_string())
            .into_iter()
            .collect();
        let coded = CodeSet::of(coding || self_run, reads_code);
        let loads = self.loads_in(sid, (mechanism, acting, coded), &loaded, &deferrable, picks);
        Some(Deferral {
            mechanism,
            loaded,
            resolved: false,
            added,
            dropped,
            raised,
            terse: terse.families().clone(),
            loads,
        })
    }

    /// What a turn admits before its words are read: in plan mode the family that holds the plan's tools
    /// (theseus-lyxy), since the refusal in plan mode names one of them; in a pursuit's own session the tasks, which
    /// close its plan items and itself with `task_close` (issue 73, Phase 2), where any other task's session finds
    /// them by a search; in a self-improvement turn the `self` family (issue 137, `self_loads`).
    fn extra_in(
        &self,
        sid: &str,
        kind: PlaceKind,
        self_run: bool,
        known: &BTreeSet<String>,
    ) -> BTreeSet<String> {
        let mut extra = self_loads(self_run, known);
        if self.tools.modes.mode_of(sid) == SessionMode::Plan {
            extra.insert(tools_defer::PLAN_FAMILY.to_string());
        }
        let pursued = || crate::pursuit::read(&self.store, sid).ok().flatten();
        if kind == PlaceKind::Task && pursued().is_some_and(|p| p.is_open()) {
            extra.insert(tools_defer::family::TASKS.to_string());
        }
        extra
    }

    /// What loads tool by tool (issue 137): the groups listed first (`[tools.defer] always_loaded`, the ones that
    /// never hide, the ones listed in brief), what the conversation loaded one by one before (none for the census,
    /// which counts a fresh first request), and Jev's picks that are not loaded yet, appended without the provider's
    /// tool search and surfaced by reference with it.
    fn loads_in(
        &self,
        sid: &str,
        (mechanism, acting, coded): (Mechanism, bool, Option<CodeSet>),
        loaded: &BTreeSet<String>,
        deferrable: &[serde_json::Value],
        picks: &[(String, f64)],
    ) -> tools_defer::Loads {
        let cfg = &self.cfg.tools.defer;
        let mut base: BTreeSet<String> = cfg.always_loaded.iter().cloned().collect();
        base.extend([
            tools_defer::family::OTHER.into(),
            tools_defer::FAMILY.into(),
        ]);
        base.extend(self.tools.terse().families().iter().cloned());
        let mut loads = match acting {
            true => self.tools.defer.loads(sid),
            false => tools_defer::Loads::default(),
        };
        loads.base = base;
        let offered = |w: &str| deferrable.iter().any(|d| d["name"].as_str() == Some(w));
        let new: Vec<(String, f64)> = picks
            .iter()
            .filter(|(w, _)| offered(w) && !loaded.contains(&tools_defer::family::of_wire(w)))
            .filter(|(w, _)| !loads.has(w))
            .cloned()
            .collect();
        for (w, _) in &new {
            match mechanism {
                Mechanism::Find => loads.appended.push(w.clone()),
                Mechanism::Search => loads.referenced.push(w.clone()),
            }
        }
        loads.picks = new;
        // Coding work loads the `code` tools in full, by rule and not by a pick (issue 142): a conversation that
        // edited a code file or ran a build or a test (`lsp::coding`), and a self build from its first request. Each
        // loads as a pick does (appended, or surfaced by reference), so the cached front holds and it stays loaded. Work
        // that only reads code loads those that only read.
        if let Some(set) = coded {
            for w in coding_loads(deferrable, loaded, set) {
                if loads.has(&w) {
                    continue;
                }
                match mechanism {
                    Mechanism::Find => loads.appended.push(w.clone()),
                    Mechanism::Search => loads.referenced.push(w.clone()),
                }
                loads.coding.push(w);
            }
        }
        loads
    }

    /// The families a `tools_find` of the last loop asked for join this
    /// turn's tools now, so the model can call a found tool in the turn that
    /// found it (theseus-342qy). The next compile sees tools its compilation
    /// did not record and recompiles (`tools_changed`); tools lead the cached
    /// prefix, so that request misses the cache either way, and the turns
    /// after append cache-warm. Only where the model has no tool search: a
    /// provider's own search loads in the same turn already.
    pub(super) fn defer_found(&self, t: &Turn<'_>, spec: &mut RequestSpec) {
        let found = self.tools.defer.take_found(t.tc.session_id);
        let named = self.tools.defer.take_found_tools(t.tc.session_id);
        if found.is_empty() && named.is_empty() {
            return;
        }
        let Some(d) = spec.defer.as_mut().filter(|d| !d.resolved) else {
            return;
        };
        // Tools named to `tools_find` or `tools_describe` (issue 137): listed after the rest at the next request
        // without the provider's tool search; with it, the result's reference surfaced them already.
        for w in named {
            let list = match d.mechanism {
                Mechanism::Find => &mut d.loads.appended,
                Mechanism::Search => &mut d.loads.referenced,
            };
            if !list.contains(&w) {
                list.push(w);
            }
        }
        if found.is_empty() {
            return;
        }
        if d.mechanism != Mechanism::Find {
            return;
        }
        let known = tools_defer::families_of(&spec.tools);
        let found: BTreeSet<String> = found.into_iter().filter(|f| known.contains(f)).collect();
        d.loaded.extend(found.iter().cloned());
        d.added.extend(found);
    }

    /// The `code` tools join at the next loop of the turn whose call made the place a coding place (issue 142: "from
    /// the first edit of a code file or the first build or test run"), as the families a `tools_find` of the last
    /// loop asked for join (`defer_found`): listed after the rest without the provider's tool search; with it,
    /// surfaced by the harness's `tools_find` pair naming them, written after the loop's results and before the next
    /// request, once (`picks_written`'s, at this loop). The turn's row says each was loaded by `coding`.
    ///
    /// Only where the place rule makes a coding place now (a private place, `ceiling.rs`'s `view_of`). A turn that
    /// began as one, or a self build, loaded them at its start (`loads_in`); the next turn's spec carries them from
    /// the session's loads, so nothing loads twice.
    ///
    /// A call that only read a code file loads those that only read, the same way; an edit or a build later in the turn
    /// loads the rest.
    pub(super) fn defer_coded(&self, t: &mut Turn<'_>, spec: &mut RequestSpec) {
        let sid = t.tc.session_id;
        if t.tc.coding || t.self_authored || spec.defer.as_ref().is_none_or(|d| d.resolved) {
            return;
        }
        let board = &self.tools.defer;
        let Some(set) = CodeSet::of(board.coding(sid), board.reading(sid)) else {
            return;
        };
        let deferrable = self.tools.terse().deferrable(&spec.tools);
        let Some(d) = spec.defer.as_mut() else {
            return;
        };
        let new: Vec<String> = coding_loads(&deferrable, &d.loaded, set)
            .into_iter()
            .filter(|w| !d.loads.has(w))
            .collect();
        if new.is_empty() || self.view_of(sid).class != crate::places::PlaceClass::Private {
            return;
        }
        let at = t.loops;
        if let Err(e) = Self::coding_written(t, d.mechanism, &new, at) {
            tracing::warn!(error = %format!("{e:#}"), "tools.v1: the code tools' tools_find pair was not written; they stay in the menu");
            return;
        }
        for w in &new {
            match d.mechanism {
                Mechanism::Find => d.loads.appended.push(w.clone()),
                Mechanism::Search => d.loads.referenced.push(w.clone()),
            }
            if !d.loads.coding.contains(w) {
                d.loads.coding.push(w.clone());
            }
        }
        self.code_tools_loaded(t, &new);
    }

    /// What the loop's compile sent: the families it loaded and the tools it
    /// hides, which `tools_find` and the answer to a miss read.
    pub(super) fn defer_noted(&self, t: &Turn<'_>, spec: &RequestSpec, compiled: &Compiled) {
        if !self.cfg.tools.defer.enabled {
            return;
        }
        let sid = t.tc.session_id;
        let kind = self.place_kind(sid, t.tc.task.is_some());
        let (mechanism, loaded, hidden) = match &compiled.compilation.manifest.loaded {
            Some(l) => (
                spec.defer.as_ref().map(|d| d.mechanism),
                l.iter().cloned().collect(),
                tools_defer::hidden_of(&spec.tools, &compiled.request.tools),
            ),
            None => (None, BTreeSet::new(), vec![]),
        };
        // The raise holds where the compile took the fresh set: an append over a set recorded
        // before it raised nothing this turn (theseus-xlri5).
        let raised = spec
            .defer
            .as_ref()
            .and_then(|d| d.raised.clone())
            .filter(|r| r.families.iter().all(|f| loaded.contains(&f.family)));
        self.tools.defer.note_raised(sid, raised);
        self.tools
            .defer
            .note_request(sid, kind, mechanism, loaded, hidden);
        // What the conversation loaded tool by tool stays loaded (issue 137): what this request sent, and what the
        // compilation it appends to recorded.
        let m = &compiled.compilation.manifest;
        let recorded = |v: &Option<Vec<String>>| v.clone().unwrap_or_default();
        self.tools
            .defer
            .note_loads(sid, &recorded(&m.appended), &recorded(&m.referenced));
        if let Some(d) = spec.defer.as_ref() {
            self.tools
                .defer
                .note_loads(sid, &d.loads.appended, &d.loads.referenced);
        }
    }

    /// The searches in a response, noted before its calls are run: a call to
    /// a tool a search of this response surfaced is no miss.
    pub(super) fn defer_response(&self, t: &Turn<'_>, resp: &ModelResponse) {
        if !self.cfg.tools.defer.enabled {
            return;
        }
        for f in scan::searches_in(&resp.content) {
            self.tools
                .defer
                .searched(t.tc.session_id, &f.query, &f.tools);
        }
    }

    /// The calls of a response that can run: one to a tool the request did not
    /// load, with no search that surfaced it, is answered with words naming the
    /// search and not run (`tools.missed`). Returns the rest, and how many
    /// were answered here.
    pub(super) fn defer_unloaded(
        &self,
        t: &mut Turn<'_>,
        tc: &crate::toolrun::TurnCtx<'_>,
        uses: &[ToolUse],
    ) -> anyhow::Result<(Vec<ToolUse>, u32)> {
        if !self.cfg.tools.defer.enabled {
            return Ok((uses.to_vec(), 0));
        }
        let sid = t.tc.session_id;
        let kind = self.place_kind(sid, t.tc.task.is_some());
        let board = &self.tools.defer;
        let (mut rest, mut answered) = (Vec::with_capacity(uses.len()), 0);
        for u in uses {
            match board.is_unsurfaced(sid, &u.name) {
                Some(h) => {
                    let miss = Miss {
                        tool: u.name.clone(),
                        family: h.family.clone(),
                    };
                    let words = tools_defer::find::miss_words(&h, board.mechanism(sid));
                    self.tools.not_run(tc, u, &words)?;
                    t.record(&ToolsMissed {
                        place: kind,
                        miss: &miss,
                    });
                    board.missed(sid, miss);
                    answered += 1;
                }
                None => {
                    board.called(sid, &u.name);
                    // An edit of code or a build makes this a coding place from the next turn on (build 263).
                    board.coded(sid, &u.name, &u.input);
                    rest.push(u.clone());
                }
            }
        }
        Ok((rest, answered))
    }

    /// The turn's rows: its use of its tools, and each search it made. Returns
    /// what its request admitted past the place's budget, for its result.
    pub(super) fn defer_ended(
        &self,
        t: &mut Turn<'_>,
    ) -> Option<theseus_protocol::route::ToolsRaised> {
        if !self.cfg.tools.defer.enabled {
            return None;
        }
        let sid = t.tc.session_id;
        let kind = self.place_kind(sid, t.tc.task.is_some());
        let turn = self.tools.defer.end_turn(sid, kind, self.kernel.now_ms());
        if turn.loaded.is_empty()
            && turn.used.is_empty()
            && turn.searches.is_empty()
            && turn.loads.is_empty()
            && t.route.narrowed.is_empty()
        {
            return turn.raised;
        }
        let board = &self.tools.defer;
        board.emit("used", turn.kind, &turn.used);
        board.emit(
            "searched",
            turn.kind,
            turn.searches.iter().flat_map(|s| &s.families),
        );
        board.emit("missed", turn.kind, turn.misses.iter().map(|m| &m.family));
        board.emit("unused", turn.kind, &turn.unused);
        let narrowed = std::mem::take(&mut t.route.narrowed);
        t.record(&ToolsUsed {
            turn: &turn,
            narrowed: &narrowed,
        });
        for s in &turn.searches {
            t.record(&ToolsSearched {
                place: turn.kind,
                search: s,
            });
        }
        turn.raised
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::{once, with_offered};

    fn names(tools: &[Value]) -> Vec<&str> {
        tools.iter().filter_map(|d| d["name"].as_str()).collect()
    }

    fn act(name: &str, says: &str) -> Value {
        json!({"name": name, "description": says, "input_schema": {"type": "object"}})
    }

    /// The tools of a turn settle twice when a late verdict makes it deep, on the spec the first
    /// settle left: the acts offered the second time are the same acts, and each is in the request
    /// once. Before this the second settle added them again, and the provider refused the whole
    /// request ("Tool names must be unique").
    #[test]
    fn the_acts_offered_at_a_second_settle_are_in_the_request_once() {
        let kept = vec![act("fs_read", "read"), act("proc_run", "run")];
        let offer = || {
            vec![
                act("chat_import_sync", "sync"),
                act("chat_move_to_thread", "move"),
                act("project_item_add", "add"),
                act("project_item_list", "list"),
            ]
        };
        let first = with_offered(&kept, offer());
        let second = with_offered(&first, offer());
        assert_eq!(first, second, "a second settle changes nothing");
        assert_eq!(
            names(&second),
            [
                "chat_import_sync",
                "chat_move_to_thread",
                "fs_read",
                "proc_run",
                "project_item_add",
                "project_item_list"
            ]
        );
        assert!(once(&second).is_none());
    }

    /// An act offered again with other words (what waits here has changed) takes the place of the
    /// one of its name; an act no longer offered stays as the first settle left it, which is the
    /// request the turn's first call was already made with.
    #[test]
    fn an_act_offered_again_replaces_the_one_of_its_name() {
        let first = with_offered(
            &[act("fs_read", "read")],
            vec![
                act("chat_answer_question", "one waits"),
                act("chat_import_sync", "sync"),
            ],
        );
        let second = with_offered(&first, vec![act("chat_answer_question", "two wait")]);
        assert_eq!(
            names(&second),
            ["chat_answer_question", "chat_import_sync", "fs_read"]
        );
        assert_eq!(second[0]["description"], "two wait");
    }

    /// The last word: a list that names a tool twice keeps the first of each and says which.
    #[test]
    fn a_name_twice_keeps_its_first_and_is_named() {
        let tools = vec![
            act("a", "first"),
            act("b", "only"),
            act("a", "second"),
            json!({"type": "tool_search_tool_regex_20251119"}),
        ];
        let (kept, twice) = once(&tools).unwrap();
        assert_eq!(twice, ["a"]);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0]["description"], "first");
        assert!(once(&kept).is_none());
    }
}

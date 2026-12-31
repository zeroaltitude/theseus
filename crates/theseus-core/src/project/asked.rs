//! A task tool's call about something that is the owner's, as an act (issues 157, 169): asked first, in one place for each
//! way a tool can come (an edit, a new item, a step ticked), under the `plan` lock its caller took. [`is_act`] is that
//! question. None: the call is about what no list of his shows (a run's own steps, an agent's own, what this very turn
//! wrote down), and the tool's own code does it.
//!
//! It is Theseus's hand, never the owner's own: the act is done, and he is told (`acts::write`). In a turn his own message
//! began that is said where he speaks, in his direct messages by one message for the turn with Undo on it; else it is in
//! the list of what changed since he looked. All of it is one frame with the call's result.

use serde_json::{json, Value};
use theseus_protocol::modes::PlanState;
use theseus_protocol::plan::{MorePatch, PlanAct, PlanPatch, INBOX, INBOX_NAME};
use theseus_protocol::projects::ProjectEnd;
use theseus_protocol::stage::ToDo;
use theseus_protocol::tasks::{TaskEvidence, TaskKind, TaskOrigin, TaskRecord};

use super::acts::{self, Asked, Hand, World};
use super::doing::{Doing, Verdict};
use super::planned::{by_id, planned, planned_under, whose, Whose};
use super::stage::{Reads, Tree};
use crate::node::{Body, Origin};
use crate::places::PlaceClass;
use crate::task_graph::tools::{self, Done};
use crate::task_graph::{self as graph};
use crate::toolrun::TurnCtx;

/// The post that tells him, by its kind.
pub const KIND: &str = "plan_told";
/// What is answered to anyone else who says how such a task stands.
pub const ONLY_ITS_RUN: &str =
    "only the run of a task that is Theseus's says that it failed or what it needs: close it `done` or `abandoned`, or \
     tell the owner";
/// The most milestones a tool's project is made with, where the settings say no other; its schema says so.
const MILESTONES: usize = 32;
/// Who a model's act is by, as the owner reads it.
const THESEUS: &str = "Theseus";

/// **Whether a tool's change of `t` is an act**, which he is told of and can take back: `t` is his, by the question his lists
/// ask too (`planned::whose`). But for what this very turn wrote down for its own use, which never stood there when the
/// turn began: a turn that lists its work and ticks it off as it goes tells him nothing of that. What it leaves open stands
/// in his Inbox, and is his from then on.
pub fn is_act(tc: &TurnCtx<'_>, all: &[TaskRecord], t: &TaskRecord) -> bool {
    let known = crate::started::Known {
        store: tc.store,
        kernel: tc.kernel,
        bus: &tc.sink.bus,
    };
    let agents = |session: &str| crate::started::with_agents(known, session);
    planned(all, t)
        || (whose(t, &|id| by_id(all, id), &agents) == Whose::His
            && !noted_now(tc, graph::root_of(all, t)))
}

/// Whether a call of this turn wrote `t` down: a task's id is made from its call's (`task_graph::id_from`).
fn noted_now(tc: &TurnCtx<'_>, t: &TaskRecord) -> bool {
    if t.origin.session != tc.session_id {
        return false;
    }
    let Ok(nodes) = tc.store.transcript(tc.session_id) else {
        return false;
    };
    let made = |n: &crate::stub::Stub| match &n.node().body {
        Body::ToolCall {
            correlation_id: Some(c),
            ..
        } => t.id.starts_with(&graph::id_from(c)),
        _ => false,
    };
    nodes.iter().rev().any(|(_, n)| {
        n.kind == crate::stub::Kind::ToolCall && n.turn_id.as_deref() == Some(tc.turn_id) && made(n)
    })
}

/// `task.update`, `split` and `close` on a task of his.
pub fn of_edit(
    tc: &TurnCtx<'_>,
    name: &str,
    input: &Value,
    (call, lease_ms): (&str, u64),
) -> Result<Option<(Vec<PlanAct>, Asked)>, String> {
    let mut seen = Asked {
        renews: Some((tc.execution_id.into(), lease_ms)),
        ..Asked::default()
    };
    if name == graph::lease::CLAIM {
        return Ok(None);
    }
    let Some(named) = input.get("id").and_then(Value::as_str) else {
        return Ok(None);
    };
    let all = tools::nameable(tc)?;
    // One that names nothing is told so by the tool's own code. A task that is put somewhere, or opened again, is planned
    // from then on, whatever it was.
    let places = name == tools::UPDATE
        && [
            "parent", "reopen", "owner", "priority", "start", "notes", "links", "before", "after",
        ]
        .iter()
        .any(|f| input["patch"].get(f).is_some());
    let Some(t) = graph::resolve(&all, named)
        .ok()
        .filter(|t| is_act(tc, &all, t) || (places && t.session.is_none()))
    else {
        return Ok(None);
    };
    // What he answers first, on a card: he knows of it, by his own yes.
    if tools::waits_for_him(&all, t) && tools::authority_of(name, input).is_some() {
        return Ok(None);
    }
    let id = t.id.clone();
    // Its own run says how it stands, and the engine works that in when the run has ended.
    let its_run = super::drive::task_of(&all, tc.store, tc.session_id).as_ref() == Some(&id);
    if its_run {
        // Whatever version it read: its task is not changed while it works, but by itself.
        if let Some(said) = verdict(tc, name, input, call)? {
            seen.verdict = Some((id, said));
            return Ok(Some((vec![], seen)));
        }
    }
    let (version, acts) = match name {
        tools::UPDATE => {
            let i = tools::update_in(input)?;
            if i.patch.needs.is_some() {
                return Err(ONLY_ITS_RUN.into());
            }
            (i.version, acts_of(id, i.patch)?)
        }
        tools::SPLIT => {
            let i = tools::split_in(input)?;
            let add = |title: String| PlanAct::Add {
                to: id.clone(),
                title,
                objective: None,
                acceptance: vec![],
                due: None,
                milestone: false,
                waits_for: vec![],
                owner: None,
                budget_usd: None,
                more: MorePatch::default(),
            };
            seen.touches = Some(t.id.clone());
            (i.version, i.into.into_iter().map(add).collect())
        }
        _ => {
            let (version, act, evidence) = closed(tc, t, input, call)?;
            seen.evidence = evidence;
            (version, vec![act])
        }
    };
    tools::cas(tc, t, version).map_err(|e| {
        // Its record says that it is the owner's: whoever has it reads there that it is not theirs.
        let own = super::given::still_yours(tc.store, &all, t, tc.session_id);
        own.map_or(e.clone(), |own| format!("{e} {own}"))
    })?;
    Ok(Some((acts, seen)))
}

/// `task.update`'s patch of the task `id`, as acts.
fn acts_of(id: String, p: tools::Patch) -> Result<Vec<PlanAct>, String> {
    let mut acts = Vec::new();
    let owner = p.owner;
    let ids = vec![id.clone()];
    if p.reopen == Some(true) {
        acts.push(PlanAct::Reopen { ids: ids.clone() });
    }
    if let Some(to) = p.parent {
        let ids = ids.clone();
        acts.push(PlanAct::Move { ids, to });
    }
    // `pause` and `resume` are said where the other helps are, and are acts of their own.
    let help = match p.help.as_deref() {
        Some("pause") => {
            acts.push(PlanAct::Pause { ids: ids.clone() });
            None
        }
        Some("resume") => {
            acts.push(PlanAct::Resume { ids: ids.clone() });
            None
        }
        _ => p.help,
    };
    let patch = PlanPatch {
        title: p.title,
        objective: p.objective,
        acceptance: p.acceptance,
        due: p.due,
        waits_for: p.deps,
        more: MorePatch {
            priority: p.priority,
            start: p.start,
            notes: p.notes,
            links: (p.links).map(|l| l.into_iter().map(Into::into).collect()),
            help,
            remind: p.remind,
        },
    };
    if !patch.is_empty() {
        let id = id.clone();
        acts.push(PlanAct::Edit { id, patch });
    }
    if p.before.is_some() || p.after.is_some() {
        let (before, after) = (p.before, p.after);
        acts.push(PlanAct::Order { id, before, after });
    }
    // Last: whoever does it does it as it is by then.
    match owner.as_deref().map(|o| (ToDo::named(o), o)) {
        Some((Some(ToDo::Theseus), _)) => acts.push(PlanAct::Start {
            ids,
            budget_usd: None,
            say: None,
            without: None,
        }),
        Some((Some(_), _)) => acts.push(PlanAct::Mine { ids }),
        // A running task or a panel, by its name.
        Some((None, to)) => acts.push(PlanAct::Give {
            ids,
            to: to.to_string(),
        }),
        None => {}
    }
    Ok(acts)
}

fn to_do(s: &str) -> Result<ToDo, String> {
    ToDo::named(s)
        .ok_or_else(|| format!("`owner` is `owner` or `theseus`, for whose it is to do, not `{s}`"))
}

/// What the run of a task says of it with this call; none where the call is an edit like any other.
fn verdict(
    tc: &TurnCtx<'_>,
    name: &str,
    input: &Value,
    call: &str,
) -> Result<Option<Verdict>, String> {
    match name {
        tools::UPDATE => {
            let patch = tools::update_in(input)?.patch;
            if patch.needs.is_some() && patch.beside() {
                return Err("say `needs` in a call of its own. Nothing changed".into());
            }
            let needs = patch.needs.map(|n| n.trim().to_string());
            match needs.as_deref() {
                Some("") => Err("say in `needs` what is missing".into()),
                n => Ok(n.map(|n| Verdict::Needs(first_line(n)))),
            }
        }
        tools::CLOSE => {
            let i = tools::close_in(input)?;
            let shown = shown(tc, i.evidence, call);
            let why = || {
                let said: Vec<&str> = (shown.iter())
                    .map(|e| e.note.as_deref().unwrap_or(&e.identity))
                    .collect();
                match said.is_empty() {
                    true => "its run says that it does not hold".to_string(),
                    false => first_line(&said.join("; ")),
                }
            };
            Ok(match i.outcome {
                tools::Outcome::Done => {
                    let lines = means(tc, input)?;
                    let each: std::collections::BTreeSet<_> =
                        shown.iter().map(|e| (&e.identity, &e.note)).collect();
                    if each.len() < lines {
                        return Err(format!(
                            "what done means has {lines} lines: show each, a piece of evidence for a line"
                        ));
                    }
                    Some(Verdict::Done(shown))
                }
                tools::Outcome::Failed => Some(Verdict::Failed(why())),
                tools::Outcome::Abandoned => None,
            })
        }
        _ => Ok(None),
    }
}

/// How many lines say what done means of the task that `input` names; none is refused: a run says it before it says done.
fn means(tc: &TurnCtx<'_>, input: &Value) -> Result<usize, String> {
    let all = tools::nameable(tc)?;
    let t = graph::resolve(&all, input["id"].as_str().unwrap_or_default())?;
    match t.acceptance.len() {
        0 => Err(format!(
            "task {} does not say what done means: write that first (`task_update`, `acceptance`), then close it",
            t.id
        )),
        n => Ok(n),
    }
}

/// Enough of it for a line that he reads.
fn first_line(s: &str) -> String {
    let line = s.trim().split('\n').next().unwrap_or_default();
    crate::scrub::safe::head(line, 160).0.to_string()
}

/// What shows it, each piece as the tool was given it.
fn shown(tc: &TurnCtx<'_>, evidence: Vec<tools::EvidenceIn>, call: &str) -> Vec<TaskEvidence> {
    let holder =
        (tc.store.transcript(tc.session_id).ok()).and_then(|n| crate::task::holder_of(&n, call));
    (evidence.into_iter())
        .map(|e| TaskEvidence {
            node: e.node.or_else(|| holder.clone()),
            identity: e.identity.trim().to_string(),
            note: e.note,
            by: tc.session_id.into(),
            at_ms: theseus_protocol::now_unix_ms(),
        })
        .collect()
}

/// `task.close` of `t`: the act, at the version it names, and what shows it, each piece as it was given.
fn closed(
    tc: &TurnCtx<'_>,
    t: &TaskRecord,
    input: &Value,
    call: &str,
) -> Result<(u64, PlanAct, Vec<TaskEvidence>), String> {
    let id = t.id.clone();
    let i = tools::close_in(input)?;
    if i.outcome == tools::Outcome::Failed {
        return Err(ONLY_ITS_RUN.into());
    }
    let evidence = shown(tc, i.evidence, call);
    let done = i.outcome == tools::Outcome::Done;
    let act = match (t.kind, done) {
        (TaskKind::Project, _) => PlanAct::Close {
            id,
            how: if done {
                ProjectEnd::Done
            } else {
                ProjectEnd::Dropped
            },
            open: i.open,
            reason: None,
            seen: None,
        },
        (_, true) => PlanAct::Done {
            ids: vec![id],
            note: None,
        },
        (_, false) => PlanAct::Drop {
            ids: vec![id],
            with_parts: false,
        },
    };
    Ok((i.version, act, evidence))
}

/// A budget over what a task of Theseus's gets anyway is the owner's to say, in this turn's own words.
fn dearer(tc: &TurnCtx<'_>, budget_usd: Option<f64>) -> Result<(), String> {
    let most = theseus_kernel::micros_to_usd(super::drive::budget(tc.kernel));
    let Some(b) = budget_usd.filter(|b| *b > most) else {
        return Ok(());
    };
    let nodes = tc.store.session_nodes(tc.session_id).unwrap_or_default();
    let said = nodes.iter().any(|(_, n)| {
        let his = n.turn_id.as_deref() == Some(tc.turn_id) && n.origin == Origin::Operator;
        match &n.body {
            Body::UserMessage { text, .. } if his => {
                let to = theseus_kernel::usd_to_micros(b);
                crate::task_graph::budget::caps(text, to)
            }
            _ => false,
        }
    });
    match said {
        true => Ok(()),
        false => Err(format!(
            "a budget over ${most:.2} is the owner's to say, and this turn's message does not name ${b:.2} alone: leave it out, or ask"
        )),
    }
}

/// `task.create` without a brief: a project, a milestone, or an item under something of his or in the Inbox. One that a
/// conversation notes in no place is none: it is no change of what stood there.
pub fn of_create(
    tc: &TurnCtx<'_>,
    item: &tools::Item<'_>,
    title: &str,
    (objective, acceptance): (&str, &[String]),
) -> Result<Option<PlanAct>, String> {
    let all = tools::nameable(tc)?;
    let to = match item.parent.map(str::trim) {
        Some(p) if p == INBOX_NAME || p == INBOX => Some(INBOX.to_string()),
        Some(p) => Some(graph::resolve(&all, p)?.id.clone()),
        None => None,
    };
    // Whose it is to do is said of a task of the plan: with no place of its own it is in the Inbox.
    let owner = item.owner.map(to_do).transpose()?;
    dearer(tc, item.budget_usd)?;
    if owner.is_some() && item.kind != TaskKind::Item {
        return Err("a task is somebody's to do; a project and a milestone are not".into());
    }
    let is_said = owner.is_some() || !item.more.is_empty();
    let to = to.or_else(|| is_said.then(|| INBOX.to_string()));
    let here = match item.kind {
        TaskKind::Item => to.as_deref().is_some_and(|p| {
            planned_under(&all, p) || by_id(&all, p).is_some_and(|p| is_act(tc, &all, p))
        }),
        _ => true,
    };
    if !here {
        // Somebody's task goes where the plan is.
        return match (owner, item.due) {
            (None, None) if item.more.is_empty() => Ok(None),
            _ => Err("a task that is somebody's, or has a date, goes to `inbox`, a project or a task there: leave `parent` out".into()),
        };
    }
    let (title, objective) = (title.to_string(), Some(objective.to_string()));
    let (acceptance, due) = (acceptance.to_vec(), item.due.map(str::to_string));
    Ok(Some(match (item.kind, to) {
        (TaskKind::Project, None) if !item.deps.is_empty() => {
            return Err("a project waits for nothing: leave `deps` out".into())
        }
        (TaskKind::Project, None) => PlanAct::New {
            title,
            objective,
            acceptance,
            due,
            milestones: item.milestones.to_vec(),
        },
        (TaskKind::Project, Some(_)) => {
            return Err("a project has no parent: leave `parent` out".into())
        }
        (TaskKind::Milestone, None) => {
            return Err("a milestone goes under a project: give `parent` (the project's id)".into())
        }
        (kind, Some(to)) => PlanAct::Add {
            to,
            title,
            objective,
            acceptance,
            due,
            milestone: kind == TaskKind::Milestone,
            waits_for: item.deps.to_vec(),
            owner: item.owner.map(str::to_string),
            budget_usd: item.budget_usd,
            more: item.more.clone(),
        },
        (TaskKind::Item, None) => return Ok(None),
    }))
}

/// `plan_step` on a step that is his, but for its beginning.
pub fn of_step<'a>(
    tc: &TurnCtx<'a>,
    (all, t): (&[TaskRecord], &TaskRecord),
    state: PlanState,
    index: usize,
    call: &str,
) -> Result<Done<'a>, String> {
    let ids = vec![t.id.clone()];
    let act = match state {
        _ if tc.class == PlaceClass::Shared && planned(all, t) => None,
        PlanState::Done => Some(PlanAct::Done { ids, note: None }),
        PlanState::Skipped => Some(PlanAct::Drop {
            ids,
            with_parts: false,
        }),
        _ => None,
    };
    match act {
        Some(a) => {
            let shown = tools::shown_by_step(tc, state, index);
            let seen = Asked {
                evidence: vec![shown],
                ..Asked::default()
            };
            self::act(tc, &[a], &seen, call, None, None)
        }
        None => Err(format!(
            "Step {index} is of what the owner plans now: it is done or skipped, and has no state between."
        )),
    }
}

/// Whether `a` is about what hangs in his plan, or puts something there: what others read nothing of. The rest is about
/// what a conversation noted for itself, which it goes on with wherever it is, and he is told of it all the same.
fn in_the_plan(all: &[TaskRecord], a: &PlanAct) -> bool {
    let hangs = |id: &String| planned_under(all, id);
    match a {
        PlanAct::Edit { id, .. } | PlanAct::Add { to: id, .. } => hangs(id),
        PlanAct::Done { ids, .. } | PlanAct::Drop { ids, .. } => ids.iter().any(hangs),
        _ => true,
    }
}

/// Whose hand a tool call is: Theseus's, in this turn; and whether the owner's own message began it, in private, so that
/// he is there to be asked and told. What he says into it later changes nothing of that; another person's word does.
/// `planned`: it is about what hangs in his plan.
fn hand(tc: &TurnCtx<'_>, planned: bool, call: &str) -> Result<Hand, String> {
    let others = tc.others_turn();
    if planned && tc.class == PlaceClass::Shared {
        return Err(
            "Refused: what the owner plans is not spoken of or changed where others read.".into(),
        );
    }
    if planned && others {
        return Err(
            "Refused: this turn is another person's, and the plan is the owner's. Nothing changed."
                .into(),
        );
    }
    // What a turn begins with is all that came before its first answer: a task's report that waited for him stands before
    // the message he wrote.
    let opened = || {
        let nodes = tc.store.session_nodes(tc.session_id).unwrap_or_default();
        (nodes.iter().map(|(_, n)| n))
            .filter(|n| n.turn_id.as_deref() == Some(tc.turn_id))
            .take_while(|n| !matches!(n.origin, Origin::Agent | Origin::Tool))
            .take_while(|n| !matches!(n.body, Body::ToolCall { .. }))
            .any(|n| n.origin == Origin::Operator && matches!(n.body, Body::UserMessage { .. }))
    };
    // A call that waited and runs in a later turn is not of that turn's words; nor is it his wish alone where the turn has
    // read what others wrote.
    let nodes = tc.store.session_nodes(tc.session_id).unwrap_or_default();
    let here = |n: &crate::node::Node| n.turn_id.as_deref() == Some(tc.turn_id);
    let holder =
        (tc.store.transcript(tc.session_id).ok()).and_then(|n| crate::task::holder_of(&n, call));
    let asked_here = nodes
        .iter()
        .any(|(_, n)| here(n) && Some(&n.id) == holder.as_ref());
    let read = (nodes.iter()).any(|(_, n)| here(n) && crate::external::is_outside(n));
    Ok(Hand {
        engine: false,
        dm: false,
        outside: read || !asked_here,
        by: THESEUS.into(),
        his: false,
        turn: Some((tc.session_id.into(), tc.turn_id.into())),
        there: tc.class == PlaceClass::Private
            && !others
            && tc.task.is_none()
            && tc.sink.owner
            && tc.sink.agent.is_none()
            && opened(),
    })
}

/// How `t` stands, as a tool's act reads it. Whether it waits for his press is the engine's to say, and both are steps there
/// are.
fn stage_of(
    tc: &TurnCtx<'_>,
    all: &[TaskRecord],
    t: &TaskRecord,
    d: Option<&Doing>,
) -> theseus_protocol::stage::Stage {
    let paused = |session: &str| {
        let key = format!("{}{session}", crate::rpc::task_pause::KEY);
        tc.store.get_meta::<bool>(&key).ok().flatten() == Some(true)
    };
    let looks = super::look::all(tc.store).unwrap_or_default();
    let pending = |id: &str| super::remind::pending(tc.kernel, id);
    let r = Reads {
        now_ms: theseus_protocol::now_unix_ms(),
        auto: true,
        exec: &|id| tc.kernel.execution(id).ok().flatten(),
        held: &paused,
        name: &|_| String::new(),
        doing: &|_| None,
        start: &|id| super::more::start_of(tc.store, id),
        pot: &|p| super::takes::pot(tc.store, p),
        has_yes: &|t, place| super::kept::has_yes(tc.store, t, place).unwrap_or(false),
        help: &|id| super::look::helping(tc.store, &looks, &pending, id),
        given: &|id| super::given::with(tc.places.cfg, tc.store, tc.kernel, id),
    };
    r.why(&Tree::of(all), t, d).stage()
}

/// The running task or panel that `name` says, for a task he gives to it.
fn taker(tc: &TurnCtx<'_>, name: &str) -> Result<theseus_protocol::plan_more::Given, String> {
    let known = crate::started::Known {
        store: tc.store,
        kernel: tc.kernel,
        bus: &tc.sink.bus,
    };
    let look = super::given::Look {
        store: tc.store,
        kernel: tc.kernel,
        outbox: tc.outbox,
        places: tc.places,
        agents: &|s| crate::started::of_a_program(known, s),
    };
    // Any word that is neither of the two is taken for a name.
    look.taker(name).map_err(|e| {
        format!("{e} (`owner` is `owner`, `theseus`, or a running task or panel by its name.)")
    })
}

/// The acts, or what a run says of its own task, on the records as they are; and, for the latter, what the run is told.
fn written(
    w: &World<'_>,
    all: Vec<TaskRecord>,
    (acts, seen): (&[PlanAct], &Asked),
    hand: &Hand,
) -> Result<acts::Written, String> {
    let said = |n: acts::No| n.words().to_string();
    let Some((task, verdict)) = &seen.verdict else {
        return acts::write(w, all, acts, hand, seen).map_err(said);
    };
    let how = acts::Settled::Said(verdict.clone());
    let mut out = acts::settle(w, all, (task, &how, 0), hand).map_err(said)?;
    out.said =
        "Kept: the task is closed by it once this run has ended. Give your report now.".into();
    Ok(out)
}

/// `acts` done, in the frame that settles the call `call`; the owner is told in the same frame. `review`: the weekly review
/// a new project is made with, which he said yes to; then the wake that spends and the project it serves are one frame,
/// before the call's own.
pub fn act<'a>(
    tc: &TurnCtx<'a>,
    acts: &[PlanAct],
    seen: &Asked,
    call: &str,
    ext: Option<super::Ext<'_>>,
    review: Option<&str>,
) -> Result<Done<'a>, String> {
    let fail = |e: anyhow::Error| format!("{e:#}");
    let when = |s: &str| super::create::due_of(tc.kernel, s, "its date");
    let alive = |e: &str| {
        let e = tc.kernel.execution(e).ok().flatten();
        e.is_some_and(|e| !e.state.is_terminal())
    };
    let reached = |post: &str| reached(tc.kernel, post);
    let stage =
        |all: &[TaskRecord], t: &TaskRecord, d: Option<&Doing>| Some(stage_of(tc, all, t, d));
    let pending = |id: &str| super::remind::pending(tc.kernel, id);
    let w = World {
        store: tc.store,
        pending: &pending,
        stage: &stage,
        reached: &reached,
        now_ms: theseus_protocol::now_unix_ms(),
        when: &when,
        alive: &alive,
        budget_micros: super::drive::budget(tc.kernel),
        look_micros: super::look::budget(tc.kernel),
        auto: tc.places.cfg.tasks.auto(),
        taker: &|name| taker(tc, name),
        max_milestones: ext.map_or(MILESTONES, |(_, c)| c.max_milestones),
        apart: crate::rsi::backlog::container(tc.store),
        key: call.to_string(),
        origin: seen.origin.clone().unwrap_or_else(|| TaskOrigin {
            session: tc.session_id.into(),
            principal: graph::principal_of(tc.kernel, tc.execution_id),
            by_model: true,
            ..Default::default()
        }),
    };
    let all = tools::nameable(tc)?;
    let hand = hand(
        tc,
        seen.verdict.is_some() || acts.iter().any(|a| in_the_plan(&all, a)),
        call,
    )?;
    let mut out = written(&w, all, (acts, seen), &hand)?;
    let mut done = Done::default();
    // What he answered in words is said in the message that asked, and in no second one.
    if let Some(c) = &out.retold.clone().filter(|c| c.post.is_some()) {
        let (post, more) = retell(tc.outbox, c, undo_body(c)).map_err(fail)?;
        out.retold_by(&post.correlation_id);
        done.records.extend(more);
        done.posts.push(post);
    }
    let mut how = "";
    if let Some(told) = out.told() {
        let nothing = told.lines.is_empty();
        if !nothing {
            how = match (hand.there, tc.class) {
                (true, _) => " Say it in your answer, in a line: one Undo takes back all that this turn changed.",
                (false, PlaceClass::Private) => " The owner finds it under \"changed since you looked\", with Undo.",
                // What he is told is his own: nothing of it is said where others read.
                (false, PlaceClass::Shared) => "",
            };
        }
        let here = tc.outbox.target(tc.session_id);
        let dm = hand.there && here.is_some_and(|t| t.starts_with("discord:dm:"));
        if dm && (!nothing || out.told_before) {
            // One message for the turn: a later act of it writes the first again, also when nothing is left to say.
            let body = match nothing {
                false => undo_body(told),
                true => told_body(told, "Nothing of it is changed any more."),
            };
            let (post, more) =
                (tc.outbox.stage_to_operator(Some(tc.session_id), body)).map_err(fail)?;
            out.told_by(&post.correlation_id);
            done.records.extend(more);
            done.posts.push(post);
        }
    }
    let (records, changes) =
        (out.frame(&tc.rec(), tc.session_id, &hand_of(tc, seen))).map_err(fail)?;
    let tasks: Vec<&str> = out.changed.iter().map(|(_, t, _)| t.id.as_str()).collect();
    done.meta = json!({"plan": {"undo": out.undo, "tasks": tasks}});
    done.records.extend(records);
    done.changes = changes;
    // By id and version, so that the next call can name what this one made or changed.
    let many = 1 + tools::MAX_SPLIT;
    let split = out.changed.iter().any(|(verb, _, _)| *verb == "split");
    let mut ids: Vec<String> = (out.changed.iter().take(many))
        .map(|(verb, t, _)| match split && *verb == "created" {
            true => format!("{} v{} \u{201c}{}\u{201d}", t.id, t.version, t.title),
            false => format!("{} v{}", t.id, t.version),
        })
        .collect();
    ids.extend((out.changed.len() > many).then(|| format!("{} more", out.changed.len() - many)));
    done.text = match ids.is_empty() {
        true => format!("{}{how}", out.said),
        false => format!("{}{how} [{}]", out.said, ids.join(", ")),
    };
    if let Some(PlanAct::Add { owner: Some(o), .. }) = acts.first() {
        done.text.push_str(match ToDo::named(o) {
            Some(ToDo::Theseus) => " A run of its own does it once it may start, and they are told what came of it: set no wake for it.",
            _ => " With a date, they are reminded of it then: set no wake for it.",
        });
    }
    let review = (review.filter(|r| super::review::asked(r))).zip(ext);
    if let (Some(review), Some((_, p, _))) = (review, out.changed.first()) {
        with_review(tc, p, review, (&hand, &mut done))?;
    }
    Ok(done)
}

/// Whose hand a change's row names: Theseus's, and the owner's message where his own words made it (issue 176).
fn hand_of(tc: &TurnCtx<'_>, seen: &Asked) -> Value {
    let mut who = json!({"by": THESEUS, "session": tc.session_id});
    if let Some(his) = &seen.his_message {
        who["words"] = json!({"said": his.said, "kind": his.kind.as_str()});
    }
    who
}

/// The weekly review a new project is made with, in one frame with it: where he asks for it.
fn with_review(
    tc: &TurnCtx<'_>,
    p: &TaskRecord,
    (schedule, (book, cfg)): (&str, super::Ext<'_>),
    (hand, done): (&Hand, &mut Done<'_>),
) -> Result<(), String> {
    // It costs nothing and is posted to him alone: a task he had begun in private may make it too.
    let his_task = tc.task.is_some() && tc.class == PlaceClass::Private && !tc.others_turn();
    if !hand.there && !his_task {
        return Err("a weekly review is posted to the owner every week: it is added where he asks for it, in a turn of his. \
                    Leave `review` out"
            .into());
    }
    let new = super::review::request(cfg, (&p.id, &p.title), schedule);
    let frame = std::mem::take(&mut done.records);
    let by = format!("model:{}", tc.session_id);
    let spec = super::review::with_project((tc.kernel, tc.store, book), &new, &by, p, frame)?;
    done.text.push_str(&format!(
        " Its weekly review is routine {} ({}).",
        crate::routine::short(&spec.session_id),
        spec.schedule
    ));
    Ok(())
}

/// The message that says what was changed, with its Undo.
pub fn undo_body(c: &theseus_protocol::plan::PlanChange) -> Value {
    // The one question about the new ones of it stands under it (issue 167).
    let tasks = c.lines.iter().map(|l| l.ids.len()).sum();
    let text = match theseus_protocol::help::asked(&c.asks, tasks) {
        Some(q) => format!("{} {q}", c.said()),
        None => c.said(),
    };
    let open = c.asks.iter().any(theseus_protocol::help::PlanAsk::open);
    // The titles stand again in the menus under it.
    let mut asks = c.asks.clone();
    for a in &mut asks {
        a.title = crate::scrub::leave_unmaskable_out(&a.title);
    }
    checked(
        json!({"kind": KIND, "text": text, "undo": c.id, "back": c.undo(), "asks": asks,
               crate::outbox::ANNOUNCE_KEY: false,
               crate::outbox::BESIDE_KEY: c.session.as_ref().filter(|_| !open)}),
    )
}

/// `body` with its text as it may be shown: the whole of it, as rendered, is checked for a value too short for any mask, so
/// that no title, excerpt or later step of the wording is passed by.
fn checked(mut body: Value) -> Value {
    if let Some(text) = body["text"].as_str() {
        body["text"] = crate::scrub::leave_unmaskable_out(text).into();
    }
    body
}

/// The message about `c` written over with `body`.
pub fn retell(
    outbox: &crate::outbox::Outbox,
    c: &theseus_protocol::plan::PlanChange,
    body: Value,
) -> anyhow::Result<(theseus_kernel::Action, Vec<theseus_store::NewRecord>)> {
    let from = c.session.as_deref();
    outbox.stage_to_operator(own_place(outbox, from), body)
}

/// `session`, where what it posts is his alone: his direct messages, or a conversation that posts nowhere. What he is told of
/// his tasks is never a record of a conversation that others read, whoever's words began it.
pub fn own_place<'s>(outbox: &crate::outbox::Outbox, session: Option<&'s str>) -> Option<&'s str> {
    session.filter(|s| {
        outbox
            .target(s)
            .is_none_or(|t| t.starts_with("discord:dm:"))
    })
}

/// The turn's message with nothing in it to take back: `said`, and no button.
pub fn told_body(c: &theseus_protocol::plan::PlanChange, said: &str) -> Value {
    checked(
        json!({"kind": KIND, "text": said, "undo": c.id, crate::outbox::ANNOUNCE_KEY: false,
               crate::outbox::BESIDE_KEY: c.session}),
    )
}

/// Whether the message `post` still says what is so: one that waited while the change was taken back, or was told again in
/// a later one, is not delivered; what follows it says it.
pub fn stands(core: &crate::Core, post: &str, body: &Value) -> bool {
    let Some(id) = body["undo"].as_str() else {
        return true;
    };
    let all = super::kept::changes(&core.store, &|p| reached(&core.kernel, p));
    let it = all
        .ok()
        .and_then(|all| all.into_iter().find(|c| c.id == id));
    it.is_none_or(|c| match c.undone {
        // What says that it is taken back has no press.
        true => !body["back"].is_string(),
        false => c.post.as_deref() == Some(post),
    })
}

/// Whether the message `post` is with him: sent, and not one that waits or could not be delivered.
pub fn reached(kernel: &theseus_kernel::Kernel, post: &str) -> bool {
    let a = kernel.outbox_action(post).ok().flatten();
    a.is_some_and(|a| a.state == theseus_kernel::ActionState::Succeeded)
}

#[cfg(test)]
mod beside_tests {
    use theseus_protocol::help::PlanAsk;
    use theseus_protocol::plan::PlanChange;

    use super::{told_body, undo_body};

    /// What was changed goes beside the conversation it was changed in, unless it asks him something.
    #[test]
    fn a_change_that_asks_nothing_goes_beside_the_conversation() {
        let mut c = PlanChange {
            session: Some("ses_quay".into()),
            ..Default::default()
        };
        let beside = |b: serde_json::Value| b["beside"] == "ses_quay";
        assert!(beside(undo_body(&c)));
        assert!(beside(told_body(&c, "Taken back.")));
        c.asks.push(PlanAsk {
            task: "tsk_reef".into(),
            seen: String::new(),
            title: "Chart the reef".into(),
            choices: vec![],
            answered: None,
        });
        assert!(!beside(undo_body(&c)));
        c.asks[0].answered = Some("keep it".into());
        assert!(beside(undo_body(&c)));
        c.session = None;
        assert!(
            undo_body(&c)["beside"].is_null(),
            "nobody could take a reply"
        );
    }
}

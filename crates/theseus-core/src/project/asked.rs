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
use theseus_protocol::plan::{PlanAct, PlanPatch, INBOX, INBOX_NAME};
use theseus_protocol::projects::ProjectEnd;
use theseus_protocol::tasks::{TaskEvidence, TaskKind, TaskOrigin, TaskRecord};

use super::acts::{self, Asked, Hand, World};
use super::planned::{by_id, planned, planned_under, whose, Whose};
use crate::node::{Body, Origin};
use crate::places::PlaceClass;
use crate::task_graph::tools::{self, Done};
use crate::task_graph::{self as graph};
use crate::toolrun::TurnCtx;

/// The post that tells him, by its kind.
pub const KIND: &str = "plan_told";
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
        && (input.pointer("/patch/parent").is_some() || input.pointer("/patch/reopen").is_some());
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
    let (version, acts) = match name {
        tools::UPDATE => {
            let i = tools::update_in(input)?;
            if i.patch.owner.is_some() {
                return Err(format!(
                    "whose task {id} is, is the owner's to say: leave `owner` out"
                ));
            }
            let mut acts = Vec::new();
            if i.patch.reopen == Some(true) {
                acts.push(PlanAct::Reopen {
                    ids: vec![id.clone()],
                });
            }
            if let Some(to) = i.patch.parent {
                acts.push(PlanAct::Move {
                    ids: vec![id.clone()],
                    to,
                });
            }
            let patch = PlanPatch {
                title: i.patch.title,
                objective: i.patch.objective,
                acceptance: i.patch.acceptance,
                due: i.patch.due,
                waits_for: i.patch.deps,
            };
            if !patch.is_empty() {
                acts.push(PlanAct::Edit { id, patch });
            }
            (i.version, acts)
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
    tools::cas(tc, t, version)?;
    Ok(Some((acts, seen)))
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
    let holder =
        (tc.store.transcript(tc.session_id).ok()).and_then(|n| crate::task::holder_of(&n, call));
    let evidence = (i.evidence.into_iter())
        .map(|e| TaskEvidence {
            node: e.node.or_else(|| holder.clone()),
            identity: e.identity.trim().to_string(),
            note: e.note,
            by: tc.session_id.into(),
            at_ms: theseus_protocol::now_unix_ms(),
        })
        .collect();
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
    let here = match item.kind {
        TaskKind::Item => to.as_deref().is_some_and(|p| {
            planned_under(&all, p) || by_id(&all, p).is_some_and(|p| is_act(tc, &all, p))
        }),
        _ => true,
    };
    if !here {
        return Ok(None);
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
fn hand(tc: &TurnCtx<'_>, planned: bool) -> Result<Hand, String> {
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
    let opened = || {
        let nodes = tc.store.session_nodes(tc.session_id).ok()?;
        let opening = nodes.into_iter().map(|(_, n)| n).find(|n| {
            n.turn_id.as_deref() == Some(tc.turn_id) && matches!(n.body, Body::UserMessage { .. })
        })?;
        Some(
            opening.origin == Origin::Operator
                && !crate::content::harness_own(opening.origin, opening.author.as_deref()),
        )
    };
    Ok(Hand {
        by: THESEUS.into(),
        his: false,
        turn: Some((tc.session_id.into(), tc.turn_id.into())),
        there: tc.class == PlaceClass::Private
            && !others
            && tc.task.is_none()
            && tc.sink.owner
            && tc.sink.agent.is_none()
            && opened() == Some(true),
    })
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
    let w = World {
        store: tc.store,
        reached: &reached,
        now_ms: theseus_protocol::now_unix_ms(),
        when: &when,
        alive: &alive,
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
    let hand = hand(tc, acts.iter().any(|a| in_the_plan(&all, a)))?;
    let mut out = acts::write(&w, all, acts, &hand, seen).map_err(|n| n.words().to_string())?;
    let mut done = Done::default();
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
                false => json!({"kind": KIND, "text": told.said(), "undo": told.id,
                                "back": told.undo(), crate::outbox::ANNOUNCE_KEY: false}),
                true => told_body(told, "Nothing of it is changed any more."),
            };
            let (post, more) =
                (tc.outbox.stage_to_operator(Some(tc.session_id), body)).map_err(fail)?;
            out.told_by(&post.correlation_id);
            done.records.extend(more);
            done.posts.push(post);
        }
    }
    let who = json!({"by": THESEUS, "session": tc.session_id});
    let (records, changes) = out.frame(&tc.rec(), tc.session_id, &who).map_err(fail)?;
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
    let made = out.changed.first().map(|(_, t, _)| t);
    let review = (review.filter(|r| super::review::asked(r))).zip(ext);
    if let (Some((schedule, (book, cfg))), Some(p)) = (review, made) {
        let new = super::review::request(cfg, (&p.id, &p.title), schedule, None);
        let frame = std::mem::take(&mut done.records);
        let by = format!("model:{}", tc.session_id);
        let spec = super::review::with_project((tc.kernel, tc.store, book), &new, &by, p, frame)?;
        done.text.push_str(&format!(
            " Its weekly review is routine {} ({}).",
            crate::routine::short(&spec.session_id),
            spec.schedule
        ));
    }
    Ok(done)
}

/// The turn's message with nothing in it to take back: `said`, and no button.
pub fn told_body(c: &theseus_protocol::plan::PlanChange, said: &str) -> Value {
    json!({"kind": KIND, "text": said, "undo": c.id, crate::outbox::ANNOUNCE_KEY: false})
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

//! A task given to a named running task or panel (GitHub issue 157): "who does it: the owner, Theseus, or a named task or
//! panel". The act (`acts/beside.rs`) keeps who has it beside the record (`PlanMore::given`), so its undo is every act's; the
//! record itself says that it is the owner's, and so it is again as soon as nobody has it.
//!
//! - **It hears of it** in its inbox (`task_message.rs`), read at its next step: the owner gave it, the task's words inside the
//!   fence for outside text, and how it is closed or handed back. It changes no budget, no tool and nothing that needs his
//!   yes. The labels of the conversations those words came from go into its session with it.
//! - **Of a panel, one hears of it**: the first role at work that checks nobody; when that one has ended and the panel goes on,
//!   the next. So no two do it.
//! - **It ends without closing it**: the task is his again, and one line tells him ([`Core::plan_came_back`]).
//! - **Whoever closes it or hands it back itself is told nothing of that**: its own act takes it off the record
//!   ([`Heard::knows`]). One that gets it again, by an Undo too, is told again.
//! - **One record** says who was told (META `plan.given`), written in the frame of the message: a stop at any point leaves one
//!   that goes on, and nobody is told twice.
//! - **Only a run of his own conversations, in places that are his alone** ([`takers`]): what a task says is not read where
//!   others read.

use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_kernel::{Execution, Kernel};
use theseus_protocol::plan_more::Given;
use theseus_protocol::stage::ToDo;
use theseus_protocol::tasks::TaskRecord;
use theseus_store::NewRecord;

use super::kept::meta;
use super::more::{self, Beside};
use crate::places::{PlaceClass, Places};
use crate::rpc::Core;
use crate::session::SessionRecord;
use crate::store::Store;
use crate::task_graph as graph;
use crate::task_message::{self, Sent};
use crate::task_panel::{self, Panel};

const KEY: &str = "plan.given";
/// The fewest letters an id's end is known by.
const SHORT: usize = 4;
/// How many names a refusal lists.
const NAMED: usize = 8;

/// The tools it closes a task with, or hands it back.
const NEEDS: [&str; 2] = [graph::tools::CLOSE, graph::tools::UPDATE];

/// Who was told of a task, by the task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Told {
    given: Given,
    /// The sessions that heard of it, the last one last.
    readers: Vec<String>,
    /// The mark of what the last of them was told ([`mark`]): where that is another now, it is told again.
    #[serde(default)]
    mark: String,
}

type All = BTreeMap<String, Told>;

fn all(store: &Store) -> Result<All> {
    Ok(store.get_meta(KEY)?.unwrap_or_default())
}

/// Who was told, for an act that changes it: its frame writes what is left.
pub(super) struct Heard(All, bool);

impl Heard {
    pub(super) fn read(store: &Store) -> Result<Self> {
        Ok(Self(all(store)?, false))
    }

    /// The act on `task` is that of the run in `session`: where that has it, it needs no word of it.
    pub(super) fn knows(&mut self, task: &str, session: &str) {
        let has = |t: &Told| t.readers.last().is_some_and(|s| s == session);
        if self.0.get(task).is_some_and(has) {
            self.0.remove(task);
            self.1 = true;
        }
    }

    /// The act on `task`, whose words are these now, is that of the run in `session`: it knows what it made of it.
    pub(super) fn wrote(&mut self, task: &str, session: &str, mark: String) {
        let told = self.0.get_mut(task);
        let own = |t: &&mut Told| t.readers.last().is_some_and(|s| s == session);
        if let Some(t) = told.filter(own).filter(|t| t.mark != mark) {
            t.mark = mark;
            self.1 = true;
        }
    }

    pub(super) fn record(&self) -> Result<Option<NewRecord>> {
        self.1.then(|| meta(KEY, &self.0)).transpose()
    }
}

/// Whether the run in `session` is the one `g` is with, or a role of that panel.
pub(super) fn is_with(store: &Store, g: &Given, session: &str) -> bool {
    match g.panel {
        false => g.to == session,
        true => task_panel::membership(store, session).is_some_and(|(p, _)| p.id == g.to),
    }
}

/// Whether a run may close a task and hand it back: a helper of a fan-out may not, nor may one whose own list of tools, or
/// whose profile's, lacks these; so none is given to it.
fn may_close(cfg: &crate::Config, store: &Store, e: &Execution) -> bool {
    let rec = store.get_session::<SessionRecord>(&e.session_id);
    let on = rec.ok().flatten().and_then(|r| r.last_target);
    let on = on.as_ref().map(|t| t.profile.as_str());
    let list = crate::tool_allow::persisted(cfg, store, &e.session_id, on, true);
    e.helper_of().is_none() && list.is_none_or(|l| NEEDS.iter().all(|n| l.has(n)))
}

/// Why nobody else works on `task`: he gave it to one that goes on, and `session` is not that one, nor of that panel.
pub fn kept_for(
    cfg: &crate::Config,
    (store, kernel): (&Store, &Kernel),
    task: &str,
    session: &str,
) -> Option<String> {
    let g = more::get(store, task).ok()?.given?;
    let goes_on = at(cfg, store, kernel, &g, &[]) != At::Over;
    (goes_on && !is_with(store, &g, session)).then(|| {
        format!(
            "task {task} is with {}, which the owner has given it to: that one does it",
            g.said()
        )
    })
}

/// Whether there is anything to look at.
pub fn any(store: &Store, beside: &Beside) -> Result<bool> {
    Ok(beside.given_any() || !all(store)?.is_empty())
}

/// Who may read a task that is given to them now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum At {
    /// Nobody any more: it has ended.
    Over,
    /// Nobody for now: the panel goes on, and its next role is not at work yet.
    Between,
    Reads(String),
}

fn live(kernel: &Kernel, session: &str) -> Option<Execution> {
    let tail = session.split_once('_').map_or(session, |(_, t)| t);
    let e = kernel.execution(&format!("exe_{tail}")).ok().flatten()?;
    (!e.state.is_terminal()).then_some(e)
}

/// The sessions of the roles of `p` that are at work, check nobody and can close a task, in the order the panel runs them.
fn at_work(cfg: &crate::Config, store: &Store, kernel: &Kernel, p: &Panel) -> Vec<String> {
    let checks = |name: &str| {
        let r = p.roles.iter().find(|r| r.name == name);
        r.is_some_and(|r| r.check_of.is_some())
    };
    (p.waves.iter().flatten())
        .filter(|name| !checks(name))
        .filter_map(|name| p.current_session(name))
        .filter(|s| live(kernel, s).is_some_and(|e| may_close(cfg, store, &e)))
        .collect()
}

/// Who has `g` now; `told`: those who heard of it already.
fn at(cfg: &crate::Config, store: &Store, kernel: &Kernel, g: &Given, told: &[String]) -> At {
    if !g.panel {
        return match live(kernel, &g.to) {
            Some(_) => At::Reads(g.to.clone()),
            None => At::Over,
        };
    }
    let Some(p) = task_panel::read(store, &g.to).filter(|p| p.ended.is_none()) else {
        return At::Over;
    };
    let now = at_work(cfg, store, kernel, &p);
    let has = now.iter().find(|s| told.contains(s));
    match has.or(now.first()) {
        Some(s) => At::Reads(s.clone()),
        None if task_panel::goes_on(kernel, &p) => At::Between,
        None => At::Over,
    }
}

/// Who has `task`, as its line says it; none where nobody has it (any more).
pub fn with(cfg: &crate::Config, store: &Store, kernel: &Kernel, task: &str) -> Option<String> {
    let g = more::get(store, task).ok()?.given?;
    (at(cfg, store, kernel, &g, &[]) != At::Over).then(|| g.said())
}

/// What is read to know who a task can be given to.
pub struct Look<'a> {
    pub store: &'a Store,
    pub kernel: &'a Kernel,
    pub outbox: &'a crate::outbox::Outbox,
    pub places: Places<'a>,
    /// Whether another program started the run in a session.
    pub agents: &'a dyn Fn(&str) -> bool,
}

impl Look<'_> {
    /// Whether what the run in `session` reads may be read by others: it, or a conversation above it, speaks in a place that is
    /// not his alone, or that cannot be told.
    fn others_read(&self, session: &str) -> bool {
        let mut at = session.to_string();
        for _ in 0..32 {
            let speaks = (self.outbox.speaks_at(&at)).and_then(|now| match now {
                Some(_) => Ok(now),
                None => self.outbox.retired_place(&at),
            });
            let (Ok(speaks), Ok(rec)) = (speaks, self.store.get_session::<SessionRecord>(&at))
            else {
                return true;
            };
            let task = rec.and_then(|r| r.task);
            let reports = task.as_ref().and_then(|t| t.target.clone());
            let class = |t: &String| self.places.rule.class(self.places.cfg, Some(t));
            let shared = |t: &String| class(t) != PlaceClass::Private;
            if speaks.iter().chain(&reports).any(shared) {
                return true;
            }
            match task {
                Some(t) => at = t.parent_session,
                None => return false,
            }
        }
        true
    }

    /// The running tasks and panels a task of his can be given to, the newest first.
    pub fn takers(&self) -> Result<Vec<Given>> {
        let tasks = graph::all(self.store)?;
        let apart = crate::rsi::backlog::container(self.store);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for e in self.kernel.tasks(None)?.into_iter().rev() {
            let session = &e.session_id;
            // A look, too, has no tool to close it with.
            if e.state.is_terminal() || !may_close(self.places.cfg, self.store, &e) {
                continue;
            }
            let Some(rec) = self.store.get_session::<SessionRecord>(session)? else {
                continue;
            };
            let run = (tasks.iter()).find(|t| t.session.as_deref() == Some(session));
            let own = run.is_some_and(|t| Some(&graph::root_of(&tasks, t).id) == apart.as_ref());
            let checks = rec.task.as_ref().is_none_or(|t| t.check.is_some());
            if own || checks || (self.agents)(session) || self.others_read(session) {
                continue;
            }
            let panel = task_panel::membership(self.store, session).map(|(p, _)| p);
            let g = match panel {
                Some(p) if p.ended.is_none() => Given {
                    to: p.id,
                    name: p.title,
                    panel: true,
                    at_ms: 0,
                },
                // It ends with its panel, which takes nothing more.
                Some(_) => continue,
                None => Given {
                    to: session.clone(),
                    name: rec.title.unwrap_or_else(|| "a task".into()),
                    panel: false,
                    at_ms: 0,
                },
            };
            if seen.insert(g.to.clone()) {
                out.push(g);
            }
        }
        Ok(out)
    }

    /// The one that `name` says, by its id, the end of it, or its title; or what there is.
    pub fn taker(&self, name: &str) -> Result<Given, String> {
        let there = self
            .takers()
            .map_err(|e| format!("what is running could not be read: {e:#}"))?;
        named(&there, name).cloned()
    }
}

fn named<'g>(there: &'g [Given], name: &str) -> Result<&'g Given, String> {
    let want = name.trim().trim_start_matches('\u{2026}');
    let by = |is: &dyn Fn(&Given) -> bool| there.iter().filter(|g| is(g)).collect::<Vec<_>>();
    let tail = |g: &Given| {
        want.len() >= SHORT && (g.to.ends_with(want) || crate::task::short(&g.to) == want)
    };
    let found = [
        by(&|g| g.to == want),
        by(&|g| g.name.trim().eq_ignore_ascii_case(want)),
        by(&tail),
    ];
    let found = found
        .into_iter()
        .find(|f| !f.is_empty())
        .unwrap_or_default();
    match &found[..] {
        [one] => Ok(one),
        [] if there.is_empty() => Err(
            "No task and no panel is running that a task can be given to. Nothing changed.".into(),
        ),
        [] => {
            let head = crate::scrub::safe::head(want, 80).0;
            Err(format!(
                "No running task or panel is called \u{201c}{head}\u{201d}. Running now: {}. Nothing changed.",
                listed(there)
            ))
        }
        many => Err(format!(
            "More than one is called that: {}. Say its id. Nothing changed.",
            many.iter()
                .map(|g| format!("{} ({})", g.said(), crate::task::short(&g.to)))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn listed(there: &[Given]) -> String {
    let mut out: Vec<String> = there.iter().take(NAMED).map(Given::said).collect();
    if there.len() > NAMED {
        out.push(format!("and {} more", there.len() - NAMED));
    }
    out.join(", ")
}

/// What is still open under `t`, and what it waits for that is still open.
pub(super) fn open_of<'t>(
    tasks: &'t [TaskRecord],
    t: &TaskRecord,
) -> (Vec<&'t TaskRecord>, Vec<&'t TaskRecord>) {
    let open = |x: &&TaskRecord| !x.state.is_closed();
    let parts = graph::children(tasks, &t.id).into_iter();
    let waits = (t.deps.iter()).filter_map(|d| tasks.iter().find(|x| x.id == *d));
    (
        parts.filter(|x| x.session.is_none()).filter(open).collect(),
        waits.filter(open).collect(),
    )
}

/// The same, as the run in `session` is told of it: what it put under the task itself it knows.
fn others_of<'t>(
    tasks: &'t [TaskRecord],
    t: &TaskRecord,
    session: &str,
) -> (Vec<&'t TaskRecord>, Vec<&'t TaskRecord>) {
    let (mut parts, waits) = open_of(tasks, t);
    parts.retain(|x| x.origin.session != session);
    (parts, waits)
}

/// The mark of all that the run in `session` is told of `t`.
pub(super) fn mark(
    t: &TaskRecord,
    more: &theseus_protocol::plan::PlanMore,
    tasks: &[TaskRecord],
    session: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let words = told_words(t, more, &others_of(tasks, t, session), None);
    hex::encode(Sha256::digest(words.as_bytes()))
}

/// What the run in `session` is told where its call on `t` named an old version, though `t` is still its to do: that its record
/// says that it is the owner's is no word against that. None for any other.
pub fn still_yours(
    store: &Store,
    tasks: &[TaskRecord],
    t: &TaskRecord,
    session: &str,
) -> Option<&'static str> {
    let m = more::get(store, &t.id).ok()?;
    is_with(store, m.given.as_ref()?, session).then_some(())?;
    let told = all(store).ok()?.remove(&t.id)?;
    let reader = told.readers.last()?;
    Some(match told.mark == mark(t, &m, tasks, reader) {
        true => "The owner has given it to you, and it is still yours to do: name that version.",
        false => {
            "The owner has given it to you, and it is still yours to do, but it was changed since you were told of it. How it is \
             now comes to you as a message at your next step: read that before you go on."
        }
    })
}

/// The task's own words, as the run that gets it is told them: with its parts, but for those that this one put there, and what
/// it waits for. Without a clock (`now_ms`), only what makes it another telling: no version.
fn told_words(
    t: &TaskRecord,
    more: &theseus_protocol::plan::PlanMore,
    (parts, waits): &(Vec<&TaskRecord>, Vec<&TaskRecord>),
    now_ms: Option<u64>,
) -> String {
    let mut out = format!("# {}\n", t.title);
    if !t.objective.trim().is_empty() && t.objective.trim() != t.title.trim() {
        out.push_str(&format!("\nWhat it is for: {}\n", t.objective.trim()));
    }
    if !t.acceptance.is_empty() {
        out.push_str("\nWhat done means:\n");
        for a in &t.acceptance {
            out.push_str(&format!("- {a}\n"));
        }
    }
    for (what, ms) in [("Not before", more.start_at_ms), ("Its date", t.due_at_ms)] {
        if let Some(ms) = ms {
            let at = super::stage::at(ms, now_ms.unwrap_or(0));
            out.push_str(&format!("\n{what}: {at}\n"));
        }
    }
    if let Some(n) = &more.notes {
        out.push_str(&format!("\nThe notes on it:\n{n}\n"));
    }
    if !more.links.is_empty() {
        out.push_str("\nIts links:\n");
        for l in &more.links {
            let title = l.title.as_ref().map_or(String::new(), |t| format!("{t}: "));
            out.push_str(&format!("- {title}{}\n", l.url));
        }
    }
    for (what, which) in [("Its parts that are open", parts), ("It waits for", waits)] {
        if which.is_empty() {
            continue;
        }
        out.push_str(&format!("\n{what}:\n"));
        for x in which {
            let version = now_ms.map_or(String::new(), |_| format!(", version {}", x.version));
            out.push_str(&format!("- {} ({}{version})\n", x.title, x.id));
        }
    }
    out
}

/// What the harness says after them, in its own words: how it is closed and handed back, and what comes first.
fn told_how(t: &TaskRecord, parts: bool, waits: bool, second: bool) -> String {
    let (id, v) = (&t.id, t.version);
    let mut out = String::new();
    if second {
        out.push_str(
            "Another of the panel had it before you, and has ended: look first at what it left. ",
        );
    }
    if waits {
        out.push_str(
            "What it waits for is not done: do not go on with it until that is, and say so in your report if it stays so. ",
        );
    }
    if parts {
        out.push_str(
            "Its parts are to be done with it: close each, by its id and version, before the task itself. ",
        );
    }
    out.push_str(&format!(
        "This is all there is to know of it. In the task graph it is {id}, at version {v}. When it is done, close it: \
         `task_close` {id}, `version` {v}, as `done`, with what shows it. If you cannot do it, hand it back: `task_update` \
         {id}, `version` {v}, with `owner` as `owner`. Say in your report what came of it."
    ));
    out
}

/// What one look of the engine's came to.
pub(super) enum Step {
    Took,
    /// Nothing to do; somebody has one where this says so.
    Rests(bool),
}

impl Core {
    /// Who a task of his can be given to (`project.takers`, and the acts).
    pub(crate) fn given_look<R>(&self, f: impl FnOnce(&Look<'_>) -> R) -> R {
        f(&Look {
            store: &self.store,
            kernel: &self.kernel,
            outbox: &self.outbox,
            places: Places {
                rule: &self.runner.place_rule,
                cfg: &self.cfg,
            },
            agents: &|s| crate::started::of_a_program(self.into(), s),
        })
    }

    /// One step for what is given: somebody is told of it, or that it is no longer theirs; or it is his again. The caller holds
    /// the plan's lock. One that cannot be read or told stops no other: it is looked at again in a minute.
    pub(super) fn given_step(
        &self,
        tasks: &[TaskRecord],
        beside: &Beside,
        bad: &mut HashSet<String>,
    ) -> Result<Step> {
        let told = all(&self.store)?;
        let mut waits = !bad.is_empty();
        let has = |t: &TaskRecord| {
            let open = !t.state.is_closed() && ToDo::of(&t.owner) != ToDo::Theseus;
            beside.of(&t.id).filter(|_| open)?.given.clone()
        };
        let skip = bad.clone();
        let mut fails = |id: &str, e: anyhow::Error| {
            tracing::warn!(error = %format!("{e:#}"), task = %id, "a task that was given away was not taken further: again in a minute");
            bad.insert(id.to_string());
            Ok(Step::Took)
        };
        for (id, was) in told.iter().filter(|(id, _)| !skip.contains(*id)) {
            let t = tasks.iter().find(|t| t.id == *id);
            if t.and_then(has).as_ref() == Some(&was.given) {
                continue;
            }
            return match self.given_over(id, t, was) {
                Ok(()) => Ok(Step::Took),
                Err(e) => fails(id, e),
            };
        }
        for t in tasks.iter().filter(|t| !skip.contains(&t.id)) {
            let Some(g) = has(t) else { continue };
            let heard = told.get(&t.id);
            let readers = heard.map_or(&[][..], |x| &x.readers);
            let same = |s: &str| -> Result<bool> {
                let now = mark(t, &more::get(&self.store, &t.id)?, tasks, s);
                Ok(heard.is_some_and(|h| h.mark == now))
            };
            let took = match at(&self.cfg, &self.store, &self.kernel, &g, readers) {
                At::Over => self.plan_came_back(t, &g),
                At::Reads(s) => match readers.contains(&s).then(|| same(&s)).transpose() {
                    Ok(Some(true)) => {
                        waits = true;
                        continue;
                    }
                    Ok(_) => self.given_told((t, tasks), &g, &s),
                    Err(e) => Err(e),
                },
                At::Between => {
                    waits = true;
                    continue;
                }
            };
            return match took {
                Ok(()) => Ok(Step::Took),
                Err(e) => fails(&t.id, e),
            };
        }
        Ok(Step::Rests(waits))
    }

    /// The run in `session` hears that `t` is its to do; one that has heard of it, how it is now.
    fn given_told(
        &self,
        (t, tasks): (&TaskRecord, &[TaskRecord]),
        g: &Given,
        session: &str,
    ) -> Result<()> {
        let more = more::get(&self.store, &t.id)?;
        let mut told = all(&self.store)?;
        let one = told.entry(t.id.clone()).or_default();
        if one.given != *g {
            *one = Told {
                given: g.clone(),
                ..Told::default()
            };
        }
        one.mark = mark(t, &more, tasks, session);
        let again = one.readers.iter().any(|s| s == session);
        let second = !again && !one.readers.is_empty();
        if !again {
            one.readers.push(session.to_string());
        }
        let open = others_of(tasks, t, session);
        let m = Sent {
            kind: match again {
                true => task_message::GIVEN_NEW.into(),
                false => task_message::GIVEN.into(),
            },
            text: told_words(t, &more, &open, Some(self.kernel.now_ms())),
            marks: self
                .given_marks(std::iter::once(t).chain(open.0.iter().chain(&open.1).copied()))?,
            say: Some(told_how(t, !open.0.is_empty(), !open.1.is_empty(), second)),
            ..self.given_from(t)?
        };
        self.given_sent(session, &m, meta(KEY, &told)?)
    }

    /// Whoever was told of `id` last and still runs hears that it is no longer theirs: it was taken back, or it has ended.
    fn given_over(&self, id: &str, t: Option<&TaskRecord>, was: &Told) -> Result<()> {
        let mut told = all(&self.store)?;
        told.remove(id);
        let done = meta(KEY, &told)?;
        let last = (was.readers.last()).filter(|s| live(&self.kernel, s).is_some());
        let (Some(session), Some(t)) = (last, t) else {
            return self.store.append(&[done]).map(|_| ());
        };
        let how = match t.state.is_closed() {
            true => "It has ended meanwhile",
            false => "It was taken back",
        };
        let m = Sent {
            kind: task_message::GIVEN_BACK.into(),
            text: format!("{how}: \u{201c}{}\u{201d}", t.title),
            ..self.given_from(t)?
        };
        self.given_sent(session, &m, done)
    }

    /// `m` put in the inbox of the run in `session`, in one frame with `kept`; where that has ended a moment ago, nothing is
    /// sent, and the next look finds it so.
    fn given_sent(&self, session: &str, m: &Sent, kept: NewRecord) -> Result<()> {
        let short = crate::task::short(session);
        let fact = crate::fact::task_message::TaskMessaged {
            to: session,
            to_short: &short,
            message: m,
        };
        let rec = self.rec(Some(&m.from));
        let row = rec.row(&fact)?;
        let e = live(&self.kernel, session);
        let e = e.ok_or_else(|| anyhow::anyhow!("the run {short} has ended"))?;
        task_message::put(&self.kernel, &e.id, m, vec![row, kept])
            .map_err(|why| anyhow::anyhow!(why))?;
        rec.announce(&fact);
        Ok(())
    }

    /// What every message of this kind says of who sends it: Home, for the owner.
    fn given_from(&self, t: &TaskRecord) -> Result<Sent> {
        let home = self.home()?.session_id;
        Ok(Sent {
            // Each telling is one of its own, also of a task that it was told of before.
            id: theseus_kernel::new_id("tmsg"),
            from_short: t.id.clone(),
            from: home,
            role: None,
            kind: String::new(),
            text: String::new(),
            at_ms: self.kernel.now_ms(),
            source: None,
            marks: None,
            say: None,
        })
    }

    /// The labels of the conversations the words of these came from: whoever reads them takes these over (`turn/steer_step.rs`).
    fn given_marks<'t>(
        &self,
        of: impl Iterator<Item = &'t TaskRecord>,
    ) -> Result<Option<Box<crate::content::ContentFlags>>> {
        let mut marks = None;
        for t in of {
            for s in super::kept::words_from(&self.store, t)? {
                let of = self.store.get_session::<SessionRecord>(&s)?;
                let m = of.and_then(|r| r.data).and_then(|f| f.inherited());
                marks = crate::content::ContentFlags::merge(marks, m.as_deref());
            }
        }
        Ok(marks)
    }
}

/// The words of the line that tells him that `t` is his again.
pub(crate) fn back_words(t: &TaskRecord, g: &Given) -> String {
    // It begins the sentence.
    let head = if g.panel { "The panel " } else { "" };
    format!(
        "{head}\u{201c}{}\u{201d} has ended, and \u{201c}{}\u{201d}, which you had given to it, is still open: it is yours again.",
        g.name,
        t.title
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(to: &str, name: &str, panel: bool) -> Given {
        Given {
            to: to.into(),
            name: name.into(),
            panel,
            at_ms: 0,
        }
    }

    /// One is known by its id, the end of it, or its title; two of a name are told apart, and what is not there is said with what
    /// is.
    #[test]
    fn one_is_named_by_its_id_or_its_title() {
        let there = [
            g("ses_00aa11bb", "Paint the buoys", false),
            g("ses_00aa22cc", "Chart the reef", false),
            g("ses_00aa33dd", "chart the reef", false),
            g("pnl_00ff", "Reef survey", true),
        ];
        let is = |n: &str| named(&there, n).map(|g| g.to.as_str());
        assert_eq!(is("ses_00aa11bb"), Ok("ses_00aa11bb"));
        assert_eq!(is(" paint the BUOYS "), Ok("ses_00aa11bb"));
        assert_eq!(is("\u{2026}22cc"), Ok("ses_00aa22cc"));
        assert_eq!(is("Reef survey"), Ok("pnl_00ff"));
        assert!(is("Chart the reef").unwrap_err().contains("More than one"));
        let no = is("the harbour").unwrap_err();
        assert!(
            no.contains("Running now: \u{201c}Paint the buoys\u{201d}"),
            "{no}"
        );
        assert!(no.contains("the panel \u{201c}Reef survey\u{201d}"), "{no}");
        assert!(is("cc").is_err(), "too short to be an id's end");
        assert!(named(&[], "x")
            .unwrap_err()
            .contains("No task and no panel"));
    }

    #[test]
    fn he_reads_that_it_is_his_again() {
        let t = TaskRecord {
            title: "Order the rope".into(),
            ..TaskRecord::default()
        };
        assert_eq!(
            back_words(&t, &g("p", "Reef survey", true)),
            "The panel \u{201c}Reef survey\u{201d} has ended, and \u{201c}Order the rope\u{201d}, which you had given to it, is \
             still open: it is yours again."
        );
        // A name that begins with a sign of its own stays as it is.
        assert!(
            back_words(&t, &g("s", "Paint", false)).starts_with("\u{201c}Paint\u{201d} has ended,")
        );
    }
}

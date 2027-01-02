//! The task graph (M7 step 39a, theseus-ext.6; spec §3.5, M7 §2.4): every
//! task is a record of the store's `TASK` kind, the latest of its id the task
//! as it is now.
//!
//! - **One record kind, two uses.** A task with a session is DD7's
//!   delegation (`task.create { brief }`): its record is written in
//!   `open_task`'s frame, with the session. A task without one is an item of
//!   a plan (`task.create` without `brief`, `task.split`). Old stores' task
//!   sessions have no record and still list from their executions.
//! - **CAS.** Every edit names the `version` it read; one that names another
//!   is refused with the record as it is now (`task.stale_refused`). The
//!   check and the write are under the task's lock (`Store::lock_task`),
//!   taken after a session's and before an execution's.
//! - **Three layers** (`tools.rs`): the plan (title, children, deps, owner)
//!   applies; evidence only appends; the objective and acceptance, and
//!   abandoning, are the operator's, and a change to them waits at the gate
//!   as the floor's calls do, until the operator answers it (abandoning alone
//!   follows an explicit `[policy.tools] task.close = "notify"`: it runs and tells them).
//! - **A session's task follows its execution when read** (`state_now`):
//!   running is `in_progress`, a card waiting `waiting_human`, a budget
//!   question or a cancel `suspended`. Its record is written at its own
//!   changes only: its report closes it `done` with the report as its
//!   evidence, and a failure `failed`, in the frame that ends the task.
//! - **The view** (`view.rs`): the graph a turn's scope holds, in the
//!   request's tail.
//! - **A joined task's card** (`joined.rs`, issue 44): what a conversation
//!   where the owner is alone is shown of the one task his message
//!   addresses, from records only.
//! - **His own words** (`words.rs`, issue 44): the rule under which his whole
//!   marked message of the current exchange, added to the task of his it is
//!   about, applies without a card, told and with Undo. An independent
//!   judgment (`judged.rs`) says that it is about that task; the words behind
//!   each change are kept by reference.
//! - **Asking the task itself** (`ask.rs`, issue 44): one question put to a
//!   task with a session, answered by its own model from its own view, with
//!   no tool; the answer is outside text, and nothing is written into the
//!   task.

pub mod ask;
pub mod budget;
mod costs;
pub mod joined;
pub mod judged;
pub mod lease;
pub(crate) mod own_list;
pub mod place;
pub mod plan;
pub mod retitle;
pub mod steps;
pub mod tools;
pub mod view;
pub mod words;

use anyhow::Result;
use theseus_kernel::{ExecState, Execution, Wake};
use theseus_store::{kinds, NewRecord, Store as _};

pub use theseus_protocol::tasks::{
    TaskClaim, TaskEvidence, TaskOrigin, TaskProposal, TaskRecord, TaskState,
};

use crate::store::Store;

/// What the model is told about laying out its work (theseus-xlias, the owner's
/// D4: no `progress` tool). The task brief's sentence names the task's own id
/// (`{id}`); the system note's says it without one (`PLAN_NOTE`). The work
/// board counts the closed items of the plan (`push/work`).
pub const PLAN_GUIDE: &str = "For work of more than two steps, list them first as plan items \
    (`task_create` with a `title` and `parent` {id}, and no `brief`) and close each with \
    `task_close` as you finish it. If the plan outlasts this turn, start a task for the rest or \
    set a wake before you end.";

/// The system note's line: the same, for any session.
pub const PLAN_NOTE: &str = "For work of more than two steps, list them first as plan items \
    (`task_create` with a `title`, no `brief`, and `parent` your own task id if you are a \
    task) and close each with `task_close` as you finish it.";

/// The META key family that says which session's model last retitled a task (`task.update { title }`).
/// A title is not layer 1, so a model retitles any task without the owner's yes, and the record's
/// `origin` does not move: `by_model` says who wrote its objective, not its title. It says `owner` for the owner's own
/// edit (issue 157), and is empty where an undo gave back a title nobody had changed. Written in the frame of the edit.
pub const TITLE_BY: &str = "task.title_by:";

pub fn title_by_key(task: &str) -> String {
    format!("{TITLE_BY}{task}")
}

/// Whose words `rec`'s title is, as the record and its retitle mark prove (and, for a retitle made
/// before the mark existed, the ledger: [`title_hands`]).
pub fn title_hand(store: &Store, rec: &TaskRecord) -> Result<crate::content::Hand> {
    Ok(title_hands(store, &[rec])?.remove(0))
}

/// [`title_hand`] of each of `recs`, in order, with the one bounded read of the ledger they share
/// (`retitle.rs`). A record with no mark and a `version` above 1 may have been retitled before the mark
/// existed, and the newest ledger row that retitled it names the session. With no such row:
///
/// - the walk ran to the end of the rows and the ledger reaches back past the record's creation: it was
///   never retitled, and the record's own word stands (a model's if it says a model made it, else the
///   owner's);
/// - **otherwise the title is unproven** ([`crate::content::Hand::Unproven`]): the walk was cut short (the
///   cap, or the shape-building window after a start), or the ledger begins after the record was created
///   (rows of its life are gone, and the walk cannot tell a row that was never written from one that was).
///   By the rule on `Hand`, a text nothing proves the owner's is a model's, so it is held from a restricted
///   turn.
pub fn title_hands(store: &Store, recs: &[&TaskRecord]) -> Result<Vec<crate::content::Hand>> {
    use crate::content::Hand;
    let mut out: Vec<Option<Hand>> = Vec::with_capacity(recs.len());
    let mut unmarked = std::collections::BTreeSet::new();
    for rec in recs {
        let mark = (store.get_meta::<String>(&title_by_key(&rec.id))?).filter(|m| !m.is_empty());
        if mark.is_none() && rec.version > 1 {
            unmarked.insert(rec.id.as_str());
        }
        out.push(mark.map(|m| match m.as_str() {
            crate::project::kept::HIS => Hand::Owner,
            _ => Hand::Model(m),
        }));
    }
    let walk = match unmarked.is_empty() {
        true => retitle::Walk::default(),
        false => retitle::retitlers(store, &unmarked, retitle::ROWS_MAX)?,
    };
    // Only a walk that ran to the end asks where the ledger begins, once.
    let begins = match unmarked.is_empty() || walk.cut {
        true => None,
        false => retitle::ledger_begins(store)?,
    };
    Ok(recs
        .iter()
        .zip(out)
        .map(|(rec, marked)| {
            if let Some(hand) = marked {
                return hand;
            }
            if let Some(session) = walk.found.get(&rec.id) {
                return Hand::Model(session.clone());
            }
            let covered = begins.is_some_and(|from| from <= rec.created_at_ms);
            if unmarked.contains(rec.id.as_str()) && (walk.cut || !covered) {
                // A model's record keeps its maker's flags to be taken: its first words were that session's.
                return Hand::Unproven(rec.origin.by_model.then(|| rec.origin.session.clone()));
            }
            match rec.origin.by_model {
                true => Hand::Model(rec.origin.session.clone()),
                false => Hand::Owner,
            }
        })
        .collect())
}

/// Every task id begins so.
pub const ID_PREFIX: &str = "tsk_";
/// The owner of a task nobody else took: the agent.
pub const AGENT: &str = "agent";

/// A task's id from the id it was made by (a call's correlation id, or a
/// task session's id): `tsk_` and what follows the other's prefix, so a
/// task session's record is found from its session.
pub fn id_from(key: &str) -> String {
    let tail = key.split_once('_').map_or(key, |(_, t)| t);
    format!("{ID_PREFIX}{tail}")
}

/// The record id of a task session's task.
pub fn of_session(session_id: &str) -> String {
    id_from(session_id)
}

/// The execution of a task with a session (DD7's ids share their tail).
pub fn execution_of(rec: &TaskRecord) -> Option<String> {
    let s = rec.session.as_deref()?;
    let tail = s.split_once('_').map_or(s, |(_, t)| t);
    Some(format!("exe_{tail}"))
}

/// The record as one frame's record: one that has ended says what it cost ([`costs`]).
pub fn written(store: &Store, t: &TaskRecord) -> Result<NewRecord> {
    as_it_is(&costs::ended(store, t)?)
}

/// For `written` and what puts the costs right, and no other.
fn as_it_is(t: &TaskRecord) -> Result<NewRecord> {
    NewRecord::json(kinds::TASK, Some(&t.id), t)
}

/// A record as a test makes it up. The program has [`written`] alone, so no end is written without its cost.
#[cfg(test)]
pub fn record(t: &TaskRecord) -> Result<NewRecord> {
    as_it_is(t)
}

/// A task as it is now, or None.
pub fn get(store: &Store, id: &str) -> Result<Option<TaskRecord>> {
    match store.inner().latest_by_key(kinds::TASK, id)? {
        Some(r) => Ok(Some(r.decode()?)),
        None => Ok(None),
    }
}

/// Every task, oldest first.
pub fn all(store: &Store) -> Result<Vec<TaskRecord>> {
    let mut v: Vec<TaskRecord> = store
        .inner()
        .latest_of_kind(kinds::TASK)?
        .iter()
        .map(|r| r.decode())
        .collect::<Result<_>>()?;
    v.sort_by(|a, b| (a.created_at_ms, &a.id).cmp(&(b.created_at_ms, &b.id)));
    Ok(v)
}

/// A task's state as it reads now: a closed record's own, or for a task
/// with a session, its execution's running state (the default 39a takes:
/// derived when read, never written at each transition).
pub fn state_now(rec: &TaskRecord, exec: Option<&Execution>) -> TaskState {
    if rec.state.is_closed() || rec.session.is_none() {
        return rec.state;
    }
    let Some(e) = exec else { return rec.state };
    match e.state {
        ExecState::Queued | ExecState::Running => TaskState::InProgress,
        ExecState::Waiting => match &e.wake {
            Some(Wake::Confirm { .. }) => TaskState::WaitingHuman,
            Some(Wake::Budget { .. }) => TaskState::Suspended,
            _ => TaskState::InProgress,
        },
        ExecState::Blocked => TaskState::Blocked,
        ExecState::Cancelled | ExecState::BudgetExhausted => TaskState::Suspended,
        // An end the report did not close (a record from before it).
        ExecState::Complete => TaskState::Done,
        ExecState::Failed => TaskState::Failed,
    }
}

/// The record as surfaces show it: its state as it reads now.
/// A claim past its lease reads free, before the due pass clears it (39b).
pub fn shown(kernel: &theseus_kernel::Kernel, mut rec: TaskRecord) -> TaskRecord {
    let exec = execution_of(&rec).and_then(|id| kernel.execution(&id).ok().flatten());
    rec.state = state_now(&rec, exec.as_ref());
    if rec.claim_at(kernel.now_ms()).is_none() || rec.state.is_closed() {
        rec.claim = None;
    }
    rec
}

/// Every task as surfaces show it.
pub fn all_shown(store: &Store, kernel: &theseus_kernel::Kernel) -> Result<Vec<TaskRecord>> {
    Ok(all(store)?.into_iter().map(|r| shown(kernel, r)).collect())
}

/// A task's name without the words surfaces put around it: `task a1b2c3`,
/// `…a1b2c3` and `tsk_…a1b2c3` are all `a1b2c3`.
pub(crate) fn bare(name: &str) -> &str {
    let n = name.trim();
    let n = n.strip_prefix("task ").unwrap_or(n).trim();
    n.rsplit_once('…').map_or(n, |(_, end)| end)
}

/// The task a model or a person means by `name`: its id, its run's session or
/// execution id, or the end of one of them (at least four characters), when
/// exactly one task matches.
pub fn resolve<'a>(tasks: &'a [TaskRecord], name: &str) -> Result<&'a TaskRecord, String> {
    let n = bare(name);
    if let Some(t) = tasks.iter().find(|t| t.id == n) {
        return Ok(t);
    }
    let run =
        |t: &TaskRecord| t.session.as_deref() == Some(n) || execution_of(t).as_deref() == Some(n);
    if let [one] = tasks.iter().filter(|t| run(t)).collect::<Vec<_>>()[..] {
        return Ok(one);
    }
    if n.len() < 4 {
        return Err(format!(
            "`{name}` is too short to name a task: give at least four characters of its id"
        ));
    }
    let ends: Vec<&TaskRecord> = tasks
        .iter()
        .filter(|t| {
            t.id.ends_with(n)
                || t.session.as_deref().is_some_and(|s| s.ends_with(n))
                || execution_of(t).is_some_and(|e| e.ends_with(n))
        })
        .collect();
    match ends.as_slice() {
        [one] => Ok(one),
        [] => Err(format!(
            "no task is named `{name}`: give a task's id (tsk_…) from the task graph. A conversation's \
             and a run's short ids look like a task's, and only a task's run stands for its task"
        )),
        many => Err(format!(
            "`{name}` names {} tasks ({}): give more of its id",
            many.len(),
            many.iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// An edit that named a version the task has moved past.
#[derive(Debug, Clone)]
pub struct Stale {
    pub named: u64,
    pub now: Box<TaskRecord>,
}

impl Stale {
    /// What the model reads: the record as it is now, so it reads it again
    /// and decides.
    pub fn message(&self) -> String {
        format!(
            "Refused: task {} changed since you read it: v{} → v{}. It is now: {}\nRead it \
             again (the task graph below, or task_update with the new version) and decide.",
            self.now.id,
            self.named,
            self.now.version,
            line(&self.now)
        )
    }
}

/// Compare and swap's compare: the version named is the one the task has.
pub fn check(rec: &TaskRecord, version: u64) -> Result<(), Stale> {
    if rec.version == version {
        Ok(())
    } else {
        Err(Stale {
            named: version,
            now: Box::new(rec.clone()),
        })
    }
}

/// A task's children, oldest first.
pub fn children<'a>(tasks: &'a [TaskRecord], id: &str) -> Vec<&'a TaskRecord> {
    tasks
        .iter()
        .filter(|t| t.parent.as_deref() == Some(id))
        .collect()
}

/// A task and every task under it, depth first.
pub fn subtree<'a>(tasks: &'a [TaskRecord], id: &str) -> Vec<&'a TaskRecord> {
    let mut out = Vec::new();
    let mut stack: Vec<&str> = vec![id];
    let mut seen = std::collections::HashSet::new();
    while let Some(at) = stack.pop() {
        if !seen.insert(at.to_string()) {
            continue;
        }
        if let Some(t) = tasks.iter().find(|t| t.id == at) {
            out.push(t);
        }
        for c in children(tasks, at).into_iter().rev() {
            stack.push(&c.id);
        }
    }
    out
}

/// The tasks a session's turns see (§2.4): a conversation, the tasks it
/// started and everything under them; a task's own session, its subtree and
/// its parent's line. Depth first, roots oldest first.
pub fn scope<'a>(tasks: &'a [TaskRecord], session_id: &str) -> Vec<&'a TaskRecord> {
    let own = of_session(session_id);
    if let Some(me) = tasks.iter().find(|t| t.id == own) {
        let mut out: Vec<&TaskRecord> = Vec::new();
        if let Some(p) = me
            .parent
            .as_deref()
            .and_then(|p| tasks.iter().find(|t| t.id == p))
        {
            out.push(p);
        }
        out.extend(subtree(tasks, &me.id));
        return out;
    }
    let mut out = Vec::new();
    for root in tasks.iter().filter(|t| {
        t.origin.session == session_id
            && t.parent
                .as_deref()
                .and_then(|p| tasks.iter().find(|x| x.id == p))
                .is_none_or(|p| p.origin.session != session_id)
    }) {
        for t in subtree(tasks, &root.id) {
            if !out.iter().any(|o: &&TaskRecord| o.id == t.id) {
                out.push(t);
            }
        }
    }
    out
}

/// `tasks` without what a conversation attached to `project` (or to none) is not shown of the others' plans (issue
/// 157): a project he planned, its milestones and its steps are in a conversation's requests only while it is attached
/// there, wherever they were made. What runs stays, and a run's own checklist: they are what the conversation started.
pub fn filed(tasks: Vec<TaskRecord>, project: Option<&str>) -> Vec<TaskRecord> {
    let by_id: std::collections::HashMap<&str, &TaskRecord> =
        tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let elsewhere = |t: &TaskRecord| {
        let mut at = t;
        for _ in 0..32 {
            if at.session.is_some() {
                return false;
            }
            if crate::project::is_project(at) {
                return Some(at.id.as_str()) != project;
            }
            // The Inbox is no conversation's.
            if at.parent.as_deref() == Some(theseus_protocol::plan::INBOX) {
                return true;
            }
            match at.parent.as_deref().and_then(|p| by_id.get(p)) {
                Some(p) => at = p,
                None => return false,
            }
        }
        false
    };
    let out: std::collections::HashSet<String> = (tasks.iter())
        .filter(|t| elsewhere(t))
        .map(|t| t.id.clone())
        .collect();
    tasks.into_iter().filter(|t| !out.contains(&t.id)).collect()
}

/// The session whose place a task's changes show in (39b's board): its root
/// task's origin session, or, when that is a task session (which no place
/// routes), that task's own home.
pub fn home(tasks: &[TaskRecord], t: &TaskRecord) -> String {
    let mut at = t;
    for _ in 0..32 {
        let root = root_of(tasks, at);
        if nowhere(root) {
            return String::new();
        }
        let s = &root.origin.session;
        match tasks.iter().find(|r| r.session.as_deref() == Some(s)) {
            Some(own) if own.id != root.id => at = own,
            _ => return s.clone(),
        }
    }
    at.origin.session.clone()
}

/// Whether what hangs under `root` shows on no place's board: the owner's Inbox, and a project a model began, wherever
/// that was, since he has worded what is in them since. A project of his own began in Home.
pub fn nowhere(root: &TaskRecord) -> bool {
    root.parent.as_deref() == Some(theseus_protocol::plan::INBOX)
        || (!root.kind.is_item() && root.origin.by_model)
}

/// A task's root: the topmost task above it that `tasks` holds.
pub fn root_of<'a>(tasks: &'a [TaskRecord], t: &'a TaskRecord) -> &'a TaskRecord {
    let mut at = t;
    for _ in 0..32 {
        match at
            .parent
            .as_deref()
            .and_then(|p| tasks.iter().find(|x| x.id == p))
        {
            Some(p) => at = p,
            None => break,
        }
    }
    at
}

/// The tasks whose home is `session` (its place's board), oldest first.
pub fn homed<'a>(tasks: &'a [TaskRecord], session: &str) -> Vec<&'a TaskRecord> {
    tasks.iter().filter(|t| home(tasks, t) == session).collect()
}

/// How deep a task sits under the scope's roots, for indenting.
pub fn depth(tasks: &[&TaskRecord], t: &TaskRecord) -> usize {
    let mut d = 0;
    let mut at = t.parent.as_deref();
    while let Some(p) = at {
        match tasks.iter().find(|x| x.id == p) {
            Some(x) if d < 16 => {
                d += 1;
                at = x.parent.as_deref();
            }
            _ => break,
        }
    }
    d
}

/// How the view marks the owner's tasks, whose layer-1 changes wait
/// (theseus-ext.10).
pub const OWNERS_MARK: &str = "the operator's objective";

/// One task on one line: id, title, state, owner, the owner's mark, deps, a
/// line of acceptance, and version. For a run's record, or one an agent wrote.
pub fn line(t: &TaskRecord) -> String {
    line_in(&[], t)
}

/// `line`, of any task among `tasks`: what is planned has no such mark, for a change to it is made and told,
/// and nothing of it waits (`project/acts.rs`).
pub fn line_in(tasks: &[TaskRecord], t: &TaskRecord) -> String {
    let mut out = format!(
        "{} \"{}\" [{}] owner {}",
        t.id,
        t.title,
        t.state.as_str(),
        t.owner
    );
    if tools::waits_for_him(tasks, t) {
        out.push_str(&format!(", {OWNERS_MARK}"));
    }
    if !t.deps.is_empty() {
        out.push_str(&format!(", deps {}", t.deps.join(" ")));
    }
    if let Some(a) = t.acceptance.first() {
        let a = a.lines().next().unwrap_or_default();
        let a = crate::scrub::safe::head(a, 120).0;
        let more = match t.acceptance.len() {
            1 => String::new(),
            n => format!(" (+{} more)", n - 1),
        };
        out.push_str(&format!(", accept: {a}{more}"));
    }
    if t.proposal.is_some() {
        out.push_str(", a change waits for the operator");
    }
    if let Some(cost) = t.cost_words() {
        out.push_str(&format!(", cost {cost}"));
    }
    if let Some(c) = &t.claim {
        out.push_str(&format!(
            ", claimed by session {} until {}",
            c.session_short(),
            crate::push::hm(c.until_ms)
        ));
    }
    out.push_str(&format!(", v{}", t.version));
    out
}

/// What a session's principal is: its execution's authority, else the
/// operator.
pub fn principal_of(kernel: &theseus_kernel::Kernel, execution_id: &str) -> String {
    kernel
        .execution(execution_id)
        .ok()
        .flatten()
        .map_or_else(|| "operator".into(), |e| e.authority.principal)
}

/// The record a new task session's frame writes (DD7's `task.create` with a
/// brief): its title, its objective and acceptance (the arrangement's pieces
/// when given), its origin, and its session.
pub struct NewTask<'a> {
    pub id: String,
    pub title: &'a str,
    pub objective: String,
    pub acceptance: Vec<String>,
    pub parent: Option<String>,
    pub deps: Vec<String>,
    pub session: Option<String>,
    pub origin: TaskOrigin,
    pub state: TaskState,
}

impl NewTask<'_> {
    pub fn build(self, now_ms: u64) -> TaskRecord {
        TaskRecord {
            id: self.id,
            version: 1,
            title: self.title.to_string(),
            objective: self.objective,
            acceptance: self.acceptance,
            state: self.state,
            parent: self.parent,
            deps: self.deps,
            owner: AGENT.into(),
            session: self.session,
            origin: self.origin,
            evidence: vec![],
            proposal: None,
            claim: None,
            kind: Default::default(),
            due_at_ms: None,
            review: None,
            cost_usd: None,
            cost_with_parts_usd: None,
            cost_tasks_usd: None,
            cost_discussions_usd: None,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
        }
    }
}

/// A task session's close by its report (§2.4, M7 Q13): in the frame that
/// ends it, its record, closed `done` with the report as its evidence, or
/// `failed`. A cancel closes nothing (its task reads `suspended`), but a
/// pursuit's, which closes `abandoned` (`pursuit::abandoned`). None for
/// a session with no record (a store from before 39a) or one closed already.
pub fn closed_by_report(
    store: &Store,
    e: &Execution,
    report_node: Option<&str>,
) -> Result<Option<TaskRecord>> {
    let outcome = match e.state {
        // Work that waits on a review waits until one passes.
        ExecState::Complete if theseus_protocol::sent_back(e.ended_reason.as_deref()) => {
            TaskState::Failed
        }
        ExecState::Complete => TaskState::Done,
        ExecState::Failed | ExecState::BudgetExhausted => TaskState::Failed,
        _ => return Ok(None),
    };
    let Some(mut rec) = get(store, &of_session(&e.session_id))? else {
        return Ok(None);
    };
    if rec.state.is_closed() {
        return Ok(None);
    }
    let now = theseus_protocol::now_unix_ms();
    rec.version += 1;
    rec.state = outcome;
    rec.claim = None;
    rec.updated_at_ms = now;
    rec.evidence.push(TaskEvidence {
        node: report_node.map(String::from),
        identity: format!("report:{}", e.session_id),
        note: e
            .ended_reason
            .clone()
            .filter(|_| outcome == TaskState::Failed),
        by: "report".into(),
        at_ms: now,
    });
    Ok(Some(rec))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_close_schema;
#[cfg(test)]
mod tests_refusals;

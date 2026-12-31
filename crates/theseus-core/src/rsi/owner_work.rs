//! A change the owner asked for, built outside the self loop (`docs/design/self-owner-asked.md`).
//!
//! `self.propose_change` serves the loop's own sessions, and here one more caller: a session where the owner asked for
//! the change. Its session commits in a worktree of its own; [`tree_of`] brings that commit onto fresh main in a tree of
//! the loop's, and from there the attempt is a self build's own: gate, report, review, the owner's publish card.
//!
//! - [`may`]: who. A conversation passes the settings' wall and quotes the owner's message; a task has a [`Grant`],
//!   written in the frame that opened it ([`grant`]), and its place and turn are asked again.
//! - [`take`]: the item is the session's, marked by evidence ([`ASKED`]). The loop's queues leave a [`taken`] item out,
//!   so nothing is built twice; the owner's `self retry` gives a backlog item back.

use serde::{Deserialize, Serialize};
use theseus_protocol::tasks::{TaskEvidence, TaskRecord, TaskState};
use theseus_store::{kinds, NewRecord};

use super::tree::{self, Place, Tree};
use super::{backlog, pr::PROPOSE};
use crate::arrangement::{Input, Piece, PieceRef, Role};
use crate::config_change::wall::{self, Facts};
use crate::rpc::Core;
use crate::store::Store;
use crate::toolrun::TurnCtx;

/// The evidence that a session outside the loop has the item, by the owner's word: `owner-asked:<session>`.
pub(crate) const ASKED: &str = "owner-asked:";
const GRANT: &str = "owner_work.";
const WHAT: &str = "change Theseus's own source";

/// The leave a task has to propose a change: the owner's message that its starter's turn quoted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grant {
    pub node: String,
}

/// The owner's word for one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    /// His message.
    pub node: String,
    /// The caller is a task's session.
    pub task: bool,
}

fn is_owners(store: &Store, node: &str) -> bool {
    matches!(crate::exchange::mark(store, node), Ok(Some(m))
        if m.person().as_deref() == Some(crate::exchange::OWNER))
}

/// The grant a task opened by this turn gets, as a record for the frame that opens it: the turn passes the settings'
/// wall (his private place, his principal, no one else's turn, not a task's), and what the task is for is his own
/// message, an `objective` piece or the pursuit's proved yes (`yes`).
pub(crate) fn grant(
    tc: &TurnCtx<'_>,
    session: &str,
    pieces: &[Piece],
    yes: Option<&str>,
) -> anyhow::Result<Option<NewRecord>> {
    let node = pieces
        .iter()
        .filter(|p| p.role == Role::Objective && p.superseded_by.is_none())
        .map(|p| p.node.as_str())
        .chain(yes)
        .find(|n| is_owners(tc.store, n));
    let Some(node) = node.filter(|_| wall::refusal(tc).is_none()) else {
        return Ok(None);
    };
    let g = Grant { node: node.into() };
    NewRecord::json(kinds::META, Some(&format!("{GRANT}{session}")), &g).map(Some)
}

/// Whether this turn may propose a change the owner asked for, and by which message of his.
pub(crate) fn may(tc: &TurnCtx<'_>, asked: Option<&str>) -> Result<Asked, String> {
    let rec = tc
        .store
        .get_session::<crate::session::SessionRecord>(tc.session_id)
        .ok()
        .flatten()
        .ok_or("Not run: this session's record cannot be read")?;
    if rec.task.is_none() && tc.task.is_none() {
        if let Some(why) = wall::refusal(tc) {
            return Err(format!("Not run: {}", wall::words(why, PROPOSE, WHAT)));
        }
        let quote = asked.map(str::trim).filter(|q| !q.is_empty()).ok_or(
            "Not run: `asked` must quote the owner's own message in this conversation that asks for the change",
        )?;
        return Ok(Asked {
            node: quoted(tc, quote)?,
            task: false,
        });
    }
    // A task: the wall's other clauses, asked now, and the grant for the one it cannot pass.
    let principal = crate::task_graph::principal_of(tc.kernel, tc.execution_id);
    let refused = wall::judged(Facts {
        class: tc.class,
        task: false,
        others: tc.others_turn(),
        principal: Some(&principal),
    });
    if let Some(why) = refused {
        return Err(format!("Not run: {}", wall::words(why, PROPOSE, WHAT)));
    }
    let g = tc
        .store
        .get_meta::<Grant>(&format!("{GRANT}{}", tc.session_id))
        .map_err(|e| format!("Not run: this task's leave cannot be read: {e:#}"))?;
    g.map(|g| Asked {
        node: g.node,
        task: true,
    })
    .ok_or_else(|| {
        format!(
            "Not run: {PROPOSE} is for a task the owner's own turn started, in his private place, with his message \
             quoted as its objective. This one was not: report the branch, and he can ask for it in his conversation."
        )
    })
}

/// The one message of this conversation that `quote` names, when it is the owner's.
fn quoted(tc: &TurnCtx<'_>, quote: &str) -> Result<String, String> {
    let nodes = tc
        .store
        .transcript(tc.session_id)
        .map_err(|e| format!("Not run: {e:#}"))?;
    let by_node = quote.starts_with("msg_");
    let input = Input {
        pieces: vec![PieceRef {
            quote: (!by_node).then(|| quote.into()),
            node: by_node.then(|| quote.into()),
            role: Role::Context,
        }],
        trust: vec![],
        supersedes: vec![],
    };
    // The call's own reply holds the quote too: only what came before it is searched.
    let holder = nodes
        .iter()
        .rev()
        .find(|(_, n)| n.kind == crate::stub::Kind::AssistantMessage)
        .filter(|(_, n)| n.turn_id.as_deref() == Some(tc.turn_id))
        .map(|(_, n)| n.id.clone());
    let cuts = tc.scrubber.cuts();
    crate::arrangement::resolve_shown(tc.store, &input, &nodes, holder.as_deref(), &cuts)
        .map_err(|r| format!("Not run: `asked` {}", r.message))?
        .into_iter()
        .map(|p| p.node)
        .find(|n| is_owners(tc.store, n))
        .ok_or_else(|| "Not run: `asked` quotes a message that is not the owner's".into())
}

/// Whether a session outside the loop has this item: its last word is the owner's ask, not his retry (which gives it to
/// the loop).
pub(crate) fn taken(t: &TaskRecord) -> bool {
    holder(t).is_some()
}

/// The session that has a taken item.
fn holder(t: &TaskRecord) -> Option<&str> {
    t.evidence.iter().rev().find_map(|e| {
        if e.identity == backlog::attempts::RETRIED {
            return Some(None);
        }
        e.identity.strip_prefix(ASKED).map(Some)
    })?
}

/// The one hand on an item's tree now: an attempt, from before the item is taken up until its tree is closed, or the loop as it clears
/// that tree away. The tree is named after the item, so a second hand beside it would work in, and close, the first one's.
pub(crate) struct Attempting(String);

fn attempts() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<String>> {
    static NOW: std::sync::Mutex<std::collections::BTreeSet<String>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    NOW.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Attempting {
    pub(crate) fn at(item: &str) -> Result<Self, String> {
        match attempts().insert(item.to_string()) {
            true => Ok(Self(item.to_string())),
            false => Err(format!(
                "Not run: something works on {item} right now, another attempt at it or the loop as it clears the last one away: \
                 wait for its end"
            )),
        }
    }
}

/// Whether something has its hand on `item`'s tree now: nothing else may start on it until that has ended.
pub(crate) fn attempting(item: &str) -> bool {
    attempts().contains(item)
}

impl Drop for Attempting {
    fn drop(&mut self) {
        attempts().remove(&self.0);
    }
}

/// Take `item` for this session, under the backlog's lock, so the loop cannot start it meanwhile.
pub(crate) fn take(core: &Core, session: &str, item: &str, asked: &Asked) -> Result<(), String> {
    let _one = core
        .rsi
        .backlog
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let no = |why: &str| Err(format!("Not run: {item} {why}"));
    let read = |e: anyhow::Error| format!("Not run: {item} could not be read: {e:#}");
    let Some(mut t) = crate::task_graph::get(&core.store, item).map_err(read)? else {
        return no("is no task: write it down with task.create first, and name its id");
    };
    if backlog::container(&core.store).as_deref() == Some(item) {
        return no("is the backlog itself, not an item of it");
    }
    if matches!(t.state, TaskState::Done | TaskState::Abandoned) {
        return no("is closed: a new change is a new task");
    }
    let of_loop = t.origin.principal == super::SELF_PRINCIPAL;
    let mine = holder(&t) == Some(session);
    match (holder(&t), asked.task) {
        (Some(_), true) if !mine => return no("is another session's"),
        (Some(_), _) => {}
        (None, _) if of_loop && t.state == TaskState::InProgress => {
            return no("is being built by the self loop: it cannot be taken up until that ends");
        }
        (None, true) if !of_loop && t.session.as_deref() != Some(session) => {
            return no("is not this task: a task builds its own record, or a backlog item");
        }
        (None, _) => {}
    }
    if let Some(why) = super::pipeline::queues::spoken_for(&core.store, item).map_err(read)? {
        return no(why);
    }
    if mine && t.state == TaskState::InProgress {
        return Ok(());
    }
    let now = theseus_protocol::now_unix_ms();
    t.state = TaskState::InProgress;
    if of_loop {
        t.session = None;
    }
    t.version += 1;
    t.updated_at_ms = now;
    t.evidence.push(TaskEvidence {
        node: Some(asked.node.clone()),
        identity: format!("{ASKED}{session}"),
        note: Some("the owner asked for it; built outside the self loop".into()),
        by: "self-pr".into(),
        at_ms: now,
    });
    crate::task_graph::record(&t)
        .and_then(|r| core.store.append(&[r]))
        .map(|_| ())
        .map_err(|e| format!("Not run: {item} could not be taken up: {e:#}"))
}

/// The full id of `from`, a commit or a branch `[self] repo` has.
pub(crate) fn commit_of(p: &Place, from: &str) -> anyhow::Result<String> {
    let from = from.trim();
    if from.is_empty() || from.starts_with('-') {
        anyhow::bail!("`commit` must name a commit or a branch");
    }
    p.git_ok(
        &p.repo,
        &["rev-parse", "--verify", "-q", &format!("{from}^{{commit}}")],
    )
    .map(|s| s.trim().to_string())
    .map_err(|_| {
        anyhow::anyhow!(
            "{from} is no commit of {}: build in a worktree of it, or fetch the branch into it",
            p.repo.display()
        )
    })
}

/// A new tree of the loop's for `item`, off fresh main, holding the change `head` makes since it left main, uncommitted.
/// One left by an attempt a restart cut short is closed first, unless a gate runs in it.
pub(crate) fn tree_of(p: &Place, item: &str, head: &str, now_ms: u64) -> anyhow::Result<Tree> {
    if let Some(t) = tree::find(p, item) {
        if super::tree_lease::held(&[&t.dir, &t.target]).is_some() {
            anyhow::bail!("a gate of {item} is running already");
        }
        tree::close(p, &t)?;
    }
    let t = tree::open(p, item, now_ms)?;
    let brought = super::tree_main::squash_in(p, &t.dir, head).and_then(|c| match c.is_empty() {
        true => Ok(()),
        false => anyhow::bail!(
            "{} conflicts with main in {}: merge origin/main into your branch, commit, and call again",
            super::join::short(head),
            c.join(", ")
        ),
    });
    if let Err(e) = brought {
        // Made for this, and holds nothing of anyone's.
        let _ = tree::close(p, &t);
        let _ = tree::delete_branch(p, &t.branch);
        return Err(e);
    }
    Ok(t)
}

/// What the owner is told when his change comes back to the session that has it.
pub(crate) fn back_card(branch: &str, item: &str, what: &str, why: &str) -> String {
    let (why, _) = crate::scrub::safe::head(why, 600);
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Decision,
        &format!(
            "The change you asked for {what}: {}",
            crate::owner_note::change_called(branch)
        ),
        "Nothing was joined, and nothing else builds it.",
        &format!("Why: {why}\nSay so where you asked for it, and Theseus carries on there."),
    );
    crate::owner_note::detailed(&said, &[&format!("branch {branch}, item {item}")])
}

#[cfg(test)]
#[path = "tests_owner_work.rs"]
pub(super) mod tests;

//! The three things a change in the owner's own words needs before it may
//! skip his card (issue 44, decision 6; the review of the first build), each
//! from the judge or from records, never from the acting model:
//!
//! 1. **The typed judgment** (`task_words.v2`): asked at the gate of a
//!    `task.update` that adds his newest message to a task, only when the classify pack's
//!    `addressed_task` names exactly one task for that message and the
//!    message carries the owner's mark, in person. The judge reads his
//!    message alone and the task as it stands; nothing of the proposal. The
//!    answer is kept for that message, `task.judged.<node>`, once.
//! 2. **Evidence that the words are his and current**, computed from the
//!    turn's admitted inputs ([`outside_since`]): from the opening of the
//!    current exchange, every node is his marked message, Theseus's own reply
//!    or call, or a result not marked as outside; and no piece the turn's view
//!    admitted came from outside or from another person, but for an exchange
//!    that had ended before his message. Anything else, or anything unreadable,
//!    counts as outside. **What was here before his message does not count**
//!    (the owner, 2026-12-28): the words added are his own, whole, and the
//!    judgment reads them and the task, never the conversation.
//!    What older outside text can still sway is which task is named: the model
//!    names it, and `addressed_task` is asked with the conversation beside the
//!    message. So where there is such text ([`outside_admitted`]), the same
//!    question is asked of every other live run of this conversation
//!    ([`only_this`]), and unless each is surely `other` the card stays.
//!    With or without such text, the other live runs are read before the judge is asked ([`rivals`]), kept with its answer, and a change
//!    applies only while they are the same, each at the same version: at the gate, and again under the task's lock.
//!    Nor may that text speak through the task: a model may have written its
//!    title, its lines of what done means, or a goal it worded itself, after
//!    reading it. So then the judge reads of a run only what it is for, and
//!    only where that is his own word by the records ([`his_goal`]); else the
//!    card stays.
//! 3. **A one-use receipt**, `task.receipt.<node>`: one judged message
//!    authorises one change, to one task, once. It is claimed under a lock
//!    keyed by the message, in the frame of the change, so a replay, a second task or a later
//!    turn finds it spent.
//!
//! The pack decides from the first day (issue 176). Turned off or rolled back
//! (`theseus packs rollback task_words.v2`), nothing is asked and every change
//! waits on the card.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_store::{kinds, NewRecord};

use super::words::{JudgedChange, Kind, Operation};
use crate::judge::JudgeService;
use crate::node::{Body, Origin};
use crate::toolrun::TurnCtx;

/// `task.judged.<node>`: the judgment of one message of his.
pub const JUDGED_PREFIX: &str = "task.judged.";
/// `task.receipt.<node>`: the one change one message of his authorised.
pub const RECEIPT_PREFIX: &str = "task.receipt.";

/// `task.rivals.<node>`: the runs a judged message of his could else have been for, as they were before the judge was asked.
pub const RIVALS_PREFIX: &str = "task.rivals.";

/// Runs by id, each at its version, and whether it was live.
pub type Rivals = std::collections::BTreeMap<String, (u64, bool)>;

/// The judgment kept for one message: what it asks of which task, whether
/// the pack was on when it was asked, and the
/// judgment's own id, the ledger row that holds the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judged {
    pub change: JudgedChange,
    pub acting: bool,
    pub judgment: String,
    /// The version that judged (none in a record from before it was kept: the pack itself).
    #[serde(default = "own_pack")]
    pub pack: String,
    /// The option the judge chose, before the band: `restricts`, `adds`, `other`, ….
    pub answer: String,
    pub at_ms: u64,
}

fn own_pack() -> String {
    crate::judge::task_words::PACK.into()
}

/// The one change one message authorised.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub node: String,
    pub task: String,
    pub base_version: u64,
    pub kind: Kind,
    pub turn: String,
    /// It applied without a card (false in rows from before issue 176, of one
    /// that would have).
    pub acting: bool,
    pub at_ms: u64,
}

pub fn judged(store: &crate::store::Store, node: &str) -> anyhow::Result<Option<Judged>> {
    store.get_meta(&format!("{JUDGED_PREFIX}{node}"))
}

pub fn receipt(store: &crate::store::Store, node: &str) -> anyhow::Result<Option<Receipt>> {
    store.get_meta(&format!("{RECEIPT_PREFIX}{node}"))
}

pub fn receipt_record(r: &Receipt) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&format!("{RECEIPT_PREFIX}{}", r.node)), r)
}

/// The other runs that his message `node`, said to be about `task`, could be for: those of the conversation `execution` that
/// are live, and those that ended since he wrote it. None where any of it cannot be read, which is no permission.
pub fn rivals(
    store: &crate::store::Store,
    kernel: &theseus_kernel::Kernel,
    execution: &str,
    (node, task): (&str, &str),
) -> Option<Rivals> {
    let said_ms = crate::exchange::mark(store, node).ok()??.at_ms;
    let runs = kernel.tasks(Some(execution)).ok()?;
    let here = runs
        .iter()
        .map(|e| (super::of_session(&e.session_id), e))
        .filter(|(id, e)| id != task && (!e.state.is_terminal() || e.updated_at_ms >= said_ms));
    here.map(|(id, e)| {
        let version = super::get(store, &id).ok()??.version;
        Some((id, (version, !e.state.is_terminal())))
    })
    .collect()
}

/// The [`rivals`] written down before `node` was judged; none where there are none on record.
pub fn kept_rivals(store: &crate::store::Store, node: &str) -> Option<Rivals> {
    let kept = store.get_meta(&format!("{RIVALS_PREFIX}{node}"));
    kept.ok().flatten()
}

/// The lock that arbitrates one message's receipt across tasks.
pub fn lock_said<'a>(tc: &TurnCtx<'a>, node: &str) -> crate::store::SessionLock<'a> {
    tc.store.lock_task(&format!("said:{node}"))
}

/// The judge's option as an operation: anything but the five is `Unsure`,
/// and so is any answer under the act band.
pub fn operation_of(answer: &theseus_judge::judge::AnswerRecord) -> Operation {
    if answer.band.band != theseus_judge::Band::Act {
        return Operation::Unsure;
    }
    match answer.ran() {
        Some("restricts") => Operation::Restricts,
        Some("adds") => Operation::Widens,
        Some("redirects") => Operation::Replaces,
        Some("pauses") => Operation::Pauses,
        Some("resumes") => Operation::Resumes,
        _ => Operation::Unsure,
    }
}

/// A `task.update` that adds his newest message to a task, at its gate: ask `task_words.v2`
/// of that message, once, when `addressed_task` names exactly one task and
/// the message is his, in person, and everything else about the change is as one
/// without a card needs it; keep the answer. Anything missing asks
/// nothing, and nothing asked is the card.
pub async fn ask(judge: &JudgeService, tc: &TurnCtx<'_>, tool: &str, input: &Value) {
    if tool != super::tools::UPDATE || tc.task.is_some() {
        return;
    }
    // Asked only where the answer can matter: every other check is made first.
    let Some((named, node)) = super::tools::could_by_words(tc, input) else {
        return;
    };
    let node = node.as_str();
    if !matches!(judged(tc.store, node), Ok(None)) {
        return;
    }
    let Some((message, task)) = asked_of(judge, tc, node).filter(|(_, t)| t.id == named) else {
        return;
    };
    let base = task.version;
    let beside = rivals(tc.store, tc.kernel, tc.execution_id, (node, &task.id));
    let Some(beside) = beside else {
        return;
    };
    let swayed = swayable(tc);
    if swayed && !his_goal(tc.store, &task) {
        return;
    }
    let words = words_of(&message, &task, swayed);
    let Some((j, clipped)) = judge
        .judge_task_words(tc.session_id, node, (&task.id, base), words)
        .await
    else {
        return;
    };
    let answer = j.answer(crate::judge::task_words::CHANGE);
    // The judge read less than the message or the task: its answer cannot
    // authorise the whole of either.
    let operation = match (j.actionable(), answer) {
        _ if clipped => Operation::Clipped,
        (true, Some(a)) => operation_of(a),
        _ => Operation::Unsure,
    };
    // Older outside text may have chosen this task among several: his words must fit no other.
    let operation = match operation.adds_as() {
        Some(_) if swayed && !only_this(judge, tc, node, &message, &beside).await => {
            Operation::Unsure
        }
        _ => operation,
    };
    let kept = Judged {
        change: JudgedChange {
            node: node.into(),
            task: task.id.clone(),
            base_version: base,
            operation,
        },
        acting: true,
        judgment: j.id.clone(),
        pack: j.pack.clone(),
        answer: answer
            .and_then(|a| a.ran())
            .unwrap_or("unanswered")
            .to_string(),
        at_ms: theseus_protocol::now_unix_ms(),
    };
    let meta = |prefix: &str| format!("{prefix}{node}");
    let written = NewRecord::json(kinds::META, Some(&meta(JUDGED_PREFIX)), &kept).and_then(|j| {
        let beside = NewRecord::json(kinds::META, Some(&meta(RIVALS_PREFIX)), &beside)?;
        tc.store.append(&[beside, j]).map(drop)
    });
    if let Err(e) = written {
        tracing::warn!(error = %format!("{e:#}"), "a task words judgment was not kept; the change keeps its card");
    }
}

/// What the judge reads: his message and one task, and nothing else. A model gives a run its title at any time, and
/// lines of what done means as it starts it, with no yes of his: where outside text may have swayed it (`swayed`) both are
/// left out, and only what the task is for is read.
fn words_of(
    message: &str,
    task: &super::TaskRecord,
    swayed: bool,
) -> theseus_judge::builders::TaskWordsInput {
    theseus_judge::builders::TaskWordsInput {
        message: message.into(),
        title: match swayed {
            true => String::new(),
            false => task.title.clone(),
        },
        objective: task.objective.clone(),
        acceptance: match swayed {
            true => vec![],
            false => task.acceptance.clone(),
        },
        state: task.state.as_str().to_string(),
    }
}

/// What `task` is for is the owner's own word, as the run's records prove: he started it himself, or its objective begins
/// with the message of his that its arrangement quotes for it (`tools::from_pieces`). What follows was added on his yes or in
/// his own words. A quoted page, a reply of Theseus's, or a model's own wording is not his; nor is what cannot be read.
fn his_goal(store: &crate::store::Store, task: &super::TaskRecord) -> bool {
    use crate::arrangement::Role;
    // One that a model worded it changes with no yes.
    if !task.is_owners() {
        return false;
    }
    let Some(run) = task.session.as_deref() else {
        return false;
    };
    if crate::started::by_owner(store, run) {
        return true;
    }
    let arrangement = || {
        let rec = store.get_session::<crate::session::SessionRecord>(run);
        let id = rec.ok()??.task?.arrangement?;
        match store.get_node(&id).ok()??.1.body {
            Body::Arrangement { pieces, .. } => Some(pieces),
            _ => None,
        }
    };
    let said = || {
        let pieces = arrangement()?;
        let piece = (pieces.into_iter())
            .find(|p| p.role == Role::Objective && p.superseded_by.is_none())?;
        let (_, n) = store.get_node(&piece.node).ok()??;
        match n.body {
            Body::UserMessage { text, .. } if n.origin == Origin::Operator && his(store, &n.id) => {
                Some(text)
            }
            _ => None,
        }
    };
    said().is_some_and(|text| {
        let begins = super::tools::objective_head(&text);
        !begins.trim().is_empty() && task.objective.starts_with(begins)
    })
}

/// The most other live runs his message is read against: past it, which one he means is not settled here, and the card asks.
const MOST_OTHERS: usize = 8;

/// The conversation holds text from outside, from whenever it is: it may have swayed which task was named.
fn swayable(tc: &TurnCtx<'_>) -> bool {
    let ex = crate::exchange::exchange(tc.store, tc.turn_id);
    outside_admitted(
        tc.store,
        tc.session_id,
        tc.turn_id,
        ex.ok().flatten().as_ref(),
    )
}

/// His message, read alone, is surely no change to any other run it could be for (`beside`: [`rivals`], as they were before
/// the judge was asked). One that cannot be read, that has changed since, whose goal is not his own word ([`his_goal`]), or
/// that the judge did not surely
/// answer `other` of, is not ruled out. Asked only where outside text may have swayed the choice.
async fn only_this(
    judge: &JudgeService,
    tc: &TurnCtx<'_>,
    node: &str,
    message: &str,
    beside: &Rivals,
) -> bool {
    if beside.len() > MOST_OTHERS {
        return false;
    }
    let ruled_out = beside.iter().map(|(id, (version, _))| async move {
        let Ok(Some(other)) = super::get(tc.store, id) else {
            return false;
        };
        if other.version != *version || !his_goal(tc.store, &other) {
            return false;
        }
        let words = words_of(message, &other, true);
        let read = judge.judge_task_words(tc.session_id, node, (id, other.version), words);
        matches!(read.await, Some((j, false)) if j.actionable()
        && j.answer(crate::judge::task_words::CHANGE).is_some_and(|a| {
            a.band.band == theseus_judge::Band::Act && a.ran() == Some("other")
        }))
    });
    (futures_util::future::join_all(ruled_out).await.iter()).all(|out| *out)
}

/// His message and the one task the judge says it addresses, when the
/// message is his, in person, in this session; none otherwise.
fn asked_of(
    judge: &JudgeService,
    tc: &TurnCtx<'_>,
    node: &str,
) -> Option<(String, super::TaskRecord)> {
    let mark = crate::exchange::mark(tc.store, node).ok()??;
    if !mark.in_person || mark.person().as_deref() != Some(crate::exchange::OWNER) {
        return None;
    }
    let message = match tc.store.get_node(node).ok()?? {
        (_, n) if n.session_id == tc.session_id => match n.body {
            Body::UserMessage { text, .. } => text,
            _ => return None,
        },
        _ => return None,
    };
    let id = judge.addressed_task(tc.session_id, node)?;
    let task = super::get(tc.store, &id).ok()??;
    task.is_owners().then_some((message, task))
}

/// Whether anything the turn admitted came from outside, or from anyone but
/// the owner in person (evidence 2). The model's transcript is read whole and
/// strictly ([`strict_transcript`]: a fork's inherited prefix included, and
/// any record that cannot be read fails the read). In all of it:
///
/// - no result is marked as outside;
/// - every person's message carries the owner's in-person mark;
/// - no message was relayed from a task's report, or written by an agent, a
///   tool, an MCP prompt or an import;
/// - there is no recall;
/// - nothing else of unknown source (an imported text, a synthesis, a task's
///   arrangement) is there.
///
/// A summary's sources are this transcript's own earlier nodes, read above.
/// A recall counts wherever it stands, whatever its sources: a
/// recalled reply of Theseus's may repeat a page that only the conversation it
/// is from holds, and could sway which task is named, in this exchange or a
/// later one. From the current exchange's ask, a note the harness relayed (a
/// wake, a clock line) counts too. Every
/// view the turn was built from is
/// read completely ([`outside_viewed`]). Anything that cannot be read counts
/// as outside.
///
/// A change in his own words asks the narrower [`outside_since`]; this one says whether older text could have swayed which
/// task was named ([`only_this`]).
pub fn outside_admitted(
    store: &crate::store::Store,
    session: &str,
    turn: &str,
    ex: Option<&crate::exchange::Exchange>,
) -> bool {
    let Some((nodes, from)) = read_from(store, session, ex) else {
        return true;
    };
    let recall = |n: &crate::node::Node| matches!(n.body, Body::Recall { .. });
    nodes.iter().any(|n| recall(n) || foreign(store, n))
        || nodes[from..].iter().any(|n| not_said_here(store, n))
        || outside_viewed(store, turn, &nodes, None)
}

/// [`outside_admitted`], of what came since the message that opened the current exchange, for one use alone: his whole
/// newest message added to a task (`words.rs`). What the conversation held before it does not count, nor does a view's
/// piece of an exchange that had ended by then ([`ended_before`]); everything from it on counts as strictly as there, and
/// so does anything, however old, that cannot be read. Counted from the exchange's opening and not from a later message of
/// his in it, since a page read between the two is one this very turn read.
pub fn outside_since(
    store: &crate::store::Store,
    session: &str,
    turn: &str,
    ex: Option<&crate::exchange::Exchange>,
) -> bool {
    let Some((nodes, from)) = read_from(store, session, ex) else {
        return true;
    };
    let since = &nodes[from..];
    (since.iter()).any(|n| foreign(store, n) || not_said_here(store, n))
        || outside_viewed(store, turn, &nodes, Some(nodes[from].created_at_ms))
}

/// The transcript, read strictly, and where in it the current exchange opens; none where either cannot be read.
fn read_from(
    store: &crate::store::Store,
    session: &str,
    ex: Option<&crate::exchange::Exchange>,
) -> Option<(Vec<crate::node::Node>, usize)> {
    let ask = ex.and_then(|e| e.ask.as_deref())?;
    let nodes = strict_transcript(store, session).ok()?;
    let from = nodes.iter().position(|n| n.id == ask)?;
    Some((nodes, from))
}

/// `node` carries the owner's mark, in person.
fn his(store: &crate::store::Store, node: &str) -> bool {
    matches!(crate::exchange::mark(store, node),
        Ok(Some(m)) if m.in_person && m.person().as_deref() == Some(crate::exchange::OWNER))
}

/// `n`, wherever it stands in the transcript, came from outside or from anyone but the owner in person.
fn foreign(store: &crate::store::Store, n: &crate::node::Node) -> bool {
    match &n.body {
        Body::UserMessage { .. } => match n.origin {
            Origin::Operator => !his(store, &n.id),
            Origin::Harness => n.author.as_deref().is_some_and(|a| a.starts_with("task:")),
            _ => true,
        },
        Body::ToolResult { .. } => crate::external::is_outside(n),
        Body::AssistantMessage { .. } | Body::ToolCall { .. } | Body::Summary { .. } => false,
        Body::Recall { items, .. } => items.iter().any(|i| !own_source(store, &i.node_id)),
        _ => true,
    }
}

/// `n`, in the current exchange, is neither his message, nor Theseus's reply or call, nor a result, nor a recall of
/// nothing but these ([`own_source`]).
fn not_said_here(store: &crate::store::Store, n: &crate::node::Node) -> bool {
    match &n.body {
        Body::UserMessage { .. } => n.origin != Origin::Operator || !his(store, &n.id),
        Body::AssistantMessage { .. } | Body::ToolCall { .. } | Body::ToolResult { .. } => false,
        Body::Recall { items, .. } => items.iter().any(|i| !own_source(store, &i.node_id)),
        _ => true,
    }
}

/// A source a recall showed: it reads, and it is his marked message,
/// Theseus's own reply or call, or a result not marked as outside.
fn own_source(store: &crate::store::Store, node: &str) -> bool {
    match store.get_node(node) {
        Ok(Some((_, n))) => match &n.body {
            Body::UserMessage { .. } => n.origin == Origin::Operator && his(store, &n.id),
            Body::AssistantMessage { .. } | Body::ToolCall { .. } => true,
            Body::ToolResult { .. } => !crate::external::is_outside(&n),
            _ => false,
        },
        _ => false,
    }
}

/// A session's transcript as the model is shown it (`Store::transcript`: a
/// fork's inherited prefix, then its own nodes), read strictly: a record the
/// index lists that cannot be read, or a node that does not decode, fails
/// the read, where the transcript's own read skips the one and shows the
/// other as a harness note.
pub fn strict_transcript(
    store: &crate::store::Store,
    session: &str,
) -> anyhow::Result<Vec<crate::node::Node>> {
    use theseus_store::kinds::NODE;
    let mut chain = Vec::new();
    let mut through = u64::MAX;
    let mut at = crate::fork::origin_of(store, session)?;
    while let Some(o) = at {
        anyhow::ensure!(chain.len() < 64, "a chain of forks too deep to read");
        through = through.min(o.position);
        at = crate::fork::origin_of(store, &o.session)?;
        chain.push((o.session, through));
    }
    chain.reverse();
    chain.push((session.to_string(), u64::MAX));
    let mut nodes = Vec::new();
    for (s, through) in chain {
        for r in store.inner().scan_scope_strict(&s, 0, usize::MAX)? {
            if r.kind == NODE && r.position <= through {
                nodes.push(store.node_cache().decode(&r.payload)?);
            }
        }
    }
    Ok(nodes)
}

/// `task.carried.<turn>`: the turn's requests carry a block its transcript
/// and its view do not show, whose source is not proven here (the place
/// digest, the place's last words).
pub const CARRIED_PREFIX: &str = "task.carried.";

/// Latch, for `turn`, that its requests carry such a block: written at once,
/// when the turn takes the block, before any request carries it. False when
/// it could not be written; the caller then attaches nothing, so a block is
/// never carried without its latch.
pub fn latch(store: &crate::store::Store, turn: &str) -> bool {
    let key = format!("{CARRIED_PREFIX}{turn}");
    let written =
        NewRecord::json(kinds::META, Some(&key), &true).and_then(|r| store.append(&[r]).map(drop));
    if let Err(e) = &written {
        tracing::warn!(turn, error = %format!("{e:#}"), "a carried block's latch was not written; the block is left out");
    }
    written.is_ok()
}

/// [`latch`], once for the turn: true when it is latched already (or the
/// latch cannot be read, which the checks read as carried too).
pub fn latch_once(store: &crate::store::Store, turn: &str) -> bool {
    carried_in(store, turn) || latch(store, turn)
}

/// Whether `turn` carried such a block, read from its latch: what the turn
/// actually attached, not the thread board as it stands now (a thread retired
/// and opened again mid-turn leaves the board, and the block was attached
/// all the same). A latch that cannot be read counts as carried.
pub fn carried_in(store: &crate::store::Store, turn: &str) -> bool {
    !matches!(
        store.get_meta::<bool>(&format!("{CARRIED_PREFIX}{turn}")),
        Ok(None)
    )
}

/// [`carried_in`] for the call `tc` runs: read at the gate and again under
/// the task's lock (both build [`super::words::Records::of`]).
pub fn carried(tc: &TurnCtx<'_>) -> bool {
    carried_in(tc.store, tc.turn_id)
}

/// The turn's `thread.routed` row gave it the place's last words, as the
/// ledger tells it; an index that cannot answer cannot prove it did not.
/// The authorization checks read the turn's latch ([`carried_in`]).
pub fn tailed(store: &crate::store::Store, session: &str, turn: &str) -> bool {
    use theseus_protocol::LedgerKind;
    use theseus_store::pages::ledger_kind_session;
    use theseus_store::{Page, Store as _};
    let page = Page {
        kind: theseus_store::kinds::LEDGER,
        tags: vec![ledger_kind_session(
            LedgerKind::ThreadRouted.as_str(),
            session,
        )],
        limit: 64,
        ..Page::default()
    };
    // An index still being built cannot prove there was no tail.
    let Ok(Some(got)) = store.inner().page(&page) else {
        return true;
    };
    got.records
        .iter()
        .any(|r| match r.decode::<crate::ledger::LedgerRow>() {
            Ok(row) => row.turn_id.as_deref() == Some(turn) && !row.data["tail"].is_null(),
            Err(_) => true,
        })
}

/// A piece of a view the turn was built from that came from outside or from
/// another person, read completely: every view the turn's index names, and
/// the view of every compilation of the turn's own replies that was
/// assembled as a view, must read; a missing or corrupt one counts as
/// outside. A turn of a place not set to `view` has no view, and its inputs
/// are its transcript. With `before`, a piece of what had ended by then is not
/// counted ([`ended_before`]).
fn outside_viewed(
    store: &crate::store::Store,
    turn: &str,
    nodes: &[crate::node::Node],
    before: Option<u64>,
) -> bool {
    use crate::view::record::{read, ViewOfTurn, SEP, VIEW_TURN_PREFIX};
    use crate::view::Author;
    let prefix = format!("{VIEW_TURN_PREFIX}{turn}{SEP}");
    let Ok(index) =
        store
            .inner()
            .first_with_prefix_strict(theseus_store::kinds::META, &prefix, usize::MAX)
    else {
        return true;
    };
    let mut wanted: Vec<String> = Vec::new();
    for r in index {
        match r.decode::<ViewOfTurn>() {
            Ok(o) => wanted.push(o.compilation),
            Err(_) => return true,
        }
    }
    let replies = nodes.iter().filter(|n| n.turn_id.as_deref() == Some(turn));
    for n in replies {
        let Body::AssistantMessage {
            compilation_id: Some(c),
            ..
        } = &n.body
        else {
            continue;
        };
        if wanted.contains(c) {
            continue;
        }
        match store.get_compilation(c) {
            Ok(Some(comp)) if comp.strategy == crate::compiler::view::STRATEGY => {
                wanted.push(c.clone())
            }
            Ok(Some(_)) => {}
            _ => return true,
        }
    }
    wanted.iter().any(|c| match read(store, c) {
        Ok(Some(v)) => v.shown.iter().any(|s| {
            (s.piece.marks.outside || s.piece.marks.author == Author::Other)
                && !before.is_some_and(|ms| ended_before(store, nodes, &s.piece, ms))
        }),
        _ => true,
    })
}

/// Everything `piece` shows was said and read by `ms`: it is an exchange, or a fold of them, and every one had ended, with
/// no outside result that came late to any. A task's card and a recalled note are read for the message, so never; nor is
/// what cannot be read whole.
fn ended_before(
    store: &crate::store::Store,
    nodes: &[crate::node::Node],
    piece: &crate::view::Piece,
    ms: u64,
) -> bool {
    use crate::view::Space;
    use std::collections::BTreeSet;
    let range = &piece.range;
    let shown = match range.space {
        Space::Folds { .. } => crate::ladder::fold::constituents(store, &piece.handle.0),
        // The view lays exchanges one by one; a run of them would not name those between its ends.
        Space::Exchanges { .. } if range.first.id == range.last.id => {
            let one = crate::exchange::exchange(store, &range.last.id);
            one.ok().flatten().map(|e| vec![e])
        }
        _ => None,
    };
    let Some(shown) = shown else {
        return false;
    };
    // What came late to an exchange of this session stands in its transcript after his message, and is counted there. What a
    // fork inherited is as it was at the fork: what came to it later stands in the session it is from.
    let own = nodes.last().map(|n| n.session_id.as_str());
    let here: BTreeSet<&str> = (nodes.iter().filter(|n| Some(n.session_id.as_str()) == own))
        .filter_map(|n| n.turn_id.as_deref())
        .collect();
    let elsewhere = || (shown.iter()).filter(|e| !here.contains(e.turn_id.as_str()));
    let turns: BTreeSet<&str> = elsewhere().map(|e| e.turn_id.as_str()).collect();
    let sessions: BTreeSet<&str> = elsewhere().map(|e| e.session_id.as_str()).collect();
    let of = |n: &crate::node::Node| n.turn_id.as_deref().is_some_and(|t| turns.contains(t));
    let late = |n: &crate::node::Node| of(n) && n.created_at_ms >= ms && foreign(store, n);
    (shown.iter()).all(|e| e.end_ms.is_some_and(|end| end <= ms))
        && (sessions.into_iter())
            .all(|s| strict_transcript(store, s).is_ok_and(|nodes| !nodes.iter().any(late)))
}

/// Whether the ladder lets `pack`, the version of `task_words` that judged,
/// act for `session` NOW: its rows
/// read from the store at this moment and folded, so a rollback or an `off`
/// written since the judgment was asked takes the act back. A row that
/// cannot be read is no permission.
pub fn acts_now(store: &crate::store::Store, session: &str, pack: &str) -> bool {
    use crate::judge::ladder::{fold, given_of, scope};
    // Strictly: a rollback row that cannot be read is no permission, never
    // a row skipped.
    let Ok(records) = store.inner().scan_scope_strict(&scope(pack), 0, usize::MAX) else {
        return false;
    };
    let mut rows = Vec::new();
    for r in records {
        let Ok(row) = r.decode::<crate::ledger::LedgerRow>() else {
            return false;
        };
        if row.kind != theseus_protocol::LedgerKind::PackMode.as_str() {
            continue;
        }
        let Ok(mut m) = serde_json::from_value::<theseus_protocol::packs::PackModeRow>(row.data)
        else {
            return false;
        };
        if m.pack == pack {
            m.position = r.position;
            m.at_unix_ms = row.at_unix_ms;
            rows.push(m);
        }
    }
    let s = fold(
        crate::judge::wired_mode(pack),
        &rows,
        theseus_protocol::now_unix_ms(),
    );
    given_of(s.rung.acts_as(), s.share, pack, session).on()
}

/// Theseus's own check flagged what the session read as steering it; a
/// session record that cannot be read counts as flagged.
pub fn steered(store: &crate::store::Store, session: &str) -> bool {
    match store.get_session::<crate::session::SessionRecord>(session) {
        Ok(Some(s)) => s.data.as_ref().is_some_and(|d| d.frozen()),
        Ok(None) => false,
        Err(_) => true,
    }
}

#[cfg(test)]
#[path = "tests_judged.rs"]
mod tests;

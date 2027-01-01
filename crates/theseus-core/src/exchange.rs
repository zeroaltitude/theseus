//! Exchanges, touches and the owner's mark (issue 44, step 1; the design note
//! is `docs/design/exchanges.md`): small records written beside the
//! conversation, never in it, so that later steps have something true to
//! read. Nothing here is sent to a model, and nothing here decides who may
//! act: the mark records what `places::owner_in_person_of` said, it asks
//! nothing new of it.
//!
//! - **The owner's mark** (`said.<node>`): for each person's message, whether
//!   the owner's in-person rule held for it, whether a chat author holds an
//!   owner handle, what the daemon could tell of the process behind it
//!   (`Peer`), and the place it arrived in, taken before thread routing can
//!   send it elsewhere. Written as the message's node is, never after: a
//!   restart forgets the live proof, and an old message cannot be marked.
//! - **An exchange** (`exchange.<turn>`): one turn of a conversation's place,
//!   from what opened it to its last reply, by node ids, never by text. Its
//!   opening half rides the turn's first frames, so a message still being
//!   answered is found at once; its end rides the turn's last frame, as the
//!   same key again.
//! - **A touch** (`touch.<root>␁<newest first>␁<turn>`): "this exchange touched
//!   this root". The time is inverted in the key, so the newest `n` of a root
//!   are the first `n` keys of its prefix (`Store::first_with_prefix`).
//! - **The measuring row** (`context.turn`, [`ledger`]): one per turn in a
//!   private place, ids, kinds and counts only.
//!
//! All of it rides frames the turn writes anyway (`Store::defer`): a turn
//! writes no frame more for it. New META families need no store-format step;
//! no field is added to any stored record.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use theseus_store::{kinds, NewRecord, Store as _};

use crate::approval::Surface;
use crate::node::Node;
use crate::peer_proc::{self, Behind};
use crate::store::Store;

pub mod cause;
pub mod given;
mod last_said;
pub mod ledger;
pub mod rebuild;

/// The owner's mark of a node: `said.<node id>`.
pub const SAID_PREFIX: &str = "said.";
/// An exchange: `exchange.<turn id>`.
pub const EXCHANGE_PREFIX: &str = "exchange.";
/// A touch: `touch.<root>␁<u64::MAX - ms, 20 digits>␁<turn id>`.
pub const TOUCH_PREFIX: &str = "touch.";
/// Between a touch key's parts: no root holds it.
pub(crate) const SEP: char = '\u{1}';
/// A thing's term longer than this is not a root (a key stays small).
const THING_MAX: usize = 200;

/// What the daemon could tell of the process behind an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Peer {
    /// The terminal with no agent on its process chain, or the web UI's page
    /// with none: a person at this machine, by the light guard of `peer_proc`.
    Person,
    /// An agent host on the process chain (`[policy] agent_processes`).
    Agent,
    /// A process under the daemon itself: a job a turn ran.
    Job,
    /// No controlling terminal: a service, a cron, a gateway's exec.
    NoTerminal,
    /// The process could not be read.
    Untraced,
    /// A chat transport, which names its author itself.
    Transport,
    /// A surface with no process to read (MCP, a connection no listener named).
    Unknown,
}

impl Peer {
    /// The class of `behind`, on `surface`: `peer_proc`'s own names.
    pub fn of(surface: Surface, behind: &Behind) -> Self {
        match (surface, behind) {
            (Surface::Discord, _) => Peer::Transport,
            (Surface::Cli | Surface::Web, Behind::Owner) => Peer::Person,
            (Surface::Cli | Surface::Web, Behind::Agent(name)) => match name.as_str() {
                peer_proc::JOB => Peer::Job,
                peer_proc::NO_TERMINAL => Peer::NoTerminal,
                peer_proc::UNTRACED => Peer::Untraced,
                _ => Peer::Agent,
            },
            _ => Peer::Unknown,
        }
    }
}

/// The owner's mark of one message (`said.<node>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerMark {
    /// The message's node.
    pub node: String,
    /// `places::owner_in_person_of` held for it: the owner, in person.
    pub in_person: bool,
    /// On a chat transport, whether its author holds an owner handle; none
    /// on the owner's own surfaces.
    pub owner_handle: Option<bool>,
    pub peer: Peer,
    /// The agent `peer_proc` named, when it named one.
    pub agent: Option<String>,
    /// `cli`, `web`, `discord`, `voice`, `mcp`.
    pub surface: String,
    /// Where it arrived ([`place_of`]), before any thread routing.
    pub place: String,
    /// The place's own session it arrived at, and the one it ran in (a
    /// thread's, when routing took it).
    pub arrived_session: String,
    pub ran_session: String,
    /// Its chat author's id (`discord:<id>`), when a transport named one.
    pub author: Option<String>,
    pub at_ms: u64,
}

impl OwnerMark {
    /// The person of the message: `owner` when the mark proves it, a chat
    /// author by id otherwise, none for a process that is no person.
    pub fn person(&self) -> Option<String> {
        if self.in_person || self.owner_handle == Some(true) {
            return Some(OWNER.into());
        }
        match self.peer {
            Peer::Transport => self.author.clone(),
            _ => None,
        }
    }
}

/// `n` with its author as a text for a model names him: the owner where he typed it himself and its author is only a
/// connection's label (`sock#14`), which names nobody and reads as a stranger's. Its mark says so, never a guess: what
/// an agent or a script sent from the same terminal keeps its author.
pub(crate) fn as_read<'a>(store: &Store, n: &'a Node) -> Cow<'a, Node> {
    let labelled = n
        .author
        .as_deref()
        .is_some_and(crate::started::is_connection);
    let mark = labelled
        .then(|| mark(store, &n.id).ok().flatten())
        .flatten();
    match mark.filter(|m| m.in_person) {
        Some(m) => {
            let at = crate::approval::display_name(&m.surface);
            Cow::Owned(Node {
                author: Some(format!("the owner, at the {at}")),
                ..n.clone()
            })
        }
        None => Cow::Borrowed(n),
    }
}

/// The owner as a person root.
pub const OWNER: &str = "owner";

/// The place a message arrived in: its binding's target, else this machine
/// (`local`) in the directory the session works in.
pub fn place_of(binding: Option<&str>, dir: Option<&str>) -> String {
    match (binding, dir) {
        (Some(b), _) => b.to_string(),
        (None, Some(d)) => format!("local:{d}"),
        (None, None) => "local".into(),
    }
}

/// What opened an exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Opener {
    /// A typed message (whose, the mark says).
    Message,
    /// An MCP server's prompt the owner ran.
    Prompt,
    /// A wake that came due.
    Wake,
    /// A task's report.
    Report,
    /// The driver's continuation: a late result, a job's end.
    Continuation,
    /// Not known: an exchange rebuilt from nodes that said nothing of it.
    Unknown,
}

/// One exchange (`exchange.<turn>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exchange {
    pub turn_id: String,
    pub session_id: String,
    /// [`place_of`]; `unknown` for history no record proves.
    pub place: String,
    /// The place's class was private for this turn.
    pub private: bool,
    pub opened_by: Opener,
    /// [`OwnerMark::person`], or what the rebuild proved.
    pub person: Option<String>,
    pub start_ms: u64,
    /// None while it is still being answered.
    pub end_ms: Option<u64>,
    /// The message that opened it, and the final reply, by node id.
    pub ask: Option<String>,
    pub reply: Option<String>,
    /// Every message of the person's in it, steers included, in order.
    pub messages: Vec<String>,
    /// How it ended (`end_turn`, `stopped`, …).
    pub stop: Option<String>,
    /// Written by `exchange.rebuild` from the nodes, not as it happened.
    pub rebuilt: bool,
}

/// A root an exchange touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root<'a> {
    Place(&'a str),
    Person(&'a str),
    /// A term of the index's extractor, `type:value`.
    Thing(&'a str),
}

impl Root<'_> {
    pub fn key(&self) -> String {
        match self {
            Root::Place(p) => format!("place:{p}"),
            Root::Person(p) => format!("person:{p}"),
            Root::Thing(t) => format!("thing:{t}"),
        }
    }
}

/// One touch's value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Touch {
    pub exchange: String,
    pub session_id: String,
    pub at_ms: u64,
}

fn touch_key(root: &str, at_ms: u64, turn: &str) -> String {
    format!(
        "{TOUCH_PREFIX}{root}{SEP}{:020}{SEP}{turn}",
        u64::MAX - at_ms
    )
}

/// The touch of `root` by exchange `turn` at `at_ms`, as a record; none for a
/// thing's term too long to be a key.
pub fn touch(root: Root<'_>, turn: &str, session: &str, at_ms: u64) -> Option<NewRecord> {
    let named = match root {
        Root::Thing(t) => t.len() > THING_MAX || t.contains(SEP),
        Root::Place(p) | Root::Person(p) => p.contains(SEP),
    };
    if named || turn.contains(SEP) {
        REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return None;
    }
    let value = Touch {
        exchange: turn.into(),
        session_id: session.into(),
        at_ms,
    };
    NewRecord::json(
        kinds::META,
        Some(&touch_key(&root.key(), at_ms, turn)),
        &value,
    )
    .ok()
}

/// Whether `root` holds a touch of exchange `turn` keyed at `at_ms`: one read of one key, no range.
pub fn touched(store: &Store, root: Root<'_>, at_ms: u64, turn: &str) -> anyhow::Result<bool> {
    Ok(store
        .get_meta::<Touch>(&touch_key(&root.key(), at_ms, turn))?
        .is_some())
}

/// The WAL position of `root`'s touch by exchange `turn` keyed at `at_ms`, if one is on record: written as the
/// exchange began (in the frame of its start), so a live exchange's nodes are all at or after it but its message's
/// (`history_tool::raw`, issue 110). A rebuilt exchange's touch was written by the rebuild, after them all.
pub fn touch_position(
    store: &Store,
    root: Root<'_>,
    at_ms: u64,
    turn: &str,
) -> anyhow::Result<Option<u64>> {
    Ok(store
        .inner()
        .latest_by_key(kinds::META, &touch_key(&root.key(), at_ms, turn))?
        .map(|r| r.position))
}

/// Touches refused because their root or turn holds the key's separator
/// (and so could be read as another root's), since this process started.
static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many touches were refused for a separator in their root or turn.
pub fn refused_touches() -> u64 {
    REFUSED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether `key`, under `prefix` (a root's own), is that root's: the rest is
/// exactly the time and the turn. A key of a root whose name extends this
/// one's past a separator (written before such names were refused) is not.
fn of_root(key: &str, prefix: &str) -> bool {
    let Some(rest) = key.strip_prefix(prefix) else {
        return false;
    };
    match rest.split_once(SEP) {
        Some((time, turn)) => {
            time.len() == 20 && time.bytes().all(|b| b.is_ascii_digit()) && !turn.contains(SEP)
        }
        None => false,
    }
}

/// The first `limit` touches of `root`'s own keys from `from` on, in key order
/// (newest first): keys of a root that merely shares the prefix are skipped,
/// and the read goes on past them.
fn own(
    store: &Store,
    root: Root<'_>,
    from: Option<&str>,
    limit: usize,
) -> anyhow::Result<Vec<Touch>> {
    let prefix = format!("{TOUCH_PREFIX}{}{SEP}", root.key());
    let mut from = from.map_or_else(|| prefix.clone(), str::to_string);
    let mut out = Vec::new();
    while out.len() < limit {
        let want = limit - out.len();
        let got = store
            .inner()
            .first_with_prefix_from(kinds::META, &prefix, &from, want)?;
        for r in &got {
            let key = r.key.as_deref().unwrap_or("");
            if of_root(key, &prefix) {
                out.push(r.decode()?);
            }
        }
        match got.last().and_then(|r| r.key.as_deref()) {
            Some(last) if got.len() == want => from = format!("{last}\u{0}"),
            _ => break,
        }
    }
    Ok(out)
}

/// The newest `limit` touches of `root`, newest first: one read of the
/// index's first keys under its prefix, whatever its history.
pub fn newest(store: &Store, root: Root<'_>, limit: usize) -> anyhow::Result<Vec<Touch>> {
    own(store, root, None, limit)
}

/// The newest `limit` touches of `root` strictly older than `before_ms`,
/// newest first: the next page back through its timeline, one bounded read
/// from the key that time sorts to.
pub fn newest_before(
    store: &Store,
    root: Root<'_>,
    before_ms: u64,
    limit: usize,
) -> anyhow::Result<Vec<Touch>> {
    let prefix = format!("{TOUCH_PREFIX}{}{SEP}", root.key());
    // Past every key of `before_ms` itself: its time, then a byte above `SEP`.
    let from = format!("{prefix}{:020}\u{2}", u64::MAX - before_ms);
    own(store, root, Some(&from), limit)
}

/// Touches strictly past this full ordered key, including the remaining timestamp ties.
pub fn newest_after_touch(
    store: &Store,
    root: Root<'_>,
    after: &Touch,
    limit: usize,
) -> anyhow::Result<Vec<Touch>> {
    let from = format!(
        "{}\u{0}",
        touch_key(&root.key(), after.at_ms, &after.exchange)
    );
    own(store, root, Some(&from), limit)
}

/// Page strictly after one touch in index order: descending time, ascending id.
/// Unlike `newest_after_touch`, an empty id skips the entire timestamp for age bands.
pub fn newest_before_exchange(
    store: &Store,
    root: Root<'_>,
    before_ms: u64,
    turn: &str,
    limit: usize,
) -> anyhow::Result<Vec<Touch>> {
    if turn.is_empty() {
        return newest_before(store, root, before_ms, limit);
    }
    let from = format!("{}\u{0}", touch_key(&root.key(), before_ms, turn));
    own(store, root, Some(&from), limit)
}

/// Every place with a touch, in key order ([`roots`]).
pub fn places(store: &Store) -> anyhow::Result<Vec<String>> {
    roots(store, Root::Place(""))
}

/// Every person with a touch, by the name each was touched under, in key order ([`roots`]).
pub fn persons(store: &Store) -> anyhow::Result<Vec<String>> {
    roots(store, Root::Person(""))
}

/// Every root of `kind`'s kind with a touch (its own name is not read), in key order: the first key under the
/// kind's prefix names one, then a seek past that root's own keys (its name, then a byte above `SEP`) finds
/// the next, so a root costs one record read whatever its history, and one whose name extends another's
/// (`local:/a`, `local:/ab`) is found as its own.
fn roots(store: &Store, kind: Root<'_>) -> anyhow::Result<Vec<String>> {
    let prefix = format!("{TOUCH_PREFIX}{}", kind.key());
    let (mut from, mut out) = (prefix.clone(), Vec::new());
    loop {
        let got = store
            .inner()
            .first_with_prefix_from(kinds::META, &prefix, &from, 1)?;
        let Some(key) = got.first().and_then(|r| r.key.as_deref()) else {
            return Ok(out);
        };
        let rest = &key[prefix.len()..];
        from = match rest.split_once(SEP) {
            Some((root, _)) => {
                out.push(root.to_string());
                format!("{prefix}{root}\u{2}")
            }
            None => format!("{key}\u{0}"),
        };
    }
}

/// An exchange's record.
pub fn exchange_record(e: &Exchange) -> anyhow::Result<NewRecord> {
    NewRecord::json(
        kinds::META,
        Some(&format!("{EXCHANGE_PREFIX}{}", e.turn_id)),
        e,
    )
}

/// The exchange of turn `turn`, as last written.
pub fn exchange(store: &Store, turn: &str) -> anyhow::Result<Option<Exchange>> {
    store.get_meta(&format!("{EXCHANGE_PREFIX}{turn}"))
}

/// A node's mark, if it was marked.
pub fn mark(store: &Store, node: &str) -> anyhow::Result<Option<OwnerMark>> {
    store.get_meta(&format!("{SAID_PREFIX}{node}"))
}

/// The key of the record that an MCP prompt's turn was the owner's own choice (issue 76): written
/// in the frame of the prompt's input when `Core::owner_prompt` held at its submission, so a call
/// the turn made and the owner approved later is judged by it too. No record: someone else's prompt.
pub const PROMPT_OWNER_PREFIX: &str = "prompt_owner.";

/// The record that turn `turn`'s prompt was the owner's own choice.
pub fn prompt_owner_record(turn: &str) -> anyhow::Result<NewRecord> {
    NewRecord::json(
        kinds::META,
        Some(&format!("{PROMPT_OWNER_PREFIX}{turn}")),
        &true,
    )
}

/// Whether turn `turn`'s prompt was the owner's own choice ([`prompt_owner_record`]).
pub fn prompt_owned(store: &Store, turn: &str) -> bool {
    let key = format!("{PROMPT_OWNER_PREFIX}{turn}");
    store.get_meta::<bool>(&key).ok().flatten() == Some(true)
}

/// Whether turn `turn` is another participant's (issue 76). It is when:
/// - the message that opened it (`opened`, that submission's own mark) or one that joined it while
///   it ran (the marks beside `nodes`) is another's: a chat author by id who is not the owner
///   (another agent's bot, or a guest), or a job's (a job's `theseus ask` is never the owner's own
///   word, whoever's turn started the job);
/// - its input is an MCP prompt (the server's words, origin `mcp`, no mark) that the owner did not
///   choose himself ([`prompt_owned`]): a job's, a guest's, an agent's;
/// - it has no input of its own (a wake's, a report's, a job's continuation) and the conversation's
///   last input is another's: a person's message by its mark, or a prompt the owner did not choose
///   (so a wake a bot's message or a job's prompt had set never acts as the owner's, a fresh
///   conversation a job's prompt opened included). A prompt he chose stands for its own turn alone:
///   the look-back passes over it to the input before.
///
/// The acts that need the owner's own turn refuse in one.
pub fn others_in(
    store: &Store,
    nodes: &[(u64, crate::stub::Stub)],
    turn: &str,
    opened: Option<&OwnerMark>,
) -> bool {
    if opened.is_some_and(other_mark) {
        return true;
    }
    let mine = |n: &crate::stub::Stub| n.turn_id.as_deref() == Some(turn);
    let inputs = nodes.iter().map(|(_, n)| n).filter(|n| is_input(n));
    let mut this_turn = inputs.clone().filter(|n| mine(n)).peekable();
    if this_turn.peek().is_some() {
        // Its own input: another's when any of it is, a prompt he did not choose whatever joined it.
        return this_turn.any(|n| others_node(store, n));
    }
    // None: the conversation's last input, read from the end, past the prompts he chose.
    inputs
        .rev()
        .find(|n| !his_prompt(store, n))
        .is_some_and(|n| others_node(store, n))
}

/// Whether another participant's input came after position `after` of the transcript (issue 91): a
/// person's message by its mark, a prompt he did not choose, or the input that opened the turn now
/// (`opened`). It is the question a call already approved asks again where it runs: what was true
/// when the owner approved it stays true, and what came since is read alone, with no look-back to
/// the input before the call.
pub fn others_after(
    store: &Store,
    nodes: &[(u64, crate::stub::Stub)],
    after: u64,
    opened: Option<&OwnerMark>,
) -> bool {
    opened.is_some_and(other_mark)
        || nodes
            .iter()
            .filter(|(p, n)| *p > after && is_input(n))
            .any(|(_, n)| others_node(store, n))
}

/// A message's mark is another participant's: a job's, a chat author who is not the owner, or a
/// chat transport's message whose author is not named (issue 91: a coalesced batch of several
/// people's messages, or a call's mixed speakers, carry no one author, and what cannot be shown to
/// be the owner's is not).
pub(crate) fn other_mark(m: &OwnerMark) -> bool {
    m.peer == Peer::Job
        || match m.person() {
            Some(p) => p != OWNER,
            None => m.peer == Peer::Transport,
        }
}

/// A person's message or an MCP prompt.
fn is_input(n: &crate::stub::Stub) -> bool {
    use crate::node::Origin;
    n.kind == crate::stub::Kind::UserMessage && matches!(n.origin, Origin::Operator | Origin::Mcp)
}

/// A prompt he chose himself (its record, written at its submission).
fn his_prompt(store: &Store, n: &crate::stub::Stub) -> bool {
    n.origin == crate::node::Origin::Mcp
        && n.turn_id.as_deref().is_some_and(|t| prompt_owned(store, t))
}

/// Another's input: a person's message by its mark, a prompt by whether he chose it.
fn others_node(store: &Store, n: &crate::stub::Stub) -> bool {
    match n.origin {
        crate::node::Origin::Mcp => !his_prompt(store, n),
        // A mark that cannot be read is not shown to be the owner's.
        _ => match mark(store, &n.id) {
            Ok(m) => m.is_some_and(|m| other_mark(&m)),
            Err(_) => true,
        },
    }
}

/// A mark's record.
pub fn mark_record(m: &OwnerMark) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&format!("{SAID_PREFIX}{}", m.node)), m)
}

/// The places whose last reply's things are kept for the next row, at most.
const REPLIES_KEPT: usize = 256;

/// The touches of `terms`, the things an exchange's words name, keyed at the
/// exchange's start: an ask and a reply that name one thing make one touch.
pub fn thing_touches(terms: &[String], turn: &str, session: &str, start_ms: u64) -> Vec<NewRecord> {
    terms
        .iter()
        .filter_map(|t| touch(Root::Thing(t), turn, session, start_ms))
        .collect()
}

/// A reply's things by kind, with the exchange that made them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyThings {
    pub turn: String,
    pub start_ms: u64,
    pub counts: BTreeMap<String, u64>,
}

/// The counts each place's last reply's naming told, by place.
pub type Replies = Arc<Mutex<HashMap<String, ReplyThings>>>;

/// What the turns share of their exchanges: each place's last reply's
/// things by kind, for the next row's `reply_things`. Small and bounded; a
/// restart loses only counts, never a touch (each naming writes its own).
#[derive(Default)]
pub struct Board {
    replies: Replies,
}

impl Board {
    /// The handle a naming task keeps its counts through.
    pub fn replies(&self) -> Replies {
        self.replies.clone()
    }

    /// `place`'s last reply's things, taken, when they are `preceding`'s
    /// (the exchange before the one asking); any other's are dropped.
    pub fn take_reply(
        &self,
        place: &str,
        preceding: Option<&str>,
    ) -> Option<BTreeMap<String, u64>> {
        let r = self
            .replies
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(place)?;
        (Some(r.turn.as_str()) == preceding).then_some(r.counts)
    }
}

/// Keep `r` as `place`'s last reply's things, unless a newer exchange's are
/// kept already: namings can finish in any order.
pub fn put_reply(replies: &Mutex<HashMap<String, ReplyThings>>, place: &str, r: ReplyThings) {
    let mut m = replies.lock().unwrap_or_else(|e| e.into_inner());
    if m.get(place).is_some_and(|old| old.start_ms > r.start_ms) {
        return;
    }
    if m.len() >= REPLIES_KEPT && !m.contains_key(place) {
        m.clear();
    }
    m.insert(place.into(), r);
}

/// The most of a message or reply the index is asked to name things in,
/// live and in the rebuild alike.
pub const THINGS_TEXT: usize = 64 * 1024;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cause;
#[cfg(test)]
mod tests_report;

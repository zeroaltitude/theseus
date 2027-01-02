//! Other Theseus servers that this one is paired with (374): who they are, what is kept of them, and how two come to be paired.
//! `docs/design/partners.md` has the why; the line itself is `theseus_mcp::link`, and the network's side is [`line`].
//!
//! - **A record is a fingerprint and, if there is one, an address to try.** Nothing says who calls whom, or who can be reached: that is
//!   for the network to say, each time. What is known of a connection ([`Seen`]) is what was seen, in memory.
//! - **Two become partners only when both owners have said so**, the one that was asked first. Until then there is one [`Open`]
//!   request, in memory; a no, a break or ten minutes leave nothing.
//! - **A partner is a shared place** ([`target`]): a talk with one has `partner:<id>` as its place from the frame that opens it, so the
//!   place rule's answer for a place it does not know holds everywhere that asks: no files, no commands. What every other turn is told
//!   of the owner, it is not (`turn::partner_step`), and a call that would ask him is refused ([`refuses`]).
//! - **Its words are another's**, never the owner's (`rpc::partners`), and it has so many dollars a day.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_kernel::{usd_to_micros, Micros};
use theseus_mcp::link::{Link, Me};
use theseus_protocol::partners::{PartnerAsked, PartnerInfo, PartnerMessage, PartnerSaid};
use theseus_store::{kinds, NewRecord, Store as _};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::fact::partners::{PartnerCall, PartnerEnded};
use crate::fact::{self, Fact};
use crate::server_name;
use crate::Core;

pub(crate) mod line;
pub use line::start;

/// A partner's place, and the principal of its talks; and its record's key in the store.
pub const PREFIX: &str = "partner:";
const KEPT: &str = "partner.";
/// The last words that went between the two, but for its questions: by themselves, so that a question's cost does not write them again.
const WORDS: &str = "partners.words.";
/// Of what it left for the owner, a whole day's is kept; and of what Theseus and he said to it.
const LEFT: usize = 10;
const SAID: usize = 5;
/// What a partner's questions may cost a day, until its owner says otherwise.
const DAY_USD: f64 = 5.0;
/// Questions of one partner at once, and a minute.
const AT_ONCE: u32 = 2;
const A_MINUTE: usize = 30;
/// Less than this left of a day's money starts no question.
const LEAST: Micros = 50_000;
const HOUR_MS: u64 = 3_600_000;
const A_DAY_MS: u64 = 24 * HOUR_MS;

/// What is kept of a partner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The first 128 bits of its fingerprint: what it is called by in places, rows and keys. Who comes is held against all of it.
    pub id: String,
    pub sha256: String,
    /// Its ML-DSA key's hash: what a server at its address must show before it is told anything.
    pub key: String,
    /// What it calls itself.
    pub name: String,
    /// Where it is tried.
    pub address: Option<String>,
    pub paired_at_ms: u64,
    /// This server's own fingerprint when the two were paired: with another key it is another server, and paired with none.
    pub own: String,
    pub day_usd: f64,
    /// A question has gone over the line since the pairing, so the other one has its record too.
    pub proven: bool,
    /// What its questions cost on the last day it asked any.
    #[serde(default)]
    pub spent: (String, Micros),
    /// How many messages it left for the owner on the last day it left any.
    #[serde(default)]
    pub told: (String, u32),
    #[serde(default)]
    pub ended_at_ms: Option<u64>,
    /// Where it last came from, which keeps a place at the door for it after a restart too.
    #[serde(default)]
    pub from: Option<IpAddr>,
    /// When it last took another name.
    #[serde(default)]
    pub named_at_ms: Option<u64>,
}

impl Record {
    pub fn new(peer: &theseus_mcp::link::Peer, own: String, address: Option<String>) -> Self {
        let sha256 = hex::encode(peer.id);
        Self {
            id: short(&sha256),
            sha256,
            key: hex::encode(peer.key),
            name: peer.name.clone(),
            address,
            paired_at_ms: theseus_protocol::now_unix_ms(),
            own,
            day_usd: DAY_USD,
            proven: false,
            spent: Default::default(),
            told: Default::default(),
            ended_at_ms: None,
            from: None,
            named_at_ms: None,
        }
    }

    /// What is left of `day` for a new question, when those that run hold `held`; none when it is too little to begin with.
    fn left(&self, day: &str, held: Micros) -> Option<Micros> {
        let spent = if self.spent.0 == day { self.spent.1 } else { 0 };
        let all = usd_to_micros(self.day_usd);
        let left = all.saturating_sub(spent).saturating_sub(held);
        // Half a day's at most for one, so that a second can run beside it.
        (left >= LEAST).then(|| left.min(all / 2).max(LEAST))
    }
}

/// The id a whole fingerprint is called by.
pub fn short(sha256: &str) -> String {
    // plain cut: the first half of a hash, in hex.
    sha256.get(..32).unwrap_or(sha256).to_string()
}

/// The fingerprint in groups, as `identity` shows its own.
pub fn groups(id: &str) -> String {
    let all: Vec<&str> = (0..id.len() / 4).map(|n| &id[n * 4..n * 4 + 4]).collect();
    all.join(" ")
}

/// Who a partner's words are written down as, and what its place is called: never its bare name, which it chose itself.
pub fn said_by(name: &str) -> String {
    format!("partner {name}")
}

/// A partner's place, which its talks have and the rule for places knows as a shared one.
pub fn target(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// What became of the last tries, as seen by this daemon.
#[derive(Debug, Clone, Default)]
struct Seen {
    reached_ms: Option<u64>,
    failed: Option<(u64, String)>,
    from: Option<IpAddr>,
    /// When the owner was last told that two servers show its key.
    two_told: Option<u64>,
    /// When a new connection of one end took the place of its older one.
    pushed: VecDeque<u64>,
}

/// A standing connection.
#[derive(Clone)]
struct Up {
    link: Arc<Link>,
    since_ms: u64,
}

/// How it stands with the server about to be paired.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    Asked,
    TheirsYes,
    Done(Result<Box<Record>, String>),
}

/// The one server about to be paired: what is shown of it, where this owner's word goes, and how it stands.
struct Open {
    asked: PartnerAsked,
    word: mpsc::Sender<bool>,
    step: watch::Receiver<Step>,
}

#[derive(Default)]
struct Inner {
    open: Option<Open>,
    /// The last one that was, so that who asks late still hears how it ended.
    over: Option<Open>,
    up: BTreeMap<String, Up>,
    seen: BTreeMap<String, Seen>,
    tended: BTreeSet<String>,
    strangers: Strangers,
    /// Each partner's running questions, the money they hold, and when it asked in the last minute.
    runs: BTreeMap<String, (u32, Micros, VecDeque<u64>)>,
    refused: BTreeMap<&'static str, (u64, u32)>,
    listens: Option<Result<String, String>>,
}

/// The partners as the daemon has them at hand.
#[derive(Default)]
pub struct Board {
    me: OnceLock<Arc<Me>>,
    inner: Mutex<Inner>,
    /// Held while a record is read and written again, so that no change undoes another.
    book: Mutex<()>,
    /// Something changed: an address, an end, a connection, a request.
    changed: watch::Sender<u64>,
    stop: CancellationToken,
}

/// Servers nobody here knows, that asked to be paired: by where they came from, in memory.
#[derive(Debug, Default)]
struct Strangers(Vec<(IpAddr, u64, bool)>);

impl Strangers {
    /// Whether one from `ip` may ask now: three an hour, and none for an hour after a no; and ten an hour from everywhere. Each is a try at
    /// the six digits, whether or not it stays to the end, so this is asked before a number of this server's own goes out.
    fn may_ask(&mut self, ip: IpAddr, now: u64) -> bool {
        let ip = house(ip);
        self.0.retain(|(_, at, _)| at + HOUR_MS > now);
        let before: Vec<_> = self.0.iter().filter(|(i, ..)| *i == ip).collect();
        let all = self.0.iter().filter(|(.., no)| !no).count();
        let may = all < 10 && before.len() < 3 && !before.iter().any(|(.., no)| *no);
        if may {
            self.0.push((ip, now, false));
        }
        may
    }

    fn no(&mut self, ip: IpAddr, now: u64) {
        self.0.push((house(ip), now, true));
    }
}

/// An address as one house has it: a whole IPv6 network of 64 bits is one.
fn house(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let all = v6.to_bits() & !u128::from(u64::MAX);
            IpAddr::V6(all.into())
        }
        v4 => v4,
    }
}

/// Of two standing connections between the same two servers, whether the newer stays. Opened by different ends: the one that the lower
/// fingerprint opened. By the same end: the newer, since an end opens one only when it has none, so its older one is dead to it.
fn newer_stays(newer_opened_here: bool, older_opened_here: bool, lower_here: bool) -> bool {
    newer_opened_here == older_opened_here || newer_opened_here == lower_here
}

impl Board {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Who holds this changes what is kept of a partner.
    fn book(&self) -> MutexGuard<'_, ()> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn link_of(&self, id: &str) -> Option<Arc<Link>> {
        let inner = self.lock();
        let up = inner.up.get(id).filter(|u| u.link.is_up());
        up.map(|u| u.link.clone())
    }

    fn failed(&self, id: &str, why: &str) {
        let now = theseus_protocol::now_unix_ms();
        let mut inner = self.lock();
        inner.seen.entry(id.into()).or_default().failed = Some((now, why.into()));
    }

    /// A question may run: its hold, or why not. [`Board::ran`] gives the hold back, once the cost is written. `read` gives the record as
    /// it is now, under the lock: between that writing and that giving back, both count, and never neither.
    pub(crate) fn may_run(
        &self,
        read: impl FnOnce() -> Option<Record>,
        day: &str,
        now: u64,
    ) -> Result<Micros, &'static str> {
        let mut inner = self.lock();
        let r = read().ok_or("The two servers are not paired any more.")?;
        let (n, held, times) = inner.runs.entry(r.id.clone()).or_default();
        times.retain(|t| t + 60_000 > now);
        if *n >= AT_ONCE || times.len() >= A_MINUTE {
            return Err(
                "It has as many of your questions as it takes just now. Ask again in a minute.",
            );
        }
        let hold = r.left(day, *held).ok_or(
            "What your questions may cost there in a day is used up. It opens again after midnight there.",
        )?;
        times.push_back(now);
        (*n, *held) = (*n + 1, *held + hold);
        Ok(hold)
    }

    /// The hold of a question that has ended, its cost written before this.
    pub(crate) fn ran(&self, id: &str, hold: Micros) {
        if let Some((n, held, _)) = self.lock().runs.get_mut(id) {
            (*n, *held) = (n.saturating_sub(1), held.saturating_sub(hold));
        }
    }

    /// The server about to be paired, as far as it is shown.
    pub(crate) fn asked(&self) -> Option<PartnerAsked> {
        let inner = self.lock();
        let open = inner.open.as_ref()?;
        let theirs_yes = *open.step.borrow() == Step::TheirsYes;
        Some(PartnerAsked {
            theirs_yes,
            ..open.asked.clone()
        })
    }

    /// How it goes on with the request `ask`, and where this owner's word about it goes.
    pub(crate) fn open(&self, ask: &str) -> Option<(watch::Receiver<Step>, mpsc::Sender<bool>)> {
        let inner = self.lock();
        let mut all = inner.open.iter().chain(&inner.over);
        let open = all.find(|o| o.asked.ask == ask)?;
        Some((open.step.clone(), open.word.clone()))
    }

    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }
}

impl Core {
    /// This server's whole fingerprint; none without an identity.
    fn own_sha256(&self) -> Option<String> {
        let s = self.identity.get()?.identity.as_ref()?;
        Some(s.whole())
    }

    /// Every partner this server has, by name.
    pub(crate) fn partners(&self) -> Result<Vec<Record>> {
        let own = self.own_sha256().unwrap_or_default();
        let rows = self.store.inner().latest_with_prefix(kinds::META, KEPT)?;
        let mut all: Vec<Record> = rows.iter().filter_map(|r| r.decode().ok()).collect();
        all.retain(|r| r.ended_at_ms.is_none() && r.own == own);
        all.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        Ok(all)
    }

    pub(crate) fn partner(&self, id: &str) -> Option<Record> {
        let own = self.own_sha256()?;
        let r: Record = self.store.get_meta(&format!("{KEPT}{id}")).ok()??;
        (r.ended_at_ms.is_none() && r.own == own).then_some(r)
    }

    /// The partner a person calls `name`, or its id's beginning.
    pub(crate) fn partner_called(&self, name: &str) -> Result<Record, String> {
        let all = self.partners().map_err(|e| format!("{e:#}"))?;
        let id = name.replace(' ', "").to_lowercase();
        let fits = |r: &&Record| {
            server_name::same(&r.name, name) || (id.len() >= 8 && r.id.starts_with(&id))
        };
        let found: Vec<&Record> = all.iter().filter(fits).collect();
        match found[..] {
            [one] => Ok(one.clone()),
            [] if all.is_empty() => Err("this server has no partner".into()),
            [] => {
                let those: Vec<&str> = all.iter().map(|r| r.name.as_str()).collect();
                Err(format!(
                    "no partner is called {name:?}. Those there are: {}",
                    those.join(", ")
                ))
            }
            _ => Err(format!(
                "{} partners are called {name:?}: name one by the first 8 signs of its key",
                found.len()
            )),
        }
    }

    /// Keep `r`, with a row that says why it is written now, if it is worth one.
    pub(crate) fn keep_partner<F: Fact>(&self, r: &Record, row: Option<&F>) -> Result<()> {
        let mut frame = vec![NewRecord::json(
            kinds::META,
            Some(&format!("{KEPT}{}", r.id)),
            r,
        )?];
        if let Some(f) = row {
            frame.push(fact::row(f, None, None)?);
        }
        self.store.append(&frame)?;
        Ok(())
    }

    /// The place a partner's talks have: its name, and the few tools that fit one.
    fn place_partner(&self, r: &Record) {
        let tools = ["web", "http", "tools"].map(String::from);
        self.runner.place_rule.bind_more(crate::places::BoundPlace {
            target: target(&r.id),
            name: said_by(&r.name),
            ceiling: Some(theseus_protocol::PlaceCeiling {
                tools: Some(tools.into()),
                ..Default::default()
            }),
            ..Default::default()
        });
    }

    pub(crate) fn partner_info(&self, r: &Record) -> PartnerInfo {
        let inner = self.partners.lock();
        let up = inner.up.get(&r.id).filter(|u| u.link.is_up());
        let seen = inner.seen.get(&r.id).cloned().unwrap_or_default();
        let (day, ..) = self
            .kernel
            .day_ceiling()
            .day_of(theseus_protocol::now_unix_ms());
        let today = if r.spent.0 == day { r.spent.1 } else { 0 };
        let failed = seen.failed.filter(|_| up.is_none());
        PartnerInfo {
            id: r.id.clone(),
            name: r.name.clone(),
            fingerprint: groups(&r.id),
            address: r.address.clone(),
            paired_at_ms: r.paired_at_ms,
            connected_at_ms: up.map(|u| u.since_ms),
            last_reached_ms: seen.reached_ms,
            failed_at_ms: failed.as_ref().map(|f| f.0),
            failed: failed.map(|f| f.1),
            today_usd: theseus_kernel::micros_to_usd(today),
            day_usd: r.day_usd,
            last: self.partner_words(&r.id),
        }
    }

    /// Change what is kept of partner `id` as it is now, with a row if that is worth one; none when it is no partner any more.
    pub(crate) fn partner_changed<F: Fact>(
        &self,
        id: &str,
        row: Option<&F>,
        change: impl FnOnce(&mut Record),
    ) -> Result<Option<Record>> {
        let change = |r: &mut Record| {
            change(r);
            true
        };
        self.partner_changed_if(id, row, change)
    }

    /// The same, and nothing is written when `change` says no.
    pub(crate) fn partner_changed_if<F: Fact>(
        &self,
        id: &str,
        row: Option<&F>,
        change: impl FnOnce(&mut Record) -> bool,
    ) -> Result<Option<Record>> {
        let _book = self.partners.book();
        let Some(mut r) = self.partner(id) else {
            return Ok(None);
        };
        if change(&mut r) {
            self.keep_partner(&r, row)?;
        }
        Ok(Some(r))
    }

    fn partner_words(&self, id: &str) -> Vec<PartnerMessage> {
        let kept = self.store.get_meta(&format!("{WORDS}{id}"));
        kept.ok().flatten().unwrap_or_default()
    }

    /// `m` is the newest of the words between the two, in one frame with `more`.
    pub(crate) fn partner_said(
        &self,
        id: &str,
        m: PartnerMessage,
        more: Vec<NewRecord>,
    ) -> Result<()> {
        let _book = self.partners.book();
        let mut all = self.partner_words(id);
        let left = |m: &PartnerMessage| m.what == PartnerSaid::Left;
        let kind = left(&m);
        let most = if kind { LEFT } else { SAID };
        while all.iter().filter(|o| left(o) == kind).count() >= most {
            let oldest = all.iter().position(|o| left(o) == kind).unwrap_or(0);
            all.remove(oldest);
        }
        all.push(m);
        let mut frame = vec![NewRecord::json(
            kinds::META,
            Some(&format!("{WORDS}{id}")),
            &all,
        )?];
        frame.extend(more);
        self.store.append(&frame)?;
        Ok(())
    }

    /// Where a partner is tried from now on.
    pub(crate) fn partner_moved(
        &self,
        id: &str,
        address: Option<String>,
    ) -> Result<Option<Record>> {
        let r = self.partner_changed::<PartnerCall<'_>>(id, None, |r| r.address = address)?;
        self.partners
            .lock()
            .seen
            .entry(id.into())
            .or_default()
            .failed = None;
        self.partners.tell();
        Ok(r)
    }

    /// End a pairing: its connection closes, and what runs for it with it. The other one is told when it comes.
    pub(crate) fn partner_ended(&self, r: &Record, why: &str) -> Result<()> {
        let row = PartnerEnded {
            id: &r.id,
            name: &r.name,
            why,
        };
        let now = theseus_protocol::now_unix_ms();
        self.partner_changed(&r.id, Some(&row), |r| r.ended_at_ms = Some(now))?;
        let mut inner = self.partners.lock();
        inner.seen.remove(&r.id);
        let up = inner.up.remove(&r.id);
        drop(inner);
        if let Some(up) = up {
            up.link.close();
        }
        self.partners.tell();
        Ok(())
    }

    /// What keeps this server from being paired; none when nothing does.
    pub(crate) fn partners_lack(&self) -> Option<String> {
        let Some(s) = self.identity.get() else {
            return Some("it has no identity".into());
        };
        let Some(sha256) = self.own_sha256() else {
            let why = s.said.why.as_deref().unwrap_or_default();
            return Some(format!("it has no identity: {why}"));
        };
        server_name::lacks(self.cfg.server.name.as_deref(), &sha256)
    }

    /// Where this server listens for others, or why it does not though it should.
    pub(crate) fn partners_listen(&self) -> Option<Result<String, String>> {
        self.partners.lock().listens.clone()
    }

    /// Health's line: none where there is nothing to say.
    pub(crate) fn partners_health(&self) -> Option<String> {
        let all = self.partners().ok()?;
        let mut said = Vec::new();
        if !all.is_empty() {
            let up = all
                .iter()
                .filter(|r| self.partners.link_of(&r.id).is_some());
            said.push(format!("{} of {} connected", up.count(), all.len()));
        }
        match self.partners_listen() {
            Some(Ok(at)) => said.push(format!("listening at {at}")),
            Some(Err(why)) => said.push(format!("⚠ not listening: {why}")),
            None => {}
        }
        if let Some(a) = self.partners.asked().filter(|a| a.came) {
            said.push(format!(
                "{} asks to be paired: `theseus partner wait`",
                a.name
            ));
        }
        (!said.is_empty()).then(|| said.join(" · "))
    }
}

#[cfg(test)]
impl Core {
    /// Whether anybody was sent away at the door for `why`.
    pub(crate) fn partners_refused(&self, why: &'static str) -> bool {
        self.partners.lock().refused.contains_key(why)
    }
}

/// Whether `execution` is a partner's talk: its limit ends it, and the owner is asked for no more.
pub(crate) fn is_partners(kernel: &theseus_kernel::Kernel, execution: &str) -> bool {
    let e = kernel.execution(execution).ok().flatten();
    e.is_some_and(|e| e.authority.principal.starts_with(PREFIX))
}

/// Why a call decided as `d` does not run in a partner's talk, if it is one: the owner would be asked, and another server puts no
/// question to him.
pub(crate) fn refuses(
    tc: &crate::toolrun::TurnCtx<'_>,
    d: &crate::policy::Decision,
) -> Option<&'static str> {
    let asks = d.posture == crate::policy::Posture::Approve;
    (asks && is_partners(tc.kernel, tc.execution_id)).then_some(
        "this would need a yes of the owner of this server, and another server asks him for none",
    )
}

#[cfg(test)]
mod tests;

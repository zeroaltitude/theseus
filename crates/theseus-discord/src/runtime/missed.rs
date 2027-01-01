//! The messages written while Theseus was not listening (build 313): read
//! from Discord after a connect, and run as if they had just come. A child of
//! `runtime`; `docs/design/missed-messages.md` is the record.
//!
//! - **When.** A gateway connection that Discord resumes (RESUMED) sends what
//!   was missed itself, so nothing is read. A new one (READY: a start, or a
//!   resume Discord refused) sends nothing of before, so each place that takes
//!   messages is read once, from the last message it had dealt with.
//! - **What is dealt with** is known per channel. [`Channel::floor`] is the
//!   message up to which everything is; it is kept in META
//!   `discord.heard.<channel>`, with the few after it that ran no turn. A
//!   message a turn took in is marked in the frame that writes it into its
//!   session (`theseus_core::taken`). So a message that reached a session is
//!   never read twice, and one that did not, whatever cut it off, is read
//!   again. A typed control and a reply that answers a card are written down
//!   right after they acted, before the place hears anything else: a kill in
//!   that instant has them act again on what they already did, which changes
//!   nothing, where the other order would lose a `/stop`.
//! - **In order.** While a channel is read, what comes live in it waits and
//!   follows what was missed, for at most [`HOLD`]: a Discord that does not
//!   answer delays nobody, and the read is tried again behind.
//! - **As a live message.** Each one goes through [`Shared::hear`], the one way
//!   in: who may speak, what addresses Theseus, and a bot's limit are asked
//!   there. Messages one person wrote one after another are one turn
//!   ([`PlaceMsg::Missed`]).
//! - **In the announcement channel** (`notify_channel.rs`), which is no conversation, only his replies are
//!   run, for one may be to a post that was moved there (`task_moved.rs`); nothing else written there is answered late. Its
//!   route is known some time after the connection, and it is read then.
//! - **With a bound**: none older than [`MOST_MS`], and the last [`MOST`] in a
//!   place. What is left out is said there ([`cut_words`]).
//!
//! A button pressed or a command typed meanwhile is not a message: Discord
//! keeps none, and told the person at once that it failed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_core::store::Store;
use theseus_core::taken;
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord};
use tokio::sync::{mpsc, Notify};
use twilight_http::request::Request;
use twilight_http::routing::Route as HttpRoute;
use twilight_model::channel::Message;
use twilight_model::id::marker::GuildMarker;
use twilight_model::id::Id;

use super::{parse_control, Inbound, Place, PlaceMsg, Resolved, Shared};
use crate::courier::SendErr;

/// A message older than this is not run: a day.
const MOST_MS: u64 = 24 * 60 * 60 * 1000;
/// The most messages of one place that are run after an absence.
const MOST: usize = 50;
/// How far back one place is read: this many pages of a hundred messages,
/// others' talk included.
const PAGES: usize = 5;
const PAGE: usize = 100;
/// How long a live message waits for the read of its channel.
const HOLD: Duration = Duration::from_secs(4);
/// How long a later try may take, which nobody waits for.
const LATER: Duration = Duration::from_secs(30);
/// A message run this long after it was written says when that was: "in ten
/// minutes" meant another time.
const LATE_MS: u64 = 5 * 60 * 1000;
/// A task's place made this recently holds nothing from before it was made.
const JUST_MADE_MS: u64 = 60 * 1000;

const KEY_PREFIX: &str = "discord.heard.";
/// Every channel that has such a record, so that one whose place is gone is
/// found.
const ALL_KEY: &str = "discord.heard";
/// What changed is written this long after, with what else changed by then.
/// Nothing is lost by it: a turn's messages have their marks.
const WRITE_AFTER: Duration = Duration::from_secs(1);

fn key(channel: u64) -> String {
    format!("{KEY_PREFIX}{channel}")
}

/// A channel's record, as META keeps it.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Saved {
    floor: u64,
    /// The messages after it that are dealt with and that no turn took in.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    done: BTreeSet<u64>,
}

/// What is known of one channel's messages.
#[derive(Default)]
struct Channel {
    /// Which binding of the channel this is: what an earlier one began has no
    /// say in it.
    place: u64,
    /// Every message up to this one is dealt with. None: nothing is known, so
    /// what stands in the channel is from before Theseus listened there.
    floor: Option<u64>,
    /// The floor was set at a first look, to the newest message there (the
    /// second), of which nothing was run. Discord may show a message to that
    /// look an instant before the gateway sends it: one the gateway sends is
    /// new all the same, when it is after the first.
    at_first: Option<(u64, u64)>,
    /// The newest message heard.
    top: u64,
    /// Heard, and not dealt with yet: its turn has not answered.
    open: BTreeSet<u64>,
    /// Dealt with after `floor`, no turn having taken it in.
    done: BTreeSet<u64>,
    /// Taken in by a turn after `floor`, by its mark in the store.
    marked: BTreeSet<u64>,
    /// The marks `floor` has passed, which end in the frame that writes it.
    ended: Vec<u64>,
    /// `floor` or `done` is not what META holds.
    dirty: bool,
    /// Messages may stand unread after `floor`, which so does not move.
    owed: bool,
    /// A task reads the channel, or will try again.
    reading: bool,
    /// The gateway connected anew while it did: read once more.
    again: bool,
    /// Live messages wait in `held` until what was missed has gone.
    holding: bool,
    held: Vec<Message>,
}

impl Channel {
    fn of(place: u64, saved: Option<Saved>) -> Self {
        let owed = saved.is_some();
        let floor = saved.as_ref().map(|s| s.floor);
        Self {
            place,
            floor,
            top: floor.unwrap_or(0),
            done: saved.map(|s| s.done).unwrap_or_default(),
            owed,
            ..Self::default()
        }
    }

    /// Whether message `id` was heard before.
    fn knows(&self, id: u64) -> bool {
        let since = (self.at_first).is_some_and(|(from, to)| from < id && id <= to);
        (!since && self.floor.is_some_and(|f| id <= f))
            || self.open.contains(&id)
            || self.done.contains(&id)
            || self.marked.contains(&id)
    }

    fn open(&mut self, id: u64) {
        self.floor = Some(self.floor.map_or(id - 1, |f| f.min(id - 1)));
        self.at_first = self.at_first.map(|(from, to)| (from.max(id), to));
        self.top = self.top.max(id);
        self.open.insert(id);
    }

    /// `floor` moved to just before the first message still open, or to the
    /// newest heard.
    fn advance(&mut self) {
        if let Some(floor) = self.floor.filter(|_| !self.owed) {
            self.raise(self.open.first().map_or(self.top, |o| o - 1).max(floor));
        }
    }

    fn raise(&mut self, to: u64) {
        self.floor = Some(to);
        self.done = self.done.split_off(&(to + 1));
        let after = self.marked.split_off(&(to + 1));
        self.ended
            .extend(std::mem::replace(&mut self.marked, after));
    }
}

/// Every channel's messages, dealt with or not.
#[derive(Default)]
pub(crate) struct Missed {
    state: Mutex<State>,
    /// The gateway has connected once: a place that starts now is read then.
    up: AtomicBool,
    /// Held from reading `state` for a frame until the frame is written, so
    /// an older word never lands after a newer one. Locked before `state`.
    writing: Mutex<()>,
    changed: Notify,
}

#[derive(Default)]
struct State {
    channels: HashMap<u64, Channel>,
    /// The channels META has a record of, once read.
    kept: Option<BTreeSet<u64>>,
    /// Those whose place went: their records are to go, and are not read.
    gone: BTreeSet<u64>,
    /// Marks to end that are no channel's any more.
    loose: Vec<u64>,
    /// The last `Channel::place` given.
    places: u64,
}

impl State {
    fn kept(&mut self, store: &Store) -> &mut BTreeSet<u64> {
        self.kept
            .get_or_insert_with(|| (store.get_meta(ALL_KEY).ok().flatten()).unwrap_or_default())
    }

    fn saved(&mut self, store: &Store, channel: u64) -> Option<Saved> {
        let has = !self.gone.contains(&channel) && self.kept(store).contains(&channel);
        has.then(|| store.get_meta(&key(channel)).ok().flatten())?
    }

    fn channel(&mut self, store: &Store, channel: u64) -> &mut Channel {
        if !self.channels.contains_key(&channel) {
            let saved = self.saved(store, channel);
            self.places += 1;
            let new = Channel::of(self.places, saved);
            self.channels.insert(channel, new);
        }
        self.channels.get_mut(&channel).expect("just there")
    }

    /// The channel, while it is the binding `place` of it.
    fn at(&mut self, (channel, place): (u64, u64)) -> Option<&mut Channel> {
        self.channels.get_mut(&channel).filter(|c| c.place == place)
    }
}

/// How a message ended.
#[derive(Default, Clone, Copy, PartialEq)]
enum End {
    /// It was nobody's to answer. It is read and passed over again when the
    /// daemon ends before a later one is dealt with.
    #[default]
    Passed,
    /// It was answered, or ran no turn.
    Done,
    /// A turn took it in: its mark is in the store.
    Taken,
}

/// One message on its way through the binding: whoever holds it last has
/// dealt with the message when it drops.
#[derive(Default)]
pub(super) struct Receipt {
    of: Weak<Shared>,
    channel: u64,
    /// 0: the channel is not followed.
    place: u64,
    message: u64,
    end: End,
    /// A turn was asked to take it in.
    sent: bool,
}

impl Receipt {
    /// The message's id, for the turn it is sent to; none in a test's.
    /// Whether that turn took it in is what the store says at the end.
    pub(super) fn send(&mut self) -> Option<String> {
        self.sent = true;
        (self.message != 0).then(|| self.message.to_string())
    }
}

impl Drop for Receipt {
    fn drop(&mut self) {
        let Some(s) = self.of.upgrade().filter(|_| self.place != 0) else {
            return;
        };
        // While the daemon stops nothing is dealt with: what no turn took in
        // is read again after the start.
        if s.core.outbox.stopping() {
            return;
        }
        let store = &s.core.store;
        let took = self.sent
            && theseus_store::blocking(|| taken::is(store, self.message)).unwrap_or(false);
        let end = if took { End::Taken } else { self.end };
        s.dealt_with((self.channel, self.place), self.message, end);
    }
}

/// What was read of a channel, oldest first.
#[derive(Default)]
struct Read {
    messages: Vec<Message>,
    /// It ended before the floor: older messages stand unread.
    short: bool,
    /// The newest message there, when nothing was known of the channel.
    newest: Option<u64>,
}

/// READY: every place that takes messages is read, the DMs' as soon as their
/// channel is known.
pub(super) fn ready(shared: &Arc<Shared>) {
    let first = !shared.missed.up.swap(true, Ordering::SeqCst);
    let (channels, unknown) = {
        let r = shared.routes.lock().unwrap();
        let mut c: BTreeSet<u64> = r.by_channel.keys().copied().collect();
        c.extend(r.dm_channel.values());
        let unknown: Vec<u64> = (r.dms.iter().map(|(u, _)| *u))
            .filter(|u| !r.dm_channel.contains_key(u))
            .collect();
        (c, unknown)
    };
    if first {
        // Until a DM's channel is known, a record may be its.
        if unknown.is_empty() {
            shared.forget_gone_places(&channels);
        }
        tokio::spawn(write_changes(shared.clone()));
    }
    for c in channels {
        shared.read_missed(c);
    }
    for u in unknown {
        tokio::spawn(read_unknown_dm(shared.clone(), u));
    }
}

/// The DM with `user`, whose channel Discord has not told: asked again until
/// it does, then read.
async fn read_unknown_dm(s: Arc<Shared>, user: u64) {
    let mut wait = Duration::from_secs(1);
    loop {
        let bound = s.routes.lock().unwrap().by_dm_user.contains_key(&user);
        if !bound {
            return;
        }
        if let Ok(c) = s.dm_channel(user).await {
            return s.read_missed(c);
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = s.core.outbox.stopped() => return,
        }
        wait = (wait * 2).min(LATER * 2);
    }
}

/// What changed, written a moment later, until the daemon stops.
async fn write_changes(s: Arc<Shared>) {
    let stopped = s.core.outbox.stopped();
    tokio::pin!(stopped);
    loop {
        let changed = async {
            s.missed.changed.notified().await;
            tokio::time::sleep(WRITE_AFTER).await;
        };
        tokio::select! {
            () = changed => s.write_heard(),
            () = &mut stopped => return,
        }
    }
}

impl Shared {
    /// The guild of a channel whose messages are Theseus's to hear (none for a
    /// DM). None when it runs no place, or when it only carries what Theseus
    /// says there (the task home, an index card).
    fn hears_in(&self, channel: u64) -> Option<Option<Id<GuildMarker>>> {
        {
            let r = self.routes.lock().unwrap();
            if r.dm_channel.values().any(|c| *c == channel) {
                return Some(None);
            }
            if !r.by_channel.contains_key(&channel) {
                return None;
            }
        }
        let posts = &self.task_posts;
        if posts.home.is_home(channel) || posts.index_of(channel).is_some() {
            return None;
        }
        let bound = self.place_bits.get(&format!("channel:{channel}")).guild;
        let guild = (bound.and_then(|g| g.parse().ok()))
            .or_else(|| self.task_threads.made_in(channel)?.guild)
            .or_else(|| self.place_bits.trusted_guild())?;
        Id::new_checked(guild).map(Some)
    }

    /// A place began at `channel` while the gateway is connected: what it
    /// missed is read. `made_ms`, when Theseus made the channel.
    pub(super) fn place_began(self: &Arc<Self>, channel: u64, made_ms: Option<u64>) {
        if !self.missed.up.load(Ordering::SeqCst) {
            return; // the first READY reads every place
        }
        let now = theseus_protocol::now_unix_ms();
        if made_ms.is_some_and(|at| now.saturating_sub(at) < JUST_MADE_MS) {
            let mut st = self.missed.state.lock().unwrap();
            let c = st.channel(&self.core.store, channel);
            if c.floor.is_none() {
                // All that is ever written there is since it was made.
                (c.floor, c.dirty) = (Some(0), true);
                self.missed.changed.notify_one();
            }
            // One from just before a restart is known, and owed its read.
            if !c.owed {
                return;
            }
        }
        self.read_missed(channel);
    }

    #[cfg(test)]
    pub(super) fn gateway_is_up_for_tests(&self) {
        self.missed.up.store(true, Ordering::SeqCst);
    }

    /// Message `id` came to `channel` before its place runs: the read of the
    /// place, when it begins, finds it, though nothing was known of the
    /// channel before.
    pub(super) fn keep_for_place(&self, channel: u64, id: u64) {
        let mut st = self.missed.state.lock().unwrap();
        let c = st.channel(&self.core.store, channel);
        if c.floor.is_none() {
            (c.floor, c.owed, c.dirty) = (Some(id - 1), true, true);
            self.missed.changed.notify_one();
        }
    }

    /// The place at `channel` is gone: so is what is known of its messages.
    pub(super) fn place_ended(&self, channel: u64) {
        let mut st = self.missed.state.lock().unwrap();
        let known = st.channels.remove(&channel);
        if known.is_some() || st.kept(&self.core.store).contains(&channel) {
            let marks = known
                .into_iter()
                .flat_map(|c| c.marked.into_iter().chain(c.ended));
            st.loose.extend(marks);
            st.gone.insert(channel);
            self.missed.changed.notify_one();
        }
    }

    /// The records of channels whose place went while the daemon was down.
    fn forget_gone_places(&self, routed: &BTreeSet<u64>) {
        let mut tasks: BTreeSet<u64> = (self.task_threads.all().iter()).map(|m| m.thread).collect();
        tasks.extend(self.recorded_notify_channel()); // routed later
        let mut st = self.missed.state.lock().unwrap();
        let gone: Vec<u64> = (st.kept(&self.core.store).iter().copied())
            .filter(|c| !routed.contains(c) && !tasks.contains(c))
            .collect();
        if !gone.is_empty() {
            st.gone.extend(gone);
            self.missed.changed.notify_one();
        }
    }

    /// What changed, written now.
    pub(super) fn write_heard(&self) {
        if let Err(e) = self.write_heard_with(vec![], |_| {}) {
            self.board.error("missed messages", None, format!("{e:#}"));
        }
    }

    /// What changed, in one frame with `others`: each floor with the end of
    /// the marks it passed, so that no kill leaves the one without the other.
    /// `change` is made first, and no other frame can have it without `others`.
    fn write_heard_with(
        &self,
        others: Vec<NewRecord>,
        change: impl FnOnce(&mut State),
    ) -> anyhow::Result<()> {
        theseus_store::blocking(|| {
            let _one = self.missed.writing.lock().unwrap();
            let mut records = others;
            let (written, gone, ended) = {
                let mut st = self.missed.state.lock().unwrap();
                change(&mut st);
                self.changes(&mut st, &mut records)?
            };
            if records.is_empty() {
                return Ok(());
            }
            let r = self.core.store.append(&records);
            let mut st = self.missed.state.lock().unwrap();
            if let Err(e) = r {
                // The next change writes it.
                for c in &written {
                    if let Some(c) = st.channels.get_mut(c) {
                        c.dirty = true;
                    }
                }
                st.loose.extend(ended);
                return Err(e);
            }
            st.gone.retain(|c| !gone.contains(c));
            Ok(())
        })
    }

    /// The records of what changed, added to `records`; the channels written,
    /// those whose records end, and the marks that end.
    fn changes(
        &self,
        st: &mut State,
        records: &mut Vec<NewRecord>,
    ) -> anyhow::Result<(Vec<u64>, Vec<u64>, Vec<u64>)> {
        let mut all = st.kept(&self.core.store).clone();
        let mut ended = std::mem::take(&mut st.loose);
        let mut written = vec![];
        for (id, c) in st.channels.iter_mut().filter(|(_, c)| c.dirty) {
            let Some(floor) = c.floor else { continue };
            let done = c.done.clone();
            records.push(NewRecord::json(
                kinds::META,
                Some(&key(*id)),
                &Saved { floor, done },
            )?);
            c.dirty = false;
            ended.append(&mut c.ended);
            all.insert(*id);
            written.push(*id);
        }
        let gone: Vec<u64> = (st.gone.iter().copied()).collect();
        for c in gone.iter().filter(|c| !written.contains(c)) {
            records.push(NewRecord::delete_meta(&key(*c)));
            all.remove(c);
        }
        records.extend(taken::ends(&ended));
        if st.kept.as_ref() != Some(&all) {
            records.push(NewRecord::json(kinds::META, Some(ALL_KEY), &all)?);
            st.kept = Some(all);
        }
        Ok((written, gone, ended))
    }

    /// Message `id`, just come or read, is this caller's to hear: none when it
    /// was heard before, in this process or one before it, or is now; and none
    /// when it was read for a binding of the channel (`of`) that is gone.
    pub(super) fn claim(
        self: &Arc<Self>,
        channel: u64,
        id: u64,
        of: Option<u64>,
    ) -> Option<Receipt> {
        let mut st = self.missed.state.lock().unwrap();
        let there = st.channels.get(&channel).map(|c| c.place);
        if of.is_some() && of != there {
            return None;
        }
        let place = match st.channels.get_mut(&channel) {
            Some(c) if c.knows(id) => return None,
            Some(c) => {
                c.open(id);
                c.place
            }
            None => 0,
        };
        Some(Receipt {
            of: Arc::downgrade(self),
            channel,
            place,
            message: id,
            end: End::Passed,
            sent: false,
        })
    }

    /// The claimed message is for a place, which follows its channel from now
    /// if it did not: it is done when its receipt drops. None when the channel
    /// was bound anew since the claim: the place found for it is another's.
    pub(super) fn accept(&self, mut r: Receipt) -> Option<Receipt> {
        if r.message == 0 {
            return Some(r); // a test's
        }
        let mut st = self.missed.state.lock().unwrap();
        if r.place == 0 {
            let c = st.channel(&self.core.store, r.channel);
            c.open(r.message);
            r.place = c.place;
        } else if st.at((r.channel, r.place)).is_none() {
            drop(st); // `r`'s end asks for it
            return None;
        }
        r.end = End::Done;
        Some(r)
    }

    /// Message `id` is dealt with, as its receipt has it (`Receipt::drop`).
    fn dealt_with(&self, at: (u64, u64), id: u64, end: End) {
        let mut st = self.missed.state.lock().unwrap();
        let Some(c) = st.at(at) else { return };
        if !c.open.remove(&id) {
            return;
        }
        match end {
            End::Passed => {}
            End::Done => drop(c.done.insert(id)),
            End::Taken => drop(c.marked.insert(id)),
        }
        c.advance();
        if end != End::Passed {
            c.dirty = true;
            self.missed.changed.notify_one();
        }
    }

    /// Whether `m`, just come, waits for the read of its channel. A channel
    /// that is owed one and has none (a DM whose channel was not known) is
    /// read now.
    pub(super) fn waits_its_turn(self: &Arc<Self>, m: &Message) -> bool {
        let channel = m.channel_id.get();
        let owed = {
            let mut st = self.missed.state.lock().unwrap();
            !st.channels.contains_key(&channel)
                && self.missed.up.load(Ordering::SeqCst)
                && st.kept(&self.core.store).contains(&channel)
        };
        if owed {
            if m.guild_id.is_none() {
                let mut r = self.routes.lock().unwrap();
                if r.by_dm_user.contains_key(&m.author.id.get()) {
                    r.dm_channel.insert(m.author.id.get(), channel);
                }
            }
            self.read_missed(channel);
        }
        let mut st = self.missed.state.lock().unwrap();
        let Some(c) = st.channels.get_mut(&channel).filter(|c| c.holding) else {
            return false;
        };
        c.held.push(m.clone());
        true
    }

    /// Read what `channel` missed, behind.
    fn read_missed(self: &Arc<Self>, channel: u64) {
        let Some(guild) = self.hears_in(channel) else {
            return;
        };
        let at = {
            let mut st = self.missed.state.lock().unwrap();
            let c = st.channel(&self.core.store, channel);
            c.owed = true;
            if c.reading {
                c.again = true;
                return;
            }
            (c.reading, c.holding) = (true, true);
            (channel, c.place)
        };
        let s = self.clone();
        tokio::spawn(async move {
            let stopped = s.core.outbox.stopped();
            tokio::select! {
                () = s.read_until_done(at, guild) => {}
                () = stopped => {}
            }
        });
    }

    async fn read_until_done(self: &Arc<Self>, at: (u64, u64), guild: Option<Id<GuildMarker>>) {
        let channel = at.0;
        let mut tries = 0u32;
        loop {
            let floor = match self.missed.state.lock().unwrap().at(at) {
                Some(c) => c.floor,
                None => return, // its place is gone
            };
            let within = if tries == 0 { HOLD } else { LATER };
            let read = tokio::time::timeout(within, self.read_since(channel, guild, floor)).await;
            let why = match read {
                Ok(Ok(read)) => match self.take_in(at, read) {
                    true => return,
                    false => {
                        tries = 0;
                        continue;
                    }
                },
                Ok(Err(e)) if !e.away => {
                    self.board.error(
                        "read missed messages",
                        None,
                        format!("<#{channel}>: {}", e.message),
                    );
                    // Discord will not say more to a second question: what
                    // comes from now on is all there is, until it connects anew.
                    match self.take_in(at, Read::default()) {
                        true => return,
                        false => continue,
                    }
                }
                Ok(Err(e)) => e.message,
                Err(_) => "Discord did not answer in time".to_string(),
            };
            if tries == 0 {
                self.board.error(
                    "read missed messages",
                    None,
                    format!("<#{channel}>: {why}; tried again"),
                );
                self.let_go(at);
            }
            tries += 1;
            tokio::time::sleep(Duration::from_secs(1 << tries.min(6)).min(LATER * 2)).await;
        }
    }

    /// The messages of `channel` after `floor`, page by page from the newest;
    /// with nothing known of it, the newest one's id alone.
    async fn read_since(
        &self,
        channel: u64,
        guild: Option<Id<GuildMarker>>,
        floor: Option<u64>,
    ) -> Result<Read, SendErr> {
        let mut out = Read::default();
        let mut before = None;
        let limit = if floor.is_some() { PAGE } else { 1 };
        for _ in 0..PAGES {
            let req = Request::from_route(&HttpRoute::GetMessages {
                after: None,
                around: None,
                before,
                channel_id: channel,
                limit: Some(limit as u16),
            });
            let page: Vec<Value> = (self.http.request::<Vec<Value>>(req).await)
                .map_err(|e| SendErr::of(&e))?
                .model()
                .await
                .map_err(|e| SendErr {
                    away: true,
                    unsure: false,
                    gone: false,
                    message: e.to_string(),
                })?;
            let ids: Vec<u64> = page.iter().filter_map(id_of).collect();
            let Some(floor) = floor else {
                out.newest = Some(ids.first().copied().unwrap_or(channel));
                return Ok(out);
            };
            let after = |id: &Option<u64>| id.is_some_and(|i| i > floor);
            let all_new = page.iter().map(id_of).all(|i| after(&i));
            for mut v in page {
                if !after(&id_of(&v)) {
                    continue;
                }
                // Discord names the guild in the gateway's message alone.
                if let Some(g) = guild {
                    v["guild_id"] = json!(g.to_string());
                }
                match serde_json::from_value(v) {
                    Ok(m) => out.messages.push(m),
                    // Its words are recorded nowhere (`receive_words`).
                    Err(_) => self.board.error(
                        "read missed messages",
                        None,
                        "a message could not be read (its content is not recorded)",
                    ),
                }
            }
            out.short = all_new && ids.len() == limit;
            before = ids.last().copied();
            if !out.short {
                break;
            }
        }
        out.messages.reverse();
        Ok(out)
    }

    /// What was read of a channel, and what came meanwhile, run in order; then
    /// live messages go their own way again. False: it is to be read again.
    fn take_in(self: &Arc<Self>, at: (u64, u64), mut read: Read) -> bool {
        if let Some(newest) = read.newest {
            let mut st = self.missed.state.lock().unwrap();
            if let Some(c) = st.at(at).filter(|c| c.floor.is_none()) {
                // What came live is after it, whatever the read already saw.
                let live = c.held.iter().map(|m| m.id.get()).min();
                let to = live.map_or(newest, |l| newest.min(l - 1));
                (c.floor, c.at_first) = (Some(to), Some((0, to)));
                c.top = c.top.max(to);
            }
        }
        loop {
            let held = {
                let mut st = self.missed.state.lock().unwrap();
                let Some(c) = st.at(at) else { return true };
                let held = std::mem::take(&mut c.held);
                if held.is_empty() && read.messages.is_empty() {
                    if std::mem::take(&mut c.again) {
                        return false;
                    }
                    (c.holding, c.reading, c.owed) = (false, false, false);
                    c.advance();
                    c.dirty = true;
                    break;
                }
                held
            };
            self.run_missed(at, std::mem::take(&mut read), held);
        }
        // At once: from the first floor on, nothing written here is lost.
        self.write_heard();
        true
    }

    /// The read did not come in time: what waits for it goes now.
    fn let_go(self: &Arc<Self>, at: (u64, u64)) {
        loop {
            let held = {
                let mut st = self.missed.state.lock().unwrap();
                let Some(c) = st.at(at) else { return };
                let held = std::mem::take(&mut c.held);
                if held.is_empty() {
                    c.holding = false;
                    return;
                }
                held
            };
            self.run_missed(at, Read::default(), held);
        }
    }

    /// Whether `m` would be a message for Theseus, asked of one that may be
    /// left out: nothing is counted, told or written.
    fn is_for_us(&self, m: &Message) -> bool {
        if self.is_our_own(m) || (m.content.trim().is_empty() && m.attachments.is_empty()) {
            return false;
        }
        let (found, roles) = {
            let r = self.routes.lock().unwrap();
            let (channel, author) = (m.channel_id.get(), m.author.id.get());
            let found = r.resolve(Some(channel), m.guild_id.is_some(), Some(author));
            (found, r.bot_roles.clone())
        };
        let Some(Resolved {
            allowed,
            mention_only,
            ..
        }) = found
        else {
            return false;
        };
        let bot = m.author.id.get();
        let may = match m.author.bot {
            true => self.bots.lists(m.channel_id.get(), bot) && !self.is_owner(bot),
            false => allowed,
        };
        may && (!(mention_only || m.author.bot) || self.addressed_to_us(m, &roles))
    }

    /// Run what was missed (`read`) and what came live meanwhile, by age. The
    /// messages past the bound are left out, and that is said first.
    fn run_missed(self: &Arc<Self>, at: (u64, u64), read: Read, live: Vec<Message>) {
        let (channel, now) = (at.0, theseus_protocol::now_unix_ms());
        let mut all: BTreeMap<u64, (Message, bool)> = BTreeMap::new();
        for m in self.not_heard(at, read.messages) {
            all.insert(m.id.get(), (m, true));
        }
        for m in live {
            all.insert(m.id.get(), (m, false));
        }
        let notify = self.task_posts.notify.is_it(channel);
        if notify {
            for id in self.no_reply_of_his(&all) {
                all.remove(&id);
                drop(self.claim(channel, id, Some(at.1)));
            }
        }
        let ours: Vec<(u64, u64)> = (all.iter())
            .filter(|(_, (m, missed))| *missed && self.is_for_us(m))
            .map(|(id, (m, _))| (*id, written_ms(m)))
            .collect();
        let young = ours
            .iter()
            .filter(|(_, at)| now.saturating_sub(*at) <= MOST_MS);
        let taken = young.count().min(MOST);
        let left = ours.len() - taken;
        let cut = left.checked_sub(1).map(|i| ours[i].0);
        // Where only an @mention is for Theseus, others' talk alone can fill
        // the pages: nothing is said of that.
        let mentions = self.routes.lock().unwrap().mention_only.contains(&channel);
        let short = read.short && !((mentions || notify) && left == 0);
        if let Some(words) = cut_words(taken, left, short) {
            self.say_cut(at, cut, words);
        }
        let passed = |id: u64, m: &Message, missed: bool| {
            let old = now.saturating_sub(written_ms(m)) > MOST_MS;
            missed && (old || cut.is_some_and(|c| id <= c))
        };
        let run = all
            .iter()
            .filter(|(id, (m, missed))| !passed(**id, m, *missed));
        let crossed = self.cross(run.map(|(_, (m, _))| m));
        let mut groups: Vec<Group> = Vec::new();
        for (id, (m, missed)) in all {
            if passed(id, &m, missed) {
                drop(self.claim(channel, id, Some(at.1)));
                continue;
            }
            let written = missed.then(|| written_ms(&m));
            if let Some((to, i)) = self.hear(&m, missed, Some(at.1)) {
                Group::add(&mut groups, self, to, i, written);
            }
        }
        self.uncross(&crossed);
        if taken + left > 0 {
            tracing::info!(channel, taken, left, "discord: messages written while away");
            self.core.binding_ledger(
                LedgerKind::DiscordMissed,
                None,
                json!({"channel": channel.to_string(), "taken": taken, "left": left,
                       "short": read.short, "turns": groups.len()}),
            );
        }
        for g in groups {
            g.send(self, now);
        }
    }

    /// Those of `all`, missed in the announcement channel, that are no reply of his. One that is may be to a task's
    /// message, which its place finds out (`task_moved.rs`): it is never dropped because that could not be read here.
    fn no_reply_of_his(&self, all: &BTreeMap<u64, (Message, bool)>) -> Vec<u64> {
        (all.iter())
            .filter(|(_, (m, missed))| *missed && self.answers_here(m).is_none())
            .map(|(id, _)| *id)
            .collect()
    }

    /// Those of `read` that no session has taken in, and that were not dealt
    /// with otherwise.
    fn not_heard(&self, at: (u64, u64), mut read: Vec<Message>) -> Vec<Message> {
        let store = &self.core.store;
        let marked: Vec<u64> = theseus_store::blocking(|| {
            let ids = read.iter().map(|m| m.id.get());
            ids.filter(|id| taken::is(store, *id).unwrap_or(false))
                .collect()
        });
        let mut st = self.missed.state.lock().unwrap();
        let Some(c) = st.at(at) else { return vec![] };
        for id in marked {
            // One of this process's own is dealt with when its turn answers.
            if !c.knows(id) {
                c.marked.insert(id);
                c.top = c.top.max(id);
            }
        }
        read.retain(|m| !c.knows(m.id.get()));
        read
    }

    /// What was left out, said in the place, in the frame that has it dealt
    /// with: neither without the other, so it is said once and never dropped
    /// in silence.
    fn say_cut(&self, at: (u64, u64), last: Option<u64>, words: String) {
        let pass = |st: &mut State| {
            if let Some((last, c)) = last.zip(st.at(at)) {
                if c.open.first().is_none_or(|o| *o > last) {
                    c.top = c.top.max(last);
                    c.raise(last);
                    c.dirty = true;
                }
            }
        };
        let dm = (self.routes.lock().unwrap().dm_channel.iter())
            .find_map(|(u, c)| (*c == at.0).then_some(*u));
        let target = match dm {
            Some(u) => format!("discord:dm:{u}"),
            None => format!("discord:channel:{}", at.0),
        };
        let body = json!({"kind": "notice", "text": words,
                          "reply_to": last.map(|m| m.to_string())});
        let outbox = &self.core.outbox;
        let said = (outbox.stage("", "", &target, body)).and_then(|(post, frame)| {
            self.write_heard_with(frame, pass)?;
            outbox.posted(&post);
            Ok(())
        });
        if let Err(e) = said {
            self.board.error("missed messages", None, format!("{e:#}"));
        }
    }
}

/// Missed messages that are one turn, or one that goes alone.
struct Group {
    to: mpsc::UnboundedSender<PlaceMsg>,
    messages: Vec<Inbound>,
    /// Another of the same person's may join it.
    open: bool,
    /// When the first and the last of those that were missed were written.
    written: Option<(u64, u64)>,
}

impl Group {
    /// `i` joins the last group when it belongs to it, else begins one. What
    /// one person wrote one after another belongs together; a control, a
    /// reply (its turn is the one it answers), a bot's message and a message
    /// to a task go alone, as they do live.
    fn add(
        groups: &mut Vec<Group>,
        s: &Shared,
        to: mpsc::UnboundedSender<PlaceMsg>,
        i: Inbound,
        written: Option<u64>,
    ) {
        let command =
            parse_control(&i.text).is_some() || theseus_core::rpc::hold::words(&i.text).is_some();
        let words = !command && !s.task_threads.is_thread(i.channel.get());
        let reply = i.reply_turn.is_some()
            || i.reply_unheld.is_some()
            || i.task.is_some()
            || (i.answers).is_some_and(|m| s.is_to_a_moved_post(i.channel.get(), m));
        let open = words && !i.bot && !reply;
        let written = written.filter(|_| words);
        if let Some(g) = groups.last_mut() {
            let same = g.open
                && g.to.same_channel(&to)
                && g.messages[0].channel == i.channel
                && g.messages[0].author_id == i.author_id;
            if open && same {
                g.messages.push(i);
                g.written = match (g.written, written) {
                    (Some((a, _)), Some(b)) => Some((a, b)),
                    (a, b) => a.or(b.map(|b| (b, b))),
                };
                return;
            }
        }
        groups.push(Group {
            to,
            messages: vec![i],
            open,
            written: written.map(|w| (w, w)),
        });
    }

    fn send(mut self, s: &Shared, now: u64) {
        let zone = &s.core.kernel.config().zone;
        let at = |ms| theseus_kernel::cron::local(zone, ms, "%Y-%m-%d %H:%M");
        if let (Some((first, last)), Some(i)) = (self.written, self.messages.last_mut()) {
            if now.saturating_sub(first) >= LATE_MS {
                let line = late_line(&at(first), &at(last), &at(now));
                i.text = format!("{}\n\n{line}", i.text).trim_start().to_string();
            }
        }
        let _ = match self.messages.len() {
            1 => self.to.send(PlaceMsg::Inbound(self.messages.remove(0))),
            _ => self.to.send(PlaceMsg::Missed(self.messages)),
        };
    }
}

impl Place {
    /// Missed messages that belong together: one turn of the place's own, or
    /// each beside the turn that runs, as they would have come.
    pub(super) async fn missed_together(&mut self, batch: Vec<Inbound>) {
        for m in &batch {
            self.came_in(m, None);
        }
        if self.turning() {
            batch.into_iter().for_each(|m| self.steer(m));
        } else if self.ready().await {
            self.submit(batch);
        }
        self.report();
    }
}

fn id_of(v: &Value) -> Option<u64> {
    v["id"].as_str()?.parse().ok()
}

/// When a person wrote `m`, by Discord's clock.
pub(super) fn written_ms(m: &Message) -> u64 {
    u64::try_from(m.timestamp.as_micros() / 1000).unwrap_or(0)
}

/// What the model reads under words it hears late, as the harness's and not
/// the person's.
fn late_line(first: &str, last: &str, now: &str) -> String {
    let when = match first == last {
        true => format!("at {first}"),
        false => format!("from {first} to {last}"),
    };
    format!("[Written {when}, while Theseus was away; read at {now}.]")
}

/// What the place is told when messages were left out: none is dropped in
/// silence.
fn cut_words(taken: usize, left: usize, short: bool) -> Option<String> {
    const AGAIN: &str = "Say again what still matters.";
    let count = |n: usize| match n {
        1 => "message".to_string(),
        n => format!("{n} messages"),
    };
    let more = if short { " or more" } else { "" };
    Some(match (taken, left) {
        (_, 0) if short => format!(
            "I was away. I looked through the last {} messages here and no further back. {AGAIN}",
            PAGES * PAGE
        ),
        (_, 0) => return None,
        (0, 1) if !short => format!(
            "I was away. One message you wrote here meanwhile is more than a day old, so I did not \
             act on it. {AGAIN}"
        ),
        (0, n) => format!(
            "I was away. {n}{more} messages written here meanwhile are more than a day old, so I \
             did not act on them. {AGAIN}"
        ),
        (t, n) => format!(
            "I was away. I read the last {} written here meanwhile, and not the {n}{more} before \
             {}. {AGAIN}",
            count(t),
            if t == 1 { "it" } else { "them" }
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of a cut, as a person reads them.
    #[test]
    fn what_was_left_out_is_said_in_plain_words() {
        assert_eq!(cut_words(3, 0, false), None);
        let said = |t, l, s| cut_words(t, l, s).unwrap();
        assert_eq!(
            said(50, 13, false),
            "I was away. I read the last 50 messages written here meanwhile, and not the 13 before \
             them. Say again what still matters."
        );
        assert_eq!(
            said(1, 2, true),
            "I was away. I read the last message written here meanwhile, and not the 2 or more \
             before it. Say again what still matters."
        );
        assert_eq!(
            said(0, 1, false),
            "I was away. One message you wrote here meanwhile is more than a day old, so I did not \
             act on it. Say again what still matters."
        );
        assert_eq!(
            said(0, 4, false),
            "I was away. 4 messages written here meanwhile are more than a day old, so I did not \
             act on them. Say again what still matters."
        );
        assert_eq!(
            said(2, 0, true),
            "I was away. I looked through the last 500 messages here and no further back. Say \
             again what still matters."
        );
    }

    #[test]
    fn a_late_message_says_when_it_was_written() {
        assert_eq!(
            late_line("2026-12-29 10:20", "2026-12-29 10:20", "2026-12-29 14:05"),
            "[Written at 2026-12-29 10:20, while Theseus was away; read at 2026-12-29 14:05.]"
        );
        assert!(late_line("a", "b", "c").starts_with("[Written from a to b, while"));
    }

    fn saved(s: &Shared, channel: u64) -> Option<Saved> {
        s.core.store.get_meta(&key(channel)).unwrap()
    }

    /// A message a turn took in: once the turn has answered, the floor stands
    /// at it and its mark is gone, in one frame. One a turn was sent and did
    /// not take in is dealt with all the same: its sender was told why.
    #[tokio::test]
    async fn the_floor_is_written_with_the_end_of_the_marks_it_passes() {
        let d = tempfile::tempdir().unwrap();
        let core = crate::runtime::tests::core_edited(d.path(), vec![], |_| {});
        let s = crate::runtime::shared_for_tests(&core);
        let [mut took, mut refused] =
            [10, 11].map(|m| s.accept(s.claim(50, m, None).unwrap()).unwrap());
        assert!(s.claim(50, 10, None).is_none(), "heard once");
        let ids: Vec<String> = [took.send(), refused.send()]
            .into_iter()
            .flatten()
            .collect();
        let mark = taken::records(&ids[..1], "msg_a");
        core.store.append(&mark).unwrap();
        drop(refused);
        s.write_heard();
        let before = saved(&s, 50).unwrap();
        assert_eq!((before.floor, before.done), (9, [11].into()), "10 is open");
        drop(took);
        assert!(
            taken::is(&core.store, 10).unwrap(),
            "nothing is written yet"
        );
        let frames = core.store.stats().unwrap().frames_appended;
        s.write_heard();
        assert_eq!(saved(&s, 50).unwrap().floor, 11);
        assert!(!taken::is(&core.store, 10).unwrap());
        assert_eq!(core.store.stats().unwrap().frames_appended, frames + 1);
        // The next process knows them both.
        let next = crate::runtime::shared_for_tests(&core);
        drop(next.accept(next.claim(50, 12, None).unwrap()).unwrap());
        assert!(next.claim(50, 10, None).is_none() && next.claim(50, 11, None).is_none());
    }

    /// A channel bound again knows nothing of the binding before, whose
    /// messages still on their way have no say in it, even before the end of
    /// the old record is written.
    #[tokio::test]
    async fn a_channel_bound_again_starts_anew() {
        let d = tempfile::tempdir().unwrap();
        let core = crate::runtime::tests::core_edited(d.path(), vec![], |_| {});
        let s = crate::runtime::shared_for_tests(&core);
        drop(s.accept(s.claim(50, 10, None).unwrap()).unwrap());
        s.write_heard();
        let old = s.accept(s.claim(50, 11, None).unwrap()).unwrap();
        let claimed = s.claim(50, 12, None).unwrap();
        s.place_ended(50);
        assert!(s.accept(claimed).is_none(), "claimed for the one before");
        let new = s.accept(s.claim(50, 20, None).unwrap()).unwrap();
        assert!(
            s.claim(50, 21, Some(old.place)).is_none(),
            "read for the one before"
        );
        drop(old);
        let floor = |s: &Shared| s.missed.state.lock().unwrap().channels[&50].floor;
        assert_eq!(floor(&s), Some(19));
        drop(new);
        assert_eq!(floor(&s), Some(20));
        s.write_heard();
        s.place_ended(50);
        s.write_heard();
        assert_eq!(saved(&s, 50), None, "gone with its place");
    }

    /// The announcement channel is routed some time after the connection: what is known of it is kept until then, and
    /// what is known of a place that is gone is not.
    #[tokio::test]
    async fn the_announcement_channel_is_not_forgotten_before_it_stands() {
        let d = tempfile::tempdir().unwrap();
        let core = crate::runtime::tests::core_edited(d.path(), vec![], |_| {});
        let s = crate::runtime::shared_for_tests(&core);
        for c in [50, 60] {
            drop(s.accept(s.claim(c, 10, None).unwrap()).unwrap());
        }
        s.write_heard();
        let made = json!({"guild": "7", "channel": 50, "wanted": "theseus-notify"});
        core.store
            .put_meta("discord.notify_channel", &made)
            .unwrap();
        let next = crate::runtime::shared_for_tests(&core);
        next.forget_gone_places(&BTreeSet::new());
        next.write_heard();
        assert!(saved(&next, 50).is_some() && saved(&next, 60).is_none());
    }

    /// A task's thread made less than a minute ago holds nothing to read; the
    /// same thread after a restart in that minute does.
    #[tokio::test]
    async fn a_thread_made_just_before_a_restart_is_read_after_it() {
        let d = tempfile::tempdir().unwrap();
        let core = crate::runtime::tests::core_edited(d.path(), vec![], |_| {});
        let now = theseus_protocol::now_unix_ms();
        let begins = || {
            let s = crate::runtime::shared_for_tests(&core);
            s.missed.up.store(true, Ordering::SeqCst);
            s.task_threads.load(&core.store);
            let made = json!({"task": "exe_reef", "session": "ses_reef", "thread": 50,
                "parent": 42, "parent_session": "ses_parent", "name": "reef", "guild": 7,
                "private": true, "created_ms": now});
            s.task_threads.add(serde_json::from_value(made).unwrap());
            let (tx, _rx) = mpsc::unbounded_channel();
            s.routes.lock().unwrap().by_channel.insert(50, tx);
            s.place_began(50, Some(now));
            s.write_heard();
            let reading = s.missed.state.lock().unwrap().channels[&50].reading;
            reading
        };
        assert!(!begins(), "just made");
        assert!(begins(), "known from before");
    }

    /// The floor stops before the first message no turn has taken in, whatever
    /// is dealt with after it, and stands still while a read is owed.
    #[test]
    fn the_floor_passes_no_message_that_is_still_open() {
        let mut c = Channel {
            floor: Some(10),
            top: 15,
            open: [12, 14].into(),
            done: [13, 15].into(),
            marked: [11].into(),
            ..Channel::default()
        };
        c.owed = true;
        c.advance();
        assert_eq!(c.floor, Some(10), "a read is owed");
        c.owed = false;
        c.advance();
        assert_eq!((c.floor, &c.ended[..]), (Some(11), &[11][..]));
        c.open.remove(&12);
        c.done.insert(12);
        c.advance();
        assert_eq!((c.floor, c.done.clone()), (Some(13), [15].into()));
        c.open.remove(&14);
        c.marked.insert(14);
        c.advance();
        assert_eq!((c.floor, c.done.len()), (Some(15), 0));
        assert_eq!(c.ended, [11, 14], "the marks it passed end");
    }
}

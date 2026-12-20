//! The guild calendar (theseus-4zc4d; horizon HZ11, owner decision D-H7): the
//! next days of reminders, routine runs and milestones as scheduled events in
//! one guild's Events tab, a calendar every Discord client already shows, with
//! Discord's own "starting now" notice for anyone marked Interested.
//!
//! **Off by default** (`[discord.calendar] enabled`): off, nothing here runs
//! and not a request is made. On, nothing happens before Ready.
//!
//! - **One week, by whole local days.** The window is today and the next
//!   `days - 1` days in the daemon's zone, from today's local midnight to the
//!   one `days` later (`plan::week`); it moves at midnight, and a pass is made
//!   then, so the new day comes in once and the window does not roll between.
//!   A cap (`max_events`, `google_events`) is a time for the day: the start of
//!   the cap's last event, counting the day's earlier ones (`plan::cut_of`).
//!   An event that is over keeps its place until midnight, so no later one
//!   comes in as the day goes; one cancelled, or moved, before its time frees
//!   its place at the next pass (`plan::agenda_cut`; Google's read holds the
//!   day's past events itself, and one that is not whole only narrows the
//!   cap). Edits and cancellations still follow.
//! - **The mirror.** A pass reads `work.agenda`'s window once, takes the
//!   soonest `max_events` of its reminders, routine runs and milestones, and
//!   brings the guild's events to them: a new item is an event
//!   (`entity_type` 3, an external one, since an event needs a place and
//!   ours is a channel or "Theseus"), a moved one is edited, a cancelled one
//!   deleted, and one whose time has passed is settled (active, then
//!   completed: Discord moves a status only forward). Each occurrence of a
//!   series is its own event: the scheduled-event model has no recurrence
//!   rule the bot could set. twilight types none, and an event Discord has
//!   begun cannot be given one.
//! - **Found again.** Each event's id is kept in META under `discord.calendar`
//!   by the item's key (the work's id and the occurrence), and its description
//!   ends with `theseus-calendar:<key>`. The first pass of a run lists the
//!   guild's events and reconciles the two, so a restart makes no duplicate
//!   even when the write that named an event was lost, and a doubled event is
//!   deleted.
//! - **The pace.** A change to the board's wakes, routines or projects waits
//!   10 minutes (from the first change, so a burst is one pass); an event's
//!   settling waits a minute after its time; a pass at local midnight moves
//!   the window; and one at least every six hours lists the guild again. A
//!   pass writes only what differs, so a steady day writes nothing but the
//!   settling of events that are over.
//! - **Private stays private.** The guild must be one the bindings file trusts
//!   (`private = true`); where it is not, nothing is written and health says
//!   why, and a pass that finds the bindings file read live no longer trusts
//!   it takes down the events it made and writes nothing more. An event is
//!   named for its title only when the item speaks in a private place, else
//!   `Theseus · reminder`, and a title with a figure of money is never shown
//!   (`plan::name_of`).
//! - **Google's events** (issue 129). A pass also reads the Google calendars
//!   the daemon reads, over the same window, through `Core::calendar_mirror`,
//!   and mirrors the soonest `google_events` of them, one way: a personal
//!   event by its title and place, with its Google Calendar entry's link in
//!   its description when Google gave one, a work event as "Busy" at
//!   "Calendar" with no link and nothing else (core's `google::mirror` judges
//!   it, fail closed, and hands over only a `Face`). With `work = "open"`
//!   (issue 138; the pass hands the setting to `Core::calendar_mirror`) a work
//!   event shows as a personal one does, link and all; one marked private in
//!   Google, a free/busy block, one the guard could not read and every event
//!   of a calendar not read whole stay Busy. Health's binding line says which
//!   (`calendar_work`, set when the calendar starts).
//!   An edit follows at the next pass (one at least every
//!   15 minutes while Google is mirrored), a cancelled or declined event's goes,
//!   and when a calendar could not be read none of Google's is deleted. A
//!   Google event stands while it runs and is settled at its end. The
//!   store keeps each event's key, its times and a digest of what it shows,
//!   never its words; no event's words reach a row, a log line or health.
//! - **The guild's limit** is 100 active and scheduled events (Discord's
//!   published figure, and its error 30038 when passed). `max_events` stays at
//!   50 or less, the guild's own events are counted at each listing, and a
//!   refusal is told once in health and the writes go on without it.
//! - **A refused write** (issue 129). Discord refusing one write for what it
//!   asked (a 400 and the like, `rest::Fail::item`) skips that item: the
//!   pass goes on with the rest, and the next pass, at its usual pace, tries
//!   it again. Each new refusal is told once with its operation, the item's
//!   key (a work id and occurrence, or `gcal-` and a digest of Google's id:
//!   never an address) and the fields Discord's `errors` named, never a
//!   title, description, link or place. A refused edit that would have made
//!   an event Busy deletes it instead (fail closed). A 401 or 403, a full
//!   guild, a rate limit past its wait or no answer still end the pass, as
//!   they say something of every write. Health's `calendar` says what is
//!   wrong while it is, and is cleared by a pass that writes all it meant to.
//! - **Health says each pass** (issue 141). Health's `calendar_pass` says
//!   when the last pass ran and what it wrote (created, edited, deleted,
//!   unchanged, and settled when any); a pass put off (Discord not answering
//!   or a rate limit past its wait, or the work board unread) says when and
//!   why, beside the last pass that ran. A 403 gives the grant link for the
//!   guild: the invite with the events permissions
//!   (`guilds::invite_permissions`), that guild preselected.
//! - **An event under way is not edited.** Discord begins an external event
//!   at its start, and ends it at its end, by itself. The live 400 of
//!   2026-12-14 (an `edit`, 50035, before Discord's fields were kept) is most
//!   likely an edit to a Google event under way: a hypothesis from the code
//!   and Discord's rules, not seen in Discord's answer. So one under way is
//!   left as it shows until its end, deleted when moved, and edited only to
//!   show less (turned to work: Busy, and deleted if that edit is refused,
//!   which also tells the field Discord names) (`plan::diff`).
//! - **A change of `work` rewrites what stands** (issue 138). The store keeps
//!   each event's face digest, so the first pass after a restart with the
//!   setting changed edits every mirrored work event to its new face: to its
//!   title, place and link for `open`, to Busy with no link for `busy`. The
//!   rule above holds: a work event under way when the setting turns to
//!   `open` keeps Busy until it ends (showing more is not an edit made to an
//!   event under way), and one under way when it turns to `busy` is edited to
//!   Busy at once.
//!
//! Tests: `tests_gateway/calendar.rs` through the stand-in's scheduled-event
//! routes; `plan.rs`'s own for the rules.

mod plan;
mod rest;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_core::config::calendar::{CalendarConfig, Work, GUILD_EVENT_LIMIT};
use theseus_core::config::DiscordConfig;
use theseus_core::google::mirror::{MirrorRead, Mirrored};
use theseus_core::push::WorkScope;
use theseus_core::Core;
use theseus_protocol::work::horizon::AgendaParams;
use theseus_protocol::work::WorkKind;
use theseus_protocol::{notify, Message, WorkChanged};
use tokio::sync::mpsc;
use tokio::time::Instant;
use twilight_model::util::Timestamp;

use self::plan::{Entry, Item, Op, Shown};
use self::rest::{Fail, Rest};
use super::Shared;
use crate::bindings::Bindings;

/// The META key holding the events made.
const META_KEY: &str = "discord.calendar";
/// The work-board watch's connection name.
const CONN: &str = "discord-calendar";

/// How the calendar paces itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pace {
    /// A change waits this long, measured from the first of a burst, and a
    /// pass follows another by at least as long.
    pub(crate) debounce: Duration,
    /// An event is settled this long after its time.
    pub(crate) grace: Duration,
    /// A pass at least this often, to roll the window.
    pub(crate) every: Duration,
    /// An item starting sooner than this from now is left alone: Discord
    /// refuses a start in the past, and a pass is not instant.
    pub(crate) lead_ms: u64,
    /// While Google's events are mirrored, a pass at least this often, so
    /// an edit or a cancellation there follows.
    pub(crate) google: Duration,
}

impl Pace {
    const LIVE: Pace = Pace {
        debounce: Duration::from_secs(600),
        grace: Duration::from_secs(60),
        every: Duration::from_secs(6 * 3600),
        lead_ms: 30_000,
        google: Duration::from_secs(900),
    };
}

/// A test's Google, by the state dir of the core it runs: what
/// `Core::calendar_mirror` would answer (the guard itself is core's, and
/// tested there).
#[cfg(test)]
pub(crate) static GOOGLE: std::sync::Mutex<
    Vec<(String, Option<theseus_core::google::mirror::MirrorRead>)>,
> = std::sync::Mutex::new(Vec::new());

/// A test's Google as it answers a pass whose `work` is `open` (issue 138),
/// by the state dir; without an entry here, `GOOGLE`'s answers either way.
#[cfg(test)]
pub(crate) static GOOGLE_OPEN: std::sync::Mutex<
    Vec<(String, Option<theseus_core::google::mirror::MirrorRead>)>,
> = std::sync::Mutex::new(Vec::new());

/// Google's events over `from..to` as the mirror may show them under `work`;
/// None when Google, or its calendar, is off.
async fn google_of(
    core: &Arc<Core>,
    from: u64,
    to: u64,
    work: Work,
) -> Option<theseus_core::google::mirror::MirrorRead> {
    #[cfg(test)]
    {
        let dir = &core.cfg.server.state_dir;
        let open = GOOGLE_OPEN
            .lock()
            .unwrap()
            .iter()
            .find(|(d, _)| d == dir && work == Work::Open)
            .map(|(_, r)| r.clone());
        let any = || {
            GOOGLE
                .lock()
                .unwrap()
                .iter()
                .find(|(d, _)| d == dir)
                .map(|(_, r)| r.clone())
        };
        if let Some(r) = open.or_else(any) {
            // As Google's read is: the events that meet the window.
            return r.map(|mut r| {
                r.events.retain(|e| e.start_ms < to && e.end_ms > from);
                r
            });
        }
    }
    core.calendar_mirror(from, to, work).await
}

/// A test's pace, by the state dir of the core it runs (one entry per test's
/// scratch directory, so tests in one process do not meet).
#[cfg(test)]
pub(crate) static PACES: std::sync::Mutex<Vec<(String, Pace)>> = std::sync::Mutex::new(Vec::new());

fn pace_of(core: &Core) -> Pace {
    #[cfg(test)]
    if let Some((_, p)) = PACES
        .lock()
        .unwrap()
        .iter()
        .find(|(d, _)| *d == core.cfg.server.state_dir)
    {
        return *p;
    }
    let _ = core;
    Pace::LIVE
}

/// What the store remembers: the guild, the events made there, and the day
/// the window was drawn for.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    guild: String,
    entries: Vec<Entry>,
    #[serde(default)]
    day: Day,
}

/// The day the window was drawn for, by its local midnight, and its caps as
/// times (`plan::cut_of`): an item starting later waits for a later day.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Day {
    from_ms: u64,
    agenda_cut: Option<u64>,
    google_cut: Option<u64>,
    /// The agenda's items within the cap, by key and start
    /// (`plan::agenda_cut`): one that leaves the agenda once its time has
    /// come is over and keeps its place.
    #[serde(default)]
    held: Vec<(String, u64)>,
    /// Google's events from before midnight that stood at a pass today: each
    /// keeps its slot for the day, after it ends too.
    #[serde(default)]
    overnight: Vec<String>,
}

/// The running calendar; ended, with its watch, when dropped.
pub(super) struct Handle {
    task: tokio::task::JoinHandle<()>,
    core: Arc<Core>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.task.abort();
        self.core.bus.unwatch_work(CONN);
    }
}

/// Start the calendar at Ready, once: a second Ready finds it running. Off,
/// untrusted, or without a token it starts nothing (and the last two say why).
/// `app` is the application's id, as Ready names it: a 403's grant link
/// names it.
pub(super) fn ready(
    slot: &mut Option<Handle>,
    shared: &Arc<Shared>,
    cfg: &DiscordConfig,
    bindings: &Bindings,
    app: u64,
) {
    let c: &CalendarConfig = &cfg.calendar;
    if !c.enabled || slot.is_some() {
        return;
    }
    let tell: Tell = {
        let shared = Arc::clone(shared);
        Arc::new(move |why: String| shared.board.error("calendar", None, why))
    };
    let health: Health = {
        let shared = Arc::clone(shared);
        Arc::new(move |now: Option<String>| shared.board.update(|s| s.calendar = now))
    };
    let passes: Health = {
        let shared = Arc::clone(shared);
        Arc::new(move |now: Option<String>| shared.board.update(|s| s.calendar_pass = now))
    };
    let Ok(_) = c.guild.parse::<u64>() else {
        return tell(format!("the guild {:?} is not a Discord id", c.guild));
    };
    if !bindings.trusted().contains(&c.guild) {
        tell(format!(
            "off: guild {} is not one the bindings file trusts (`private = true` on its [[guild]]); \
             the calendar's events are read by everyone in the guild, so nothing is written",
            c.guild
        ));
        // Events made while it was trusted are taken down: one pass that
        // writes nothing, only deletes ours.
        let saved: Option<Saved> = shared.core.store.get_meta(META_KEY).ok().flatten();
        let made = saved.is_some_and(|s| s.guild == c.guild && !s.entries.is_empty());
        let never: Trusted = Arc::new(|| false);
        let cx = made
            .then(|| Cx::open(&shared.core, c, HashMap::new(), 0, Arc::clone(&tell), never))
            .flatten()
            .map(|cx| cx.with_health(health).with_passes(passes).with_app(app));
        if let Some(mut cx) = cx {
            let core = Arc::clone(&shared.core);
            let again = pace_of(&core).debounce;
            // Until every event made is gone: a listing or a delete that fails
            // is tried again.
            let task = tokio::spawn(async move {
                loop {
                    let _ = cx.pass().await;
                    if cx.entries.is_empty() {
                        break;
                    }
                    tokio::select! {
                        () = tokio::time::sleep(again) => {}
                        () = cx.core.outbox.stopped() => break,
                    }
                }
            });
            *slot = Some(Handle { task, core });
        }
        return;
    }
    let names = bindings
        .channel
        .iter()
        .filter(|ch| ch.guild == c.guild)
        .map(|ch| {
            (
                ch.id.clone(),
                format!("#{}", ch.name.as_deref().unwrap_or("channel")),
            )
        })
        .collect();
    let pace = pace_of(&shared.core);
    // The bindings file read live: a guild it stops trusting gets no more.
    let trusted: Trusted = {
        let shared = Arc::clone(shared);
        let guild = c.guild.clone();
        Arc::new(move || shared.place_bits.trusts(&guild))
    };
    let Some(cx) = Cx::open(
        &shared.core,
        c,
        names,
        pace.lead_ms,
        Arc::clone(&tell),
        trusted,
    ) else {
        return tell("off: the bot's token is not ready".into());
    };
    let cx = cx.with_health(health).with_passes(passes).with_app(app);
    // Health's binding line says what a work event shows (issue 138).
    let work = c.work.word().to_string();
    shared.board.update(|s| s.calendar_work = Some(work));
    let core = Arc::clone(&shared.core);
    let task = tokio::spawn(run(cx, pace));
    *slot = Some(Handle { task, core });
}

type Tell = Arc<dyn Fn(String) + Send + Sync>;
/// Sets health's `calendar`: what is wrong, or None.
pub(crate) type Health = Arc<dyn Fn(Option<String>) + Send + Sync>;
/// Whether the bindings file trusts the calendar's guild now.
pub(crate) type Trusted = Arc<dyn Fn() -> bool + Send + Sync>;

/// What a pass works with.
pub(crate) struct Cx {
    core: Arc<Core>,
    rest: Rest,
    guild: u64,
    guild_id: String,
    days: u32,
    /// The day the window is drawn for, and its caps.
    day: Day,
    max: usize,
    /// At most this many of Google's events; 0 mirrors none.
    google_max: usize,
    /// What a Google event known to be work shows (issue 138).
    work: Work,
    trusted: Trusted,
    /// The events made, by key; Discord's listing corrects them.
    entries: Vec<Entry>,
    /// Events in the guild that are not ours, as the last listing counted.
    foreign: usize,
    listed: bool,
    /// The kinds of trouble told since the last pass that went through
    /// whole: each is told once while it lasts, and again if it comes back.
    told: HashSet<&'static str>,
    tell: Tell,
    /// The writes Discord refused at the last pass, by operation and key,
    /// with what was told of each: a refusal told is not told again at every
    /// pass, a different one is.
    refused: HashMap<String, String>,
    /// This pass's refusals of one item each (by operation and key, what was
    /// told, and what health says of it), and why it stopped, if it did.
    skipped: Vec<(String, String, String)>,
    stopped: Option<String>,
    /// This pass ended early (`refused`).
    aborted: bool,
    /// Health's `calendar`, and what it last said.
    health: Option<Health>,
    shown: Option<String>,
    /// Health's `calendar_pass` (issue 141): when the last pass ran and what
    /// it wrote, and a pass put off.
    passes: Option<Health>,
    /// This pass's writes.
    tally: Tally,
    /// Why this pass was put off (Discord or the work board not answering).
    put_off: Option<String>,
    /// What the last pass that ran said, kept under a pass put off.
    last_ran: Option<String>,
    /// The application's id, for the grant link a 403 gives; 0 when not
    /// known (no link).
    app: u64,
    /// Channel id → `#name`, for the trusted guild's bound channels.
    names: HashMap<String, String>,
    lead_ms: u64,
}

/// A pass stops here: Discord refused us, or is not answering.
struct Abort;

/// The watch, then the passes: the first at once, then on a change after the
/// debounce, on an event's time passing, and every `every`.
async fn run(mut cx: Cx, pace: Pace) {
    let (tx, mut feed) = mpsc::unbounded_channel::<Message>();
    let mut watched = match cx.core.push.ensure(&cx.core).await {
        Ok(()) => {
            cx.core
                .bus
                .watch_work(CONN, tx, WorkScope::default(), false);
            true
        }
        Err(e) => {
            tracing::warn!(error = %e, "discord: the calendar cannot watch the work board");
            false
        }
    };
    let start = Instant::now();
    let mut change_at: Option<Instant> = Some(start);
    let mut every_at = start + pace.every;
    let mut google_at = (cx.google_max > 0).then(|| start + pace.google);
    let mut midnight_at = cx.midnight_at();
    let mut settle_at: Option<Instant> = None;
    let mut last_pass: Option<Instant> = None;
    loop {
        let settle = settle_at.map(|s| match last_pass {
            Some(l) => s.max(l + pace.debounce),
            None => s,
        });
        let due = [
            change_at,
            settle,
            Some(every_at),
            google_at,
            Some(midnight_at),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(every_at);
        tokio::select! {
            m = feed.recv(), if watched => {
                let Some(m) = m else { watched = false; continue };
                if changed(&m) && change_at.is_none() {
                    change_at = Some(Instant::now() + pace.debounce);
                }
            }
            () = tokio::time::sleep_until(due) => {
                if due >= every_at {
                    cx.listed = false;
                    every_at = Instant::now() + pace.every;
                }
                if google_at.is_some_and(|g| due >= g) {
                    google_at = Some(Instant::now() + pace.google);
                }
                change_at = None;
                let earliest = cx.pass().await;
                midnight_at = cx.midnight_at();
                last_pass = Some(Instant::now());
                let now_ms = cx.core.kernel.now_ms();
                settle_at = earliest.map(|at| {
                    Instant::now() + Duration::from_millis(at.saturating_sub(now_ms)) + pace.grace
                });
            }
            () = cx.core.outbox.stopped() => break,
        }
    }
    cx.core.bus.unwatch_work(CONN);
}

/// Whether a work-board change can move the agenda: a wake, a routine or a
/// project changed, or something went.
fn changed(m: &Message) -> bool {
    let Message::Notification(n) = m else {
        return false;
    };
    if n.method != notify::WORK_CHANGED {
        return false;
    }
    let Ok(c) = serde_json::from_value::<WorkChanged>(n.params.clone()) else {
        return false;
    };
    !c.gone.is_empty()
        || c.views.iter().any(|v| {
            matches!(
                v.kind,
                WorkKind::Wake | WorkKind::Routine | WorkKind::Project
            )
        })
}

/// An RFC 3339 time for Discord.
fn stamp(ms: u64) -> String {
    Timestamp::from_micros(ms as i64 * 1000)
        .map(|t| t.iso_8601().to_string())
        .unwrap_or_default()
}

/// Milliseconds from Discord's time.
fn unstamp(s: &str) -> Option<u64> {
    let micros = s.parse::<Timestamp>().ok()?.as_micros();
    u64::try_from(micros / 1000).ok()
}

impl Cx {
    /// A pass's context for `c`, with the events the store remembers. None
    /// until the bot's token resolves.
    pub(crate) fn open(
        core: &Arc<Core>,
        c: &CalendarConfig,
        names: HashMap<String, String>,
        lead_ms: u64,
        tell: Tell,
        trusted: Trusted,
    ) -> Option<Self> {
        let saved: Saved = core
            .store
            .get_meta(META_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        let entries = if saved.guild == c.guild {
            saved.entries
        } else {
            Vec::new()
        };
        let day = if saved.guild == c.guild {
            saved.day
        } else {
            Day::default()
        };
        Some(Self {
            core: Arc::clone(core),
            rest: Rest::of(core)?.guarded(Arc::clone(&trusted)),
            guild: c.guild.parse().ok()?,
            guild_id: c.guild.clone(),
            days: c.days,
            day,
            max: c.max_events as usize,
            google_max: c.google_events as usize,
            work: c.work,
            trusted,
            entries,
            foreign: 0,
            listed: false,
            told: HashSet::new(),
            tell,
            refused: HashMap::new(),
            skipped: Vec::new(),
            stopped: None,
            aborted: false,
            health: None,
            shown: None,
            passes: None,
            tally: Tally::default(),
            put_off: None,
            last_ran: None,
            app: 0,
            names,
            lead_ms,
        })
    }

    /// This, telling health's `calendar` what is wrong while it is.
    pub(crate) fn with_health(mut self, health: Health) -> Self {
        self.health = Some(health);
        self
    }

    /// This, telling health's `calendar_pass` when each pass ran and what it
    /// did, or that it was put off (issue 141).
    pub(crate) fn with_passes(mut self, passes: Health) -> Self {
        self.passes = Some(passes);
        self
    }

    /// This, with the application's id for a 403's grant link.
    pub(crate) fn with_app(mut self, app: u64) -> Self {
        self.app = app;
        self
    }

    /// Health's `calendar_pass` after a pass: when it ran and what it wrote,
    /// or, put off, when and why, with the last pass that ran.
    fn said_pass(&mut self) {
        let core = &self.core;
        let when = theseus_kernel::cron::when(&core.kernel.config().zone, core.kernel.now_ms());
        let line = match self.put_off.take() {
            Some(why) => {
                tracing::info!(why = %why, "discord: a calendar pass was put off");
                let wrote = match self.tally.wrote() {
                    true => format!(" (it had written: {})", self.tally.said()),
                    false => String::new(),
                };
                let last = match &self.last_ran {
                    Some(l) => format!("; {l}"),
                    None => String::new(),
                };
                format!("a pass put off {when}: {why}{wrote}; the next pass tries again{last}")
            }
            None => {
                let early = match self.aborted {
                    true => ", stopped early",
                    false => "",
                };
                let ran = format!("last pass {when}: {}{early}", self.tally.said());
                self.last_ran = Some(ran.clone());
                ran
            }
        };
        if let Some(p) = &self.passes {
            p(Some(line));
        }
    }

    /// Tell health once per kind of trouble while it lasts.
    fn say(&mut self, kind: &'static str, why: String) {
        if self.told.insert(kind) {
            (self.tell)(why);
        }
    }

    /// Discord refused this one write for what it asked: the item is
    /// skipped, and the pass goes on. Told when it is new, or not what was
    /// told of the item at the last pass; never faster than the passes.
    fn skip(&mut self, what: &str, key: &str, f: &Fail, then: &str) {
        let told = format!("{what} of {key}: {f}");
        let at = format!("{what} {key}");
        if self.refused.get(&at) != Some(&told) {
            (self.tell)(format!(
                "{told}; that item is skipped{then}, the rest of the pass went on, and the next \
                 pass tries it again"
            ));
        }
        let named = match f.named() {
            n if n.is_empty() => format!("{} ({})", f.status, f.code),
            n => n,
        };
        let note = format!("{what} {key}: {named}");
        self.skipped.push((at, told, note));
    }

    /// Health's `calendar` after a pass: what is wrong, or nothing once a
    /// pass went through whole (which also ends each trouble told, so it is
    /// told again if it comes back). Small: why the pass stopped, and the
    /// first three items refused.
    fn after_pass(&mut self) {
        let notes: Vec<String> = self.skipped.iter().map(|(_, _, n)| n.clone()).collect();
        // A pass that stopped early did not visit every write: what it did
        // not reach keeps what was told of it.
        if !self.aborted {
            self.refused.clear();
        }
        self.refused
            .extend(self.skipped.drain(..).map(|(k, told, _)| (k, told)));
        let items = (!notes.is_empty()).then(|| {
            let mut s = format!(
                "refused by Discord: {}",
                notes[..notes.len().min(3)].join("; ")
            );
            if notes.len() > 3 {
                s.push_str(&format!("; and {} more", notes.len() - 3));
            }
            s
        });
        let now = match (self.stopped.take(), items) {
            (Some(stop), Some(items)) => Some(format!("{stop}; {items}")),
            (a, b) => a.or(b),
        };
        if now.is_none() {
            self.told.clear();
        }
        if now != self.shown {
            if let Some(h) = &self.health {
                h(now.clone());
            }
            self.shown = now;
        }
    }

    fn save(&self) {
        let saved = Saved {
            guild: self.guild_id.clone(),
            entries: self.entries.clone(),
            day: self.day.clone(),
        };
        if let Err(e) = self.core.store.put_meta(META_KEY, &saved) {
            tracing::warn!(error = %format!("{e:#}"), "discord: the calendar's events are not saved");
        }
    }

    /// One pass. The time of the earliest event still standing, when there is one.
    pub(crate) async fn pass(&mut self) -> Option<u64> {
        let now = self.core.kernel.now_ms();
        self.pass_at(now).await
    }

    /// A pass as at `now` (a test's clock may be a day ahead of the kernel's).
    pub(crate) async fn pass_at(&mut self, now: u64) -> Option<u64> {
        let core = Arc::clone(&self.core);
        self.tally = Tally::default();
        if core.push.ensure(&core).await.is_err() {
            self.put_off = Some("the work board could not be read".into());
            self.said_pass();
            return self.earliest();
        }
        self.skipped.clear();
        self.stopped = None;
        self.aborted = false;
        let zone = &core.kernel.config().zone;
        let (from, _, to) = plan::week(now, zone, self.days);
        let agenda = core.push.work_agenda(
            &AgendaParams {
                from_ms: from,
                to_ms: to,
                roots: None,
            },
            &WorkScope::default(),
            zone,
        );
        if !(self.trusted)() {
            let _ = self.take_down().await;
            self.stopped.get_or_insert_with(|| {
                "off: the guild is no longer trusted; its events are taken down".into()
            });
            self.after_pass();
            self.said_pass();
            return self.earliest();
        }
        let google = match self.google_max {
            0 => None,
            _ => google_of(&core, from, to, self.work).await,
        };
        self.draw(from, now, &agenda.lines, google.as_ref());
        let _ = self.apply(&agenda.lines, google.as_ref(), now).await;
        self.after_pass();
        self.said_pass();
        self.earliest()
    }

    /// The day's caps, drawn afresh at a new day. Within a day an event that
    /// is over keeps its place, so no later one comes in before midnight,
    /// while one cancelled or moved before its time frees it. Saved when they
    /// change.
    fn draw(
        &mut self,
        from: u64,
        now: u64,
        lines: &[theseus_protocol::work::horizon::AgendaLine],
        google: Option<&MirrorRead>,
    ) {
        let mut day = if self.day.from_ms == from {
            self.day.clone()
        } else {
            Day {
                from_ms: from,
                ..Day::default()
            }
        };
        let (cut, held) = plan::agenda_cut(plan::starts_of(lines), &day.held, now, self.max);
        (day.agenda_cut, day.held) = (cut, held);
        if let Some(g) = google {
            // Google's read holds the day's events that are over (the window
            // starts at midnight), so the cap is drawn from it whole; a read
            // that missed a calendar only narrows it. An event from before
            // midnight that stands here (overnight) takes its slot for the
            // day, and keeps it when it ends.
            let stands = |k: &str| {
                day.overnight.iter().any(|o| o == k) || self.entries.iter().any(|e| e.key == k)
            };
            let counted: Vec<&Mirrored> = g
                .events
                .iter()
                .filter(|e| e.start_ms >= from || stands(&e.key))
                .collect();
            day.overnight = counted
                .iter()
                .filter(|e| e.start_ms < from)
                .map(|e| e.key.clone())
                .collect();
            let starts = counted.iter().map(|e| e.start_ms).collect();
            let cut = plan::cut_of(starts, self.google_max);
            day.google_cut = if g.whole {
                cut
            } else {
                plan::narrower(day.google_cut, cut)
            };
        }
        if day != self.day {
            self.day = day;
            self.save();
        }
    }

    /// When the next local day begins, as an instant, a second after it.
    fn midnight_at(&self) -> Instant {
        let now = self.core.kernel.now_ms();
        let (_, next, _) = plan::week(now, &self.core.kernel.config().zone, 1);
        Instant::now() + Duration::from_millis(next.saturating_sub(now) + 1000)
    }

    /// The guild is no longer one the bindings file trusts: the events made
    /// there are deleted (their words go with them), and nothing more is
    /// written until it is trusted again.
    async fn take_down(&mut self) -> Result<(), Abort> {
        self.say(
            "untrusted",
            format!(
                "off: guild {} is no longer one the bindings file trusts (`private = true` on its \
                 [[guild]]); the calendar takes down the events it made there and writes nothing more",
                self.guild
            ),
        );
        if !self.listed {
            self.reconcile().await?;
        }
        for e in self.entries.clone() {
            match self.rest.delete(self.guild, &e.event_id).await {
                Ok(()) => self.tally.deleted += 1,
                Err(f) if f.gone() => {}
                Err(f) if f.item() => {
                    self.skip("delete", &e.key, &f, "");
                    continue;
                }
                Err(f) => return self.refused("delete", &f),
            }
            self.forget(&e.key);
        }
        Ok(())
    }

    /// When the next event standing is to be settled.
    fn earliest(&self) -> Option<u64> {
        self.entries.iter().map(plan::settles_at).min()
    }

    async fn apply(
        &mut self,
        lines: &[theseus_protocol::work::horizon::AgendaLine],
        google: Option<&MirrorRead>,
        now: u64,
    ) -> Result<(), Abort> {
        if !self.listed {
            self.reconcile().await?;
        }
        let core = Arc::clone(&self.core);
        let names = self.names.clone();
        let lines = crate::render::leaving::copy(&core.exits, &lines.to_vec()).unwrap_or_default();
        let cap = (self.max, self.day.agenda_cut);
        let stands = |k: &str| self.entries.iter().any(|e| e.key == k);
        let mut want = plan::items(&lines, now, self.lead_ms, cap, stands, |l| {
            let Some(sid) = l.session_id.as_deref() else {
                return Shown::default();
            };
            if !core.runner.speaks_privately(sid) {
                return Shown::default();
            }
            let place = core
                .outbox
                .try_target(sid)
                .ok()
                .flatten()
                .and_then(|t| t.strip_prefix("discord:channel:").map(str::to_string))
                .and_then(|id| names.get(&id))
                .map(|name| core.exits.text(name).0.into_owned());
            Shown { title: true, place }
        });
        if let Some(g) = google {
            let mask = |t: &str| core.exits.text(t).0.into_owned();
            let standing = |k: &str| self.entries.iter().any(|e| e.key == k);
            want.extend(plan::google_items(
                &g.events,
                now,
                self.lead_ms,
                (self.google_max, self.day.google_cut),
                standing,
                mask,
            ));
        }
        // A calendar that could not be read whole may hold the events missing
        // here: none of Google's goes, and each one standing shows Busy (it
        // may have turned to work) until every calendar reads whole again.
        if google.is_some_and(|g| !g.whole) {
            let missing: Vec<Item> = self
                .entries
                .iter()
                .filter(|e| plan::is_google(&e.key) && !want.iter().any(|i| i.key == e.key))
                .map(plan::busy_item)
                .collect();
            want.extend(missing);
        }
        let mut ops = plan::diff(&self.entries, &want, now, usize::MAX);
        // Each op but a create touches one event of ours: the rest stand as they are.
        let touched = ops.iter().filter(|o| !matches!(o, Op::Create(_))).count();
        self.tally.unchanged = self.entries.len().saturating_sub(touched);
        // The guild's room: its limit, less what stands and is not ours, less
        // what stands of ours, plus what this pass removes.
        let removals = ops
            .iter()
            .filter(|o| matches!(o, Op::Settle(_) | Op::Delete(_)))
            .count();
        let room = (GUILD_EVENT_LIMIT as usize).saturating_sub(self.foreign + self.entries.len())
            + removals;
        let mut made = 0;
        let mut held_back = false;
        ops.retain(|o| {
            if !matches!(o, Op::Create(_)) {
                return true;
            }
            made += 1;
            held_back |= made > room;
            made <= room
        });
        if held_back {
            self.full_guild(format!(
                "the guild holds {} events and Discord allows {GUILD_EVENT_LIMIT}: the calendar \
                 waits for room",
                self.foreign + self.entries.len()
            ));
        }
        // One write Discord refuses for what it asked skips its item alone
        // (`write`); only a refusal of every write ends the pass.
        for op in ops {
            self.write(op).await?;
        }
        Ok(())
    }

    /// The guild has no room for another event: told once while it lasts,
    /// and said in health.
    fn full_guild(&mut self, why: String) {
        self.aborted = true;
        self.say("full", why);
        if self.stopped.is_none() {
            self.stopped = Some("waiting for room: the guild is full".into());
        }
    }

    /// The first pass of a run (and one in six hours): the guild's events
    /// listed, ours matched to what the store holds by their marker, a
    /// doubled one deleted, one that is gone forgotten, one the store lost
    /// adopted, the rest counted as the guild's own.
    async fn reconcile(&mut self) -> Result<(), Abort> {
        let listed = match self.rest.list(self.guild).await {
            Ok(l) => l,
            Err(f) => return self.refused("list", &f),
        };
        let mut found: Vec<Entry> = Vec::new();
        let mut foreign = 0;
        for ev in &listed {
            let status = ev["status"].as_u64().unwrap_or(0) as u8;
            if !(1..=2).contains(&status) {
                continue;
            }
            // Only a key the calendar makes is ours: anyone who may manage
            // events may write a marker, and a key reaches logs and health.
            let marked = plan::marker_of(ev["description"].as_str().unwrap_or(""))
                .filter(|k| plan::sound_key(k));
            let at = ev["scheduled_start_time"].as_str().and_then(unstamp);
            let (Some(key), Some(at_ms)) = (marked, at) else {
                foreign += 1;
                continue;
            };
            found.push(Entry {
                key: key.to_string(),
                event_id: ev["id"].as_str().unwrap_or_default().to_string(),
                at_ms,
                end_ms: ev["scheduled_end_time"]
                    .as_str()
                    .and_then(unstamp)
                    .unwrap_or(at_ms),
                face: plan::face_of(
                    ev["name"].as_str().unwrap_or_default(),
                    ev["entity_metadata"]["location"]
                        .as_str()
                        .unwrap_or_default(),
                    plan::link_of(ev["description"].as_str().unwrap_or_default()),
                ),
                status,
            });
        }
        // One event to a key: the one the store names, else the first listed.
        let mut ours: Vec<Entry> = Vec::new();
        let mut doubled: Vec<(String, String)> = Vec::new();
        for e in &found {
            let named = |x: &Entry| {
                self.entries
                    .iter()
                    .any(|k| k.key == x.key && k.event_id == x.event_id)
            };
            let rivals: Vec<&Entry> = found.iter().filter(|x| x.key == e.key).collect();
            let keeper = rivals
                .iter()
                .find(|x| named(x))
                .or(rivals.first())
                .map(|x| x.event_id.as_str());
            if keeper == Some(e.event_id.as_str()) {
                ours.push(e.clone());
            } else {
                doubled.push((e.key.clone(), e.event_id.clone()));
            }
        }
        self.foreign = foreign;
        // A doubled event whose delete is refused stays in the guild: the next
        // pass lists it again and tries once more, and health says it.
        let mut again = false;
        for (key, id) in doubled {
            match self.rest.delete(self.guild, &id).await {
                Ok(()) => self.tally.deleted += 1,
                Err(f) if f.gone() => {}
                Err(f) if f.item() => {
                    self.skip("delete of a doubled event", &key, &f, "");
                    again = true;
                }
                Err(f) => self.refused("delete", &f)?,
            }
        }
        self.entries = ours;
        self.listed = !again;
        self.save();
        Ok(())
    }

    /// A refusal that ends the pass: the bot may not manage events, Discord
    /// is not answering, or something else said of every write. Told once
    /// while it lasts, except what passes, and said in health.
    fn refused(&mut self, what: &str, f: &Fail) -> Result<(), Abort> {
        self.aborted = true;
        if f.forbidden() {
            let grant = match self.app {
                0 => String::new(),
                app => format!(
                    "; grant it with {}",
                    super::guilds::invite_link(app, true, Some(self.guild))
                ),
            };
            self.say(
                "forbidden",
                format!(
                    "Discord refused it (403): the bot needs the Manage Events permission in guild {}; \
                     the calendar writes nothing until it has it{grant}",
                    self.guild
                ),
            );
            self.stopped =
                Some("stopped: Discord refused it (403); the bot needs Manage Events".into());
            return Err(Abort);
        }
        if f.transient() {
            let status = match f.status {
                0 => "no answer".to_string(),
                n => n.to_string(),
            };
            self.stopped = Some(format!(
                "stopped: Discord did not answer the {what} ({status}); the next pass tries again"
            ));
            self.put_off = Some(format!("Discord did not answer the {what} ({status})"));
            return Err(Abort);
        }
        self.say("refused", format!("{what}: {f}"));
        self.stopped = Some(format!(
            "stopped: the {what} was refused ({} {})",
            f.status, f.code
        ));
        Err(Abort)
    }

    /// One write, and the store told of it. A create or an edit asks the
    /// bindings file again first: a pass that waited out a rate limit may
    /// have outlived the guild's trust.
    async fn write(&mut self, op: Op) -> Result<(), Abort> {
        if matches!(op, Op::Create(_) | Op::Edit(..)) && !(self.trusted)() {
            return Err(Abort);
        }
        match op {
            Op::Settle(e) => self.settle(e).await,
            Op::Delete(e) => {
                match self.rest.delete(self.guild, &e.event_id).await {
                    Ok(()) => self.tally.deleted += 1,
                    Err(f) if f.gone() => {}
                    Err(f) if f.item() => {
                        self.skip("delete", &e.key, &f, "");
                        return Ok(());
                    }
                    Err(f) => return self.refused("delete", &f),
                }
                self.forget(&e.key);
                Ok(())
            }
            Op::Edit(e, i) => {
                let mut body = json!({
                    "name": i.name,
                    "description": plan::description(i.kind, &i.key, i.link.as_deref()),
                    "scheduled_end_time": stamp(i.end_ms),
                    "entity_metadata": {"location": i.location},
                });
                // An unchanged start is not sent: an event under way has a start
                // in the past, which Discord refuses.
                if e.at_ms != i.at_ms {
                    body["scheduled_start_time"] = json!(stamp(i.at_ms));
                }
                match self.rest.edit(self.guild, &e.event_id, &body).await {
                    Ok(_) => {
                        self.tally.edited += 1;
                        self.remember(Entry {
                            event_id: e.event_id,
                            status: e.status,
                            ..entry_of(&i, "")
                        });
                        Ok(())
                    }
                    Err(f) if f.gone() => {
                        self.forget(&e.key);
                        Ok(())
                    }
                    Err(f) if f.item() => {
                        // An event that was to show Busy must not go on
                        // showing more: it is deleted instead (fail closed).
                        let busy = plan::busy_face();
                        if i.face() != busy || e.face == busy {
                            self.skip("edit", &e.key, &f, "");
                            return Ok(());
                        }
                        self.skip(
                            "edit",
                            &e.key,
                            &f,
                            ", and its event is to be deleted instead, as it was to show Busy",
                        );
                        match self.rest.delete(self.guild, &e.event_id).await {
                            Ok(()) => self.tally.deleted += 1,
                            Err(g) if g.gone() => {}
                            Err(g) if g.item() => {
                                self.skip("delete", &e.key, &g, "");
                                return Ok(());
                            }
                            Err(g) => return self.refused("delete", &g),
                        }
                        self.forget(&e.key);
                        Ok(())
                    }
                    Err(f) => self.refused("edit", &f),
                }
            }
            Op::Create(i) => {
                let body = json!({
                    "name": i.name,
                    "description": plan::description(i.kind, &i.key, i.link.as_deref()),
                    "scheduled_start_time": stamp(i.at_ms),
                    "scheduled_end_time": stamp(i.end_ms),
                    "entity_type": 3,
                    "privacy_level": 2,
                    "entity_metadata": {"location": i.location},
                });
                match self.rest.create(self.guild, &body).await {
                    Ok(v) => {
                        self.tally.created += 1;
                        let id = v["id"].as_str().unwrap_or_default();
                        self.remember(entry_of(&i, id));
                        Ok(())
                    }
                    Err(f) if f.full() => {
                        // No later create can be made: the pass ends here.
                        self.full_guild(format!(
                            "Discord refused a new event ({f}): the guild is full; the calendar waits for room"
                        ));
                        Err(Abort)
                    }
                    Err(f) if f.item() => {
                        self.skip("create", &i.key, &f, "");
                        Ok(())
                    }
                    Err(f) => self.refused("create", &f),
                }
            }
        }
    }

    /// An event whose time has passed: active, then completed. Discord moves
    /// a status forward only, so a scheduled event is started first; an event
    /// it will not move (it began or ended it itself, or it is gone) is let go,
    /// as it is Discord's to end. A refusal of every write (a 401 or 403, a
    /// rate limit, no answer) ends the pass, and the event is kept.
    async fn settle(&mut self, e: Entry) -> Result<(), Abort> {
        if e.status == 1 {
            match self
                .rest
                .edit(self.guild, &e.event_id, &json!({"status": 2}))
                .await
            {
                Ok(_) => self.set_status(&e.key, 2),
                Err(f) if !(f.item() || f.gone()) => return self.refused("settle", &f),
                Err(_) => {}
            }
        }
        match self
            .rest
            .edit(self.guild, &e.event_id, &json!({"status": 3}))
            .await
        {
            Ok(_) => self.tally.settled += 1,
            Err(f) if !(f.item() || f.gone()) => return self.refused("settle", &f),
            Err(_) => {}
        }
        self.forget(&e.key);
        Ok(())
    }

    fn set_status(&mut self, key: &str, status: u8) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.key == key) {
            e.status = status;
        }
    }

    fn remember(&mut self, e: Entry) {
        self.entries.retain(|x| x.key != e.key);
        self.entries.push(e);
        self.save();
    }

    fn forget(&mut self, key: &str) {
        self.entries.retain(|x| x.key != key);
        self.save();
    }
}

/// What one pass wrote (issue 141): health's `calendar_pass` says it.
#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    created: usize,
    edited: usize,
    deleted: usize,
    /// Events over, completed.
    settled: usize,
    /// Events of ours the pass left as they stand.
    unchanged: usize,
}

impl Tally {
    /// `2 created, 1 edited, 0 deleted, 5 unchanged`, and the settled when
    /// there are any.
    fn said(&self) -> String {
        let mut s = format!(
            "{} created, {} edited, {} deleted, {} unchanged",
            self.created, self.edited, self.deleted, self.unchanged
        );
        if self.settled > 0 {
            s.push_str(&format!(", {} settled", self.settled));
        }
        s
    }

    /// Whether it wrote anything.
    fn wrote(&self) -> bool {
        self.created + self.edited + self.deleted + self.settled > 0
    }
}

fn entry_of(i: &Item, id: &str) -> Entry {
    Entry {
        key: i.key.clone(),
        event_id: id.to_string(),
        at_ms: i.at_ms,
        end_ms: i.end_ms,
        face: i.face(),
        status: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_goes_to_discord_and_back() {
        let ms = 1_790_000_123_000;
        assert_eq!(unstamp(&stamp(ms)), Some(ms));
        assert_eq!(unstamp("not a time"), None);
    }
}

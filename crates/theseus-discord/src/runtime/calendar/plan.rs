//! The calendar's rules, pure: which agenda lines and Google events become
//! events, what an event is named, and what a pass must do to bring Discord's
//! events to the agenda's next days (theseus-4zc4d; Google's, issue 129). No
//! clock, no network, no store.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use theseus_core::google::mirror::{Face, Mirrored, BUSY, KEY_PREFIX};
use theseus_protocol::work::horizon::{AgendaLine, AgendaWhat};

/// Discord's limit on an event's name, in characters.
pub(super) const NAME_MAX: usize = 100;
/// And on its description.
pub(super) const DESC_MAX: usize = 1000;
/// What an event's description ends with, so a restart finds its events
/// again even when the store lost the write that named them.
pub(super) const MARK: &str = "theseus-calendar:";
/// The place a Google event shows when it may show none, or has none: Discord
/// wants one for an external event.
pub(super) const NO_PLACE: &str = "Calendar";

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;

/// What an event stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Reminder,
    Run,
    Milestone,
    /// An event of the Google calendars the daemon reads.
    Google,
}

impl Kind {
    /// The agenda line's kind, when it is one the calendar shows: a reminder
    /// (not a check-in, the model's own), a routine's run, a milestone.
    pub(super) fn of(l: &AgendaLine) -> Option<Self> {
        match l.what {
            AgendaWhat::Due if l.purpose.as_deref() == Some("remind") => Some(Self::Reminder),
            AgendaWhat::Run => Some(Self::Run),
            AgendaWhat::Milestone => Some(Self::Milestone),
            _ => None,
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Reminder => "reminder",
            Self::Run => "routine",
            Self::Milestone => "milestone",
            Self::Google => "event",
        }
    }

    /// How long the event lasts (Discord wants an end for an external one):
    /// a milestone stands for its day.
    fn length_ms(self) -> u64 {
        match self {
            Self::Reminder => 15 * MINUTE,
            Self::Run => 30 * MINUTE,
            Self::Milestone => 24 * HOUR - MINUTE,
            Self::Google => 30 * MINUTE,
        }
    }
}

/// What the calendar may say of a line: whether its title may be shown, and
/// the place it speaks in, when that is a channel of the trusted guild.
#[derive(Clone, Debug, Default)]
pub(super) struct Shown {
    pub title: bool,
    pub place: Option<String>,
}

/// One event the agenda calls for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Item {
    pub key: String,
    pub kind: Kind,
    pub at_ms: u64,
    pub end_ms: u64,
    pub name: String,
    pub location: String,
    /// Where the event points, in its description: a personal Google event's
    /// Calendar entry (issue 129). One field, for whatever an item links to; a
    /// work event never has one.
    pub link: Option<String>,
}

/// An event the calendar made, as the store remembers it: found again by
/// `key`, the item's id and occurrence (a Google event's: `mirror::key_of`).
/// What it shows is kept as `face`, a digest, never the words: the store
/// holds no title or place of the owner's events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub key: String,
    pub event_id: String,
    pub at_ms: u64,
    pub end_ms: u64,
    /// `face_of` the name and the place it was written with. An entry saved
    /// before it was kept has none, and is written again once.
    #[serde(default)]
    pub face: String,
    /// Discord's status: 1 scheduled, 2 active.
    pub status: u8,
}

/// A digest of what an event shows, its name, its place and its link: a pass
/// compares it, and no one can read the words back from it. An event with no
/// link has the digest it had before links were shown, so it is not edited.
pub(super) fn face_of(name: &str, location: &str, link: Option<&str>) -> String {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update([0]);
    h.update(location.as_bytes());
    if let Some(l) = link {
        h.update([0]);
        h.update(l.as_bytes());
    }
    h.finalize()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Item {
    pub(super) fn face(&self) -> String {
        face_of(&self.name, &self.location, self.link.as_deref())
    }
}

/// Whether `key` is a Google event's (`mirror::key_of`): an agenda key always
/// holds a `#`.
pub(super) fn is_google(key: &str) -> bool {
    key.starts_with(KEY_PREFIX) && !key.contains('#')
}

/// The item's key: which work, and which occurrence of it.
pub(super) fn key_of(l: &AgendaLine) -> String {
    format!("{}#{}", l.id, l.occurrence.unwrap_or(0))
}

/// Whether a title speaks of money. Every figure stays out of a place everyone
/// in the guild reads, and a title is free text.
fn has_money(t: &str) -> bool {
    let low = t.to_lowercase();
    t.contains(['$', '€', '£']) || low.contains("usd") || low.contains("dollar")
}

/// An event's name: the title when it may be shown, else a neutral one.
pub(super) fn name_of(kind: Kind, title: &str, shown: bool) -> String {
    let t = title.split('\n').next().unwrap_or("").trim();
    if shown && !t.is_empty() && !has_money(t) {
        clip(t, NAME_MAX)
    } else {
        format!("Theseus · {}", kind.noun())
    }
}

/// A text's length as Discord may count it: in UTF-16 units, so a character
/// outside the basic plane (most emoji) counts two. Never less than its
/// characters, so a text within it is within either count (issue 129).
pub(super) fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `s` in at most `max` UTF-16 units ([`len16`]), an ellipsis where it was
/// cut.
fn clip(s: &str, max: usize) -> String {
    if len16(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut n = 0;
    for c in s.chars() {
        if n + c.len_utf16() > max - 1 {
            break;
        }
        n += c.len_utf16();
        out.push(c);
    }
    out.push('…');
    out
}

/// An event's description: what it is, its link on the next line when it has
/// one and there is room for it whole, and the marker that finds it. A Google
/// event's says only where it came from, and a Busy one has no link.
pub(super) fn description(kind: Kind, key: &str, link: Option<&str>) -> String {
    let what = match kind {
        Kind::Google => "From Google Calendar.".to_string(),
        k => format!("A Theseus {}.", k.noun()),
    };
    if let Some(l) = link {
        let full = format!("{what}\n{l}\n\n{MARK}{key}");
        if len16(&full) <= DESC_MAX {
            return full;
        }
    }
    clip(&format!("{what}\n\n{MARK}{key}"), DESC_MAX)
}

/// The link a description carries ([`description`]): its second line, when
/// that is an address.
pub(super) fn link_of(description: &str) -> Option<&str> {
    let second = description.lines().nth(1)?;
    second.starts_with("https://").then_some(second)
}

/// Whether `key` is one the calendar makes: an agenda item's (a work id,
/// `wak_` and hex, `#` and its occurrence) or a Google event's (`gcal-` and 24
/// hex, `mirror::key_of`). A marker read back from the guild that is neither
/// is not ours (anyone who may manage events may write one), and is never
/// adopted, so no address or link in it reaches a log or health.
pub(super) fn sound_key(key: &str) -> bool {
    let low = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    if let Some(hex) = key.strip_prefix(KEY_PREFIX) {
        return hex.len() == 24 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    }
    let Some((id, n)) = key.split_once('#') else {
        return false;
    };
    let shaped = id
        .split_once('_')
        .is_some_and(|(p, t)| low(p) && low(t) && p.bytes().all(|b| b.is_ascii_lowercase()));
    shaped
        && id.len() <= 80
        && !n.is_empty()
        && n.len() <= 10
        && n.bytes().all(|b| b.is_ascii_digit())
}

/// The key a description carries.
pub(super) fn marker_of(description: &str) -> Option<&str> {
    let at = description.find(MARK)? + MARK.len();
    let key = description[at..].split_whitespace().next()?;
    (!key.is_empty()).then_some(key)
}

/// The window the calendar shows at `now_ms`: today and the next `days - 1`
/// local days in `zone`, whole, as `(today's start, tomorrow's start, the
/// window's end)`. It moves at local midnight and not between, and daylight
/// saving is the zone's to say (a day may be 23 or 25 hours).
pub(super) fn week(now_ms: u64, zone: &jiff::tz::TimeZone, days: u32) -> (u64, u64, u64) {
    let ms = |z: &jiff::Zoned| u64::try_from(z.timestamp().as_millisecond()).unwrap_or(0);
    let start = |d: jiff::civil::Date| d.to_zoned(zone.clone()).and_then(|z| z.start_of_day()).ok();
    let today = jiff::Timestamp::from_millisecond(i64::try_from(now_ms).unwrap_or(i64::MAX))
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned(zone.clone())
        .date();
    let after = |n: u32| {
        today
            .checked_add(jiff::Span::new().days(i64::from(n)))
            .ok()
            .and_then(start)
    };
    match (start(today), after(1), after(days.max(1))) {
        (Some(a), Some(b), Some(c)) => (ms(&a), ms(&b), ms(&c)),
        _ => {
            let day = 24 * HOUR;
            let a = now_ms - now_ms % day;
            (a, a + day, a + u64::from(days.max(1)) * day)
        }
    }
}

/// The day's cap as a time: the start of the `max`th soonest of `starts` (one
/// to a key, the day's earlier ones counted too), or none while fewer stand.
/// Since the day's events that are over are counted ([`agenda_cut`], and
/// Google's read from midnight), none frees a slot for a later one: the window
/// fills again at midnight, not as the day goes.
pub(super) fn cut_of(mut starts: Vec<u64>, max: usize) -> Option<u64> {
    if max == 0 || starts.len() < max {
        return None;
    }
    starts.sort_unstable();
    Some(starts[max - 1])
}

/// The earlier of two cuts, none being no cut: a Google read that missed a
/// calendar only narrows the day's cut.
pub(super) fn narrower(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    }
}

/// The items the agenda's lines count against the cap, by key and start: one
/// to a key, of the kinds the calendar shows.
pub(super) fn starts_of(lines: &[AgendaLine]) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    for l in lines.iter().filter(|l| Kind::of(l).is_some()) {
        let k = key_of(l);
        if !out.iter().any(|(s, _)| *s == k) {
            out.push((k, l.at_ms));
        }
    }
    out
}

/// The agenda's cap for the day as a time, and the items it holds, from the
/// agenda's items now and those the last pass `held`. A reminder leaves the
/// agenda when it fires: one held that is gone once its time has come is
/// over and keeps its place, so no later item comes in before midnight; one
/// gone before its time was cancelled, or moved, and frees it.
pub(super) fn agenda_cut(
    now_items: Vec<(String, u64)>,
    held: &[(String, u64)],
    now: u64,
    max: usize,
) -> (Option<u64>, Vec<(String, u64)>) {
    let mut counted = now_items;
    for (k, at) in held {
        if *at <= now && !counted.iter().any(|(c, _)| c == k) {
            counted.push((k.clone(), *at));
        }
    }
    let cut = cut_of(counted.iter().map(|(_, at)| *at).collect(), max);
    counted.retain(|(_, at)| cut.is_none_or(|c| *at <= c));
    counted.sort_by_key(|(_, at)| *at);
    (cut, counted)
}

/// The events the next lines call for: the soonest `max` of them that start
/// at least `lead_ms` from `now` and no later than the day's `cut`, one to a
/// key. One whose event already stands (`standing`) is still called for
/// inside the lead, until its time: only a new one is left alone so close to
/// it, and a standing one left out would be deleted a moment before it
/// begins.
pub(super) fn items(
    lines: &[AgendaLine],
    now: u64,
    lead_ms: u64,
    (max, cut): (usize, Option<u64>),
    standing: impl Fn(&str) -> bool,
    shown: impl Fn(&AgendaLine) -> Shown,
) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for l in lines {
        let Some(kind) = Kind::of(l) else { continue };
        let key = key_of(l);
        let soon = l.at_ms < now.saturating_add(lead_ms);
        if (soon && !(l.at_ms > now && standing(&key))) || cut.is_some_and(|c| l.at_ms > c) {
            continue;
        }
        if out.iter().any(|i| i.key == key) {
            continue;
        }
        let s = shown(l);
        out.push(Item {
            name: name_of(kind, &l.title, s.title),
            location: clip(s.place.as_deref().unwrap_or("Theseus"), NAME_MAX),
            end_ms: l.at_ms + kind.length_ms(),
            at_ms: l.at_ms,
            key,
            kind,
            link: None,
        });
        if out.len() == max {
            break;
        }
    }
    out
}

/// The events the Google calendars call for: the soonest `max` of them that
/// start at least `lead_ms` from `now` and no later than the day's `cut`, or
/// that already stand (`standing`) and have not ended, one to a key: a running
/// event's own event is still edited to Busy, or deleted, when Google says so.
/// A Busy event is named [`BUSY`] at [`NO_PLACE`], has no link, and `mask`
/// never sees it; an open one is named by the first line of its title and
/// placed at its place, each through `mask` (the vault's values hidden) and
/// cut to Discord's length, and links to its entry when the mask leaves the
/// link whole.
pub(super) fn google_items(
    events: &[Mirrored],
    now: u64,
    lead_ms: u64,
    (max, cut): (usize, Option<u64>),
    standing: impl Fn(&str) -> bool,
    mask: impl Fn(&str) -> String,
) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for e in events {
        if out.len() >= max {
            break;
        }
        let ahead =
            e.start_ms >= now.saturating_add(lead_ms) && cut.is_none_or(|c| e.start_ms <= c);
        let running = standing(&e.key) && e.end_ms.max(e.start_ms + MINUTE) > now;
        if !(ahead || running) || out.iter().any(|i| i.key == e.key) {
            continue;
        }
        let (name, location, link) = match &e.face {
            Face::Busy => (BUSY.to_string(), NO_PLACE.to_string(), None),
            Face::Open { title, place, link } => {
                let t = mask(title.split('\n').next().unwrap_or("").trim());
                let p = place.as_deref().map(|p| mask(p.trim())).unwrap_or_default();
                let t = if t.is_empty() {
                    "(no title)"
                } else {
                    t.as_str()
                };
                let p = if p.is_empty() { NO_PLACE } else { p.as_str() };
                // A link the mask changed is broken, and may have held a
                // vault's value: none is shown. Nor is one the description
                // has no room for: the listed event would never match.
                let link = link
                    .as_deref()
                    .filter(|l| mask(l) == *l)
                    .filter(|l| link_of(&description(Kind::Google, &e.key, Some(l))) == Some(*l))
                    .map(str::to_string);
                (clip(t, NAME_MAX), clip(p, NAME_MAX), link)
            }
        };
        out.push(Item {
            key: e.key.clone(),
            kind: Kind::Google,
            at_ms: e.start_ms,
            // Discord wants an end after the start.
            end_ms: e.end_ms.max(e.start_ms + MINUTE),
            name,
            location,
            link,
        });
    }
    out
}

/// A standing Google event as Busy: what it shows when Google's read of it
/// is not whole.
pub(super) fn busy_item(e: &Entry) -> Item {
    Item {
        key: e.key.clone(),
        kind: Kind::Google,
        at_ms: e.at_ms,
        end_ms: e.end_ms,
        name: BUSY.to_string(),
        location: NO_PLACE.to_string(),
        link: None,
    }
}

/// One write a pass makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Op {
    /// The event's time has come and gone: complete it.
    Settle(Entry),
    /// The item is gone from the agenda's next days: delete its event.
    Delete(Entry),
    /// The item moved, or was renamed: edit its event.
    Edit(Entry, Item),
    /// A new item: make its event.
    Create(Item),
}

/// When a saved event is settled: an agenda item's at its time, a Google
/// event's at its end (it stands while it runs).
pub(super) fn settles_at(e: &Entry) -> u64 {
    if is_google(&e.key) {
        e.end_ms
    } else {
        e.at_ms
    }
}

/// The digest of a Busy event ([`busy_item`]'s face).
pub(super) fn busy_face() -> String {
    face_of(BUSY, NO_PLACE, None)
}

/// What brings `saved` to `want` at `now`, settling first, then deleting, then
/// editing, then making at most `room` events (the guild's room, after its own
/// events and the ones kept). A saved event whose time has passed is settled
/// whatever the agenda says now: a snoozed reminder is a new event. A Google
/// event under way stands until its end, and is edited only to show less:
/// Discord began it at its start by itself (it does so for an external event)
/// and an edit to one under way is likely refused (issue 129, the likely
/// cause of its 400; see the module's notes). Turned to work, it is edited to
/// Busy (and deleted when that edit is refused: `Cx::write`); given a new
/// end, it is edited without its start, so it does not end early; cancelled,
/// declined or moved, it is deleted (one moved ahead is made again at the next
/// pass); a new title, place or link alone is left as it shows until its end.
/// Nothing is made whose start has passed: Discord refuses it.
pub(super) fn diff(saved: &[Entry], want: &[Item], now: u64, room: usize) -> Vec<Op> {
    let mut ops = Vec::new();
    let (past, kept): (Vec<&Entry>, Vec<&Entry>) = saved.iter().partition(|e| settles_at(e) <= now);
    ops.extend(past.into_iter().cloned().map(Op::Settle));
    let mut edits = Vec::new();
    let busy = busy_face();
    for e in &kept {
        match want.iter().find(|i| i.key == e.key) {
            None => ops.push(Op::Delete((*e).clone())),
            Some(i) if e.at_ms <= now => {
                if i.at_ms != e.at_ms {
                    ops.push(Op::Delete((*e).clone()));
                } else if (i.face() == busy && e.face != busy) || i.end_ms != e.end_ms {
                    edits.push(Op::Edit((*e).clone(), i.clone()));
                }
            }
            // Discord refuses a start in the past: a Google event moved there goes.
            Some(i) if is_google(&e.key) && i.at_ms != e.at_ms && i.at_ms <= now => {
                ops.push(Op::Delete((*e).clone()));
            }
            Some(i) => {
                let same =
                    (e.at_ms, e.end_ms, e.face.as_str()) == (i.at_ms, i.end_ms, i.face().as_str());
                if !same {
                    edits.push(Op::Edit((*e).clone(), i.clone()));
                }
            }
        }
    }
    ops.extend(edits);
    let made = want
        .iter()
        .filter(|i| i.at_ms > now && !kept.iter().any(|e| e.key == i.key))
        .take(room);
    ops.extend(made.cloned().map(Op::Create));
    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::work::WorkKind;

    pub(in crate::runtime) fn line(
        id: &str,
        what: AgendaWhat,
        at_ms: u64,
        title: &str,
    ) -> AgendaLine {
        AgendaLine {
            at_ms,
            id: id.into(),
            kind: WorkKind::Wake,
            what,
            title: title.into(),
            session_id: Some("ses_a".into()),
            purpose: Some(
                if what == AgendaWhat::Run {
                    "routine"
                } else {
                    "remind"
                }
                .into(),
            ),
            occurrence: None,
        }
    }

    fn private(_: &AgendaLine) -> Shown {
        Shown {
            title: true,
            place: None,
        }
    }

    fn entry(i: &Item, id: &str) -> Entry {
        Entry {
            key: i.key.clone(),
            event_id: id.into(),
            at_ms: i.at_ms,
            end_ms: i.end_ms,
            face: i.face(),
            status: 1,
        }
    }

    #[test]
    fn reminders_runs_and_milestones_are_events_and_the_rest_are_not() {
        let mut check_in = line("w3", AgendaWhat::Due, 9_000_000, "look again");
        check_in.purpose = Some("check".into());
        let lines = [
            line("w1", AgendaWhat::Due, 1_000_000, "stretch"),
            line("r1", AgendaWhat::Run, 2_000_000, "weekly digest"),
            line("p1", AgendaWhat::Milestone, 3_000_000, "ship it"),
            check_in,
            line("w4", AgendaWhat::Starts, 4_000_000, "a deferred task"),
            line("w5", AgendaWhat::Expires, 5_000_000, "a watch"),
        ];
        let got = items(&lines, 0, 0, (10, None), |_| false, private);
        let kinds: Vec<(Kind, &str)> = got.iter().map(|i| (i.kind, i.name.as_str())).collect();
        assert_eq!(
            kinds,
            [
                (Kind::Reminder, "stretch"),
                (Kind::Run, "weekly digest"),
                (Kind::Milestone, "ship it")
            ]
        );
        // A milestone stands for its day; a reminder for a quarter hour.
        assert_eq!(got[2].end_ms - got[2].at_ms, 24 * HOUR - MINUTE);
        assert_eq!(got[0].end_ms - got[0].at_ms, 15 * MINUTE);
    }

    #[test]
    fn the_soonest_ten_stand_and_the_eleventh_waits() {
        let lines: Vec<AgendaLine> = (0..11)
            .map(|n| line(&format!("w{n}"), AgendaWhat::Due, 1_000_000 + n * 1000, "x"))
            .collect();
        let got = items(&lines, 0, 0, (10, None), |_| false, private);
        assert_eq!(got.len(), 10);
        assert!(got.iter().all(|i| i.key != "w10#0"));
        // Past the lead, a start too close to now is left alone.
        let near = [line("w1", AgendaWhat::Due, 20_000, "x")];
        assert!(items(&near, 0, 30_000, (10, None), |_| false, private).is_empty());
    }

    #[test]
    fn a_title_is_shown_only_where_it_may_be_and_never_a_figure() {
        let shown = |t: &str| name_of(Kind::Reminder, t, true);
        assert_eq!(shown("call the plumber"), "call the plumber");
        assert_eq!(
            name_of(Kind::Reminder, "call the plumber", false),
            "Theseus · reminder"
        );
        assert_eq!(
            name_of(Kind::Run, "weekly digest", false),
            "Theseus · routine"
        );
        assert_eq!(
            name_of(Kind::Milestone, "ship it", false),
            "Theseus · milestone"
        );
        for money in ["pay $50 rent", "refund 20 USD", "tip: five dollars", "€5"] {
            assert_eq!(shown(money), "Theseus · reminder", "{money}");
        }
        assert_eq!(shown("   "), "Theseus · reminder");
        // Only the first line, and no more than 100 characters.
        assert_eq!(shown("first\nsecond"), "first");
        let long = "é".repeat(150);
        let n = shown(&long);
        assert_eq!(n.chars().count(), NAME_MAX);
        assert!(n.ends_with('…'));
        assert!(
            description(Kind::Run, &"k".repeat(2000), None)
                .chars()
                .count()
                <= DESC_MAX
        );
    }

    #[test]
    fn a_description_carries_the_key_back() {
        let d = description(Kind::Reminder, "wake_ab12#0", None);
        assert_eq!(marker_of(&d), Some("wake_ab12#0"));
        assert_eq!(marker_of("a person's own event"), None);
        assert_eq!(marker_of("theseus-calendar:"), None);
    }

    #[test]
    fn a_pass_settles_then_deletes_then_edits_then_makes() {
        let it = |id: &str, at: u64| Item {
            key: format!("{id}#0"),
            kind: Kind::Reminder,
            at_ms: at,
            end_ms: at + 1,
            name: id.into(),
            location: "Theseus".into(),
            link: None,
        };
        let (a, b, c, d, e) = (
            it("a", 100),
            it("b", 5_000),
            it("c", 6_000),
            it("d", 7_000),
            it("e", 8_000),
        );
        let saved = vec![entry(&a, "1"), entry(&b, "2"), entry(&c, "3")];
        // a passed; b is gone; c moved; d and e are new.
        let c2 = Item {
            at_ms: 6_500,
            end_ms: 6_501,
            ..c.clone()
        };
        let ops = diff(&saved, &[c2.clone(), d.clone(), e.clone()], 1_000, 10);
        assert_eq!(
            ops,
            [
                Op::Settle(entry(&a, "1")),
                Op::Delete(entry(&b, "2")),
                Op::Edit(entry(&c, "3"), c2),
                Op::Create(d.clone()),
                Op::Create(e),
            ]
        );
        // The guild's room bounds the makes.
        assert_eq!(diff(&[], std::slice::from_ref(&d), 1_000, 0), []);
        // Nothing to do when nothing changed.
        let same = vec![entry(&d, "9")];
        assert_eq!(diff(&same, &[d], 1_000, 10), []);
    }

    fn mirrored(key: &str, at: u64, face: Face) -> Mirrored {
        Mirrored {
            key: key.into(),
            start_ms: at,
            end_ms: at + 30 * MINUTE,
            all_day: false,
            face,
        }
    }

    fn open(title: &str, place: Option<&str>) -> Face {
        Face::Open {
            title: title.into(),
            place: place.map(str::to_string),
            link: None,
        }
    }

    #[test]
    fn a_busy_google_event_carries_busy_and_its_time_and_nothing_else() {
        let events = [
            mirrored("gcal-a", 1_000_000, Face::Busy),
            mirrored(
                "gcal-b",
                2_000_000,
                open("Dinner\nwith the kids", Some(" Cafe ")),
            ),
            mirrored("gcal-c", 3_000_000, open("  ", None)),
            mirrored("gcal-a", 4_000_000, open("doubled", None)),
        ];
        let seen = std::cell::RefCell::new(Vec::<String>::new());
        let got = google_items(
            &events,
            0,
            0,
            (10, None),
            |_| false,
            |t| {
                seen.borrow_mut().push(t.to_string());
                t.to_uppercase()
            },
        );
        let shown: Vec<(&str, &str, Kind)> = got
            .iter()
            .map(|i| (i.name.as_str(), i.location.as_str(), i.kind))
            .collect();
        assert_eq!(
            shown,
            [
                (BUSY, NO_PLACE, Kind::Google),
                ("DINNER", "CAFE", Kind::Google),
                ("(no title)", NO_PLACE, Kind::Google),
            ]
        );
        // The mask saw the open events' words and nothing of the Busy one.
        assert_eq!(*seen.borrow(), ["Dinner", "Cafe", ""]);
        assert_eq!(got[0].end_ms - got[0].at_ms, 30 * MINUTE);
        // Its description says where it came from and carries the key back.
        let d = description(Kind::Google, &got[0].key, got[0].link.as_deref());
        assert_eq!(d, "From Google Calendar.\n\ntheseus-calendar:gcal-a");
        assert_eq!(marker_of(&d), Some("gcal-a"));
    }

    #[test]
    fn google_events_are_capped_led_and_given_an_end() {
        let many: Vec<Mirrored> = (0..5)
            .map(|n| mirrored(&format!("gcal-{n}"), 1_000_000 + n * 1000, Face::Busy))
            .collect();
        assert_eq!(
            google_items(&many, 0, 0, (3, None), |_| false, str::to_string).len(),
            3
        );
        assert!(google_items(&many, 0, 0, (0, None), |_| false, str::to_string).is_empty());
        assert_eq!(
            google_items(
                &many,
                1_000_000,
                1500,
                (10, None),
                |_| false,
                str::to_string
            )
            .len(),
            3,
            "a start too close to now is left alone"
        );
        let mut instant = mirrored("gcal-z", 5_000, Face::Busy);
        instant.end_ms = 5_000;
        let got = google_items(&[instant], 0, 0, (10, None), |_| false, str::to_string);
        assert_eq!(got[0].end_ms, 5_000 + MINUTE);
        let long = "é".repeat(150);
        let got = google_items(
            &[mirrored("gcal-l", 9_000, open(&long, Some(&long)))],
            0,
            0,
            (10, None),
            |_| false,
            str::to_string,
        );
        assert_eq!(got[0].name.chars().count(), NAME_MAX);
        assert_eq!(got[0].location.chars().count(), NAME_MAX);
    }

    #[test]
    fn a_google_event_stands_while_it_runs_and_settles_at_its_end() {
        let it = google_items(
            &[mirrored("gcal-m", 10_000, Face::Busy)],
            0,
            0,
            (10, None),
            |_| false,
            str::to_string,
        );
        let saved = [entry(&it[0], "5")];
        // Under way and unchanged: left alone.
        let standing = |k: &str| k == "gcal-m";
        let running = google_items(
            &[mirrored("gcal-m", 10_000, Face::Busy)],
            10_001,
            0,
            (10, None),
            standing,
            str::to_string,
        );
        assert_eq!(running, it, "a standing event stays wanted while it runs");
        assert_eq!(diff(&saved, &running, 10_001, 10), []);
        // Not standing, a running event is never made.
        assert!(google_items(
            &[mirrored("gcal-m", 10_000, Face::Busy)],
            10_001,
            0,
            (10, None),
            |_| false,
            str::to_string
        )
        .is_empty());
        // Under way and cancelled: deleted.
        assert_eq!(
            diff(&saved, &[], 10_001, 10),
            [Op::Delete(saved[0].clone())]
        );
        // Moved into the past while running: deleted, not edited.
        let moved = Item {
            at_ms: 10_500,
            ..it[0].clone()
        };
        assert_eq!(
            diff(&saved, &[moved], 20_000, 10),
            [Op::Delete(saved[0].clone())]
        );
        assert_eq!(settles_at(&saved[0]), 10_000 + 30 * MINUTE);
        // At its end, settled.
        assert_eq!(
            diff(&saved, &[], 10_000 + 30 * MINUTE, 10),
            [Op::Settle(saved[0].clone())]
        );
        // Before it starts, a cancellation deletes it.
        assert_eq!(diff(&saved, &[], 9_000, 10), [Op::Delete(saved[0].clone())]);
    }

    #[test]
    fn a_running_personal_event_that_turns_to_work_is_edited_to_busy() {
        let open_at = |face| {
            google_items(
                &[mirrored("gcal-r", 10_000, face)],
                10_001,
                0,
                (10, None),
                |_| true,
                str::to_string,
            )
        };
        let before = open_at(open("Dinner", Some("Cafe")));
        let after = open_at(Face::Busy);
        let saved = [entry(&before[0], "8")];
        assert_eq!(
            diff(&saved, &after, 10_001, 10),
            [Op::Edit(saved[0].clone(), after[0].clone())]
        );
    }

    #[test]
    fn an_event_under_way_is_edited_only_to_busy_and_deleted_when_moved() {
        // Under way at 10_001: Discord began it at 10_000 by itself.
        let at = |face, start| {
            google_items(
                &[mirrored("gcal-r", start, face)],
                10_001,
                0,
                (10, None),
                |_| true,
                str::to_string,
            )
        };
        let before = at(open("Dinner", Some("Cafe")), 10_000);
        let saved = [entry(&before[0], "8")];
        // Renamed, given a new place or link: left as it shows.
        let renamed = at(open("Supper", Some("Home")), 10_000);
        assert_eq!(diff(&saved, &renamed, 10_001, 10), []);
        // A new end is followed (its start is not sent), so it does not end
        // early and is not made again at the old end with a start passed.
        let mut longer = before[0].clone();
        longer.end_ms += HOUR;
        assert_eq!(
            diff(&saved, std::slice::from_ref(&longer), 10_001, 10),
            [Op::Edit(saved[0].clone(), longer.clone())]
        );
        // Were that edit refused, at the old end it is settled and never made
        // again with its start passed.
        let old_end = saved[0].end_ms;
        assert_eq!(
            diff(&saved, &[longer], old_end, 10),
            [Op::Settle(saved[0].clone())]
        );
        // Moved, even ahead: deleted, so its start is not edited; a pass
        // makes it again while it is ahead.
        let mut later = before[0].clone();
        later.at_ms = 50_000;
        assert_eq!(
            diff(&saved, &[later], 10_001, 10),
            [Op::Delete(saved[0].clone())]
        );
        // Busy already, and Google now says personal: left Busy until it ends.
        let busy = at(Face::Busy, 10_000);
        let saved_busy = [entry(&busy[0], "9")];
        assert_eq!(diff(&saved_busy, &before, 10_001, 10), []);
        // Not under way yet: an edit, as before.
        assert_eq!(
            diff(&saved, &at(Face::Busy, 10_000), 9_999, 10),
            [Op::Edit(
                saved[0].clone(),
                at(Face::Busy, 10_000)[0].clone()
            )]
        );
    }

    #[test]
    fn only_a_key_the_calendar_makes_is_adopted_from_the_guild() {
        assert!(sound_key(&theseus_core::google::mirror::key_of("abc")));
        assert!(sound_key("wak_0193a1b2c3d4e5f60718293a4b5c6d7e#0"));
        assert!(sound_key("exe_0193a1b2c3d4e5f6#12"));
        for bad in [
            "gcal-a",
            "gcal-0123456789abcdef0123456",
            "ana@example.test#0",
            "https://example.test/x#0",
            "wak_ab#",
            "wak_ab#x",
            "Ana_Smith#0",
            "wak#0",
            "",
        ] {
            assert!(!sound_key(bad), "{bad}");
        }
    }

    #[test]
    fn a_standing_item_inside_the_lead_is_kept_until_its_time() {
        let lines = [line("w1", AgendaWhat::Due, 20_000, "x")];
        let standing = |k: &str| k == "w1#0";
        // New, it is left alone so close to its time.
        assert!(items(&lines, 0, 30_000, (10, None), |_| false, private).is_empty());
        // Standing, it is still called for, so its event is not deleted.
        let kept = items(&lines, 0, 30_000, (10, None), standing, private);
        assert_eq!(kept.len(), 1);
        assert_eq!(diff(&[entry(&kept[0], "1")], &kept, 0, 10), []);
        // At its time it is settled, as any.
        assert!(items(&lines, 20_000, 30_000, (10, None), standing, private).is_empty());
    }

    #[test]
    fn a_length_is_counted_in_utf16_units() {
        // An emoji is two units: 60 of them are 120, cut to 99 and an ellipsis.
        let wide = "🎉".repeat(60);
        let n = name_of(Kind::Reminder, &wide, true);
        assert!(len16(&n) <= NAME_MAX, "{}", len16(&n));
        assert_eq!(n.chars().count(), 50, "49 emoji and the ellipsis");
        // Plain text is as before.
        assert_eq!(name_of(Kind::Reminder, "stretch", true), "stretch");
        assert_eq!(len16(&clip(&"a".repeat(150), NAME_MAX)), NAME_MAX);
        let d = description(Kind::Run, &"🎉".repeat(600), None);
        assert!(len16(&d) <= DESC_MAX, "{}", len16(&d));
    }

    #[test]
    fn a_google_key_is_told_from_an_agenda_key() {
        assert!(is_google("gcal-0123abcd"));
        assert!(!is_google("gcal-wake#0"));
        assert!(!is_google("wake_ab12#0"));
    }

    #[test]
    fn the_store_keeps_a_digest_of_what_shows_never_the_words() {
        let f = face_of("Dinner with Ana", "Cafe Rosa", None);
        assert!(!f.contains("Dinner") && !f.contains("Cafe"));
        assert_ne!(f, face_of("Dinner with Ana", "Home", None));
        assert_ne!(face_of("ab", "c", None), face_of("a", "bc", None));
        // An event that turns to work is edited to Busy.
        let before = google_items(
            &[mirrored("gcal-w", 9_000, open("Dinner", None))],
            0,
            0,
            (10, None),
            |_| false,
            str::to_string,
        );
        let after = google_items(
            &[mirrored("gcal-w", 9_000, Face::Busy)],
            0,
            0,
            (10, None),
            |_| false,
            str::to_string,
        );
        let saved = [entry(&before[0], "7")];
        assert_eq!(
            diff(&saved, &after, 0, 10),
            [Op::Edit(entry(&before[0], "7"), after[0].clone())]
        );
        // A saved entry from before the digest was kept is written once.
        let old: Entry = serde_json::from_value(serde_json::json!({"key": "w#0",
            "event_id": "1", "at_ms": 9_000, "end_ms": 9_001, "name": "x", "location": "y",
            "status": 1}))
        .unwrap();
        assert_eq!(old.face, "");
    }

    #[test]
    fn a_snoozed_reminder_settles_its_event_and_makes_another() {
        let old = Item {
            key: "w#0".into(),
            kind: Kind::Reminder,
            at_ms: 500,
            end_ms: 900,
            name: "n".into(),
            location: "Theseus".into(),
            link: None,
        };
        let new = Item {
            at_ms: 5_000,
            end_ms: 5_400,
            ..old.clone()
        };
        let ops = diff(&[entry(&old, "1")], std::slice::from_ref(&new), 1_000, 10);
        assert_eq!(ops, [Op::Settle(entry(&old, "1")), Op::Create(new)]);
    }

    /// Mountain time with daylight saving, from its POSIX rule (no tz database).
    fn mountain() -> jiff::tz::TimeZone {
        jiff::tz::TimeZone::posix("MST7MDT,M3.2.0,M11.1.0").unwrap()
    }

    #[test]
    fn the_window_is_today_and_six_more_whole_local_days_across_daylight_saving() {
        // Noon on Saturday 2027-03-13, MST; daylight saving starts that night.
        let (from, next, end) = week(1_804_964_400_000, &mountain(), 7);
        assert_eq!(from, 1_804_921_200_000, "00:00 MST, 07:00Z");
        assert_eq!(next, 1_805_007_600_000, "Sunday 00:00 MST");
        assert_eq!(
            end, 1_805_522_400_000,
            "the next Saturday 00:00 MDT, 06:00Z"
        );
        assert_eq!(end - from, 7 * 24 * HOUR - HOUR, "a week one hour short");
        // And where it ends: noon on 2027-11-06, MDT, a week one hour long.
        let (from, next, end) = week(1_825_524_000_000, &mountain(), 7);
        assert_eq!(
            (from, next, end),
            (1_825_480_800_000, 1_825_567_200_000, 1_826_089_200_000)
        );
        // The window moves at local midnight, and not between.
        let late = week(1_805_007_599_000, &mountain(), 7);
        let early = week(1_804_921_200_000, &mountain(), 7);
        assert_eq!(late, early, "a second before midnight is the same day");
        let after = week(1_805_007_601_000, &mountain(), 7);
        assert_eq!(after.0, 1_805_007_600_000);
        assert_eq!(after.1, 1_805_090_400_000, "Monday 00:00 MDT");
        // One day is today alone.
        let (a, b, c) = week(1_804_964_400_000, &mountain(), 1);
        assert_eq!((a, b), (c - (b - a), c));
    }

    #[test]
    fn the_cap_is_a_time_for_the_day_and_only_narrows() {
        assert_eq!(cut_of(vec![50, 10, 30, 40], 3), Some(40));
        assert_eq!(cut_of(vec![10, 30], 3), None, "fewer than the cap: none");
        assert_eq!(cut_of(vec![10], 0), None);
        assert_eq!(narrower(Some(40), None), Some(40));
        assert_eq!(narrower(None, Some(40)), Some(40));
        assert_eq!(narrower(Some(40), Some(30)), Some(30));
        assert_eq!(narrower(None, None), None);
        // A doubled key counts once; a check-in is not counted.
        let mut check_in = line("c", AgendaWhat::Due, 5, "x");
        check_in.purpose = Some("check".into());
        let lines = [
            line("a", AgendaWhat::Due, 1, "x"),
            line("a", AgendaWhat::Due, 1, "x"),
            check_in,
            line("b", AgendaWhat::Run, 3, "x"),
        ];
        assert_eq!(
            starts_of(&lines),
            [("a#0".to_string(), 1), ("b#0".to_string(), 3)]
        );
    }

    #[test]
    fn a_moved_item_is_edited_not_deleted() {
        // A cap of one: a 09:00 reminder stands, then moves to 10:00 before
        // it fires. The day's cut follows it, and its event is edited.
        let at9 = [line("w1", AgendaWhat::Due, 9 * HOUR, "x")];
        let (cut, held) = agenda_cut(starts_of(&at9), &[], 8 * HOUR, 1);
        let before = items(&at9, 8 * HOUR, 0, (1, cut), |_| false, private);
        assert_eq!(before.len(), 1);
        let at10 = [line("w1", AgendaWhat::Due, 10 * HOUR, "x")];
        let now = 8 * HOUR + MINUTE;
        let (cut, _) = agenda_cut(starts_of(&at10), &held, now, 1);
        assert_eq!(cut, Some(10 * HOUR));
        let after = items(&at10, now, 0, (1, cut), |_| false, private);
        let saved = [entry(&before[0], "1")];
        assert_eq!(
            diff(&saved, &after, now, 1),
            [Op::Edit(saved[0].clone(), after[0].clone())]
        );
    }

    #[test]
    fn an_item_over_keeps_its_place_and_one_cancelled_frees_it() {
        let it = |k: &str, at: u64| (k.to_string(), at);
        // Five items, a cap of three, drawn at 0: the cap is the third's start.
        let five: Vec<_> = (1..=5).map(|n| it(&format!("w{n}"), n * HOUR)).collect();
        let (cut, held) = agenda_cut(five.clone(), &[], 0, 3);
        assert_eq!(cut, Some(3 * HOUR));
        assert_eq!(held, five[..3]);
        // w1 fired and left the agenda at its time: it keeps its place.
        let (cut, held) = agenda_cut(five[1..].to_vec(), &held, HOUR + MINUTE, 3);
        assert_eq!(cut, Some(3 * HOUR), "w4 does not come in");
        assert_eq!(held, five[..3]);
        // w2 is cancelled before its time: it frees its place, and w4 comes in.
        let left = vec![five[2].clone(), five[3].clone(), five[4].clone()];
        let (cut, held) = agenda_cut(left, &held, HOUR + 2 * MINUTE, 3);
        assert_eq!(cut, Some(4 * HOUR));
        assert_eq!(held, [five[0].clone(), five[2].clone(), five[3].clone()]);
        // A moved item counts at its new time.
        let moved = vec![it("w3", 6 * HOUR), five[3].clone(), five[4].clone()];
        let (cut, _) = agenda_cut(moved, &held, HOUR + 3 * MINUTE, 3);
        assert_eq!(cut, Some(5 * HOUR));
        // Fewer than the cap: no cut, and all are held.
        let (cut, held) = agenda_cut(five[..2].to_vec(), &[], 0, 3);
        assert_eq!((cut, held.len()), (None, 2));
    }

    #[test]
    fn an_event_that_is_over_frees_no_slot_for_a_later_one() {
        // Five events today, a cap of three: drawn in the morning, the cap is
        // the third's start.
        let events: Vec<Mirrored> = (1..=5)
            .map(|n| mirrored(&format!("gcal-{n}"), n * HOUR, Face::Busy))
            .collect();
        let cut = cut_of(events.iter().map(|e| e.start_ms).collect(), 3);
        assert_eq!(cut, Some(3 * HOUR));
        let keys = |got: Vec<Item>| got.into_iter().map(|i| i.key).collect::<Vec<_>>();
        let morning = google_items(&events, 0, 0, (3, cut), |_| false, str::to_string);
        assert_eq!(keys(morning), ["gcal-1", "gcal-2", "gcal-3"]);
        // In the afternoon the first two are over: the fourth does not come in.
        let afternoon = google_items(
            &events,
            2 * HOUR + 40 * MINUTE,
            0,
            (3, cut),
            |_| false,
            str::to_string,
        );
        assert_eq!(keys(afternoon), ["gcal-3"]);
        // A rolling cap would have taken it.
        let rolling = google_items(
            &events,
            2 * HOUR + 40 * MINUTE,
            0,
            (3, None),
            |_| false,
            str::to_string,
        );
        assert_eq!(keys(rolling), ["gcal-3", "gcal-4", "gcal-5"]);
        // The agenda's lines alike.
        let lines: Vec<AgendaLine> = (1..=5)
            .map(|n| line(&format!("w{n}"), AgendaWhat::Due, n * HOUR, "x"))
            .collect();
        let got = items(
            &lines,
            2 * HOUR + 1,
            0,
            (3, Some(3 * HOUR)),
            |_| false,
            private,
        );
        assert_eq!(keys(got), ["w3#0"]);
    }

    fn linked(link: &str) -> Face {
        Face::Open {
            title: "Dinner".into(),
            place: Some("Cafe".into()),
            link: Some(link.into()),
        }
    }

    #[test]
    fn a_personal_event_links_to_its_entry_and_a_busy_one_never() {
        const LINK: &str = "https://calendar.example.test/event?eid=abc";
        let got = google_items(
            &[
                mirrored("gcal-p", 1_000, linked(LINK)),
                mirrored("gcal-w", 2_000, Face::Busy),
            ],
            0,
            0,
            (10, None),
            |_| false,
            str::to_string,
        );
        assert_eq!(got[0].link.as_deref(), Some(LINK));
        assert_eq!(got[1].link, None);
        let d = description(Kind::Google, &got[0].key, got[0].link.as_deref());
        assert_eq!(
            d,
            format!("From Google Calendar.\n{LINK}\n\ntheseus-calendar:gcal-p")
        );
        assert_eq!((link_of(&d), marker_of(&d)), (Some(LINK), Some("gcal-p")));
        let busy = description(Kind::Google, &got[1].key, got[1].link.as_deref());
        assert_eq!(busy, "From Google Calendar.\n\ntheseus-calendar:gcal-w");
        assert_eq!(link_of(&busy), None);
        assert_eq!(link_of(&description(Kind::Reminder, "w#0", None)), None);
        // A link the mask touched is not shown.
        let masked = google_items(
            &[mirrored("gcal-p", 1_000, linked(LINK))],
            0,
            0,
            (10, None),
            |_| false,
            |t| t.replace("abc", "[hidden]"),
        );
        assert_eq!(masked[0].link, None);
        // A link too long for Discord's description is left out whole.
        let long = format!("https://x.example.test/{}", "e".repeat(DESC_MAX));
        let d = description(Kind::Google, "gcal-p", Some(&long));
        assert_eq!(d, "From Google Calendar.\n\ntheseus-calendar:gcal-p");
        // And the item does not carry it, so its digest matches the listed event.
        let got = google_items(
            &[mirrored("gcal-p", 1_000, linked(&long))],
            0,
            0,
            (10, None),
            |_| false,
            str::to_string,
        );
        assert_eq!(got[0].link, None);
    }

    #[test]
    fn a_changed_link_is_an_edit_and_no_link_keeps_the_digest_it_had() {
        // The digest of an event with no link is the one #250 saved, so the
        // agenda's events and Busy ones are not written again.
        assert_eq!(face_of("Dinner", "Cafe", None), "ab87bc53c76c47cf944d9824");
        let at = |face| {
            google_items(
                &[mirrored("gcal-l", 9_000, face)],
                0,
                0,
                (10, None),
                |_| false,
                str::to_string,
            )
        };
        let before = at(linked("https://calendar.example.test/e/1"));
        let saved = [entry(&before[0], "4")];
        assert_eq!(diff(&saved, &before, 0, 10), [], "the same link: nothing");
        let after = at(linked("https://calendar.example.test/e/2"));
        assert_eq!(
            diff(&saved, &after, 0, 10),
            [Op::Edit(saved[0].clone(), after[0].clone())]
        );
    }
}

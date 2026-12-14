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

/// A digest of what an event shows, its name and its place: a pass compares
/// it, and no one can read the words back from it.
pub(super) fn face_of(name: &str, location: &str) -> String {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update([0]);
    h.update(location.as_bytes());
    h.finalize()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Item {
    pub(super) fn face(&self) -> String {
        face_of(&self.name, &self.location)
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

/// `s` in at most `max` characters, an ellipsis where it was cut.
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// An event's description: what it is, and the marker that finds it. A
/// Google event's says only where it came from, whatever it shows.
pub(super) fn description(kind: Kind, key: &str) -> String {
    let what = match kind {
        Kind::Google => "From Google Calendar.".to_string(),
        k => format!("A Theseus {}.", k.noun()),
    };
    clip(&format!("{what}\n\n{MARK}{key}"), DESC_MAX)
}

/// The key a description carries.
pub(super) fn marker_of(description: &str) -> Option<&str> {
    let at = description.find(MARK)? + MARK.len();
    let key = description[at..].split_whitespace().next()?;
    (!key.is_empty()).then_some(key)
}

/// The events the next lines call for: the soonest `max` of them that start
/// at least `lead_ms` from `now`, one to a key.
pub(super) fn items(
    lines: &[AgendaLine],
    now: u64,
    lead_ms: u64,
    max: usize,
    shown: impl Fn(&AgendaLine) -> Shown,
) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for l in lines {
        let Some(kind) = Kind::of(l) else { continue };
        if l.at_ms < now.saturating_add(lead_ms) {
            continue;
        }
        let key = key_of(l);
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
        });
        if out.len() == max {
            break;
        }
    }
    out
}

/// The events the Google calendars call for: the soonest `max` of them that
/// start at least `lead_ms` from `now`, or that already stand (`standing`)
/// and have not ended, one to a key: a running event's own event is still
/// edited to Busy, or deleted, when Google says so. A Busy event is named
/// [`BUSY`] at [`NO_PLACE`] and `mask` never sees it; an open one is named by
/// the first line of its title and placed at its place, each through `mask`
/// (the vault's values hidden) and cut to Discord's length.
pub(super) fn google_items(
    events: &[Mirrored],
    now: u64,
    lead_ms: u64,
    max: usize,
    standing: impl Fn(&str) -> bool,
    mask: impl Fn(&str) -> String,
) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for e in events {
        if out.len() >= max {
            break;
        }
        let ahead = e.start_ms >= now.saturating_add(lead_ms);
        let running = standing(&e.key) && e.end_ms.max(e.start_ms + MINUTE) > now;
        if !(ahead || running) || out.iter().any(|i| i.key == e.key) {
            continue;
        }
        let (name, location) = match &e.face {
            Face::Busy => (BUSY.to_string(), NO_PLACE.to_string()),
            Face::Open { title, place } => {
                let t = mask(title.split('\n').next().unwrap_or("").trim());
                let p = place.as_deref().map(|p| mask(p.trim())).unwrap_or_default();
                let t = if t.is_empty() {
                    "(no title)"
                } else {
                    t.as_str()
                };
                let p = if p.is_empty() { NO_PLACE } else { p.as_str() };
                (clip(t, NAME_MAX), clip(p, NAME_MAX))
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

/// What brings `saved` to `want` at `now`, settling first, then deleting, then
/// editing, then making at most `room` events (the guild's room, after its own
/// events and the ones kept). A saved event whose time has passed is settled
/// whatever the agenda says now: a snoozed reminder is a new event. A Google
/// event under way stands until its end, and is still edited (to Busy, a new
/// end) or deleted (cancelled, declined, moved into the past) as Google says.
pub(super) fn diff(saved: &[Entry], want: &[Item], now: u64, room: usize) -> Vec<Op> {
    let mut ops = Vec::new();
    let (past, kept): (Vec<&Entry>, Vec<&Entry>) = saved.iter().partition(|e| settles_at(e) <= now);
    ops.extend(past.into_iter().cloned().map(Op::Settle));
    let mut edits = Vec::new();
    for e in &kept {
        match want.iter().find(|i| i.key == e.key) {
            None => ops.push(Op::Delete((*e).clone())),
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
        .filter(|i| !kept.iter().any(|e| e.key == i.key))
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
        let got = items(&lines, 0, 0, 10, private);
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
        let got = items(&lines, 0, 0, 10, private);
        assert_eq!(got.len(), 10);
        assert!(got.iter().all(|i| i.key != "w10#0"));
        // Past the lead, a start too close to now is left alone.
        let near = [line("w1", AgendaWhat::Due, 20_000, "x")];
        assert!(items(&near, 0, 30_000, 10, private).is_empty());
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
        assert!(description(Kind::Run, &"k".repeat(2000)).chars().count() <= DESC_MAX);
    }

    #[test]
    fn a_description_carries_the_key_back() {
        let d = description(Kind::Reminder, "wake_ab12#0");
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
            10,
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
        let d = description(Kind::Google, &got[0].key);
        assert_eq!(d, "From Google Calendar.\n\ntheseus-calendar:gcal-a");
        assert_eq!(marker_of(&d), Some("gcal-a"));
    }

    #[test]
    fn google_events_are_capped_led_and_given_an_end() {
        let many: Vec<Mirrored> = (0..5)
            .map(|n| mirrored(&format!("gcal-{n}"), 1_000_000 + n * 1000, Face::Busy))
            .collect();
        assert_eq!(
            google_items(&many, 0, 0, 3, |_| false, str::to_string).len(),
            3
        );
        assert!(google_items(&many, 0, 0, 0, |_| false, str::to_string).is_empty());
        assert_eq!(
            google_items(&many, 1_000_000, 1500, 10, |_| false, str::to_string).len(),
            3,
            "a start too close to now is left alone"
        );
        let mut instant = mirrored("gcal-z", 5_000, Face::Busy);
        instant.end_ms = 5_000;
        let got = google_items(&[instant], 0, 0, 10, |_| false, str::to_string);
        assert_eq!(got[0].end_ms, 5_000 + MINUTE);
        let long = "é".repeat(150);
        let got = google_items(
            &[mirrored("gcal-l", 9_000, open(&long, Some(&long)))],
            0,
            0,
            10,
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
            10,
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
            10,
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
            10,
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
                10,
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
    fn a_google_key_is_told_from_an_agenda_key() {
        assert!(is_google("gcal-0123abcd"));
        assert!(!is_google("gcal-wake#0"));
        assert!(!is_google("wake_ab12#0"));
    }

    #[test]
    fn the_store_keeps_a_digest_of_what_shows_never_the_words() {
        let f = face_of("Dinner with Ana", "Cafe Rosa");
        assert!(!f.contains("Dinner") && !f.contains("Cafe"));
        assert_ne!(f, face_of("Dinner with Ana", "Home"));
        assert_ne!(face_of("ab", "c"), face_of("a", "bc"));
        // An event that turns to work is edited to Busy.
        let before = google_items(
            &[mirrored("gcal-w", 9_000, open("Dinner", None))],
            0,
            0,
            10,
            |_| false,
            str::to_string,
        );
        let after = google_items(
            &[mirrored("gcal-w", 9_000, Face::Busy)],
            0,
            0,
            10,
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
        };
        let new = Item {
            at_ms: 5_000,
            end_ms: 5_400,
            ..old.clone()
        };
        let ops = diff(&[entry(&old, "1")], std::slice::from_ref(&new), 1_000, 10);
        assert_eq!(ops, [Op::Settle(entry(&old, "1")), Op::Create(new)]);
    }
}

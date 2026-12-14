//! What the Discord calendar may show of a Google event (issue 129): the
//! owner's personal events in full, his work events only as "Busy".
//!
//! - **Judged where the event is read.** [`Judge::verdict`] runs on Google's own
//!   JSON when the calendar cache projects an event (`calendar_cache::project`),
//!   so it sees every field Google sent: the organizer, the creator, every
//!   attendee, the description. The verdict is kept beside the event, in
//!   memory, and nothing of the JSON is.
//! - **Fail closed.** An event is personal only when everything says so: the
//!   names are known (`[privacy] sensitive_names` was handed over at build),
//!   the account is not on a sensitive domain, Google listed every attendee,
//!   each address it names (organizer, creator, attendees, and any address or
//!   sensitive domain in any of its text) is off the sensitive domains
//!   (`[google] sensitive_domains`, else any workplace domain), no text of it
//!   names a sensitive name, and the owner did not mark it private. Anything
//!   else is work. A calendar that is sensitive makes all of its events work,
//!   and a free/busy block, which has no words, is always "Busy".
//! - **An allow-list.** What leaves this module for Discord is a [`Mirrored`]:
//!   an opaque key, the times, and a [`Face`]. [`Face::Busy`] carries nothing
//!   at all; only [`Face::Open`] carries a title, a place and a link to the
//!   event's Google Calendar entry. A work event has no link: Google's link
//!   names the entry and the calendar it is on. The key is a hash
//!   of Google's event id, so the same event in two calendars is one event, and
//!   the one that is work wins ([`merged`]).
//! - **Declined events are left out**, and so are cancelled ones (the cache
//!   never keeps them).

use serde_json::Value;
use sha2::{Digest, Sha256};
use theseus_judge::names::Names;
use theseus_protocol::calendar::CalendarEvent;

use crate::config::google_calendars::sensitive_by_domain;

/// The name a work event shows.
pub const BUSY: &str = "Busy";
/// What every mirrored key starts with: no work item's id does, and it holds
/// no `#` (`plan::key_of` puts one in every agenda key).
pub const KEY_PREFIX: &str = "gcal-";

/// What an event may show in the guild.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    /// Work, or not known to be personal: the time alone.
    Busy,
    /// Personal: its title, its place when it has one, and its Google
    /// Calendar entry's address when Google gave one ([`link_of`]).
    Open {
        title: String,
        place: Option<String>,
        link: Option<String>,
    },
}

/// The longest link the mirror passes on; a longer one is left out.
pub const LINK_MAX: usize = 300;

/// An event's link as the mirror may show it: Google's `htmlLink`, when it is
/// an `https://` address of no more than [`LINK_MAX`] characters with no space
/// or control character in it; else none.
pub fn link_of(html_link: &str) -> Option<String> {
    let ok = html_link.starts_with("https://")
        && html_link.len() > "https://".len()
        && html_link.chars().count() <= LINK_MAX
        && !html_link
            .chars()
            .any(|c| c.is_whitespace() || c.is_control());
    ok.then(|| html_link.to_string())
}

/// One Google event as the Discord calendar receives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mirrored {
    /// Opaque and stable: a hash of Google's event id.
    pub key: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub all_day: bool,
    pub face: Face,
}

/// The calendars over a window, as the mirror receives them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MirrorRead {
    /// Soonest first; one to a key.
    pub events: Vec<Mirrored>,
    /// Every calendar was read. When one was not, an event missing from
    /// `events` may only be unread, and the mirror deletes none.
    pub whole: bool,
}

/// What the cache decided of an event when it read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Personal,
    Work,
}

/// What a verdict is judged with.
pub(crate) struct Judge<'a> {
    pub account: &'a str,
    pub domains: Option<&'a [String]>,
    /// None until the daemon hands the names over: every event is work.
    pub names: Option<&'a Names>,
}

impl Judge<'_> {
    /// Personal only when nothing says work, and everything could be told.
    pub(crate) fn verdict(&self, e: &Value) -> Verdict {
        if self.is_personal(e) {
            Verdict::Personal
        } else {
            Verdict::Work
        }
    }

    fn is_personal(&self, e: &Value) -> bool {
        let Some(names) = self.names else {
            return false;
        };
        if sensitive_by_domain(self.account, self.domains) {
            return false;
        }
        if matches!(e["visibility"].as_str(), Some("private" | "confidential")) {
            return false;
        }
        if e["attendeesOmitted"] != Value::Null && e["attendeesOmitted"] != false {
            return false;
        }
        let Some(people) = people(e) else {
            return false;
        };
        if people.iter().any(|a| sensitive_by_domain(a, self.domains)) {
            return false;
        }
        let mut raw = Vec::new();
        strings(e, &mut raw);
        // Each string as Google sent it, and as a reader sees it: tags gone
        // (joined, and spaced), entities decoded, invisible characters out.
        // An entity that cannot be read may hide a name: that is not personal.
        if raw.iter().any(|t| unreadable(t)) {
            return false;
        }
        let texts: Vec<String> = raw
            .iter()
            .flat_map(|t| [t.to_string(), plain(t, ""), plain(t, " ")])
            .collect();
        for t in &texts {
            if addresses(t).any(|a| sensitive_by_domain(a, self.domains)) {
                return false;
            }
            if let Some(list) = self.domains {
                let low = t.to_ascii_lowercase();
                let named = |d: &String| {
                    let d = d.trim().to_ascii_lowercase();
                    !d.is_empty() && low.contains(&d)
                };
                if list.iter().any(named) {
                    return false;
                }
            }
        }
        names.hits(&texts.join("\n")).is_empty()
    }
}

/// `t` as it reads: each `<...>` tag replaced by `gap`, the common HTML
/// entities and numeric ones decoded, and zero-width and soft-hyphen
/// characters dropped.
fn plain(t: &str, gap: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        match rest[at..].find('>') {
            Some(end) => {
                out.push_str(gap);
                rest = &rest[at + end + 1..];
            }
            None => {
                out.push_str(&rest[at..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    decode(&out)
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'
            )
        })
        .collect()
}

/// Whether `t` holds an HTML entity [`decode`] cannot read (`&name;` of
/// letters and digits that is not one it knows, or a numeric one that names no
/// character).
fn unreadable(t: &str) -> bool {
    let mut rest = t;
    while let Some(at) = rest.find('&') {
        let tail = &rest[at + 1..];
        if let Some(semi) = tail.find(';').filter(|i| *i <= 32) {
            let body = &tail[..semi];
            let shaped =
                !body.is_empty() && body.chars().all(|c| c.is_ascii_alphanumeric() || c == '#');
            if shaped && entity(body).is_none() {
                return true;
            }
        }
        rest = tail;
    }
    false
}

/// One entity's character: a named one this knows, or a numeric one.
fn entity(body: &str) -> Option<char> {
    let named = match body {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" | "rsquo" | "lsquo" => '\'',
        "ldquo" | "rdquo" => '"',
        "nbsp" | "ensp" | "emsp" | "thinsp" => ' ',
        "ndash" | "mdash" | "hyphen" | "dash" => '-',
        "hellip" => '…',
        "shy" | "zwnj" | "zwj" => '\u{200b}',
        _ => {
            let n = body.strip_prefix('#')?;
            let v = match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok()?,
                None => n.parse().ok()?,
            };
            return char::from_u32(v);
        }
    };
    Some(named)
}

/// HTML entities, those [`entity`] knows; any other is left as it was (and
/// [`unreadable`] has made the event Busy).
fn decode(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let semi = tail.find(';').filter(|i| *i <= 12);
        let Some(semi) = semi else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let body = &tail[1..semi];
        match entity(body) {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The organizer's, the creator's and every attendee's address; None when
/// the organizer has none, or an attendee is listed without one, or the
/// attendees are not a list: who the event is with cannot be told.
fn people(e: &Value) -> Option<Vec<&str>> {
    fn addr(v: &Value) -> Option<&str> {
        v["email"].as_str().filter(|s| !s.trim().is_empty())
    }
    let mut out = vec![addr(&e["organizer"])?];
    if e["creator"] != Value::Null {
        out.push(addr(&e["creator"])?);
    }
    match &e["attendees"] {
        Value::Null => {}
        Value::Array(list) => {
            for a in list {
                out.push(addr(a)?);
            }
        }
        _ => return None,
    }
    Some(out)
}

/// Every string in `v`, keys left out.
fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(m) => m.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

/// The addresses a text holds: each run between separators with an `@` in
/// it, its trailing dots cut.
fn addresses(t: &str) -> impl Iterator<Item = &str> {
    t.split(|c: char| c.is_whitespace() || "<>()[]{},;:\"'`|/\\".contains(c))
        .map(|w| w.trim_end_matches(['.', '!', '?']))
        .filter(|w| w.contains('@'))
}

/// The mirror's key for Google's event id `id`.
pub fn key_of(id: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"theseus-calendar-mirror\0");
    h.update(id.as_bytes());
    let hex: String = h.finalize()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{KEY_PREFIX}{hex}")
}

/// The mirror's key for a free/busy block of `calendar`.
pub(crate) fn busy_key(calendar: &str, start_ms: u64, end_ms: u64) -> String {
    key_of(&format!("busy\0{calendar}\0{start_ms}\0{end_ms}"))
}

/// `event` as the mirror receives it: None when the owner declined it; Busy
/// when it is work, its calendar is sensitive, or it is a free/busy block.
pub(crate) fn mirrored(
    key: &str,
    event: &CalendarEvent,
    verdict: Verdict,
    calendar_sensitive: bool,
) -> Option<Mirrored> {
    if event.self_response.as_deref() == Some("declined") {
        return None;
    }
    let open = verdict == Verdict::Personal && !calendar_sensitive && !event.busy;
    let face = match (open, &event.title) {
        (true, Some(title)) => Face::Open {
            title: title.clone(),
            place: event.location.clone(),
            link: link_of(&event.html_link),
        },
        _ => Face::Busy,
    };
    Some(Mirrored {
        key: key.to_string(),
        start_ms: event.start_ms,
        end_ms: event.end_ms,
        all_day: event.all_day,
        face,
    })
}

/// One event to a key, soonest first: where an event is in two calendars, the
/// copy that is Busy wins.
pub(crate) fn merged(mut events: Vec<Mirrored>) -> Vec<Mirrored> {
    events.sort_by_key(|e| (e.start_ms, e.end_ms));
    let mut out: Vec<Mirrored> = Vec::new();
    for e in events {
        match out.iter_mut().find(|x| x.key == e.key) {
            Some(x) => {
                if e.face == Face::Busy {
                    x.face = Face::Busy;
                }
            }
            None => out.push(e),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ACCOUNT: &str = "owner@personal.example.test";
    const WORK: &str = "corp.example.test";

    fn ev() -> Value {
        json!({"id": "e1", "summary": "Dinner", "location": "Home",
            "organizer": {"email": ACCOUNT, "self": true},
            "creator": {"email": ACCOUNT, "self": true},
            "attendees": [{"email": ACCOUNT, "self": true}, {"email": "friend@else.example.test"}]})
    }

    fn judge<'a>(names: &'a Names, domains: &'a [String]) -> Judge<'a> {
        Judge {
            account: ACCOUNT,
            domains: Some(domains),
            names: Some(names),
        }
    }

    fn sets() -> (Names, Vec<String>) {
        (
            Names::new(&["Widget Works".to_string()]),
            vec![WORK.to_string()],
        )
    }

    #[test]
    fn a_plain_personal_event_is_personal() {
        let (n, d) = sets();
        assert_eq!(judge(&n, &d).verdict(&ev()), Verdict::Personal);
    }

    /// Each a patch of the plain personal event's top-level fields.
    fn work_cases() -> Vec<(&'static str, Value)> {
        let me = json!({"email": ACCOUNT, "self": true});
        let friend = json!({"email": "friend@else.example.test"});
        let with = |extra: Value| json!({"attendees": [me.clone(), friend.clone(), extra]});
        vec![
            (
                "organizer",
                json!({"organizer": {"email": format!("boss@{WORK}")}}),
            ),
            (
                "subdomain organizer",
                json!({"organizer": {"email": format!("x@mail.{WORK}")}}),
            ),
            (
                "creator",
                json!({"creator": {"email": format!("pa@{WORK}")}}),
            ),
            (
                "attendee",
                with(json!({"email": format!("Dev@{}", WORK.to_uppercase())})),
            ),
            ("name in title", json!({"summary": "widget works sync"})),
            (
                "name in description",
                json!({"description": "agenda: the\nWidget, works plan"}),
            ),
            (
                "name in a display name",
                json!({"organizer": {"email": ACCOUNT, "displayName": "Widget Works Team"}}),
            ),
            (
                "address in description",
                json!({"description": format!("ask <lead@{WORK}>.")}),
            ),
            (
                "domain in a call link",
                json!({"hangoutLink": format!("https://meet.{WORK}/abc")}),
            ),
            ("private", json!({"visibility": "private"})),
            ("confidential", json!({"visibility": "confidential"})),
            ("attendees omitted", json!({"attendeesOmitted": true})),
            (
                "no organizer address",
                json!({"organizer": {"displayName": "someone"}}),
            ),
            (
                "an attendee without an address",
                with(json!({"displayName": "a room"})),
            ),
            ("attendees not a list", json!({"attendees": "everyone"})),
            (
                "a name split by a tag",
                json!({"description": "Widget <b>Works</b>"}),
            ),
            (
                "a name joined by a break",
                json!({"description": "Widget<br>Works"}),
            ),
            (
                "a name split by an entity",
                json!({"description": "Widget&nbsp;Works"}),
            ),
            (
                "a name in numeric entities",
                json!({"summary": "&#87;idget &#x57;orks"}),
            ),
            (
                "a name split by a zero-width space",
                json!({"summary": "Wid\u{200b}get Works"}),
            ),
            (
                "an entity not known",
                json!({"description": "Widget&zz9;Works"}),
            ),
            ("an en space", json!({"description": "Widget&ensp;Works"})),
            (
                "an address in an entity",
                json!({"description": format!("lead&#64;{WORK}")}),
            ),
        ]
    }

    #[test]
    fn work_by_organizer_creator_attendee_text_name_or_mark() {
        let (n, d) = sets();
        let j = judge(&n, &d);
        for (why, patch) in work_cases() {
            let mut e = ev();
            for (k, v) in patch.as_object().unwrap() {
                e[k] = v.clone();
            }
            assert_eq!(j.verdict(&e), Verdict::Work, "{why}");
        }
    }

    #[test]
    fn without_the_names_or_on_a_work_account_everything_is_work() {
        let (n, d) = sets();
        let blind = Judge {
            account: ACCOUNT,
            domains: Some(&d),
            names: None,
        };
        assert_eq!(blind.verdict(&ev()), Verdict::Work);
        let work_account = Judge {
            account: "owner@corp.example.test",
            domains: Some(&d),
            names: Some(&n),
        };
        assert_eq!(work_account.verdict(&ev()), Verdict::Work);
    }

    #[test]
    fn with_no_domains_set_any_workplace_domain_is_work_and_consumer_ones_are_not() {
        let n = Names::new(&[]);
        let j = Judge {
            account: "owner@gmail.com",
            domains: None,
            names: Some(&n),
        };
        let mut e = ev();
        e["organizer"] = json!({"email": "owner@gmail.com"});
        e["creator"] = json!({"email": "owner@gmail.com"});
        e["attendees"] = json!([{"email": "pal@googlemail.com"},
            {"email": "room-1@resource.calendar.google.com"}]);
        assert_eq!(j.verdict(&e), Verdict::Personal);
        e["attendees"] = json!([{"email": "pal@any-company.example"}]);
        assert_eq!(j.verdict(&e), Verdict::Work);
    }

    fn event(title: &str) -> CalendarEvent {
        CalendarEvent {
            key: "k".into(),
            start_ms: 10,
            end_ms: 20,
            title: Some(title.into()),
            location: Some("Cafe".into()),
            call: Some("https://call.example.test".into()),
            attendees: 3,
            html_link: "https://cal.example.test/e".into(),
            ..Default::default()
        }
    }

    #[test]
    fn busy_carries_no_words_and_declined_is_left_out() {
        let e = event("Dinner");
        let open = mirrored("gcal-1", &e, Verdict::Personal, false).unwrap();
        assert_eq!(
            open.face,
            Face::Open {
                title: "Dinner".into(),
                place: Some("Cafe".into()),
                link: Some("https://cal.example.test/e".into()),
            }
        );
        for (v, cal) in [
            (Verdict::Work, false),
            (Verdict::Personal, true),
            (Verdict::Work, true),
        ] {
            let m = mirrored("gcal-1", &e, v, cal).unwrap();
            assert_eq!(m.face, Face::Busy);
            let shown = format!("{m:?}");
            assert!(
                !shown.contains("Dinner") && !shown.contains("Cafe") && !shown.contains("cal."),
                "{shown}"
            );
        }
        let block = CalendarEvent {
            busy: true,
            title: None,
            ..e.clone()
        };
        assert_eq!(
            mirrored("gcal-2", &block, Verdict::Personal, false)
                .unwrap()
                .face,
            Face::Busy
        );
        let declined = CalendarEvent {
            self_response: Some("declined".into()),
            ..e
        };
        assert_eq!(
            mirrored("gcal-3", &declined, Verdict::Personal, false),
            None
        );
    }

    #[test]
    fn a_link_is_an_https_address_of_sane_length_or_none() {
        let ok = "https://www.google.com/calendar/event?eid=YWJj";
        assert_eq!(link_of(ok).as_deref(), Some(ok));
        for bad in [
            "",
            "https://",
            "http://www.google.com/calendar/event?eid=YWJj",
            "javascript:alert(1)",
            "https://a.example.test/e x",
            "https://a.example.test/e\nfrom",
        ] {
            assert_eq!(link_of(bad), None, "{bad:?}");
        }
        let long = format!("https://a.example.test/{}", "e".repeat(LINK_MAX));
        assert_eq!(link_of(&long), None);
        // A personal event without a link shows none.
        let e = CalendarEvent {
            html_link: String::new(),
            ..event("Dinner")
        };
        let m = mirrored("gcal-1", &e, Verdict::Personal, false).unwrap();
        assert!(matches!(m.face, Face::Open { link: None, .. }));
    }

    #[test]
    fn plain_text_reads_as_a_person_reads_it() {
        assert_eq!(plain("a <b>b</b> &amp; &lt;c&gt;", ""), "a b & <c>");
        assert_eq!(plain("x<br/>y", " "), "x y");
        assert_eq!(plain("&#65;&#x42;&unknown; & ;", ""), "AB&unknown; & ;");
        assert!(unreadable("a &unknown; b") && unreadable("&#xZZ;"));
        assert!(!unreadable("Tom & Jerry; q?a=1&b=2; &amp; &#233; &mdash;"));
        assert_eq!(plain("no tag < here", ""), "no tag < here");
        assert_eq!(plain("so\u{ad}ft", ""), "soft");
    }

    #[test]
    fn a_key_is_opaque_stable_and_prefixed() {
        let k = key_of("abc123_20261214T160000Z");
        assert_eq!(k, key_of("abc123_20261214T160000Z"));
        assert!(k.starts_with(KEY_PREFIX) && !k.contains('#') && !k.contains("abc123"));
        assert_ne!(k, key_of("abc124_20261214T160000Z"));
        assert_ne!(busy_key("c", 1, 2), busy_key("c", 1, 3));
    }

    #[test]
    fn the_same_event_twice_is_one_and_busy_wins() {
        let m = |key: &str, at: u64, face: Face| Mirrored {
            key: key.into(),
            start_ms: at,
            end_ms: at + 1,
            all_day: false,
            face,
        };
        let open = Face::Open {
            title: "Lunch".into(),
            place: None,
            link: None,
        };
        let got = merged(vec![
            m("gcal-b", 20, open.clone()),
            m("gcal-a", 10, open.clone()),
            m("gcal-b", 20, Face::Busy),
        ]);
        assert_eq!(got, [m("gcal-a", 10, open), m("gcal-b", 20, Face::Busy)]);
    }
}

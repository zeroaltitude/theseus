//! His message put into the things it names (issue 167): one short call of a small model, whose answer is a form, and what
//! code holds it to. The model only words; whether a thing is his, and what is done about it, is the judge's
//! (`judge/help.rs`).
//!
//! **Nothing is taken on its word**: the piece of the message a thing is in must be in the message, every word of its title
//! in that piece (else the piece is its title), and its date must read as one.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::provider::one_tool::{one_tool, Forcing};
use crate::provider::ProviderRequest;
use crate::scrub::safe;
use theseus_protocol::help::Apart;
use theseus_protocol::tasks::TaskRecord;

pub const TOOL: &str = "note_things";
/// The answer's most tokens: six things of a line or two, and room for a model that thinks anyway.
pub const MAX_TOKENS: u32 = 2_000;
/// The most things of one message.
pub const THINGS: usize = 6;
const MESSAGE_CHARS: usize = 6_000;
const REPLY_CHARS: usize = 1_500;
const TITLE_CHARS: usize = 120;

pub const INSTRUCTIONS: &str = "The owner's message below names things he himself still has to do, wants to do, or has \
scheduled. Write each of them down with the note_things tool, in his own words and his language, from the message and \
nothing else. Leave out what he asks the assistant to do now, what is somebody else's, quoted, imagined or over, and \
whatever was done about it already.";

/// What stood on his list, or was done in the turn, as the call is shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct There {
    /// The task it is; none for a reminder that was set.
    pub task: Option<String>,
    pub words: String,
    /// It ended, or was taken back: it is there, and is not made again.
    pub over: bool,
    /// The task's date.
    pub due: Option<u64>,
    /// The reminder that the turn set, where it is one.
    pub comes: Option<Apart>,
    /// A reminder that the turn set, where a task may take it over: said once, at a time.
    pub wake: Option<Wake>,
}

impl There {
    pub fn task(t: &TaskRecord, words: String, over: bool) -> Self {
        There {
            task: Some(t.id.clone()),
            words,
            over,
            due: t.due_at_ms,
            comes: None,
            wake: None,
        }
    }
}

/// A pending reminder: whose execution's, which, and when.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wake {
    pub execution: String,
    pub id: String,
    pub at_ms: u64,
    /// What it says.
    pub note: String,
}

/// What the call reads.
pub struct Told<'a> {
    /// `Thu 2026-12-24 21:13`.
    pub said_at: &'a str,
    pub message: &'a str,
    pub reply: &'a str,
    /// What the turn did, then what stands open on his list.
    pub did: &'a [There],
    pub open: &'a [There],
}

/// A thing of the message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Thing {
    /// The piece of the message it is in.
    pub piece: String,
    pub title: String,
    /// Its own date, as `2026-12-29 15:00`, or a day alone.
    pub when: Option<String>,
    /// When he asks to be reminded of it, where he names that.
    pub remind: Option<String>,
    /// What is there already that it may be: an index into `did`, then `open`.
    pub there: Option<usize>,
    /// What kind of thing it is, in two to four words.
    pub kind: String,
}

pub fn tool() -> Value {
    let text = |what: &str| json!({"type": "string", "description": what});
    json!({
        "name": TOOL,
        "description": "The things the message names, at most six; none where there is none.",
        "input_schema": {
            "type": "object",
            "properties": {"things": {"type": "array", "items": {
                "type": "object",
                "properties": {
                    "piece": text("The words of the message that say it, copied exactly."),
                    "title": text("The thing in a few words, each of them out of the piece: “buy milk”, “dentist”."),
                    "when": text("The date the message gives for this very thing, or by which it is due: YYYY-MM-DD, or YYYY-MM-DD HH:MM where it names an hour; empty where it gives none."),
                    "remind": text("Only where he names a time to be reminded at: that time, in the same form; else empty."),
                    "there": text("The label (D1, T4) of what is there already and is this very thing; else empty."),
                    "kind": text("What kind of thing it is, in two to four plain words that would fit others like it: “things to buy”, “calls to make”, “appointments”.")
                },
                "required": ["piece", "title", "when", "remind", "there", "kind"]
            }}},
            "required": ["things"]
        }
    })
}

pub fn request(
    model: &str,
    how: Forcing,
    t: &Told<'_>,
    scrub: &dyn Fn(&str) -> String,
) -> ProviderRequest {
    let cut = |s: &str, n: usize| safe::head(&scrub(s), n).0.to_string();
    let list = |label: &str, all: &[There]| {
        let lines: Vec<String> = (all.iter().enumerate())
            .map(|(n, x)| {
                let over = if x.over { " (taken back, or over)" } else { "" };
                format!("{label}{}: {}{over}", n + 1, cut(&x.words, TITLE_CHARS * 2))
            })
            .collect();
        match lines.is_empty() {
            true => "none".to_string(),
            false => lines.join("\n"),
        }
    };
    let body = format!(
        "Said on {}.\n\n<message>\n{}\n</message>\n\nThe assistant answered:\n<reply>\n{}\n</reply>\n\nDone in that turn \
         already:\n{}\n\nOpen on his list:\n{}",
        t.said_at,
        cut(t.message, MESSAGE_CHARS),
        cut(t.reply, REPLY_CHARS),
        list("D", t.did),
        list("T", t.open),
    );
    let (tool, choice) = one_tool(tool(), how.force);
    ProviderRequest {
        model: model.to_string(),
        max_tokens: MAX_TOKENS,
        system: vec![json!({"type": "text", "text": INSTRUCTIONS})],
        messages: vec![json!({"role": "user", "content": [{"type": "text", "text": body}]})],
        tools: vec![tool],
        thinking: how.thinking,
        output_config: None,
        cache_control: None,
        betas: Vec::new(),
        extra: BTreeMap::from([("tool_choice".to_string(), choice)]),
        image_tokens: 0,
    }
}

/// How many words of three letters or more two things share, and of all where one has only shorter ones (`PT`): which of a
/// long list are worth asking the judge about. It decides nothing.
pub fn shared(a: &str, b: &str) -> usize {
    let long = |all: &BTreeSet<String>| -> BTreeSet<String> {
        (all.iter())
            .filter(|w| w.chars().count() >= 3)
            .cloned()
            .collect()
    };
    let (a, b) = (words(a), words(b));
    let (la, lb) = (long(&a), long(&b));
    if la.is_empty() || lb.is_empty() {
        return a.intersection(&b).count();
    }
    la.intersection(&lb).count()
}

/// The words of `s`, small, without what stands around them.
fn words(s: &str) -> BTreeSet<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The things of an answer that hold against `message`; none where it holds no such call. `did` and `open` are how many of
/// each it was shown.
pub fn parse(content: &[Value], message: &str, (did, open): (usize, usize)) -> Option<Vec<Thing>> {
    let input = content
        .iter()
        .find(|b| b["type"] == "tool_use" && b["name"] == TOOL)?
        .get("input")?;
    let whole = one_line(message).to_lowercase();
    let mut out: Vec<Thing> = Vec::new();
    for t in input["things"].as_array()?.iter().take(THINGS) {
        let get = |k: &str| one_line(t[k].as_str().unwrap_or_default());
        let piece = get("piece");
        if piece.is_empty() || !whole.contains(&piece.to_lowercase()) {
            continue;
        }
        let said = words(&piece);
        let title = Some(get("title"))
            .filter(|t| !t.is_empty() && words(t).is_subset(&said))
            .unwrap_or_else(|| piece.clone());
        let title = safe::head(&title, TITLE_CHARS).0.trim().to_string();
        let mut first = title.chars();
        let title = first.next().map_or(String::new(), |c| {
            c.to_uppercase().collect::<String>() + first.as_str()
        });
        let there = get("there");
        let index = |label: char, most: usize, from: usize| {
            let n: usize = there.strip_prefix(label)?.parse().ok()?;
            (1..=most).contains(&n).then(|| from + n - 1)
        };
        let some = |s: String| Some(s).filter(|s| !s.is_empty());
        let thing = Thing {
            piece,
            title,
            when: some(get("when")),
            remind: some(get("remind")),
            there: index('D', did, 0).or_else(|| index('T', open, did)),
            kind: safe::head(
                &get("kind").to_lowercase(),
                super::super::habits::KIND_CHARS,
            )
            .0
            .to_string(),
        };
        // The same words with another date are another thing.
        let same = |x: &Thing| {
            (&x.title, &x.when, &x.remind) == (&thing.title, &thing.when, &thing.remind)
        };
        if !out.iter().any(same) {
            out.push(thing);
        }
    }
    Some(out)
}

/// A date of an answer as unix ms, and whether it names an hour; none for one that does not read, or lies before `said_ms`.
/// It is read against when the message was said, not against now.
pub fn date(
    text: &str,
    said_ms: u64,
    zone: &theseus_kernel::TimeZone,
    max_ahead_ms: u64,
) -> Option<(u64, bool)> {
    let at = theseus_kernel::when::parse_calendar(text, said_ms, zone)?.ok()?;
    let hour = text.contains(':');
    // A day alone is that day's morning: today's is still today.
    let from = match hour {
        true => said_ms,
        false => said_ms.saturating_sub(86_400_000),
    };
    (at > from && at - from <= max_ahead_ms).then_some((at, hour))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(things: Value) -> Vec<Value> {
        vec![json!({"type": "tool_use", "name": TOOL, "input": {"things": things}})]
    }

    fn thing(piece: &str, title: &str, there: &str) -> Value {
        json!({"piece": piece, "title": title, "when": "", "remind": "", "there": there, "kind": "Things to buy"})
    }

    /// KEY: a thing that is not in his words is dropped, and a title that says more than they do is his words.
    #[test]
    fn what_the_message_does_not_say_is_not_written_down() {
        let m = "ok thanks.  I need to buy\nmilk, and the boat wants paint";
        let got = parse(
            &answer(json!([
                thing("I need to buy milk", "buy milk", ""),
                thing("the boat wants paint", "Paint the old boat red", ""),
                thing("call the vet", "Call the vet", ""),
                thing("I need to buy milk", "buy milk", ""),
            ])),
            m,
            (0, 0),
        )
        .unwrap();
        let titles: Vec<&str> = got.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["Buy milk", "The boat wants paint"]);
        assert_eq!(got[0].kind, "things to buy");
        assert_eq!(
            parse(&[json!({"type": "text", "text": "none"})], m, (0, 0)),
            None
        );
        assert_eq!(parse(&answer(json!([])), m, (0, 0)), Some(vec![]));
    }

    /// KEY: two appointments of one name are two things.
    #[test]
    fn the_same_words_on_two_dates_are_two_things() {
        let on = |piece: &str, when: &str| {
            let mut t = thing(piece, "physio", "");
            t["when"] = json!(when);
            t
        };
        let m = "physio on Tuesday, and physio again on Friday";
        let things = json!([
            on("physio on Tuesday", "2026-10-13"),
            on("physio again on Friday", "2026-10-16"),
            on("physio on Tuesday", "2026-10-13"),
        ]);
        let got = parse(&answer(things), m, (0, 0)).unwrap();
        let when: Vec<_> = got.iter().filter_map(|t| t.when.as_deref()).collect();
        assert_eq!(when, ["2026-10-13", "2026-10-16"]);
    }

    #[test]
    fn a_label_names_what_was_shown_and_nothing_else() {
        let m = "still need milk, eggs, rope";
        let things = json!([
            thing("milk", "milk", "T2"),
            thing("eggs", "eggs", "D1"),
            thing("rope", "rope", "T9"),
        ]);
        let got = parse(&answer(things), m, (1, 2)).unwrap();
        let there: Vec<Option<usize>> = got.iter().map(|t| t.there).collect();
        assert_eq!(there, [Some(2), Some(0), None]);
    }

    #[test]
    fn a_date_is_read_from_when_it_was_said() {
        let zone = theseus_kernel::TimeZone::posix("MST7").unwrap();
        // 2026-10-12 17:00 UTC: 10:00 there, a Monday.
        let said = crate::wake::parse_at("2026-10-12T17:00:00Z").unwrap();
        let at = |s: &str| crate::wake::parse_at(s).unwrap();
        let read = |t: &str| date(t, said, &zone, 400 * 86_400_000);
        assert_eq!(
            read("2026-10-13 15:00"),
            Some((at("2026-10-13T22:00:00Z"), true))
        );
        assert_eq!(
            read("2026-10-12"),
            Some((at("2026-10-12T16:00:00Z"), false)),
            "today"
        );
        assert_eq!(read("2026-10-12 09:00"), None, "over when he said it");
        assert_eq!(read("next month"), None);
    }

    /// It is asked as every one-tool call is, and what it reads is scrubbed.
    #[test]
    fn the_request_holds_what_is_there_and_no_secret() {
        let there = |words: &str, over| There {
            task: None,
            words: words.into(),
            over,
            due: None,
            comes: None,
            wake: None,
        };
        let told = Told {
            said_at: "Mon 2026-10-12 10:00",
            message: "milk, and key-7f3a",
            reply: "Noted.",
            did: &[there("Buy eggs", true)],
            open: &[there("Paint the shed", false)],
        };
        let build = |how| request("m", how, &told, &|t| t.replace("key-7f3a", "[masked]"));
        crate::provider::one_tool::assert_both_shapes(build, TOOL);
        let c = crate::catalog::Catalog::builtin();
        let r = build(c.forcing("claude-haiku-5-5"));
        let text = r.messages[0]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("D1: Buy eggs (taken back, or over)"),
            "{text}"
        );
        assert!(text.contains("T1: Paint the shed\n") || text.ends_with("T1: Paint the shed"));
        assert!(text.contains("[masked]") && !text.contains("key-7f3a"));
    }
}

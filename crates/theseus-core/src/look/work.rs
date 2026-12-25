//! `look.work`: Theseus tells the owner's own turn what work it has going (issue 28): all of it, as the
//! command line's `tasks` and `status` do.
//!
//! A turn ran `theseus tasks`, `theseus status` and `theseus wake list` in a shell for exactly this: the
//! command line is a screen for the owner's terminal. The words are the daemon's own views, read with no shell.
//!
//! **Whose it is: Theseus's, whole** (the owner, 2026-11-19: "the scope should be global for tasks,
//! projects, etc. It's weird if you get bad answers to things you feel like you know about"). The
//! tasks of every conversation, each with where it was started; what waits on the owner anywhere, each
//! with where; the open projects; the routines; and the reminders and check-ins coming. This
//! conversation's come first. The views are the ones the command line reads (`Core::tasks`,
//! `confirm_list`, `project_list`, `routine_list`, `wakes`), so nothing is given that `theseus tasks`,
//! `status` and `wake list` would not print. **History stays this conversation's**: its last
//! messages; another conversation's are `theseus history SESSION`, which runs as it does. A call may
//! say `scope: here` for this conversation alone.
//!
//! **Filters and one more part** (the data-gap plan, G8 and G10). `digest` (named, never in the default set: it
//! reads the ledger when its window is older than the board's notices) is `theseus digest`'s answer for a `since`
//! (24 hours when none is given), read from the same `work.digest` the command and the cockpit read, and it never
//! records that the owner looked (that is `work.look`, which this does not call). `tasks` takes `words` (all must
//! appear in the title, the brief or the report's first line), `since` and `ended`, read from `task.list`, the
//! command's own filter, where the plain part reads the newest open ones: a filtered read is any task, ended or
//! not, newest first. `projects` takes `all` (closed ones too) and `id` (one project: its objective, what is
//! under it, the tasks involved), `routines` takes `routine` (one routine's last `runs`, each with its cost). A
//! routine's line gives what it has spent this month. Every one of them is read by the daemon's own view of it
//! (`Core::task_list`, `work_digest_for`, `project_detail`, `routine_runs`), and every word of another
//! conversation's in them is marked and judged as the rest (`reader.rs`).
//!
//! **A filter names its part.** A call that gives a filter and does not name its part is not refused: the part
//! is added to the ones named, and a call that names none gets the filters' parts alone (`since` alone is the
//! digest's, and with `scope: here` the tasks': the digest is not tied to one conversation, and would answer
//! only that). A blank string, `all: false` and `runs` with no `routine` ask for nothing, and are read as left
//! out: a model fills the fields a schema offers.
//!
//! **The wall is the same for these, cost included.** A cost the new lines carry (a routine's month and a run's
//! spend) is read behind the wall below, as a task's spend always was. The owner's 2026-12-08 ruling that spend
//! reports are readable in every place (D5) is carried by the spend report of the ledger lane, which is its own
//! read; this tool's wall is the whole tool's and is not moved by it.
//!
//! **Another conversation's words** are marked as such in the answer, and held back from a turn whose
//! model the labels could keep off when that conversation holds data marked anything but open
//! (`reader.rs`); the answer is then judged as every tool's result is.
//!
//! **The wall is unchanged** (`look::refusal`): the owner's own turn in a private place, nobody else.
//!
//! **Bounded**, and it says what it left out: per list at most 10 to 15 lines for this conversation
//! and 15 for the rest (see the constants), a message of at most 600 characters (20 at most), a part
//! of at most 8,000 characters, and 24,000 in all (a deferred tool: the result is paid only when it is
//! called). **Never** an answer: it lists what waits, and the owner answers it. Every cut, of a line, a part
//! or the answer, stops at a known value's edge (the call's `Cuts`), so the answer holds each value the
//! scrubber knows whole or not at all. When the snapshot is settled (no value still loading) and neither a
//! text nor its one-line form holds a known value, the cut falls where it fell before, byte for byte. While a
//! value is still loading every cut falls at a blank, or leaves the ellipsis alone when there is none before
//! it, in text that holds no known value too, as every cut of a snapshot then does.

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::next::NextAsk;

use crate::history_tool::written::Written;
use crate::scrub::Cuts;
use crate::Core;

mod digest;
mod find;
mod history;
mod horizon;
mod owed;
mod planned;
mod project;
mod reader;
mod running;
mod runs;
mod tasks;

/// The parts of the look, in the order they are given.
const PARTS: [&str; 7] = [
    "running",
    "tasks",
    "needs_you",
    "projects",
    "routines",
    "coming",
    "history",
];
/// A part given only when it is asked for: the digest reads the ledger for an old window; `next` and `late` are his own tasks
/// again, those that can be begun now and those whose day is over.
const OPT_IN: [&str; 3] = ["next", "late", "digest"];
/// The parts that are not tied to one conversation: `scope: here` leaves them out.
const WHOLE_ONLY: [&str; 5] = ["projects", "routines", "digest", "next", "late"];
/// The most tasks a filtered read lists, the most lines of a digest, and the most records of one project, and its
/// involved tasks, listed.
const FOUND_MAX: usize = 15;
const DIGEST_MAX: usize = 30;
const PROJECT_ITEMS_MAX: usize = 20;
const PROJECT_TASKS_MAX: usize = 10;
/// The runs of one routine listed: the default and the most.
const RUNS: u32 = 5;
const RUNS_MAX: u32 = 20;
/// The longest `words`, `id` and `routine` a call may give, in characters.
const ASK_CHARS: usize = 200;
/// The window a digest reads when it is given no `since`, as `theseus digest` does: 24 hours.
const DIGEST_DEFAULT: &str = "1d";
/// How many messages `history` gives when it is not told, and the most it may.
const MESSAGES: usize = 6;
const MESSAGES_MAX: usize = 20;
/// The most tasks listed, from this conversation and from the rest, and the most the read takes from the
/// task view for the whole (the newest open ones; the rest are counted, not read).
const TASKS_HERE_MAX: usize = 10;
const TASKS_ELSEWHERE_MAX: usize = 15;
const TASKS_READ_MAX: usize = 60;
/// The most conversations running, and cards, listed.
const RUNNING_MAX: usize = 12;
const CARDS_MAX: usize = 10;
/// The most questions listed, from this place and from the rest.
const WAITING_HERE_MAX: usize = 10;
const WAITING_ELSEWHERE_MAX: usize = 15;
/// The most of the owner's own tasks listed.
const PLANNED_MAX: usize = 40;
/// The most projects, routines, and reminders and check-ins listed.
const PROJECTS_MAX: usize = 12;
const ROUTINES_MAX: usize = 12;
const COMING_MAX: usize = 12;
/// The most characters of one message, of one part, and of the whole answer.
const LINE_CHARS: usize = 600;
const TOTAL_CHARS: usize = 8_000;
const ANSWER_CHARS: usize = 24_000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    what: Option<Vec<String>>,
    #[serde(default)]
    messages: Option<u32>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    words: Option<String>,
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    ended: Option<bool>,
    #[serde(default)]
    all: Option<bool>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    routine: Option<String>,
    #[serde(default)]
    runs: Option<u32>,
}

/// What was asked: the parts, in order, how many messages, and whether it is this conversation's alone; and the
/// filters of the parts that take them (each one's part is among them).
pub(super) struct Ask {
    parts: Vec<&'static str>,
    messages: usize,
    here: bool,
    /// `tasks`: words that must all appear, whether it has ended.
    words: Option<String>,
    ended: Option<bool>,
    /// `tasks` and `digest`: since when, as asked and read.
    since: Option<String>,
    /// `projects`: closed ones too, or one project.
    all: bool,
    project: Option<String>,
    /// `routines`: one routine's runs, and how many.
    routine: Option<String>,
    runs: usize,
}

impl Ask {
    /// The filters that make `tasks` a search rather than the newest open ones.
    fn finds(&self) -> bool {
        self.words.is_some() || self.ended.is_some() || self.since.is_some()
    }
}

impl Ask {
    pub(super) fn summary(&self) -> String {
        let scope = if self.here {
            "this conversation"
        } else {
            "all"
        };
        format!("{} ({scope})", self.parts.join(", "))
    }
}

pub(super) fn ask_of(input: &Value) -> Result<Ask, String> {
    let i: Input = serde_json::from_value(input.clone()).map_err(|e| format!("bad input: {e}"))?;
    let mut parts = Vec::new();
    for w in i.what.iter().flatten() {
        let part = PARTS
            .iter()
            .chain(OPT_IN.iter())
            .copied()
            .find(|p| *p == w.trim())
            .ok_or_else(|| {
                format!(
                    "`{w}` is not a part of the look: choose from {}",
                    PARTS
                        .iter()
                        .chain(OPT_IN.iter())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    let here = match i.scope.as_deref().map(str::trim) {
        None | Some("all") => false,
        Some("here") => true,
        Some(other) => {
            return Err(format!(
                "`{other}` is not a scope: choose `all` (the default) or `here`"
            ))
        }
    };
    let messages = (i.messages.unwrap_or(MESSAGES as u32) as usize).clamp(1, MESSAGES_MAX);
    let text = |name: &str, v: Option<String>| -> Result<Option<String>, String> {
        match v.map(|t| t.trim().to_string()) {
            None => Ok(None),
            Some(t) if t.is_empty() => Ok(None),
            Some(t) if t.chars().count() > ASK_CHARS => {
                Err(format!("`{name}` is longer than {ASK_CHARS} characters"))
            }
            Some(t) => Ok(Some(t)),
        }
    };
    let (words, project, routine) = (
        text("words", i.words)?,
        text("id", i.id)?,
        text("routine", i.routine)?,
    );
    let since = text("since", i.since)?;
    if let Some(t) = &since {
        crate::look::since_ms(t, theseus_protocol::now_unix_ms())?;
    }
    let all = i.all.unwrap_or(false);
    // A filter names its part. `since` is the last: the tasks' search takes it when something else asks for
    // `tasks`, and on its own it is the digest's, or this conversation's tasks' when the scope is `here`, which
    // leaves the digest out. `ended: false` is what `tasks` lists anyway, and asks for no part.
    let since_of: &[&'static str] = match here {
        true => &["digest", "tasks"],
        false => &["tasks", "digest"],
    };
    let filters: [(bool, &[&'static str]); 4] = [
        (words.is_some() || i.ended == Some(true), &["tasks"]),
        (all || project.is_some(), &["projects"]),
        (routine.is_some(), &["routines"]),
        (since.is_some(), since_of),
    ];
    for (given, of) in filters {
        if given && !of.iter().any(|p| parts.contains(p)) {
            parts.extend(of.last());
        }
    }
    match parts.is_empty() {
        true => parts.extend(PARTS),
        false => {
            let order = |p: &&str| PARTS.iter().position(|x| x == p).unwrap_or(PARTS.len());
            parts.sort_by_key(order);
        }
    }
    Ok(Ask {
        parts,
        messages,
        here,
        words,
        ended: i.ended,
        since,
        all,
        project,
        routine,
        runs: i.runs.unwrap_or(RUNS).clamp(1, RUNS_MAX) as usize,
    })
}

pub(super) fn schema() -> Value {
    let parts: Vec<&str> = PARTS.iter().chain(OPT_IN.iter()).copied().collect();
    json!({
        "type": "object",
        "properties": {
            "what": {
                "type": "array",
                "description": "Parts; omit for all but next (what can be begun now), late and digest.",
                "items": {"type": "string", "enum": parts}
            },
            "scope": {"enum": ["all", "here"]},
            "messages": {
                "type": "integer", "minimum": 1, "maximum": MESSAGES_MAX
            },
            "words": {"type": "string"},
            "since": {"type": "string"},
            "ended": {"type": "boolean"},
            "all": {"type": "boolean"},
            "id": {"type": "string"},
            "routine": {"type": "string"},
            "runs": {"type": "integer", "minimum": 1, "maximum": RUNS_MAX}
        },
        "additionalProperties": false
    })
}

/// The tasks part's search as a call in `session` with `ask` would answer it.
#[cfg(test)]
pub(crate) async fn found(core: &std::sync::Arc<Core>, session: &str, ask: &Value) -> String {
    let (ask, cuts) = (ask_of(ask).unwrap(), Cuts::none());
    let r = reader::Reader::new(core, session, &cuts);
    find::found(core, &r, &ask, &Default::default()).await
}

/// The words for each part asked for: Theseus's whole work, this conversation's first, and its own
/// messages (`session`'s); and the messages the history part shows (what the result copies, `copies`): those
/// some of whose words its own cuts leave in the answer ([`assembled`]). Every cut stops at the edge of a value
/// `cuts` knows. The words are written with their parts: the history part's messages are quotes.
pub(super) async fn words(
    core: &std::sync::Arc<Core>,
    who: &Caller<'_>,
    ask: &Ask,
    cuts: &Cuts,
) -> Result<(Written, Vec<String>), String> {
    let session = who.session;
    let r = reader::Reader::new(core, session, cuts);
    let mut parts = Vec::new();
    for p in &ask.parts {
        let part = match (*p, ask.here) {
            (part, true) if WHOLE_ONLY.contains(&part) => format!(
                "{}: not tied to one conversation; ask for scope `all` to see them.\n",
                part[..1].to_uppercase() + &part[1..]
            ),
            ("running", _) => running::running(core, &r, ask.here).await,
            ("tasks", here) => {
                // His own first; they are tied to no conversation.
                let (his, told) = match here {
                    true => Default::default(),
                    false => planned::planned(&r, ask, false),
                };
                let runs = match ask.finds() {
                    true => find::found(core, &r, ask, &told).await,
                    false => tasks::tasks(&r, here),
                };
                match his.is_empty() {
                    true => runs,
                    false => format!("{his}\n{runs}"),
                }
            }
            ("needs_you", _) => tasks::needs_you(&r, ask.here),
            ("next", _) => planned::answered(&r, NextAsk::Next),
            ("late", _) => planned::answered(&r, NextAsk::Late),
            ("projects", _) => project::projects(core, &r, ask).await,
            ("routines", _) => runs::routines(core, &r, ask).await,
            ("coming", _) => horizon::coming(&r, ask.here),
            ("digest", _) => digest::digest(core, &r, ask).await,
            _ => {
                let (words, spans) = history::history(core, session, ask.messages, cuts);
                parts.push((words, spans));
                continue;
            }
        };
        parts.push((code(&part), Vec::new()));
    }
    // Another conversation's marked words, given to this one: it takes their flags on, before the result
    // is written. With content judging switched off (`[content_based_security] session_flags = false`)
    // no source raises a label, so none is taken.
    let at = theseus_protocol::now_unix_ms();
    let flags = r.taken();
    if !flags.is_empty() && !core.runner.judge.content_is_off() {
        let labels = flags
            .iter()
            .copied()
            .map(|f| {
                (
                    crate::content::deterministic::from_look(f, who.turn, at),
                    at,
                )
            })
            .collect();
        core.runner.judge.land_deterministic(session, labels);
        // A label that was not written is no label: words given without their flags are the gap this
        // closes, so the look fails and gives none.
        let now = crate::content_wait::flags_of(&core.store, session);
        if flags
            .iter()
            .any(|f| !now.as_ref().is_some_and(|n| n.has(*f)))
        {
            return Err(
                "look.work could not take on the flags of the conversations whose marked \
                words it would give, so it gave none: try again"
                    .into(),
            );
        }
    }
    let (said, shown) = assembled(parts, cuts);
    Ok((said, shown.into_iter().map(|(id, _, _)| id).collect()))
}

/// The code's own words `s`, written.
fn code(s: &str) -> Written {
    let mut w = Written::default();
    w.code(s);
    w
}

/// A message a part shows: its node id, and where its words are, in characters, `from` to `to`.
pub(super) type Shown = (String, usize, usize);

/// [`assembled`] of parts that are text alone.
#[cfg(test)]
fn assemble(parts: Vec<(String, Vec<Shown>)>, cuts: &Cuts) -> (String, Vec<Shown>) {
    let parts = parts.into_iter().map(|(p, s)| (code(&p), s)).collect();
    let (out, shown) = assembled(parts, cuts);
    (out.text().to_string(), shown)
}

/// The answer from its parts, in order: each cut to [`TOTAL_CHARS`], then the whole to [`ANSWER_CHARS`], each
/// cut at a known value's edge (`cuts`), written with its parts; and the messages some of whose words both cuts
/// leave in it, each with where those words are in the answer, up to where each cut really fell (D6 round 6). A
/// message a cut leaves out is no copy.
fn assembled(parts: Vec<(Written, Vec<Shown>)>, cuts: &Cuts) -> (Written, Vec<Shown>) {
    let mut out = Written::default();
    let mut shown = Vec::new();
    for (part, spans) in parts {
        let at = out.text().chars().count();
        let (part, kept) = cut_kept(part, TOTAL_CHARS, cuts);
        shown.extend(within(spans, kept).map(|(id, from, to)| (id, at + from, at + to)));
        out.append(part);
        out.code("\n");
    }
    let (out, kept) = cut_kept(out, ANSWER_CHARS, cuts);
    let shown = within(shown, kept).collect();
    (out, shown)
}

/// The spans that begin within the first `kept` characters, each ended there at the latest: what a cut that keeps
/// those characters leaves of them.
fn within(spans: Vec<Shown>, kept: usize) -> impl Iterator<Item = Shown> {
    (spans.into_iter())
        .filter(move |(_, from, _)| *from < kept)
        .map(move |(id, from, to)| (id, from, to.min(kept)))
}

/// Who asks: the conversation and the turn.
pub(super) struct Caller<'a> {
    pub session: &'a str,
    pub turn: &'a str,
}

/// `s` as one line of at most `max` characters: control characters and line breaks gone. The cut never falls
/// inside a known value (`cuts`), and a value the rewrite would change is cut away before the rewrite.
fn clip(s: &str, max: usize, cuts: &Cuts) -> String {
    clip_kept(s, max, cuts).0
}

/// [`clip`], and the bytes of `s` it kept: the line is [`clip1`] of them, then `…` when anything of `s` but
/// blanks is left out after them. They hold each known value whole or none of it.
fn clip_kept(s: &str, max: usize, cuts: &Cuts) -> (String, std::ops::Range<usize>) {
    let kept = cuts.unchanged(s, |c| c.is_control() || c.is_whitespace());
    let short = kept < s.len();
    let head = &s[..kept];
    let one = clip1(head);
    let one = one.trim();
    // plain cut: a budget only; `cuts.before` below sets where the line ends
    match one.char_indices().nth(max) {
        Some((at, _)) => {
            let p = cuts.before(one, at);
            (
                format!("{}…", &one[..p]),
                crate::view::text::kept::source(head, p, |c| c),
            )
        }
        None => {
            let range = crate::view::text::kept::source(head, one.len(), |c| c);
            match short {
                true => (format!("{one}…"), range),
                false => (one.to_string(), range),
            }
        }
    }
}

/// The form Clip1: `s` with each run of blanks (control characters and whitespace) one space, nothing
/// trimmed; every other character as it is. [`clip`]'s line is it, trimmed, then cut.
/// Frozen once a stored reference names it: a change adds a new numbered form, never edits this one.
pub(crate) fn clip1(s: &str) -> String {
    crate::view::text::kept::one_line(s, |c| c)
}

/// `text` cut to `max` characters, with what was left out said.
#[cfg(test)]
fn cut(text: String, max: usize, cuts: &Cuts) -> String {
    cut_kept(code(&text), max, cuts).0.text().to_string()
}

/// [`cut`] of a written text, and how many characters of its text it kept: the cut stops at a known value's edge
/// (`cuts`); a quote it falls in keeps the head of its words there (`Written::head`).
fn cut_kept(text: Written, max: usize, cuts: &Cuts) -> (Written, usize) {
    let (head, cut) = cuts.head(text.text(), max);
    let (bytes, kept) = (head.len(), head.chars().count());
    match cut {
        false => (text, kept),
        true => {
            let mut out = text.head(bytes, cuts);
            out.code(&format!(
                "…\n[cut at {max} characters; ask for fewer messages or one part]\n"
            ));
            (out, kept)
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cut;
#[cfg(test)]
mod tests_filters;
#[cfg(test)]
mod tests_infer;
#[cfg(test)]
mod tests_parts;

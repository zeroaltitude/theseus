//! The Program Status Protocol's wire form (issue 78, line 3): one report as the
//! bytes a terminal reads.
//!
//! A report is `ESC ] 7501 ; key=value:key=value BEL`. The keys, in the order
//! this module writes them:
//!
//! - `state`: `idle`, `working`, `done`, `blocked`, `error` or `clear`. Always.
//! - `id`: path segments of `[A-Za-z0-9_.+-]{1,32}` joined by `/`. Absent for the
//!   root record, which is the conversation.
//! - `kind`: `permission` or `question`, with `blocked` alone.
//! - `progress`: 0 to 100, with `working` or `blocked` alone.
//! - `app`: `theseus`, on every report.
//! - `title` and `msg`: standard base64 of one line of UTF-8 with no control
//!   character, a title at most [`MAX_TITLE`] bytes decoded and a message at most
//!   [`MAX_MSG`].
//!
//! Every report replaces its record whole, and `clear` removes a record and what
//! is under it. The whole sequence stays under [`MAX_SEQUENCE`] bytes: a longest
//! report is about 3,100, and a test holds it.
//!
//! What can go wrong is kept out by construction. A [`Report`] is built only
//! through its methods: text is cleaned and cut to its limit as it goes in, a
//! progress is clamped, and [`Report::encode`] leaves out a key its state does not
//! take (a `kind` on anything but `blocked`, a `progress` on anything but
//! `working` or `blocked`, a title or a message on a `clear`).

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

/// The program's name, on every report.
pub const APP: &str = "theseus";
/// The whole sequence, from its introducer to its terminator, in bytes.
pub const MAX_SEQUENCE: usize = 4096;
/// The records a terminal holds for one program, the root's among them.
pub const MAX_RECORDS: usize = 256;
/// A message, decoded, in bytes.
pub const MAX_MSG: usize = 2048;
/// A title, decoded, in bytes.
pub const MAX_TITLE: usize = 192;
/// One path segment of an id, in characters.
const MAX_SEGMENT: usize = 32;

/// `ESC ] 7501 ;`, and the BEL that ends a report (the repository's other
/// sequences, `status --tab` and the notices, end the same way).
const OPEN: &str = "\x1b]7501;";
const CLOSE: &str = "\x07";

/// What a record says its program is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
    Clear,
}

impl State {
    /// The word on the wire.
    pub const fn word(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Working => "working",
            State::Done => "done",
            State::Blocked => "blocked",
            State::Error => "error",
            State::Clear => "clear",
        }
    }

    /// `progress` rides on these two states alone.
    const fn takes_progress(self) -> bool {
        matches!(self, State::Working | State::Blocked)
    }
}

/// Why a `blocked` record waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An approval: a call, a spend limit, a change to Theseus's own settings.
    Permission,
    /// A question the owner answers.
    Question,
}

impl Kind {
    /// The word on the wire.
    pub const fn word(self) -> &'static str {
        match self {
            Kind::Permission => "permission",
            Kind::Question => "question",
        }
    }
}

/// A child record's path: `jobs/<id>` or `tasks/<id>`. The root record has none.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Id(String);

impl Id {
    /// A running job's record.
    pub fn job(raw: &str) -> Option<Self> {
        Self::under("jobs", raw)
    }

    /// A running task's record.
    pub fn task(raw: &str) -> Option<Self> {
        Self::under("tasks", raw)
    }

    fn under(dir: &str, raw: &str) -> Option<Self> {
        segment(raw).map(|s| Self(format!("{dir}/{s}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A daemon id as one path segment. The prefix (`act_`, `exe_`) is dropped, since
/// the path already says what it is, a character the protocol does not allow
/// becomes `_`, and a segment longer than 32 keeps its last 32 characters (an
/// id's end is the part that differs). None for an id with nothing left.
fn segment(raw: &str) -> Option<String> {
    let bare = match raw.split_once('_') {
        Some((p, rest)) if p.len() == 3 && p.bytes().all(|b| b.is_ascii_lowercase()) => rest,
        _ => raw,
    };
    let ascii: String = bare
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Every character is ASCII now, so a byte offset is a character boundary.
    let seg = ascii.get(ascii.len().saturating_sub(MAX_SEGMENT)..)?;
    (!seg.is_empty()).then(|| seg.to_string())
}

/// One report: a record of the program, replaced whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    id: Option<Id>,
    state: State,
    kind: Option<Kind>,
    progress: Option<u8>,
    title: Option<String>,
    msg: Option<String>,
}

impl Report {
    /// The root record: the conversation.
    pub fn root(state: State) -> Self {
        Self {
            id: None,
            state,
            kind: None,
            progress: None,
            title: None,
            msg: None,
        }
    }

    /// A child record.
    pub fn child(id: Id, state: State) -> Self {
        Self {
            id: Some(id),
            ..Self::root(state)
        }
    }

    /// Why a `blocked` record waits. Any other state leaves it out.
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = Some(kind);
        self
    }

    /// A percentage, clamped to 100. Left out of every state but `working` and
    /// `blocked`.
    pub fn progress(mut self, percent: u32) -> Self {
        self.progress = Some(u8::try_from(percent.min(100)).unwrap_or(100));
        self
    }

    /// A title, cleaned to one line and cut to [`MAX_TITLE`] bytes. Nothing is set
    /// for a text with nothing left.
    pub fn title(mut self, text: &str) -> Self {
        self.title = one_line(text, MAX_TITLE);
        self
    }

    /// A message, cleaned to one line and cut to [`MAX_MSG`] bytes. Nothing is set
    /// for a text with nothing left.
    pub fn msg(mut self, text: &str) -> Self {
        self.msg = one_line(text, MAX_MSG);
        self
    }

    pub fn id(&self) -> Option<&Id> {
        self.id.as_ref()
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// The sequence, `ESC ] 7501 ; … BEL`.
    pub fn encode(&self) -> String {
        let mut keys = vec![format!("state={}", self.state.word())];
        if let Some(id) = &self.id {
            keys.push(format!("id={}", id.0));
        }
        if let (State::Blocked, Some(kind)) = (self.state, self.kind) {
            keys.push(format!("kind={}", kind.word()));
        }
        if let (true, Some(p)) = (self.state.takes_progress(), self.progress) {
            keys.push(format!("progress={p}"));
        }
        keys.push(format!("app={APP}"));
        if self.state != State::Clear {
            for (key, text) in [("title", &self.title), ("msg", &self.msg)] {
                if let Some(t) = text {
                    keys.push(format!("{key}={}", STANDARD.encode(t)));
                }
            }
        }
        let seq = format!("{OPEN}{}{CLOSE}", keys.join(":"));
        debug_assert!(seq.len() <= MAX_SEQUENCE, "a report is under 4,096 bytes");
        seq
    }

    /// The bytes to write to the terminal: the sequence, and inside tmux
    /// (`tmux`) wrapped in its passthrough with each escape doubled, as
    /// `status --tab` does. tmux drops the wrapper unless the owner turned
    /// passthrough on; nothing else reads it.
    pub fn bytes(&self, tmux: bool) -> Vec<u8> {
        let seq = self.encode();
        if tmux {
            format!("\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b")).into_bytes()
        } else {
            seq.into_bytes()
        }
    }
}

/// `text` as one line of at most `max` bytes, or None when nothing is left.
/// Whitespace and control characters, a newline among them, become one space,
/// and the characters that reorder what is drawn around them (the bidirectional
/// controls) are dropped, since a tab's label is drawn among other labels. A cut
/// is marked with `…`, which counts in the `max`.
pub(super) fn one_line(text: &str, max: usize) -> Option<String> {
    let mut out = String::new();
    let mut gap = false;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            gap = true;
        } else if !is_bidi(c) {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    if out.len() > max {
        let mut end = max.saturating_sub('…'.len_utf8());
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.truncate(out.trim_end().len());
        out.push('…');
    }
    (!out.is_empty()).then_some(out)
}

/// The bidirectional marks, embeddings, overrides and isolates.
fn is_bidi(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

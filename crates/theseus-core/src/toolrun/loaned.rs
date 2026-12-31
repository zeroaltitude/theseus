//! The output of a job that was lent a key (issue 64), read clean: whatever reads the file its
//! wrapper writes, for a result, a batch's step, a running job's tail or a kept copy, reads it
//! through [`Loaned`]. The file itself is the wrapper's, 0600 in the private spool, and goes once the
//! result is written.
//!
//! - A job lent nothing is read as it always was.
//! - A job lent a key has each reading of it replaced (`scrub::lent`). A window of its file begins
//!   earlier than asked by the longest reading of the key, and that much is dropped once it is
//!   clean, so the end of a key does not stand at its start. What a running job shows ends at a whole
//!   line, and before a key it has only begun to print.
//! - A job lent a key that this process does not hold (a restart, and the vault does not give it
//!   again, or gives another) shows none of its output: only that there is some.

use std::io::{Read, Seek};
use std::path::Path;

use theseus_protocol::PolicyNotified;
use theseus_tools::Tool;

use super::job::{read_tail, Tail};
use super::peek::{self, Newest, Peek};
use super::{Gated, ToolRuntime, TurnCtx};
use crate::config_change::vault_use::{loan, once};
use crate::provider::ToolUse;
use crate::scrub::lent::Lent;
use crate::scrub::MIN_VALUE;
use crate::store::Store;

/// What stands for the output of a job whose key this process does not hold.
pub(crate) const LOST: &str = "[its output is not shown: it was given a key from the vault for this \
     run, and Theseus has restarted since and cannot read that key again to mask it. Run it again to \
     see its output]";

/// What a job was lent, as its output is read by.
pub(crate) enum Loaned {
    Nothing,
    Known(Lent),
    Lost,
}

impl Loaned {
    /// `text` clean of the key; all of it, when the key is not known.
    pub(super) fn clean(&self, text: String) -> String {
        match self {
            Self::Nothing => text,
            Self::Known(l) => l.clean(&text),
            Self::Lost => LOST.into(),
        }
    }

    /// The strings of a job's own record, clean; none of them, when the key is not known.
    pub(super) fn clean_value(&self, v: &mut serde_json::Value) {
        if let Self::Known(l) = self {
            l.clean_value(v);
        }
    }

    /// Whether the job was lent a key.
    pub(crate) fn any(&self) -> bool {
        !matches!(self, Self::Nothing)
    }

    /// The last `window` bytes of an ended job's output.
    pub(super) fn ended(&self, path: Option<&str>, window: u64) -> Tail {
        let Some(path) = path else {
            return Tail::default();
        };
        std::fs::File::open(path)
            .and_then(|mut f| self.read(&mut f, window, false))
            .unwrap_or_default()
    }

    /// The last `window` bytes of `r`; of a job that `runs`, what may be shown before it ends.
    fn read<R: Read + Seek>(&self, r: &mut R, window: u64, runs: bool) -> std::io::Result<Tail> {
        let lent = match self {
            Self::Nothing => return read_tail(r, window),
            Self::Lost => {
                let total = r.seek(std::io::SeekFrom::End(0))?;
                let text = match total {
                    0 => String::new(),
                    _ => format!("{LOST}\n"),
                };
                return Ok(Tail {
                    text,
                    total,
                    unread: 0,
                });
            }
            Self::Known(lent) => lent,
        };
        let reach = lent.reach();
        let raw = read_tail(r, window.saturating_add(reach as u64))?;
        let mut text = clean_end(lent, &raw.text, runs);
        let mut unread = 0;
        if raw.unread > 0 {
            // Where the window begins may be inside a key: its end stands in the first `reach` bytes.
            text = after(&text, reach).to_string();
            unread = raw.total.saturating_sub(window);
        }
        Ok(Tail {
            text,
            total: raw.total,
            unread,
        })
    }

    /// `peek::peek`, of a job that runs or ended.
    pub(crate) fn peek(&self, path: &Path, lines: u64, output_max_bytes: u64) -> Peek {
        std::fs::File::open(path)
            .and_then(|mut f| {
                let tail = self.read(&mut f, peek::TAIL_BYTES, true)?;
                peek::shown(tail, f, lines, output_max_bytes)
            })
            .unwrap_or_default()
    }

    /// The size of the output at `path` and its last `lines` lines (theseus-e1hu4).
    pub(crate) fn newest(&self, path: &Path, lines: u64) -> Option<Newest> {
        let mut f = std::fs::File::open(path).ok()?;
        let tail = self.read(&mut f, peek::TAIL_BYTES, true).ok()?;
        Some(peek::newest_of(tail, lines))
    }

    /// The last line the job has ended (theseus-e1hu4).
    pub(crate) fn last_line(&self, path: &Path) -> Option<String> {
        let mut f = std::fs::File::open(path).ok()?;
        let tail = self.read(&mut f, peek::LAST_LINE_BYTES, true).ok()?;
        peek::last_line_of(&tail)
    }
}

/// `text`, the end of a job's output, clean. Of a job that runs: its whole lines, up to a key it has
/// begun to print. Of one that ended, a key it had begun to print and never finished is masked where
/// enough of it stands to be one.
fn clean_end(lent: &Lent, text: &str, runs: bool) -> String {
    if runs {
        let whole = text.rfind('\n').map_or("", |i| &text[..=i]);
        let at = lent.unended(whole, 1).map_or(whole.len(), |(i, _)| i);
        return lent.clean(&whole[..at]);
    }
    match lent.unended(text, MIN_VALUE) {
        Some((i, name)) => format!("{}[redacted:{name}]", lent.clean(&text[..i])),
        None => lent.clean(text),
    }
}

/// `text` from its byte `at` on, or the character after it.
fn after(text: &str, at: usize) -> &str {
    let mut at = at.min(text.len());
    // plain cut: the text is clean; only a stand-in may be cut here
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

impl ToolRuntime {
    /// The notice of a call at a notify posture ([`Self::notified`]), and the row it is, with no value
    /// the vault lent to one run in it (issue 64): each string of the input masked as the model wrote
    /// it, and the summary said again from that, since the tool joins and shortens the words it
    /// quotes. The call runs with its input as it came.
    pub(super) fn notified_unlent(
        &self,
        tc: &TurnCtx<'_>,
        call: &ToolUse,
        tool: &dyn Tool,
        correlation_id: &str,
        g: &Gated,
    ) -> Option<PolicyNotified> {
        let mut told = Self::notified(tc, call, tool.name(), correlation_id, g)?;
        once::unread(tool.name(), &mut told.input);
        let lent = self.broker.lent();
        if let Some(lent) = &lent {
            lent.clean_value(&mut told.input);
        }
        if told.input != call.input {
            let again = tool.plan(&told.input, &self.ctx_in(tc));
            told.summary = again.map_or_else(
                |_| format!("{} (its words hold a key lent to one run)", tool.name()),
                |p| p.summary,
            );
        }
        if let Some(lent) = &lent {
            told.summary = lent.clean(&told.summary);
            told.notice.rule = lent.clean(&told.notice.rule);
        }
        Some(told)
    }

    /// What the job `correlation_id` was lent.
    pub(crate) fn loaned(&self, store: &Store, correlation_id: &str) -> Loaned {
        match loan::of(&self.broker, store, correlation_id) {
            Ok(None) => Loaned::Nothing,
            Ok(Some(values)) => Loaned::Known(Lent::new(values)),
            Err(()) => Loaned::Lost,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    const KEY: &str = "INVENTED-'LAMP'-KEY-7";

    fn known() -> Loaned {
        Loaned::Known(Lent::new(vec![(KEY.into(), "K".into())]))
    }

    /// Wherever a window begins and wherever the file ends, no eight characters of the key in a row
    /// stand in what is read, of a job that runs or ended; and the lines after it are there.
    #[test]
    fn no_window_shows_a_piece_of_a_key() {
        let l = known();
        let pieces: Vec<&str> = (0..=KEY.len() - 8).map(|i| &KEY[i..i + 8]).collect();
        let filler = "a line of the harbour's log\n".repeat(40);
        let body = format!("{filler}token={KEY}\n+ T='INVENTED-'\\''LAMP'\\''-KEY-7'\nlast line\n");
        for end in filler.len()..=body.len() {
            for window in [8, 40, 200, 4000] {
                for runs in [true, false] {
                    let mut r = Cursor::new(&body.as_bytes()[..end]);
                    let t = l.read(&mut r, window, runs).unwrap();
                    assert_eq!(t.total, end as u64);
                    for p in &pieces {
                        assert!(!t.text.contains(p), "{end} {window} {runs}: {}", t.text);
                    }
                }
            }
        }
        let t = l.read(&mut Cursor::new(&body), 4000, true).unwrap();
        assert!(t
            .text
            .ends_with("token=[redacted:K]\n+ T='[redacted:K]'\nlast line\n"));
    }

    #[test]
    fn a_running_job_shows_whole_lines_and_nothing_of_a_key_it_has_begun() {
        let read = |s: &str| known().read(&mut Cursor::new(s), 4000, true).unwrap().text;
        assert_eq!(read("one\ntwo"), "one\n");
        assert_eq!(read("INVENTED-'LAMP'-KEY-7"), "");
        let two = Loaned::Known(Lent::new(vec![("ab\nINVENTED-SECOND".into(), "K".into())]));
        let read = |s: &str| two.read(&mut Cursor::new(s), 4000, true).unwrap().text;
        assert_eq!(read("k\nab\n"), "k\n");
        assert_eq!(read("k\nab\nINVENTED-SECOND\n"), "k\n[redacted:K]\n");
    }

    #[test]
    fn a_key_that_is_not_held_shows_no_output() {
        let mut r = Cursor::new(format!("token={KEY}\n"));
        let t = Loaned::Lost.read(&mut r, 4000, false).unwrap();
        assert_eq!(t.text, format!("{LOST}\n"));
        let t = Loaned::Lost
            .read(&mut Cursor::new(""), 4000, false)
            .unwrap();
        assert_eq!(t.text, "", "nothing printed is still nothing");
    }

    #[test]
    fn a_job_lent_nothing_is_read_as_it_is() {
        let body = format!("token={KEY}\nhalf");
        let t = Loaned::Nothing
            .read(&mut Cursor::new(&body), 4000, true)
            .unwrap();
        assert_eq!(t.text, body);
    }
}

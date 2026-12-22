//! `fs.grep`'s rows: what a search keeps of each line it shows, and how the line is shown.
//!
//! A line longer than a row holds is shown cut around its match, with `…` where text was left out ([`Row::of`]).
//!
//! **No row holds part of a value the runtime knows** (issue 151). A row puts a number before its line, so a value that
//! spans lines is never whole in the rows and the exit mask, which reads them, cannot find it (`rows.rs`, issue 77);
//! and a long line's cut can fall through a value. So when the call's cut knows values, a row's text is not what the
//! search held: the file is read again around the row, a margin before and after what it shows
//! ([`MARGIN_MIN`](crate::rows::MARGIN_MIN), or a value's reach), that text is masked whole, and the row is taken from
//! it. Rows near each other share a window ([`WINDOW`]). It is so for a file of any size, and there is no way around
//! it: a row whose text cannot be read again, or is not what the search found, is withheld and says so. What the margin
//! cannot hold is a value whose form in the text is longer than it, as for `fs.read`.

use std::fs::File;
use std::io::{Read, Seek as _, SeekFrom};
use std::path::Path;

use encoding_rs_io::{DecodeReaderBytes, DecodeReaderBytesBuilder};

use crate::cut::Cut;
use crate::fs::{open_regular, MAX_LINE_CHARS};
use crate::rows::MARGIN_MIN;

/// The bytes shown before a match that is not in its line's head.
const LEAD: usize = 400;
/// The most text one window masks; rows past it start another, which has margins of its own.
const WINDOW: u64 = 2 * 1024 * 1024;
/// What a row says in place of text that could not be masked.
const WITHHELD: &str = "[not shown: the file changed while it was searched]";

/// One line a search shows, or the part of a long one around its match.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    /// Its number in the file, from 1.
    pub n: u64,
    /// It matched; otherwise it is context.
    pub hit: bool,
    /// Its text as the search held it, and where that starts in the file's text and how many bytes it is there.
    text: String,
    at: u64,
    len: usize,
    /// The line has text before it, and after it.
    before: bool,
    after: bool,
}

/// Where a line lies: its number, where in the file's text `bytes` starts, and whether the line has more on either side
/// of them.
#[derive(Clone, Copy)]
pub(crate) struct Lies {
    pub n: u64,
    pub at: u64,
    pub more: (bool, bool),
}

impl Row {
    /// The row of `bytes`, matched at `m` (none for context): whole when it fits in a row; else from its start when the
    /// match is in its first half, or from a little before the match.
    pub fn of(lies: Lies, bytes: &[u8], m: Option<usize>) -> Self {
        let from = match m {
            Some(m) if lies.more.0 || m > MAX_LINE_CHARS / 2 => {
                let whole = !lies.more.0 && fits(bytes) == bytes.len();
                if whole {
                    0
                } else {
                    edge(bytes, m.saturating_sub(LEAD))
                }
            }
            _ => 0,
        };
        let len = fits(&bytes[from..]);
        Self {
            n: lies.n,
            hit: m.is_some(),
            text: String::from_utf8_lossy(&bytes[from..from + len]).into_owned(),
            at: lies.at + from as u64,
            len,
            before: lies.more.0 || from > 0,
            after: lies.more.1 || from + len < bytes.len(),
        }
    }

    fn end(&self) -> u64 {
        self.at + self.len as u64
    }
}

/// How many of `bytes` a row shows: `MAX_LINE_CHARS` characters at most, a byte that is no text one of them.
fn fits(bytes: &[u8]) -> usize {
    let (mut chars, mut len) = (0, 0);
    for c in bytes.utf8_chunks() {
        for ch in c.valid().chars() {
            if chars == MAX_LINE_CHARS {
                return len;
            }
            (chars, len) = (chars + 1, len + ch.len_utf8());
        }
        if !c.invalid().is_empty() {
            if chars == MAX_LINE_CHARS {
                return len;
            }
            (chars, len) = (chars + 1, len + c.invalid().len());
        }
    }
    len
}

/// The character's start at or before `i`.
fn edge(bytes: &[u8], mut i: usize) -> usize {
    while i > 0 && i < bytes.len() && bytes[i] & 0xC0 == 0x80 {
        i -= 1;
    }
    i
}

/// The rows of one file as the result prints them, `path:N:text` for a match and `path-N-text` for context, with a `--`
/// where lines lie between two of them.
pub(crate) fn printed(path: &Path, rows: &[Row], cut: &dyn Cut) -> Vec<String> {
    let texts = match cut.reach() {
        0 => rows.iter().map(|r| r.text.clone()).collect(),
        reach => masked(path, rows, cut, reach.max(MARGIN_MIN) as u64),
    };
    let shown = path.display().to_string();
    let mut out = Vec::with_capacity(rows.len());
    let mut last: Option<u64> = None;
    for (r, text) in rows.iter().zip(texts) {
        if last.is_some_and(|l| r.n > l + 1) {
            out.push("--".into());
        }
        last = Some(r.n);
        let mark = if r.hit { ':' } else { '-' };
        let (lead, trail) = (dots(r.before), dots(r.after));
        out.push(format!("{shown}{mark}{}{mark}{lead}{text}{trail}", r.n));
    }
    out
}

fn dots(more: bool) -> &'static str {
    if more {
        "…"
    } else {
        ""
    }
}

/// Each row's text out of the file's masked text.
fn masked(path: &Path, rows: &[Row], cut: &dyn Cut, margin: u64) -> Vec<String> {
    let mut out = Vec::with_capacity(rows.len());
    let mut text = Text::open(path);
    let mut left = rows;
    while let Some(first) = left.first() {
        // The rows that share a window, and its bounds: a margin on each side of what they show.
        let lo = first.at.saturating_sub(margin);
        let near = |r: &&Row| r.end() + margin - lo <= WINDOW;
        let n = left.iter().take_while(near).count().max(1);
        let (these, rest) = left.split_at(n);
        let hi = these.iter().map(Row::end).max().unwrap_or(lo) + margin;
        let window = text.as_mut().and_then(|t| t.range(lo, hi).ok());
        match window {
            Some(w) => out.extend(out_of(&w, lo, these, cut)),
            None => out.extend(these.iter().map(|_| WITHHELD.to_string())),
        }
        left = rest;
    }
    out
}

/// The texts of `rows` out of `window`, the file's bytes from `lo`, once it is masked.
fn out_of(window: &[u8], lo: u64, rows: &[Row], cut: &dyn Cut) -> Vec<String> {
    // The window as text, and where each row's ends are in it. A byte that is no text becomes three, so the text is
    // made in the pieces the rows' ends part it in.
    let mut ends: Vec<usize> = rows
        .iter()
        .flat_map(|r| [r.at, r.end()])
        .map(|p| usize::try_from(p - lo).unwrap_or(usize::MAX))
        .collect();
    let of_row = ends.clone();
    ends.sort_unstable();
    ends.dedup();
    let mut raw = String::with_capacity(window.len());
    let mut at = std::collections::HashMap::new();
    let mut from = 0;
    for e in ends {
        let to = e.min(window.len());
        raw.push_str(&String::from_utf8_lossy(&window[from..to]));
        at.insert(e, raw.len());
        from = to;
    }
    raw.push_str(&String::from_utf8_lossy(&window[from..]));

    let masked = cut.mask(&raw);
    let m = masked.text();
    // The mask keeps every line break, so a line is found by its place among them, whatever was replaced in it.
    let starts = |t: &str| -> Vec<usize> {
        std::iter::once(0)
            .chain(t.match_indices('\n').map(|(i, _)| i + 1))
            .collect()
    };
    let (raw_lines, lines) = (starts(&raw), starts(m));
    rows.iter()
        .zip(of_row.chunks(2))
        .map(|(r, ends)| {
            let (s, e) = (at[&ends[0]], at[&ends[1]]);
            // Not what the search found, or more lines than it: withheld, never guessed at.
            if raw.get(s..e) != Some(r.text.as_str()) || raw_lines.len() != lines.len() {
                return WITHHELD.to_string();
            }
            let line = raw_lines.partition_point(|l| *l <= s) - 1;
            let start = lines[line];
            let end = lines.get(line + 1).map_or(m.len(), |l| l - 1);
            let from = match r.before {
                false => start,
                true => masked.at(s).clamp(start, end),
            };
            let to = match r.after {
                false => m[from..end].trim_end_matches('\r').len() + from,
                true => masked.at(e).clamp(from, end),
            };
            // Stand-ins lengthen a line: cut again to a row, before one and never through it.
            let to = match m[from..to].char_indices().nth(MAX_LINE_CHARS) {
                Some((i, _)) => masked.back(from + i).max(from),
                None => to,
            };
            m[from..to].to_string()
        })
        .collect()
}

/// A file's text as a searcher reads it: a UTF-16 file decoded and a UTF-8 mark left out, by the first bytes alone.
pub(crate) fn decoded(file: File) -> DecodeReaderBytes<File, Vec<u8>> {
    DecodeReaderBytesBuilder::new()
        .utf8_passthru(true)
        .strip_bom(true)
        .bom_override(true)
        .bom_sniffing(true)
        .build(file)
}

/// A file read in ranges of its text.
struct Text {
    file: File,
    /// It begins with a mark, so its text is not its bytes: read from the start each time.
    marked: bool,
}

impl Text {
    fn open(path: &Path) -> Option<Self> {
        let (mut file, _) = open_regular(path, true).ok()?;
        let mut head = Vec::with_capacity(3);
        (&mut file).take(3).read_to_end(&mut head).ok()?;
        let marked = head.starts_with(&[0xFF, 0xFE])
            || head.starts_with(&[0xFE, 0xFF])
            || head.starts_with(&[0xEF, 0xBB, 0xBF]);
        Some(Self { file, marked })
    }

    /// The text's bytes from `lo` to `hi`, or to its end.
    fn range(&mut self, lo: u64, hi: u64) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        if self.marked {
            self.file.seek(SeekFrom::Start(0))?;
            let mut text = decoded(self.file.try_clone()?);
            std::io::copy(&mut (&mut text).take(lo), &mut std::io::sink())?;
            text.take(hi - lo).read_to_end(&mut out)?;
        } else {
            self.file.seek(SeekFrom::Start(lo))?;
            (&mut self.file).take(hi - lo).read_to_end(&mut out)?;
        }
        Ok(out)
    }
}

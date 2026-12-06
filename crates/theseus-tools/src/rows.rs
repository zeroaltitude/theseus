//! A numbered reader's rows (`    12\tline`): `fs.read`, its window of a file over the cap, and
//! `git.show`'s file at a revision. A row puts its number before each line, so a value the runtime
//! knows that spans lines is never whole in the rows, and the exit mask, which reads them, cannot find
//! it (the safe tools' review, B1; issue 77, line 5). So when the call's cut knows values
//! ([`Cut::reach`] is not 0), the text is masked before it is numbered ([`Cut::mask`]), which keeps
//! every line break (a stand-in on each line of a value), so the rows keep their numbers.
//!
//! A reader that holds the whole text (`fs.read` and `git.show`, 16 MiB at most) masks all of it
//! ([`whole`]): a value is found wherever and however it lies, an escape folded over any number of
//! lines included, as the exit mask would find it in the whole text. A long row is cut in the masked
//! text, before a stand-in rather than through it.
//!
//! The window of a file over the cap holds only part of it ([`rows`]): its lines, with a margin of the
//! text before and after them (a value's reach, at least [`MARGIN_MIN`]), so a value that touches a row
//! is whole in what is masked unless its form in the text is longer than the margin. A line longer
//! than a row shows is kept in part: its head, as far as a row can show and a margin beyond it, and
//! its tail, a margin long, with a NUL between them, which no form of a value holds; its row shows the
//! masked text only as far as its raw head reaches, carried past a replaced part that holds that point
//! ([`crate::Masked::at`]). Where the text stops short of a margin after the rows (the scan's bound),
//! the rows within it are not shown.
//!
//! With no value known the rows are as they were: a long line cut by the call's cut.

use std::borrow::Cow;

use crate::cut::Cut;
use crate::fs_read_cap::Room;

/// The most raw text a masked window keeps for its rows; past it the window ends early and says where
/// to read on. Rows are at most `FS_READ_MAX_CHARS` characters, which this covers many times over, and
/// a mask costs about 40 ms a MiB in a release build (`scrub_cost`).
pub(crate) const MASKED_BYTES: usize = 2 * 1024 * 1024;

/// The least margin a masked window reads around its rows: a value's form longer than its reach (an
/// escape of an escape, 36 bytes for a character) still fits in it when the value is short.
pub(crate) const MARGIN_MIN: usize = 64 * 1024;

/// What a row says after a line it cut.
const CUT_SAID: &str = "… [line truncated]";

/// One line of a window as its reader kept it.
pub(crate) struct Kept<'a> {
    /// Its number in the file, from 1.
    pub(crate) n: usize,
    /// Its raw text: all of it, or, when it is long, its head ([`head_cap`]).
    pub(crate) head: Cow<'a, str>,
    /// A long line's last bytes, a margin of them, when the head is not all of it.
    pub(crate) tail: Option<Cow<'a, str>>,
    /// What ended it: `"\n"`, `"\r\n"`, or nothing (the file's last line).
    pub(crate) end: &'static str,
    /// It has more characters than a row shows, or more than its reader kept: its row is cut.
    pub(crate) long: bool,
}

impl Kept<'_> {
    /// The bytes it puts in a masked window's text.
    pub(crate) fn bytes(&self) -> usize {
        self.head.len() + self.tail.as_ref().map_or(0, |t| t.len() + 1) + self.end.len()
    }

    /// What it puts in a masked window's text.
    pub(crate) fn text(&self) -> String {
        let mut s = String::with_capacity(self.bytes());
        s.push_str(&self.head);
        if let Some(t) = &self.tail {
            s.push('\0');
            s.push_str(t);
        }
        s.push_str(self.end);
        s
    }
}

/// The head a masked window keeps of a long line: what a row of `line_chars` characters can hold (four
/// bytes a character at most) and a margin beyond it. With no value known, what a row can hold.
pub(crate) fn head_cap(line_chars: usize, margin: usize) -> usize {
    line_chars * 4 + margin
}

/// The rows of a text held whole, its lines `from` (1-based) on, at most `limit`, as many as `room`
/// takes, each cut at `line_chars` characters with "… [line truncated]" after it; and the number of the
/// last line taken. When `cut` knows values the whole text is masked first, and a row is cut before a
/// stand-in, never through it.
pub(crate) fn whole(
    text: &str,
    from: usize,
    limit: usize,
    line_chars: usize,
    cut: &dyn Cut,
    room: &mut Room,
) -> (String, Option<usize>) {
    let mut out = String::new();
    let mut last = None;
    let mut take =
        |n: usize, l: &str, cut_here: bool| take_row(&mut out, &mut last, room, n, l, cut_here);
    if cut.reach() == 0 {
        for (i, line) in text.lines().enumerate().skip(from - 1).take(limit) {
            let (l, was) = cut.head(line, line_chars);
            if !take(i + 1, l, was) {
                break;
            }
        }
        return (out, last);
    }
    let masked = cut.mask(text);
    let m = masked.text();
    for (i, line) in m.lines().enumerate().skip(from - 1).take(limit) {
        let (l, was) = match line.char_indices().nth(line_chars) {
            None => (line, false),
            Some((at, _)) => {
                let start = line.as_ptr() as usize - m.as_ptr() as usize;
                let end = masked.back(start + at).max(start);
                (&line[..end - start], true)
            }
        };
        if !take(i + 1, l, was) {
            break;
        }
    }
    (out, last)
}

/// One row into `out`, `n` its number, `l` its line, "… [line truncated]" after it when `cut_here`:
/// whether `room` took it.
fn take_row(
    out: &mut String,
    last: &mut Option<usize>,
    room: &mut Room,
    n: usize,
    l: &str,
    cut_here: bool,
) -> bool {
    let row = if cut_here {
        format!("{n:>6}\t{l}{CUT_SAID}\n")
    } else {
        format!("{n:>6}\t{l}\n")
    };
    if !room.takes(&row) {
        return false;
    }
    out.push_str(&row);
    *last = Some(n);
    true
}

/// The rows of a window's `lines`, as many as `room` takes, each cut at `line_chars` characters with
/// "… [line truncated]" after it, and the number of the last line taken. With a `margin` (values
/// known) the rows are masked first, `pre` and `post` (the raw text right before the first line and
/// right after the last, a margin of each at most) read with them; with none, a long line is cut by
/// `cut`.
pub(crate) fn rows(
    pre: &str,
    lines: &[Kept<'_>],
    post: &str,
    margin: usize,
    cut: &dyn Cut,
    line_chars: usize,
    room: &mut Room,
) -> (String, Option<usize>) {
    let mut out = String::new();
    let mut last = None;
    let mut take =
        |n: usize, l: &str, cut_here: bool| take_row(&mut out, &mut last, room, n, l, cut_here);
    if margin == 0 {
        for k in lines {
            let (l, was) = cut.head(&k.head, line_chars);
            if !take(k.n, l, was || k.long) {
                break;
            }
        }
        return (out, last);
    }
    // The raw text the rows show, with what touches it, in one piece: where each line starts in it,
    // and how far its row reaches.
    let mut raw = String::with_capacity(
        pre.len() + post.len() + lines.iter().map(Kept::bytes).sum::<usize>(),
    );
    raw.push_str(pre);
    let mut at: Vec<usize> = Vec::with_capacity(lines.len());
    for k in lines {
        let s = raw.len();
        let shown = match k.long {
            true => k
                .head
                .char_indices()
                .nth(line_chars)
                .map_or(k.head.len(), |(i, _)| i),
            false => k.head.len(),
        };
        at.push(s + shown);
        raw.push_str(&k.text());
    }
    raw.push_str(post);
    let masked = cut.mask(&raw);
    let m = masked.text();
    // The mask keeps every line break, so the first line is the one after `pre`'s, and each line after
    // it is the next.
    let mut segments = m.split('\n');
    let mut seg_at = 0usize;
    for _ in 0..pre.matches('\n').count() {
        seg_at += segments.next().map_or(0, |s| s.len() + 1);
    }
    for (k, reach_end) in lines.iter().zip(at) {
        let Some(seg) = segments.next() else {
            break;
        };
        let start = seg_at;
        seg_at += seg.len() + 1;
        let seg = seg
            .strip_suffix('\r')
            .filter(|_| k.end == "\r\n")
            .unwrap_or(seg);
        // A long line's tail is never shown: the row ends at the NUL before it.
        let end = start + seg.find('\0').unwrap_or(seg.len());
        // A long line's row ends where its raw head does, a stand-in across that point whole; it is
        // not cut again, so a stand-in is never halved (a row may run past `line_chars` by the
        // stand-ins' length, as the exit mask's own stand-ins lengthen text).
        let shown = if k.long {
            &m[start..masked.at(reach_end).clamp(start, end)]
        } else {
            &m[start..end]
        };
        if !take(k.n, shown, k.long) {
            break;
        }
    }
    (out, last)
}

#[cfg(test)]
mod tests;

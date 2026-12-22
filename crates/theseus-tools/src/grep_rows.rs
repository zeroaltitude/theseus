//! `fs.grep`'s rows: what a search keeps of each line it shows, and how the line is shown.
//!
//! A line longer than a row holds is shown cut around its match, with `…` where text was left out. The cut never falls
//! inside a value the runtime knows (`crate::cut`): the text is masked first, and the cut falls beside a stand-in. A
//! row also splits a value that spans lines past the exit mask's sight, as `fs.read`'s rows would (`rows.rs`, issue 77),
//! so the rows of a file up to [`MASKED_BYTES`] are taken from the whole file's masked text; of a larger file, from the
//! row's own text, as the exit mask would read it.

use std::io::Read as _;
use std::path::Path;

use crate::cut::Cut;
use crate::fs::{open_regular, MAX_LINE_CHARS};
use crate::rows::MASKED_BYTES;

/// The characters shown before a match that does not fit in the line's head.
const LEAD: usize = 400;
/// The most a search masks whole, over all the files it shows rows of: about 0.6 s. Past it the rows' own text is
/// masked, as for a large file.
pub(crate) const MASKED_IN_ALL: usize = 8 * MASKED_BYTES;

/// One line a search shows.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    /// Its number in the file, from 1.
    pub n: u64,
    /// It matched; otherwise it is context.
    pub hit: bool,
    /// Its text, or, of a long line, the piece around the match.
    pub piece: String,
    /// Where the match starts in `piece`; 0 for context.
    pub at: usize,
    /// The line has text before the piece, and after it.
    pub before: bool,
    pub after: bool,
}

/// The bytes kept on each side of a long line's match: what a row can show (four bytes a character at most), and a
/// value's reach beyond it.
pub(crate) fn margin(reach: usize) -> usize {
    MAX_LINE_CHARS * 4 + reach.max(8 * 1024)
}

/// `line`'s bytes as a row, matched at `at`: whole when it is short, else the piece within `margin` of the match.
/// `before` and `after` say whether `line` is itself a piece.
pub(crate) fn row(
    n: u64,
    line: &[u8],
    at: Option<usize>,
    margin: usize,
    (before, after): (bool, bool),
) -> Row {
    // Not into a character: a continuation byte is walked back over.
    let edge = |mut i: usize| {
        while i > 0 && i < line.len() && line[i] & 0xC0 == 0x80 {
            i -= 1;
        }
        i
    };
    let m = edge(at.unwrap_or(0));
    let from = edge(m.saturating_sub(margin));
    let to = edge(line.len().min(m.saturating_add(margin))).max(m);
    let head = String::from_utf8_lossy(&line[from..m]);
    let tail = String::from_utf8_lossy(&line[m..to]);
    Row {
        n,
        hit: at.is_some(),
        at: head.len(),
        piece: format!("{head}{tail}"),
        before: before || from > 0,
        after: after || to < line.len(),
    }
}

/// The rows of one file as the result prints them, `path:N:text` for a match and `path-N-text` for context, with a `--`
/// where lines lie between two of them. `left` is how much more of the search's files may be masked whole.
pub(crate) fn printed(path: &Path, rows: &[Row], cut: &dyn Cut, left: &mut usize) -> Vec<String> {
    let whole = whole_text(path, cut, left);
    let masked = whole.as_ref().map(|t| cut.mask(t));
    let lines: Option<Vec<&str>> = masked.as_ref().map(|m| m.text().split('\n').collect());
    let shown = path.display().to_string();
    let mut out = Vec::with_capacity(rows.len());
    let mut last: Option<u64> = None;
    for r in rows {
        if last.is_some_and(|l| r.n > l + 1) {
            out.push("--".into());
        }
        last = Some(r.n);
        // The whole file's masked line, where the file was masked whole and the row is a whole line of it.
        let masked_line = (!r.before && !r.after)
            .then(|| lines.as_ref()?.get(r.n as usize - 1).copied())
            .flatten()
            .map(|l| l.trim_end_matches('\r'));
        let text = match masked_line {
            Some(l) if l != r.piece => around(l, r.at.min(l.len()), (false, false), cut),
            _ => around(&r.piece, r.at, (r.before, r.after), cut),
        };
        let mark = if r.hit { ':' } else { '-' };
        out.push(format!("{shown}{mark}{}{mark}{text}", r.n));
    }
    out
}

/// `path`'s text, when the call's cut knows values and the file is small enough to mask whole.
fn whole_text(path: &Path, cut: &dyn Cut, left: &mut usize) -> Option<String> {
    if cut.reach() == 0 {
        return None;
    }
    let (file, meta) = open_regular(path, true).ok()?;
    let len = usize::try_from(meta.len()).ok()?;
    if len > MASKED_BYTES || len > *left {
        return None;
    }
    let mut bytes = Vec::with_capacity(len);
    file.take(MASKED_BYTES as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    *left -= bytes.len().min(*left);
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `text` as a row shows it: whole when it fits, else cut to a row's length, from its start when the match is in its
/// first half, else from a little before the match; `…` where text is left out on either side.
fn around(text: &str, at: usize, (before, after): (bool, bool), cut: &dyn Cut) -> String {
    if !before && !after && text.chars().nth(MAX_LINE_CHARS).is_none() {
        return text.to_string();
    }
    let masked = cut.mask(text);
    let m = masked.text();
    let mut at = at;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let lead = text[..at].chars().count();
    let from = match !before && lead <= MAX_LINE_CHARS / 2 {
        true => 0,
        false => {
            let skip = lead.saturating_sub(LEAD);
            let raw = text.char_indices().nth(skip).map_or(at, |(i, _)| i);
            masked.at(raw)
        }
    };
    let rest = &m[from..];
    let end = match rest.char_indices().nth(MAX_LINE_CHARS) {
        Some((i, _)) => masked.back(from + i).max(from),
        None => m.len(),
    };
    let lead = if before || from > 0 { "…" } else { "" };
    let trail = if after || end < m.len() { "…" } else { "" };
    format!("{lead}{}{trail}", &m[from..end])
}

//! `fs.grep` over a file with a line longer than a searcher's buffer (issues 150 and 151): no file is skipped for it,
//! and no buffer grows with it. The file is read again from its start through one buffer of
//! [`LINE_BYTES`](crate::grep_files::LINE_BYTES): a line that fits is matched whole, and a longer one in pieces that
//! overlap by [`OVERLAP`].
//!
//! **What a piece can and cannot say.** A match is found wherever it lies in the line, across a piece's edge too, as
//! long as it is no longer than the overlap. `^` and `\b` see what is before the piece, never its edge. A match that
//! ends at a piece's edge is looked for again in the next piece, where the rest of it is. What can be missed is a match
//! that spans more of one line than a piece holds, and what can be shown wrongly is one tied to the end of a line by
//! text further on than that (`foo[^b]*$`): the result says that such lines were searched in pieces.

use std::io::Read;

use grep_matcher::Matcher;

/// How much of a piece the next one repeats: the longest match sure to be found across an edge.
pub(crate) const OVERLAP: usize = 64 * 1024;
/// The bytes at a later piece's start that are only looked back at: a character, for `\b`.
const BEHIND: usize = 4;

/// One line as it is found: its number, its bytes or the piece that matched, where the match starts in them, and
/// whether there is more of the line on either side.
pub(crate) struct Line<'a> {
    pub n: u64,
    /// Where `bytes` starts in what was read.
    pub from: u64,
    pub bytes: &'a [u8],
    pub at: Option<usize>,
    pub cut: (bool, bool),
}

/// What a file came to besides its lines.
#[derive(Default, Clone, Copy)]
pub(crate) struct Read1 {
    /// Its reading stopped at a NUL byte, as a searcher's does.
    pub binary: bool,
    /// Lines searched in pieces.
    pub pieces: usize,
}

struct Buffer<R> {
    from: R,
    buf: Vec<u8>,
    start: usize,
    end: usize,
    /// How much was read before the buffer's first byte.
    passed: u64,
    /// No more to read: the file's end, or a NUL byte.
    done: bool,
    binary: bool,
}

impl<R: Read> Buffer<R> {
    /// Read on until the buffer is full or there is no more.
    fn fill(&mut self) -> std::io::Result<()> {
        if self.start > 0 {
            self.passed += self.start as u64;
            self.buf.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        while !self.done && self.end < self.buf.len() {
            let n = match self.from.read(&mut self.buf[self.end..]) {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            let new = &self.buf[self.end..self.end + n];
            if let Some(i) = memchr::memchr(0, new) {
                (self.end, self.done, self.binary) = (self.end + i, true, true);
                break;
            }
            self.done = n == 0;
            self.end += n;
        }
        Ok(())
    }

    /// Where the bytes held start in what was read.
    fn at(&self) -> u64 {
        self.passed + self.start as u64
    }

    fn held(&self) -> &[u8] {
        &self.buf[self.start..self.end]
    }

    fn newline(&self) -> Option<usize> {
        memchr::memchr(b'\n', self.held())
    }
}

/// Every line of `from`, each matched, given to `each` in order until it says to stop (`false`). `size` is the buffer.
pub(crate) fn lines<R: Read, M: Matcher>(
    from: R,
    matcher: &M,
    size: usize,
    mut each: impl FnMut(Line<'_>) -> bool,
) -> std::io::Result<Read1> {
    let find = |hay: &[u8], at: usize| matcher.find_at(hay, at).ok().flatten();
    let overlap = OVERLAP.min(size / 4);
    let mut b = Buffer {
        from,
        buf: vec![0; size],
        start: 0,
        end: 0,
        passed: 0,
        done: false,
        binary: false,
    };
    let mut said = Read1::default();
    let mut n = 0u64;
    loop {
        let len = match b.newline() {
            Some(i) => i,
            None if b.done => b.held().len(),
            None if b.start == 0 && b.end == b.buf.len() => {
                // A line longer than the buffer: in pieces, to its first match or its end.
                n += 1;
                said.pieces += 1;
                if !pieces(&mut b, overlap, n, &find, &mut each)? {
                    break;
                }
                continue;
            }
            None => {
                b.fill()?;
                continue;
            }
        };
        let last = b.done && b.newline().is_none();
        if last && len == 0 {
            break;
        }
        n += 1;
        let line = &b.held()[..len];
        let at = find(line, 0).map(|m| m.start());
        let go = each(Line {
            n,
            from: b.at(),
            bytes: line,
            at,
            cut: (false, false),
        });
        b.start += len + usize::from(!last);
        if !go || last {
            break;
        }
    }
    said.binary = b.binary;
    Ok(said)
}

/// The long line the buffer is full of, `n` its number; whether to go on. Leaves the buffer after the line.
fn pieces<R: Read>(
    b: &mut Buffer<R>,
    overlap: usize,
    n: u64,
    find: &impl Fn(&[u8], usize) -> Option<grep_matcher::Match>,
    each: &mut impl FnMut(Line<'_>) -> bool,
) -> std::io::Result<bool> {
    let (mut from, mut first, mut go, mut found) = (0, true, true, false);
    loop {
        let end = b.newline();
        let piece = &b.held()[..end.unwrap_or(b.held().len())];
        let last = end.is_some() || b.done;
        if !found {
            let m = find(piece, from.min(piece.len()));
            // One that ends at the edge is looked for again where the rest of it is, unless it began before the
            // next piece does.
            let edge = piece.len().saturating_sub(overlap) + BEHIND;
            let sure = m.filter(|m| last || m.end() < piece.len() || m.start() < edge);
            if sure.is_some() || last {
                found = true;
                go = each(Line {
                    n,
                    from: b.at(),
                    bytes: piece,
                    at: sure.map(|m| m.start()),
                    cut: (!first, !last),
                });
                if !go {
                    return Ok(false);
                }
            }
        }
        let held = b.held().len();
        if let Some(i) = end {
            b.start += i + 1;
            return Ok(go);
        }
        if b.done {
            b.start = b.end;
            return Ok(go);
        }
        // On to the next piece: past the match nothing of the line is kept.
        b.start += held - if found { 0 } else { overlap };
        b.fill()?;
        (from, first) = (BEHIND, false);
    }
}

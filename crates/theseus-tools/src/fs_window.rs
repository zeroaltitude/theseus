//! `fs.read` of a window of a file over the size cap (theseus-ywdd): lines
//! streamed from the start, never the whole file. The scan to the offset is
//! bounded, and so are the window's bytes and each line's.

use std::borrow::Cow;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::json;

use crate::cut::Cut;
use crate::fs::{open_regular, MAX_FILE_BYTES, MAX_LINE_CHARS};
use crate::rows;
use crate::{ToolFailure, ToolOutput};

/// The most a window's scan reads to reach its offset. A line is found only by
/// reading every byte before it, so an offset costs its bytes in disk reads:
/// 256 MiB is about a second from a warm cache and a few from a cold disk,
/// 16 times the whole-read cap, and past it `fs_grep` finds the part faster.
pub(crate) const MAX_SCAN_BYTES: u64 = 256 * 1024 * 1024;

/// The head read to sniff a file's kind before it is streamed.
const HEAD_BYTES: usize = 8192;

/// Why a big file is not read: the old refusal stands. `asked`: the call gave
/// offset or limit already, so the file is not text a window can be read from.
pub(crate) fn refusal(path: &Path, size: u64, asked: bool) -> String {
    if asked {
        return format!(
            "{} is {size} bytes; it is not read whole (over {MAX_FILE_BYTES} bytes) and it is not \
             plain text, so no window of it is read (an image, an archive, a document, or a \
             binary): use fs_grep, or proc_run for a tool that reads it",
            path.display()
        );
    }
    format!(
        "{} is {size} bytes; it is not read whole (over {MAX_FILE_BYTES} bytes): give offset and \
         limit to read a window of it, or use fs_grep",
        path.display()
    )
}

/// Lines `offset..` (1-based), at most `limit` and `max_bytes` of them, of a
/// text file over the cap. `Ok(None)` when the file is not plain text (an
/// image, an archive or document, a binary): the caller refuses it as before.
/// Masked before they are numbered when `cut` knows values (`crate::rows`).
pub(crate) fn read(
    path: &Path,
    offset: usize,
    limit: usize,
    max_bytes: usize,
    cut: &dyn Cut,
) -> Result<Option<ToolOutput>, ToolFailure> {
    read_bounded(path, offset, limit, max_bytes, MAX_SCAN_BYTES, cut)
}

/// `read` with the scan bound given, so a test need not write 256 MiB.
pub(crate) fn read_bounded(
    path: &Path,
    offset: usize,
    limit: usize,
    max_bytes: usize,
    max_scan: u64,
    cut: &dyn Cut,
) -> Result<Option<ToolOutput>, ToolFailure> {
    let (f, meta) = open_regular(path, true).map_err(|e| e.failure(path, "fs_read"))?;
    let size = meta.len();
    let io = |e: std::io::Error| ToolFailure::new(format!("cannot read {}: {e}", path.display()));
    let mut r = BufReader::with_capacity(64 * 1024, f);
    if !plain_text(&mut r, path).map_err(io)? {
        return Ok(None);
    }
    // With values known, a line keeps a margin past what its row shows and, when it is longer, its
    // last bytes; the text before the window and after it, a margin of each, is read with the rows
    // (`crate::rows`).
    let reach = match cut.reach() {
        0 => 0,
        r => r.max(rows::MARGIN_MIN),
    };
    let mut s = Scan::new(reach, max_bytes);
    s.window(&mut r, (offset, limit), max_scan).map_err(io)?;
    s.after(&mut r, max_scan).map_err(io)?;
    s.withhold();
    let (pre, post) = (
        String::from_utf8_lossy(&s.pre),
        String::from_utf8_lossy(&s.post),
    );
    let mut room = crate::fs_read_cap::Room::new(max_bytes);
    let (out, shown) = rows::rows(&pre, &s.kept, &post, reach, cut, MAX_LINE_CHARS, &mut room);
    let last = shown.unwrap_or(offset - 1);
    if s.kept.last().is_some_and(|k| k.n > last) {
        // The rows' room ended the window before its lines did.
        s.stopped = Some("bytes");
    }
    let text = s.said(&out, (offset, last), size, max_scan);
    Ok(Some(ToolOutput {
        text,
        meta: json!({"path": path, "bytes": size, "from": offset, "to": last,
                     "partial": true, "scanned": s.scanned}),
    }))
}

/// Whether the file `r` reads is plain text a window can be read from, by its head: not an image, an
/// archive or a document, and no NUL in it.
fn plain_text<R: BufRead>(r: &mut R, path: &Path) -> std::io::Result<bool> {
    let head = r.fill_buf()?;
    let head = &head[..head.len().min(HEAD_BYTES)];
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let kind = theseus_files::kind::sniff(head, name.as_deref().unwrap_or(""), &[]);
    Ok(!(head.contains(&0) || crate::image::sniff(head).is_some() || kind.has_text()))
}

/// A window's scan: the lines it kept, the text before them and after them, what it read and where
/// it stopped.
struct Scan {
    /// The margin read around the rows when values are known; 0 when none is.
    reach: usize,
    /// What a line keeps: its head with its line break, and its last bytes.
    caps: (usize, usize),
    /// The most the kept lines may hold.
    budget: usize,
    scanned: u64,
    line_no: usize,
    bytes: usize,
    kept: Vec<rows::Kept<'static>>,
    pre: Vec<u8>,
    post: Vec<u8>,
    stopped: Option<&'static str>,
    /// The scan's bound, not the file's end, stopped the text after the window.
    bounded: bool,
    /// The rows a bound too near them took back.
    withheld: usize,
    line: Vec<u8>,
    tail: Vec<u8>,
}

impl Scan {
    fn new(reach: usize, max_bytes: usize) -> Self {
        // What the lines kept may hold: four times the rows' room covers a window of long lines,
        // whose rows show a quarter of what is kept of each; a masked window may hold its own bound.
        let budget = match reach {
            0 => max_bytes.saturating_mul(4),
            _ => rows::MASKED_BYTES.max(max_bytes.saturating_mul(4)),
        };
        Scan {
            reach,
            caps: (rows::head_cap(MAX_LINE_CHARS, reach) + reach + 2, reach),
            budget,
            scanned: 0,
            line_no: 0,
            bytes: 0,
            kept: Vec::new(),
            pre: Vec::new(),
            post: Vec::new(),
            stopped: None,
            bounded: false,
            withheld: 0,
            line: Vec::new(),
            tail: Vec::new(),
        }
    }

    /// Lines `offset..` (1-based), at most `limit` and the budget of them, the text before them kept
    /// (a margin of it); the scan stops at `max_scan` bytes.
    fn window<R: BufRead>(
        &mut self,
        r: &mut R,
        (offset, limit): (usize, usize),
        max_scan: u64,
    ) -> std::io::Result<()> {
        loop {
            let want = self.line_no + 1 >= offset;
            let (line, tail) = (&mut self.line, &mut self.tail);
            let n = next_line(r, line, tail, want, self.caps, &mut self.scanned, max_scan)?;
            if n.n == 0 {
                self.bounded = !n.ended;
                if !n.ended {
                    self.stopped = Some("scan");
                }
                return Ok(());
            }
            if !want && !n.ended {
                self.stopped = Some("scan");
                return Ok(());
            }
            self.line_no += 1;
            if !want {
                keep_last(&mut self.pre, &self.tail, self.reach);
            } else if self.took(&n, (offset, limit)) {
                return Ok(());
            }
        }
    }

    /// A wanted line [`next_line`] read, `n` of it: kept as a row, or, past the limit or the budget,
    /// the start of the text after the window. Whether the window ends here.
    fn took(&mut self, n: &Line, (offset, limit): (usize, usize)) -> bool {
        let k = kept_line(self.line_no, &self.line, &self.tail, n.cut, self.reach);
        let over = !self.kept.is_empty() && self.bytes + k.bytes() > self.budget;
        // The scan's bound may fall inside a value: with values known, a line it cut is only the
        // text after the window, never a row.
        let cut_by_bound = !n.ended && self.reach > 0;
        if self.line_no - offset >= limit || over || cut_by_bound {
            self.post
                .extend_from_slice(&self.line[..self.line.len().min(self.reach)]);
            self.line_no -= 1;
            self.bounded = cut_by_bound;
            self.stopped = Some(match (cut_by_bound, over) {
                (true, _) => "scan",
                (false, true) => "bytes",
                (false, false) => "limit",
            });
            return true;
        }
        self.bytes += k.bytes();
        self.kept.push(k);
        if !n.ended {
            self.stopped = Some("scan");
            self.bounded = true;
            return true;
        }
        false
    }

    /// The rest of a margin after a window its limit or budget ended, several short lines of it
    /// perhaps; whether the scan's bound stopped it is noted.
    fn after<R: BufRead>(&mut self, r: &mut R, max_scan: u64) -> std::io::Result<()> {
        if self.reach == 0 || !matches!(self.stopped, Some("limit" | "bytes")) {
            return Ok(());
        }
        while self.post.len() < self.reach {
            let (line, tail) = (&mut self.line, &mut self.tail);
            let n = next_line(
                r,
                line,
                tail,
                true,
                (self.reach, 0),
                &mut self.scanned,
                max_scan,
            )?;
            self.post.extend_from_slice(&self.line);
            if n.n == 0 || !n.ended {
                self.bounded |= !n.ended;
                break;
            }
        }
        self.post.truncate(self.reach);
        Ok(())
    }

    /// When the scan's bound stopped the text short of a margin after the rows, a value across it
    /// cannot be known, so the rows within a margin of it become text after the window, not rows.
    fn withhold(&mut self) {
        if self.reach == 0 || !self.bounded {
            return;
        }
        let mut after = self.post.len();
        while after < self.reach {
            let Some(k) = self.kept.pop() else {
                break;
            };
            after += k.bytes();
            self.withheld += 1;
            let mut text = k.text().into_bytes();
            text.extend_from_slice(&self.post);
            self.post = text;
        }
        self.stopped = Some("scan");
    }

    /// The window's text: its rows `out` (lines `offset` to `last`) and what it says of where it
    /// stopped, of a file of `size` bytes scanned to `max_scan` at most.
    fn said(&self, out: &str, (offset, last): (usize, usize), size: u64, max_scan: u64) -> String {
        let big = format_size(size);
        let line_no = self.line_no;
        if self.withheld > 0 && last < offset {
            return format!(
                "(the scan stopped at {max_scan} bytes into a {big} file, too near lines {offset}-{} to \
                 show them: a value the runtime knows could run on past it; use fs_grep to find the \
                 part you need)\n",
                offset + self.withheld - 1
            );
        }
        if line_no < offset && self.stopped.is_none() {
            return format!(
                "(offset {offset} is past the end: the file has {line_no} lines, and is a {big} file)\n"
            );
        }
        if self.stopped == Some("scan") && last < offset {
            return format!(
                "(offset {offset} is more than {max_scan} bytes into a {big} file: not scanned \
                 that far; use fs_grep to find the part you need)\n"
            );
        }
        let more = match self.stopped {
            Some("scan") => format!(
                "; the scan stopped at {max_scan} bytes into the file, so it is not read past \
                 line {last}: use fs_grep to find the part you need"
            ),
            Some(_) => format!("; pass offset={} to read on", last + 1),
            None => String::new(),
        };
        format!("{out}[partial read: lines {offset}-{last} of a {big} file{more}]\n")
    }
}

/// A window's line as [`next_line`] kept it (`line`, `tail`), owned for its row: its text, a long
/// one's head and its last bytes, and what ended it.
fn kept_line(n: usize, line: &[u8], tail: &[u8], cut: bool, reach: usize) -> rows::Kept<'static> {
    let ending = |b: &[u8]| -> &'static str {
        match (b.ends_with(b"\r\n"), b.ends_with(b"\n")) {
            (true, _) => "\r\n",
            (false, true) => "\n",
            _ => "",
        }
    };
    if !cut {
        // One line ending taken off, as `str::lines` takes it, so a carriage return before it that
        // belongs to the line is kept, in the row and in what is masked.
        let end = ending(line);
        let body = String::from_utf8_lossy(&line[..line.len() - end.len()]).into_owned();
        let long = body.chars().nth(MAX_LINE_CHARS).is_some();
        return rows::Kept {
            n,
            head: Cow::Owned(body),
            tail: None,
            end,
            long,
        };
    }
    let head = &line[..line.len().min(rows::head_cap(MAX_LINE_CHARS, reach))];
    let end = ending(tail);
    let tail = (reach > 0).then(|| {
        let t = String::from_utf8_lossy(&tail[..tail.len() - end.len()]);
        Cow::Owned(t.into_owned())
    });
    rows::Kept {
        n,
        head: Cow::Owned(String::from_utf8_lossy(head).into_owned()),
        tail,
        end,
        long: true,
    }
}

/// What one `next_line` read.
pub(crate) struct Line {
    /// Bytes consumed, the newline included; 0 at the end, or at the bound
    /// (`ended` false).
    pub(crate) n: usize,
    /// The line was longer than the buffer keeps, or the scan bound ended it.
    pub(crate) cut: bool,
    /// A newline or the end of the file ended it: false when the scan bound did.
    pub(crate) ended: bool,
}

/// The next line into `line`, keeping at most its first `caps.0` bytes (the
/// rest of a long line is consumed, not kept), and its last `caps.1` bytes into
/// `tail`, its newline with them, wanted or not. A line that is not wanted is
/// consumed without keeping its head. The scan bound ends a line too, wanted or
/// not, so one line with no newline in a huge file costs the bound, not the
/// file.
pub(crate) fn next_line<R: BufRead>(
    r: &mut R,
    line: &mut Vec<u8>,
    tail: &mut Vec<u8>,
    keep: bool,
    caps: (usize, usize),
    scanned: &mut u64,
    max_scan: u64,
) -> std::io::Result<Line> {
    line.clear();
    tail.clear();
    // At the bound already: nothing more is read (theseus-v73m: a line that
    // ended within a buffer once read on past the bound, up to the buffer's
    // edge).
    if *scanned >= max_scan {
        return Ok(Line {
            n: 0,
            cut: true,
            ended: false,
        });
    }
    let (room, tail_cap) = caps;
    let (mut n, mut cut) = (0usize, false);
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            return Ok(Line {
                n,
                cut,
                ended: true,
            });
        }
        let (take, done) = match buf.iter().position(|b| *b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        if keep {
            let space = room.saturating_sub(line.len());
            if take > space {
                cut = true;
            }
            line.extend_from_slice(&buf[..take.min(space)]);
        }
        keep_last(tail, &buf[..take], tail_cap);
        r.consume(take);
        n += take;
        *scanned += take as u64;
        if done || *scanned >= max_scan {
            return Ok(Line {
                n,
                cut: cut || !done,
                ended: done,
            });
        }
    }
}

/// `more` added to `kept`, which keeps only its last `cap` bytes (none when `cap` is 0).
fn keep_last(kept: &mut Vec<u8>, more: &[u8], cap: usize) {
    if cap == 0 {
        return;
    }
    if more.len() >= cap {
        kept.clear();
        kept.extend_from_slice(&more[more.len() - cap..]);
        return;
    }
    kept.extend_from_slice(more);
    if kept.len() > cap {
        kept.drain(..kept.len() - cap);
    }
}

fn format_size(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            o.push(',');
        }
        o.push(c);
    }
    format!("{o}-byte")
}

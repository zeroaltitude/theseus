//! A running job's latest output (theseus-n8gk): the one reader of a job's
//! tail while it runs. `job.read` shows the model what it gives, and the
//! work board's `work.peek` is to show the operator the same, through
//! `crate::toolrun::peek`.
//!
//! Bounded whatever the job printed: the tail is read by seek, at most
//! `TAIL_BYTES`, and the lines are counted only in a file of at most
//! `COUNT_MAX` bytes, streamed through a buffer; a longer one says its size
//! instead.

use std::io::{BufRead, BufReader, Read, Seek};
#[cfg(test)]
use std::path::Path;

use super::job::Tail;

/// The most of a job's output a peek reads for its last lines.
pub const TAIL_BYTES: u64 = 64 * 1024;
/// The longest output whose lines a peek counts.
pub const COUNT_MAX: u64 = 8 * 1024 * 1024;

/// What a peek saw of a job's output.
#[derive(Debug, Default, PartialEq)]
pub struct Peek {
    /// Its last lines, at most the number asked for, whole lines only.
    pub text: String,
    /// How many lines `text` holds.
    pub shown: u64,
    /// The lines the job has printed, when the output is short enough to
    /// count (`COUNT_MAX`).
    pub lines: Option<u64>,
    /// The output's length, in bytes.
    pub bytes: u64,
    /// The output reached its file's head (`[tools] job_output_max_bytes`'s
    /// first part): what it prints now waits in its wrapper until it ends,
    /// so the newest lines are not in the file yet.
    pub held: bool,
}

/// The last `lines` lines of the job output at `path`, which its wrapper
/// writes while the job runs (`Spool::result_path`), capped at
/// `output_max_bytes`. A file not there yet is an empty peek. The daemon reads
/// a job's through `Loaned::peek`, which keeps a key it was lent out of it.
#[cfg(test)]
pub fn peek(path: &Path, lines: u64, output_max_bytes: u64) -> Peek {
    std::fs::File::open(path)
        .and_then(|f| peek_from(f, lines, output_max_bytes))
        .unwrap_or_default()
}

/// What a surface's peek reads of a job's output (theseus-e1hu4): its size
/// and its last lines, never a count of the lines.
#[derive(Debug, Default, PartialEq)]
pub struct Newest {
    /// The last `lines` whole lines, as the file holds them.
    pub text: String,
    /// The output's length, in bytes.
    pub bytes: u64,
}

/// [`newest_of`] over any reader that seeks.
#[cfg(test)]
pub(super) fn newest_from<R: Read + Seek>(mut r: R, lines: u64) -> std::io::Result<Newest> {
    Ok(newest_of(super::job::read_tail(&mut r, TAIL_BYTES)?, lines))
}

/// The size of a job's output and its last `lines` lines, of the at most
/// `TAIL_BYTES` read from its end.
pub(super) fn newest_of(tail: Tail, lines: u64) -> Newest {
    let mut text = tail.text.as_str();
    // A tail cut from a longer output starts inside a line: that part goes.
    if tail.unread > 0 {
        text = text.split_once('\n').map_or("", |(_, rest)| rest);
    }
    let all: Vec<&str> = text.lines().collect();
    let keep = all.len().saturating_sub(lines as usize);
    Newest {
        text: all[keep..].join("\n"),
        bytes: tail.total,
    }
}

/// The bytes a last-line sample reads from the end of the output.
pub(super) const LAST_LINE_BYTES: u64 = 4096;

/// The last line a job has printed, for its work view (theseus-e1hu4): one
/// stat and at most `LAST_LINE_BYTES` read. A progress bar's rewrites (`\r`)
/// show the last one; control characters are dropped. None while it has
/// printed nothing.
#[cfg(test)]
pub fn last_line(path: &Path) -> Option<String> {
    let f = std::fs::File::open(path).ok()?;
    last_line_from(f).ok().flatten()
}

/// A line without its terminal escapes (`ESC [ … letter`) and control
/// characters; a tab is a space.
fn plain(l: &str) -> String {
    let mut out = String::with_capacity(l.len());
    let mut cs = l.chars();
    while let Some(c) = cs.next() {
        match c {
            '\x1b' => {
                if cs.next() == Some('[') {
                    for p in cs.by_ref() {
                        if ('@'..='~').contains(&p) {
                            break;
                        }
                    }
                }
            }
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The last *complete* line: what the job has ended with a newline, or with a
/// carriage return (a progress bar's finished rewrite). The text after that
/// is a line the job is still writing, and a sample taken mid-write would
/// show half of it (`ch` of `chatty 41 …`, theseus-s8jod), so it is left for
/// the next sample. A file with no terminated line yet has no last line.
pub(super) fn last_line_of(tail: &Tail) -> Option<String> {
    let whole = tail
        .text
        .rfind(['\n', '\r'])
        .map_or("", |end| &tail.text[..=end]);
    let line = whole
        .lines()
        .rev()
        .map(|l| l.rsplit('\r').find(|p| !p.trim().is_empty()).unwrap_or(""))
        .map(plain)
        .find(|l| !l.trim().is_empty());
    line.map(|l| l.trim().to_string())
}

/// [`last_line_of`] over any reader that seeks.
#[cfg(test)]
pub(super) fn last_line_from<R: Read + Seek>(mut r: R) -> std::io::Result<Option<String>> {
    Ok(last_line_of(&super::job::read_tail(
        &mut r,
        LAST_LINE_BYTES,
    )?))
}

/// `peek` over any reader that seeks.
#[cfg(test)]
pub(super) fn peek_from<R: Read + Seek>(
    mut r: R,
    lines: u64,
    output_max_bytes: u64,
) -> std::io::Result<Peek> {
    let tail = super::job::read_tail(&mut r, TAIL_BYTES)?;
    shown(tail, r, lines, output_max_bytes)
}

/// The peek of the output `r`, whose end was read as `tail`.
pub(super) fn shown<R: Read + Seek>(
    tail: Tail,
    mut r: R,
    lines: u64,
    output_max_bytes: u64,
) -> std::io::Result<Peek> {
    let bytes = tail.total;
    // A tail cut from a longer output starts inside a line: that part goes.
    let mut text = tail.text.as_str();
    if tail.unread > 0 {
        text = text.split_once('\n').map_or("", |(_, rest)| rest);
    }
    let all: Vec<&str> = text.lines().collect();
    let keep = all.len().saturating_sub(lines as usize);
    let shown = &all[keep..];
    let counted = match bytes {
        0 => Some(0),
        n if n <= COUNT_MAX => {
            r.rewind()?;
            Some(count_lines(BufReader::with_capacity(64 * 1024, r.take(n)))?)
        }
        _ => None,
    };
    let (head, tail_room) = theseus_kernel::redact::split(output_max_bytes);
    Ok(Peek {
        text: shown.join("\n"),
        shown: shown.len() as u64,
        lines: counted,
        bytes,
        held: tail_room > 0 && bytes >= head,
    })
}

/// Lines as an editor counts them: each newline ends one, and text after
/// the last is one more.
fn count_lines<R: BufRead>(mut r: R) -> std::io::Result<u64> {
    let (mut n, mut last) = (0u64, b'\n');
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        n += buf.iter().filter(|&&b| b == b'\n').count() as u64;
        last = buf[buf.len() - 1];
        let len = buf.len();
        r.consume(len);
    }
    Ok(n + u64::from(last != b'\n'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, SeekFrom};

    /// A surface's peek: the last lines and the size, reading no more than
    /// the tail, and the last line a job has printed (theseus-e1hu4).
    #[test]
    fn the_newest_lines_and_the_last_line_read_a_tail_alone() {
        let body: String = (1..=5000).map(|i| format!("line {i}\n")).collect();
        let mut r = Counted {
            inner: Cursor::new(body.clone().into_bytes()),
            read: 0,
        };
        let n = newest_from(&mut r, 3).unwrap();
        assert!(r.read <= TAIL_BYTES, "read {} bytes", r.read);
        assert_eq!(n.text, "line 4998\nline 4999\nline 5000");
        assert_eq!(n.bytes, body.len() as u64);
        let mut r = Counted {
            inner: Cursor::new(body.into_bytes()),
            read: 0,
        };
        assert_eq!(
            last_line_from(&mut r).unwrap().as_deref(),
            Some("line 5000")
        );
        assert!(r.read <= LAST_LINE_BYTES, "read {} bytes", r.read);
        let cr = b"fetch 10%\rfetch 55%\rfetch 90%\n\n\x1b[0m\n".to_vec();
        assert_eq!(
            last_line_from(Cursor::new(cr)).unwrap().as_deref(),
            Some("fetch 90%")
        );
        assert_eq!(last_line_from(Cursor::new(Vec::new())).unwrap(), None);
        assert_eq!(last_line(Path::new("/no/such/invented.out")), None);
    }

    /// A reader that ends mid-line (a job caught between two writes): the sample is the last
    /// line that was finished, never the half of the one being written (theseus-s8jod). With no
    /// finished line yet there is none to show.
    #[test]
    fn a_line_still_being_written_is_never_the_last_line() {
        let said = |bytes: &[u8]| last_line_from(Cursor::new(bytes.to_vec())).unwrap();
        assert_eq!(said(b"chatty 1\nchatty 2\nch").as_deref(), Some("chatty 2"));
        assert_eq!(said(b"chatty 1\nchatty 2\n").as_deref(), Some("chatty 2"));
        assert_eq!(said(b"chatty 1\n\n   \nch").as_deref(), Some("chatty 1"));
        assert_eq!(said(b"chatty"), None);
        assert_eq!(said(b"\nchatty"), None);
        // A bar rewriting itself: the last finished rewrite shows, not the one being drawn.
        assert_eq!(
            said(b"fetch 10%\rfetch 55%\rfetch 9").as_deref(),
            Some("fetch 55%")
        );
        // The sampler's own cut: a tail that starts inside a line still ends at a whole one.
        let body: String = (1..=5000)
            .map(|i| format!("line {i}\n"))
            .collect::<String>()
            + "li";
        assert_eq!(said(body.as_bytes()).as_deref(), Some("line 5000"));
    }

    /// A reader that counts the bytes read from it.
    struct Counted<R> {
        inner: R,
        read: u64,
    }

    impl<R: Read> Read for Counted<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n as u64;
            Ok(n)
        }
    }

    impl<R: Seek> Seek for Counted<R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    const CAP: u64 = 64 * 1024 * 1024;

    /// The newest lines, counted, and no more than asked for.
    #[test]
    fn a_peek_shows_the_last_lines_and_counts_them_all() {
        let body: String = (1..=412).map(|i| format!("line {i}\n")).collect();
        let p = peek_from(Cursor::new(body.clone().into_bytes()), 3, CAP).unwrap();
        assert_eq!(p.text, "line 410\nline 411\nline 412");
        assert_eq!(
            (p.shown, p.lines, p.bytes),
            (3, Some(412), body.len() as u64)
        );
        assert!(!p.held);
        // A last line still being written counts, and shows.
        let p = peek_from(Cursor::new(b"a\nb\nhalf".to_vec()), 40, CAP).unwrap();
        assert_eq!(
            (p.text.as_str(), p.shown, p.lines),
            ("a\nb\nhalf", 3, Some(3))
        );
        assert_eq!(
            peek_from(Cursor::new(Vec::new()), 40, CAP).unwrap().lines,
            Some(0)
        );
        assert_eq!(
            peek(Path::new("/no/such/invented.out"), 40, CAP),
            Peek::default()
        );
    }

    /// Bounded whatever the job printed (theseus-n8gk): a 40 MiB output is
    /// read for its tail alone, by seek, and its lines are not counted; one
    /// past its file's head says its newest lines wait in its wrapper.
    #[test]
    fn a_peek_reads_a_bounded_tail_of_a_big_output() {
        let big = 40 * 1024 * 1024;
        let mut body = vec![b'x'; big];
        for i in (0..big).step_by(100) {
            body[i] = b'\n';
        }
        body[big - 6..].copy_from_slice(b"\nfinal");
        let mut r = Counted {
            inner: Cursor::new(body),
            read: 0,
        };
        let p = peek_from(&mut r, 2, CAP).unwrap();
        assert!(r.read <= TAIL_BYTES, "read {} bytes", r.read);
        assert_eq!(p.lines, None, "too long to count");
        assert_eq!(p.bytes, big as u64);
        assert!(p.text.ends_with("\nfinal"), "{:?}", p.text);
        assert_eq!(p.shown, 2);
        let (head, _) = theseus_kernel::redact::split(1024 * 1024);
        let at_head = vec![b'y'; head as usize];
        assert!(
            peek_from(Cursor::new(at_head), 1, 1024 * 1024)
                .unwrap()
                .held
        );
    }
}

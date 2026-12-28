//! What `fs.grep` holds while it searches (issue 150): the files of its walk a window at a time, and a bounded line.
//!
//! One search of a large tree peaked at 524 MiB of heap: eight searchers' buffers, each grown to the longest line in a
//! file (304 MiB), and two copies of the walk's whole list (about 200 MiB). So:
//!
//! - **the walk is streamed**: a file is searched as the walk finds it, and at most [`AHEAD_FILES`] are listed ahead
//!   for the borrowed cores ([`Files`]). What the cap leaves is only counted, one path at a time;
//! - **a searcher's buffer has a limit** ([`LINE_BYTES`]). No file is skipped for a line longer than that (issue 151):
//!   the file is searched again in pieces of the same size (`grep_long.rs`), and its match is shown cut.
//!
//! What a search could not look at whole is counted ([`Missed`]) and said in the result: a binary file past its first
//! NUL byte, what could not be read, a link not followed.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use crate::fs::open_regular;
use crate::fs_walk::walker;
use crate::grep_long;
use crate::grep_rows::{decoded, Lies, Row};
use crate::Cores;

/// The files `fs.grep` searches on its own thread before it borrows cores, so a search that stops early (200 matches in
/// the first files) does no work it throws away, and a small tree none at all.
pub(crate) const INLINE_FILES: usize = 256;
/// The files a core takes at a time.
const CHUNK_FILES: usize = 64;
/// The files listed and searched ahead at a time: 64 chunks, more than any machine lends cores for.
const AHEAD_FILES: usize = 64 * CHUNK_FILES;

/// The most a searcher's buffer holds, and so the longest line it matches whole.
pub(crate) const LINE_BYTES: usize = 4 << 20;

/// What one file came to.
#[derive(Clone)]
pub(crate) enum Found {
    /// It could not be read.
    Unread,
    Read(InFile),
}

/// A file's lines: the rows to show, how many matched, and what of it was not matched whole.
#[derive(Clone, Default)]
pub(crate) struct InFile {
    pub rows: Vec<Row>,
    pub hits: usize,
    /// Searched only to its first NUL byte.
    pub binary: bool,
    /// Lines longer than the buffer, searched in pieces.
    pub pieces: usize,
    /// The search's time ran out inside it: what it holds is what was read by then.
    pub stopped: bool,
}

/// What a search did not look at whole.
#[derive(Default, Clone)]
pub(crate) struct Missed {
    pub binary: usize,
    pub pieces: usize,
    /// Files and folders that could not be read, and the first of them.
    pub unread: usize,
    pub first_unread: Option<String>,
    /// Links, which a walk does not follow.
    pub links: usize,
    /// The search's time ran out before all of it was looked at.
    pub stopped: bool,
}

impl Missed {
    pub fn unread(&mut self, what: impl FnOnce() -> String) {
        self.unread += 1;
        self.first_unread.get_or_insert_with(what);
    }

    pub fn add(&mut self, o: &Self) {
        self.binary += o.binary;
        self.pieces += o.pieces;
        self.links += o.links;
        self.stopped |= o.stopped;
        self.unread += o.unread;
        if self.first_unread.is_none() {
            self.first_unread.clone_from(&o.first_unread);
        }
    }

    pub fn file(&mut self, f: &InFile) {
        self.binary += usize::from(f.binary);
        self.pieces += f.pieces;
        self.stopped |= f.stopped;
    }

    /// The clauses a result's last line adds, each after `; `; nothing when all of it was looked at.
    pub fn words(&self) -> String {
        let count =
            |n: usize, one: &str, many: &str| format!("; {n} {}", if n == 1 { one } else { many });
        let mut s = String::new();
        if self.binary > 0 {
            s += &count(self.binary, "binary file", "binary files");
            s += " searched only to the first NUL byte (grep -a in proc_run reads on)";
        }
        if self.pieces > 0 {
            s += &count(self.pieces, "line", "lines");
            s += &format!(
                " longer than {} MiB searched in pieces, so a match longer than {} KiB there may be missed",
                LINE_BYTES >> 20,
                grep_long::OVERLAP >> 10
            );
        }
        if self.links > 0 {
            s += &count(self.links, "link", "links");
            s += " not followed (a link's own path is)";
        }
        if let Some(first) = &self.first_unread {
            s += &count(self.unread, "path", "paths");
            s += &format!(" could not be read ({first})");
        }
        if self.stopped {
            s += "; stopped at the search's time limit before all of it was searched, so more may match (a narrower \
                  path or glob searches less; timeout_secs gives it longer)";
        }
        s
    }

    /// The same, in a result's meta: each count that is not 0.
    pub fn meta(&self, meta: &mut serde_json::Value) {
        for (key, n) in [
            ("files_binary", self.binary),
            ("lines_in_pieces", self.pieces),
            ("links_not_followed", self.links),
            ("paths_unread", self.unread),
        ] {
            if n > 0 {
                meta[key] = serde_json::json!(n);
            }
        }
        if self.stopped {
            meta["timed_out"] = serde_json::json!(true);
        }
    }
}

/// Whether a search ended because a line did not fit the searcher's limit. The searcher says it as an error of its own,
/// of no operating system's number, and it has no other.
fn long_line(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::Other && e.raw_os_error().is_none()
}

/// A file that stops being readable when the search's time is up, so that one very large file cannot outlast it.
struct Timed<R> {
    inner: R,
    until: Instant,
}

impl<R: std::io::Read> std::io::Read for Timed<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if Instant::now() >= self.until {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.inner.read(buf)
    }
}

/// A search's settings, cloned onto every core it borrows.
#[derive(Clone)]
pub(crate) struct Search {
    pub matcher: grep_regex::RegexMatcher,
    /// Whether the rows are shown; `files` and `count` need only how many lines matched.
    pub content: bool,
    pub context: usize,
    /// When the search gives up and answers with what it has.
    pub until: Instant,
}

impl Search {
    pub fn out_of_time(&self) -> bool {
        Instant::now() >= self.until
    }

    pub fn searcher(&self) -> grep_searcher::Searcher {
        let context = if self.content { self.context } else { 0 };
        grep_searcher::SearcherBuilder::new()
            .line_number(true)
            .binary_detection(grep_searcher::BinaryDetection::quit(0))
            .before_context(context)
            .after_context(context)
            .heap_limit(Some(LINE_BYTES))
            .build()
    }

    /// One file, stopping after `cap` matching lines.
    pub fn search(&self, searcher: &mut grep_searcher::Searcher, f: &Path, cap: usize) -> Found {
        // A regular file only, even one swapped in since the walk looked
        // (review 2's R9).
        let Ok((file, _)) = open_regular(f, true) else {
            return Found::Unread;
        };
        let mut sink = Collect {
            s: self,
            got: InFile::default(),
            max: cap,
        };
        let timed = Timed {
            inner: &file,
            until: self.until,
        };
        match searcher.search_reader(&self.matcher, timed, &mut sink) {
            Ok(()) => Found::Read(sink.got),
            Err(e) if long_line(&e) => self.search_long(f, cap),
            Err(_) if self.out_of_time() => {
                sink.got.stopped = true;
                Found::Read(sink.got)
            }
            Err(_) => Found::Unread,
        }
    }

    /// A file with a line longer than the buffer, from its start (`grep_long.rs`).
    fn search_long(&self, f: &Path, cap: usize) -> Found {
        let Ok((file, _)) = open_regular(f, true) else {
            return Found::Unread;
        };
        let context = if self.content { self.context } else { 0 };
        let mut got = InFile::default();
        let mut before: VecDeque<Row> = VecDeque::new();
        let mut after = 0usize;
        let timed = Timed {
            inner: decoded(file),
            until: self.until,
        };
        let read = grep_long::lines(timed, &self.matcher, LINE_BYTES, |l| {
            let hit = l.at.is_some() && got.hits < cap;
            if l.at.is_some() && !hit {
                return false;
            }
            if self.content && (hit || context > 0) {
                let lies = Lies {
                    n: l.n,
                    at: l.from,
                    more: l.cut,
                };
                let r = row(lies, l.bytes, l.at);
                if hit {
                    got.rows.extend(before.drain(..));
                    got.rows.push(r);
                    after = context;
                } else if after > 0 {
                    got.rows.push(r);
                    after -= 1;
                } else {
                    before.push_back(r);
                    if before.len() > context {
                        before.pop_front();
                    }
                }
            }
            got.hits += usize::from(hit);
            // At the cap, on only for the last match's context.
            got.hits < cap || after > 0
        });
        match read {
            Ok(r) => {
                (got.binary, got.pieces) = (r.binary, r.pieces);
                Found::Read(got)
            }
            Err(_) if self.out_of_time() => {
                got.stopped = true;
                Found::Read(got)
            }
            Err(_) => Found::Unread,
        }
    }
}

/// The row of a line, its line break left out.
fn row(lies: Lies, bytes: &[u8], at: Option<usize>) -> Row {
    let end = bytes
        .iter()
        .rposition(|b| !matches!(b, b'\n' | b'\r'))
        .map_or(0, |i| i + 1);
    Row::of(lies, &bytes[..end], at.map(|a| a.min(end)))
}

/// Where a searcher's whole line lies.
fn lies(n: Option<u64>, at: u64) -> Lies {
    Lies {
        n: n.unwrap_or(0),
        at,
        more: (false, false),
    }
}

struct Collect<'a> {
    s: &'a Search,
    got: InFile,
    max: usize,
}

impl grep_searcher::Sink for Collect<'_> {
    type Error = std::io::Error;
    fn matched(
        &mut self,
        _s: &grep_searcher::Searcher,
        m: &grep_searcher::SinkMatch<'_>,
    ) -> Result<bool, Self::Error> {
        if self.got.hits >= self.max {
            return Ok(false);
        }
        if self.s.content {
            // Where in a line too long for a row the match is; a short one is shown whole.
            let at = match m.bytes().len() > crate::fs::MAX_LINE_CHARS {
                true => grep_matcher::Matcher::find(&self.s.matcher, m.bytes())
                    .ok()
                    .flatten(),
                false => None,
            };
            let r = row(
                lies(m.line_number(), m.absolute_byte_offset()),
                m.bytes(),
                Some(at.map_or(0, |m| m.start())),
            );
            self.got.rows.push(r);
        }
        self.got.hits += 1;
        Ok(true)
    }
    fn context(
        &mut self,
        _s: &grep_searcher::Searcher,
        c: &grep_searcher::SinkContext<'_>,
    ) -> Result<bool, Self::Error> {
        if self.s.content {
            let r = row(
                lies(c.line_number(), c.absolute_byte_offset()),
                c.bytes(),
                None,
            );
            self.got.rows.push(r);
        }
        Ok(true)
    }
    fn binary_data(&mut self, _s: &grep_searcher::Searcher, _at: u64) -> Result<bool, Self::Error> {
        self.got.binary = true;
        Ok(true)
    }
}

/// The regular files a walk finds; a link and what could not be read are counted in `missed`.
pub(crate) fn files_of(
    walk: impl Iterator<Item = Result<ignore::DirEntry, ignore::Error>>,
    missed: Rc<RefCell<Missed>>,
) -> impl Iterator<Item = ignore::DirEntry> {
    walk.filter_map(move |e| match e {
        Ok(e) => {
            let kind = e.file_type();
            if e.depth() > 0 && kind.is_some_and(|t| t.is_symlink()) {
                missed.borrow_mut().links += 1;
            }
            kind.is_some_and(|t| t.is_file()).then_some(e)
        }
        Err(e) => {
            missed.borrow_mut().unread(|| e.to_string());
            None
        }
    })
}

/// The files of a search in the walk's order, each as the walk finds it; past the first [`INLINE_FILES`], when cores are
/// lent, a window of them listed and searched ahead.
pub(crate) struct Files {
    walk: Box<dyn Iterator<Item = PathBuf>>,
    ahead: std::vec::IntoIter<(PathBuf, Option<Found>)>,
    taken: usize,
    /// What the walk itself passed over, counted as it goes.
    missed: Rc<RefCell<Missed>>,
}

impl Files {
    /// `base` itself when it is a file, else every file under it that `glob` takes, by its name or its path from `base`.
    /// The walk ends at `until`, and says so in what it missed.
    pub fn under(
        base: &Path,
        all: bool,
        glob: Option<globset::GlobMatcher>,
        until: Instant,
    ) -> Self {
        let missed = Rc::new(RefCell::new(Missed::default()));
        let walk: Box<dyn Iterator<Item = PathBuf>> = if base.is_file() {
            Box::new(std::iter::once(base.to_path_buf()))
        } else {
            // Asked of every entry, not only the files the glob takes: a walk that takes none still ends.
            let cut = missed.clone();
            let walk = walker(base, all, None).take_while(move |_| {
                let in_time = Instant::now() < until;
                cut.borrow_mut().stopped |= !in_time;
                in_time
            });
            Box::new(files_of(walk, missed.clone()).map(|e| e.into_path()))
        };
        let from = base.to_path_buf();
        let taken_by = move |f: &PathBuf| {
            glob.as_ref().is_none_or(|g| {
                let name = f.file_name().map(PathBuf::from).unwrap_or_default();
                let rel = f.strip_prefix(&from).unwrap_or(f);
                g.is_match(&name) || g.is_match(rel)
            })
        };
        Self {
            walk: Box::new(walk.filter(taken_by)),
            ahead: Vec::new().into_iter(),
            taken: 0,
            missed,
        }
    }

    /// What the walk passed over so far: all of it once [`Self::rest`] is spent.
    pub fn missed(&self) -> Rc<RefCell<Missed>> {
        self.missed.clone()
    }

    /// The next file, and what a search ahead found in it, if one was made. `left` is how much of the search's cap is
    /// left (matching lines, or files outside a content search): a window searched ahead stops once it holds that much.
    pub fn next(
        &mut self,
        search: &Search,
        left: usize,
        cores: Option<&Arc<dyn Cores>>,
    ) -> Option<(PathBuf, Option<Found>)> {
        if self.ahead.len() == 0 {
            if let (true, Some(cores)) = (self.taken >= INLINE_FILES, cores) {
                let files: Vec<PathBuf> = self.walk.by_ref().take(AHEAD_FILES).collect();
                self.ahead = search_ahead(files, search, left, cores).into_iter();
            }
        }
        let next = self
            .ahead
            .next()
            .or_else(|| self.walk.next().map(|f| (f, None)));
        self.taken += usize::from(next.is_some());
        next
    }

    /// The files not taken yet.
    pub fn rest(self) -> impl Iterator<Item = PathBuf> {
        self.ahead.map(|(f, _)| f).chain(self.walk)
    }
}

/// A search of many files ahead of the merge, shared by this thread and the
/// cores it borrowed.
struct Ahead {
    files: Vec<PathBuf>,
    search: Search,
    max: usize,
    /// The next chunk to hand out: chunks go in walk order.
    next: AtomicUsize,
    /// Matching lines (files, outside content mode) in the chunks searched.
    found: AtomicUsize,
    stop: AtomicBool,
    chunks: Mutex<Vec<Option<Vec<Option<Found>>>>>,
    filled: Condvar,
}

impl Ahead {
    fn work(&self) {
        let mut searcher = self.search.searcher();
        while !self.stop.load(Ordering::Relaxed) {
            let c = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(files) = self.files.chunks(CHUNK_FILES).nth(c) else {
                break;
            };
            // Each file with what the chunk's own files before it left of the cap, and none past it: the merge stops
            // inside the chunk there, and a chunk holds no more rows than the cap.
            let (mut found, mut n) = (Vec::with_capacity(files.len()), 0usize);
            for f in files {
                if n >= self.max || self.search.out_of_time() {
                    found.push(None);
                    continue;
                }
                let cap = match self.search.content {
                    true => self.max - n,
                    false => usize::MAX,
                };
                let r = self.search.search(&mut searcher, f, cap);
                n += match (&r, self.search.content) {
                    (Found::Read(r), true) => r.hits,
                    (Found::Read(r), false) => usize::from(r.hits > 0),
                    (Found::Unread, _) => 0,
                };
                found.push(Some(r));
            }
            // The chunks handed out are a prefix of the window, so once they
            // hold the cap, the merge stops inside them.
            if self.found.fetch_add(n, Ordering::Relaxed) + n >= self.max {
                self.stop.store(true, Ordering::Relaxed);
            }
            self.chunks.lock().unwrap()[c] = Some(found);
            self.filled.notify_all();
        }
    }
}

/// Search `files` in chunks, on this thread and on every core free now,
/// each file with the whole of `max`, until the chunks searched hold it. A file
/// searched ahead has what was found in it; the merge searches any other itself.
fn search_ahead(
    files: Vec<PathBuf>,
    s: &Search,
    max: usize,
    cores: &Arc<dyn Cores>,
) -> Vec<(PathBuf, Option<Found>)> {
    let n = files.len().div_ceil(CHUNK_FILES);
    let a = Arc::new(Ahead {
        files,
        search: s.clone(),
        max,
        next: AtomicUsize::new(0),
        found: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
        chunks: Mutex::new(vec![None; n]),
        filled: Condvar::new(),
    });
    for _ in 1..n {
        let helper = a.clone();
        if !cores.try_spawn(Box::new(move || helper.work())) {
            break;
        }
    }
    a.work();
    // Every chunk handed out so far is being searched: wait for them.
    let handed = a.next.load(Ordering::Relaxed).min(n);
    let mut chunks = a.chunks.lock().unwrap();
    while chunks[..handed].iter().any(Option::is_none) {
        chunks = a.filled.wait(chunks).unwrap();
    }
    let mut out = Vec::with_capacity(a.files.len());
    for (files, chunk) in a.files.chunks(CHUNK_FILES).zip(chunks.iter_mut()) {
        match chunk.take() {
            Some(found) => out.extend(files.iter().cloned().zip(found)),
            None => out.extend(files.iter().map(|f| (f.clone(), None))),
        }
    }
    out
}

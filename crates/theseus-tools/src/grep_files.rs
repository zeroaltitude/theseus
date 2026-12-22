//! What `fs.grep` holds while it searches (issue 150): the files of its walk a window at a time, and a bounded line.
//!
//! One search of a large tree peaked at 524 MiB of heap: eight searchers' buffers, each grown to the longest line in a
//! file (304 MiB), and two copies of the walk's whole list (about 200 MiB). So:
//!
//! - **the walk is streamed**: a file is searched as the walk finds it, and at most [`AHEAD_FILES`] are listed ahead
//!   for the borrowed cores ([`Files`]). What the cap leaves is only counted, one path at a time;
//! - **a searcher's buffer has a limit** ([`LINE_BYTES`], or [`ONE_FILE_LINE_BYTES`] when the call names one file): a
//!   file with a longer line is not searched, none of its matches are shown, and the result says so and names it
//!   ([`skipped_words`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::fs::{open_regular, MAX_LINE_CHARS};
use crate::fs_walk::walker;
use crate::Cores;

/// The files `fs.grep` searches on its own thread before it borrows cores, so a search that stops early (200 matches in
/// the first files) does no work it throws away, and a small tree none at all.
pub(crate) const INLINE_FILES: usize = 256;
/// The files a core takes at a time.
const CHUNK_FILES: usize = 64;
/// The files listed and searched ahead at a time: 64 chunks, more than any machine lends cores for.
const AHEAD_FILES: usize = 64 * CHUNK_FILES;

/// The longest line a searcher reads, and so the most each one's buffer holds, over the files of a directory.
pub(crate) const LINE_BYTES: usize = 4 << 20;
/// The same for a search of one named file, which has one searcher.
pub(crate) const ONE_FILE_LINE_BYTES: usize = 64 << 20;

/// What one file came to.
#[derive(Clone)]
pub(crate) enum Found {
    /// It could not be read.
    Unread,
    /// A line longer than the searcher's limit: nothing of it is shown.
    LongLine,
    /// Its rows, and how many lines matched.
    Rows(Vec<String>, usize),
}

/// A searcher whose buffer holds at most `line_bytes`.
pub(crate) fn searcher(
    line_bytes: usize,
    context: usize,
    numbers: bool,
) -> grep_searcher::Searcher {
    grep_searcher::SearcherBuilder::new()
        .line_number(numbers)
        .binary_detection(grep_searcher::BinaryDetection::quit(0))
        .before_context(context)
        .after_context(context)
        .heap_limit(Some(line_bytes))
        .build()
}

/// Whether a search ended because a line did not fit the searcher's limit. The searcher says it as an error of its own,
/// of no operating system's number, and it has no other.
pub(crate) fn long_line(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::Other && e.raw_os_error().is_none()
}

/// A search's settings, cloned onto every core it borrows.
#[derive(Clone)]
pub(crate) struct Search {
    pub matcher: grep_regex::RegexMatcher,
    /// Whether the rows are shown; `files` and `count` need only how many lines matched.
    pub content: bool,
    pub context: usize,
    pub line_bytes: usize,
}

impl Search {
    pub fn searcher(&self) -> grep_searcher::Searcher {
        let context = if self.content { self.context } else { 0 };
        searcher(self.line_bytes, context, true)
    }

    /// One file, stopping after `cap` matching lines.
    pub fn search(&self, searcher: &mut grep_searcher::Searcher, f: &Path, cap: usize) -> Found {
        let shown = f.display().to_string();
        let (mut lines, mut hits) = (Vec::new(), 0usize);
        let mut sink = Collect {
            path: &shown,
            out: self.content.then_some(&mut lines),
            hits: &mut hits,
            max: cap,
            last_line: None,
        };
        // A regular file only, even one swapped in since the walk looked
        // (review 2's R9).
        let Ok((file, _)) = open_regular(f, true) else {
            return Found::Unread;
        };
        match searcher.search_file(&self.matcher, &file, &mut sink) {
            Ok(()) => Found::Rows(lines, hits),
            Err(e) if long_line(&e) => Found::LongLine,
            Err(_) => Found::Unread,
        }
    }
}

struct Collect<'a> {
    path: &'a str,
    out: Option<&'a mut Vec<String>>,
    hits: &'a mut usize,
    max: usize,
    last_line: Option<u64>,
}

impl Collect<'_> {
    /// One row, `path:N:text` for a match and `path-N-text` for context, after a `--` where lines lie between.
    fn row(&mut self, n: u64, bytes: &[u8], mark: char) {
        let Some(out) = &mut self.out else { return };
        if self.last_line.is_some_and(|l| n > l + 1) {
            out.push("--".into());
        }
        let line = String::from_utf8_lossy(bytes);
        let line: String = line
            .trim_end_matches(['\n', '\r'])
            .chars()
            .take(MAX_LINE_CHARS)
            .collect();
        out.push(format!("{}{mark}{n}{mark}{line}", self.path));
        self.last_line = Some(n);
    }
}

impl grep_searcher::Sink for Collect<'_> {
    type Error = std::io::Error;
    fn matched(
        &mut self,
        _s: &grep_searcher::Searcher,
        m: &grep_searcher::SinkMatch<'_>,
    ) -> Result<bool, Self::Error> {
        if *self.hits >= self.max {
            return Ok(false);
        }
        self.row(m.line_number().unwrap_or(0), m.bytes(), ':');
        *self.hits += 1;
        Ok(true)
    }
    fn context(
        &mut self,
        _s: &grep_searcher::Searcher,
        c: &grep_searcher::SinkContext<'_>,
    ) -> Result<bool, Self::Error> {
        self.row(c.line_number().unwrap_or(0), c.bytes(), '-');
        Ok(true)
    }
}

/// The files of a search in the walk's order, each as the walk finds it; past the first [`INLINE_FILES`], when cores are
/// lent, a window of them listed and searched ahead.
pub(crate) struct Files {
    walk: Box<dyn Iterator<Item = PathBuf>>,
    ahead: std::vec::IntoIter<(PathBuf, Option<Found>)>,
    taken: usize,
}

impl Files {
    /// `base` itself when it is a file, else every file under it that `glob` takes, by its name or its path from `base`.
    pub fn under(base: &Path, all: bool, glob: Option<globset::GlobMatcher>) -> Self {
        let walk: Box<dyn Iterator<Item = PathBuf>> = if base.is_file() {
            Box::new(std::iter::once(base.to_path_buf()))
        } else {
            Box::new(
                walker(base, all, None)
                    .flatten()
                    .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                    .map(|e| e.into_path()),
            )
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
        }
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
    chunks: Mutex<Vec<Option<Vec<Found>>>>,
    filled: Condvar,
}

impl Ahead {
    fn work(&self) {
        let mut searcher = self.search.searcher();
        let cap = if self.search.content {
            self.max
        } else {
            usize::MAX
        };
        while !self.stop.load(Ordering::Relaxed) {
            let c = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(files) = self.files.chunks(CHUNK_FILES).nth(c) else {
                break;
            };
            let found: Vec<Found> = files
                .iter()
                .map(|f| self.search.search(&mut searcher, f, cap))
                .collect();
            let n: usize = found
                .iter()
                .map(|f| match (f, self.search.content) {
                    (Found::Rows(_, hits), true) => *hits,
                    (Found::Rows(_, hits), false) => usize::from(*hits > 0),
                    _ => 0,
                })
                .sum();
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
            Some(found) => out.extend(files.iter().cloned().zip(found.into_iter().map(Some))),
            None => out.extend(files.iter().map(|f| (f.clone(), None))),
        }
    }
    out
}

/// What the result says of the files it did not search for a line too long, or nothing.
pub(crate) fn skipped_words(skipped: &[PathBuf], line_bytes: usize) -> String {
    const NAMED: usize = 3;
    let Some(first) = skipped.first() else {
        return String::new();
    };
    let mib = line_bytes >> 20;
    let names: Vec<String> = skipped
        .iter()
        .take(NAMED)
        .map(|f| f.display().to_string())
        .collect();
    let more = match skipped.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let (files, how) = match skipped.len() {
        1 => (
            "1 file was".to_string(),
            format!("path={}", first.display()),
        ),
        n => (format!("{n} files were"), "one of them as path".to_string()),
    };
    format!(
        "\n[of these, {files} not searched, for a line longer than {mib} MiB: {}{more}; {how} searches it with room for \
         a line of {} MiB]",
        names.join(", "),
        ONE_FILE_LINE_BYTES >> 20
    )
}

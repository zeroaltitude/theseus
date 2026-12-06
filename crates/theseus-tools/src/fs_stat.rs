//! `fs.stat` (the owner's amendment to #230, 2026-12-05: default safe tools for common looks): what is at one or
//! more paths, without reading them as text. A file's kind, size, modified time and mode, and for a text file its
//! lines, counted through a cap; a directory's entries and total size, by a bounded walk; and the free and total
//! space of the filesystem each one is on. It is what `ls -l`, `stat`, `wc -l`, `du` and `df` were run for in a
//! shell, and the answer to "does it exist".
//!
//! **Bounded, and it says where it stopped.** A file is counted through [`Limits::line_bytes`] and the call through
//! [`Limits::call_bytes`]; a walk stops at [`Limits::entries`] entries or [`Limits::walk`] of time. A count that
//! stopped early says "at least", with the limit it met, never a smaller number as if it were the whole.
//!
//! **What it never does.** It opens a regular file only to count its lines (`fs::open_regular`: a FIFO, a socket or
//! a device is described and never opened, since a read of one waits for a writer), never follows a link inside a
//! walk, and skips what is under the gate's floor, counting the entries it left out.

use std::fs;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::fs::{names_nothing, not_regular, open_regular, Unread, MAX_FILE_BYTES};
use crate::{
    parse, paths, sys, Access, Plan, Resource, Retry, Tool, ToolClass, ToolCtx, ToolFailure,
    ToolOutput,
};

/// The tool's canonical name.
pub const NAME: &str = "fs.stat";
/// The most paths one call names.
pub const PATHS_MAX: usize = 20;
/// The longest link target shown, in characters.
const LINK_CHARS: usize = 200;
/// The bytes of a file read to tell text from a binary: the same head `fs.read` looks at.
const SNIFF_BYTES: usize = 8192;

/// What bounds one call's work.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Bytes of one file counted for its lines.
    pub line_bytes: u64,
    /// Bytes counted for lines across the whole call.
    pub call_bytes: u64,
    /// Entries one directory's walk looks at.
    pub entries: u64,
    /// Time one directory's walk may take.
    pub walk: Duration,
}

impl Limits {
    /// A file `fs.read` reads whole is counted whole; the call counts four such files at most.
    pub(crate) const DEFAULT: Limits = Limits {
        line_bytes: MAX_FILE_BYTES,
        call_bytes: 4 * MAX_FILE_BYTES,
        entries: 50_000,
        walk: Duration::from_secs(3),
    };
}

pub struct Stat;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatArgs {
    #[serde(default, alias = "file", alias = "filename", alias = "file_path")]
    path: Option<String>,
    #[serde(default)]
    paths: Vec<String>,
}

impl StatArgs {
    /// The paths named, `path` first, each once and in the order given.
    fn named(self) -> Result<Vec<String>, String> {
        let mut out: Vec<String> = Vec::new();
        for p in self.path.into_iter().chain(self.paths) {
            if p.trim().is_empty() {
                return Err("a path is empty: name each path to look at".into());
            }
            if !out.contains(&p) {
                out.push(p);
            }
        }
        match out.len() {
            0 => Err("name a path: `path`, or `paths` for several".into()),
            n if n > PATHS_MAX => Err(format!(
                "{n} paths named, and one call takes {PATHS_MAX} at most: split them over calls"
            )),
            _ => Ok(out),
        }
    }
}

impl Tool for Stat {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> &'static str {
        "What is at one or more paths, without reading them: kind, size, modified time and mode; a text file's \
         line count (counted through a cap, and said when cut); a directory's entry count and total size (a \
         bounded walk, and said when cut); and the free and total space of the filesystem. For `ls -l`, `wc -l`, \
         `du` and `df`, and to check that a path exists: a missing path is answered, not an error."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "One file or directory."},
                "paths": {
                    "type": "array",
                    "items": {"type": "string"},
                    "maxItems": PATHS_MAX,
                    "description": "Several, at most 20. Name `path` or `paths`."
                }
            },
            "additionalProperties": false
        })
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let names = parse::<StatArgs>(input)?.named()?;
        let resources: Vec<Resource> = names
            .iter()
            .map(|n| Resource {
                path: ctx.resolve(n),
                access: Access::Read,
            })
            .collect();
        let summary = match resources.as_slice() {
            [one] => format!("stat {}", one.path.display()),
            many => format!("stat {} paths", many.len()),
        };
        Ok(Plan {
            summary,
            resources,
            ..Default::default()
        })
    }
    fn run(&self, input: &Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolFailure> {
        let names = parse::<StatArgs>(input)
            .map_err(ToolFailure::new)?
            .named()
            .map_err(ToolFailure::refusal)?;
        Ok(stat_all(ctx, &names, Limits::DEFAULT))
    }
}

/// Every path, in order, one block each.
pub(crate) fn stat_all(ctx: &ToolCtx, names: &[String], lim: Limits) -> ToolOutput {
    let mut budget = lim.call_bytes;
    let (mut blocks, mut metas) = (Vec::new(), Vec::new());
    for name in names {
        let (text, meta) = stat_one(ctx, name, &lim, &mut budget);
        blocks.push(text);
        metas.push(meta);
    }
    ToolOutput {
        text: blocks.join("\n"),
        meta: json!({ "paths": metas }),
    }
}

/// One path's block and its meta.
fn stat_one(ctx: &ToolCtx, name: &str, lim: &Limits, budget: &mut u64) -> (String, Value) {
    let at = ctx.resolve(name);
    let head = sys::clean(&at.display().to_string());
    let md = match fs::symlink_metadata(&at) {
        Ok(m) => m,
        Err(e) => return unseen(&head, &e),
    };
    let kind = kind_of(md.file_type());
    let (what, mut meta) = match kind {
        "directory" => directory(&at, &ctx.floor, lim),
        "file" => file(&at, &md, lim, budget),
        other => (other_words(other).to_string(), json!({})),
    };
    meta["path"] = json!(at.to_string_lossy());
    meta["kind"] = json!(kind);
    let mut lines = vec![head, format!("  {what}")];
    lines.push(moment(&md, &mut meta));
    if let Some(l) = linked(ctx, name) {
        lines.push(l);
    }
    if let Some(l) = filesystem(&at, &mut meta) {
        lines.push(l);
    }
    (lines.join("\n"), meta)
}

/// A path that could not be examined, in words: most often it is not there, which is an answer.
fn unseen(head: &str, e: &std::io::Error) -> (String, Value) {
    let (said, missing) = match e.kind() {
        _ if names_nothing(e) => ("does not exist".to_string(), true),
        std::io::ErrorKind::PermissionDenied => {
            ("cannot be examined: permission denied".into(), false)
        }
        _ => (
            format!("cannot be examined: {}", sys::clean(&e.to_string())),
            false,
        ),
    };
    (
        format!("{head}\n  {said}"),
        json!({"path": head, "missing": missing}),
    )
}

/// What a file type is, in a word.
fn kind_of(t: fs::FileType) -> &'static str {
    match not_regular(t) {
        None => "file",
        Some("a directory") => "directory",
        Some("a FIFO") => "FIFO",
        Some("a socket") => "socket",
        Some("a character device") => "character device",
        Some("a block device") => "block device",
        // `symlink_metadata` of a resolved path is a link only when the link dangles.
        Some(_) if t.is_symlink() => "symlink",
        Some(_) => "other",
    }
}

/// A kind that is neither a file nor a directory, in words: what it is, and that it was not opened.
fn other_words(kind: &str) -> &'static str {
    match kind {
        "FIFO" => "FIFO (a named pipe; not opened)",
        "socket" => "socket (not opened)",
        "character device" => "character device (not opened)",
        "block device" => "block device (not opened)",
        "symlink" => "link whose target is not there",
        _ => "neither a file nor a directory",
    }
}

/// Seconds since the epoch of a moment, negative before it.
fn secs(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

/// The modified time and mode line, with their meta.
fn moment(md: &fs::Metadata, meta: &mut Value) -> String {
    let mode = md.permissions().mode() & 0o7777;
    meta["mode"] = json!(format!("{mode:04o}"));
    match md.modified() {
        Ok(t) => {
            let then = secs(t);
            let now = i64::try_from(theseus_protocol::time::now_unix_ms() / 1000).unwrap_or(0);
            meta["modified"] = json!(then);
            format!(
                "  modified {} ({}), mode {mode:04o}",
                sys::utc(then),
                sys::ago(now, then)
            )
        }
        Err(_) => format!("  modified time unknown, mode {mode:04o}"),
    }
}

/// When the path as named is itself a link: where it points, cut and on one line. `resolve` followed it, so the
/// block describes its target, and this says that it was reached through a link.
fn linked(ctx: &ToolCtx, name: &str) -> Option<String> {
    let named = paths::lexical(&ctx.cwd, name);
    if !fs::symlink_metadata(&named).ok()?.file_type().is_symlink() {
        return None;
    }
    let target = fs::read_link(&named).ok()?;
    let shown = sys::clean(&target.to_string_lossy());
    let (head, cut) = ctx.cut.get().head(&shown, LINK_CHARS);
    Some(format!(
        "  the path named is a link to {head}{}",
        if cut { "…" } else { "" }
    ))
}

/// The filesystem's free and total space, with their meta: of the path, or of its directory when the path is a
/// link whose target is not there.
///
/// **Asked on a probe of its own** (`sys::space_within`, two seconds): `statvfs` of a stale network mount blocks for
/// good, and the call's worker must not be the one that waits. A probe that did not answer is said, in this place; the
/// probes alive are bounded for the whole daemon (`sys::LIVE_MAX`), so a hung mount cannot leave more threads than that.
fn filesystem(at: &Path, meta: &mut Value) -> Option<String> {
    let asked = |p: &Path| sys::space_within(p, sys::SPACE_WAIT);
    let s = match asked(at) {
        Ok(s) => s,
        Err(e @ (sys::NoSpace::Slow | sys::NoSpace::Backlog)) => {
            meta["filesystem"] = json!({"error": e.to_string()});
            return Some(format!("  filesystem: space not read: {e}"));
        }
        // A link whose target is not there: its directory's filesystem.
        Err(sys::NoSpace::Failed(_)) => match at.parent().map(asked)? {
            Ok(s) => s,
            Err(e @ (sys::NoSpace::Slow | sys::NoSpace::Backlog)) => {
                meta["filesystem"] = json!({"error": e.to_string()});
                return Some(format!("  filesystem: space not read: {e}"));
            }
            Err(sys::NoSpace::Failed(_)) => return None,
        },
    };
    meta["filesystem"] = json!({"free": s.free, "total": s.total});
    Some(format!(
        "  filesystem: {} free of {}",
        sys::size(s.free),
        sys::size(s.total)
    ))
}

// ---------------------------------------------------------------- a file

/// How far a file's lines were counted.
#[derive(Debug, PartialEq, Eq)]
enum Lines {
    /// `n` lines in the `read` bytes counted; `whole` when that was all of the file.
    Text { n: u64, read: u64, whole: bool },
    /// A NUL in its head: not text, so no lines.
    Binary,
    /// The call's reading budget was spent before this file.
    Skipped,
    /// It could not be read.
    Unreadable(String),
}

/// A file's words and meta.
fn file(at: &Path, md: &fs::Metadata, lim: &Limits, budget: &mut u64) -> (String, Value) {
    let size = md.len();
    let counted = count_lines(at, size, lim, budget);
    let mut meta = json!({"bytes": size});
    let bytes = match size {
        0..=1023 => sys::size(size),
        _ => format!("{} ({} bytes)", sys::size(size), sys::grouped(size)),
    };
    let tail = match &counted {
        Lines::Text { n, whole: true, .. } => {
            meta["lines"] = json!(n);
            meta["lines_whole"] = json!(true);
            sys::count(*n, "line", "lines")
        }
        Lines::Text { n, read, .. } => {
            meta["lines"] = json!(n);
            meta["lines_whole"] = json!(false);
            format!(
                "at least {} (counted the first {} of the file)",
                sys::count(*n, "line", "lines"),
                sys::size(*read)
            )
        }
        Lines::Binary => {
            meta["binary"] = json!(true);
            "binary, so no line count".to_string()
        }
        Lines::Skipped => {
            "lines not counted (this call's reading budget is spent on earlier files)".into()
        }
        Lines::Unreadable(why) => format!("lines not counted ({})", sys::clean(why)),
    };
    (format!("file, {bytes}, {tail}"), meta)
}

/// A regular file's lines, as an editor counts them (a last line with no newline is a line), through at most
/// `lim.line_bytes` of it and what is left of the call's `budget`. It reads in blocks and never holds the file.
fn count_lines(path: &Path, size: u64, lim: &Limits, budget: &mut u64) -> Lines {
    if size == 0 {
        return Lines::Text {
            n: 0,
            read: 0,
            whole: true,
        };
    }
    let cap = lim.line_bytes.min(*budget);
    if cap == 0 {
        return Lines::Skipped;
    }
    let file = match open_regular(path, true) {
        Ok((f, _)) => f,
        Err(Unread::Io(e)) => return Lines::Unreadable(e.to_string()),
        Err(_) => return Lines::Unreadable("it is not a regular file".into()),
    };
    let mut reader = file.take(cap);
    let mut block = vec![0u8; 64 * 1024];
    let (mut newlines, mut total, mut last) = (0u64, 0u64, b'\n');
    loop {
        let n = match reader.read(&mut block) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                *budget = budget.saturating_sub(total);
                return Lines::Unreadable(e.to_string());
            }
        };
        let sniff = SNIFF_BYTES.saturating_sub(usize::try_from(total).unwrap_or(usize::MAX));
        if block[..n.min(sniff)].contains(&0) {
            *budget = budget.saturating_sub(total + n as u64);
            return Lines::Binary;
        }
        newlines += block[..n].iter().filter(|b| **b == b'\n').count() as u64;
        last = block[n - 1];
        total += n as u64;
    }
    *budget = budget.saturating_sub(total);
    Lines::Text {
        n: newlines + u64::from(total > 0 && last != b'\n'),
        read: total,
        whole: total < cap || size <= cap,
    }
}

// ---------------------------------------------------------------- a directory

/// What a bounded walk found.
#[derive(Debug, Default, PartialEq, Eq)]
struct Walked {
    /// Every file, directory and other entry under the directory, links counted and never followed.
    entries: u64,
    /// The ones directly inside it.
    direct: u64,
    /// The bytes of the regular files among them.
    bytes: u64,
    /// Entries on the gate's floor, which the walk does not count or enter.
    floor: u64,
    /// Directories it could not read.
    unreadable: u64,
    /// The walk stopped early: its limit, in words.
    stopped: Option<String>,
}

/// A directory's words and meta.
fn directory(at: &Path, floor: &[PathBuf], lim: &Limits) -> (String, Value) {
    let w = match walk(at, floor, lim) {
        Ok(w) => w,
        Err(e) => {
            let why = sys::clean(&e.to_string());
            return (
                format!("directory, cannot be read: {why}"),
                json!({"error": why}),
            );
        }
    };
    let meta = json!({
        "entries": w.entries, "direct": w.direct, "bytes": w.bytes, "whole": w.stopped.is_none(),
        "floor": w.floor, "unreadable": w.unreadable,
    });
    (directory_words(&w), meta)
}

/// What a walk says of itself.
fn directory_words(w: &Walked) -> String {
    let least = if w.stopped.is_some() { "at least " } else { "" };
    let mut said = match w.entries {
        0 => "directory, empty".to_string(),
        n => format!(
            "directory, {least}{} ({} directly inside), {least}{} in files",
            sys::count(n, "entry", "entries"),
            sys::grouped(w.direct),
            sys::size(w.bytes)
        ),
    };
    if let Some(why) = &w.stopped {
        said.push_str(&format!(
            " [the walk stopped: {why}; stat a subdirectory for its own]"
        ));
    }
    if w.floor > 0 {
        said.push_str(&format!(
            " [{} on the floor, Theseus's own state, not counted]",
            sys::count(w.floor, "entry", "entries")
        ));
    }
    if w.unreadable > 0 {
        said.push_str(&format!(
            " [{} could not be read, so what is inside is not counted]",
            sys::count(w.unreadable, "directory", "directories")
        ));
    }
    said
}

/// The walk: an explicit stack, links never followed, the floor never entered, and the limits held.
fn walk(root: &Path, floor: &[PathBuf], lim: &Limits) -> std::io::Result<Walked> {
    let started = Instant::now();
    let mut w = Walked::default();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let rd = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if depth == 0 => return Err(e),
            Err(_) => {
                w.unreadable += 1;
                continue;
            }
        };
        for entry in rd {
            let Ok(entry) = entry else {
                w.unreadable += 1;
                continue;
            };
            if let Some(why) = limit_met(&w, lim, started) {
                w.stopped = Some(why);
                return Ok(w);
            }
            let path = entry.path();
            if floor.iter().any(|f| paths::within(&path, f)) {
                w.floor += 1;
                continue;
            }
            let Ok(md) = entry.metadata() else {
                w.unreadable += 1;
                continue;
            };
            w.entries += 1;
            if depth == 0 {
                w.direct += 1;
            }
            let t = md.file_type();
            if t.is_dir() {
                stack.push((path, depth + 1));
            } else if t.is_file() {
                w.bytes = w.bytes.saturating_add(md.len());
            }
        }
    }
    Ok(w)
}

/// Whether the walk has met a limit before looking at one more entry.
fn limit_met(w: &Walked, lim: &Limits, started: Instant) -> Option<String> {
    if w.entries >= lim.entries {
        return Some(format!(
            "its limit of {} entries",
            sys::grouped(lim.entries)
        ));
    }
    // The clock is read every 256 entries: a stat is cheaper than a clock on a warm cache.
    (w.entries.is_multiple_of(256) && started.elapsed() >= lim.walk)
        .then(|| format!("its time limit of {} s", lim.walk.as_secs().max(1)))
}

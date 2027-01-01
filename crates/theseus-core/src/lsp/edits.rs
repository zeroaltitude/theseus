//! Diagnostics in edit results (L3, theseus-n88g.9): when `fs.write`,
//! `fs.edit`, `fs.patch`, or `lsp.rename` changes a file, its result carries
//! the errors the file's server now reports, so the model fixes them in its
//! next call instead of after a failed build.
//!
//! - **After the toollet**, in `toolrun`'s `run_inproc`, once its result is
//!   in hand and before its node is built: the wait is async, on the turn's
//!   task, never inside the toollet or on its core.
//! - **Each file written under a served root is announced** to its server
//!   (`file_changed`, after a sync of the other open documents), connected
//!   to if it was not, and the call waits up to `[lsp] edit_wait_ms` for that
//!   file's diagnostics. `[lsp] edit_diagnostics = false` turns the hook off.
//! - **A file in another checkout** of what a server serves (`mirror`, issue
//!   144) gets its errors the same way: that checkout's changed files, the
//!   edited one included, are laid over the server (`overlay`), its
//!   diagnostics asked for at the served path and shown at the checkout's,
//!   within the same wait, or late as below (a loading server is waited for
//!   outside the gate, then the request is bounded by the request timeout, since
//!   the gate is held while it runs). A file that cannot be laid over (a build
//!   script, a manifest, a proc-macro crate's), or one of a checkout too far
//!   from main to lay over, gets one line, once a session for that file; so
//!   does the first edit whose server is not there.
//! - **The block** follows the result's text: "Errors after this edit:",
//!   and for each file what the edit changed (`delta`, build 263): its new
//!   errors in full (at most `delta::MAX_NEW`, with a count of the rest), and
//!   the fixed and still present as counts, matched against the file's last
//!   block with lines moved by the edit; a file's first block shows its
//!   errors, then its warnings, at most [`MAX_LINES`] lines with a count of
//!   the rest, labelled a first block. Then the other files whose errors the
//!   server pushed more of during the wait, named (at most five) with their
//!   counts.
//! - **What was checked is said** (issue 162): this file, by the language server. Of a Rust file with nothing found the block
//!   never says "no errors": rust-analyzer checks no move, no borrow and no other file, and a model that read "no errors"
//!   stopped looking ([`nothing_found`]). The files an edit may have broken are asked about after it (`breaks`), and what
//!   they have comes as a late report does.
//! - **A file the bound beat is pending**: its wait goes on, and what it gets
//!   rides on the session's next result, whatever its tool (issue 143: it
//!   waited for an edit's or an `lsp.*` call's, and a model that slept, read
//!   or built never heard). One that lists the file itself
//!   (`lsp.diagnostics`) says it instead. Another edit of the same file: the
//!   newer edit's report takes the older one's place when it comes with the
//!   edit; while it is pending too, an older report that has come is said, as
//!   one of an earlier text, and never thrown away unsaid. Pending reports live
//!   in memory, best effort: a restart loses them.
//! - **The record**: the block rides in the result node, in its
//!   completion's frame, so no frame is added; the result's `meta.lsp` says
//!   what was attached, for L5 to count from the record.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::types::Diagnostic;
use theseus_lsp::{FileDiagnostics, Freshness};
use theseus_tools::ToolCtx;

use super::lang::Lang;
use super::mirror::View;
use super::readable::Readable;
use super::tools::{lines_of, place};
use super::{lock, Board, Entry, Live, LATE_WITHIN};
use crate::places::PlaceClass;
use std::sync::atomic::Ordering;

/// The tools whose success writes files, and so carries the block.
pub const EDITS: [&str; 6] = [
    "fs.write",
    "fs.edit",
    "fs.patch",
    "lsp.rename",
    "code.replace",
    crate::draft::FILES,
];

/// The longest the block is, in diagnostic lines.
pub const MAX_LINES: usize = 20;

/// The most waits a session keeps pending; past it the oldest is dropped.
pub const MAX_PENDING: usize = 32;

/// A file's wait, as its task returns it: `None` for a file that is gone.
type Wait = tokio::task::JoinHandle<Option<Result<FileDiagnostics, String>>>;

/// An edit's file the bound beat, its wait still going or its report come and
/// not yet said. In memory only, and best effort: a restart loses it (the
/// record has the edit's result, which said it was pending).
pub(super) struct Pending {
    path: PathBuf,
    /// Of the other files the edit of `path` may have broken (`breaks`), and not of `path`.
    others: bool,
    /// The edit was made in a private place.
    private: bool,
    /// The report, once it has come: `None` inside for a file that is gone.
    report: Arc<Mutex<Option<Option<File>>>>,
    waits: [tokio::task::AbortHandle; 2],
}

impl Pending {
    fn come(&self) -> bool {
        lock(&self.report).is_some()
    }

    /// How many errors the report that has come tells of, and in which files: of the edited one, those its last report did not
    /// have (`seen`), all of them where it is the first.
    fn errors(&self, seen: &super::delta::Seen) -> Vec<(PathBuf, usize)> {
        let report = lock(&self.report);
        let Some(Some(f)) = report.as_ref() else {
            return Vec::new();
        };
        match &f.got {
            Got::Diagnostics(d) if d.freshness != Freshness::Stale => {
                let n = match seen.get(&f.path) {
                    Some(b) => super::delta::delta(&b, &d.items, &f.text).new.len(),
                    None => d.errors().count(),
                };
                vec![(f.path.clone(), n)]
            }
            Got::Others(b) => b.files.iter().map(|(p, n, _)| (p.clone(), *n)).collect(),
            _ => Vec::new(),
        }
    }

    fn take(self) -> Option<File> {
        lock(&self.report).take().flatten()
    }

    fn drop_it(self) {
        for w in &self.waits {
            w.abort();
        }
    }
}

/// Each session's pending reports, oldest first.
pub(super) type Pendings = Mutex<HashMap<String, Vec<Pending>>>;

impl crate::toolrun::ToolRuntime {
    /// `run_inproc`'s hook: an edit's block onto its result's text and `meta.lsp`, and what a code tool's result says
    /// of its server. `status` is `None` for a call a cancel settled, which gets none.
    pub(crate) async fn lsp_onto(
        &self,
        tc: &crate::toolrun::TurnCtx<'_>,
        tool_use_id: &str,
        tool: &str,
        status: Option<crate::node::ResultStatus>,
        text: &mut String,
        meta: &mut Value,
    ) {
        let (Some(board), Some(status)) = (&self.lsp, status) else {
            return;
        };
        let ok = status == crate::node::ResultStatus::Ok;
        let who = Who {
            session: tc.session_id,
            private: tc.class == PlaceClass::Private,
        };
        if let Some(a) = board
            .attach_in(who, tool_use_id, tool, ok, meta, &self.ctx_in(tc))
            .await
        {
            text.push_str(&a.text);
            meta["lsp"] = a.meta;
        }
    }

    /// What came since for the session's pending files, for the result of any tool: none, nearly always. It goes past
    /// the result's own cap, so it has one of its own ([`LATE_CHARS`]), and its words, a server's, are scrubbed here as
    /// a result's are.
    pub(crate) fn lsp_late(&self, tc: &crate::toolrun::TurnCtx<'_>) -> Option<Attached> {
        let who = Who {
            session: tc.session_id,
            private: tc.class == PlaceClass::Private,
        };
        let mut a = self.lsp.as_ref()?.arrived(who, &[])?;
        a.text = bounded(&self.scrubber, &a.text);
        Some(a)
    }
}

/// A server's words for a place past every cap: scrubbed, then cut at [`LATE_CHARS`].
fn bounded(s: &crate::scrub::Scrubber, text: &str) -> String {
    let (text, _) = s.scrub(text);
    match crate::scrub::safe::head_with(&s.cuts(), &text, LATE_CHARS) {
        (_, false) => text,
        (kept, true) => format!(
            "{kept}\n…[cut at {LATE_CHARS} characters: lsp_diagnostics with a path lists a file's]"
        ),
    }
}

/// The most characters of the reports that ride on another tool's result.
pub(crate) const LATE_CHARS: usize = 6_000;

/// Whose result a report is for: the session, and whether its call was made in a private place. A shared place's edit
/// gets the errors of the files it wrote from a server connected to already, and connects to none; it is told of no
/// other file, and of no report an edit made in a private place left pending.
#[derive(Debug, Clone, Copy)]
pub struct Who<'a> {
    pub session: &'a str,
    pub private: bool,
}

/// The files an edit's result says it wrote (`meta.path`; `fs.patch`'s
/// `meta.files[].path`; `lsp.rename`'s `meta.wrote`), resolved as its call's.
pub fn written(tool: &str, meta: &Value, ctx: &ToolCtx) -> Vec<PathBuf> {
    let strs: Vec<&str> = match tool {
        "fs.write" | "fs.edit" | "code.replace" => meta
            .get("path")
            .and_then(Value::as_str)
            .into_iter()
            .collect(),
        "fs.patch" | crate::draft::FILES => meta["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f.get("path").and_then(Value::as_str))
            .collect(),
        "lsp.rename" => meta["wrote"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect(),
        _ => Vec::new(),
    };
    let mut seen = BTreeSet::new();
    strs.into_iter()
        .map(|s| ctx.resolve(s))
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

/// What the hook adds to a result: its text, and `meta.lsp`.
#[derive(Debug, Clone)]
pub struct Attached {
    pub text: String,
    pub meta: Value,
}

/// What became of one file's wait.
#[derive(Debug)]
enum Got {
    Diagnostics(FileDiagnostics),
    /// The bound ran out first.
    Pending,
    Failed(String),
    /// What the files that name what the edit changed have (`breaks`).
    Others(super::breaks::Broke),
}

#[derive(Debug)]
struct File {
    path: PathBuf,
    server: String,
    got: Got,
    /// Its server was still loading its project when this was said.
    cold: bool,
    /// The file's lines when its report came.
    text: Vec<String>,
    /// Of a text the session has edited since.
    earlier: bool,
}

impl Board {
    /// The block for a call's result, when there is one: for a successful
    /// edit, its files' diagnostics; for an edit or a code tool's call, what
    /// arrived since for the session's pending files (any other tool's result
    /// gets that after its cap: `lsp_late`).
    pub async fn attach(
        self: &Arc<Self>,
        session: &str,
        tool_use_id: &str,
        tool: &str,
        ok: bool,
        meta: &Value,
        ctx: &ToolCtx,
    ) -> Option<Attached> {
        let who = Who {
            session,
            private: true,
        };
        self.attach_in(who, tool_use_id, tool, ok, meta, ctx).await
    }

    /// [`Board::attach`] for `who`.
    pub async fn attach_in(
        self: &Arc<Self>,
        who: Who<'_>,
        tool_use_id: &str,
        tool: &str,
        ok: bool,
        meta: &Value,
        ctx: &ToolCtx,
    ) -> Option<Attached> {
        let edit = ok && EDITS.contains(&tool) && self.edit_diagnostics;
        if !edit && !tool.starts_with("lsp.") && !tool.starts_with("code.") {
            return None;
        }
        let paths = match edit {
            true => written(tool, meta, ctx),
            false => Vec::new(),
        };
        // An `lsp.diagnostics` lists its files as they are now: what
        // arrived for them since is left out, not said twice.
        let listed: Vec<PathBuf> = match tool {
            "lsp.diagnostics" => meta["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect(),
            _ => Vec::new(),
        };
        let now = match edit {
            true => {
                let r = self.readable(ctx);
                let now = self.after_edit_in(who, tool_use_id, &paths, Some(&r)).await;
                self.look_elsewhere(who, &paths, meta, &r);
                now
            }
            false => None,
        };
        let out = match (now, self.arrived(who, &listed)) {
            (now, None) => now,
            (None, Some(a)) => Some(a),
            (Some(mut n), Some(a)) => {
                n.text.push_str(&a.text);
                n.meta["arrived"] = a.meta["arrived"].clone();
                Some(n)
            }
        };
        // A read's answer from a server that still loads says so (`super::LOADING`).
        let loading = match edit {
            true => None,
            false => self.loading_note(meta),
        };
        match (out, loading) {
            (out, None) => out,
            (None, Some(l)) => Some(Attached {
                text: format!("\n{l}"),
                meta: json!({ "loading": true }),
            }),
            (Some(mut n), Some(l)) => {
                n.text = format!("\n{l}{}", n.text);
                n.meta["loading"] = json!(true);
                Some(n)
            }
        }
    }

    /// The session's pending reports that have come, each taken once, as a
    /// block, with `meta.arrived`; one for a file of `listed` (a result that
    /// lists it now) is taken unsaid.
    fn arrived(&self, who: Who<'_>, listed: &[PathBuf]) -> Option<Attached> {
        let come: Vec<Pending> = {
            let mut all = lock(&self.pending);
            let list = all.get_mut(who.session)?;
            let (come, waiting): (Vec<Pending>, Vec<Pending>) = std::mem::take(list)
                .into_iter()
                .partition(|p| p.come() && (who.private || !p.private));
            *list = waiting;
            if list.is_empty() {
                all.remove(who.session);
            }
            come
        };
        let files: Vec<File> = come
            .into_iter()
            .filter(|p| p.others || !listed.contains(&p.path))
            .filter_map(Pending::take)
            .collect();
        if files.is_empty() {
            return None;
        }
        let r = Render {
            heading: "Diagnostics that arrived since an earlier edit:",
            files: &files,
            others: &[],
            waited: Duration::ZERO,
            wait: self.edit_wait,
        };
        let a = r.with(&self.diag_seen);
        Some(Attached {
            text: a.text,
            meta: json!({ "arrived": a.meta }),
        })
    }

    /// The files each edited one may have broken, asked about in the background (`breaks`): what they have rides on the
    /// session's next result. In a private place alone, since it names files the edit did not write.
    fn look_elsewhere(
        self: &Arc<Self>,
        who: Who<'_>,
        paths: &[PathBuf],
        meta: &Value,
        r: &Readable,
    ) {
        if !who.private {
            return;
        }
        for path in paths {
            let (Some(diff), Ok(_)) = (super::breaks::diff_of(meta, path), self.serves(path))
            else {
                continue;
            };
            let report = Arc::new(Mutex::new(None));
            let (of, at) = (report.clone(), path.clone());
            let look = tokio::spawn(self.clone().broke(path.clone(), diff, r.clone()));
            let asking = look.abort_handle();
            let telling = tokio::spawn(async move {
                let found = look.await.ok().flatten();
                *lock(&of) = Some(found.map(|b| File {
                    path: at,
                    server: String::new(),
                    got: Got::Others(b),
                    cold: false,
                    text: Vec::new(),
                    earlier: false,
                }));
            });
            let p = Pending {
                path: path.clone(),
                others: true,
                private: true,
                report,
                waits: [asking, telling.abort_handle()],
            };
            let mut all = lock(&self.pending);
            let list = all.entry(who.session.to_string()).or_default();
            // A newer edit of the file: the older look was of a text that is gone.
            for old in std::mem::take(list) {
                match old.others && old.path == *path {
                    true => old.drop_it(),
                    false => list.push(old),
                }
            }
            if list.len() >= MAX_PENDING {
                list.remove(0).drop_it();
            }
            list.push(p);
        }
    }

    /// Whether a report of an edit this session made is still to be said, come or not.
    pub(crate) fn unsaid(&self, session: &str) -> bool {
        lock(&self.pending)
            .get(session)
            .is_some_and(|l| !l.is_empty())
    }

    /// Whether a report of an edit this session made is still to come.
    pub(crate) fn awaited(&self, session: &str) -> bool {
        lock(&self.pending)
            .get(session)
            .is_some_and(|l| l.iter().any(|p| !p.come()))
    }

    /// The errors of the session's edits that nobody has told it of, by file, waiting at most `within` for the reports that
    /// have not come (issue 162): what a turn asks before it ends. None is taken: they ride on its next result as ever.
    pub(crate) async fn errors_unsaid(
        &self,
        session: &str,
        within: Duration,
    ) -> Vec<(PathBuf, usize)> {
        let deadline = tokio::time::Instant::now() + within;
        while self.awaited(session) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let all = lock(&self.pending);
        let mut out: BTreeMap<PathBuf, usize> = BTreeMap::new();
        for (p, n) in all
            .get(session)
            .into_iter()
            .flatten()
            .flat_map(|p| p.errors(&self.diag_seen))
        {
            if n > 0 {
                out.insert(p, n);
            }
        }
        out.into_iter().collect()
    }

    /// Keep a wait the bound beat: its report, when it comes, is said with the session's next result. An older report of
    /// the same file that has come unsaid is kept, as one of an earlier text; an older wait still going is dropped,
    /// since this one is for the file as it is now.
    fn keep_pending(self: &Arc<Self>, who: Who<'_>, e: &Arc<Entry>, path: &Path, wait: Wait) {
        let report = Arc::new(Mutex::new(None));
        let (of, board, entry, at) = (report.clone(), self.clone(), e.clone(), path.to_path_buf());
        let asking = wait.abort_handle();
        let telling = tokio::spawn(async move {
            let got = match wait.await {
                Ok(None) => None,
                Ok(Some(Ok(d))) => Some(Got::Diagnostics(d)),
                Ok(Some(Err(why))) => Some(Got::Failed(why)),
                Err(join) => Some(Got::Failed(join.to_string())),
            };
            let file = match got {
                Some(got) => Some(board.file(&entry, at, got).await),
                None => None,
            };
            *lock(&of) = Some(file);
        });
        let mut all = lock(&self.pending);
        let list = all.entry(who.session.to_string()).or_default();
        for old in std::mem::take(list) {
            if old.path != path || old.others {
                list.push(old);
            } else if old.come() {
                if let Some(Some(f)) = lock(&old.report).as_mut() {
                    f.earlier = true;
                }
                list.push(old);
            } else {
                old.drop_it();
            }
        }
        if list.len() >= MAX_PENDING {
            list.remove(0).drop_it();
        }
        list.push(Pending {
            path: path.to_path_buf(),
            others: false,
            private: who.private,
            report,
            waits: [asking, telling.abort_handle()],
        });
    }

    /// How many reports the session has pending, come or not: for a test's words.
    #[cfg(test)]
    pub(crate) fn pending_count(&self, session: &str) -> String {
        let all = lock(&self.pending);
        let list = all.get(session);
        let n = list.map_or(0, Vec::len);
        let come = list.map_or(0, |l| l.iter().filter(|p| p.come()).count());
        format!("{n} pending, {come} come")
    }

    /// The edit's own report of `path` came with it: every older one of that file has been answered.
    fn replaced(&self, session: &str, path: &Path) {
        let mut all = lock(&self.pending);
        let Some(list) = all.get_mut(session) else {
            return;
        };
        for old in std::mem::take(list) {
            match old.path == path && !old.others {
                true => old.drop_it(),
                false => list.push(old),
            }
        }
        if list.is_empty() {
            all.remove(session);
        }
    }

    /// What became of a file's wait, with the file's text now.
    async fn file(&self, e: &Entry, path: PathBuf, got: Got) -> File {
        let text = match got {
            Got::Diagnostics(_) => lines_of(&path).await,
            _ => Vec::new(),
        };
        let up = self.up_for(e);
        File {
            server: e.name.clone(),
            cold: up.is_some_and(|l| !l.is_ready()),
            path,
            got,
            text,
            earlier: false,
        }
    }

    /// The connection to `e`'s server, if there is one.
    pub(super) fn up_for(&self, e: &Entry) -> Option<Arc<Live>> {
        self.up().into_iter().find(|l| l.server() == e.name)
    }

    /// One file's wait, a task of its own: its server connected to, the
    /// file announced, then its diagnostics within the request timeout, or,
    /// from a server that still loads its project, whenever that is done
    /// (within [`LATE_WITHIN`]). The edit waits on it within its bound; past
    /// that, it goes on as a pending wait.
    /// With `only`, that connection is asked and none is made (a shared place's edit).
    fn wait_for(self: &Arc<Self>, e: &Arc<Entry>, path: PathBuf, only: Option<Arc<Live>>) -> Wait {
        let (board, e) = (self.clone(), e.clone());
        tokio::spawn(async move {
            let live = match only {
                Some(l) => Ok(l),
                None => board.live(&e).await,
            };
            let live = match live {
                Ok(l) => l,
                Err(why) => return Some(Err(why)),
            };
            let _ = live.client.file_changed(&path).await;
            if tokio::fs::metadata(&path).await.is_err() {
                return None;
            }
            // A loading server is waited for outside the gate; the request is then bounded as any other (review r1, S7).
            if !live.is_ready() {
                let _ = live.client.wait_ready(LATE_WITHIN).await;
            }
            let bound = board.timeout;
            // Asked with nothing of another checkout laid over (issue 144).
            let _held = match board.hold(&live, &Default::default()).await {
                Ok(h) => h,
                Err(why) => return Some(Err(why)),
            };
            let mut got = board
                .call_within(
                    &live,
                    "textDocument/diagnostic",
                    bound,
                    live.client.diagnostics(&path, bound),
                )
                .await;
            if let Ok(d) = &mut got {
                board.parted(&live, &View::Own, &path, d).await;
            }
            Some(got)
        })
    }

    /// The files of an edit by the server that reads them: those under its own root, and those of other checkouts of
    /// what it serves (laid over for their wait, issue 144).
    fn targets(&self, paths: &[PathBuf]) -> (Groups, Vec<(Arc<Entry>, PathBuf)>) {
        let mut groups = Groups::new();
        let mut laid = Vec::new();
        for p in paths {
            let Ok(s) = self.serves(p) else { continue };
            if s.mirror.is_some() {
                laid.push((s.entry, p.clone()));
                continue;
            }
            let g = groups.entry(s.entry.name.clone());
            g.or_insert_with(|| (s.entry, Vec::new())).1.push(p.clone());
        }
        (groups, laid)
    }

    /// One file of another checkout's wait, a task of its own (issue 144): its checkout's changed files laid over the
    /// server, the edited one's text among them, then its diagnostics at the served path within the request timeout,
    /// the gate held until then. With `only`, a server already connected to is asked and none is connected to (a shared
    /// place's edit). A file that cannot be laid over fails in one line.
    fn wait_laid(self: &Arc<Self>, e: &Arc<Entry>, path: PathBuf, private: bool) -> Wait {
        let (board, e) = (self.clone(), e.clone());
        tokio::spawn(async move {
            if tokio::fs::metadata(&path).await.is_err() {
                return None;
            }
            // Judged first: a file that cannot be laid over, or one of a checkout that is not laid over and differs, is
            // said with no connection made.
            let mut known = match board.known(&path).await {
                Ok(k) => k,
                Err(why) => return Some(Err(why)),
            };
            let live = match (private, board.up_for(&e)) {
                (_, Some(l)) => l,
                (true, None) => match board.live(&e).await {
                    Ok(l) => l,
                    Err(why) => return Some(Err(why)),
                },
                (false, None) => return Some(Err(format!("{} is not connected", e.name))),
            };
            // A server still loading its project is waited for first, outside the gate (issue 140: the first edit's
            // errors come late, never not at all), and the checkout is judged again as it is then; the gate is then
            // held for the request alone.
            if !live.is_ready() {
                let _ = live.client.wait_ready(LATE_WITHIN).await;
                known = match board.known(&path).await {
                    Ok(k) => k,
                    Err(why) => return Some(Err(why)),
                };
            }
            let at = match board.reached(known).await {
                Ok(a) => a,
                Err(why) => return Some(Err(why)),
            };
            let bound = board.timeout;
            let mut got = board
                .call_within(
                    &at.live,
                    "textDocument/diagnostic",
                    bound,
                    at.live.client.diagnostics(&at.ask, bound),
                )
                .await;
            // Of the text the server was given, still the file's.
            if let Err(why) = at.still(None).await {
                return Some(Err(why));
            }
            if let Ok(d) = &mut got {
                board.parted(&at.live, &at.view, &at.ask, d).await;
            }
            Some(got)
        })
    }

    /// Whether `session` is told of `what` (a checkout, a server's address) for the first time.
    fn first_time(&self, session: &str, what: &Path) -> bool {
        lock(&self.no_reports).insert((session.to_string(), what.to_path_buf()))
    }

    /// Announce each file to its root's server, wait within the edit bound
    /// for its diagnostics, and render them.
    pub async fn after_edit(
        self: &Arc<Self>,
        session: &str,
        tool_use_id: &str,
        paths: &[PathBuf],
    ) -> Option<Attached> {
        let who = Who {
            session,
            private: true,
        };
        self.after_edit_in(who, tool_use_id, paths, None).await
    }

    /// [`Board::after_edit`] for `who`, whose session reads by `r`.
    async fn after_edit_in(
        self: &Arc<Self>,
        who: Who<'_>,
        tool_use_id: &str,
        paths: &[PathBuf],
        r: Option<&Readable>,
    ) -> Option<Attached> {
        let session = who.session;
        let start = tokio::time::Instant::now();
        let deadline = start + self.edit_wait;
        let (groups, laid) = self.targets(paths);
        let mut told = Vec::new();
        let mut waits = Vec::new();
        for (e, file) in laid {
            let wait = self.wait_laid(&e, file.clone(), who.private);
            waits.push((e, file, wait));
        }
        let mut before = Vec::new();
        for (e, files) in groups.values() {
            let up = self.up_for(e);
            // A shared place's edit connects to nothing; nor does an edit to a hub's Rust server, which only a question
            // starts (review r1, B2: an edit alone would have the hub start a server on whatever it wrote). A Python or
            // TypeScript one is started by an edit too (issue 154): it runs nothing of a project's, and is up in
            // milliseconds.
            let connects = who.private && (e.hub.is_none() || Lang::of(e) != Lang::Rust);
            if up.is_none() && !connects {
                continue;
            }
            let was = up
                .as_ref()
                .map(|l| l.client.pushed_errors())
                .unwrap_or_default();
            before.push((e.clone(), was, files.clone()));
            // The other open documents first, so what the server says of
            // them during the wait is counted.
            if let Some(live) = &up {
                let _ = live.client.sync_disk().await;
            }
            let only = up.filter(|_| !connects);
            for file in files {
                let wait = self.wait_for(e, file.clone(), only.clone());
                waits.push((e.clone(), file.clone(), wait));
            }
        }
        let mut files = Vec::new();
        for (e, path, mut task) in waits {
            let got = match tokio::time::timeout_at(deadline, &mut task).await {
                Ok(Ok(None)) => continue,
                Ok(Ok(Some(Ok(d)))) => Got::Diagnostics(d),
                // A folder the hub serves nothing for is no news after an edit: health has it.
                Ok(Ok(Some(Err(_)))) if e.hub.is_some() && self.up_for(&e).is_none() => continue,
                // A server that is not there is said once a session, not after every edit.
                Ok(Ok(Some(Err(_))))
                    if self.up_for(&e).is_none() && !self.first_time(session, &e.address) =>
                {
                    continue
                }
                // Neither is a shared place's edit in a checkout no question has connected to.
                Ok(Ok(Some(Err(_)))) if !who.private && self.up_for(&e).is_none() => continue,
                // A file of another checkout that cannot be laid over: said once a session for that file.
                Ok(Ok(Some(Err(why))))
                    if why.contains("is never given such a file")
                        || why.contains("is not the same file as in") =>
                {
                    if who.private && self.first_time(session, &path) {
                        told.push(format!("[no error reports for this file: {why}]"));
                    }
                    continue;
                }
                Ok(Ok(Some(Err(why)))) => Got::Failed(why),
                Ok(Err(join)) => Got::Failed(join.to_string()),
                Err(_) => Got::Pending,
            };
            self.bind(task.id(), tool_use_id);
            match got {
                Got::Pending => self.keep_pending(who, &e, &path, task),
                _ => self.replaced(session, &path),
            }
            files.push(self.file(&e, path, got).await);
        }
        let block = match files.is_empty() {
            true => None,
            false => Some(self.block(who, &files, &before, start.elapsed(), r)),
        };
        match (block, told.is_empty()) {
            (b, true) => b,
            (b, false) => {
                let mut a = b.unwrap_or(Attached {
                    text: String::new(),
                    meta: json!({}),
                });
                a.text = format!("\n{}{}", told.join("\n"), a.text);
                a.meta["no_reports"] = json!(told.len());
                Some(a)
            }
        }
    }

    /// An edit's block, with the errors that rose in other files since `before`.
    fn block(
        &self,
        who: Who<'_>,
        files: &[File],
        before: &[Before],
        waited: Duration,
        r: Option<&Readable>,
    ) -> Attached {
        let mut others = Vec::new();
        for (e, was, edited) in before {
            if let Some(live) = self.up_for(e) {
                others.extend(new_errors(
                    was,
                    &live.client.pushed_errors(),
                    &live.client,
                    edited,
                ));
                live.edit_blocks.fetch_add(1, Ordering::SeqCst);
            }
        }
        // The server sees its whole project: a file this session may not read is not named, nor any in a shared place, nor
        // one that holds another checkout's text now (review r1, S3).
        let held = |p: &PathBuf| self.up().iter().any(|l| l.client.is_held(p));
        others.retain(|(p, _)| who.private && !held(p) && r.is_none_or(|r| r.may(p).is_some()));
        let r = Render {
            heading: "Errors after this edit:",
            files,
            others: &others,
            waited,
            wait: self.edit_wait,
        };
        r.with(&self.diag_seen)
    }
}

/// An edit's files under served roots, by the server that reads them.
type Groups = BTreeMap<String, (Arc<Entry>, Vec<PathBuf>)>;

/// A server an edit announces files to: its pushed errors by document before, and the files.
type Before = (Arc<Entry>, BTreeMap<String, usize>, Vec<PathBuf>);

/// The documents other than `edited` whose pushed errors rose since
/// `before`: each, with its rise.
fn new_errors(
    before: &BTreeMap<String, usize>,
    after: &BTreeMap<String, usize>,
    client: &theseus_lsp::Client,
    edited: &[PathBuf],
) -> Vec<(PathBuf, usize)> {
    let edited: BTreeSet<String> = edited.iter().filter_map(|p| client.uri(p).ok()).collect();
    after
        .iter()
        .filter(|(u, _)| !edited.contains(*u))
        .map(|(u, n)| (u, n.saturating_sub(before.get(u).copied().unwrap_or(0))))
        .filter(|(_, n)| *n > 0)
        .map(|(u, n)| {
            (
                theseus_lsp::uri::to_path(u).unwrap_or_else(|| PathBuf::from(u)),
                n,
            )
        })
        .collect()
}

fn freshness(got: &Got) -> &'static str {
    match got {
        Got::Diagnostics(d) => match d.freshness {
            Freshness::Pulled => "pulled",
            Freshness::Pushed => "pushed",
            Freshness::Stale => "stale",
        },
        Got::Pending => "pending",
        Got::Failed(_) => "failed",
        Got::Others(_) => "others",
    }
}

/// What is said of a file nothing was found in: what was checked, by whom, and for Rust what was not. rust-analyzer finds
/// a wrong type and a missing argument, and no moved value and no borrow: for those there is only a build. The servers of the other languages are those languages' own checkers.
pub(super) fn nothing_found(path: &Path) -> &'static str {
    match theseus_lsp::language_id(path) {
        "rust" => {
            "nothing found in this file by the language server (it is not the compiler and misses some errors, a moved value \
             or a borrow among them: build to know)"
        }
        _ => "no errors in this file",
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A file's errors, then its warnings: what the block shows of it.
fn shown(items: &[Diagnostic]) -> Vec<&Diagnostic> {
    let warning = |d: &&Diagnostic| d.severity == Some(theseus_lsp::types::Severity::WARNING);
    let errors = items.iter().filter(|d| d.is_error());
    errors.chain(items.iter().filter(warning)).collect()
}

/// A block to be rendered against the files' last blocks ([`Render::with`]).
struct Render<'a> {
    heading: &'a str,
    files: &'a [File],
    others: &'a [(PathBuf, usize)],
    waited: Duration,
    wait: Duration,
}

/// What the block says of one file, and counts for `meta.lsp`.
#[derive(Default)]
struct Told {
    lines: Vec<String>,
    shown: usize,
    errors_shown: usize,
    hidden: usize,
    baseline: bool,
    each: Value,
}

impl Render<'_> {
    /// The block, and `meta.lsp`: each file's errors against its last block
    /// in `seen` (`delta`), which then holds this one.
    fn with(self, seen: &super::delta::Seen) -> Attached {
        let mut out = vec![String::new(), self.heading.to_string()];
        let (mut errors_all, mut errors_shown, mut warnings_all) = (0, 0, 0);
        let (mut lines, mut hidden, mut baseline) = (0, 0, false);
        let mut each = Vec::new();
        for f in self.files {
            let t = self.file(f, seen, lines);
            if let Got::Diagnostics(d) = &f.got {
                errors_all += d.errors().count();
                warnings_all += d.items.iter().filter(|x| is_warning(x)).count();
            }
            out.extend(t.lines);
            lines += t.shown;
            errors_shown += t.errors_shown;
            hidden += t.hidden;
            baseline |= t.baseline;
            each.push(t.each);
        }
        if hidden > 0 {
            out.push(format!(
                "…[{hidden} more not shown: lsp_diagnostics with a path lists a file's]"
            ));
        }
        let others: usize = self.others.iter().map(|(_, n)| n).sum();
        if others > 0 {
            out.push(other_files(self.others, others));
        }
        if baseline {
            out.push("(a first block: later edits show what changed)".into());
        }
        let first = self
            .files
            .first()
            .map(|f| f.server.clone())
            .unwrap_or_default();
        let fresh: BTreeSet<&str> = self.files.iter().map(|f| freshness(&f.got)).collect();
        let meta = json!({
            "server": first,
            "freshness": match fresh.len() { 1 => fresh.first().copied().unwrap_or(""), _ => "mixed" },
            "errors": errors_all,
            "errors_shown": errors_shown,
            "warnings": warnings_all,
            "other_errors": others,
            "other_files": self.others.iter().take(MAX_OTHER_FILES)
                .map(|(p, n)| json!({"path": p, "errors": n})).collect::<Vec<_>>(),
            "waited_ms": self.waited.as_millis() as u64,
            "files": each,
        });
        Attached {
            text: out.join("\n"),
            meta,
        }
    }

    /// One file's lines: pending, failed, its first block (every error then
    /// warning, within the block's [`MAX_LINES`]), or what changed since its
    /// last (the new errors, at most `delta::MAX_NEW`, and counts).
    fn file(&self, f: &File, seen: &super::delta::Seen, used: usize) -> Told {
        let name = f.path.display();
        let mut t = Told {
            each: json!({"path": f.path, "server": f.server, "freshness": freshness(&f.got),
                "errors": 0, "warnings": 0}),
            ..Told::default()
        };
        let d = match &f.got {
            Got::Pending if f.cold => {
                t.lines.push(format!(
                    "{name}: pending: {} is still loading its project; its diagnostics for this file \
                     follow on a later tool result of this session",
                    f.server
                ));
                return t;
            }
            Got::Pending => {
                t.lines.push(format!(
                    "{name}: pending: {} had not answered for it within {} ms; what it reports \
                     rides on this session's next tool result",
                    f.server,
                    self.wait.as_millis()
                ));
                return t;
            }
            Got::Failed(why) => {
                t.lines.push(format!("{name}: {} failed: {why}", f.server));
                return t;
            }
            Got::Others(b) => {
                t.each["errors"] = json!(b.errors());
                t.each["looked"] = json!(b.looked);
                t.lines.extend(b.lines());
                return t;
            }
            Got::Diagnostics(d) => d,
        };
        let (errors, warnings) = (
            d.errors().count(),
            d.items.iter().filter(|x| is_warning(x)).count(),
        );
        t.each["errors"] = json!(errors);
        t.each["warnings"] = json!(warnings);
        let note = match (f.cold, f.earlier) {
            (true, _) => " (index still loading: answers may be partial)",
            (_, true) => " (of its text before your last edit)",
            _ => "",
        };
        let mut head = match errors {
            0 => nothing_found(&f.path).to_string(),
            n => plural(n, "error", "errors"),
        };
        if warnings > 0 {
            head.push_str(&format!(", {}", plural(warnings, "warning", "warnings")));
        }
        // Nobody answered for this text: that is not "no errors", nothing is fixed by it, and the next report is told
        // against the last one that did come.
        if d.freshness == Freshness::Stale {
            let last = match shown(&d.items).len() {
                0 => String::new(),
                n if errors == 0 => {
                    format!("; the last it told: {}", plural(n, "warning", "warnings"))
                }
                _ => format!("; the last it told: {head}"),
            };
            let why = format!(
                "{name}: errors not known: {} had not answered for this text in time (lsp_diagnostics asks again)",
                f.server
            );
            first_block(&mut t, f, d, used, &format!("{why}{last}"));
            t.lines.extend(d.aside.iter().map(|a| format!("  {a}")));
            (t.baseline, t.each["baseline"]) = (false, json!(false));
            return t;
        }
        let head = format!("{name} ({}): {head}", f.server);
        // A report of an earlier text is said whole, and no later one is told against it.
        if f.earlier {
            first_block(&mut t, f, d, used, &format!("{head}{note}"));
            t.lines.extend(d.aside.iter().map(|a| format!("  {a}")));
            t.baseline = false;
            return t;
        }
        let before = seen.get(&f.path);
        // Said once for as long as it stays the same.
        let told = before.as_ref().and_then(|b| b.aside.clone());
        seen.put(
            &f.path,
            super::delta::Snapshot {
                errors: d.errors().cloned().collect(),
                lines: f.text.clone(),
                aside: d.aside.clone(),
            },
        );
        match before {
            None => first_block(&mut t, f, d, used, &format!("{head}{note}")),
            Some(before) => changed(&mut t, f, d, &before, &head, note),
        }
        if told != d.aside {
            t.lines.extend(d.aside.iter().map(|a| format!("  {a}")));
        }
        t
    }
}

/// A file's first block: every error then warning, within the block's
/// [`MAX_LINES`] (`used` already), labelled a baseline.
fn first_block(t: &mut Told, f: &File, d: &FileDiagnostics, used: usize, head: &str) {
    t.baseline = d.errors().count() > 0;
    t.each["baseline"] = json!(true);
    t.lines.push(head.to_string());
    for item in shown(&d.items) {
        if used + t.shown >= MAX_LINES {
            t.hidden += 1;
            continue;
        }
        t.shown += 1;
        t.errors_shown += usize::from(item.is_error());
        t.lines.push(line(&f.path, item, &f.text));
    }
}

/// What changed since the file's last block: the counts on its line, then
/// the new errors, at most `delta::MAX_NEW`.
fn changed(
    t: &mut Told,
    f: &File,
    d: &FileDiagnostics,
    before: &super::delta::Snapshot,
    head: &str,
    note: &str,
) {
    let delta = super::delta::delta(before, &d.items, &f.text);
    t.each["new"] = json!(delta.new.len());
    t.each["fixed"] = json!(delta.fixed);
    t.each["still"] = json!(delta.still);
    let counts: Vec<String> = [
        (delta.new.len(), "new"),
        (delta.fixed, "fixed"),
        (delta.still, "still present"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    let counts = match counts.is_empty() {
        true => String::new(),
        false => format!("; {}", counts.join(", ")),
    };
    t.lines.push(format!("{head}{counts}{note}"));
    for item in delta.new.iter().take(super::delta::MAX_NEW) {
        t.shown += 1;
        t.errors_shown += 1;
        t.lines.push(line(&f.path, item, &f.text));
    }
    if delta.new.len() > super::delta::MAX_NEW {
        t.lines.push(format!(
            "  …[{} more new errors not shown: lsp_diagnostics with its path lists them]",
            delta.new.len() - super::delta::MAX_NEW
        ));
    }
}

fn is_warning(d: &Diagnostic) -> bool {
    d.severity == Some(theseus_lsp::types::Severity::WARNING)
}

/// The most other files a block names.
const MAX_OTHER_FILES: usize = 5;

/// "Other files: N new errors, in a (2), b (1)": the files named, at most
/// [`MAX_OTHER_FILES`], with the count of the rest.
fn other_files(others: &[(PathBuf, usize)], total: usize) -> String {
    let named: Vec<String> = others
        .iter()
        .take(MAX_OTHER_FILES)
        .map(|(p, n)| format!("{} ({n})", p.display()))
        .collect();
    let more = match others.len().saturating_sub(MAX_OTHER_FILES) {
        0 => String::new(),
        n => format!(", and {}", plural(n, "more file", "more files")),
    };
    format!(
        "Other files: {total} new {} during this edit, in {}{more}.",
        if total == 1 { "error" } else { "errors" },
        named.join(", ")
    )
}

/// `  path:line:col error [code]: message (source)`.
fn line(path: &Path, item: &Diagnostic, text: &[String]) -> String {
    let sev = item.severity.map_or("error", |s| s.name());
    let code = item
        .code_text()
        .map(|c| format!(" [{c}]"))
        .unwrap_or_default();
    let src = item
        .source
        .as_deref()
        .map(|s| format!(" ({s})"))
        .unwrap_or_default();
    format!(
        "  {} {sev}{code}: {}{src}",
        place(path, &item.range, text),
        item.message
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diag(line: u32, severity: u8, message: &str) -> Diagnostic {
        serde_json::from_value(json!({
            "range": {"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}},
            "severity": severity, "message": message,
        }))
        .unwrap()
    }

    /// Errors first, then warnings; hints and notes are left out; past
    /// twenty lines, a count of the rest.
    #[test]
    fn the_block_shows_errors_first_and_is_capped() {
        let mut items = vec![diag(0, 2, "a warning"), diag(1, 4, "a hint")];
        items.extend((0..25).map(|i| diag(i, 1, "an error")));
        let d = FileDiagnostics {
            uri: "file:///w/a.py".into(),
            version: 2,
            items,
            freshness: Freshness::Pushed,
            waited: Duration::from_millis(3),
            aside: None,
        };
        let files = [File {
            path: PathBuf::from("/w/a.py"),
            server: "ty".into(),
            got: Got::Diagnostics(d),
            cold: false,
            text: Vec::new(),
            earlier: false,
        }];
        let wait = Duration::from_millis(1500);
        let heading = "Errors after this edit:";
        let others = [(PathBuf::from("/w/b.py"), 2)];
        let seen = crate::lsp::delta::Seen::default();
        let a = Render {
            heading,
            files: &files,
            others: &others,
            waited: Duration::from_millis(3),
            wait,
        }
        .with(&seen);
        let lines: Vec<&str> = a.text.lines().collect();
        assert_eq!(lines[1], "Errors after this edit:");
        assert_eq!(lines[2], "/w/a.py (ty): 25 errors, 1 warning");
        let shown: Vec<&&str> = lines.iter().filter(|l| l.starts_with("  ")).collect();
        assert_eq!(shown.len(), MAX_LINES);
        assert!(
            shown.iter().all(|l| l.contains(" error: an error")),
            "{}",
            a.text
        );
        assert!(!a.text.contains("hint"));
        assert!(a.text.contains("…[6 more not shown"), "{}", a.text);
        assert!(a.text.contains("Other files: 2 new errors"), "{}", a.text);
        assert_eq!(a.meta["errors"], 25);
        assert_eq!(a.meta["errors_shown"], 20);
        assert_eq!(a.meta["other_errors"], 2);
        assert_eq!(a.meta["freshness"], "pushed");
    }

    #[test]
    fn late_words_are_scrubbed_and_cut() {
        let s = crate::scrub::Scrubber::with_values(vec![(
            "harbor-lantern-4711".into(),
            "lantern".into(),
        )]);
        let said = bounded(&s, "error: found \"harbor-lantern-4711\" here");
        assert!(
            !said.contains("4711") && said.contains("error: found"),
            "{said}"
        );
        let long = bounded(&s, &"x".repeat(LATE_CHARS * 3));
        assert!(long.chars().count() < LATE_CHARS + 120, "{}", long.len());
        assert!(long.contains("…[cut at 6000 characters"));
    }

    /// The files an edit wrote, from its meta, each once.
    #[test]
    fn an_edits_files_are_read_from_its_meta() {
        let ctx = ToolCtx::for_tests(Path::new("/w"));
        assert_eq!(
            written("fs.edit", &json!({"path": "/w/a.py"}), &ctx),
            [PathBuf::from("/w/a.py")]
        );
        let patch = json!({"files": [{"path": "/w/a.py"}, {"path": "/w/b.py", "deleted": true}, {"path": "/w/a.py"}]});
        assert_eq!(
            written("fs.patch", &patch, &ctx),
            [PathBuf::from("/w/a.py"), PathBuf::from("/w/b.py")]
        );
        assert_eq!(
            written("lsp.rename", &json!({"wrote": ["/w/c.rs"]}), &ctx),
            [PathBuf::from("/w/c.rs")]
        );
        assert!(written("fs.read", &json!({"path": "/w/a.py"}), &ctx).is_empty());
    }

    /// A server that did not answer in time says neither "no errors" nor "fixed", and the next report is told against
    /// the last one it did give (issue 154).
    #[test]
    fn a_report_that_never_came_is_not_a_clean_one() {
        let seen = crate::lsp::delta::Seen::default();
        let told = |freshness, items: Vec<Diagnostic>| {
            let files = [File {
                path: PathBuf::from("/w/a.py"),
                server: "ty".into(),
                got: Got::Diagnostics(FileDiagnostics {
                    uri: "file:///w/a.py".into(),
                    version: 2,
                    items,
                    freshness,
                    waited: Duration::ZERO,
                    aside: None,
                }),
                cold: false,
                text: vec!["n: int = 'one'".into()],
                earlier: false,
            }];
            let r = Render {
                heading: "Errors after this edit:",
                files: &files,
                others: &[],
                waited: Duration::ZERO,
                wait: Duration::ZERO,
            };
            r.with(&seen).text
        };
        let one = || vec![diag(0, 1, "not an int")];
        assert!(told(Freshness::Pulled, one()).contains(": 1 error"));
        let none = told(Freshness::Stale, Vec::new());
        assert!(none.contains("errors not known"), "{none}");
        assert!(
            !none.contains("no errors") && !none.contains("fixed"),
            "{none}"
        );
        let last = told(Freshness::Stale, one());
        assert!(
            last.contains("errors not known") && last.contains("the last it told: 1 error"),
            "{last}"
        );
        // A warning, or a hint, is no word on the errors either (review r8).
        let warned = told(Freshness::Stale, vec![diag(0, 2, "unused")]);
        assert!(
            warned.contains("the last it told: 1 warning") && warned.contains("unused"),
            "{warned}"
        );
        let hinted = told(Freshness::Stale, vec![diag(0, 4, "a hint")]);
        for s in [&last, &warned, &hinted] {
            assert!(
                !s.contains("no errors") && !s.contains("fixed") && !s.contains("first block"),
                "{s}"
            );
        }
        let next = told(Freshness::Pulled, one());
        assert!(
            next.contains("1 still present") && !next.contains("new"),
            "{next}"
        );
        // Of a Rust file it is said what was checked, and never that there are none (issue 162).
        for (path, denies) in [("/w/a.rs", false), ("/w/a.ts", true)] {
            let said = nothing_found(Path::new(path));
            assert_eq!(said.contains("no error"), denies, "{said}");
        }
        assert!(nothing_found(Path::new("/w/a.rs")).contains("build to know"));
        let clean = told(Freshness::Pulled, Vec::new());
        assert!(clean.contains("no errors in this file; 1 fixed"), "{clean}");
    }
}

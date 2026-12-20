//! Diagnostics in edit results (L3, theseus-n88g.9): when `fs.write`,
//! `fs.edit`, `fs.patch`, or `lsp.rename` changes a file, its result carries
//! the errors the file's server now reports, so the model fixes them in its
//! next call instead of after a failed build.
//!
//! - **After the toollet**, in `toolrun`'s `run_inproc`, once its result is
//!   in hand and before its node is built: the wait is async, on the turn's
//!   task, never inside the toollet or on its core.
//! - **Each file written is announced** to the server for its root
//!   (`file_changed`, after a sync of the other open documents), and the call
//!   waits up to `[lsp] edit_wait_ms` for that file's diagnostics. Only
//!   where a server for that root is up already, or where its
//!   `start_on_edit` is on: that start is judged at `proc.run`'s posture at
//!   the gate ([`gate`]), as L2's starts are. `[lsp] edit_diagnostics = false`
//!   turns the hook off.
//! - **The block** follows the result's text: "Errors after this edit:",
//!   and for each file what the edit changed (`delta`, build 263): its new
//!   errors in full (at most `delta::MAX_NEW`, with a count of the rest), and
//!   the fixed and still present as counts, matched against the file's last
//!   block with lines moved by the edit; a file's first block shows its
//!   errors, then its warnings, at most [`MAX_LINES`] lines with a count of
//!   the rest, labelled a first block. Then the other files whose errors the
//!   server pushed more of during the wait, named (at most five) with their
//!   counts. A file the bound beat is said
//!   to be pending: its wait goes on, and what it gets rides on the
//!   session's next edit or `lsp.*` result ("Diagnostics that arrived since
//!   an earlier edit:"), except an `lsp.diagnostics` result that lists the
//!   file itself (theseus-ext.12), which would say it twice. Pending waits
//!   live in memory, best effort: a restart loses them, and a later edit of
//!   the file supersedes its own.
//! - **The record**: the block rides in the result node, in its
//!   completion's frame, so no frame is added; the result's `meta.lsp` says
//!   what was attached, for L5 to count from the record.
//! - **Server starts stay gated**: a shared place may read diagnostics from
//!   a server already running for its root, but its edit starts none.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::types::Diagnostic;
use theseus_lsp::{FileDiagnostics, Freshness};
use theseus_tools::ToolCtx;

use super::tools::{lines_of, place};
use super::{lock, Board, Key, Live, Spec};
use crate::policy::Decision;
use crate::toolrun::ToolRuntime;
use std::sync::atomic::Ordering;
use theseus_tools::{Access, Plan, Tool};

/// The tools whose success writes files, and so carries the block.
pub const EDITS: [&str; 5] = [
    "fs.write",
    "fs.edit",
    "fs.patch",
    "lsp.rename",
    "code.replace",
];

/// The longest the block is, in diagnostic lines.
pub const MAX_LINES: usize = 20;

/// The most waits a session keeps pending; past it the oldest is dropped.
pub const MAX_PENDING: usize = 32;

/// A file's wait, as its task returns it: `None` for a file that is gone.
type Wait = tokio::task::JoinHandle<Option<Result<FileDiagnostics, String>>>;

/// An edit's file the bound beat, its wait still going. In memory only,
/// and best effort: a restart loses it (the record has the edit's result,
/// which said it was pending).
pub(super) struct Pending {
    path: PathBuf,
    server: String,
    wait: Wait,
}

/// The files of one server and root, the server when it is up, and where a self tree's starts
/// (`self_build`).
type Group = (
    Spec,
    Option<Arc<Live>>,
    Vec<PathBuf>,
    Option<super::self_build::Placed>,
);

/// A self tree's files whose server is not up: its key, its spec, the files.
type Own = Vec<(Key, Spec, Vec<PathBuf>)>;

/// Each session's pending waits, oldest first.
pub(super) type Pendings = Mutex<HashMap<String, Vec<Pending>>>;

impl crate::toolrun::ToolRuntime {
    /// `run_inproc`'s hook: the block (and what arrived since for the
    /// session's pending files) onto a result's text and `meta.lsp`,
    /// without starting a server in a shared place. `status` is `None` for a
    /// call a cancel settled, which gets none.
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
        let own = Some(tool)
            .filter(|t| EDITS.contains(t))
            .and_then(|_| crate::rsi::own_tree::of(self, tc.session_id));
        if let Some(a) = board
            .attach_in(
                Who {
                    session: tc.session_id,
                    own: own.as_deref(),
                    start: tc.class == crate::places::PlaceClass::Private,
                },
                tool_use_id,
                tool,
                ok,
                meta,
                &self.ctx,
            )
            .await
        {
            text.push_str(&a.text);
            meta["lsp"] = a.meta;
        }
    }
}

/// The gate's step for an edit (L3), after the call's own order: an edit
/// that would start its file's server (`start_on_edit`, none started for
/// that root yet) is judged at `proc.run`'s posture for the server's argv
/// too, the stricter winning, as L2's starts are. Never in a shared place,
/// whose edits start nothing; `lsp.rename` is L2's. A self session's edit in
/// its own tree (`own`) starts no server and so judges none: see [`in_tree`].
pub(crate) fn gate(
    rt: &ToolRuntime,
    class: crate::places::PlaceClass,
    tool: &dyn Tool,
    plan: &Plan,
    own: Option<&Path>,
    d: Decision,
) -> Decision {
    let Some(board) = rt.lsp.as_ref() else {
        return d;
    };
    let edit = EDITS.contains(&tool.name()) && tool.family() != "lsp";
    if !edit || !board.edit_diagnostics || class != crate::places::PlaceClass::Private {
        return d;
    }
    let mut d = d;
    let mut judged = BTreeSet::new();
    for r in plan.resources.iter().filter(|r| r.access == Access::Write) {
        let Ok((spec, root)) = board.server_for(&r.path) else {
            continue;
        };
        if !spec.start_on_edit
            || in_tree(own, &r.path)
            || board.started_before(&spec.name, &root)
            || !judged.insert((spec.name.clone(), root.clone()))
        {
            continue;
        }
        d = super::judge_start(rt, &spec, &root, plan, d);
    }
    d
}

/// The session an edit's block is for, and the tree (a self task's own,
/// `rsi::own_tree`) inside which its edits start no server.
#[derive(Clone, Copy)]
pub struct Who<'a> {
    pub start: bool,
    pub session: &'a str,
    pub own: Option<&'a Path>,
}

/// What `meta.lsp.not_started` says of an edit that started no server.
const SELF_TREE: &str = super::self_build::SELF_TREE;

/// Whether `path` is inside `own`, the tree of the self task whose session
/// edits (`rsi::own_tree`): there an edit starts no server under the board's
/// confinement, and the gate judges no such start. rust-analyzer runs a
/// tree's build scripts and proc macros, and a self tree's code is the
/// model's: the board's confinement (`super::confine`) is L0, less than what
/// the tree's builds may get, so its server starts only inside the builder's
/// own confinement (`super::self_build`, issue 142), judged there as the
/// builder's own `proc.run` of its command. `own` is canonical, and so is
/// `path` here, so a link out of the tree is not in it.
pub(super) fn in_tree(own: Option<&Path>, path: &Path) -> bool {
    own.is_some_and(|t| theseus_tools::paths::canonical_best_effort(path).starts_with(t))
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
        "fs.patch" => meta["files"]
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
}

struct File {
    path: PathBuf,
    server: String,
    got: Got,
    /// Its server was starting, or still loading its index, at the edit.
    cold: bool,
}

impl Board {
    /// The block for a call's result, when there is one: for a successful
    /// edit, its files' diagnostics; for an edit or an `lsp.*` call, what
    /// arrived since for the session's pending files. `toolrun` asks only
    /// in a private place.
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
            own: None,
            start: true,
        };
        self.attach_in(who, tool_use_id, tool, ok, meta, ctx).await
    }

    /// [`attach`](Self::attach) for a session whose edits in `own` start no
    /// server (a self task's tree).
    pub async fn attach_in(
        self: &Arc<Self>,
        who: Who<'_>,
        tool_use_id: &str,
        tool: &str,
        ok: bool,
        meta: &Value,
        ctx: &ToolCtx,
    ) -> Option<Attached> {
        let Who {
            session,
            own,
            start,
        } = who;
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
        let arrived = self.arrived(session, &paths, &listed).await;
        let now = match edit {
            true => {
                self.after_edit_permitted(session, tool_use_id, &paths, own, start)
                    .await
            }
            false => None,
        };
        let out = match (now, arrived) {
            (now, None) => now,
            (None, Some(a)) => Some(Attached {
                text: a.text,
                meta: json!({ "arrived": a.meta }),
            }),
            (Some(mut n), Some(a)) => {
                n.text.push_str(&a.text);
                n.meta["arrived"] = a.meta;
                Some(n)
            }
        };
        // A read's answer from a server whose index still loads says so
        // (`lifecycle::LOADING`).
        let loading = match edit {
            true => None,
            false => self.loading_note(meta),
        };
        let out = match (out, loading) {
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
        };
        // A server stopped for memory on one of these roots says so, once (`guard`).
        let on: Vec<PathBuf> = match edit {
            true => paths,
            false => meta["path"]
                .as_str()
                .map(|p| ctx.resolve(p))
                .into_iter()
                .collect(),
        };
        with_stops(out, self.notes_for(&on))
    }

    /// What the session's pending waits got since, each taken once; a wait
    /// for one of `superseded` (files written again now) is dropped, and
    /// one done for a file of `listed` (a result that lists it now) is taken
    /// unsaid.
    async fn arrived(
        &self,
        session: &str,
        superseded: &[PathBuf],
        listed: &[PathBuf],
    ) -> Option<Attached> {
        let done: Vec<Pending> = {
            let mut all = lock(&self.pending);
            let list = all.get_mut(session)?;
            let (gone, kept): (Vec<Pending>, Vec<Pending>) = std::mem::take(list)
                .into_iter()
                .partition(|p| superseded.contains(&p.path));
            for p in gone {
                p.wait.abort();
            }
            let (done, running): (Vec<Pending>, Vec<Pending>) =
                kept.into_iter().partition(|p| p.wait.is_finished());
            *list = running;
            if list.is_empty() {
                all.remove(session);
            }
            done
        };
        let mut files = Vec::new();
        for p in done {
            if listed.contains(&p.path) {
                continue;
            }
            let got = match p.wait.await {
                Ok(None) => continue,
                Ok(Some(Ok(d))) => Got::Diagnostics(d),
                Ok(Some(Err(why))) => Got::Failed(why),
                Err(join) => Got::Failed(join.to_string()),
            };
            files.push(File {
                path: p.path,
                server: p.server,
                got,
                cold: false,
            });
        }
        if files.is_empty() {
            return None;
        }
        let heading = "Diagnostics that arrived since an earlier edit:";
        let r = render(heading, &files, &[], Duration::ZERO, self.edit_wait);
        Some(r.with(&self.diag_seen).await)
    }

    /// Keep a wait the bound beat for the session's next result.
    fn keep_pending(&self, session: &str, p: Pending) {
        let mut all = lock(&self.pending);
        let list = all.entry(session.to_string()).or_default();
        if list.len() >= MAX_PENDING {
            list.remove(0).wait.abort();
        }
        list.push(p);
    }

    /// The server up for `key`, if one is.
    pub(super) fn up_for(&self, key: &Key) -> Option<Arc<Live>> {
        lock(&self.up)
            .get(key)
            .filter(|l| l.client.closed().is_none())
            .cloned()
    }

    /// Each file's server: one up for its root, or one that starts on an
    /// edit; a file with neither is left out.
    /// The second is the files inside `own` whose server is not up, by root: a self tree's,
    /// which start only in the builder's confinement (`self_build`). A server up for such a
    /// file's root that was not started in it serves none of them (review r2, finding 3): it is
    /// the third, to be stopped.
    fn targets(
        &self,
        paths: &[PathBuf],
        own: Option<&Path>,
        start: bool,
    ) -> (BTreeMap<Key, Group>, Own, Vec<Arc<Live>>) {
        let mut groups: BTreeMap<Key, Group> = BTreeMap::new();
        let mut unstarted: Own = Vec::new();
        let mut unconfined: Vec<Arc<Live>> = Vec::new();
        for p in paths {
            let Ok((spec, root)) = self.server_for(p) else {
                continue;
            };
            let key: Key = (spec.name.clone(), root);
            let mut up = self.up_for(&key);
            if in_tree(own, p) {
                if let Some(l) = up.take_if(|l| !l.confined_for(own)) {
                    if !unconfined.iter().any(|u| Arc::ptr_eq(u, &l)) {
                        unconfined.push(l);
                    }
                }
            }
            if up.is_none() && !start {
                continue;
            }
            if up.is_none() && spec.start_on_edit && in_tree(own, p) {
                match unstarted.iter_mut().find(|(k, _, _)| *k == key) {
                    Some(g) => g.2.push(p.clone()),
                    None => unstarted.push((key, spec, vec![p.clone()])),
                }
                continue;
            }
            if up.is_none() && !spec.start_on_edit {
                continue;
            }
            groups
                .entry(key)
                .or_insert((spec, up, Vec::new(), None))
                .2
                .push(p.clone());
        }
        (groups, unstarted, unconfined)
    }

    /// [`Board::targets`], with the servers up for `own`'s files that were not started in its
    /// builder's confinement stopped.
    async fn targets_stopping(
        &self,
        paths: &[PathBuf],
        own: Option<&Path>,
        start: bool,
    ) -> (BTreeMap<Key, Group>, Own) {
        let (groups, unstarted, unconfined) = self.targets(paths, own, start);
        for l in &unconfined {
            self.stop_unconfined(l).await;
        }
        (groups, unstarted)
    }

    /// One file's wait, a task of its own: its server (started when it is
    /// not up), the file announced, then its diagnostics within the
    /// request timeout. The edit waits on it within its bound; past that,
    /// it goes on as a pending wait.
    fn wait_for(
        self: &Arc<Self>,
        up: Option<Arc<Live>>,
        (spec, placed): (Spec, Option<super::self_build::Placed>),
        root: PathBuf,
        path: PathBuf,
    ) -> Wait {
        let board = self.clone();
        tokio::spawn(async move {
            let started = match (up, placed) {
                (Some(l), _) => Ok(l),
                (None, Some(p)) => board.live_placed(&spec, &root, p).await,
                (None, None) => board.live(&spec, &root).await,
            };
            let live = match started {
                Ok(l) => l,
                Err(why) => return Some(Err(why)),
            };
            let _ = live.client.file_changed(&path).await;
            if tokio::fs::metadata(&path).await.is_err() {
                return None;
            }
            // Cold while the index loads: the wait goes on past the edit,
            // pending, for as long as a loading server's request may.
            let bound = board.bound_for(&live);
            Some(
                board
                    .call(
                        &live,
                        "textDocument/diagnostic",
                        live.client.diagnostics(&path, bound),
                    )
                    .await,
            )
        })
    }

    /// Announce each file to its root's server, wait within the edit bound
    /// for its diagnostics, and render them.
    pub async fn after_edit(
        self: &Arc<Self>,
        session: &str,
        tool_use_id: &str,
        paths: &[PathBuf],
    ) -> Option<Attached> {
        self.after_edit_in(session, tool_use_id, paths, None).await
    }

    /// [`after_edit`](Self::after_edit) where a file inside `own` starts no
    /// server: a server already up for its root still answers, and when
    /// none does the result says `not_started`.
    pub async fn after_edit_in(
        self: &Arc<Self>,
        session: &str,
        tool_use_id: &str,
        paths: &[PathBuf],
        own: Option<&Path>,
    ) -> Option<Attached> {
        self.after_edit_permitted(session, tool_use_id, paths, own, true)
            .await
    }

    async fn after_edit_permitted(
        self: &Arc<Self>,
        session: &str,
        tool_use_id: &str,
        paths: &[PathBuf],
        own: Option<&Path>,
        allow_start: bool,
    ) -> Option<Attached> {
        let start = tokio::time::Instant::now();
        let deadline = start + self.edit_wait;
        let (mut groups, own_groups) = self.targets_stopping(paths, own, allow_start).await;
        let (placed, not_started) = self.place_own(session, own_groups);
        for (key, spec, files, p) in placed {
            groups.insert(key, (spec, None, files, Some(p)));
        }
        if groups.is_empty() {
            return (!not_started.is_empty()).then(|| Attached {
                text: String::new(),
                meta: json!({ "not_started": SELF_TREE, "why": not_started }),
            });
        }
        let mut waits = Vec::new();
        let mut before = Vec::new();
        for (key, (spec, up, files, placed)) in &groups {
            let was = up
                .as_ref()
                .map(|l| l.client.pushed_errors())
                .unwrap_or_default();
            before.push((key.clone(), was, files.clone()));
            // The other open documents first, so what the server says of
            // them during the wait is counted.
            if let Some(live) = up {
                let _ = live.client.sync_disk().await;
            }
            let cold = up.as_ref().is_none_or(|l| !l.is_ready());
            for file in files {
                let server = spec.name.clone();
                let how = (spec.clone(), placed.clone());
                let task = self.wait_for(up.clone(), how, key.1.clone(), file.clone());
                waits.push((server, file.clone(), task, cold));
            }
        }
        let mut files = Vec::new();
        for (server, path, mut task, cold) in waits {
            let got = match tokio::time::timeout_at(deadline, &mut task).await {
                Ok(Ok(None)) => continue,
                Ok(Ok(Some(Ok(d)))) => Got::Diagnostics(d),
                Ok(Ok(Some(Err(why)))) => Got::Failed(why),
                Ok(Err(join)) => Got::Failed(join.to_string()),
                Err(_) => {
                    self.bind(task.id(), tool_use_id);
                    self.keep_pending(
                        session,
                        Pending {
                            path: path.clone(),
                            server: server.clone(),
                            wait: task,
                        },
                    );
                    files.push(File {
                        path,
                        server,
                        got: Got::Pending,
                        cold,
                    });
                    continue;
                }
            };
            self.bind(task.id(), tool_use_id);
            files.push(File {
                path,
                server,
                got,
                cold,
            });
        }
        if files.is_empty() {
            return None;
        }
        let mut others = Vec::new();
        for (key, was, edited) in &before {
            if let Some(live) = self.up_for(key) {
                others.extend(new_errors(
                    was,
                    &live.client.pushed_errors(),
                    &live.client,
                    edited,
                ));
                live.edit_blocks.fetch_add(1, Ordering::SeqCst);
            }
        }
        let heading = "Errors after this edit:";
        let r = render(heading, &files, &others, start.elapsed(), self.edit_wait);
        let mut out = r.with(&self.diag_seen).await;
        if !not_started.is_empty() {
            out.meta["not_started"] = json!(SELF_TREE);
            out.meta["why"] = json!(not_started);
        }
        Some(out)
    }
}

/// A result's block with the plain lines of servers stopped for memory on its roots
/// (`guard`) at its head, in `meta.stopped`.
fn with_stops(out: Option<Attached>, stops: Vec<String>) -> Option<Attached> {
    if stops.is_empty() {
        return out;
    }
    let lines: String = stops.iter().map(|l| format!("\n[{l}]")).collect();
    let mut a = out.unwrap_or(Attached {
        text: String::new(),
        meta: json!({}),
    });
    a.text = format!("{lines}{}", a.text);
    a.meta["stopped"] = json!(stops);
    Some(a)
}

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

fn render<'a>(
    heading: &'a str,
    files: &'a [File],
    others: &'a [(PathBuf, usize)],
    waited: Duration,
    wait: Duration,
) -> Render<'a> {
    Render {
        heading,
        files,
        others,
        waited,
        wait,
    }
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
    async fn with(self, seen: &super::delta::Seen) -> Attached {
        let mut out = vec![String::new(), self.heading.to_string()];
        let (mut errors_all, mut errors_shown, mut warnings_all) = (0, 0, 0);
        let (mut lines, mut hidden, mut baseline) = (0, 0, false);
        let mut each = Vec::new();
        for f in self.files {
            let t = self.file(f, seen, lines).await;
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
    async fn file(&self, f: &File, seen: &super::delta::Seen, used: usize) -> Told {
        let name = f.path.display();
        let mut t = Told {
            each: json!({"path": f.path, "server": f.server, "freshness": freshness(&f.got),
                "errors": 0, "warnings": 0}),
            ..Told::default()
        };
        let d = match &f.got {
            Got::Pending if f.cold => {
                t.lines.push(format!(
                    "{name}: pending: {} is starting ({}); its diagnostics for this file follow on \
                     this session's next edit or lsp result",
                    f.server,
                    super::LOADING
                ));
                return t;
            }
            Got::Pending => {
                t.lines.push(format!(
                    "{name}: pending: {} had not answered for it within {} ms; what it reports \
                     rides on this session's next edit or lsp result",
                    f.server,
                    self.wait.as_millis()
                ));
                return t;
            }
            Got::Failed(why) => {
                t.lines.push(format!("{name}: {} failed: {why}", f.server));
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
        let note = match (d.freshness, f.cold) {
            (Freshness::Stale, _) => " (stale: the server had not answered for this text)",
            (_, true) => " (index still loading: answers may be partial)",
            _ => "",
        };
        let mut head = match errors {
            0 => "no errors".to_string(),
            n => plural(n, "error", "errors"),
        };
        if warnings > 0 {
            head.push_str(&format!(", {}", plural(warnings, "warning", "warnings")));
        }
        let text = lines_of(&f.path).await;
        let before = seen.get(&f.path);
        seen.put(
            &f.path,
            super::delta::Snapshot {
                errors: d.errors().cloned().collect(),
                lines: text.clone(),
            },
        );
        let head = format!("{name} ({}): {head}", f.server);
        match before {
            None => first_block(&mut t, f, d, &text, used, &format!("{head}{note}")),
            Some(before) => changed(&mut t, f, d, &text, &before, &head, note),
        }
        t
    }
}

/// A file's first block: every error then warning, within the block's
/// [`MAX_LINES`] (`used` already), labelled a baseline.
fn first_block(
    t: &mut Told,
    f: &File,
    d: &FileDiagnostics,
    text: &[String],
    used: usize,
    head: &str,
) {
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
        t.lines.push(line(&f.path, item, text));
    }
}

/// What changed since the file's last block: the counts on its line, then
/// the new errors, at most `delta::MAX_NEW`.
fn changed(
    t: &mut Told,
    f: &File,
    d: &FileDiagnostics,
    text: &[String],
    before: &super::delta::Snapshot,
    head: &str,
    note: &str,
) {
    let delta = super::delta::delta(before, &d.items, text);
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
        t.lines.push(line(&f.path, item, text));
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
    #[tokio::test]
    async fn the_block_shows_errors_first_and_is_capped() {
        let mut items = vec![diag(0, 2, "a warning"), diag(1, 4, "a hint")];
        items.extend((0..25).map(|i| diag(i, 1, "an error")));
        let d = FileDiagnostics {
            uri: "file:///w/a.py".into(),
            version: 2,
            items,
            freshness: Freshness::Pushed,
            waited: Duration::from_millis(3),
        };
        let files = [File {
            path: PathBuf::from("/w/a.py"),
            server: "ty".into(),
            got: Got::Diagnostics(d),
            cold: false,
        }];
        let wait = Duration::from_millis(1500);
        let heading = "Errors after this edit:";
        let others = [(PathBuf::from("/w/b.py"), 2)];
        let seen = crate::lsp::delta::Seen::default();
        let a = render(heading, &files, &others, Duration::from_millis(3), wait)
            .with(&seen)
            .await;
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
}

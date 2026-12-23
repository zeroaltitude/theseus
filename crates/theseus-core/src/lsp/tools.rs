//! The `lsp.*` read tools (L2): definition, references, hover, symbols, and
//! diagnostics, each a read, async, addressed by a path, a 1-based line, and
//! the symbol's text on it (with `occurrence` when it is there more than
//! once), never a column (`theseus_lsp::locate`).
//!
//! Each asks its file's server ([`Board::serves`]), connected to at the first
//! need; one about a file in a mirror of the served checkout is asked and
//! answered through `mirror`. Paths in answers are absolute, and lines
//! 1-based, as `fs.read` numbers them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_lsp::types::{Range, SymbolInformation};
use theseus_tools::{
    parse, Access, AsyncRun, Backend, Plan, Resource, Retry, Tool, ToolClass, ToolCtx, ToolFailure,
    ToolOutput,
};

use super::{Asked, Board, Live};

pub(super) fn all(board: &Arc<Board>) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(Nav {
            board: board.clone(),
            kind: Kind::Definition,
        }),
        Arc::new(Nav {
            board: board.clone(),
            kind: Kind::References,
        }),
        Arc::new(Nav {
            board: board.clone(),
            kind: Kind::Hover,
        }),
        Arc::new(Symbols(board.clone())),
        Arc::new(Diagnostics(board.clone())),
        Arc::new(super::rename::RenamePlan(board.clone())),
        Arc::new(super::rename::Rename(board.clone())),
        Arc::new(super::calls::Nav {
            board: board.clone(),
            calls: false,
        }),
        Arc::new(super::calls::Nav {
            board: board.clone(),
            calls: true,
        }),
        Arc::new(super::code_read::CodeRead(board.clone())),
        Arc::new(super::code_replace::CodeReplace(board.clone())),
    ]
}

/// Where a symbol is: the tools' addressing.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct At {
    pub path: String,
    pub line: u32,
    pub symbol: String,
    #[serde(default)]
    pub occurrence: Option<u32>,
    /// `lsp.references`: count the declaration as one.
    #[serde(default = "yes")]
    pub include_declaration: bool,
}

fn yes() -> bool {
    true
}

pub(super) fn at_schema(extra: Value) -> Value {
    let mut s = json!({
        "type": "object",
        "properties": {
            "path": {"type": "string", "description": "The file, absolute or relative to the working directory."},
            "line": {"type": "integer", "minimum": 1, "description": "The 1-based line the symbol is on, as fs_read numbers it."},
            "symbol": {"type": "string", "description": "The symbol's text on that line, exactly (a name, not a column)."},
            "occurrence": {"type": "integer", "minimum": 1, "description": "Which match on the line, from 1, when the symbol is on it more than once."}
        },
        "required": ["path", "line", "symbol"]
    });
    if let (Some(p), Value::Object(e)) = (s["properties"].as_object_mut(), extra) {
        p.extend(e);
    }
    s
}

/// The deadline of a call: its connection, a few requests, each within the request timeout.
pub(super) fn deadline(board: &Board) -> std::time::Duration {
    board.request_timeout() * 3 + std::time::Duration::from_secs(30)
}

/// A read of `path`, which a configured server must serve.
pub(super) fn plan_read(board: &Board, path: PathBuf, summary: String) -> Result<Plan, String> {
    board.serves(&path)?;
    Ok(Plan {
        resources: vec![Resource {
            path,
            access: Access::Read,
        }],
        summary,
        ..Default::default()
    })
}

/// The file and position for `a`: its server connected to, its text read, the symbol located. For a mirror's file the
/// position is the same in the served one, whose bytes are the same.
pub(super) async fn locate(
    board: &Arc<Board>,
    ctx: &ToolCtx,
    a: &At,
) -> Result<(Asked, theseus_lsp::types::Position), ToolFailure> {
    let path = ctx.resolve(&a.path);
    let known = board.known(&path).await?;
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let pos = theseus_lsp::locate(&text, a.line, &a.symbol, a.occurrence)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let asked = board.reached(known).await?;
    asked.live.opened(&asked.ask);
    Ok((asked, pos))
}

/// The lines of a file, read now; empty when it cannot be read.
pub(super) async fn lines_of(path: &Path) -> Vec<String> {
    tokio::fs::read_to_string(path)
        .await
        .map(|t| t.lines().map(String::from).collect())
        .unwrap_or_default()
}

fn path_of(uri: &str) -> PathBuf {
    theseus_lsp::uri::to_path(uri).unwrap_or_else(|| PathBuf::from(uri))
}

/// `path:line:column`, 1-based.
pub(super) fn place(path: &Path, r: &Range, lines: &[String]) -> String {
    let row = lines.get(r.start.line as usize).map_or("", String::as_str);
    let col = theseus_lsp::position::byte_column(row, r.start.character);
    let col = row[..col.min(row.len())].chars().count() + 1;
    format!("{}:{}:{col}", path.display(), r.start.line + 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Definition,
    References,
    Hover,
}

struct Nav {
    board: Arc<Board>,
    kind: Kind,
}

impl Tool for Nav {
    fn name(&self) -> &'static str {
        match self.kind {
            Kind::Definition => "lsp.definition",
            Kind::References => "lsp.references",
            Kind::Hover => "lsp.hover",
        }
    }

    fn description(&self) -> &'static str {
        match self.kind {
            Kind::Definition => {
                "Where a symbol is defined, exactly, with its body: the file's language server \
                 follows types and imports, where fs_grep matches look-alikes. Each location comes \
                 with the body of the symbol it is in (capped). Name the symbol by its file, its \
                 1-based line, and its text on that line."
            }
            Kind::References => {
                "Every true use of a symbol, from the file's language server: exact, where \
                 fs_grep also matches comments, strings and look-alikes. Each with its line, \
                 grouped as code, tests, and text mentions (whole-word lexical hits the server \
                 does not count: comments, strings, docs), with exact counts, in pages. Name the \
                 symbol by its file, its 1-based line, and its text on that line."
            }
            Kind::Hover => {
                "A symbol's type, signature, and documentation from the file's language server, \
                 in one answer where fs_read would need its definition and imports. Name the \
                 symbol by its file, its 1-based line, and its text on that line."
            }
        }
    }

    fn input_schema(&self) -> Value {
        match self.kind {
            Kind::References => at_schema(json!({
                "include_declaration": {"type": "boolean", "description": "Count the declaration as a reference (default true)."},
                "page": {"type": "integer", "minimum": 1, "description": "Which page of rows (60 each), from 1; the result names the next."}
            })),
            _ => {
                let mut s = at_schema(json!({}));
                s["properties"]
                    .as_object_mut()
                    .map(|p| p.remove("include_declaration"));
                s
            }
        }
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn deadline(&self) -> Option<std::time::Duration> {
        Some(deadline(&self.board))
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let (input, _) = super::refs_group::take_page(input, self.kind == Kind::References)?;
        let input = &input;
        let a: At = parse(input)?;
        if self.kind != Kind::References && input.get("include_declaration").is_some() {
            return Err("invalid input: include_declaration is lsp.references' alone".into());
        }
        let verb = match self.kind {
            Kind::Definition => "definition of",
            Kind::References => "references to",
            Kind::Hover => "hover on",
        };
        let path = ctx.resolve(&a.path);
        let summary = format!("{verb} `{}` at {}:{}", a.symbol, path.display(), a.line);
        plan_read(&self.board, path, summary)
    }

    fn run_async(&self, input: &Value, ctx: &ToolCtx) -> AsyncRun {
        let (board, input, ctx, kind) = (self.board.clone(), input.clone(), ctx.clone(), self.kind);
        Box::pin(async move {
            let (input, page) = super::refs_group::take_page(&input, kind == Kind::References)
                .map_err(ToolFailure::new)?;
            let a: At = parse(&input).map_err(ToolFailure::new)?;
            let (at, pos) = locate(&board, &ctx, &a).await?;
            let (c, reader) = (&at.live.client, board.readable(&ctx));
            let server = at.live.server();
            let mut meta = json!({"server": server, "root": at.live.root(), "count": 1});
            let text = match kind {
                Kind::Definition => {
                    let locs = board
                        .call(
                            &at.live,
                            "textDocument/definition",
                            c.definition(&at.ask, pos),
                        )
                        .await?;
                    let locs = at.view.locations(locs, &reader).await;
                    meta["count"] = json!(locs.len());
                    super::code_read::definitions(&board, &at, &a.symbol, &locs, &ctx).await
                }
                Kind::References => {
                    board.uses_opened(&at, &reader, &a.symbol).await;
                    let locs = board
                        .call(
                            &at.live,
                            "textDocument/references",
                            c.references(&at.ask, pos, a.include_declaration),
                        )
                        .await?;
                    let locs = at.view.locations(locs, &reader).await;
                    meta["count"] = json!(locs.len());
                    let (text, more) = board
                        .references_grouped(&at, &reader, &a.symbol, &locs, page)
                        .await?;
                    if let (Some(m), Value::Object(more)) = (meta.as_object_mut(), more) {
                        m.extend(more);
                    }
                    text
                }
                Kind::Hover => board
                    .call(&at.live, "textDocument/hover", c.hover(&at.ask, pos))
                    .await?
                    .map(|h| super::code_read::hover_capped(at.view.said(h.text())))
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| format!("{server} says nothing of `{}` there.", a.symbol)),
            };
            at.view.marked(&mut meta);
            let text = at.answer(text).await?;
            Ok((ToolOutput { text, meta }, None))
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SymbolsArgs {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    query: Option<String>,
}

/// The most symbols shown.
const MAX_SYMBOLS: usize = 300;

struct Symbols(Arc<Board>);

impl Tool for Symbols {
    fn name(&self) -> &'static str {
        "lsp.symbols"
    }

    fn description(&self) -> &'static str {
        "A file's outline or the workspace's symbols by name, from a language server: smaller \
         than fs_read of the whole file, and exact where fs_grep guesses. Give {path} for a \
         file's outline (each symbol, its kind, and its line, nested as it is), or {query} for \
         the workspace's symbols whose names match (with a path, in that file's project; \
         without, on the server up)."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "A file: its outline, or, with query, the project to search."},
                "query": {"type": "string", "description": "Search the workspace's symbols by name."}
            }
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn deadline(&self) -> Option<std::time::Duration> {
        Some(deadline(&self.0))
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let a: SymbolsArgs = parse(input)?;
        match (&a.path, &a.query) {
            (None, None) => Err("invalid input: give a path (an outline) or a query".into()),
            (Some(p), q) => {
                let path = ctx.resolve(p);
                let summary = match q {
                    None => format!("outline of {}", path.display()),
                    Some(q) => format!("symbols matching `{q}` in {}'s project", path.display()),
                };
                plan_read(&self.0, path, summary)
            }
            (None, Some(q)) => Ok(Plan {
                summary: format!("workspace symbols matching `{q}`"),
                ..Default::default()
            }),
        }
    }

    fn run_async(&self, input: &Value, ctx: &ToolCtx) -> AsyncRun {
        let (board, input, ctx) = (self.0.clone(), input.clone(), ctx.clone());
        Box::pin(async move {
            let a: SymbolsArgs = parse(&input).map_err(ToolFailure::new)?;
            let reader = board.readable(&ctx);
            let at = match &a.path {
                Some(p) => {
                    let at = board.asked(&ctx.resolve(p)).await?;
                    if a.query.is_none() {
                        return outline(&board, &at).await;
                    }
                    Some(at)
                }
                None => None,
            };
            let live = match &at {
                Some(at) => at.live.clone(),
                None => board
                    .up()
                    .into_iter()
                    .max_by_key(|l| *super::lock(&l.last_used))
                    .ok_or(
                        "no language server is connected yet: give a path in the project to search",
                    )?,
            };
            // With no file of a checkout to lay over, the search is main's: what is laid over is put back first.
            let _main = match &at {
                Some(_) => None,
                None => Some(board.hold(&live, &Default::default()).await?),
            };
            let q = a.query.unwrap_or_default();
            let mut found = board
                .call(&live, "workspace/symbol", live.client.workspace_symbols(&q))
                .await?;
            let mut meta = json!({"server": live.server(), "root": live.root()});
            let mut root = live.root();
            if let Some(at) = &at {
                let paths = found.iter().map(|s| path_of(&s.location.uri)).collect();
                let mut here = at.view.paths(paths, &reader).await.into_iter();
                found.retain_mut(|s| {
                    let p = here.next().flatten();
                    let uri = p.and_then(|p| theseus_lsp::uri::from_path(&p));
                    uri.map(|u| s.location.uri = u).is_some()
                });
                at.view.marked(&mut meta);
                root = at.view.root(&at.live);
            }
            // The server names any file it likes: one this session may not read is not named, nor its symbols.
            let (found, left) = readable_symbols(found, &reader).await;
            meta["left_out"] = json!(left);
            meta["count"] = json!(found.len());
            let mut out = vec![format!(
                "{} matching `{q}` in {} ({}):",
                crate::narrative::count(found.len() as u64, "symbol", "symbols"),
                root.display(),
                live.server()
            )];
            for s in found.iter().take(MAX_SYMBOLS) {
                let line = s
                    .location
                    .range
                    .map(|r| format!(":{}", r.start.line + 1))
                    .unwrap_or_default();
                let inside = s
                    .container_name
                    .as_deref()
                    .map(|c| format!(" in {c}"))
                    .unwrap_or_default();
                out.push(format!(
                    "{} {}{inside} — {}{line}",
                    s.kind.name(),
                    s.name,
                    path_of(&s.location.uri).display()
                ));
            }
            if found.len() > MAX_SYMBOLS {
                out.push(format!(
                    "…[{} more not shown: a longer query narrows them]",
                    found.len() - MAX_SYMBOLS
                ));
            }
            if left > 0 {
                out.push(super::readable::left_out(left));
            }
            let mut text = out.join("\n");
            if let Some(at) = &at {
                text = at.answer(text).await?;
            }
            Ok((ToolOutput { text, meta }, None))
        })
    }
}

/// The symbols in files this session may read (`readable`), and how many were left out. Off the runtime's workers.
async fn readable_symbols(
    found: Vec<SymbolInformation>,
    r: &super::readable::Readable,
) -> (Vec<SymbolInformation>, usize) {
    let (r, all) = (r.clone(), found.len());
    let kept = tokio::task::spawn_blocking(move || {
        let mut ok: std::collections::HashMap<PathBuf, bool> = Default::default();
        found
            .into_iter()
            .filter(|s| {
                let p = path_of(&s.location.uri);
                *ok.entry(p.clone()).or_insert_with(|| r.may(&p).is_some())
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    let left = all - kept.len();
    (kept, left)
}

/// A file's outline: each symbol, its kind, and its line, nested.
async fn outline(
    board: &Board,
    at: &Asked,
) -> Result<(ToolOutput, Option<theseus_tools::External>), ToolFailure> {
    let (live, path) = (&at.live, &at.path);
    live.opened(&at.ask);
    let s = board
        .call(
            live,
            "textDocument/documentSymbol",
            live.client.document_symbols(&at.ask),
        )
        .await?;
    // Each with its whole span, so the outline doubles as a size map (issue 136).
    let flat = super::symbol::flatten(&s);
    let mut out = vec![format!(
        "{} ({}):",
        path.display(),
        crate::narrative::count(flat.len() as u64, "symbol", "symbols")
    )];
    for sym in flat.iter().take(MAX_SYMBOLS) {
        out.push(format!(
            "{}{} {} — {}",
            "  ".repeat(sym.chain.len()),
            sym.kind.name(),
            sym.name,
            super::symbol::span(sym.start, sym.end)
        ));
    }
    if flat.len() > MAX_SYMBOLS {
        out.push(format!(
            "…[{} more symbols not shown: lsp_symbols with a query finds one]",
            flat.len() - MAX_SYMBOLS
        ));
    }
    let mut meta = json!({"server": live.server(), "root": live.root(), "count": flat.len()});
    at.view.marked(&mut meta);
    let text = at.answer(out.join("\n")).await?;
    Ok((ToolOutput { text, meta }, None))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiagnosticsArgs {
    #[serde(default)]
    path: Option<String>,
}

/// `  path:line:col severity [code]: message (source)`.
fn listed(path: &Path, item: &theseus_lsp::types::Diagnostic, lines: &[String]) -> String {
    let sev = item.severity.map_or("note", |s| s.name());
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
        place(path, &item.range, lines),
        item.message
    )
}

/// The most diagnostics shown.
const MAX_DIAGNOSTICS: usize = 200;

struct Diagnostics(Arc<Board>);

impl Tool for Diagnostics {
    fn name(&self) -> &'static str {
        "lsp.diagnostics"
    }

    fn description(&self) -> &'static str {
        "A language server's errors and warnings, without a build: each one's exact line and \
         message, sooner than a compile. Give {path} for one file's, checked against its text \
         now; without a path, those of every file the lsp tools opened on the servers up."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "The file to check."}
            }
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn deadline(&self) -> Option<std::time::Duration> {
        Some(deadline(&self.0))
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let a: DiagnosticsArgs = parse(input)?;
        match a.path {
            Some(p) => {
                let path = ctx.resolve(&p);
                let summary = format!("diagnostics of {}", path.display());
                plan_read(&self.0, path, summary)
            }
            None => Ok(Plan {
                summary: "diagnostics of the open files".into(),
                ..Default::default()
            }),
        }
    }

    fn run_async(&self, input: &Value, ctx: &ToolCtx) -> AsyncRun {
        let (board, input, ctx) = (self.0.clone(), input.clone(), ctx.clone());
        Box::pin(async move {
            let a: DiagnosticsArgs = parse(&input).map_err(ToolFailure::new)?;
            // Each file: its server, the path it is asked by, the path it is shown at. The gates are held until the
            // answer is made: what a server holds of another checkout is this call's (issue 144).
            let mut files: Vec<(Arc<Live>, PathBuf, PathBuf)> = Vec::new();
            let (mut asks, mut gates) = (Vec::new(), Vec::new());
            let mut note = None;
            match a.path {
                Some(p) => {
                    let path = ctx.resolve(&p);
                    let at = board.asked(&path).await?;
                    at.live.opened(&at.ask);
                    files.push((at.live.clone(), at.ask.clone(), at.path.clone()));
                    note = Some(at.answer(String::new()).await?);
                    asks.push(at);
                }
                None => {
                    // The files open on a server, as main has them: what is laid over it is put back first.
                    for l in board.up() {
                        gates.push(board.hold(&l, &Default::default()).await?);
                        for f in l.open_files() {
                            if !l.client.is_held(&f) {
                                files.push((l.clone(), f.clone(), f));
                            }
                        }
                    }
                }
            }
            if files.is_empty() {
                return Ok((
                    ToolOutput {
                        text: "No file is open on a language server: give a path.".into(),
                        meta: json!({"count": 0}),
                    },
                    None,
                ));
            }
            let mut out = Vec::new();
            let (mut total, mut shown) = (0usize, 0usize);
            for (live, ask, path) in &files {
                let mut d = board
                    .call(
                        live,
                        "textDocument/diagnostic",
                        live.client.diagnostics(ask, board.request_timeout()),
                    )
                    .await?;
                // Another checkout's file is the one asked about, and none beside it.
                let view = asks.first().map_or(&super::mirror::View::Own, |a| &a.view);
                board.parted(live, view, ask, &mut d).await;
                total += d.items.len();
                let stale = d.freshness == theseus_lsp::Freshness::Stale;
                let fresh = match stale {
                    true => " (stale: the server had not answered for this text in time)",
                    false => "",
                };
                if d.items.is_empty() {
                    let said = match stale {
                        true => "not known: the server had not answered for this text in time",
                        // Nothing at all, a warning included; and what that is worth (issue 162).
                        false => super::edits::nothing_found(path),
                    };
                    out.push(format!("{}: {said}", path.display()));
                    out.extend(d.aside.iter().map(|a| format!("  {a}")));
                    continue;
                }
                out.push(format!("{} ({}){fresh}:", path.display(), d.items.len()));
                let lines = lines_of(path).await;
                for item in &d.items {
                    if shown >= MAX_DIAGNOSTICS {
                        break;
                    }
                    shown += 1;
                    out.push(listed(path, item, &lines));
                }
                out.extend(d.aside.iter().map(|a| format!("  {a}")));
            }
            if total > shown {
                out.push(format!(
                    "…[{} more not shown: one file's path narrows them]",
                    total - shown
                ));
            }
            if let Some(n) = note.filter(|n| !n.trim().is_empty()) {
                out.push(n.trim().to_string());
            }
            drop((asks, gates));
            Ok((
                ToolOutput {
                    text: out.join("\n"),
                    // The files it lists, which the edit hook leaves out of
                    // what arrived for the session's pending waits.
                    meta: json!({"count": total, "files": files.iter().map(|(_, _, p)| p).collect::<Vec<_>>()}),
                },
                None,
            ))
        })
    }
}

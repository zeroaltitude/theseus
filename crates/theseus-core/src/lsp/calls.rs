//! Navigation beyond references (build 263, item 6): `lsp.implementations` (where a trait, an
//! interface or an abstract method is implemented, `textDocument/implementation`) and `lsp.calls`
//! (the call hierarchy: who calls a function, or what it calls, `prepareCallHierarchy` then
//! `callHierarchy/incomingCalls` or `outgoingCalls`), each a read on the file's server, addressed
//! as the other `lsp.*` tools are, each hit with its line (as `lsp.references`' rows), in pages
//! of [`PAGE_ROWS`] with the true count.
//!
//! The hierarchy is walked level by level to `depth` (default 1, at most [`MAX_DEPTH`]); a
//! function met again is shown and not walked again, and the walk stops at [`MAX_NODES`]
//! functions asked about, which the answer says. Every request is the call's own span, bound by
//! the board's request bound.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_lsp::types::{CallHierarchyItem, Location, SymbolKind};
use theseus_tools::{
    parse, AsyncRun, Backend, Plan, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use super::mirror::View;
use super::readable::{all_left_out, left_out, Readable};
use super::refs_group::{shown_line, PAGE_ROWS};
use super::tools::{at_schema, deadline, locate, plan_read, At};
use super::{Asked, Board};

/// The deepest a call hierarchy is walked.
pub const MAX_DEPTH: u64 = 3;
/// The most functions a walk asks about (its requests).
pub const MAX_NODES: usize = 200;

/// The input's `page` (from 1), `depth` and `direction`, taken out before the address is read.
fn taken(input: &Value, calls: bool) -> Result<(Value, usize, u64, bool), String> {
    let mut rest = input.clone();
    let o = rest
        .as_object_mut()
        .ok_or("invalid input: an object is expected")?;
    let page = match o.remove("page") {
        None => 1,
        Some(p) => match p.as_u64() {
            Some(n) if n >= 1 => n as usize,
            _ => return Err("invalid input: page is a whole number from 1".into()),
        },
    };
    let (depth, direction) = (o.remove("depth"), o.remove("direction"));
    if !calls && (depth.is_some() || direction.is_some()) {
        return Err("invalid input: depth and direction are lsp.calls' alone".into());
    }
    let depth = match depth {
        None => 1,
        Some(d) => match d.as_u64() {
            Some(n) if (1..=MAX_DEPTH).contains(&n) => n,
            _ => return Err(format!("invalid input: depth is 1 to {MAX_DEPTH}")),
        },
    };
    let incoming = match direction.as_ref().map(|d| d.as_str()) {
        None | Some(Some("incoming")) => true,
        Some(Some("outgoing")) => false,
        _ => return Err("invalid input: direction is \"incoming\" or \"outgoing\"".into()),
    };
    Ok((rest, page, depth, incoming))
}

/// One row: a hit at a file's line, shown with that line.
struct Row {
    lead: String,
    path: PathBuf,
    line: u32,
}

/// The rows whose files this session may read (`readable`: a server names any path it likes),
/// and how many were left out. Off the runtime's workers: each file is resolved and judged.
async fn readable_rows(rows: Vec<Row>, r: &Readable) -> (Vec<Row>, usize) {
    let r = r.clone();
    let all = rows.len();
    let kept = tokio::task::spawn_blocking(move || {
        let mut ok: HashMap<PathBuf, bool> = HashMap::new();
        rows.into_iter()
            .filter(|row| {
                *ok.entry(row.path.clone())
                    .or_insert_with(|| r.may(&row.path).is_some())
            })
            .collect::<Vec<Row>>()
    })
    .await
    .unwrap_or_default();
    let left = all - kept.len();
    (kept, left)
}

/// The rows' page `page`, each with its line as the file holds it now (read under `r`), and the
/// head and the next page's call.
async fn paged(
    rows: &[Row],
    page: usize,
    head: String,
    again: &str,
    r: &Readable,
) -> (String, Value) {
    let pages = rows.len().div_ceil(PAGE_ROWS).max(1);
    let page = page.min(pages);
    let mut text = head;
    if pages > 1 {
        text.push_str(&format!(" Page {page} of {pages}."));
    }
    text.push('\n');
    let mut files: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for row in rows.iter().skip((page - 1) * PAGE_ROWS).take(PAGE_ROWS) {
        if !files.contains_key(&row.path) {
            let lines = r.lines(&row.path).await.unwrap_or_default();
            files.insert(row.path.clone(), lines);
        }
        let shown = files[&row.path]
            .get(row.line as usize)
            .map(|l| shown_line(l))
            .unwrap_or_default();
        text.push_str(&format!(
            "{}{}:{}: {shown}\n",
            row.lead,
            row.path.display(),
            row.line + 1
        ));
    }
    if page < pages {
        text.push_str(&format!(
            "… {} more rows: {again} with \"page\": {}\n",
            rows.len() - page * PAGE_ROWS,
            page + 1
        ));
    }
    (
        text,
        json!({"rows": rows.len(), "page": page, "pages": pages}),
    )
}

fn path_of(uri: &str) -> PathBuf {
    theseus_lsp::uri::to_path(uri).unwrap_or_else(|| PathBuf::from(uri))
}

fn kind_of(item: &CallHierarchyItem) -> &'static str {
    SymbolKind(u8::try_from(item.kind).unwrap_or(0)).name()
}

/// `lsp.implementations` (`calls` false) and `lsp.calls`.
pub(super) struct Nav {
    pub board: Arc<Board>,
    pub calls: bool,
}

impl Tool for Nav {
    fn name(&self) -> &'static str {
        match self.calls {
            false => "lsp.implementations",
            true => "lsp.calls",
        }
    }

    fn description(&self) -> &'static str {
        match self.calls {
            false => {
                "Where a trait, interface or abstract method is implemented, from the file's \
                 language server: exact, following types where fs_grep only matches text. Each \
                 implementation with its line, in pages. Name the symbol by its file, its 1-based \
                 line, and its text on that line."
            }
            true => {
                "Who calls a function, or what it calls, from the file's language server: exact, \
                 where fs_grep only matches its name. Direction \"incoming\" (the default) or \
                 \"outgoing\", each call with its line, to a depth of 1 to 3 (default 1), in \
                 pages. Name the function by its file, its 1-based line, and its text on that \
                 line."
            }
        }
    }

    fn input_schema(&self) -> Value {
        let page = json!({"type": "integer", "minimum": 1, "description": "Which page of rows (60 each), from 1; the result names the next."});
        let mut s = match self.calls {
            false => at_schema(json!({ "page": page })),
            true => at_schema(json!({
                "direction": {"type": "string", "enum": ["incoming", "outgoing"], "description": "incoming: who calls it (default); outgoing: what it calls."},
                "depth": {"type": "integer", "minimum": 1, "maximum": MAX_DEPTH, "description": "How many levels of calls (default 1)."},
                "page": page
            })),
        };
        s["properties"]
            .as_object_mut()
            .map(|p| p.remove("include_declaration"));
        s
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
        // A walk asks one request a level at depth 1, and more below it; its bound grows with
        // the depth it may reach.
        Some(deadline(&self.board) * if self.calls { 2 } else { 1 })
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let (input, _, depth, incoming) = taken(input, self.calls)?;
        let a: At = parse(&input)?;
        if input.get("include_declaration").is_some() {
            return Err("invalid input: include_declaration is lsp.references' alone".into());
        }
        let path = ctx.resolve(&a.path);
        let what = match (self.calls, incoming) {
            (false, _) => "implementations of".to_string(),
            (true, true) => format!("calls into (depth {depth})"),
            (true, false) => format!("calls out of (depth {depth})"),
        };
        let summary = format!("{what} `{}` at {}:{}", a.symbol, path.display(), a.line);
        plan_read(&self.board, path, summary)
    }

    fn run_async(&self, input: &Value, ctx: &ToolCtx) -> AsyncRun {
        let (board, input, ctx, calls) =
            (self.board.clone(), input.clone(), ctx.clone(), self.calls);
        Box::pin(async move {
            let (input, page, depth, incoming) = taken(&input, calls).map_err(ToolFailure::new)?;
            let a: At = parse(&input).map_err(ToolFailure::new)?;
            let (at, pos) = locate(&board, &ctx, &a).await?;
            let (live, server) = (&at.live, at.live.server());
            let reader = board.readable(&ctx);
            let mut meta = json!({"server": server, "root": live.root()});
            if incoming || !calls {
                board.uses_opened(&at, &reader, &a.symbol).await;
            }
            let (text, more) = match calls {
                false => {
                    let locs = board
                        .call(
                            live,
                            "textDocument/implementation",
                            live.client.implementation(&at.ask, pos),
                        )
                        .await?;
                    let locs = at.view.locations(locs, &reader).await;
                    implementations(server, &a, &locs, page, &reader).await
                }
                true => {
                    let items = board
                        .call(
                            live,
                            "textDocument/prepareCallHierarchy",
                            live.client.prepare_call_hierarchy(&at.ask, pos),
                        )
                        .await?;
                    if items.is_empty() {
                        return Err(ToolFailure::new(format!(
                            "{} has no call hierarchy at `{}` ({}:{}): name a function or \
                             method on its line",
                            server,
                            a.symbol,
                            at.path.display(),
                            a.line
                        )));
                    }
                    let mut walk = Walk::run(&board, &at, items, depth, incoming).await?;
                    walk.shown_as(&at.view, &reader).await;
                    walk.render(server, &a, page, (depth, incoming), &reader)
                        .await
                }
            };
            if let (Some(m), Value::Object(more)) = (meta.as_object_mut(), more) {
                m.extend(more);
            }
            at.view.marked(&mut meta);
            let text = at.answer(text).await?;
            Ok((ToolOutput { text, meta }, None))
        })
    }
}

/// `lsp.implementations`' answer: one row per implementation, by file and line.
async fn implementations(
    server: &str,
    a: &At,
    locs: &[Location],
    page: usize,
    reader: &Readable,
) -> (String, Value) {
    let mut rows: Vec<Row> = locs
        .iter()
        .map(|l| Row {
            lead: String::new(),
            path: path_of(&l.uri),
            line: l.range.start.line,
        })
        .collect();
    rows.sort_by(|x, y| (&x.path, x.line).cmp(&(&y.path, y.line)));
    rows.dedup_by(|x, y| x.path == y.path && x.line == y.line);
    let (rows, left) = readable_rows(rows, reader).await;
    if rows.is_empty() {
        // Found, and none of them this session's to read: say so, never "finds no" (issue 144).
        let said = match left {
            0 => format!("{server} finds no implementation of `{}`.", a.symbol),
            n => all_left_out(
                server,
                n,
                ("implementation", "implementations"),
                &format!("of `{}`", a.symbol),
            ),
        };
        return (said, json!({"count": 0, "left_out": left}));
    }
    let files: HashSet<&PathBuf> = rows.iter().map(|r| &r.path).collect();
    let head = format!(
        "Implementations of `{}` ({server}): {} in {}. {}",
        a.symbol,
        crate::narrative::count(rows.len() as u64, "implementation", "implementations"),
        crate::narrative::count(files.len() as u64, "file", "files"),
        left_out(left)
    );
    let head = head.trim_end().to_string();
    let (text, mut more) = paged(&rows, page, head, "lsp_implementations", reader).await;
    more["count"] = json!(rows.len());
    more["left_out"] = json!(left);
    (text, more)
}

/// A call hierarchy walked: each function met, its level (0: the one asked about), the one it
/// was met from, and the call sites (file, 0-based line) that connect them.
struct Node {
    item: CallHierarchyItem,
    level: u64,
    parent: Option<usize>,
    sites: Vec<(PathBuf, u32)>,
    /// Its calls are asked for: false for a function already met.
    expand: bool,
}

struct Walk {
    nodes: Vec<Node>,
    /// The walk stopped at [`MAX_NODES`] functions asked about.
    capped: bool,
}

impl Walk {
    async fn run(
        board: &Board,
        at: &Asked,
        items: Vec<CallHierarchyItem>,
        depth: u64,
        incoming: bool,
    ) -> Result<Walk, String> {
        let live = &at.live;
        let key = |i: &CallHierarchyItem| (i.uri.clone(), i.selection_range.start);
        let mut nodes: Vec<Node> = items
            .into_iter()
            .map(|item| Node {
                item,
                level: 0,
                parent: None,
                sites: Vec::new(),
                expand: true,
            })
            .collect();
        let mut walked: HashSet<_> = nodes.iter().map(|n| key(&n.item)).collect();
        let (mut asked, mut capped) = (0usize, false);
        let mut on = 0;
        while on < nodes.len() {
            if nodes[on].level >= depth || !nodes[on].expand {
                on += 1;
                continue;
            }
            if asked >= MAX_NODES {
                capped = true;
                break;
            }
            asked += 1;
            let method = match incoming {
                true => "callHierarchy/incomingCalls",
                false => "callHierarchy/outgoingCalls",
            };
            let calls = board
                .call(live, method, live.client.calls(&nodes[on].item, incoming))
                .await?;
            let level = nodes[on].level + 1;
            for c in calls {
                // Incoming: the sites are in the caller's file; outgoing: in this function's.
                let file = path_of(match incoming {
                    true => &c.item.uri,
                    false => &nodes[on].item.uri,
                });
                let sites = c
                    .ranges
                    .iter()
                    .map(|r| (file.clone(), r.start.line))
                    .collect();
                // One met again is shown, not walked again.
                let expand = walked.insert(key(&c.item));
                nodes.push(Node {
                    item: c.item,
                    level,
                    parent: Some(on),
                    sites,
                    expand,
                });
            }
            on += 1;
        }
        Ok(Walk { nodes, capped })
    }

    /// Every call site as the asked checkout's, those in files that are not the same there left out (`mirror`).
    async fn shown_as(&mut self, view: &View, r: &Readable) {
        for n in &mut self.nodes {
            let sites = std::mem::take(&mut n.sites);
            let paths = view.paths(sites.iter().map(|(p, _)| p.clone()).collect(), r);
            let lines = sites.iter().map(|(_, l)| *l);
            n.sites = paths
                .await
                .into_iter()
                .zip(lines)
                .filter_map(|(p, l)| Some((p?, l)))
                .collect();
        }
    }

    /// The rows, depth first: each call site under the function it was met from.
    async fn render(
        &self,
        server: &str,
        a: &At,
        page: usize,
        (depth, incoming): (u64, bool),
        reader: &Readable,
    ) -> (String, Value) {
        let mut rows = Vec::new();
        let roots: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].parent.is_none())
            .collect();
        let mut stack: Vec<usize> = roots.into_iter().rev().collect();
        while let Some(i) = stack.pop() {
            let n = &self.nodes[i];
            if n.level > 0 {
                let arrow = if incoming { "←" } else { "→" };
                let lead = format!(
                    "{}{arrow} {} ({}) ",
                    "  ".repeat(n.level as usize - 1),
                    n.item.name,
                    kind_of(&n.item)
                );
                for (path, line) in &n.sites {
                    rows.push(Row {
                        lead: lead.clone(),
                        path: path.clone(),
                        line: *line,
                    });
                }
            }
            let children: Vec<usize> = (0..self.nodes.len())
                .filter(|&c| self.nodes[c].parent == Some(i))
                .collect();
            stack.extend(children.into_iter().rev());
        }
        let (rows, left) = readable_rows(rows, reader).await;
        let functions = self.nodes.iter().filter(|n| n.level > 0).count();
        let way = if incoming {
            "Calls into"
        } else {
            "Calls out of"
        };
        if rows.is_empty() {
            let none = if incoming {
                "no caller of"
            } else {
                "no call out of"
            };
            let said = match left {
                0 => format!("{server} finds {none} `{}`.", a.symbol),
                n => {
                    let of = format!(
                        "{} `{}`",
                        if incoming { "into" } else { "out of" },
                        a.symbol
                    );
                    all_left_out(server, n, ("call", "calls"), &of)
                }
            };
            return (
                said,
                json!({"count": 0, "functions": 0, "depth": depth, "left_out": left}),
            );
        }
        let mut head = format!(
            "{way} `{}` ({server}, depth {depth}): {} from {}.",
            a.symbol,
            crate::narrative::count(rows.len() as u64, "call", "calls"),
            crate::narrative::count(functions as u64, "function", "functions"),
        );
        if self.capped {
            head.push_str(&format!(
                " The walk stopped at {MAX_NODES} functions asked about: a smaller depth, or a \
                 function further down, shows the rest."
            ));
        }
        if left > 0 {
            head.push(' ');
            head.push_str(&left_out(left));
        }
        let again = "lsp_calls with the same input";
        let (text, mut more) = paged(&rows, page, head, again, reader).await;
        more["left_out"] = json!(left);
        more["count"] = json!(rows.len());
        more["functions"] = json!(functions);
        more["depth"] = json!(depth);
        more["capped"] = json!(self.capped);
        (text, more)
    }
}

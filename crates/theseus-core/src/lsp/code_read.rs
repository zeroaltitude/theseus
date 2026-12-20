//! `code.read` (issue 136, history #2): one symbol's body by its name path or by a line inside
//! it, with its kind, its span (`lines 40-88`) and a short content hash, its rows numbered as
//! `fs.read` numbers them so a later `fs.read {offset, limit}`, `fs.edit` or `code.replace`
//! composes. And `lsp.definition`'s answer: each definition's enclosing symbol, capped, instead
//! of a fixed window.
//!
//! A read through either hands the file over, so it notes the file for the stale guard
//! (`fs_stale::noted`, a window), as `fs.read` does: a later `fs.edit` or `code.replace` of a
//! file changed since is refused.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_lsp::types::Location;
use theseus_tools::{
    parse, AsyncRun, Backend, Plan, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use super::symbol::{self, Found, Sym};
use super::tools::{deadline, place, plan_read};
use super::{Board, Live};

/// The most lines a definition's body shows; past them, where to read on.
pub(super) const MAX_BODY_LINES: usize = 80;

/// A symbol named by a call: a name path, or a line inside it, or both.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Named {
    pub path: String,
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub kind: Option<String>,
}

impl Named {
    /// What a plan's summary says of it.
    pub fn said(&self) -> String {
        match (&self.symbol, self.line) {
            (Some(s), Some(l)) => format!("`{s}` at line {l}"),
            (Some(s), None) => format!("`{s}`"),
            (None, Some(l)) => format!("the symbol at line {l}"),
            (None, None) => "nothing".into(),
        }
    }

    pub fn check(&self) -> Result<(), String> {
        match (&self.symbol, self.line) {
            (None, None) => Err("invalid input: give symbol (a name or a name path such as \
                                 Ledger::total) or line (a line inside it), or both"
                .into()),
            (_, Some(0)) => Err("invalid input: line is 1-based".into()),
            _ => Ok(()),
        }
    }
}

pub(super) fn named_schema(extra: Value) -> Value {
    let mut s = json!({
        "type": "object",
        "properties": {
            "path": {"type": "string", "description": "The file, absolute or relative to the working directory."},
            "symbol": {"type": "string", "description": "The symbol's name, or its name path: Ledger::total, Ledger.total, or a bare total."},
            "line": {"type": "integer", "minimum": 1, "description": "A 1-based line inside the symbol (as fs_read numbers it): the innermost symbol holding it, or, with symbol, the one of that name holding it."},
            "kind": {"type": "string", "description": "Only symbols of this kind: function, method, struct, class, enum, interface, module, constant, field, ... (fn and def mean a function or a method)."}
        },
        "required": ["path"]
    });
    if let (Some(p), Value::Object(e)) = (s["properties"].as_object_mut(), extra) {
        p.extend(e);
    }
    s
}

/// A symbol found in a file: it, its widened first line, and the file's lines now.
pub(super) struct Located {
    pub sym: Sym,
    /// Its first line (0-based) widened over its docs and attributes.
    pub first: usize,
    pub lines: Vec<String>,
}

impl Located {
    pub fn hash(&self) -> String {
        symbol::hash(&self.lines, self.first, self.sym.end)
    }

    pub fn span(&self) -> String {
        symbol::span(self.first, self.sym.end)
    }
}

/// The one symbol `n` names in `path` among `syms`, or a sentence the model can act on: the
/// candidates of an ambiguous name, or, for none, the file's top symbols.
pub(super) fn pick(path: &Path, syms: &[Sym], n: &Named) -> Result<Sym, String> {
    let line = n.line.map(|l| l as usize - 1);
    let found = match &n.symbol {
        Some(q) => symbol::find(syms, q, n.kind.as_deref(), line),
        None => match symbol::enclosing(syms, line.unwrap_or(0)) {
            Some(s) => Found::One(s),
            None => Found::None,
        },
    };
    match found {
        Found::One(s) => Ok(s.clone()),
        Found::Many(m) => Err(format!(
            "{} names {} symbols in {}; name one by its path (Ledger::total), its kind, or a line \
             inside it:\n{}",
            n.symbol.as_deref().unwrap_or("that"),
            m.len(),
            path.display(),
            symbol::candidates(path, &m)
        )),
        Found::None => {
            let top: Vec<String> = syms
                .iter()
                .filter(|s| s.chain.is_empty())
                .take(30)
                .map(|s| format!("{} {}", s.kind.name(), s.name))
                .collect();
            let what = match (&n.symbol, n.line) {
                (Some(q), Some(l)) => format!("no symbol `{q}` holds line {l} of"),
                (Some(q), None) => format!(
                    "no symbol `{q}`{} in",
                    match &n.kind {
                        Some(k) => format!(" of kind {k}"),
                        None => String::new(),
                    }
                ),
                (None, Some(l)) => format!("line {l} is inside no symbol of"),
                (None, None) => "nothing named in".into(),
            };
            Err(format!(
                "{what} {}. Its top-level symbols: {}. lsp_symbols {{path}} lists them all.",
                path.display(),
                match top.is_empty() {
                    true => "none".to_string(),
                    false => top.join(", "),
                }
            ))
        }
    }
}

impl Board {
    /// The symbol `n` names: its file's server (started when it is not up, but never cold in
    /// the calling self session's own tree: `self_tree`), its symbols, the one named, widened,
    /// with the file's lines as they are now.
    pub(super) async fn locate_named(
        self: &Arc<Self>,
        ctx: &ToolCtx,
        n: &Named,
    ) -> Result<(PathBuf, Located, Arc<Live>), String> {
        let (path, syms, live) = self.symbols_named(ctx, n).await?;
        Self::locate_in(path, &syms, live, n).await
    }

    /// The file `n` names, its server and its symbols.
    pub(super) async fn symbols_named(
        self: &Arc<Self>,
        ctx: &ToolCtx,
        n: &Named,
    ) -> Result<(PathBuf, Vec<Sym>, Arc<Live>), String> {
        let path = ctx.resolve(&n.path);
        let (spec, root) = self.server_for(&path)?;
        let live = self.live_for_code(ctx, &spec, &root, &path).await?;
        let syms = self.symbols_in(&live, &path).await?;
        Ok((path, syms, live))
    }

    /// The symbol `n` names among `syms`, widened, with the file's lines as they are now.
    async fn locate_in(
        path: PathBuf,
        syms: &[Sym],
        live: Arc<Live>,
        n: &Named,
    ) -> Result<(PathBuf, Located, Arc<Live>), String> {
        let sym = pick(&path, syms, n)?;
        let lines = symbol::lines_now(&path).await?;
        if sym.end >= lines.len() {
            return Err(format!(
                "{}'s server places {} at {}, past the file's {} lines: it has not caught up with \
                 the file yet; ask again",
                live.server(),
                sym.name,
                symbol::span(sym.start, sym.end),
                lines.len()
            ));
        }
        let first = symbol::widen(&lines, sym.start, &path);
        Ok((path, Located { sym, first, lines }, live))
    }
}

/// The rows of lines `first..=last` (0-based) of `lines`, as `fs.read` shows them, and the last
/// line shown (1-based).
pub(super) fn rows(lines: &[String], first: usize, last: usize, ctx: &ToolCtx) -> (String, usize) {
    let text = lines.join("\n");
    let (out, shown) = theseus_tools::fs::numbered_rows(&text, first + 1, last + 1 - first, ctx);
    (out, shown.unwrap_or(first))
}

pub(super) struct CodeRead(pub Arc<Board>);

impl Tool for CodeRead {
    fn name(&self) -> &'static str {
        "code.read"
    }

    fn description(&self) -> &'static str {
        "Read one symbol by name, not the whole file: a function, method, struct or class, by \
         its name or name path (Ledger::total) or a line inside it. It comes from the file's \
         language server, its body with line numbers as fs_read gives them, its kind, its lines \
         (lines 40-88), and a hash code_replace can check. Its docs and attributes are included. \
         A name that fits several symbols lists them."
    }

    fn input_schema(&self) -> Value {
        named_schema(json!({}))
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
        let n: Named = parse(input)?;
        n.check()?;
        let path = ctx.resolve(&n.path);
        let summary = format!("read {} in {}", n.said(), path.display());
        plan_read(&self.0, path, summary)
    }

    fn run_async(&self, input: &Value, ctx: &ToolCtx) -> AsyncRun {
        let (board, input, ctx) = (self.0.clone(), input.clone(), ctx.clone());
        Box::pin(async move {
            let n: Named = parse(&input).map_err(ToolFailure::new)?;
            n.check().map_err(ToolFailure::new)?;
            // A bare line inside no symbol (a comment, an import, a blank between two
            // functions) is not a failure: it gets the lines around it, as a definition in no
            // symbol does, and says where the symbols are.
            if n.symbol.is_none() {
                let (path, syms, live) = board.symbols_named(&ctx, &n).await?;
                let at = n.line.map_or(0, |l| l as usize - 1);
                if symbol::enclosing(&syms, at).is_none() {
                    let lines = symbol::lines_now(&path).await?;
                    return Ok((gap(&path, &syms, &lines, at, &live, &ctx)?, None));
                }
                let found = Board::locate_in(path, &syms, live, &n).await?;
                return Ok((read_located(found, &ctx), None));
            }
            let found = board.locate_named(&ctx, &n).await?;
            Ok((read_located(found, &ctx), None))
        })
    }
}

/// What `code.read` says of a line that no symbol holds: the lines around it (two before, four
/// after), and the top-level symbols nearest to it, so a model can read one by name.
fn gap(
    path: &Path,
    syms: &[Sym],
    lines: &[String],
    at: usize,
    live: &Arc<Live>,
    ctx: &ToolCtx,
) -> Result<ToolOutput, String> {
    if at >= lines.len() {
        return Err(format!(
            "line {} is past the end of {}, which has {} lines",
            at + 1,
            path.display(),
            lines.len()
        ));
    }
    let from = at.saturating_sub(2);
    let to = (at + 4).min(lines.len() - 1);
    let (body, _) = rows(lines, from, to, ctx);
    theseus_tools::fs_stale::noted(ctx, path, theseus_tools::reads::Whole::No);
    let mut near: Vec<&Sym> = syms.iter().filter(|s| s.chain.is_empty()).collect();
    near.sort_by_key(|s| s.start.abs_diff(at).min(s.end.abs_diff(at)));
    let near: Vec<String> = near
        .iter()
        .take(3)
        .map(|s| {
            format!(
                "{} {} ({})",
                s.kind.name(),
                s.name,
                symbol::span(s.start, s.end)
            )
        })
        .collect();
    let mut text = format!(
        "{}: line {} is inside no symbol; lines {}-{} around it\n{body}",
        path.display(),
        at + 1,
        from + 1,
        to + 1
    );
    if !near.is_empty() {
        text.push_str(&format!(
            "[nearest symbols: {}; code_read {{path, symbol}} reads one]\n",
            near.join(", ")
        ));
    }
    let meta = json!({
        "path": path, "symbol": null, "line": at + 1,
        "from": from + 1, "to": to + 1,
        "lines_total": lines.len(), "server": live.server(), "root": live.root(),
    });
    Ok(ToolOutput { text, meta })
}

/// The answer for a symbol found: its body, span, hash, and what a replace would refuse.
fn read_located(found: (PathBuf, Located, Arc<Live>), ctx: &ToolCtx) -> ToolOutput {
    let (path, at, live) = found;
    let (body, last) = rows(&at.lines, at.first, at.sym.end, ctx);
    theseus_tools::fs_stale::noted(ctx, &path, theseus_tools::reads::Whole::No);
    let name = symbol::path_of(&at.sym, symbol::sep_for(&path));
    let hash = at.hash();
    let mut text = format!(
        "{}: {} {name}, {} (hash {hash})\n{body}",
        path.display(),
        at.sym.kind.name(),
        at.span(),
    );
    if last < at.sym.end + 1 {
        text.push_str(&format!(
            "[showing lines {}-{last} of the symbol's {}; fs_read with offset={} and \
             limit={} reads on]\n",
            at.first + 1,
            at.span(),
            last + 1,
            at.sym.end + 1 - last
        ));
    }
    // Its span is whole lines, as code_replace replaces them: one shared with other
    // code is said, since a replace refuses it.
    let shared = symbol::shared_line(&at.lines, &at.sym, &path);
    if let Some(n) = shared {
        text.push_str(&format!(
            "[line {} holds other code too: code_replace refuses `{name}`; fs_edit \
             changes it]\n",
            n + 1
        ));
    }
    let meta = json!({
        "path": path, "symbol": name, "kind": at.sym.kind.name(),
        "from": at.first + 1, "to": at.sym.end + 1, "hash": hash,
        "lines_total": at.lines.len(), "server": live.server(), "root": live.root(),
        "shared_line": shared.map(|n| n + 1),
    });
    ToolOutput { text, meta }
}

/// `lsp.definition`'s answer: each definition (at most ten) with its enclosing symbol's body,
/// widened over its docs, at most [`MAX_BODY_LINES`] lines with where to read on; a definition
/// in a file no ready server answers for, or inside no symbol, gets the lines around it. Each
/// file shown is noted as read. A file this session may not read (`readable`: the server names
/// any path it likes) is neither read nor opened in a server; the answer counts it.
pub(super) async fn definitions(
    board: &Arc<Board>,
    live: &Arc<Live>,
    symbol_text: &str,
    locs: &[Location],
    ctx: &ToolCtx,
) -> String {
    const MAX: usize = 10;
    if locs.is_empty() {
        return format!("No definition found for `{symbol_text}`.");
    }
    let mut out = Vec::new();
    let (reader, mut left) = (board.readable(ctx), 0);
    for l in locs.iter().take(MAX) {
        let path = theseus_lsp::uri::to_path(&l.uri).unwrap_or_else(|| PathBuf::from(&l.uri));
        let Some(lines) = reader.lines(&path).await else {
            left += 1;
            continue;
        };
        let at = l.range.start.line as usize;
        let here = place(&path, &l.range, &lines);
        // The server that answered, for a file under its root; else one ready for the file.
        let server = match path.starts_with(live.root()) {
            true => Some(live.clone()),
            false => board.ready_for(&path),
        };
        let sym = match server {
            Some(s) => board
                .symbols_in(&s, &path)
                .await
                .ok()
                .and_then(|syms| symbol::enclosing(&syms, at).cloned()),
            None => None,
        }
        .filter(|s| s.end < lines.len());
        let block = match sym {
            Some(s) => {
                let first = symbol::widen(&lines, s.start, &path);
                let last = s.end.min(first + MAX_BODY_LINES - 1);
                let (body, shown) = rows(&lines, first, last, ctx);
                let mut b = format!(
                    "{here} — {} {}, {}\n{body}",
                    s.kind.name(),
                    symbol::path_of(&s, symbol::sep_for(&path)),
                    symbol::span(first, s.end)
                );
                if shown < s.end + 1 {
                    b.push_str(&format!(
                        "… {} more lines: code_read {{path, line: {}}} or fs_read offset={} \
                         limit={} shows them\n",
                        s.end + 1 - shown,
                        at + 1,
                        shown + 1,
                        s.end + 1 - shown
                    ));
                }
                b
            }
            None => {
                let from = at.saturating_sub(2);
                let to = (at + 4).min(lines.len().saturating_sub(1));
                let (body, _) = rows(&lines, from, to.max(from), ctx);
                format!("{here} — lines {}-{} around it\n{body}", from + 1, to + 1)
            }
        };
        if !lines.is_empty() {
            theseus_tools::fs_stale::noted(ctx, &path, theseus_tools::reads::Whole::No);
        }
        out.push(block.trim_end().to_string());
    }
    if locs.len() > MAX {
        out.push(format!(
            "…[{} more definitions not shown]",
            locs.len() - MAX
        ));
    }
    if left > 0 {
        out.push(super::readable::left_out(left));
    }
    out.join("\n\n")
}

/// The most characters a hover shows.
pub(super) const MAX_HOVER_CHARS: usize = 4_000;

/// A hover's text, cut at [`MAX_HOVER_CHARS`] with the count of what was cut.
pub(super) fn hover_capped(text: String) -> String {
    // Through `scrub::safe`: a hover can quote the source, and a cut must never leave part of a
    // known value that the outbound redaction would then not recognise.
    match crate::scrub::safe::head(&text, MAX_HOVER_CHARS) {
        (_, false) => text,
        (kept, true) => {
            let rest = text.chars().count() - kept.chars().count();
            format!(
                "{kept}\n…[{rest} more characters of the hover not shown: lsp_definition or \
                 code_read shows the symbol itself]"
            )
        }
    }
}

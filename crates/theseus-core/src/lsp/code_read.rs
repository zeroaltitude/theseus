//! `code.read` (issue 136, history #2): one symbol's body by its name path or by a line inside
//! it, with its kind, its span (`lines 40-88`) and a short content hash, its rows numbered as
//! `fs.read` numbers them so a later `fs.read {offset, limit}`, `fs.edit` or `code.replace`
//! composes. With no file it finds the symbols by their names alone, several at once (`names`, issue 162). And
//! `lsp.definition`'s answer: each definition's enclosing symbol, capped, instead of a fixed window.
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
use super::{Asked, Board};

/// The most lines a definition's body shows; past them, where to read on.
pub(super) const MAX_BODY_LINES: usize = 80;

/// What a call of `code.read` asks: symbols by name, wherever they are; or one by its file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    #[serde(default)]
    symbols: Vec<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    kind: Option<String>,
}

/// What a call of `code.read` comes to.
enum Read {
    One(Named),
    /// These names, in this folder or, with none, in the checkout.
    Names(Vec<String>, Option<String>),
}

impl ReadArgs {
    fn read(self, ctx: &ToolCtx) -> Result<Read, String> {
        let mut names = self.symbols;
        if let (None, false, Some(path)) = (
            &names.first(),
            super::names::folder(ctx, self.path.as_deref()),
            &self.path,
        ) {
            let one = Named {
                path: path.clone(),
                symbol: self.symbol,
                line: self.line,
                kind: self.kind,
            };
            one.check()?;
            return Ok(Read::One(one));
        }
        if self.line.is_some() || self.kind.is_some() {
            return Err(
                "invalid input: line and kind are of one file's symbol: give its path and symbol"
                    .into(),
            );
        }
        names.extend(self.symbol);
        names.retain(|n| !n.trim().is_empty());
        let mut seen = std::collections::BTreeSet::new();
        names.retain(|n| seen.insert(n.clone()));
        match names.len() {
            0 => Err("invalid input: give symbols, the names to read (Ledger::total)".into()),
            n if n > super::names::MAX_NAMES => Err(format!(
                "invalid input: at most {} symbols a call, and this names {n}",
                super::names::MAX_NAMES
            )),
            _ => Ok(Read::Names(names, self.path)),
        }
    }
}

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
    /// The symbol `n` names: its file's server connected to, its symbols, the one named, widened, with the file's
    /// lines as they are now.
    pub(super) async fn locate_named(
        self: &Arc<Self>,
        ctx: &ToolCtx,
        n: &Named,
    ) -> Result<(Asked, Located), String> {
        let (at, syms) = self.symbols_named(ctx, n).await?;
        Self::locate_in(at, &syms, n).await
    }

    /// The file `n` names, as its server knows it, and its symbols.
    pub(super) async fn symbols_named(
        self: &Arc<Self>,
        ctx: &ToolCtx,
        n: &Named,
    ) -> Result<(Asked, Vec<Sym>), String> {
        let at = self.asked(&ctx.resolve(&n.path)).await?;
        let syms = self.symbols_in(&at.live, &at.ask).await?;
        Ok((at, syms))
    }

    /// The symbol `n` names among `syms`, widened, with the file's lines as they are now.
    async fn locate_in(at: Asked, syms: &[Sym], n: &Named) -> Result<(Asked, Located), String> {
        let path = &at.path;
        let sym = pick(path, syms, n)?;
        let lines = symbol::lines_now(path).await?;
        if sym.end >= lines.len() {
            return Err(format!(
                "{}'s server places {} at {}, past the file's {} lines: it has not caught up with \
                 the file yet; ask again",
                at.live.server(),
                sym.name,
                symbol::span(sym.start, sym.end),
                lines.len()
            ));
        }
        let first = symbol::widen(&lines, sym.start, path);
        Ok((at, Located { sym, first, lines }))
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
        "Read functions, types and other symbols by name, wherever they are: {symbols: \
         [\"Ledger::total\", \"parse\"]}, up to 8 at once, with no file or line to find first. Each \
         comes whole, its docs and attributes too, with its file, its line numbers as fs_read \
         gives them, and a hash code_replace can check. A name that several symbols have lists \
         them: name one by its path (Ledger::total), or give path, its file or a folder. {path, \
         line} reads the symbol around a line."
    }

    fn input_schema(&self) -> Value {
        let mut s = named_schema(json!({
            "symbols": {"type": "array", "items": {"type": "string"}, "maxItems": super::names::MAX_NAMES, "description": "The symbols to read, by name or name path: [\"Ledger::total\", \"parse\"]."},
            "path": {"type": "string", "description": "Only to tell two of one name apart, or with line: the file, or a folder, it is in."}
        }));
        s["required"] = json!([]);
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
        Some(deadline(&self.0))
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        match parse::<ReadArgs>(input)?.read(ctx)? {
            Read::One(n) => {
                let path = ctx.resolve(&n.path);
                let summary = format!("read {} in {}", n.said(), path.display());
                plan_read(&self.0, path, summary)
            }
            Read::Names(names, path) => {
                let what = format!("read `{}`", names.join("`, `"));
                super::names::plan(&self.0, ctx, path.as_deref(), what)
            }
        }
    }

    fn run_async(&self, input: &Value, ctx: &ToolCtx) -> AsyncRun {
        let (board, input, ctx) = (self.0.clone(), input.clone(), ctx.clone());
        Box::pin(async move {
            let args: ReadArgs = parse(&input).map_err(ToolFailure::new)?;
            let n = match args.read(&ctx).map_err(ToolFailure::new)? {
                Read::One(n) => n,
                Read::Names(names, path) => {
                    let out = by_names(&board, &ctx, &names, path.as_deref()).await?;
                    return Ok((out, None));
                }
            };
            // A bare line inside no symbol (a comment, an import, a blank between two
            // functions) is not a failure: it gets the lines around it, as a definition in no
            // symbol does, and says where the symbols are.
            let (at, mut out) = match &n.symbol {
                None => {
                    let (at, syms) = board.symbols_named(&ctx, &n).await?;
                    let line = n.line.map_or(0, |l| l as usize - 1);
                    if symbol::enclosing(&syms, line).is_none() {
                        let lines = symbol::lines_now(&at.path).await?;
                        let out = gap(&at, &syms, &lines, line, &ctx)?;
                        (at, out)
                    } else {
                        let (at, found) = Board::locate_in(at, &syms, &n).await?;
                        let out =
                            read_located(&at.path, at.live.server(), at.live.root(), &found, &ctx);
                        (at, out)
                    }
                }
                Some(name) => {
                    let (at, found) = match board.locate_named(&ctx, &n).await {
                        Ok(found) => found,
                        Err(why) => {
                            let file = [ctx.resolve(&n.path)];
                            let text = match n.line {
                                None => board.from_text(&ctx, name, &file).await,
                                Some(_) => None,
                            };
                            return match text {
                                Some(out) => Ok((out, None)),
                                None => Err(why.into()),
                            };
                        }
                    };
                    let out =
                        read_located(&at.path, at.live.server(), at.live.root(), &found, &ctx);
                    (at, out)
                }
            };
            at.view.marked(&mut out.meta);
            out.text = at.answer(out.text).await?;
            Ok((out, None))
        })
    }
}

/// What `code.read` says of a line that no symbol holds: the lines around it (two before, four
/// after), and the top-level symbols nearest to it, so a model can read one by name.
fn gap(
    asked: &Asked,
    syms: &[Sym],
    lines: &[String],
    at: usize,
    ctx: &ToolCtx,
) -> Result<ToolOutput, String> {
    let (path, live) = (&asked.path, &asked.live);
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

/// The most symbols of one name that are read when several have it; more are listed.
const SAME_NAME: usize = 3;

/// `code.read` of `names` alone (issue 162): each found by `names`, and read. One that a few symbols have reads them all,
/// since they are what was asked for; more are listed. A declaration in a file its server cannot be given is read from
/// the file's text ([`super::unoutlined`]). What no symbol has is said, and is an error only when it is all.
async fn by_names(
    board: &Arc<Board>,
    ctx: &ToolCtx,
    names: &[String],
    path: Option<&str>,
) -> Result<ToolOutput, ToolFailure> {
    let hunt = board
        .hunt(ctx, super::names::place(board, ctx, path)?, names, false)
        .await?;
    let reader = board.readable(ctx);
    let (mut out, mut read) = (Vec::new(), Vec::new());
    for n in &hunt.names {
        let unread: Vec<PathBuf> = n
            .declared
            .iter()
            .filter(|p| n.defs.iter().all(|d| d.path != **p))
            .cloned()
            .collect();
        let text = board.from_text(ctx, &n.name, &unread).await;
        if n.defs.is_empty() {
            if text.is_none() {
                out.push(hunt.none(n));
            }
        } else if n.defs.len() > SAME_NAME {
            out.push(super::names::several(n));
            read.push(json!({"symbol": n.name, "places": n.defs.len()}));
        } else {
            for d in &n.defs {
                // The outline is of the text it was made from: a file changed since is said to be, and never shown by
                // its lines.
                let lines = reader.lines(&d.path).await.unwrap_or_default();
                if lines != *d.lines || d.sym.end >= lines.len() {
                    let (said, server) = (d.said(), &d.server);
                    out.push(format!(
                        "{said}: changed while {server} answered: ask again"
                    ));
                    continue;
                }
                let first = symbol::widen(&lines, d.sym.start, &d.path);
                let at = Located {
                    sym: d.sym.clone(),
                    first,
                    lines,
                };
                let one = read_located(&d.path, &d.server, &d.root, &at, ctx);
                out.push(one.text.trim_end().to_string());
                read.push(one.meta);
            }
            out.extend(n.left());
            if let [d] = &n.defs[..] {
                out.extend(used_elsewhere(n, d, path.is_some()));
            }
        }
        if let Some(t) = text {
            out.push(t.text.trim_end().to_string());
            read.push(t.meta);
        }
    }
    if read.is_empty() {
        return Err(ToolFailure::new(out.join("\n")));
    }
    out.extend(hunt.from.iter().cloned());
    let meta = match &read[..] {
        [one] => one.clone(),
        many => json!({"symbols": many, "server": many[0]["server"], "root": many[0]["root"]}),
    };
    Ok(ToolOutput {
        text: format!("{}\n", out.join("\n\n")),
        meta,
    })
}

/// Who may use a symbol just read: on how many lines its word is, which the search counted anyway, and the call that has its
/// true uses. Read in a file or a folder that was given (`within`), it is named by its place: elsewhere others may have the
/// name.
fn used_elsewhere(n: &super::names::Named, d: &super::names::Def, within: bool) -> Option<String> {
    use crate::narrative::count;
    let mut call = match within {
        true => json!({"path": d.path, "line": d.sym.at + 1, "symbol": d.word}),
        false => json!({"symbol": n.name}),
    };
    if let Some(which) = d.occurrence().filter(|_| within) {
        call["occurrence"] = json!(which);
    }
    (n.lines > 1).then(|| {
        format!(
            "[`{}` is on {} in {}, its definition among them; lsp_references {call} has its true uses]",
            d.word,
            count(n.lines as u64, "line", "lines"),
            count(n.files as u64, "file", "files"),
        )
    })
}

/// The answer for a symbol found: its body, span, hash, and what a replace would refuse.
fn read_located(path: &Path, server: &str, root: &Path, at: &Located, ctx: &ToolCtx) -> ToolOutput {
    let (body, last) = rows(&at.lines, at.first, at.sym.end, ctx);
    theseus_tools::fs_stale::noted(ctx, path, theseus_tools::reads::Whole::No);
    let name = symbol::path_of(&at.sym, symbol::sep_for(path));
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
    let shared = symbol::shared_line(&at.lines, &at.sym, path);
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
        "lines_total": at.lines.len(), "server": server, "root": root,
        "shared_line": shared.map(|n| n + 1),
    });
    ToolOutput { text, meta }
}

/// `lsp.definition`'s answer: each definition (at most ten) with its enclosing symbol's body,
/// widened over its docs, at most [`MAX_BODY_LINES`] lines with where to read on; a definition
/// in a file the server that answered does not serve, or inside no symbol, gets the lines around it. Each
/// file shown is noted as read. A file this session may not read (`readable`: the server names
/// any path it likes) is neither read nor opened in a server; the answer counts it.
pub(super) async fn definitions(
    board: &Arc<Board>,
    asked: &Asked,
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
        let sym = board
            .symbols_beside(asked, &path)
            .await
            .and_then(|syms| symbol::enclosing(&syms, at).cloned())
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

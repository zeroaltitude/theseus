//! `code.replace` (issue 136, history #1): replace a symbol's whole span, as `code.read` reports
//! it (its docs and attributes included), by its address, with no old text to copy; or several
//! symbols of one file in one call (`edits`), all checked before any is written, spliced bottom
//! up, all or none.
//!
//! **The stale contract** (`docs/design/code-intelligence.md`, item 5). A replace is refused,
//! nothing written, when what it replaces may not be what the model saw:
//! 1. a site with `expect_hash` (the hash `code.read` returned) is checked against its symbol's
//!    span now: the rest of the file may have changed, the symbol may not;
//! 2. a site without one needs this session to have read the file through any reading tool
//!    (`fs.read`, `code.read`, `lsp.definition`'s body: each notes it, as `fs_stale` records),
//!    and the file unchanged since (`fs_stale::fresh`);
//! 3. a site with neither, in a file this session never read, is refused with how to read it:
//!    unlike `fs.edit`, whose `old_string` proves the model saw the text, a replace by address
//!    carries no proof of its own.
//!
//! **The write** is `fs.edit`'s: one `Write` resource for the gate (the floor, approvals, the
//! outside-roots label), `write_atomic` with the call's umask, the stale note moved on
//! (`fs_stale::wrote`, a window), `meta.diff` as the file tools give it, and the edit block
//! (`lsp::edits`, `EDITS`), whose diagnostics ride on its result as on `fs.edit`'s.

use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::{
    parse, Access, AsyncRun, Backend, Plan, Resource, Retry, Tool, ToolClass, ToolCtx, ToolFailure,
    ToolOutput,
};

use super::code_read::{named_schema, pick, Named};
use super::symbol::{self, Sym};
use super::tools::deadline;
use super::Board;

/// The most sites one call replaces.
pub(super) const MAX_SITES: usize = 20;

/// One site of an `edits` list.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    kind: Option<String>,
    new_text: String,
    #[serde(default)]
    expect_hash: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    path: String,
    #[serde(default)]
    symbol: Option<String>,
    #[serde(default)]
    line: Option<u32>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    new_text: Option<String>,
    #[serde(default)]
    expect_hash: Option<String>,
    #[serde(default)]
    edits: Option<Vec<Site>>,
}

impl Args {
    /// The call's sites, each a symbol named in its file with its new text and hash.
    fn sites(&self) -> Result<Vec<(Named, String, Option<String>)>, String> {
        let single = self.symbol.is_some() || self.line.is_some() || self.new_text.is_some();
        let named = |symbol: &Option<String>, line, kind: &Option<String>| Named {
            path: self.path.clone(),
            symbol: symbol.clone(),
            line,
            kind: kind.clone(),
        };
        let sites: Vec<(Named, String, Option<String>)> = match (&self.edits, single) {
            (Some(_), true) => {
                return Err(
                    "invalid input: give either symbol (or line) with new_text, or \
                            edits, not both"
                        .into(),
                )
            }
            (Some(e), false) => e
                .iter()
                .map(|s| {
                    (
                        named(&s.symbol, s.line, &s.kind),
                        s.new_text.clone(),
                        s.expect_hash.clone(),
                    )
                })
                .collect(),
            (None, _) => {
                let new = self.new_text.clone().ok_or(
                    "invalid input: new_text is the symbol's whole new text (its docs and \
                     attributes included, as code_read shows its span)",
                )?;
                vec![(
                    named(&self.symbol, self.line, &self.kind),
                    new,
                    self.expect_hash.clone(),
                )]
            }
        };
        if sites.is_empty() || sites.len() > MAX_SITES {
            return Err(format!("invalid input: edits holds 1 to {MAX_SITES} sites"));
        }
        for (n, _, _) in &sites {
            n.check()?;
        }
        Ok(sites)
    }
}

/// One site found: its symbol, its widened span (0-based, inclusive), its new text and hash.
struct Found {
    sym: Sym,
    name: String,
    first: usize,
    new_text: String,
    expect: Option<String>,
}

/// Why a site may not be written now, or `None`: the stale contract (module docs).
fn stale(ctx: &ToolCtx, path: &Path, lines: &[String], f: &Found) -> Option<ToolFailure> {
    if let Some(h) = &f.expect {
        let now = symbol::hash(lines, f.first, f.sym.end);
        return (*h != now).then(|| {
            ToolFailure::refusal(format!(
                "`{}` in {} changed since code_read gave hash {h}: nothing was written. Read it \
                 again (code_read), then replace it.",
                f.name,
                path.display()
            ))
        });
    }
    let read = ctx.reads.as_ref().and_then(|r| r.mark_of(path)).is_some();
    if !read {
        return Some(ToolFailure::refusal(format!(
            "{} was not read in this session, so a replace by address has nothing to check \
             against: nothing was written. Read the symbol first (code_read {{path, symbol}} \
             returns its body and a hash to pass as expect_hash), or read the file, then replace.",
            path.display()
        )));
    }
    theseus_tools::fs_stale::fresh(ctx, path).err()
}

/// `before` with each site's lines replaced by its new text, bottom up; the line ending of each
/// span's last line is kept, and a span with CRLF endings gets them on its new lines.
fn splice(before: &str, sites: &[&Found]) -> String {
    // Each line's byte range without its ending, and its ending.
    let mut rows: Vec<(usize, usize, usize)> = Vec::new();
    let mut at = 0;
    for l in before.split_inclusive('\n') {
        let body = l.trim_end_matches('\n').trim_end_matches('\r').len();
        rows.push((at, at + body, at + l.len()));
        at += l.len();
    }
    let mut out = before.to_string();
    let mut order: Vec<&&Found> = sites.iter().collect();
    order.sort_by_key(|f| std::cmp::Reverse(f.first));
    for f in order {
        let (from, to) = (rows[f.first].0, rows[f.sym.end].1);
        let crlf = before[from..rows[f.sym.end].2].contains("\r\n");
        let mut new = f
            .new_text
            .strip_suffix('\n')
            .unwrap_or(&f.new_text)
            .to_string();
        new = new.strip_suffix('\r').unwrap_or(&new).to_string();
        if crlf && !new.contains("\r\n") {
            new = new.replace('\n', "\r\n");
        }
        out.replace_range(from..to, &new);
    }
    out
}

pub(super) struct CodeReplace(pub Arc<Board>);

impl Tool for CodeReplace {
    fn name(&self) -> &'static str {
        "code.replace"
    }

    fn description(&self) -> &'static str {
        "Replace one symbol's whole text by its name, with no old text to copy, unlike fs_edit: \
         its span as code_read shows it, docs and attributes included, or several in one file \
         (edits). Name it by its name or name path (Ledger::total). Refused if it changed since \
         you read it: pass expect_hash from code_read, or read the file first. Returns the diff, \
         the new spans, and the file's diagnostics."
    }

    fn input_schema(&self) -> Value {
        let site = named_schema(json!({
            "new_text": {"type": "string", "description": "The symbol's whole new text."},
            "expect_hash": {"type": "string", "description": "The hash code_read returned: refused if the symbol changed since."}
        }));
        let mut s = site.clone();
        s["properties"]["edits"] = json!({
            "type": "array",
            "maxItems": MAX_SITES,
            "description": "Several symbols of this file at once, each {symbol or line, kind?, new_text, expect_hash?}; all checked first, then written together, or none.",
            "items": {
                "type": "object",
                "properties": {
                    "symbol": site["properties"]["symbol"].clone(),
                    "line": site["properties"]["line"].clone(),
                    "kind": site["properties"]["kind"].clone(),
                    "new_text": site["properties"]["new_text"].clone(),
                    "expect_hash": site["properties"]["expect_hash"].clone()
                },
                "required": ["new_text"]
            }
        });
        s
    }

    fn class(&self) -> ToolClass {
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    fn deadline(&self) -> Option<std::time::Duration> {
        Some(deadline(&self.0))
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let a: Args = parse(input)?;
        let sites = a.sites()?;
        let path = ctx.resolve(&a.path);
        self.0.serves(&path)?;
        let names: Vec<String> = sites.iter().map(|(n, _, _)| n.said()).collect();
        Ok(Plan {
            resources: vec![Resource {
                path: path.clone(),
                access: Access::Write,
            }],
            summary: format!("replace {} in {}", names.join(", "), path.display()),
            ..Default::default()
        })
    }

    fn run_async(&self, input: &Value, ctx: &ToolCtx) -> AsyncRun {
        let (board, input, ctx) = (self.0.clone(), input.clone(), ctx.clone());
        Box::pin(async move {
            let a: Args = parse(&input).map_err(ToolFailure::new)?;
            let sites = a.sites().map_err(ToolFailure::new)?;
            // Where the symbol is, is a read-only question: in a mirror's file that is the same as the served one its
            // spans are the served one's, and the write is this checkout's alone. Its next replace of that file is
            // refused, since the two then differ.
            let at = board.asked(&ctx.resolve(&a.path)).await?;
            let syms = board.symbols_in(&at.live, &at.ask).await?;
            let found = found(&at.path, &syms, sites).await?;
            // The spans are of the served file the server read: used only while that is this very text.
            at.still(Some(&found.0))
                .await
                .map_err(|why| ToolFailure::new(format!("{why}. Nothing was written.")))?;
            write(&ctx, &at.path, &found).await.map(|o| (o, None))
        })
    }
}

/// Each site's symbol in `syms`, widened, checked against the stale contract and against the
/// others (no two the same, none overlapping): the file's text as it is now, and the sites.
async fn found(
    path: &Path,
    syms: &[Sym],
    sites: Vec<(Named, String, Option<String>)>,
) -> Result<(String, Vec<String>, Vec<Found>), ToolFailure> {
    let before = tokio::fs::read_to_string(path)
        .await
        .map_err(|e| ToolFailure::new(format!("{}: {e}", path.display())))?;
    let lines: Vec<String> = before.lines().map(String::from).collect();
    let mut out: Vec<Found> = Vec::new();
    for (n, new_text, expect) in sites {
        let sym = pick(path, syms, &n).map_err(ToolFailure::new)?;
        if sym.end >= lines.len() {
            return Err(ToolFailure::new(format!(
                "the server places {} past the file's {} lines: it has not caught up with the \
                 file yet; nothing was written. Ask again.",
                sym.name,
                lines.len()
            )));
        }
        let first = symbol::widen(&lines, sym.start, path);
        let name = symbol::path_of(&sym, symbol::sep_for(path));
        if let Some(n) = symbol::shared_line(&lines, &sym, path) {
            return Err(ToolFailure::new(shared(&name, path, n, &lines[n])));
        }
        if let Some(o) = out
            .iter()
            .find(|o| first <= o.sym.end && o.first <= sym.end)
        {
            return Err(ToolFailure::new(format!(
                "`{name}` ({}) and `{}` ({}) overlap: replace the outer one alone. Nothing was \
                 written.",
                symbol::span(first, sym.end),
                o.name,
                symbol::span(o.first, o.sym.end)
            )));
        }
        out.push(Found {
            sym,
            name,
            first,
            new_text,
            expect,
        });
    }
    Ok((before, lines, out))
}

/// Why a symbol that shares line `n` (0-based) with other code is not replaced: a replace
/// replaces whole lines, and would take that code with it (review r1, finding 2).
pub(super) fn shared(name: &str, path: &Path, n: usize, line: &str) -> String {
    format!(
        "`{name}` shares line {} of {} with other code (`{}`): a replace by symbol replaces whole \
         lines, so it would delete that code too. Nothing was written. Change it with fs_edit \
         (its old_string names exactly what changes), or replace the symbol that holds the \
         whole line.",
        n + 1,
        path.display(),
        super::refs_group::shown_line(line)
    )
}

/// The sites written, if the stale contract lets every one through: the result's text (what
/// changed, the new spans and hashes, the diff) and meta.
async fn write(
    ctx: &ToolCtx,
    path: &Path,
    (before, lines, sites): &(String, Vec<String>, Vec<Found>),
) -> Result<ToolOutput, ToolFailure> {
    for f in sites {
        if let Some(why) = stale(ctx, path, lines, f) {
            return Err(why);
        }
    }
    let refs: Vec<&Found> = sites.iter().collect();
    let after = splice(before, &refs);
    if after == *before {
        return Ok(ToolOutput {
            text: format!(
                "No change made: the new text is what {} already holds.",
                path.display()
            ),
            meta: json!({"path": path, "replaced": [], "bytes_before": before.len(), "bytes_after": before.len()}),
        });
    }
    let (p, bytes, umask) = (path.to_path_buf(), after.clone().into_bytes(), ctx.umask);
    tokio::task::spawn_blocking(move || theseus_tools::fs::write_atomic(&p, &bytes, umask))
        .await
        .map_err(|e| ToolFailure::new(e.to_string()))?
        .map_err(|e| ToolFailure::new(format!("{}: {e}; nothing was written", path.display())))?;
    theseus_tools::fs_stale::wrote(ctx, path, theseus_tools::reads::Whole::No);
    // Where each now is: the sites in file order, each shifted by those above it.
    let now: Vec<String> = after.lines().map(String::from).collect();
    let mut order: Vec<&Found> = sites.iter().collect();
    order.sort_by_key(|f| f.first);
    let (mut shift, mut said, mut replaced) = (0isize, Vec::new(), Vec::new());
    for f in order {
        let n = f
            .new_text
            .strip_suffix('\n')
            .unwrap_or(&f.new_text)
            .lines()
            .count()
            .max(1);
        let first = (f.first as isize + shift) as usize;
        let last = first + n - 1;
        shift += n as isize - (f.sym.end + 1 - f.first) as isize;
        let hash = symbol::hash(&now, first, last);
        said.push(format!(
            "{} {} ({} before), now {} (hash {hash})",
            f.sym.kind.name(),
            f.name,
            symbol::span(f.first, f.sym.end),
            symbol::span(first, last)
        ));
        replaced.push(json!({"symbol": f.name, "from": first + 1, "to": last + 1, "hash": hash}));
    }
    let name = path.display().to_string();
    let diff = similar::TextDiff::from_lines(before.as_str(), after.as_str())
        .unified_diff()
        .context_radius(3)
        .header(&name, &name)
        .to_string();
    let shown = theseus_tools::change::shown(path, &ctx.cwd);
    let tool_diff = theseus_tools::change::tool_diff(
        shown.clone(),
        &theseus_tools::change::file_diff(&shown, Some(before), &after),
    );
    Ok(ToolOutput {
        text: format!("Replaced in {name}: {}.\n{diff}", said.join("; ")),
        meta: json!({
            "path": path, "replaced": replaced, "bytes_before": before.len(),
            "bytes_after": after.len(), "diff": theseus_tools::change::meta(&tool_diff),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_lsp::types::SymbolKind;

    fn site(first: usize, end: usize, new: &str) -> Found {
        Found {
            sym: Sym {
                name: "x".into(),
                kind: SymbolKind(12),
                chain: vec![],
                start: first,
                end,
                at: first,
                col: 0,
                from: 0,
                to: None,
            },
            name: "x".into(),
            first,
            new_text: new.into(),
            expect: None,
        }
    }

    #[test]
    fn sites_are_spliced_bottom_up_keeping_each_spans_line_ending() {
        let before = "a\nfn one\n  1\nend\nb\nfn two\nend\nc";
        let one = site(1, 3, "fn one\n  2\n  3\nend\n");
        let two = site(5, 6, "fn two\nend");
        assert_eq!(
            splice(before, &[&one, &two]),
            "a\nfn one\n  2\n  3\nend\nb\nfn two\nend\nc"
        );
        let last = site(6, 7, "fn z\nend");
        assert_eq!(
            splice("a\nb\nc\nd\ne\nf\ng\nh", &[&last]),
            "a\nb\nc\nd\ne\nf\nfn z\nend"
        );
        let crlf = site(0, 1, "fn w\nend\n");
        assert_eq!(
            splice("fn v\r\nend\r\nx\r\n", &[&crlf]),
            "fn w\r\nend\r\nx\r\n"
        );
    }
}

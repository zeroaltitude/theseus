//! `code.read` of a name in a file its server cannot be given (a checkout whose file differs from the served one, and
//! cannot be laid over it): no outline says where the symbol is, but the file is here to read. The lines at each
//! declaration of the name are shown from the file's own text, with why the server said nothing, and no hash: the span
//! is a guess by indentation, not one to replace by.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_tools::{ToolCtx, ToolOutput};

use super::code_read::rows;
use super::names::declares;
use super::symbol;
use super::Board;

/// The most files looked at for one name's declarations.
const FILES: usize = 8;
/// The most declarations shown; more are listed.
const SHOWN: usize = 3;
/// The most lines shown of one.
const LINES: usize = 80;

/// The last line of what is declared on line `at`, as far as indentation tells it.
fn block_end(lines: &[String], at: usize) -> usize {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let own = indent(&lines[at]);
    let mut end = at;
    for (n, line) in lines.iter().enumerate().skip(at + 1) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if indent(line) > own {
            end = n;
            continue;
        }
        // At the declaration's own indent: what closes it or carries its head on is part of it.
        let closes = t.starts_with(['}', ')', ']']) || t == "end";
        let opens = t == "{" || t == "where";
        if !closes && !opens {
            break;
        }
        end = n;
        if closes && !t.ends_with('{') {
            break;
        }
    }
    end
}

impl Board {
    /// Why the server of `path`'s checkout cannot be given it; none for a file it can be asked about, and for one that
    /// no server serves.
    async fn kept_from_server(self: &Arc<Self>, path: &Path) -> Option<String> {
        self.serves(path).ok()?.mirror?;
        self.known(path).await.err()
    }

    /// What `files`, those that textually declare `name`, show of it where their server cannot be given them: none when
    /// there is no such file.
    pub(super) async fn from_text(
        self: &Arc<Self>,
        ctx: &ToolCtx,
        name: &str,
        files: &[PathBuf],
    ) -> Option<ToolOutput> {
        let word = name.rsplit(['.', ':']).next().unwrap_or(name);
        let reader = self.readable(ctx);
        let (mut out, mut read, mut more) = (Vec::new(), Vec::<Value>::new(), Vec::new());
        for path in files.iter().take(FILES) {
            let Some(why) = self.kept_from_server(path).await else {
                continue;
            };
            let Some(lines) = reader.lines(path).await else {
                continue;
            };
            let mut said = false;
            for (at, line) in lines.iter().enumerate() {
                if !declares(line, word) {
                    continue;
                }
                if read.len() == SHOWN {
                    more.push(format!("{}:{}", path.display(), at + 1));
                    continue;
                }
                if !std::mem::replace(&mut said, true) {
                    out.push(format!("[{why}]"));
                }
                let first = symbol::widen(&lines, at, path);
                let end = block_end(&lines, at);
                let (body, shown) = rows(&lines, first, end.min(first + LINES - 1), ctx);
                let mut block = format!(
                    "{}:{}: `{word}` is declared here; {}, from the file's own text\n{body}",
                    path.display(),
                    at + 1,
                    symbol::span(first, end)
                );
                if shown < end + 1 {
                    block.push_str(&format!("… fs_read offset={} shows the rest\n", shown + 1));
                }
                out.push(block.trim_end().to_string());
                read.push(json!({
                    "path": path, "symbol": name, "line": at + 1,
                    "from": first + 1, "to": end + 1, "lines_total": lines.len(),
                    "server": null, "root": null,
                }));
                theseus_tools::fs_stale::noted(ctx, path, theseus_tools::reads::Whole::No);
            }
        }
        if !more.is_empty() {
            out.push(format!("`{word}` is declared also at {}", more.join(", ")));
        }
        let meta = match &read[..] {
            [] => return None,
            [one] => one.clone(),
            many => json!({"symbols": many, "server": null, "root": null}),
        };
        Some(ToolOutput {
            text: format!("{}\n", out.join("\n\n")),
            meta,
        })
    }
}

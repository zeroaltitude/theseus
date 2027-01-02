//! `theseus history` with a search (issue 44): `--when`, `--from`, `--to`, `--label`, `--words` and `--place`
//! read the history tool's one read (`history.read`), the lines the model and an MCP client read, with the
//! vault's values substituted by the daemon. With no place named, a search reads every place; `--before` takes
//! the cursor a page printed. With none of them, `theseus history` is a session's transcript, as before. `--raw` is
//! the raw search (issue 110): exact text in the stored nodes themselves, every match, newest first, the page the
//! model's `context.history` raw search reads (every place's tool calls and results shown, at the owner's own
//! terminal); `--open raw:<turn>` shows a matched exchange word for word, and `--thinking` adds the readable
//! reasoning to either.

use std::io;

use anyhow::{anyhow, bail, Result};
use theseus_client::{render, resolve, Conn};
use theseus_protocol::memory::{HistoryCursor, HistoryReadParams, HistoryReadResult};
use theseus_protocol::method;

use crate::cmd::output;
use crate::print;

/// What a search names: the history tool's own arguments.
#[derive(Debug, Default, Clone)]
struct Search {
    when: Option<String>,
    from: Option<String>,
    to: Option<String>,
    label: Option<String>,
    words: Option<String>,
    place: Option<String>,
    notes: Option<String>,
    raw: Option<String>,
    open: Option<String>,
    thinking: bool,
}

impl Search {
    /// Whether it names nothing: then `theseus history` reads a session's transcript.
    fn is_empty(&self) -> bool {
        self.flags().is_empty() && !self.thinking
    }

    fn flags(&self) -> Vec<(&'static str, &str)> {
        let named = [
            ("--when", &self.when),
            ("--from", &self.from),
            ("--to", &self.to),
            ("--label", &self.label),
            ("--words", &self.words),
            ("--place", &self.place),
            ("--notes", &self.notes),
            ("--raw", &self.raw),
            ("--open", &self.open),
        ];
        (named.into_iter())
            .filter_map(|(k, v)| Some((k, v.as_deref()?)))
            .collect()
    }

    /// The command that reads this search again: `theseus history`, the session it named, and its flags.
    fn again(&self, session: Option<&str>) -> String {
        let mut out = String::from("theseus history");
        if let Some(s) = session {
            out.push(' ');
            out.push_str(&quoted(s));
        }
        for (k, v) in self.flags() {
            // The raw search's text is never printed back: it may be a secret's value (the daemon never says it
            // either), so the command names it, and the person gives it again.
            match k {
                "--raw" => out.push_str(" --raw <the same text>"),
                _ => out.push_str(&format!(" {k} {}", quoted(v))),
            }
        }
        if self.thinking {
            out.push_str(" --thinking");
        }
        out
    }
}

/// `v` as a shell word: as it is when it is plain, else in single quotes.
fn quoted(v: &str) -> String {
    let plain = !v.is_empty()
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.:/@+,".contains(c));
    match plain {
        true => v.to_string(),
        false => format!("'{}'", v.replace('\'', "'\\''")),
    }
}

/// A search's `--before`: the cursor a page printed, `<at_ms>:<turn id>`.
fn cursor(s: &str) -> Result<HistoryCursor> {
    let bad = || {
        anyhow!("--before {s:?}: a search's page takes the cursor its last line printed (<ms>:<turn id>)")
    };
    let (at, turn) = s.split_once(':').ok_or_else(bad)?;
    Ok(HistoryCursor {
        at_ms: at.parse().map_err(|_| bad())?,
        turn_id: turn.to_string(),
    })
}

/// `theseus history` with a search: one page of `history.read`, anchored at `session` when one is named (a bare
/// page's place; a search names every place unless `--place` names one).
async fn search(
    conn: &mut Conn,
    json: bool,
    session: Option<String>,
    s: Search,
    before: Option<String>,
) -> Result<()> {
    let session_id = match session {
        Some(given) => Some(resolve::session(conn, &given).await?),
        None => None,
    };
    let p = HistoryReadParams {
        place: s.place.clone(),
        session_id: session_id.clone(),
        label: s.label.clone(),
        words: s.words.clone(),
        before: before.as_deref().map(cursor).transpose()?,
        open: s.open.clone(),
        when: s.when.clone(),
        from: s.from.clone(),
        to: s.to.clone(),
        notes: s.notes.clone(),
        client: None,
        raw: s.raw.clone(),
        thinking: s.thinking.then_some(true),
    };
    let v = conn.request(method::HISTORY_READ, p).await?;
    let again = s.again(session_id.as_deref());
    output(json, v, |r: HistoryReadResult| {
        print::lines(
            &mut io::stdout().lock(),
            &render::history::read_lines(&r, &again, s.label.as_deref()),
        )?;
        Ok(())
    })
}

/// `theseus history`: a search when it names one, else a session's transcript (`cmd::history`), whose `--before`
/// is a position.
pub(crate) async fn cmd(conn: &mut Conn, json: bool, cmd: crate::Cmd) -> Result<()> {
    let crate::Cmd::History {
        session,
        n,
        after,
        before,
        full,
        when,
        from,
        to,
        label,
        words,
        place,
        notes,
        raw,
        thinking,
        open,
    } = cmd
    else {
        unreachable!("main.rs hands history_search::cmd only `theseus history`")
    };
    let s = Search {
        when,
        from,
        to,
        label,
        words,
        place,
        notes,
        raw,
        open,
        thinking,
    };
    if s.is_empty() {
        let before = position(before)?;
        return crate::cmd::history(conn, json, session, (n, after, before), full).await;
    }
    if n.is_some() || after.is_some() || full {
        bail!("-n, --after and --full read a conversation's transcript, not a search");
    }
    search(conn, json, session, s, before).await
}

/// `theseus history`'s session page's `--before`: a position, a number.
fn position(before: Option<String>) -> Result<Option<u64>> {
    match before {
        None => Ok(None),
        Some(b) => match b.parse() {
            Ok(n) => Ok(Some(n)),
            Err(_) => bail!(
                "--before {b:?}: a conversation's page takes a position (a number); a search's cursor goes with \
                 its search's flags (--when, --label, …)"
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::Search;

    /// The command a raw search's page prints to go on names its text, never says it (it may be a secret's value).
    #[test]
    fn a_raw_searchs_next_command_never_prints_its_text() {
        let s = Search {
            raw: Some("tidewater-vault-value-0042".into()),
            place: Some("dm:1".into()),
            thinking: true,
            ..Search::default()
        };
        let again = s.again(None);
        assert_eq!(
            again,
            "theseus history --place dm:1 --raw <the same text> --thinking"
        );
    }
}

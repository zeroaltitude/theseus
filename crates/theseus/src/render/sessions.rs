//! A session's state in the CLI's lines (theseus-emqx): the column
//! `theseus sessions` shows after each pill, and `retire`'s and `reopen`'s
//! answer.

use theseus_protocol::SessionInfo;

use super::fmt_time;

/// A session's state after its pill, from a daemon that sends one
/// (theseus-emqx): `\tlive`, `\tquiet`, `\tretired (superseded)`.
pub(super) fn state_column(s: &SessionInfo) -> String {
    let Some(state) = s.state else {
        return String::new();
    };
    match &s.retired {
        Some(r) if state == theseus_protocol::SessionState::Retired => {
            format!("\tretired ({})", r.reason.words())
        }
        _ => format!("\t{}", state.as_str()),
    }
}

/// `theseus sessions retire` and `reopen`: the session's state now, and its
/// way back or its links.
pub fn session_state_line(s: &SessionInfo) -> String {
    let state = state_column(s);
    let mut out = format!("{}: {}", s.session_id, state.trim_start_matches('\t'));
    if s.state == Some(theseus_protocol::SessionState::Retired) {
        out += &format!(
            ". Nothing is deleted; `theseus sessions reopen {}` brings it back",
            s.session_id
        );
    }
    if let Some(l) = &s.superseded_by {
        out += &format!("; replaced by {} on {}", l.session_id, fmt_time(l.at_ms));
    }
    if let Some(l) = &s.supersedes {
        out += &format!("; replaces {}", l.session_id);
    }
    out
}

/// `theseus sessions`' last column: what names the session (a task's title,
/// a conversation's label or title; theseus-0n1v), or nothing, since its id
/// leads the row.
pub(super) fn name_column(s: &SessionInfo) -> String {
    crate::names::words(s.kind, s.label.as_deref(), s.title.as_deref())
        .map(|_| crate::names::of(s))
        .unwrap_or_default()
}

/// `theseus sessions nudge`'s answer (theseus-fh0u).
pub fn nudge_line(r: &theseus_protocol::nudge::SessionNudgeResult) -> String {
    let daemon = match r.daemon_on {
        true => "",
        false => " (the daemon's is off: [judge] stop_nudge, or the judge itself)",
    };
    let on = if r.on { "on" } else { "off" };
    format!(
        "{}: the stop nudge is {on} for this conversation{daemon}",
        r.session_id
    )
}

/// What ends a page of `theseus sessions` or `theseus sessions --state` while older
/// ones remain: the command for the next page, and for the whole list.
pub fn page_footer(noun: &str, command: &str, older: Option<u64>) -> Vec<super::Line> {
    let Some(p) = older else {
        return Vec::new();
    };
    let mut out = Vec::new();
    super::push(
        &mut out,
        super::Tag::Dim,
        &format!(
            "── older {noun} before cursor {p}: theseus {command} --before {p}  (--all lists every one)"
        ),
    );
    out
}

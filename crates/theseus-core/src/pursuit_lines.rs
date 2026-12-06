//! A pursuit's lines to the conversation that opened it (issue 73, Phase 2;
//! `pursuit.rs`): one per change of state, at most one per
//! [`LINE_PACE_MS`](crate::pursuit::LINE_PACE_MS) of the paced kind (an item
//! done); a line that waits on the owner, or ends the pursuit, always goes.
//! Each is a `notice` to the conversation's place that names the task, so the
//! owner's reactions on it act on the task as they do on its other posts.

use serde_json::json;

use crate::outbox::Outbox;
use crate::pursuit::{line, Line, Pursuit, LINE_PACE_MS};
use crate::store::Store;

/// Whether line `l` of `p` may go at `now_ms`: a paced one only once the pace
/// has passed since the last.
pub fn may_say(p: &Pursuit, l: &Line<'_>, now_ms: u64) -> bool {
    !l.paced() || now_ms.saturating_sub(p.line_ms) >= LINE_PACE_MS
}

/// The post of line `l` of `p`: a `notice` that names its task's work
/// (`exe_…`), which a reaction on it acts on, and is `quiet` unless it waits on
/// the owner or ends the pursuit.
pub fn body(p: &Pursuit, l: &Line<'_>) -> serde_json::Value {
    json!({
        "kind": "notice",
        "text": line(p, l),
        "pursuit": p.execution,
        "quiet": l.quiet(),
    })
}

/// Post line `l` of `p` to its conversation's place, when it has one. A post
/// that fails is logged: the pursuit's record and rows hold what happened.
pub fn stage(outbox: &Outbox, _store: &Store, p: &Pursuit, l: &Line<'_>) {
    if let Err(e) = outbox.post_for(&p.conversation, "", body(p, l)) {
        tracing::warn!(error = %format!("{e:#}"), session = %p.session,
            "a pursuit's line was not posted");
    }
}

/// The line of a pursuit a cancel ended (`pursuit::abandoned`): done when its
/// conversation closed it so, else stopped. Nothing for any other task.
pub fn stopped(outbox: &Outbox, store: &Store, p: Option<&Pursuit>) {
    if let Some(p) = p {
        let how = p.ended.as_deref().unwrap_or("abandoned");
        stage(
            outbox,
            store,
            p,
            &Line::Ended(crate::pursuit::ended_words(how)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_line_waits_for_the_pace_and_the_others_do_not() {
        let p = Pursuit {
            line_ms: 1_000_000,
            ..Default::default()
        };
        let soon = 1_000_000 + LINE_PACE_MS - 1;
        assert!(!may_say(&p, &Line::Item, soon));
        assert!(may_say(&p, &Line::Item, soon + 1));
        assert!(may_say(&p, &Line::Waits("Keep going, or stop?"), soon));
        assert!(may_say(&p, &Line::Ended("is done"), soon));
    }

    /// The post's flags, for each kind of line: only waiting and ending ping.
    #[test]
    fn only_a_line_that_waits_or_ends_pings() {
        let p = Pursuit {
            execution: "exe_tide".into(),
            ..Default::default()
        };
        for (l, quiet) in [
            (Line::Opened, true),
            (Line::Item, true),
            (Line::Resumed, true),
            (Line::Waits("Keep going, or stop?"), false),
            (Line::Ended("is done"), false),
        ] {
            let b = body(&p, &l);
            assert_eq!(
                (b["kind"].as_str(), b["quiet"].as_bool()),
                (Some("notice"), Some(quiet)),
                "{l:?}"
            );
            assert_eq!(b["pursuit"], "exe_tide");
        }
    }
}

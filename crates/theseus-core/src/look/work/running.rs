//! `look.work`'s `running`: how the work stands, in the daemon's one text (`work_now`: the tasks in flight with those under
//! them, what waits for the owner, what landed, what today cost), and then the conversations that work now. Until build 325
//! it was the conversations alone, and a model that read it told him that nothing was in flight with two tasks active.
//!
//! **Where he asked, the daemon answers** ([`told`]): the same text is written in his place by code, and the model is told
//! that he has it, so that it may add to it and cannot put another number in its stead.
//!
//! The conversations are read from the board the command reads (`Push::snapshot`: every execution that needs you
//! or works), no subscription made: where each runs, what it is doing, since when, and its turns and
//! spend. Names and counts; a conversation's title is not given. A conversation that needs the owner is
//! under `needs_you`, and a task is under `tasks`.

use std::fmt::Write;
use std::sync::Arc;

use serde_json::json;
use theseus_protocol::{Level, SessionKind};

use super::reader::Reader;
use super::{Answers, Ask, RUNNING_MAX};
use crate::Core;

/// How the work stands, and the conversations that work now.
pub(super) async fn running(core: &Arc<Core>, r: &Reader<'_>, ask: &Ask) -> String {
    if ask.here {
        return conversations(core, r, true).await;
    }
    let now = core.work_now().await;
    let told = ask.answers.as_ref().is_some_and(|a| told(core, a, &now));
    let head = match told {
        true => "How the work stands. The daemon has just written this to the owner, word for word, above your reply: add only \
                 what it does not say, and give no other number.",
        false => "How the work stands, made by the daemon from its records: give it as it is, and add to it if you must.",
    };
    let talks = conversations(core, r, false).await;
    format!("{head} {}:\n{now}\n{talks}", super::tasks::OTHERS)
}

/// Write `now` in the place he asked from, silently: the reply that follows is what pings. One message a turn, written over
/// when he is told again (`status:<turn>`). False where his place is no chat's.
fn told(core: &Core, a: &Answers, now: &str) -> bool {
    let body = json!({"kind": "notice", "text": now, "status": a.turn, "quiet": true,
        crate::outbox::ANNOUNCE_KEY: false, crate::outbox::NOW_KEY: true});
    match core.outbox.post_for(&a.session, &a.execution, body) {
        Ok(p) => p.is_some(),
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "how the work stands was not written to the owner");
            false
        }
    }
}

/// The conversations that work now, newest change last.
async fn conversations(core: &Arc<Core>, r: &Reader<'_>, here: bool) -> String {
    if core.push.ensure(core).await.is_err() {
        return "Running: it could not be read just now.\n".into();
    }
    let (_, views, _) = core.push.snapshot(0);
    let mut mine: Vec<_> = views
        .into_iter()
        .filter(|v| v.kind == SessionKind::Conversation && v.attention.level == Level::Working)
        .filter(|v| !here || v.session_id == r.here)
        .collect();
    let system = (!here).then(|| system_words(core)).flatten();
    let own = system
        .map(|w| format!("The daemon's own work: {w}\n"))
        .unwrap_or_default();
    if mine.is_empty() {
        let none = match here {
            true => "Running: this conversation is not working just now.\n",
            false => "Running: no conversation is working just now.\n",
        };
        return format!("{none}{own}");
    }
    mine.sort_by_key(|v| {
        (
            v.session_id != r.here,
            std::cmp::Reverse(v.attention.since_ms),
        )
    });
    let mut out = format!("Running: conversations working now ({}):\n", mine.len());
    for v in mine.iter().take(RUNNING_MAX) {
        let at = match v.session_id == r.here {
            true => "this conversation".to_string(),
            false => r.place(&v.session_id),
        };
        let _ = writeln!(
            out,
            "- {} · {at} · {} since {} · {} turn{} · {}",
            crate::task::short(&v.session_id),
            super::clip(&v.attention.label, 80, r.cuts),
            crate::wake::local(v.attention.since_ms).full(),
            v.turns,
            if v.turns == 1 { "" } else { "s" },
            money(core, &v.execution_id, v.spent_usd, v.limit_usd)
        );
    }
    if mine.len() > RUNNING_MAX {
        let _ = writeln!(
            out,
            "… and {} more not listed here",
            mine.len() - RUNNING_MAX
        );
    }
    out.push_str(&own);
    out
}

/// The daemon's own jobs running (`⚙ importing 41/120`), from the work board's `system` root: what the
/// first line of `theseus status` says of them. None when none runs.
fn system_words(core: &Core) -> Option<String> {
    let scope = crate::push::WorkScope {
        roots: Some(std::iter::once(theseus_protocol::work_system::ROOT.to_string()).collect()),
        guarded: false,
    };
    let (_, views, _) = core.work_snapshot_marked(0, &scope);
    theseus_protocol::work_system::status_words(&scope.cut(&views, &core.tools.scrubber))
}

/// What it spent against its limit, with the window the limit counts (issue 164): the whole life's sum beside a limit that
/// counts seven days reads as a limit passed threefold.
fn money(core: &Core, execution: &str, spent: f64, limit: f64) -> String {
    let e = core.kernel.execution(execution).ok().flatten();
    let recent = e
        .and_then(|e| core.kernel.recent_spend(&e))
        .map(|r| r.usd());
    match recent {
        _ if limit <= 0.0 => format!("${spent:.2} spent since it began"),
        Some(r) => {
            let window = theseus_protocol::window_words(r.window_hours);
            format!(
                "${:.2} spent in the last {window}, which is what its limit of ${limit:.2} counts (${spent:.2} since it began)",
                r.window_usd
            )
        }
        None => format!("${spent:.2} spent of its limit of ${limit:.2}"),
    }
}

#[cfg(test)]
mod tests {
    use crate::provider::Scripted;

    /// A conversation's limit counts a window, and the words say which; a task's counts the whole.
    #[tokio::test]
    async fn the_money_line_says_the_window_its_limit_counts() {
        let r = crate::tests_tasks::rig(|_| Scripted::text("ok"), |_| {});
        let talk = crate::tests_tasks::parent_session(&r.core);
        crate::test_support::turn(&r.core, &talk, "hello").await;
        let rec = crate::tests_route::session(&r.core, &talk);
        let said = super::money(&r.core, rec.execution_id.as_deref().unwrap(), 333.97, 100.0);
        let window = theseus_protocol::window_words(r.core.cfg.kernel.spend_window_hours);
        assert!(
            said.contains(&format!("spent in the last {window}")),
            "{said}"
        );
        assert!(
            said.ends_with("$100.00 counts ($333.97 since it began)"),
            "{said}"
        );
        let whole = super::money(&r.core, "exe_none", 1.5, 2.0);
        assert_eq!(whole, "$1.50 spent of its limit of $2.00");
    }
}

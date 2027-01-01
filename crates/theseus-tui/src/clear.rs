//! Clearing rows from the list (issue 139). `x` clears the row under the
//! cursor: a done task, a failure the owner dismissed, or a session with
//! nothing running, waiting on him or scheduled; any other row is refused with
//! words, here and again by the daemon. `X` clears in bulk after showing the
//! count and asking once: every done task, and every session idle longer than
//! a number of days he types (7 unless he types another). `C` shows only the
//! cleared rows, and `u` there brings the one under the cursor back.
//!
//! The mark is the daemon's (`list.clear`, `list.unclear`): it holds across
//! restarts and is the same on every terminal, and a cleared session comes
//! back by itself when something happens in it (the push's view stops saying
//! `cleared_at_ms`). Nothing is erased: the session and its history stay.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{json, Value};
use theseus_client::render::Tag;
use theseus_protocol::list_clear::{ListClearParams, ListClearResult, ListUnclearResult};
use theseus_protocol::{method, ExecutionView, Level, SessionKind};

use crate::app::{call, App, Effect, Mode, Purpose};
use crate::board::{short, Only};

/// The days `X` offers before the owner types another number; an empty
/// number reads as these.
pub const DEFAULT_DAYS: &str = "7";

/// How long a finished task stays in the done list unreviewed.
const REVIEW_MS: u64 = 7 * DAY_MS;

fn days_of(typed: &str) -> u64 {
    typed.parse().unwrap_or(7)
}

const DAY_MS: u64 = 86_400_000;

/// What `X` would clear: the done tasks and the idle sessions, by id.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bulk {
    pub tasks: Vec<String>,
    pub sessions: Vec<String>,
}

/// Whether a task is done, as the list may clear it: complete, cancelled, or
/// a failure the owner dismissed.
fn task_done(v: &ExecutionView) -> bool {
    matches!(v.state.as_str(), "complete" | "cancelled") || (v.dismissed && is_failure(v))
}

fn is_failure(v: &ExecutionView) -> bool {
    matches!(v.state.as_str(), "failed" | "blocked" | "budget_exhausted")
}

const ONE_PANEL: &str = "not cleared: a panel is cleared as one, with x on its heading";

impl App {
    /// Why the row of `v` may not be cleared, in the daemon's words; none
    /// when it may.
    pub(crate) fn why_not_cleared(&self, v: &ExecutionView) -> Option<String> {
        if is_failure(v) && !v.dismissed {
            return Some("it failed and still asks for you: dismiss it first (d)".into());
        }
        if v.kind == SessionKind::Task && !task_done(v) {
            return Some(match v.attention.level {
                Level::Working => "it is working".into(),
                Level::NeedsYou => "it waits on you".into(),
                _ => format!("the task is not done: it is {}", v.state),
            });
        }
        match v.attention.level {
            Level::Working => return Some("it is working".into()),
            Level::NeedsYou => return Some("it waits on you".into()),
            _ => {}
        }
        if let Some(at) = v.wake_at_ms {
            return Some(format!(
                "it has something scheduled: a wake at {}",
                (self.hm)(at)
            ));
        }
        match self.board.open_children(&v.session_id) {
            0 => None,
            1 => Some("1 of its tasks is not done".into()),
            n => Some(format!("{n} of its tasks are not done")),
        }
    }

    /// The panel whose heading is under the cursor, while a failure in it asks for him.
    pub(crate) fn selected_panel_failed(&self) -> Option<crate::panels::Panel> {
        let p = self.board.panel_of_row(self.selected.as_deref()?)?;
        (p.failed > 0).then_some(p)
    }

    /// `d` on a panel's heading: its failures, dismissed as one.
    pub(crate) fn dismiss_panel(&mut self) -> Vec<Effect> {
        let Some(p) = self.selected_panel_failed() else {
            return Vec::new();
        };
        self.refused.remove(&p.id);
        let session = p.tasks.first().map(|(s, _)| s.clone()).unwrap_or_default();
        vec![call(
            method::EXECUTION_DISMISS,
            json!({ "execution_id": p.id }),
            Purpose::Dismiss {
                session,
                execution: p.id,
            },
        )]
    }

    /// `x`: clear the row under the cursor, or say why not.
    pub(crate) fn clear_key(&mut self) -> Vec<Effect> {
        if let Some(p) = (self.selected.as_deref()).and_then(|s| self.board.panel_of_row(s)) {
            if let Some(why) = p.why_not_cleared() {
                self.flash = Some((Tag::Warn, format!("not cleared: {why}")));
                return Vec::new();
            }
            let all = p.tasks.into_iter().map(|(_, e)| e).collect();
            let name = format!(
                "the panel {}",
                p.words.split(" · ").next().unwrap_or_default()
            );
            return vec![call(
                method::LIST_CLEAR,
                rows(vec![], all),
                Purpose::Clear(name),
            )];
        }
        let Some(v) = self
            .selected
            .as_deref()
            .and_then(|s| self.board.view(s))
            .cloned()
        else {
            let earlier =
                (self.selected.as_deref()).is_some_and(|s| s.starts_with(crate::panels::HEAD));
            self.flash = Some(match earlier {
                true => (Tag::Warn, ONE_PANEL.into()),
                false => (Tag::Dim, "no row under the cursor".into()),
            });
            return Vec::new();
        };
        let name = self.board.name(&v.session_id);
        if v.cleared_at_ms.is_some() {
            self.flash = Some((
                Tag::Dim,
                format!("{name} is cleared already: u brings it back"),
            ));
            return Vec::new();
        }
        if let Some(why) = self.why_not_cleared(&v) {
            self.flash = Some((Tag::Warn, format!("not cleared: {why}")));
            return Vec::new();
        }
        if self.board.panel_of(&v.session_id).is_some() {
            self.flash = Some((Tag::Warn, ONE_PANEL.into()));
            return Vec::new();
        }
        let params = match v.kind {
            SessionKind::Task => rows(vec![], vec![v.execution_id]),
            SessionKind::Conversation => rows(vec![v.session_id], vec![]),
        };
        vec![call(method::LIST_CLEAR, params, Purpose::Clear(name))]
    }

    /// `u`, in the cleared rows: bring the one under the cursor back.
    pub(crate) fn unclear_key(&mut self) -> Vec<Effect> {
        if self.only != Only::Cleared {
            self.flash = Some((Tag::Dim, "u brings a cleared row back: C shows them".into()));
            return Vec::new();
        }
        let Some(v) = self
            .selected
            .as_deref()
            .and_then(|s| self.board.view(s))
            .cloned()
        else {
            self.flash = Some((Tag::Dim, "no row under the cursor".into()));
            return Vec::new();
        };
        let name = self.board.name(&v.session_id);
        let params = rows(vec![v.session_id], vec![]);
        vec![call(method::LIST_UNCLEAR, params, Purpose::Unclear(name))]
    }

    /// `X`: the bulk prompt, with the default days.
    pub(crate) fn bulk_prompt(&mut self) {
        // Empty reads as the default and shows it, so the first digit typed replaces it.
        self.mode = Mode::Bulk(String::new());
    }

    /// What `X` would clear with `days`: every done task not cleared, and
    /// every session (not a task) idle longer than `days` that may be cleared.
    pub fn bulk(&self, days: u64) -> Bulk {
        let since = self.now_ms.saturating_sub(days.saturating_mul(DAY_MS));
        let mut out = Bulk::default();
        let mut views: Vec<&ExecutionView> = self
            .board
            .views()
            .filter(|v| v.cleared_at_ms.is_none())
            .collect();
        views.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        let live: std::collections::HashSet<String> = (self.board.panels().iter())
            .filter(|p| !p.folds())
            .flat_map(|p| p.tasks.iter().map(|(s, _)| s.clone()))
            .collect();
        for v in views {
            match v.kind {
                // A role that reported stays with its panel while the panel lives.
                SessionKind::Task if live.contains(&v.session_id) => {}
                SessionKind::Task if task_done(v) && self.why_not_cleared(v).is_none() => {
                    out.tasks.push(v.execution_id.clone());
                }
                SessionKind::Conversation
                    if (self.last_active(v) < since || self.board.agents_ask(v))
                        && self.why_not_cleared(v).is_none() =>
                {
                    out.sessions.push(v.session_id.clone());
                }
                _ => {}
            }
        }
        out
    }

    /// When a session was last active, as the list knows it: the later of
    /// its last turn (`session.list`'s `last_active_ms`, which the one-turn
    /// fold reads too) and its view's time.
    fn last_active(&self, v: &ExecutionView) -> u64 {
        let turn = self
            .board
            .info(&v.session_id)
            .map_or(0, |i| i.last_active_ms);
        turn.max(v.at_ms)
    }

    /// The bulk prompt's words: the count, and what enter does.
    pub(crate) fn bulk_words(&self, days: &str) -> String {
        let b = self.bulk(days_of(days));
        format!(
            "clear {}, {} idle over N days? enter clears, esc keeps · N: ",
            plural(b.tasks.len(), "done task", "done tasks"),
            plural(b.sessions.len(), "conversation", "conversations"),
        )
    }

    /// What `X` leaves with these days, and why: ` · 162 active in the last 7 days stay`.
    pub(crate) fn bulk_stays(&self, typed: &str) -> String {
        let days = days_of(typed);
        let gone = self.bulk(days).sessions;
        let since = self.now_ms.saturating_sub(days.saturating_mul(DAY_MS));
        let stay = (self.board.views())
            .filter(|v| v.kind == SessionKind::Conversation && v.cleared_at_ms.is_none())
            .filter(|v| self.last_active(v) >= since && !gone.contains(&v.session_id))
            .count();
        match stay {
            0 => String::new(),
            n => format!(
                " · {n} active in the last {} stay",
                plural(days as usize, "day", "days")
            ),
        }
    }

    /// The bulk prompt's keys: digits set the days; enter (or y) clears what
    /// the line counts, once; esc (or n) clears nothing.
    pub(crate) fn bulk_key(&mut self, k: KeyEvent, mut days: String) -> Vec<Effect> {
        match k.code {
            KeyCode::Char(c) if c.is_ascii_digit() && days.len() < 5 => {
                days.push(c);
                self.mode = Mode::Bulk(days);
            }
            KeyCode::Backspace => {
                days.pop();
                self.mode = Mode::Bulk(days);
            }
            KeyCode::Enter | KeyCode::Char('y') => {
                self.mode = Mode::Normal;
                let b = self.bulk(days_of(&days));
                if b.tasks.is_empty() && b.sessions.is_empty() {
                    self.flash = Some((Tag::Dim, "nothing to clear".into()));
                    return Vec::new();
                }
                let what = format!(
                    "{} done task{} and {} conversation{}",
                    b.tasks.len(),
                    if b.tasks.len() == 1 { "" } else { "s" },
                    b.sessions.len(),
                    if b.sessions.len() == 1 { "" } else { "s" }
                );
                let params = rows(b.sessions, b.tasks);
                return vec![call(method::LIST_CLEAR, params, Purpose::Clear(what))];
            }
            KeyCode::Esc | KeyCode::Char('n') => {
                self.mode = Mode::Normal;
                self.flash = Some((Tag::Dim, "nothing cleared".into()));
            }
            _ => {}
        }
        Vec::new()
    }

    /// Whether a finished task of the owner's waits to be reviewed: `x` marks it so, on every surface, and that clear is the
    /// one mark (issue 156).
    pub(crate) fn to_review(&self, v: &ExecutionView) -> bool {
        v.kind == SessionKind::Task
            && v.state == "complete"
            && v.cleared_at_ms.is_none()
            && !self.board.others(v)
            && self.now_ms.saturating_sub(v.at_ms) < REVIEW_MS
    }

    /// `list.clear`'s answer: what was cleared, and the first refusal's
    /// words. The cursor leaves a row the list no longer shows.
    pub(crate) fn cleared(&mut self, what: &str, v: Value) {
        let Ok(r) = serde_json::from_value::<ListClearResult>(v) else {
            return;
        };
        let gone: Vec<&str> = r.cleared.iter().map(|c| c.session_id.as_str()).collect();
        if self.selected.as_deref().is_some_and(|s| gone.contains(&s)) {
            let rows = self.rows();
            let at = self.cursor(&rows).unwrap_or(0);
            let next = rows
                .iter()
                .skip(at)
                .chain(rows.iter().take(at).rev())
                .find(|row| !gone.contains(&row.session_id.as_str()));
            self.selected = next.map(|row| row.session_id.clone());
        }
        self.flash = Some(match (r.cleared.len(), r.refused.first()) {
            (0, Some(no)) => (Tag::Warn, format!("not cleared: {}", no.why)),
            (_, Some(no)) => (
                Tag::Warn,
                format!(
                    "cleared {}; {} not: {} ({})",
                    r.cleared.len(),
                    r.refused.len(),
                    no.why,
                    short(&no.id)
                ),
            ),
            (_, None) => (
                Tag::Ok,
                format!("✓ cleared {what} from the list · C shows cleared rows, u brings one back"),
            ),
        });
    }

    /// `list.unclear`'s answer.
    pub(crate) fn uncleared(&mut self, what: &str, v: Value) {
        let Ok(r) = serde_json::from_value::<ListUnclearResult>(v) else {
            return;
        };
        self.flash = Some(match r.restored.is_empty() {
            true => (Tag::Dim, format!("{what} was not cleared")),
            false => (Tag::Ok, format!("✓ {what} is back in the list")),
        });
    }
}

/// The params of `list.clear` and `list.unclear`.
fn rows(sessions: Vec<String>, executions: Vec<String>) -> Value {
    json!(ListClearParams {
        sessions,
        executions,
        discord: None
    })
}

/// `1 session`, `2 sessions`.
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

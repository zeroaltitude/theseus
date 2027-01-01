//! How the work stands, in one text that code makes from the records (build 325): what runs, with the tasks under it, and
//! what a waiting one waits on, and what is landing; what is held; what waits for the owner; what landed today and what
//! did not; what today cost. `/status`, the model's `look.work` and the owner's answer to "what is going on" are this text,
//! so no model's memory stands between him and his work.
//!
//! Nothing is worked out here that another surface works out too: a task is in flight by `WorkView::in_flight` (the shelf
//! the Ops page and the bot's line count by), what waits is the one list (`needs_rows`), and what lands is the landings'
//! book. What could not be read is said, never left out.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use theseus_protocol::usd;
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::work::{WorkKind, WorkView};

use crate::landing::book::{self, Landing, Step};
use crate::rpc::Core;

/// The most lines of one list, the longest that fits first; the rest are counted.
const LINES: [usize; 6] = [12, 8, 5, 3, 2, 1];
/// What one message of a chat holds, with room for the line a surface adds: a longer text would not be delivered at all.
const FITS: usize = 1_700;
/// A title's characters.
const TITLE: usize = 90;

/// What the text is made from.
#[derive(Default)]
pub(crate) struct Read {
    pub now_ms: u64,
    /// When he paused everything, while he does.
    pub held_ms: Option<u64>,
    /// The local day's first moment.
    pub day_ms: u64,
    pub views: Vec<WorkView>,
    /// What waits for him, in words; none when it could not be read.
    pub needs: Option<Vec<String>>,
    /// Finished work that nobody landed, each with its worktree.
    pub not_landed: Vec<String>,
    /// The landings' book; none when it could not be read.
    pub landings: Option<Vec<Landing>>,
    pub spent_usd: f64,
}

impl Core {
    /// How the work stands now, as the owner reads it. Its words are of every conversation: for him alone, in a place that
    /// is his.
    pub async fn work_now(self: &Arc<Self>) -> String {
        if self.push.ensure(self).await.is_err() {
            return "How the work stands could not be read just now.\n".into();
        }
        let core = Arc::clone(self);
        let made = tokio::task::spawn_blocking(move || {
            let now_ms = theseus_protocol::now_unix_ms();
            let ceiling = core.kernel.day_ceiling();
            let (_, mut views, _) =
                core.work_snapshot_marked(0, &crate::push::WorkScope::default());
            for v in &mut views {
                v.title = core.tools.scrubber.scrub(&v.title).0;
                v.attention.label = core.tools.scrubber.scrub(&v.attention.label).0;
            }
            let needs = core.task_list(theseus_protocol::TaskListParams {
                needs: true,
                bare: true,
                ..Default::default()
            });
            let list = needs.unwrap_or_default();
            let not_landed = list.not_landed.iter();
            let (needs, title) = (list.needs, |t: &Option<String>| {
                cut(t.as_deref().unwrap_or_default())
            });
            let not_landed = not_landed.map(|w| {
                format!(
                    "- {} · in {}",
                    title(&w.title),
                    w.beside.as_deref().unwrap_or_default()
                )
            });
            let not_landed = not_landed.collect();
            text(&Read {
                now_ms,
                held_ms: core.kernel.held_since(),
                not_landed,
                day_ms: ceiling.day_of(now_ms).1,
                views,
                needs: needs.map(|n| {
                    n.into_values()
                        .filter(|r| !r.failed)
                        .map(|r| r.what)
                        .collect()
                }),
                landings: book::read(&core.store).ok().map(|mut all| {
                    for l in &mut all {
                        l.title = core.tools.scrubber.scrub(&l.title).0;
                        if let Step::Stopped(why) | Step::NotLive(why) = &mut l.step {
                            *why = core.tools.scrubber.scrub(why).0;
                        }
                    }
                    all
                }),
                spent_usd: theseus_kernel::micros_to_usd(ceiling.today(now_ms).spent),
            })
        });
        made.await
            .unwrap_or_else(|_| "How the work stands could not be read just now.\n".into())
    }
}

/// One line of it. Its words are masked before they come here, so no known value is left to cut through.
fn cut(s: &str) -> String {
    crate::look::work::clip(s, TITLE, &crate::scrub::Cuts::none())
}

/// The task a view is under, whatever steps and jobs stand between.
fn above<'a>(by: &HashMap<&str, &'a WorkView>, v: &WorkView) -> Option<&'a WorkView> {
    let mut at = by.get(v.parent.as_deref()?).copied();
    for _ in 0..32 {
        match at {
            Some(p) if p.kind == WorkKind::Task => return Some(p),
            Some(p) => at = by.get(p.parent.as_deref()?).copied(),
            None => return None,
        }
    }
    None
}

/// Where a task stands among those in flight: those it is under, from the top, and itself. In this order each comes after
/// the one it is under.
fn path<'a>(by: &HashMap<&str, &'a WorkView>, v: &'a WorkView) -> Vec<(u64, &'a str)> {
    let mut out = vec![(v.started_at_ms, v.id.as_str())];
    let mut at = v;
    while let Some(up) = above(by, at).filter(|u| u.in_flight() && out.len() < 32) {
        out.push((up.started_at_ms, up.id.as_str()));
        at = up;
    }
    out.reverse();
    out
}

/// A task's line: its name, what it does or waits on (the board's own label), since when, and its money.
fn line(v: &WorkView, now_ms: u64) -> String {
    let since = crate::wake::span(now_ms.saturating_sub(v.attention.since_ms));
    let cost =
        (v.cost.as_ref()).map(|c| format!(" · {} of {}", usd(c.spent_usd), usd(c.limit_usd)));
    format!(
        "{} · {}, for {since}{}",
        cut(&v.title),
        cut(&v.attention.label),
        cost.unwrap_or_default()
    )
}

fn list(out: &mut String, most: usize, head: &str, lines: &[String]) {
    let _ = writeln!(out, "**{head}**");
    for l in lines.iter().take(most) {
        let _ = writeln!(out, "{l}");
    }
    if lines.len() > most {
        let _ = writeln!(out, "- and {} more", lines.len() - most);
    }
}

/// The text, its lists as long as one message holds.
pub(crate) fn text(r: &Read) -> String {
    let mut all = LINES.iter().map(|most| text_of(r, *most));
    let fits = |t: &String| t.encode_utf16().count() <= FITS;
    // Its numbers alone, and no more of them than fit.
    all.find(fits)
        // plain cut: every word in it was masked before it came here
        .unwrap_or_else(|| text_of(r, 0).chars().take(FITS).collect())
}

/// Every list says its number first, and an empty one says so: "nothing runs" is an answer.
fn text_of(r: &Read, most: usize) -> String {
    let mut out = String::new();
    if let Some(at) = r.held_ms {
        let at = match at >= r.day_ms {
            true => crate::wake::local(at).hm(),
            false => crate::surface::when(at),
        };
        let _ = writeln!(
            out,
            "**Everything is paused since {at}**: nothing new begins; what had begun may still finish. `resume` lets it all go on"
        );
    }
    let by: HashMap<&str, &WorkView> = r.views.iter().map(|v| (v.id.as_str(), v)).collect();
    let mut on: Vec<_> = (r.views.iter().filter(|v| v.in_flight()))
        .map(|v| (path(&by, v), v))
        .collect();
    on.sort_by(|a, b| a.0.cmp(&b.0));
    let mut rows: Vec<String> = (on.iter())
        .map(|(p, v)| {
            format!(
                "{}- {}",
                "  ".repeat((p.len() - 1).min(4)),
                line(v, r.now_ms)
            )
        })
        .collect();
    // A landing is work, though the turn that called for it has ended.
    let under_way = (r.landings.iter().flatten()).filter(|l| l.goes_on());
    rows.extend(under_way.map(|l| {
        let since = crate::wake::span(r.now_ms.saturating_sub(l.at_ms));
        format!("- {} · landing, for {since}", cut(&l.title))
    }));
    match rows.len() {
        0 => out.push_str("**Running: no task**\n"),
        n => list(
            &mut out,
            most,
            &format!("Running: {n} task{}", if n == 1 { "" } else { "s" }),
            &rows,
        ),
    }
    let held: Vec<String> = (r.views.iter())
        .filter(|v| v.kind == WorkKind::Task && v.shelf == Some(Shelf::Paused))
        .map(|v| format!("- {} · {}", cut(&v.title), cut(&v.attention.label)))
        .collect();
    if !held.is_empty() {
        list(
            &mut out,
            most,
            &format!("Held or blocked: {}", held.len()),
            &held,
        );
    }
    match &r.needs {
        None => out.push_str("**Waits for you: could not be read just now**\n"),
        Some(n) if n.is_empty() => out.push_str("**Waits for you: nothing**\n"),
        Some(n) => {
            let lines: Vec<String> = n.iter().map(|w| format!("- {}", cut(w))).collect();
            list(
                &mut out,
                most,
                &format!(
                    "Waits for you: {} (say \"what needs me\" and their cards come here)",
                    n.len()
                ),
                &lines,
            );
        }
    }
    match &r.landings {
        None => out.push_str("**Landed today: could not be read just now**\n"),
        Some(all) => {
            let today = |l: &&Landing| l.ended_ms >= r.day_ms;
            let (mut landed, mut not) = (Vec::new(), Vec::new());
            for l in all.iter().rev().filter(today) {
                match &l.step {
                    Step::Live => landed.push(format!("- {}", cut(&l.title))),
                    Step::Stopped(why) | Step::NotLive(why) => {
                        not.push(format!("- {} · {}", cut(&l.title), cut(why)));
                    }
                    Step::Waits | Step::Merged => {}
                }
            }
            match landed.len() {
                0 => out.push_str("**Landed today: nothing**\n"),
                n => list(&mut out, most, &format!("Landed today: {n}"), &landed),
            }
            if !not.is_empty() {
                list(
                    &mut out,
                    most,
                    &format!("Did not land: {}", not.len()),
                    &not,
                );
            }
        }
    }
    if !r.not_landed.is_empty() {
        let head = format!(
            "Finished, not landed: {} (say \"land it\" and it goes)",
            r.not_landed.len()
        );
        list(&mut out, most, &head, &r.not_landed);
    }
    let _ = writeln!(out, "**Today cost {}**", usd(r.spent_usd));
    out
}

#[cfg(test)]
#[path = "tests_work_now.rs"]
mod tests;

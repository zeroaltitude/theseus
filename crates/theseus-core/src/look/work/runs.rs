//! `look.work`'s `routines` with `routine`: one routine's last runs, each with what it cost (`theseus routine
//! runs ID`), read from `routine.runs` (`Core::routine_runs`). Plain `routines` is `horizon::routines`: every
//! routine's line, which now says what it has spent this month.
//!
//! A run's report line and the reason it was blocked are the words of the run's own session
//! (`Reader::words`), and the routine's title and stop are in the hand that wrote them (`Reader::hand`).

use std::fmt::Write;
use std::sync::Arc;

use theseus_protocol::routines::{RoutineInfo, RoutineRunsParams, RunRow};

use super::horizon::{routine_line, routines as every_routine};
use super::reader::{field, Reader};
use super::{clip, Ask};
use crate::Core;

/// The routines part: every routine, or the runs of the one `routine` names.
pub(super) async fn routines(core: &Arc<Core>, r: &Reader<'_>, ask: &Ask) -> String {
    match &ask.routine {
        None => every_routine(r),
        Some(name) => one(core, r, name, ask.runs).await,
    }
}

/// The routine `name` means (its short id or the end of its id, at least four characters), or why none.
fn named<'a, T>(
    list: &'a [(RoutineInfo, T)],
    name: &str,
    cuts: &crate::scrub::Cuts,
) -> Result<&'a (RoutineInfo, T), String> {
    let name = name.trim();
    let hits: Vec<&(RoutineInfo, T)> = list
        .iter()
        .filter(|(s, _)| {
            s.short == name || s.id == name || (name.len() >= 4 && s.id.ends_with(name))
        })
        .collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => Err(format!(
            "no routine is named `{}`: use the short id from the routines part",
            clip(name, 40, cuts)
        )),
        _ => Err(format!(
            "`{}` names more than one routine",
            clip(name, 40, cuts)
        )),
    }
}

/// A run's length as a person says it.
fn took(ms: u64) -> String {
    theseus_protocol::human_time::span(ms)
}

/// One run as a line: its number, state, when it began, how long it ran, what it cost, why it was blocked, and
/// the first line of its report.
fn run_line(run: &RunRow, r: &Reader<'_>) -> String {
    let blocked = match &run.blocked {
        Some(b) => format!(
            " · blocked on {}: {}",
            field(&b.tool, r.cuts),
            r.words(&run.task, &b.reason, 100)
        ),
        None => String::new(),
    };
    // A blocked run's report is the block, said above.
    let report = match run
        .report
        .as_deref()
        .filter(|t| !t.trim().is_empty() && run.blocked.is_none())
    {
        Some(t) => format!(" · {}", r.words(&run.task, t, 160)),
        None => String::new(),
    };
    format!(
        "- {} · run {} · {} · {} · {} · ${:.2}{blocked}{report}\n",
        field(&run.short, r.cuts),
        run.run,
        field(&run.state, r.cuts),
        field(&run.started_local, r.cuts),
        took(run.duration_ms),
        run.cost_usd
    )
}

/// The last `n` runs of the routine `name`, newest first.
async fn one(core: &Arc<Core>, r: &Reader<'_>, name: &str, n: usize) -> String {
    let list = match r.core.routines_by() {
        Ok(l) => l,
        Err(_) => return "Routines: they could not be read just now.\n".into(),
    };
    let (info, hand) = match named(&list, name, r.cuts) {
        Ok(x) => x,
        Err(why) => return format!("Routines: {why}.\n"),
    };
    let (c, id) = (Arc::clone(core), info.id.clone());
    let got = tokio::task::spawn_blocking(move || {
        c.routine_runs(&RoutineRunsParams {
            id,
            limit: Some(n as u32),
        })
    })
    .await;
    let Ok(Ok(got)) = got else {
        return "Routines: its runs could not be read just now.\n".into();
    };
    let mut out = format!("Routine. {}:\n", super::tasks::OTHERS);
    out.push_str(&routine_line(&got.routine, hand, r));
    if got.runs.is_empty() {
        out.push_str("It has not run yet.\n");
        return out;
    }
    let total: f64 = got.runs.iter().map(|x| x.cost_usd).sum();
    let _ = writeln!(
        out,
        "Its last {} of {} run{}, newest first; these cost ${total:.2}:",
        got.runs.len(),
        got.routine.runs,
        if got.routine.runs == 1 { "" } else { "s" }
    );
    for run in &got.runs {
        out.push_str(&run_line(run, r));
    }
    out
}

//! `project.today` (issues 157 and 167): what is on, from today for some days, for the owner in person alone. The calendar
//! is read through the page's own cache (`google::calendar_cache`), the tasks as `task.list` reads them, and
//! `project::today` puts them together. Nothing is written but the calendar reads' own `google.called` rows, which hold a
//! method, a status and a calendar's label.

use std::collections::BTreeSet;
use std::sync::Arc;

use theseus_google::Service;
use theseus_protocol::calendar::CalendarWindow;
use theseus_protocol::today::{TodayParams, TodayResult, MOST_DAYS};
use theseus_protocol::{error_code, TaskListParams};

use super::server::{Conn, RpcFailure};
use super::Core;
use crate::project::{stage, today};
use crate::recall::stamp;

const WHY: &str = "a day holds the titles of his events and his tasks";
const GIVEN: &str = "what is on is read";

impl Core {
    /// `project.today`: judged before anything is read.
    pub(super) async fn project_today(
        self: &Arc<Self>,
        p: TodayParams,
        conn: Conn<'_>,
    ) -> Result<TodayResult, RpcFailure> {
        let who = conn.answerer(None, p.discord.clone());
        let rule = &self.runner.place_rule;
        crate::places::owner_in_person_of(&who, rule, &self.cfg, WHY, GIVEN).map_err(|why| {
            RpcFailure::new(
                error_code::REFUSED,
                format!("project.today is the owner's alone: {why}"),
            )
        })?;
        let days = p.days.unwrap_or(1);
        if !(1..=MOST_DAYS).contains(&days) {
            return Err(RpcFailure::new(
                error_code::INVALID_PARAMS,
                format!("from 1 to {MOST_DAYS} days"),
            ));
        }
        Ok(self.today_read(self.kernel.now_ms(), days).await?)
    }

    /// The days from that of `now` on, every title with known secrets masked. The caller has made sure that he alone reads
    /// it.
    pub(crate) async fn today_read(
        self: &Arc<Self>,
        now: u64,
        days: u32,
    ) -> anyhow::Result<TodayResult> {
        let midnight = |ms| crate::google::calendar::day_start(ms, &stamp::system);
        let spans = today::spans(now, days, &midnight);
        let calendars = match (spans.first(), spans.last()) {
            (Some(a), Some(z)) => self.calendars_over(a.from_ms, z.to_ms).await,
            _ => Vec::new(),
        };
        let list = self
            .task_list(TaskListParams::default())
            .map_err(|e| anyhow::anyhow!(e.message))?;
        let wakes = self.wakes(None, None)?;
        let looks = crate::project::look::all(&self.store)?;
        let taken: BTreeSet<&str> = self.with_reads(|r| {
            let tree = stage::Tree::of(&list.records);
            let taken = list.records.iter().filter(|t| r.is_taken(&tree, t));
            taken.map(|t| t.id.as_str()).collect()
        });
        let hm = |ms| crate::wake::local(ms).hm();
        let day = |ms| {
            let l = crate::wake::local(ms);
            let date = format!("{:04}-{:02}-{:02}", l.year, l.month, l.day);
            (date, stage::day(ms, now))
        };
        let mask = |s: &str| self.tools.scrubber.scrub(s).0;
        Ok(today::today(
            now,
            &spans,
            today::Reads {
                list: &list,
                wakes: &wakes,
                calendars,
                hm: &hm,
                day: &day,
                mask: &mask,
                looks: &|id| looks.contains_key(id),
                taken: &|id| taken.contains(id),
                midnight: &midnight,
            },
        ))
    }

    /// His calendars over a span, from the page's cache; none where Google is not set up. Its reads' rows are written, as
    /// for the page.
    async fn calendars_over(self: &Arc<Self>, from_ms: u64, to_ms: u64) -> Vec<CalendarWindow> {
        let google = self.tools.google.clone();
        let Some(g) = google.filter(|g| g.services().contains(&Service::Calendar)) else {
            return Vec::new();
        };
        let read = g.calendar_window(from_ms, to_ms).await;
        self.calendar_told(read.rows, read.changed);
        read.calendars
    }
}

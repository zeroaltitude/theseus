//! `theseus project today [--days N]` (issues 157 and 167): what is on, the calendar beside his tasks, in the daemon's own
//! words (`theseus_protocol::today`). It is his alone: inside a job the daemon says no.

use anyhow::Result;
use theseus_client::Conn;
use theseus_protocol::method;
use theseus_protocol::today::{TodayParams, TodayResult};

use crate::cmd::output;

pub async fn run(conn: &mut Conn, json: bool, days: u32) -> Result<()> {
    let p = TodayParams {
        days: Some(days),
        discord: None,
    };
    let v = conn.request(method::PROJECT_TODAY, p).await?;
    output(json, v, |t: TodayResult| {
        for l in lines(&t) {
            println!("{l}");
        }
        Ok(())
    })
}

/// Today whole, then each day after it that has something on it; the days with nothing are one line.
fn lines(t: &TodayResult) -> Vec<String> {
    let mut out = Vec::new();
    let Some(first) = t.days.first() else {
        return out;
    };
    let today = t.lines();
    out.push(format!("Today, {}", first.words));
    match today.on.is_empty() && today.needs.is_empty() {
        true => out.push(format!("  {}", t.nothing())),
        false => out.extend(today.on.iter().map(|l| format!("  {l}"))),
    }
    let known = if today.unread.is_empty() {
        ""
    } else {
        " known"
    };
    out.extend(today.unread.iter().map(|l| format!("  {l}")));
    if !today.needs.is_empty() {
        out.push("Theseus needs from you".into());
        out.extend(today.needs.iter().map(|l| format!("  {l}")));
    }
    let mut free = Vec::new();
    for d in &t.days[1..] {
        let on = d.lines();
        if on.is_empty() {
            free.push(d.words.as_str());
            continue;
        }
        out.push(d.words.clone());
        out.extend(on.into_iter().map(|l| format!("  {l}")));
    }
    if !free.is_empty() {
        out.push(format!("Nothing{known} on {}.", free.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::calendar::{CalendarStatus, CalendarWindow};
    use theseus_protocol::today::{Day, DayItem};

    /// Today first, then only the days with something on them; the free ones are named in one line.
    #[test]
    fn the_free_days_are_one_line() {
        let day = |words: &str, title: Option<&str>| Day {
            words: words.into(),
            items: (title.iter())
                .map(|t| DayItem {
                    title: t.to_string(),
                    at_ms: Some(1),
                    at: Some("09:00".into()),
                    does: "yours".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut t = TodayResult {
            days: vec![
                day("Fri 25 Dec", None),
                day("Sat 26 Dec", Some("Ring the dentist")),
                day("Sun 27 Dec", None),
                day("Mon 28 Dec", None),
            ],
            ..Default::default()
        };
        assert_eq!(
            lines(&t),
            [
                "Today, Fri 25 Dec",
                "  Nothing is on.",
                "Sat 26 Dec",
                "  09:00 Ring the dentist: yours",
                "Nothing on Sun 27 Dec, Mon 28 Dec.",
            ]
        );
        // With a calendar that could not be read, no day is called free.
        t.calendars = vec![CalendarWindow {
            label: "Boat".into(),
            status: CalendarStatus::Unreachable,
            ..Default::default()
        }];
        assert_eq!(
            lines(&t),
            [
                "Today, Fri 25 Dec",
                "  Nothing is known to be on.",
                "  The calendar Boat could not be read",
                "Sat 26 Dec",
                "  09:00 Ring the dentist: yours",
                "Nothing known on Sun 27 Dec, Mon 28 Dec.",
            ]
        );
    }
}

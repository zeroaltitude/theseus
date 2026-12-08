//! `look.theseus`'s `log` part (the same amendment): the journal lines of the theseus user units, for what
//! `journalctl --user -u 'theseus*'` was run for. `since` (a duration like `30m`, `2h`, `1d`, or a time such as
//! `2026-12-05 09:00` in UTC), `match` (a substring of the line, case matters) and `limit` (1 to 500, 100 by
//! default).
//!
//! **What it reads.** The newest 5,000 lines of the units since `since`, through `journalctl --user --no-pager
//! --quiet --output=short-iso -u 'theseus*' -n 5000 [--since T]` and no other argument (`system.rs`; nothing a model
//! typed is a word of that line). Each line is then cleaned (no control character can add a line), cut at the edge
//! of a known value, and masked by the scrubber for every value the vault has given. **`match` is read on the
//! masked text**, so it cannot be used to find out whether a line holds a known value one character at a time. The
//! newest `limit` lines that match are shown, oldest first, each to 500 characters and all to 40,000.
//!
//! **What it says of itself.** How many lines it read and how many matched, that the newest 5,000 were all it looked
//! at when there were that many, and which lines it left out to fit; and, when the journal's program gave no
//! answer, why (its class and a cleaned line, never its whole output).

use serde_json::{json, Value};
use theseus_tools::sys;

use crate::scrub::Cuts;

/// The journal's lines read in one call, what a line is read to before it is masked, what a line shows, and the
/// characters in all.
pub(super) const FETCH: usize = 5_000;
const LINE_READ: usize = 2_000;
const LINE_CHARS: usize = 500;
const TOTAL_CHARS: usize = 40_000;
/// `limit`'s default and ceiling for this part.
pub(super) const DEFAULT: u32 = 100;
pub(super) const CEILING: u32 = 500;
/// A `match` is at most this long.
pub(super) const MATCH_CHARS: usize = 200;

/// What the part is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LogAsk {
    pub since: Option<Since>,
    pub contains: Option<String>,
    pub limit: u32,
}

/// A `since`, as seconds before now (`30m`) or as a moment in UTC (`2026-12-05 09:00`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Since {
    Ago(u64),
    At(i64),
}

/// `since`, read: a count and one of `s m h d w` (`90s`, `30m`, `2h`, `1d`, `1w`), or `YYYY-MM-DD`, or
/// `YYYY-MM-DD HH:MM` (with seconds if wanted), in UTC.
pub(crate) fn since_of(text: &str) -> Result<Since, String> {
    let t = text.trim();
    let bad = || {
        format!(
            "`since` is a duration like 30m, 2h, 1d or 1w, or a time in UTC like `2026-12-05 09:00`: `{}` is neither",
            crate::scrub::safe::head_marked(&sys::clean(t), 40)
        )
    };
    if let Some((n, unit)) = t.split_at_checked(t.len().saturating_sub(1)) {
        let mul = match unit {
            "s" => Some(1u64),
            "m" => Some(60),
            "h" => Some(3600),
            "d" => Some(86_400),
            "w" => Some(604_800),
            _ => None,
        };
        if let (Ok(n), Some(mul)) = (n.trim().parse::<u64>(), mul) {
            return match n.checked_mul(mul) {
                Some(s) if s > 0 => Ok(Since::Ago(s)),
                _ => Err(bad()),
            };
        }
    }
    let (date, time) = match t.split_once([' ', 'T']) {
        Some((d, tm)) => (d, Some(tm.trim_end_matches('Z').trim())),
        None => (t, None),
    };
    let mut d = date.split('-');
    let (y, mo, da) = (
        d.next().and_then(|x| x.parse::<i64>().ok()),
        d.next().and_then(|x| x.parse::<u32>().ok()),
        d.next().and_then(|x| x.parse::<u32>().ok()),
    );
    let (Some(y), Some(mo), Some(da), None) = (y, mo, da, d.next()) else {
        return Err(bad());
    };
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&da) {
        return Err(bad());
    }
    let mut secs = theseus_protocol::time::days_from_civil(y, mo, da) * 86_400;
    if let Some(tm) = time {
        let mut p = tm.split(':');
        let (h, m, s) = (
            p.next().and_then(|x| x.parse::<i64>().ok()),
            p.next().and_then(|x| x.parse::<i64>().ok()),
            p.next().map_or(Some(0), |x| x.parse::<i64>().ok()),
        );
        match (h, m, s, p.next()) {
            (Some(h), Some(m), Some(s), None)
                if (0..24).contains(&h) && (0..60).contains(&m) && (0..60).contains(&s) =>
            {
                secs += h * 3600 + m * 60 + s;
            }
            _ => return Err(bad()),
        }
    }
    Ok(Since::At(secs))
}

/// The instant of a `since`, in seconds since the epoch, given the clock; never before the epoch.
pub(crate) fn since_secs(s: Since, now: i64) -> i64 {
    match s {
        Since::Ago(a) => now
            .saturating_sub(i64::try_from(a).unwrap_or(i64::MAX))
            .max(0),
        Since::At(t) => t,
    }
}

/// `text` (a `since`: a span like `2h`, or a UTC time) as unix milliseconds, given the clock `now_ms`. The same
/// words `look.theseus`'s `log` takes, shared by the reads of `look.work` and `config.history` that take a `since`.
pub(crate) fn since_ms(text: &str, now_ms: u64) -> Result<u64, String> {
    let now_s = i64::try_from(now_ms / 1000).unwrap_or(i64::MAX);
    let secs = since_secs(since_of(text)?, now_s);
    Ok(u64::try_from(secs).unwrap_or(0).saturating_mul(1000))
}

/// The arguments of the journal's program: fixed but for the instant and the count.
pub(super) fn journal_args(since: Option<i64>) -> Vec<String> {
    let mut a: Vec<String> = [
        "--user",
        "--no-pager",
        "--quiet",
        "--output=short-iso",
        "-u",
        "theseus*",
        "-n",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    a.push(FETCH.to_string());
    if let Some(t) = since {
        a.push("--since".into());
        a.push(format!("{} UTC", sys::utc(t).trim_end_matches('Z')));
    }
    a
}

/// The words of what the journal said, and the meta: how many lines it read, matched and showed. `scrub` masks
/// every value the vault has given in a string; `cuts` places a cut at the edge of one.
pub(super) fn words(
    raw: &str,
    ask: &LogAsk,
    now: i64,
    scrub: &dyn Fn(&str) -> String,
    cuts: &Cuts,
) -> (String, Value) {
    let mut lines: Vec<String> = Vec::new();
    // Masked whole, before it is split into lines, cleaned or cut: a known value that holds a line break or another
    // control character is found in the raw text only, and each of those steps would break it.
    let masked = scrub(raw);
    for l in masked.lines() {
        // The program's own banners ("-- No entries --", "-- Journal begins at ... --"), and blank lines.
        if l.trim().is_empty() || (l.starts_with("-- ") && l.trim_end().ends_with(" --")) {
            continue;
        }
        let one = sys::clean(l);
        let (read, _) = crate::scrub::safe::head_with(cuts, &one, LINE_READ);
        lines.push(read.to_string());
    }
    let read = lines.len();
    let kept: Vec<&String> = lines
        .iter()
        .filter(|l| ask.contains.as_deref().is_none_or(|c| l.contains(c)))
        .collect();
    let matched = kept.len();
    // The newest `limit`, then as many of those, newest first, as fit; shown oldest first.
    let want = &kept[matched.saturating_sub(ask.limit as usize)..];
    let (mut shown, mut chars) = (Vec::new(), 0usize);
    for l in want.iter().rev() {
        let cut = crate::scrub::safe::head_marked_with(cuts, l, LINE_CHARS);
        chars += cut.chars().count() + 1;
        if chars > TOTAL_CHARS && !shown.is_empty() {
            break;
        }
        shown.push(cut);
    }
    shown.reverse();
    let (n, fit_left_out) = (shown.len(), want.len() - shown.len());
    let mut out = format!("Journal of the theseus user units{}", when(ask.since, now));
    out.push_str(&match (read, &ask.contains) {
        (0, _) => ": no lines.\n".to_string(),
        (r, None) => format!(": {} read", sys::count(r as u64, "line", "lines")),
        (r, Some(c)) => format!(
            ": {} read, {matched} hold \"{}\"",
            sys::count(r as u64, "line", "lines"),
            crate::scrub::safe::head_marked(&sys::clean(&scrub(c)), 80)
        ),
    });
    if read > 0 {
        if read >= FETCH {
            out.push_str(&format!(
                " (the newest {}, which is all it reads: `since` narrows it)",
                sys::grouped(FETCH as u64)
            ));
        }
        out.push_str(&match n {
            0 => ", none to show.\n".to_string(),
            _ => format!(", the newest {n} oldest first:\n"),
        });
    }
    for l in &shown {
        out.push_str(l);
        out.push('\n');
    }
    if matched > n {
        out.push_str(&format!(
            "[{n} of {matched} shown{}; `limit` (to {CEILING}), `since` or `match` narrow it]\n",
            match fit_left_out {
                0 => String::new(),
                k => format!(
                    ", {k} of the older ones left out to fit {} characters",
                    sys::grouped(TOTAL_CHARS as u64)
                ),
            }
        ));
    }
    (out, json!({"read": read, "matched": matched, "shown": n}))
}

/// What the header says of the time asked for.
fn when(since: Option<Since>, now: i64) -> String {
    match since {
        None => String::new(),
        Some(s) => {
            let t = since_secs(s, now);
            format!(", since {} ({})", sys::utc(t), sys::ago(now, t))
        }
    }
}

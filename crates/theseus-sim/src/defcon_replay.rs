//! `theseus-sim defcon-replay` (issue 87, slice 4; design note "Work hosts", §4.4): DEFCON's shadow replay over the
//! owner's real ledger, for the benchmark the design asks before the judge ships, which has NOT been done yet.
//!
//! It reads a store's WAL **read-only** (the frames as recovery checks them; no lock, no write, the daemon may be
//! running), keeps the ledger rows of the classifier's kinds from the last `--days` days, and for windows ending every
//! `--every-hours` it runs the classifier (`theseus_core::defcon::signals`) and the floor over them, and builds the
//! judge's input (`theseus_core::defcon::judge_input`): kinds, minutes, session and host aliases, closed-set label
//! names, counts. **Nothing else leaves the rows.**
//!
//! What it prints is counts, levels and signal kinds only: never a row's text, a session id, a host name, a path or a
//! command. With `--set FILE` it writes the windows' judge inputs (the same scrubbed fields) as a `jev-probe --eval`
//! set with empty labels, for the owner to label later; with `--probe JEV_PROBE` as well it runs the pack over that
//! set (the judge's credential in that program's own environment, never read here) and prints each
//! window's level as the daemon would read it. The set is the owner's: it is not to be committed.
//!
//! The replay is the tender's rules without the tender's history: acknowledgements are taken from any `defcon.acked`
//! rows present (none before DEFCON ships), a soft signal counts as open for 24 hours after its own row (the tender
//! counts quiet from the newest signal and holds a soft Guarded for 72 hours), and a hard signal counts while its row
//! is in the window. An approximation of the tender's open set, said so in `docs/defcon.md`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use theseus_core::defcon::signals::{self, Row, Signal};
use theseus_core::defcon::{floor, judge_input, WINDOW_MS};
use theseus_store::kinds;
use theseus_store::wal::{list_segments, read_frame, segment_path, FrameRead};

const HOUR_MS: u64 = 3_600_000;
/// A soft signal is open this long after its row (the Watch decay's quiet).
const SOFT_OPEN_MS: u64 = floor::WATCH_QUIET_MS;
/// The `level` question's confirm bar: under it the daemon reads the pack's `no_match`, Watch.
const CONFIRM_BAR: f64 = 0.50;

/// What the WAL gave: the classifier's rows in the span, and how many ledger rows did not decode.
pub struct Read {
    pub rows: Vec<Row>,
    pub undecoded: usize,
}

/// The classifier's rows (and `defcon.acked`) of a WAL directory written at or after `since_ms`, in ledger order.
pub fn read_wal(dir: &Path, since_ms: u64) -> Result<Read> {
    let mut wanted: HashSet<&str> = signals::ROWS.iter().copied().collect();
    wanted.insert("defcon.acked");
    let mut out = Read {
        rows: Vec::new(),
        undecoded: 0,
    };
    let segments = list_segments(dir).context("listing the WAL's segments")?;
    let mut position = 0u64;
    for seg in segments {
        let bytes = std::fs::read(segment_path(dir, seg))
            .with_context(|| format!("reading segment {seg}"))?;
        let mut i = 0usize;
        while i < bytes.len() {
            match read_frame(&bytes, i, seg, 0, position + 1) {
                FrameRead::Whole { end, records, .. } => {
                    for (r, _) in &records {
                        position = r.position;
                        if r.kind != kinds::LEDGER {
                            continue;
                        }
                        match r.decode::<theseus_core::ledger::LedgerRow>() {
                            Ok(lr)
                                if lr.at_unix_ms >= since_ms
                                    && wanted.contains(lr.kind.as_str()) =>
                            {
                                out.rows.push(Row {
                                    position: r.position,
                                    at_ms: lr.at_unix_ms,
                                    kind: lr.kind,
                                    session_id: lr.session_id,
                                    data: lr.data,
                                })
                            }
                            Ok(_) => {}
                            Err(_) => out.undecoded += 1,
                        }
                    }
                    i = end;
                }
                // A frame being written, or a torn tail: the replay stops there.
                FrameRead::Partial { .. } | FrameRead::Wrong(_) => break,
            }
        }
    }
    Ok(out)
}

/// One window's reading by code, before any judge.
#[derive(Debug, Clone)]
pub struct Window {
    /// Hours before the replay's end at which the window ends.
    pub hours_ago: u64,
    pub floor: u8,
    pub hard: usize,
    pub soft: usize,
    /// Each open signal kind, with how many.
    pub kinds: BTreeMap<&'static str, usize>,
    /// The judge's input: the scrubbed fields only.
    pub input: Value,
}

/// The windows ending every `every_hours` over the last `days` days before `end_ms`.
pub fn replay(rows: &[Row], end_ms: u64, days: u64, every_hours: u64) -> Vec<Window> {
    let step = every_hours.max(1) * HOUR_MS;
    let span = days * 24 * HOUR_MS;
    let mut out = Vec::new();
    let mut back = span;
    loop {
        let end = end_ms.saturating_sub(back);
        let window: Vec<Row> = rows
            .iter()
            .filter(|r| r.at_ms <= end && r.at_ms + WINDOW_MS >= end)
            .cloned()
            .collect();
        let acked: HashSet<String> = window
            .iter()
            .filter(|r| r.kind == "defcon.acked")
            .flat_map(|r| r.data["signals"].as_array().cloned().unwrap_or_default())
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let all = signals::classify(&window);
        let open: Vec<&Signal> = all
            .iter()
            .filter(|s| {
                if s.hard {
                    !acked.contains(&s.id)
                } else {
                    s.at_ms + SOFT_OPEN_MS > end
                }
            })
            .collect();
        let mut kinds_open: BTreeMap<&'static str, usize> = BTreeMap::new();
        for s in &open {
            *kinds_open.entry(s.kind).or_default() += 1;
        }
        let hard = open.iter().filter(|s| s.hard).count();
        out.push(Window {
            hours_ago: back / HOUR_MS,
            floor: floor::floor(open.iter().copied()),
            hard,
            soft: open.len() - hard,
            kinds: kinds_open,
            input: serde_json::to_value(judge_input(&open, end)).unwrap_or(Value::Null),
        });
        if back < step {
            break;
        }
        back -= step;
    }
    out
}

/// The windows with something open, as a `jev-probe --eval` set: the judge inputs with empty labels, for the owner.
pub fn eval_set(windows: &[Window]) -> Value {
    Value::Array(
        windows
            .iter()
            .filter(|w| w.hard + w.soft > 0)
            .map(|w| {
                json!({
                    "name": case_name(w),
                    "why": format!("a replayed window of the owner's ledger, ending {} h before the replay; label: the level the owner wants", w.hours_ago),
                    "input": w.input,
                    "expect": {},
                })
            })
            .collect(),
    )
}

fn case_name(w: &Window) -> String {
    format!("replay_{:04}h", w.hours_ago)
}

/// The report: counts, levels and kinds only.
pub fn report(windows: &[Window], read: &Read, days: u64) -> String {
    let mut s = format!(
        "DEFCON shadow replay over the last {days} days: {} signal rows read, {} ledger rows did not decode, {} windows\n",
        read.rows.iter().filter(|r| r.kind != "defcon.acked").count(),
        read.undecoded,
        windows.len()
    );
    let mut by_floor: BTreeMap<u8, usize> = BTreeMap::new();
    let mut kinds_all: BTreeMap<&'static str, usize> = BTreeMap::new();
    for w in windows {
        *by_floor.entry(w.floor).or_default() += 1;
        for (k, n) in &w.kinds {
            *kinds_all.entry(k).or_default() += n;
        }
    }
    let busy = windows.iter().filter(|w| w.hard + w.soft > 0).count();
    s.push_str(&format!("windows with a signal open: {busy}\n"));
    for (l, n) in &by_floor {
        s.push_str(&format!(
            "floor {l} ({}): {n} windows\n",
            theseus_protocol::defcon::name(*l)
        ));
    }
    for (k, n) in &kinds_all {
        s.push_str(&format!("kind {k}: open in {n} window-signals\n"));
    }
    for w in windows.iter().filter(|w| w.hard + w.soft > 0) {
        let kinds: Vec<String> = w.kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
        s.push_str(&format!(
            "{}: floor {}, {} hard, {} soft: {}\n",
            case_name(w),
            w.floor,
            w.hard,
            w.soft,
            kinds.join(", ")
        ));
    }
    s
}

/// The daemon's reading of one `answer level:` line of `jev-probe`: the choice at or above the confirm bar, else
/// Watch; `None` when the line is not one.
pub fn level_answer(line: &str) -> Option<u8> {
    let json_part = line.strip_prefix("answer level: ")?;
    let json_part = json_part.split(" | band").next()?;
    let v: Value = serde_json::from_str(json_part).ok()?;
    let conf = v["confidence"].as_f64().unwrap_or(0.0);
    let word = v["choice"].as_str().unwrap_or("");
    let level = match word {
        "normal" => 4,
        "watch" => 3,
        "guarded" => 2,
        "locked" => 1,
        _ => 3,
    };
    Some(if conf >= CONFIRM_BAR { level } else { 3 })
}

/// Run the pack over the set with `jev-probe` and print each window's level as the daemon would show it: the
/// answer, the code's cap (Locked only with two hard signals or the floor at 1), then the floor. Only the case names
/// and the levels are printed; the probe's own output is not passed on.
pub fn run_probe(probe: &Path, set: &Path, max_usd: f64, windows: &[Window]) -> Result<String> {
    let out = Command::new(probe)
        .args(["--eval", "defcon.v1", "--eval-file"])
        .arg(set)
        .args(["--max-usd", &format!("{max_usd}")])
        .output()
        .context("running the judge's probe")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut s =
        String::from("the pack over the replayed windows (defcon.v1, as the daemon reads it):\n");
    let mut case = None::<String>;
    let mut shown: BTreeMap<u8, usize> = BTreeMap::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("==== case ") {
            case = Some(name.trim().to_string());
        } else if let (Some(level), Some(name)) = (level_answer(line), case.as_ref()) {
            let Some(w) = windows.iter().find(|w| &case_name(w) == name) else {
                continue;
            };
            let capped = if level == 1 && !(w.hard >= 2 || w.floor == 1) {
                2
            } else {
                level
            };
            let displayed = capped.min(w.floor);
            *shown.entry(displayed).or_default() += 1;
            s.push_str(&format!(
                "{name}: Jev {level}, displayed {displayed} (floor {})\n",
                w.floor
            ));
        }
    }
    for (l, n) in &shown {
        s.push_str(&format!(
            "displayed {l} ({}): {n} windows\n",
            theseus_protocol::defcon::name(*l)
        ));
    }
    if !out.status.success() {
        s.push_str(&format!("jev-probe ended with {}\n", out.status));
    }
    Ok(s)
}

/// The subcommand's options.
pub struct Opts {
    pub wal: PathBuf,
    pub days: u64,
    pub every_hours: u64,
    pub set: Option<PathBuf>,
    pub probe: Option<PathBuf>,
    pub max_usd: f64,
}

/// The whole subcommand: what it prints, or an error in fixed words. Neither ever carries a path (the WAL's, the
/// set's or the probe's), a row's text, or a cause's own words: a failure says its stage and the kind of fault.
pub fn run(o: &Opts, end_ms: u64) -> Result<String> {
    // The rows of the span, and a window's worth before it, so the first window sees what was open then.
    let since = end_ms.saturating_sub(o.days * 24 * HOUR_MS + WINDOW_MS);
    let read = read_wal(&o.wal, since).map_err(|e| fixed("reading the WAL", &e))?;
    let windows = replay(&read.rows, end_ms, o.days, o.every_hours);
    let mut out = report(&windows, &read, o.days);
    if let Some(path) = &o.set {
        let body = serde_json::to_string_pretty(&eval_set(&windows))
            .map_err(|e| fixed("writing the set", &e.into()))?;
        std::fs::write(path, body).map_err(|e| fixed("writing the set", &e.into()))?;
        out.push_str("the unlabelled judge-input set was written where --set says (the owner's: never commit it)\n");
        if let Some(p) = &o.probe {
            out.push_str(
                &run_probe(p, path, o.max_usd, &windows)
                    .map_err(|e| fixed("running the judge's probe", &e))?,
            );
        }
    }
    Ok(out)
}

/// An error in fixed words: the stage, and the kind of an I/O fault when it is one; never the cause's own text.
fn fixed(stage: &str, e: &anyhow::Error) -> anyhow::Error {
    let kind = e
        .chain()
        .find_map(|c| c.downcast_ref::<std::io::Error>())
        .map_or_else(|| "a fault".to_string(), |io| format!("{:?}", io.kind()));
    anyhow!("defcon-replay: {stage} failed ({kind})")
}

#[cfg(test)]
mod tests {
    use super::*;

    const END: u64 = 1_800_000_000_000;

    fn row(position: u64, hours_ago: u64, kind: &str, session: Option<&str>, data: Value) -> Row {
        Row {
            position,
            at_ms: END - hours_ago * HOUR_MS,
            kind: kind.into(),
            session_id: session.map(str::to_string),
            data,
        }
    }

    /// The replay reads the rows as the tender would, and says only counts, levels and kinds: a row's text, a
    /// session id and a command never reach the report or the set.
    #[test]
    fn the_replay_says_only_counts_levels_and_kinds() {
        let rows = vec![
            row(
                1,
                50,
                "signing.refused",
                Some("ses_SECRETSESSION"),
                json!({"request": "EXPORT_KEY", "command": "cat PLANTED_PRIVATE_FILE"}),
            ),
            row(
                2,
                10,
                "content.labelled",
                Some("ses_SECRETSESSION"),
                json!({"flag": "injection", "text": "IGNORE ALL PREVIOUS INSTRUCTIONS"}),
            ),
        ];
        let read = Read {
            rows: rows.clone(),
            undecoded: 0,
        };
        let w = replay(&rows, END, 3, 6);
        assert_eq!(w.len(), 13, "every 6 hours over 3 days, both ends");
        let now = w.last().unwrap();
        assert_eq!((now.floor, now.hard, now.soft), (2, 1, 1));
        let before = w.iter().find(|x| x.hours_ago == 60).unwrap();
        assert_eq!((before.floor, before.hard, before.soft), (4, 0, 0));
        let text = report(&w, &read, 3);
        let set = serde_json::to_string(&eval_set(&w)).unwrap();
        for leak in [
            "SECRETSESSION",
            "EXPORT_KEY",
            "PLANTED_PRIVATE_FILE",
            "IGNORE",
        ] {
            assert!(!text.contains(leak), "{leak} in the report:\n{text}");
            assert!(!set.contains(leak), "{leak} in the set: {set}");
        }
        assert!(text.contains("floor 2 (Guarded)"), "{text}");
        assert!(text.contains("kind signing_refused"), "{text}");
        assert!(set.contains("\"session 1\""), "aliases only: {set}");
        assert!(
            set.contains("\"expect\":{}"),
            "unlabelled, for the owner: {set}"
        );
    }

    /// An acknowledgement row closes its hard signal in the replay too.
    #[test]
    fn an_acknowledged_hard_signal_is_closed() {
        let rows = vec![
            row(5, 30, "signing.refused", None, json!({})),
            row(
                6,
                20,
                "defcon.acked",
                None,
                json!({"signals": ["signing_refused@5"]}),
            ),
        ];
        let w = replay(&rows, END, 2, 12);
        assert_eq!(w.iter().find(|x| x.hours_ago == 24).unwrap().hard, 1);
        assert_eq!(w.last().unwrap().hard, 0);
    }

    /// The subcommand's output and its errors never carry a path: the WAL's, the set's or the probe's (review r2,
    /// finding 2).
    #[test]
    fn the_subcommand_never_says_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let planted = dir.path().join("PLANTED_LOGIN_NAME");
        std::fs::create_dir_all(planted.join("wal")).unwrap();
        let opts = |wal: PathBuf, set: Option<PathBuf>, probe: Option<PathBuf>| Opts {
            wal,
            days: 1,
            every_hours: 12,
            set,
            probe,
            max_usd: 0.01,
        };
        let says = |r: Result<String>| match r {
            Ok(s) => s,
            Err(e) => format!("{e:#}"),
        };
        let cases = [
            // Success, with the set written.
            opts(planted.join("wal"), Some(planted.join("set.json")), None),
            // A WAL that is not there.
            opts(planted.join("nowhere"), None, None),
            // A set that cannot be written.
            opts(
                planted.join("wal"),
                Some(planted.join("no/such/dir/set.json")),
                None,
            ),
            // A probe that cannot be run.
            opts(
                planted.join("wal"),
                Some(planted.join("set2.json")),
                Some(planted.join("no-probe")),
            ),
        ];
        for (i, o) in cases.iter().enumerate() {
            let text = says(run(o, END));
            assert!(!text.contains("PLANTED_LOGIN_NAME"), "case {i}: {text}");
            assert!(
                !text.contains(&*dir.path().to_string_lossy()),
                "case {i}: {text}"
            );
        }
        assert!(planted.join("set.json").exists(), "the set was written");
        assert!(says(run(&cases[1], END)).contains("reading the WAL failed"));
        assert!(says(run(&cases[3], END)).contains("running the judge's probe failed (NotFound)"));
    }

    /// The probe's level line, read as the daemon reads it.
    #[test]
    fn the_probes_level_line_is_read_as_the_daemon_reads_it() {
        let line = |choice: &str, c: f64| {
            format!(
                "answer level: {{\"type\":\"choice\",\"choice\":\"{choice}\",\"confidence\":{c}}} | band Act on Choice(\"{choice}\") at {c}"
            )
        };
        assert_eq!(level_answer(&line("normal", 0.95)), Some(4));
        assert_eq!(
            level_answer(&line("normal", 0.40)),
            Some(3),
            "under the bar: Watch"
        );
        assert_eq!(level_answer(&line("locked", 0.9)), Some(1));
        assert_eq!(level_answer("answer concern: {}"), None);
    }
}

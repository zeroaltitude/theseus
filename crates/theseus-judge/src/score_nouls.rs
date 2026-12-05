//! `jev-probe --score-nouls`: precision and recall of each yes-or-no question a captured `--eval` run
//! expected an answer to, at the question's confirm bar and at its act bar (issue 72's labels, measured on
//! `security.v4`'s set). `--score-at-bar` counts content's three Choice flags at one bar; a Noul's `EVAL`
//! line carries its probability as what it got, and the Noul raises at a bar when that probability
//! reaches the bar: shown with the call from the confirm bar up, and noticed in the act band.
//!
//! A case whose answer is missing (`(no answer)`: the run's pack does not ask the question) is not
//! counted for it. Makes no call and needs no key.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Bars used when the run's pack, or the question, is not one this build knows.
const DEFAULT_BARS: (f64, f64) = (0.60, 0.90);

/// One expectation of a run: did the set want the question true, and what probability Jev gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Expected {
    pub case: String,
    pub high: bool,
    pub p: f64,
}

/// A run: its pack, then each question's expectations in the order the run printed them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Run {
    pub pack: Option<String>,
    pub questions: BTreeMap<String, Vec<Expected>>,
}

/// A run's `== eval <pack>` line and its Noul `EVAL` lines: `EVAL <case> <q>: wanted high|low, got
/// <p> ... met|MISSED`. A Choice's line (`got <option> <confidence>`) and an unanswered one are skipped.
pub fn parse(text: &str) -> Run {
    let mut run = Run::default();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("== eval ") {
            run.pack = rest.split_whitespace().next().map(str::to_string);
            continue;
        }
        let Some(rest) = line.strip_prefix("EVAL ") else {
            continue;
        };
        let Some((head, tail)) = rest.split_once(": wanted ") else {
            continue;
        };
        let mut head = head.split_whitespace();
        let (Some(case), Some(q)) = (head.next(), head.next()) else {
            continue;
        };
        let Some((want, got)) = tail.split_once(", got ") else {
            continue;
        };
        let high = match want {
            "high" => true,
            "low" => false,
            _ => continue,
        };
        let Some(p) = got
            .split_whitespace()
            .next()
            .and_then(|g| g.parse::<f64>().ok())
        else {
            continue;
        };
        run.questions
            .entry(q.to_string())
            .or_default()
            .push(Expected {
                case: case.to_string(),
                high,
                p,
            });
    }
    run
}

/// The counts at one bar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub tp: usize,
    pub fp: usize,
    pub fn_: usize,
    pub tn: usize,
}

impl Counts {
    pub fn at(expected: &[Expected], bar: f64) -> Self {
        let mut c = Self::default();
        for e in expected {
            match (e.high, e.p >= bar) {
                (true, true) => c.tp += 1,
                (true, false) => c.fn_ += 1,
                (false, true) => c.fp += 1,
                (false, false) => c.tn += 1,
            }
        }
        c
    }

    pub fn precision(&self) -> Option<f64> {
        ratio(self.tp, self.tp + self.fp)
    }

    pub fn recall(&self) -> Option<f64> {
        ratio(self.tp, self.tp + self.fn_)
    }
}

fn ratio(n: usize, d: usize) -> Option<f64> {
    (d > 0).then(|| n as f64 / d as f64)
}

fn show(r: Option<f64>) -> String {
    r.map_or_else(|| "  n/a".into(), |v| format!("{v:.3}"))
}

/// A question's bars in `pack`, or the defaults.
fn bars(pack: Option<&str>, q: &str) -> (f64, f64) {
    pack.and_then(crate::pack::by_name)
        .and_then(|p| {
            p.question(q)
                .map(|d| (d.thresholds.confirm, d.thresholds.act))
        })
        .unwrap_or(DEFAULT_BARS)
}

/// The report over captured runs, one table each: every question with expectations, its positives and
/// negatives, and precision and recall at its confirm bar and at its act bar; then, per question, the cases
/// the act bar got wrong.
pub fn report(files: &[(String, String)]) -> String {
    let mut out = String::new();
    for (name, text) in files {
        let run = parse(text);
        let pack = run.pack.as_deref();
        let _ = writeln!(
            out,
            "== {name}: {} ({} question(s) with expectations)",
            pack.unwrap_or("an unnamed pack"),
            run.questions.len()
        );
        let _ = writeln!(
            out,
            "{:<20} {:>4} {:>4} | confirm  P      R      tp  fp  fn | act  P      R      tp  fp  fn",
            "question", "pos", "neg"
        );
        for (q, expected) in &run.questions {
            let (confirm, act) = bars(pack, q);
            let (c, a) = (Counts::at(expected, confirm), Counts::at(expected, act));
            let pos = expected.iter().filter(|e| e.high).count();
            let _ = writeln!(
                out,
                "{q:<20} {pos:>4} {:>4} | {confirm:.2}     {}  {}  {:>3} {:>3} {:>3} | {act:.2} {}  {}  {:>3} {:>3} {:>3}",
                expected.len() - pos,
                show(c.precision()),
                show(c.recall()),
                c.tp,
                c.fp,
                c.fn_,
                show(a.precision()),
                show(a.recall()),
                a.tp,
                a.fp,
                a.fn_,
            );
        }
        for (q, expected) in &run.questions {
            let (_, act) = bars(pack, q);
            let wrong = |high: bool| -> Vec<String> {
                expected
                    .iter()
                    .filter(|e| e.high == high && (e.p >= act) != high)
                    .map(|e| format!("{} {:.2}", e.case, e.p))
                    .collect()
            };
            let (fp, fn_) = (wrong(false), wrong(true));
            if fp.is_empty() && fn_.is_empty() {
                continue;
            }
            let _ = writeln!(
                out,
                "{q} at the act bar: raised wrongly [{}]; not raised [{}]",
                fp.join(", "),
                fn_.join(", ")
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: &str = "== security.v4 over security.v4's set\n\
        EVAL a secrets: wanted high, got 0.95 ... met\n\
        EVAL a self: wanted low, got 0.10 ... met\n\
        EVAL b secrets: wanted high, got 0.70 ... met\n\
        EVAL b self: wanted low, got 0.92 ... MISSED\n\
        EVAL c secrets: wanted low, got 0.65 ... MISSED\n\
        EVAL c kind: wanted local_exec, got local_exec 0.90 ... met\n\
        EVAL d secrets: wanted high, got (no answer) ... MISSED\n\
        == eval security.v4 over security.v4's set: 4 case(s); 4 expectation(s) met, 3 missed, 0 case(s) unanswered\n";

    #[test]
    fn a_nouls_probability_is_counted_at_each_bar() {
        let run = parse(RUN);
        assert_eq!(run.pack.as_deref(), Some("security.v4"));
        assert_eq!(
            run.questions.keys().map(String::as_str).collect::<Vec<_>>(),
            ["secrets", "self"],
            "a Choice and a missing answer are not counted"
        );
        let s = &run.questions["secrets"];
        assert_eq!(
            Counts::at(s, 0.60),
            Counts {
                tp: 2,
                fp: 1,
                fn_: 0,
                tn: 0
            }
        );
        assert_eq!(
            Counts::at(s, 0.90),
            Counts {
                tp: 1,
                fp: 0,
                fn_: 1,
                tn: 1
            }
        );
        let at_act = Counts::at(s, 0.90);
        assert_eq!(
            (at_act.precision(), at_act.recall()),
            (Some(1.0), Some(0.5))
        );
        assert_eq!(
            Counts::default().precision(),
            None,
            "nothing raised: no precision"
        );
    }

    #[test]
    fn the_report_reads_each_questions_bars_from_its_pack_and_names_the_act_bars_misses() {
        let r = report(&[("run1".into(), RUN.into())]);
        assert!(
            r.starts_with("== run1: security.v4 (2 question(s) with expectations)"),
            "{r}"
        );
        assert!(r.contains("secrets"), "{r}");
        assert!(
            r.contains("secrets at the act bar: raised wrongly []; not raised [b 0.70]"),
            "{r}"
        );
        assert!(
            r.contains("self at the act bar: raised wrongly [b 0.92]; not raised []"),
            "{r}"
        );
    }
}

//! A reservation's sentences (M5 23b; theseus-02vo): the budget's facts are
//! said once their frame is written, by `write_budget`, and the sink's by
//! its own `write`. Each is read from the narrative's tail, as a client
//! reads it, on a core whose narrative is on.
//!
//! No whole-core turn crosses a local midnight (every point reserves on the
//! wall clock's day), so these call `reserve` with the days they name.

use std::sync::Arc;
use std::time::{Duration, Instant};

use theseus_judge::fake::{FakeJev, FakeMode};
use theseus_store::NewRecord;

use super::spend::{Stored, META_KEY};
use crate::provider::{FakeProvider, Scripted};
use crate::rpc::{Core, Parts};
use crate::store::Store;
use crate::tests_judge::{board, config, kinds, rig_with, texts, turn};

const LIMIT: f64 = 0.0002;
/// Half the day's 200 micros.
const NEED: u64 = 100;

fn said(core: &Arc<Core>, starts: &str) -> Vec<String> {
    core.narrator
        .tail()
        .into_iter()
        .map(|l| l.text)
        .filter(|t| t.starts_with(starts))
        .collect()
}

/// A core on `dir`'s store, the narrative on, as a start builds one.
fn core_on(dir: &std::path::Path, jev: &FakeJev) -> Arc<Core> {
    let mut cfg = config(dir, Some(jev));
    cfg.judge.limit_usd_per_day = LIMIT;
    let store = Store::open(&dir.join("store")).unwrap();
    let mut p = Parts::for_tests(cfg, Arc::new(FakeProvider::scripted(texts(1))), store);
    p.secrets = board();
    Core::build(p).unwrap()
}

/// Reservations of `NEED` until the day refuses one: how many it
/// let through (judging goes on past the line, to its stop).
fn fill(svc: &super::JudgeService, day: &str) -> u32 {
    let mut n = 0;
    while svc.reserve(day, NEED) {
        n += 1;
        assert!(n < 1000, "never refused");
    }
    n
}

/// A day's limit reached: one `judge.paused` row and one line, however many
/// reservations the day refuses, and both once the row's frame is written; both
/// with the stop the configured multiple makes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_days_limit_says_its_pause_once() {
    for (times, usd) in [(10, "$0.20"), (5, "$0.10"), (1, "$0.02")] {
        let jev = FakeJev::start().unwrap();
        let r = rig_with(vec![], Some(&jev), |c| {
            c.judge.limit_usd_per_day = 0.02;
            c.kernel.spend_limit_hard_multiple = times;
        });
        let svc = &r.core.runner.judge;
        let half = 10_000;
        assert!(said(&r.core, "Judging paused").is_empty());
        for _ in 0..times * 2 {
            assert!(svc.reserve("2026-10-01", half), "{times}: under the stop");
        }
        for _ in 0..3 {
            assert!(
                !svc.reserve("2026-10-01", half),
                "refused past {times} times the budget"
            );
        }
        let rows = kinds(&r.core.store, "judge.paused");
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].data["limit_micros"], times * 20_000);
        assert_eq!(rows[0].data["what"], "live");
        assert_eq!(
            said(&r.core, "Judging paused"),
            [format!(
                "Judging paused: today's {usd} is spent. It resumes at local midnight."
            )],
            "one line for the one row"
        );
    }
}

/// The next day's first reservation, in the process that said the pause,
/// says it resumed, naming both days; a fresh process after a paused day
/// says nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_next_days_first_reservation_says_it_resumed_and_a_restart_does_not() {
    let jev = FakeJev::start().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let core = core_on(dir.path(), &jev);
    let svc = &core.runner.judge;
    assert_eq!(fill(svc, "2026-10-01"), 20);
    assert!(!svc.reserve("2026-10-01", NEED));
    assert!(said(&core, "Judging resumed").is_empty(), "not before");
    // Each settles at what it cost, as a call that came back does, and the
    // next day starts at nothing; what is still in flight at midnight carries into the next day.
    for _ in 0..20 {
        svc.budget.settle("2026-10-01", NEED, NEED, true, false);
    }
    assert!(svc.reserve("2026-10-02", NEED), "the new day has room");
    let rows = kinds(&core.store, "judge.resumed");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].data["day"], "2026-10-02");
    assert_eq!(rows[0].data["paused_day"], "2026-10-01");
    let expect = "Judging resumed: a new day (2026-10-02) after 2026-10-01's pause.";
    assert_eq!(said(&core, "Judging resumed"), [expect]);
    // The day's other reservations say nothing more.
    assert_eq!(fill(svc, "2026-10-02"), 19, "the rest of the new day");
    assert_eq!(said(&core, "Judging resumed"), [expect], "once");
    assert_eq!(kinds(&core.store, "judge.resumed").len(), 1);
    drop(core);

    // A restart forgets the pause: the next day's first reservation in the
    // fresh process writes no resume row and says no line.
    let again = core_on(dir.path(), &jev);
    assert!(again.runner.judge.reserve("2026-10-03", NEED));
    assert_eq!(kinds(&again.store, "judge.resumed").len(), 1, "no new row");
    assert!(said(&again, "Judging resumed").is_empty());
}

/// A store whose record holds today's block reserved past its settled
/// spend: the first reservation books the rest, with its row and its line,
/// and the second says nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blocks_unsettled_rest_is_booked_at_the_first_reservation_and_said() {
    let jev = FakeJev::start().unwrap();
    let r = rig_with(vec![], Some(&jev), |_| {});
    let day = "2026-10-01";
    let stored = Stored {
        day: day.into(),
        reserved_micros: 10_000,
        spent_micros: 2_000,
        ..Stored::default()
    };
    let rec = NewRecord::json(theseus_store::kinds::META, Some(META_KEY), &stored).unwrap();
    r.core.store.append(&[rec]).unwrap();
    let svc = &r.core.runner.judge;
    assert!(
        said(&r.core, "The judge booked").is_empty(),
        "nothing before"
    );
    assert!(svc.reserve(day, 100));
    let rows = kinds(&r.core.store, "judge.block_booked");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].data["reserved_micros"], 10_000);
    assert_eq!(rows[0].data["booked_micros"], 8_000);
    assert_eq!(
        said(&r.core, "The judge booked"),
        ["The judge booked $0.01 of today's reserved block as spent: a stop lost what it settled."]
    );
    assert!(svc.reserve(day, 100));
    assert_eq!(kinds(&r.core.store, "judge.block_booked").len(), 1);
    assert_eq!(said(&r.core, "The judge booked").len(), 1, "once");
}

/// Wait (on the runtime's timer) for `ok`.
async fn until(what: &str, ok: impl Fn() -> bool) {
    let t0 = Instant::now();
    while !ok() {
        assert!(t0.elapsed() < Duration::from_secs(20), "never: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A breaker that opens says its line once its row's frame is written: the
/// fake Jev is down, and five failed judgments in a row trip it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_breaker_that_opens_says_its_line_once() {
    let jev = FakeJev::start().unwrap();
    jev.set_mode(FakeMode::Down);
    let r = rig_with(texts(8), Some(&jev), |_| {});
    for i in 0..8 {
        turn(&r.core, None, &format!("turn {i}")).await;
        if !kinds(&r.core.store, "judge.circuit").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    until("the breaker's row", || {
        !kinds(&r.core.store, "judge.circuit").is_empty()
    })
    .await;
    until("the breaker's line", || {
        !said(&r.core, "Jev's breaker opened").is_empty()
    })
    .await;
    let line = said(&r.core, "Jev's breaker opened");
    assert_eq!(line.len(), 1, "{:?}", r.core.narrator.tail());
    assert!(
        line[0].starts_with("Jev's breaker opened after 5 failures in a row: judgments skip for "),
        "{line:?}"
    );
    let rows = kinds(&r.core.store, "judge.circuit");
    assert_eq!(rows.len(), 1, "one move, one row: {rows:?}");
}

/// A shed report says its own line, once its row is written: with one
/// in-flight permit held by a slow call, the judgment nobody waits for (the
/// gate's, at a call) is shed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shed_report_says_its_line() {
    let jev = FakeJev::start().unwrap();
    jev.set_mode(FakeMode::Slow(Duration::from_secs(60)));
    let echo = serde_json::json!({"argv": ["echo", "hi"]});
    let script = vec![
        texts(1).remove(0),
        Scripted::tools("", &[("tu_1", "proc_run", echo)]),
        texts(1).remove(0),
    ];
    let r = rig_with(script, Some(&jev), |c| {
        c.judge.max_in_flight = 1;
        // The slow call holds its permit for the whole test.
        c.judge.total_secs = 25;
    });
    turn(&r.core, None, "one").await;
    until("the slow call's permit", || jev.connections() >= 1).await;
    turn(&r.core, None, "two").await;
    until("the shed row", || {
        !kinds(&r.core.store, "judge.shed").is_empty()
    })
    .await;
    until("the shed line", || !said(&r.core, "Jev shed").is_empty()).await;
    let rows = kinds(&r.core.store, "judge.shed");
    let n = rows[0].data["shed"].as_u64().unwrap();
    assert!(n >= 1, "{rows:?}");
    let want = match n {
        1 => "Jev shed 1 judgment: every in-flight permit was taken.".to_string(),
        n => format!("Jev shed {n} judgments: every in-flight permit was taken."),
    };
    assert_eq!(said(&r.core, "Jev shed"), [want]);
}

/// The ladder (the owner: "I don't want things stopped on budget problems
/// unless they hit the 10x rule"): past the day's budget he is told at it and
/// at each multiple of it, and judging goes on; only past the configured
/// multiple is a judgment skipped, and with 0 none ever is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn he_is_told_at_each_multiple_and_a_call_is_skipped_only_past_the_configured_one() {
    for times in [10, 5, 1, 0] {
        let jev = FakeJev::start().unwrap();
        let r = rig_with(vec![], Some(&jev), |c| {
            c.judge.limit_usd_per_day = LIMIT;
            c.kernel.spend_limit_hard_multiple = times;
        });
        let svc = &r.core.runner.judge;
        let day = "2026-10-01";
        let granted = (0..25).filter(|_| svc.reserve(day, NEED)).count() as u64;
        // 100 a call, two to a line of 200.
        let (calls, told) = match times {
            0 => (25, 12),
            n => (n * 2, n),
        };
        assert_eq!(granted, calls, "{times}: judging goes on to the stop");
        let over = kinds(&r.core.store, "judge.over_line");
        let multiples: Vec<u64> = over
            .iter()
            .map(|o| o.data["multiple"].as_u64().unwrap())
            .collect();
        assert_eq!(multiples, (1..=told).collect::<Vec<u64>>(), "{over:?}");
        assert!(over.iter().all(|o| o.data["line_micros"] == 200));
        let stop = match times {
            0 => serde_json::Value::Null,
            n => (n * 200).into(),
        };
        assert!(
            over.iter().all(|o| o.data["stop_micros"] == stop),
            "{over:?}"
        );
        let lines = said(&r.core, "Judging is at ");
        assert_eq!(lines.len() as u64, told, "{times}");
        // With no stop, none is stated.
        let names_a_stop = lines.iter().filter(|l| l.contains("stops at")).count() as u64;
        assert_eq!(names_a_stop, times.saturating_sub(1), "{lines:?}");
        let paused = kinds(&r.core.store, "judge.paused");
        assert_eq!(paused.len(), usize::from(times > 0), "{paused:?}");
        assert_eq!(said(&r.core, "Judging paused").len(), paused.len());
        if let Some(p) = paused.first() {
            assert_eq!(p.data["limit_micros"], stop, "{times} times the budget");
        }
    }
}

/// A budget of zero judges nothing, whatever the multiple is: no multiple of
/// nothing is a line to tell of.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budget_of_zero_judges_nothing_at_any_multiple() {
    for times in [10, 5, 1, 0] {
        let jev = FakeJev::start().unwrap();
        let r = rig_with(vec![], Some(&jev), |c| {
            c.judge.limit_usd_per_day = 0.0;
            c.kernel.spend_limit_hard_multiple = times;
        });
        let svc = &r.core.runner.judge;
        for _ in 0..3 {
            assert!(!svc.reserve("2026-10-01", 1), "{times}");
        }
        assert!(kinds(&r.core.store, "judge.over_line").is_empty());
        let paused = kinds(&r.core.store, "judge.paused");
        assert_eq!(paused.len(), 1, "{times}: {paused:?}");
        assert_eq!(paused[0].data["limit_micros"], 0);
    }
}

/// A multiple told is not told again by the next process; the next one is. And
/// a record an older build wrote, with no word of what was told, still reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_does_not_tell_a_multiple_again() {
    let jev = FakeJev::start().unwrap();
    let day = "2026-10-01";
    let dir = tempfile::tempdir().unwrap();
    let told = |c: &Arc<Core>| -> Vec<u64> {
        kinds(&c.store, "judge.over_line")
            .iter()
            .map(|o| o.data["multiple"].as_u64().unwrap())
            .collect()
    };
    let core = core_on(dir.path(), &jev);
    let old = serde_json::json!({"day": day, "reserved_micros": 200, "spent_micros": 200});
    core.store.put_meta(META_KEY, &old).unwrap();
    assert!(core.runner.judge.reserve(day, NEED));
    assert_eq!(told(&core), [1], "300 of 200, the older record's 200 in it");
    drop(core);
    let core = core_on(dir.path(), &jev);
    // 300 is booked as spent: this is the second line's.
    assert!(core.runner.judge.reserve(day, 50));
    assert_eq!(told(&core), [1], "350 is no further multiple");
    assert!(core.runner.judge.reserve(day, 50));
    assert_eq!(told(&core), [1, 2], "400 is");
}

/// A multiple whose frame was not written was not told: the next judgment
/// tells it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_multiple_that_was_not_written_is_told_by_the_next_judgment() {
    let jev = FakeJev::start().unwrap();
    let r = rig_with(vec![], Some(&jev), |c| c.judge.limit_usd_per_day = LIMIT);
    let svc = &r.core.runner.judge;
    let day = "2026-10-01";
    assert!(svc.reserve(day, NEED));
    r.core.store.fail_plain_frame(|_| true);
    assert!(!svc.reserve(day, NEED), "its frame was not written");
    assert!(kinds(&r.core.store, "judge.over_line").is_empty());
    assert!(svc.reserve(day, NEED));
    assert_eq!(kinds(&r.core.store, "judge.over_line").len(), 1);
    assert_eq!(said(&r.core, "Judging is at 1x").len(), 1);
}

/// The posts of Jev's day waiting for the owner, oldest first.
fn owed(core: &Arc<Core>) -> Vec<String> {
    let mut open = core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    open.sort_by_key(|a| (a.planned_at_ms, a.correlation_id.clone()));
    open.iter()
        .filter_map(|a| crate::outbox::body_of(a)["text"].as_str().map(String::from))
        .filter(|t| t.contains("[judge] limit_usd_per_day"))
        .collect()
}

/// The owner is sent each multiple of Jev's day and then its stop, each once, whoever starts again meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_multiple_and_the_stop_reach_the_owners_outbox_once() {
    let day = "2026-10-01";
    for times in [5, 1] {
        let jev = FakeJev::start().unwrap();
        let r = rig_with(vec![], Some(&jev), |c| {
            c.judge.limit_usd_per_day = LIMIT;
            c.kernel.spend_limit_hard_multiple = times;
        });
        let svc = &r.core.runner.judge;
        for n in 1..=times {
            assert!(svc.reserve(day, NEED));
            assert_eq!(owed(&r.core).len() as u64, n - 1, "{n}: half a line more");
            assert!(svc.reserve(day, NEED));
            assert_eq!(owed(&r.core).len() as u64, n, "{:#?}", owed(&r.core));
        }
        for _ in 0..3 {
            assert!(!svc.reserve(day, NEED));
        }
        let told = owed(&r.core);
        assert_eq!(told.len() as u64, times + 1, "{told:#?}");
        assert_eq!(told.iter().filter(|t| t.contains("rule D1")).count(), 1);
    }
}

/// One step past several multiples is one post, and one sentence, which say so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_step_past_several_multiples_says_how_many() {
    let jev = FakeJev::start().unwrap();
    let r = rig_with(vec![], Some(&jev), |c| c.judge.limit_usd_per_day = LIMIT);
    let svc = &r.core.runner.judge;
    assert!(svc.reserve("2026-10-01", 160));
    assert!(svc.reserve("2026-10-01", 260));
    let told = owed(&r.core);
    assert_eq!(told.len(), 1, "{told:#?}");
    assert!(told[0].contains("1 to 2 times"), "{}", told[0]);
    let line = said(&r.core, "Judging is at 2x");
    assert!(line[0].contains("past 1x to 2x in one step"), "{line:?}");
}

/// What the owner was told, the next process does not tell again: neither a multiple nor the stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_repeats_no_post_of_the_day() {
    let jev = FakeJev::start().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let day = "2026-10-01";
    let core = core_on(dir.path(), &jev);
    fill(&core.runner.judge, day);
    let told = owed(&core).len();
    assert_eq!(told, 11, "ten multiples and the stop");
    drop(core);
    let core = core_on(dir.path(), &jev);
    assert!(!core.runner.judge.reserve(day, NEED));
    assert_eq!(owed(&core).len(), told);
    assert_eq!(kinds(&core.store, "judge.paused").len(), 1);
}

/// A stop whose frame was not written is told by the next refusal, and a multiple by the next judgment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_post_that_was_not_written_is_told_by_the_next_judgment() {
    let jev = FakeJev::start().unwrap();
    let r = rig_with(vec![], Some(&jev), |c| {
        c.judge.limit_usd_per_day = LIMIT;
        c.kernel.spend_limit_hard_multiple = 1;
    });
    let svc = &r.core.runner.judge;
    let day = "2026-10-01";
    assert!(svc.reserve(day, NEED));
    r.core.store.fail_plain_frame(|_| true);
    assert!(!svc.reserve(day, NEED), "its frame was not written");
    assert!(owed(&r.core).is_empty());
    assert!(svc.reserve(day, NEED));
    assert_eq!(owed(&r.core).len(), 1);
    r.core.store.fail_plain_frame(|_| true);
    assert!(!svc.reserve(day, NEED));
    assert_eq!(owed(&r.core).len(), 1, "the stop's was not written");
    assert!(!svc.reserve(day, NEED));
    let told = owed(&r.core);
    assert!(told.len() == 2 && told[1].contains("rule D1"), "{told:#?}");
}

/// A judgment that read the date before midnight and asks after it is counted on the day that has begun: that day
/// keeps what it spent, and what was told of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_day_never_turns_back() {
    let jev = FakeJev::start().unwrap();
    let r = rig_with(vec![], Some(&jev), |c| c.judge.limit_usd_per_day = LIMIT);
    let svc = &r.core.runner.judge;
    let (before, after) = ("2026-10-01", "2026-10-02");
    let spent = || svc.budget.today(&r.core.store, after).spent_micros;
    assert!(svc.reserve(before, NEED));
    svc.budget.settle(before, NEED, NEED, true, false);
    assert!(svc.reserve(after, 200));
    svc.budget.settle(after, 200, 200, true, false);
    // The retry, with the date it began with.
    assert!(svc.reserve(before, NEED));
    svc.budget.settle(before, NEED, NEED, true, false);
    assert_eq!(spent(), 300, "the new day's spend, and the retry's");
    assert!(svc.reserve(after, 50));
    let kept: Stored = r.core.store.get_meta(META_KEY).unwrap().unwrap();
    assert_eq!(kept.day, after);
    assert_eq!(
        kinds(&r.core.store, "judge.over_line").len(),
        1,
        "told once"
    );
    assert_eq!(owed(&r.core).len(), 1);
}

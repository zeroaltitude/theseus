//! A sweep says so before it stops: the stages, the once-a-day rule, and the
//! completeness walk (a sweep with no notice at its stop fails it).

use theseus_judge::fake::FakeJev;

use super::{stage, Stage, SweepId, NEAR_PERCENT, SWEEPS};
use crate::tests_judge::{kinds, rig_with};

#[test]
fn the_stages_are_quiet_near_and_stopped_and_a_cap_of_zero_is_off() {
    assert_eq!(stage(1_000, 1, 100, 100), Stage::Quiet);
    assert_eq!(stage(1_000, 1, 700, 100), Stage::Near, "at the near line");
    assert_eq!(
        stage(1_000, 1, 900, 100),
        Stage::Near,
        "at the cap, not past it"
    );
    assert_eq!(stage(1_000, 1, 900, 101), Stage::Stopped);
    assert_eq!(
        stage(0, 1, 5, 5),
        Stage::Quiet,
        "a sweep that is off never stops"
    );
    assert_eq!(NEAR_PERCENT, 80);
}

/// The line only tells; the stop is ten times it (the owner: nothing stops
/// on a budget before that).
#[test]
fn past_the_line_a_sweep_is_told_and_stops_only_at_ten_times() {
    assert_eq!(stage(1_000, 10, 900, 101), Stage::Over);
    assert_eq!(stage(1_000, 10, 7_000, 999), Stage::Over);
    assert_eq!(stage(1_000, 10, 7_000, 1_000), Stage::Near);
    assert_eq!(stage(1_000, 10, 9_000, 1_000), Stage::Near);
    assert_eq!(stage(1_000, 10, 9_000, 1_001), Stage::Stopped);
    assert_eq!(stage(1_000, 0, 9_000_000, 1), Stage::Over, "0 never stops");
}

/// The D7 cap's notice names what spends under it now, the dream's
/// guidance; its id, row, META key and settings key are the same.
#[test]
fn the_d7_notice_is_named_for_the_dreams_guidance() {
    let s = SweepId::Consolidation.sweep();
    assert_eq!(
        (s.name, s.row, s.key),
        ("dream guidance", "D7", "[memory] synth_limit_usd_per_day")
    );
    assert_eq!(super::mark_key(SweepId::Consolidation), "sweep.notice.d7");
    let said = super::words(s, Stage::Stopped, 1_000, 1_000, 10, "");
    assert!(
        said.contains("Theseus has stopped tidying what it remembers for today"),
        "{said}"
    );
    assert!(!said.contains("consolidation"), "{said}");
}

/// Every sweep of the owner's five is listed once, and every one has a site
/// that asks for the notice: the stop of a sweep is never silent. The count
/// of sweeps walked is asserted, so an empty list cannot pass.
#[test]
fn every_sweep_that_can_stop_for_the_day_says_so_first() {
    assert_eq!(SWEEPS.len(), 5, "D7, D8, D9, D10 and D16");
    let mut rows: Vec<&str> = SWEEPS.iter().map(|s| s.row).collect();
    rows.sort();
    rows.dedup();
    assert_eq!(rows.len(), 5, "each sweep has its own row");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    let mut dirs = vec![src];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let name = p.to_string_lossy();
                if !name.contains("sweep_notice") {
                    files.push(std::fs::read_to_string(&p).unwrap());
                }
            }
        }
    }
    assert!(
        files.len() > 100,
        "the walk read the source: {}",
        files.len()
    );
    for s in SWEEPS {
        let site = format!("SweepId::{:?}", s.id);
        let calls = files
            .iter()
            .map(|f| f.matches(&site).count())
            .sum::<usize>();
        assert!(
            calls >= 1,
            "{} ({}) can stop for the day with no notice: no site names {site}",
            s.name,
            s.row
        );
    }
}

fn rows(r: &crate::tests_judge::Rig, stage: &str) -> usize {
    kinds(&r.core.store, "sweep.stopping")
        .iter()
        .filter(|x| x.data["stage"] == stage)
        .count()
}

/// Near says it is going to stop, once; stopped says it has, once; each at
/// most once a day however many calls ask, and quiet writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sweep_says_it_is_going_to_stop_once_and_that_it_stopped_once() {
    let jev = FakeJev::start().unwrap();
    let r = rig_with(vec![], Some(&jev), |c| {
        c.kernel.spend_limit_hard_multiple = 1
    });
    let run = &r.core.runner;
    run.sweep_heads_up(SweepId::Card, 1_000_000, 100_000, 10_000);
    assert_eq!(kinds(&r.core.store, "sweep.stopping").len(), 0, "quiet");
    for _ in 0..3 {
        run.sweep_heads_up(SweepId::Card, 1_000_000, 800_000, 10_000);
    }
    assert_eq!((rows(&r, "near"), rows(&r, "stopped")), (1, 0));
    for _ in 0..3 {
        run.sweep_heads_up(SweepId::Card, 1_000_000, 995_000, 10_000);
    }
    assert_eq!((rows(&r, "near"), rows(&r, "stopped")), (1, 1));
    // Another sweep keeps its own mark.
    run.sweep_heads_up(SweepId::Ontology, 1_000_000, 995_000, 10_000);
    assert_eq!(rows(&r, "stopped"), 2);
}

/// One stop is told once, by whichever of the two could be written (issue 163): the sweep's own notice silences its rule's, and a
/// sweep's notice that could not be written silences nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_is_told_once_by_the_sweep_or_else_by_its_rule() {
    for fails in [false, true] {
        let jev = FakeJev::start().unwrap();
        let r = rig_with(vec![], Some(&jev), |c| {
            c.kernel.spend_limit_hard_multiple = 1
        });
        crate::tests_day_ceiling::bind_dm(&r.core);
        let told = || {
            let posts = r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
            let texts = posts
                .iter()
                .map(|a| crate::outbox::body_of(a)["text"].to_string());
            texts.filter(|t| t.contains("rule D16")).count()
        };
        if fails {
            r.core.store.fail_plain_frame(|_| true);
        }
        let stop = || {
            r.core
                .runner
                .sweep_heads_up(SweepId::Card, 1_000_000, 995_000, 10_000)
        };
        stop();
        assert_eq!(told(), usize::from(!fails), "the sweep's own");
        // He may have asked for it himself: an alert, as its rule's own would be, and no word that nothing of his was touched.
        for a in r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET) {
            let text = crate::outbox::body_of(&a)["text"].to_string();
            assert!(
                text.contains("⚠️ Alert · Theseus has stopped updating what it knows of you"),
                "{text}"
            );
            assert!(
                text.contains("If you asked for it just now, ask again then."),
                "{text}"
            );
        }
        r.core.outbox.notify_rule(
            None,
            crate::rule_notice::Notice {
                rule: crate::rule_notice::Rule::D16,
                limit_usd: 1.0,
                spent_usd: 0.995,
                scope: &crate::rule_notice::today(),
                ..crate::rule_notice::Notice::default()
            },
        );
        assert_eq!(told(), 1, "fails: {fails}");
        stop();
        assert_eq!(told(), 1, "and no second time, fails: {fails}");
    }
}

/// The owner's posts of the card sweep, oldest first.
fn posts(r: &crate::tests_judge::Rig) -> Vec<String> {
    let mut open = r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    open.sort_by_key(|a| (a.planned_at_ms, a.correlation_id.clone()));
    open.iter()
        .map(|a| {
            crate::outbox::body_of(a)["text"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .filter(|t| t.contains("[card] day_usd"))
        .collect()
}

/// A rig at `times` the line, the owner's DM bound.
fn at_multiple(times: u64) -> (FakeJev, crate::tests_judge::Rig) {
    let jev = FakeJev::start().unwrap();
    let r = rig_with(vec![], Some(&jev), |c| {
        c.kernel.spend_limit_hard_multiple = times
    });
    crate::tests_day_ceiling::bind_dm(&r.core);
    (jev, r)
}

const LINE: u64 = 1_000_000;

/// What says the line's `n`th multiple.
fn says(text: &str, n: u64) -> bool {
    match n {
        1 => text.contains("its $1.00 line") && !text.contains("times its $1.00 line"),
        n => text.contains(&format!("{n} times its $1.00 line")),
    }
}

/// Each multiple of the line is posted as it is reached, up to the stop itself
/// and through the 80% warning, whatever the multiple is set to; then the stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_multiple_is_delivered_up_to_the_stop() {
    let _clock = crate::test_support::pin_mid_period();
    for times in [10, 5, 1] {
        let (_jev, r) = at_multiple(times);
        let tell = |spent| {
            r.core
                .runner
                .sweep_heads_up(SweepId::Card, LINE, spent, 10_000)
        };
        for n in 1..=times {
            for _ in 0..2 {
                tell(n * LINE - 10_000);
            }
            let told = posts(&r);
            let of = told.iter().filter(|t| says(t, n)).count();
            assert_eq!(of, 1, "{n} of {times}: {told:#?}");
        }
        assert_eq!(rows(&r, "stopped"), 0);
        for _ in 0..2 {
            tell(times * LINE);
        }
        assert_eq!(rows(&r, "stopped"), 1, "{times}");
        let last = posts(&r).pop().unwrap();
        assert!(last.contains("has stopped updating"), "{last}");
        assert!(last.contains(&format!("${times}.00")), "{last}");
    }
}

/// At one times the line the 80% warning does not stand for the line.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_one_times_the_line_is_told_after_the_warning() {
    let _clock = crate::test_support::pin_mid_period();
    let (_jev, r) = at_multiple(1);
    let tell = |spent| {
        r.core
            .runner
            .sweep_heads_up(SweepId::Card, LINE, spent, 10_000)
    };
    tell(800_000);
    assert_eq!(rows(&r, "near"), 1);
    tell(LINE - 10_000);
    assert_eq!((rows(&r, "near"), rows(&r, "over")), (1, 1));
}

/// A mark the build before this one wrote today counted 1 for near and 2 for
/// stopped, both of the line itself. After the upgrade its stop is no word of
/// this build's multiples; where the line is still the stop, it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_builds_mark_silences_only_what_it_said() {
    let _clock = crate::test_support::pin_mid_period();
    let today = crate::judge::spend::local_day(theseus_protocol::now_unix_ms());
    let seeded = |times, stage: u8| {
        let (jev, r) = at_multiple(times);
        let old = serde_json::json!({"day": today, "stage": stage, "posted": true});
        r.core
            .store
            .put_meta(&super::mark_key(SweepId::Card), &old)
            .unwrap();
        (jev, r)
    };
    let tell = |r: &crate::tests_judge::Rig, spent| {
        r.core
            .runner
            .sweep_heads_up(SweepId::Card, LINE, spent, 10_000);
        posts(r).len()
    };
    let (_jev, r) = seeded(10, 2);
    assert_eq!(tell(&r, LINE), 1, "past the line, and going on");
    assert_eq!(tell(&r, 8 * LINE), 2, "and near the new stop");
    let (_jev, r) = seeded(1, 1);
    assert_eq!(tell(&r, 850_000), 0, "near was said");
    assert_eq!(tell(&r, LINE), 1, "stopped was not");
    let (_jev, r) = seeded(1, 2);
    assert_eq!(tell(&r, LINE), 0, "stopped was said");
}

/// A step too dear for what is left is refused, and smaller ones go on: the
/// multiples they pass are told, the stop once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_refused_step_a_later_multiple_is_still_told() {
    let _clock = crate::test_support::pin_mid_period();
    let (_jev, r) = at_multiple(5);
    let tell = |spent, need| {
        r.core
            .runner
            .sweep_heads_up(SweepId::Card, LINE, spent, need)
    };
    assert_eq!(tell(LINE, 10_000), Stage::Over);
    assert_eq!(tell(LINE, 5 * LINE), Stage::Stopped);
    for _ in 0..2 {
        assert_eq!(tell(2 * LINE, 10_000), Stage::Over);
        assert_eq!(tell(4 * LINE, 10_000), Stage::Near);
        assert_eq!(tell(4 * LINE, 5 * LINE), Stage::Stopped);
    }
    let told = posts(&r);
    for n in [1, 2, 4] {
        assert_eq!(told.iter().filter(|t| says(t, n)).count(), 1, "{told:#?}");
    }
    let stops = told.iter().filter(|t| t.contains("has stopped updating"));
    assert_eq!(stops.count(), 1, "{told:#?}");
}

/// Callers at once: each multiple is told once at most, and the mark is left at
/// the highest.
#[test]
fn callers_at_once_repeat_nothing_and_never_lower_the_mark() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _rt = rt.enter();
    let _clock = crate::test_support::pin_mid_period();
    for _ in 0..8 {
        let (_jev, r) = at_multiple(10);
        let start = std::sync::Barrier::new(12);
        std::thread::scope(|s| {
            for i in 0..12u64 {
                let (start, run) = (&start, &r.core.runner);
                s.spawn(move || {
                    start.wait();
                    run.sweep_heads_up(SweepId::Card, LINE, (1 + i % 4) * LINE, 10_000);
                });
            }
        });
        let told = posts(&r);
        for n in 1..=4 {
            let of = told.iter().filter(|t| says(t, n)).count();
            assert!(of <= 1, "{n} told {of} times: {told:#?}");
        }
        let mark: serde_json::Value = (r.core.store)
            .get_meta(&super::mark_key(SweepId::Card))
            .unwrap()
            .unwrap();
        assert_eq!(mark["multiple"], 4, "{mark}");
    }
}

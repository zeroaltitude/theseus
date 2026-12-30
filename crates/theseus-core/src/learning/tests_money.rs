//! The learning writer's day account (`money.rs`): two runs at once stay under
//! one stop, a writer that was paid is counted whatever its candidate's check
//! comes to, a call whose process ended counts at its worst case, and what an
//! older build's rows spent today is carried over once. Names are invented.

use std::sync::Arc;

use serde_json::Value;
use theseus_judge::fake::FakeJev;
use theseus_judge::price::{micros_to_usd, usd_to_micros};
use theseus_protocol::judge_runs::{JudgeLearnParams, JudgeProposal};
use theseus_protocol::LedgerKind;
use theseus_store::NewRecord;

use crate::provider::{FakeProvider, ProviderError, RequestGate, Scripted};
use crate::rpc::{Core, Parts};
use crate::store::Store;
use crate::tests_learn_loop::{fake, learn, seed, split_now, writer_reply};

/// The account's META key.
const DAY: &str = "learn.writer.day";

/// A daemon's core on `store`, as `tests_learn_loop::rig` configures one.
fn core_on(
    store: &Store,
    jev: &FakeJev,
    fake: FakeProvider,
    tweak: impl FnOnce(&mut crate::Config),
) -> (Arc<Core>, Arc<FakeProvider>) {
    let mut cfg = crate::tests_judge::judge_config(store.dir(), Some(jev));
    for p in crate::judge::WIRED {
        if *p != "loop.v3" {
            cfg.judge
                .packs
                .insert((*p).into(), crate::tests_judge::off());
        }
    }
    cfg.judge.total_secs = 30;
    cfg.judge.learn.min_holdout = 2;
    tweak(&mut cfg);
    cfg.validate().unwrap();
    let fake = Arc::new(fake);
    let mut p = Parts::for_tests(cfg, fake.clone(), store.clone());
    p.secrets = crate::tests_judge::board();
    let core = Core::build(p).unwrap();
    crate::tests_judge::warm(&core);
    (core, fake)
}

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    (dir, store)
}

/// The writer's reply, billed at all the output it may have: near its worst case.
fn dear(then: Scripted) -> Scripted {
    Scripted::Billed {
        usage: theseus_protocol::Usage {
            input_tokens: 500,
            output_tokens: super::propose::WRITER_MAX_TOKENS.into(),
            ..Default::default()
        },
        then: Box::new(then),
    }
}

/// One writer call's worst case, in dollars: what a failed one is booked at.
async fn worst(jev: &FakeJev) -> f64 {
    let (_dir, s) = store();
    let lost = ProviderError::Network {
        message: "the line dropped".into(),
    };
    let (c, _) = core_on(
        &s,
        jev,
        FakeProvider::scripted(vec![Scripted::Fail(lost)]),
        |_| {},
    );
    let split = split_now();
    seed(&c, 10, 0, split);
    let p = learn(&c, split).await;
    assert!(p.writer_usd > 0.0, "{p:?}");
    p.writer_usd
}

/// A proposal an older build wrote today, whose writer cost `usd`.
fn older_row(c: &Core, id: &str, usd: f64) {
    let p = JudgeProposal {
        id: id.into(),
        root: "loop.v3".into(),
        writer_usd: usd,
        ..JudgeProposal::default()
    };
    let row = crate::ledger::LedgerRow::new(
        LedgerKind::JudgeProposal,
        None,
        None,
        serde_json::to_value(&p).unwrap(),
    );
    let mut r = NewRecord::json(theseus_store::kinds::LEDGER, None, &row).unwrap();
    r.key = Some(id.into());
    let scope = crate::judge::lineage::scope("loop.v3");
    c.store.append(&[r.scoped(&scope)]).unwrap();
}

/// Today has spent all but `left` dollars of the writer's stop.
fn leave(c: &Core, left: f64) {
    let line = c.cfg.judge.learn.writer_limit_usd_per_day;
    older_row(c, "prp_older", c.runner.day_stop_usd(line) - left);
}

/// What the account counts, in micros: a held call at its worst case.
fn used(s: &Store) -> u64 {
    let v = (s.get_meta::<Value>(DAY).unwrap()).expect("the writer's day is an account");
    let calls = v["calls"].as_object().unwrap().values();
    v["before"].as_u64().unwrap() + calls.map(|c| c.as_u64().unwrap()).sum::<u64>()
}

fn run(split: u64) -> JudgeLearnParams {
    JudgeLearnParams {
        pack: "loop.v3".into(),
        split: Some(split.to_string()),
    }
}

/// An owner's run and another at once, with room for one call's worst case:
/// one writer is asked, and the other run is told why not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_runs_at_once_cannot_pass_the_stop_together() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = fake(false);
    let room = worst(&jev).await * 1.5;
    let (_dir, s) = store();
    let gate = RequestGate::at(0);
    let mut provider = FakeProvider::scripted(vec![dear(writer_reply()); 2]);
    provider.gate = Some(gate.clone());
    let (c, asked) = core_on(&s, &jev, provider, |_| {});
    let split = split_now();
    seed(&c, 10, 0, split);
    leave(&c, room);
    let (first, second) = tokio::join!(learn(&c, split), async {
        gate.reached().await;
        let second = learn(&c, split).await;
        gate.open();
        second
    });
    assert!(first.writer_usd > 0.0, "{first:?}");
    let paid = first.writer_usd + second.writer_usd;
    assert!(paid <= room, "${paid} paid of ${room} left");
    assert_eq!(second.decision, "skipped", "{second:?}");
    assert!(second.why.contains("writer_limit_usd_per_day"));
    assert_eq!(asked.requests().len(), 1);
}

/// The replay that checks a paid candidate is refused, and the run ends in
/// that error: what the writer cost is counted all the same, so the next run
/// cannot spend it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paid_writer_whose_replay_is_refused_is_counted() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = fake(false);
    let room = worst(&jev).await * 1.5;
    let (_dir, s) = store();
    let provider = FakeProvider::scripted(vec![dear(writer_reply()); 3]);
    let (c, asked) = core_on(&s, &jev, provider, |c| c.judge.replay_limit_usd = 0.000_001);
    let split = split_now();
    seed(&c, 10, 0, split);
    leave(&c, room);
    let e = c.judge_learn(run(split), "cli").await.unwrap_err();
    assert!(e.to_string().contains("replay_limit_usd"), "{e:#}");
    assert_eq!(asked.requests().len(), 1);
    // Its row says what it cost too, and is not counted a second time.
    let rows = crate::tests_replay::rows(&c, "judge.learn:loop", LedgerKind::JudgeProposal);
    let paid = rows[1].data["writer_usd"].as_f64().unwrap();
    assert!(paid > 0.0 && rows[1].data["version"].is_null(), "{rows:?}");
    let older = rows[0].data["writer_usd"].as_f64().unwrap();
    assert_eq!(used(&s), usd_to_micros(older) + usd_to_micros(paid));
    let again = learn(&c, split).await;
    assert_eq!(again.decision, "skipped", "{again:?}");
    assert_eq!(asked.requests().len(), 1, "no second writer is paid");
}

/// The process ends while the writer is asked: the next one counts that call
/// at its worst case, for it may have been billed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_was_out_at_a_restart_counts_at_its_worst_case() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = fake(false);
    let need = worst(&jev).await;
    let (_dir, s) = store();
    let gate = RequestGate::at(0);
    let mut provider = FakeProvider::scripted(vec![writer_reply()]);
    provider.gate = Some(gate.clone());
    let (c, _) = core_on(&s, &jev, provider, |_| {});
    let split = split_now();
    seed(&c, 10, 0, split);
    leave(&c, need * 1.5);
    let left = usd_to_micros(
        c.runner
            .day_stop_usd(c.cfg.judge.learn.writer_limit_usd_per_day),
    );
    let (_, ()) = tokio::join!(c.judge_learn(run(split), "cli"), async {
        gate.reached().await;
        // The daemon that starts next has the store as the call left it.
        let (next, asked) = core_on(
            &s,
            &jev,
            FakeProvider::scripted(vec![writer_reply()]),
            |_| {},
        );
        let p = learn(&next, split).await;
        assert_eq!(p.decision, "skipped", "{p:?}");
        assert!(asked.requests().is_empty(), "no second writer is paid");
        let held = left.saturating_sub(used(&s));
        assert!(held < usd_to_micros(need * 0.51), "{held} left");
        gate.open();
    });
}

/// What today's older rows spent is in the account from its first use, and once:
/// neither they nor this build's own rows are added again, by a later run or by the next day.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn older_rows_are_carried_over_once() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = fake(false);
    let (_dir, s) = store();
    let lost = ProviderError::Network {
        message: "the line dropped".into(),
    };
    let provider = FakeProvider::scripted(vec![Scripted::Fail(lost); 2]);
    let (c, _) = core_on(&s, &jev, provider, |_| {});
    let split = split_now();
    seed(&c, 10, 0, split);
    older_row(&c, "prp_older", 0.5);
    older_row(&c, "prp_older_too", 0.25);
    let mut paid = 750_000;
    for _ in 0..2 {
        let p = learn(&c, split).await;
        assert_eq!(p.decision, "skipped", "{p:?}");
        assert!(p.writer_usd > 0.0);
        paid += usd_to_micros(p.writer_usd);
        assert_eq!(used(&s), paid, "${}", micros_to_usd(paid));
    }
}

/// A call that is out over midnight is the day's it began. The next day starts
/// without it, though its row is written on that day, and counts its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_over_midnight_is_the_day_it_began() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = fake(false);
    let (_dir, s) = store();
    let gate = RequestGate::at(0);
    let lost = || {
        Scripted::Fail(ProviderError::Network {
            message: "the line dropped".into(),
        })
    };
    let mut provider = FakeProvider::scripted(vec![lost(), lost()]);
    provider.gate = Some(gate.clone());
    let (c, _) = core_on(&s, &jev, provider, |_| {});
    let split = split_now();
    seed(&c, 10, 0, split);
    let (first, ()) = tokio::join!(learn(&c, split), async {
        gate.reached().await;
        let tomorrow = theseus_protocol::now_unix_ms() + 24 * 3_600_000;
        theseus_protocol::time::move_clock_to(tomorrow);
        gate.open();
    });
    assert!(first.writer_usd > 0.0, "{first:?}");
    let next = learn(&c, split).await;
    assert!(next.writer_usd > 0.0, "{next:?}");
    assert_eq!(used(&s), usd_to_micros(next.writer_usd));
}

/// What the daemon on `c` counts of today, and what one that starts now on its store would.
fn live_and_after_a_restart(s: &Store, jev: &FakeJev, c: &Core) -> (u64, u64) {
    let day = c.kernel.day_ceiling();
    let live = day.today(day.now()).spent;
    let (next, _) = core_on(s, jev, FakeProvider::scripted(vec![]), |_| {});
    (live, next.runner.seed_day_ceiling().seed.spent)
}

/// Whether a frame holds a ledger row of `kind`.
fn holds(kind: &'static str) -> impl Fn(&[NewRecord]) -> bool + Send + 'static {
    move |f| {
        f.iter().any(|r| {
            r.kind == theseus_store::kinds::LEDGER
                && serde_json::from_slice::<Value>(&r.payload).is_ok_and(|v| v["kind"] == kind)
        })
    }
}

/// The day's total outlives a restart, whichever row of a paid run was not written: the rewrite's, its replay's, or
/// neither, and then nothing is counted twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_days_total_is_the_same_after_a_restart_whatever_row_was_not_written() {
    let _clock = crate::test_support::pin_mid_period();
    for lost in [None, Some("judge.proposal"), Some("judge.replay")] {
        let jev = fake(false);
        let (_dir, s) = store();
        let (c, _) = core_on(
            &s,
            &jev,
            FakeProvider::scripted(vec![dear(writer_reply())]),
            |_| {},
        );
        let split = split_now();
        seed(&c, 10, 0, split);
        if let Some(kind) = lost {
            s.fail_plain_frame(holds(kind));
        }
        let ran = c.judge_learn(run(split), "cli").await;
        assert_eq!(ran.is_err(), lost.is_some(), "{lost:?}: {ran:?}");
        assert!(!jev.seen().is_empty(), "the replay was made");
        let (live, after) = live_and_after_a_restart(&s, &jev, &c);
        assert!(live > 0);
        assert_eq!(after, live, "{lost:?}");
    }
}

/// A process that ends while the writer is asked: the next one's day has that call at its worst case. Once it came
/// back and its row says the cost, that is what a start reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_was_out_at_a_restart_is_in_the_days_total() {
    let _clock = crate::test_support::pin_mid_period();
    let jev = fake(false);
    let need = usd_to_micros(worst(&jev).await);
    let (_dir, s) = store();
    let gate = RequestGate::at(0);
    let mut provider = FakeProvider::scripted(vec![writer_reply()]);
    provider.gate = Some(gate.clone());
    let (c, _) = core_on(&s, &jev, provider, |_| {});
    let split = split_now();
    seed(&c, 10, 0, split);
    let (p, ()) = tokio::join!(learn(&c, split), async {
        gate.reached().await;
        let (live, after) = live_and_after_a_restart(&s, &jev, &c);
        assert_eq!(live, 0, "held, not spent yet");
        assert!(after.abs_diff(need) <= 1, "{after} of {need}");
        gate.open();
    });
    assert!(usd_to_micros(p.writer_usd) < need, "{p:?}");
    let (live, after) = live_and_after_a_restart(&s, &jev, &c);
    assert_eq!(after, live);
}

/// A run over midnight: the new day is charged what was paid on it and not what was paid before, by the live counter
/// and by a start's read, whether the run's row was written or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_over_midnight_charges_each_day_its_own() {
    use crate::tests_audit::{audit, audit_answer, five};
    for lost in [false, true] {
        let _clock = crate::test_support::pin_mid_period();
        let jev = FakeJev::start().unwrap();
        let (_dir, s) = store();
        let gate = RequestGate::at(1);
        let mut provider = FakeProvider::scripted(vec![audit_answer(), audit_answer()]);
        provider.gate = Some(gate.clone());
        let (c, _) = core_on(&s, &jev, provider, |_| {});
        five(&c);
        if lost {
            s.fail_plain_frame(holds("judge.audit"));
        }
        let day = c.kernel.day_ceiling().clone();
        let (ran, before) = tokio::join!(c.judge_audit(audit(&c, 2), "cli"), async {
            gate.reached().await;
            let before = day.today(day.now()).spent;
            let tomorrow = theseus_protocol::now_unix_ms() + 24 * 3_600_000;
            theseus_protocol::time::move_clock_to(tomorrow);
            gate.open();
            before
        });
        assert_eq!(ran.is_err(), lost, "{ran:?}");
        assert!(before > 0, "the first call was paid the day before");
        let (live, after) = live_and_after_a_restart(&s, &jev, &c);
        assert!(live > 0);
        assert_eq!(
            after, live,
            "row lost: {lost}; {before} was the day before's"
        );
    }
}

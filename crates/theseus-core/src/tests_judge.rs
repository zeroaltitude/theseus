//! The judge's wire-in (M5 23a; design §3, "23a"): `loop.v3` at a
//! turn's end, against the fake Jev. Every judgment is recorded (keyed,
//! scoped, its state in a blob), priced from the judge's own budget, and
//! nothing a turn sends or returns changes with it: not when Jev is down,
//! slow, rate-limited, or malformed.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_judge::fake::{FakeJev, FakeMode, Scripted as Jev};
use theseus_store::Record;

use crate::config::PackMode;
use crate::judge::LoopEnd;
use crate::ledger::LedgerRow;
use crate::provider::{FakeProvider, Scripted};
use crate::rpc::{Core, Parts};
use crate::secrets::{Secret, SecretBoard};
use crate::session::SessionRecord;
use crate::store::Store;
pub(crate) use crate::test_support::turn_in as turn;
use crate::Config;

pub(crate) struct Rig {
    pub(crate) core: Arc<Core>,
    pub(crate) fake: Arc<FakeProvider>,
    _dir: tempfile::TempDir,
}

/// A board with the Jev key ready, as it is once the secrets settle.
pub(crate) fn board() -> Arc<SecretBoard> {
    let b = SecretBoard::new(["jev_api_key".to_string()], Instant::now());
    b.publish(
        BTreeMap::from([(
            "jev_api_key".to_string(),
            Ok(Secret::new("jev-test-key-0123456789".into())),
        )]),
        "test",
    );
    b
}

/// A pack's line that turns it off.
pub(crate) fn off() -> crate::config::JudgePackConfig {
    crate::config::JudgePackConfig {
        mode: Some(PackMode::Off),
        notices: None,
    }
}

/// The config these tests run: with a Jev, the judge on, and `loop.v3`
/// judging alone (the inbound point's packs off: `tests_inbound` judges
/// them).
pub(crate) fn config(state: &Path, jev: Option<&FakeJev>) -> Config {
    let mut cfg = judge_config(state, jev);
    for p in crate::judge::inbound::PACKS {
        cfg.judge.packs.insert(p.into(), off());
    }
    cfg
}

/// The config with every wired pack as the build gives it.
///
/// `judge.total_secs` is 10 here, below `until_judged`'s 20 s guard and well
/// inside nextest's 120 s kill. It was 1 s, which is less than the build's 5 s:
/// a rig that inherited it lost its verdict to a loaded host, the call was
/// abandoned and booked as a timeout, and the test failed about a missing
/// verdict (theseus-2yh04, theseus-4vsrz). Measured at the flip: 85 files
/// reference `tests_judge::`; the whole `theseus-core --lib` suite (5149 tests)
/// passed before and after, and no test needed a pin of its own. A test that
/// stages a slow judge on purpose sets its own short budget in its rig closure.
pub(crate) fn judge_config(state: &Path, jev: Option<&FakeJev>) -> Config {
    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.roots = vec![];
    if let Some(j) = jev {
        // These tests count Jev's calls: recall (on by default) brings its
        // own rerank and memory-pass judgments (theseus-is8t).
        cfg.memory.mode = crate::config::MemoryMode::Off;
        cfg.judge.enabled = true;
        cfg.judge.api_base = j.base();
        cfg.judge.connect_secs = 1;
        cfg.judge.total_secs = 10;
    }
    // loop.v3 is asked at a turn's stop, as the build wires it: the judge's
    // own machinery (the sink, the budget, the ladder) is tested on it here.
    // What its answer does is `tests_stop_nudge`'s (theseus-fh0u).
    // onto.v1 (theseus-xzxqv) rides the inbound batch and writes the
    // ontology: these tests count the batch's questions and frames, so it is
    // off here and `tests_onto` turns it on.
    cfg.ontology.judge = false;
    // content.v3 (theseus-9ymz0) judges every item that enters a session, so a
    // rig that counts Jev's calls would count its too: it is off here, and
    // `judge::tests_content` turns it on.
    cfg.judge
        .packs
        .insert(crate::judge::content::PACK.into(), off());
    cfg
}

pub(crate) fn rig_with(
    script: Vec<Scripted>,
    jev: Option<&FakeJev>,
    tweak: impl FnOnce(&mut Config),
) -> Rig {
    rig_on(script, jev, |c| {
        for p in crate::judge::inbound::PACKS {
            c.judge.packs.insert(p.into(), off());
        }
        tweak(c);
    })
}

/// A core with every wired pack as the build gives it, then `tweak`.
pub(crate) fn rig_on(
    script: Vec<Scripted>,
    jev: Option<&FakeJev>,
    tweak: impl FnOnce(&mut Config),
) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = judge_config(dir.path(), jev);
    tweak(&mut cfg);
    cfg.validate().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script));
    let mut p = Parts::for_tests(cfg, fake.clone(), store);
    p.secrets = board();
    let core = Core::build(p).unwrap();
    warm(&core);
    Rig {
        core,
        fake,
        _dir: dir,
    }
}

/// The daemon's warm read after serving (`Core::warm_ladder`), done at once
/// on the caller's thread: the ladder and the learned versions read, and the
/// adoptions written. No point reads them (theseus-289c), so a rig whose
/// turns are judged reads them as a daemon does before its first turn.
pub(crate) fn warm(core: &Core) {
    if core.runner.judge.config().enabled {
        core.runner.judge.read_ladder();
        core.runner.judge.ladder().adopt();
    }
}

pub(crate) fn texts(n: usize) -> Vec<Scripted> {
    (0..n)
        .map(|i| Scripted::text(&format!("Done: answer {i}.")))
        .collect()
}

/// The `judge:loop` scope's rows, decoded.
pub(crate) fn judged(store: &Store) -> Vec<(Record, LedgerRow)> {
    store
        .scope_after("judge:loop", 0)
        .unwrap()
        .into_iter()
        .map(|r| {
            let row: LedgerRow = r.decode().unwrap();
            (r, row)
        })
        .collect()
}

/// Wait (on the runtime's timer) until `n` judgments are recorded.
pub(crate) async fn until_judged(store: &Store, n: usize) -> Vec<(Record, LedgerRow)> {
    let t0 = Instant::now();
    loop {
        let rows = judged(store);
        if rows.len() >= n {
            return rows;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "{} of {n} judgments recorded",
            rows.len()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub(crate) fn kinds(store: &Store, kind: &str) -> Vec<LedgerRow> {
    store
        .ledger_tail::<LedgerRow>(10_000)
        .unwrap()
        .into_iter()
        .map(|(_, r)| r)
        .filter(|r| r.kind == kind)
        .collect()
}

/// The nodes the content pack has asked about and judged, in the order its
/// `content.judged` rows were written: what a test holds an item's being
/// asked about against (theseus-gyjyo.7; there is no mark to read).
pub(crate) fn judged_nodes(store: &Store) -> Vec<String> {
    kinds(store, "content.judged")
        .into_iter()
        .filter_map(|r| r.data["node"].as_str().map(str::to_string))
        .collect()
}

/// A turn the baseline ends with no tool calls is judged once by `loop.v3`
/// its row is keyed by the judgment's id and scoped
/// `judge:loop`, its state is in a blob written before it, and its cost is
/// the judge's, not the session's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_ends_with_no_tool_calls_is_judged_once() {
    let jev = FakeJev::start().unwrap();
    jev.script(
        "work_state",
        Jev::Choice {
            option: "complete".into(),
            confidence: 0.95,
        },
    );
    let r = rig_with(texts(1), Some(&jev), |_| {});
    let res = turn(&r.core, None, "Say done.").await;
    assert_eq!(res.stop_reason, "no_tool_calls");
    let rows = until_judged(&r.core.store, 1).await;
    assert_eq!(rows.len(), 1, "one judgment");
    let (rec, row) = &rows[0];
    let d = &row.data;
    assert_eq!(rec.key.as_deref(), d["id"].as_str(), "keyed by its id");
    assert_eq!(row.kind, "judge.call");
    assert_eq!(row.session_id.as_deref(), Some(res.session_id.as_str()));
    assert_eq!(row.turn_id.as_deref(), Some(res.turn_id.as_str()));
    assert_eq!(
        (d["pack"].as_str(), d["version"].as_u64()),
        (Some("loop.v3"), Some(3))
    );
    assert_eq!(
        (d["mode"].as_str(), d["budget"].as_str()),
        (Some("live"), Some("judge"))
    );
    assert_eq!(d["outcome"]["outcome"], "answered", "{d}");
    let work = d["answers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["question"] == "work_state")
        .unwrap();
    assert_eq!(work["answer"]["choice"], "complete");
    assert_eq!(work["band"]["band"], "act");
    let digest = d["state"]["sha256"].as_str().unwrap();
    assert_eq!(d["context"]["blob"].as_str(), Some(digest));
    let state = std::fs::read_to_string(r.core.store.blobs().path(digest)).unwrap();
    let state: Value = serde_json::from_str(&state).unwrap();
    assert_eq!(state["ask"], "Say done.");
    assert_eq!(state["final_text"], "Done: answer 0.");
    // Jev saw that state, with the key as a bearer (never recorded).
    let seen = jev.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].bearer_len, Some("jev-test-key-0123456789".len()));
    assert!(!serde_json::to_string(&row.data)
        .unwrap()
        .contains("jev-test-key"));
    // Priced, from the judge's budget: the session's cost is its turn's.
    let cost = d["cost_micros"].as_u64().unwrap();
    assert!(cost > 0);
    let session: SessionRecord = r.core.store.get_session(&res.session_id).unwrap().unwrap();
    assert_eq!(Some(session.cost_usd), res.cost_usd);
    let h = r.core.health().judge.unwrap();
    assert!(h.enabled);
    assert_eq!(
        h.packs,
        [
            "loop.v3: live",
            "security.v6: live (owner: decision of 2026-12-12 08:46 (issue 105): concealed reworded and told only at a higher bar, and only with risky at its confirm line, after every concealed notice of the 30 days before was labelled wrong; a new compiled version goes live on landing (docs/development.md))",
            "classify.v6: off",
            "split.v1: off",
            "route.v24: off (by the config; on the ladder: live (owner: decision of 2026-12-21 20:30 (issue 149): the selection rules name the frontier models, sonnet and opus on Sonnet 5.6 and Opus 5.6, and an astra option on GPT-6.3 Astra, usually not chosen (20:44); route.v23's words are otherwise kept; measured before landing on the route and mark cases, five runs of each pack: 57 to 59 of 79 right against 59 to 60, the musts the same, astra never picked; a new compiled version goes live on landing (docs/development.md)))",
        "effort.v3: live",
        "work.v1: live",
        "focus.v1: live",
        "directive.v3: off (by the config; on the ladder: live (owner: decision of 2026-12-11 (issue 101): a question is never a standing record, and a record is kept only at 0.75 and up, asked below; a new compiled version goes live on landing (docs/development.md)))",
        "onto.v2: off",
        "same_thing.v1: live",
        "two_things.v1: live",
        "same_kind.v1: live",
        "name_it.v1: live",
            "rerank.v1: live (owner: decision of 2026-10-04)",
            "families.v1: live",
            // Which tools a message needs (issue 137).
            "tools.v1: live",
            "heard.v1: live",
            "people.v2: live",
            "people_seen.v1: live",
            "content.v5: off",
            "delay.v1: live",
            // Live from theseus-p5kln: `[judge] reversibility` is on by
            // default, the owner's own word of 2026-11-12.
            "undo.v4: live",
            // DEFCON's judge (issue 87): it notifies only, under the floor.
            "defcon.v1: live",
            // What a program call does beyond this machine (issue 98): a steering line and the owner's groups.
            "call_kind.v1: live",
            "allow_said.v1: live",
            "task_words.v1: live",
            "stuck.v1: live",
            "filing.v1: live",
            "same_fault.v1: live",
            "same_report.v1: live",
            "private.v1: live",
            "todo.v1: off",
            "help.v1: live",
            "keep.v1: live",
            "about_owner.v1: live",
        ]
    );
    assert_eq!((h.calls_today, h.failed_today), (1, 0));
    assert_eq!(h.spend_today_usd, theseus_judge::price::micros_to_usd(cost));
    assert_eq!(h.breaker, "closed");
}

/// With the judge on, a plain turn still writes 5 frames: the judgment's
/// rows ride in the sink's own frame, after the turn, never in the turn's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_judged_turn_keeps_its_frame_budget() {
    let jev = FakeJev::start().unwrap();
    let r = rig_with(texts(2), Some(&jev), |_| {});
    let first = turn(&r.core, None, "warm up").await;
    until_judged(&r.core.store, 1).await;
    // The counter is the store's, so any writer beside the turn moves it: the
    // sink's frame for this turn's judgment, if Jev answered before the
    // test's task woke, would read as the turn's own. Jev holds this turn's
    // answer until the window is closed: its rows land after, by order.
    jev.set_mode(FakeMode::Held);
    let before = r.core.store.stats().unwrap().frames_appended;
    let res = turn(&r.core, Some(&first.session_id), "hi").await;
    let frames = r.core.store.stats().unwrap().frames_appended - before;
    assert_eq!(res.loops, 1);
    assert!(frames <= 4, "a judged plain turn wrote {frames} frames");
    jev.release();
    until_judged(&r.core.store, 2).await;
}

/// What each fake mode leaves: its error class on the judgment, and the
/// turn's request and result as they are with the judge off. The turn waits
/// for no judgment, proved by order (theseus-vbju): Jev slow past a call's
/// `total_secs` of 30 s, the turn returns before its judgment has ended,
/// where one that waited would return with its `timeout` booked. The other modes
/// fail at once, so a turn that waited and one that did not take the same
/// time: a wall bound never told them apart, and they keep only their class
/// and the unchanged turn. About 31 s, the slow call's timeout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_jev_is_recorded_by_its_class_and_changes_no_turn() {
    const TOTAL_SECS: u64 = 30;
    let off = rig_with(texts(1), None, |_| {});
    let base = turn(&off.core, None, "Say done.").await;
    let base_req = serde_json::to_value(&off.fake.requests()[0]).unwrap();
    assert!(off.core.health().judge.is_some_and(|h| !h.enabled));
    for (mode, class) in [
        (FakeMode::Down, "network"),
        (
            FakeMode::Slow(Duration::from_secs(10 * TOTAL_SECS)),
            "timeout",
        ),
        (
            FakeMode::RateLimited {
                retry_after_secs: 7,
            },
            "rate_limited",
        ),
        (FakeMode::Malformed, "malformed"),
    ] {
        let jev = FakeJev::start().unwrap();
        jev.set_mode(mode.clone());
        let r = rig_with(texts(1), Some(&jev), |c| c.judge.total_secs = TOTAL_SECS);
        let t0 = Instant::now();
        let res = turn(&r.core, None, "Say done.").await;
        if matches!(mode, FakeMode::Slow(_)) {
            // A judgment books its call as it ends (`judge_loop`'s settle);
            // its row rides a frame of the sink's own, later.
            let h = r.core.health().judge.unwrap();
            assert_eq!(
                (h.calls_today, h.failed_today),
                (0, 0),
                "{mode:?}: the turn returned after {:?} with its judgment ended",
                t0.elapsed()
            );
        }
        assert_eq!(
            (
                &res.output,
                &res.stop_reason,
                res.loops,
                res.usage.clone(),
                res.cost_usd
            ),
            (
                &base.output,
                &base.stop_reason,
                base.loops,
                base.usage.clone(),
                base.cost_usd
            ),
            "{mode:?}: the turn's result"
        );
        let req = serde_json::to_value(&r.fake.requests()[0]).unwrap();
        assert_eq!(req, base_req, "{mode:?}: the turn's request");
        // `until_judged`'s wait, its guard past the slow call's `total`.
        let rows = loop {
            let rows = judged(&r.core.store);
            if !rows.is_empty() {
                break rows;
            }
            let waited = t0.elapsed();
            assert!(
                waited < Duration::from_secs(TOTAL_SECS + 30),
                "{mode:?}: no judgment recorded in {waited:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        let d = &rows[0].1.data;
        assert_eq!(d["outcome"]["outcome"], "failed", "{mode:?}: {d}");
        assert_eq!(d["outcome"]["class"], class, "{mode:?}: {d}");
        // The call is booked by `judge_loop`'s own task as it ends, so a row can be seen
        // before the books say so: wait for them, as long as the judgment itself got.
        let books = loop {
            let h = r.core.health().judge.unwrap();
            let books = (h.calls_today, h.failed_today);
            if books == (1, 1) || t0.elapsed() >= Duration::from_secs(TOTAL_SECS + 30) {
                break books;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert_eq!(books, (1, 1), "{mode:?}");
    }
}

/// Jev down: five transient failures in a row open the breaker (one
/// `judge.circuit` row), and the judgments after it are skipped at once,
/// with no connection made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_jev_that_is_down_opens_the_breaker_and_later_judgments_skip() {
    let jev = FakeJev::start().unwrap();
    jev.set_mode(FakeMode::Down);
    let r = rig_with(texts(7), Some(&jev), |_| {});
    let sid = turn(&r.core, None, "one").await.session_id;
    until_judged(&r.core.store, 1).await;
    for i in 2..=7 {
        turn(&r.core, Some(&sid), &format!("turn {i}")).await;
        until_judged(&r.core.store, i).await;
    }
    let rows = judged(&r.core.store);
    let outcomes: Vec<String> = rows
        .iter()
        .map(|(_, r)| {
            let o = &r.data["outcome"];
            o["class"]
                .as_str()
                .or(o["reason"].as_str())
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            "network",
            "network",
            "network",
            "network",
            "network",
            "circuit_open",
            "circuit_open"
        ]
    );
    assert_eq!(jev.connections(), 5, "an open breaker sends nothing");
    let circuit = kinds(&r.core.store, "judge.circuit");
    assert_eq!(circuit.len(), 1);
    let t = &circuit[0].data["transition"];
    assert_eq!(
        (t["circuit"].as_str(), t["failures"].as_u64()),
        (Some("opened"), Some(5))
    );
    assert!(r.core.health().judge.unwrap().breaker.starts_with("open"));
}

/// Off makes no call: the judge disabled, or its pack's line off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_off_judge_or_pack_calls_nothing() {
    let jev = FakeJev::start().unwrap();
    let off = rig_with(texts(1), None, |c| c.judge.api_base = jev.base());
    turn(&off.core, None, "Say done.").await;
    let pack_off = rig_with(texts(1), Some(&jev), |c| {
        c.judge.packs.insert("loop.v3".into(), self::off());
    });
    turn(&pack_off.core, None, "Say done.").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(jev.connections(), 0);
    for r in [&off, &pack_off] {
        assert!(judged(&r.core.store).is_empty());
    }
    assert_eq!(
        pack_off.core.health().judge.unwrap().packs,
        [
            "loop.v3: off",
            "security.v6: live (owner: decision of 2026-12-12 08:46 (issue 105): concealed reworded and told only at a higher bar, and only with risky at its confirm line, after every concealed notice of the 30 days before was labelled wrong; a new compiled version goes live on landing (docs/development.md))",
            "classify.v6: off",
            "split.v1: off",
            "route.v24: off (by the config; on the ladder: live (owner: decision of 2026-12-21 20:30 (issue 149): the selection rules name the frontier models, sonnet and opus on Sonnet 5.6 and Opus 5.6, and an astra option on GPT-6.3 Astra, usually not chosen (20:44); route.v23's words are otherwise kept; measured before landing on the route and mark cases, five runs of each pack: 57 to 59 of 79 right against 59 to 60, the musts the same, astra never picked; a new compiled version goes live on landing (docs/development.md)))",
        "effort.v3: live",
        "work.v1: live",
        "focus.v1: live",
        "directive.v3: off (by the config; on the ladder: live (owner: decision of 2026-12-11 (issue 101): a question is never a standing record, and a record is kept only at 0.75 and up, asked below; a new compiled version goes live on landing (docs/development.md)))",
        "onto.v2: off",
        "same_thing.v1: live",
        "two_things.v1: live",
        "same_kind.v1: live",
        "name_it.v1: live",
            "rerank.v1: live (owner: decision of 2026-10-04)",
            "families.v1: live",
            // Which tools a message needs (issue 137).
            "tools.v1: live",
            "heard.v1: live",
            "people.v2: live",
            "people_seen.v1: live",
            "content.v5: off",
            "delay.v1: live",
            // Live from theseus-p5kln: `[judge] reversibility` is on by
            // default, the owner's own word of 2026-11-12.
            "undo.v4: live",
            // DEFCON's judge (issue 87): it notifies only, under the floor.
            "defcon.v1: live",
            // What a program call does beyond this machine (issue 98): a steering line and the owner's groups.
            "call_kind.v1: live",
            "allow_said.v1: live",
            "task_words.v1: live",
            "stuck.v1: live",
            "filing.v1: live",
            "same_fault.v1: live",
            "same_report.v1: live",
            "private.v1: live",
            "todo.v1: off",
            "help.v1: live",
            "keep.v1: live",
            "about_owner.v1: live",
        ]
    );
}

/// Its maker has taken this build's version of Jev away (issue 179): `theseus health` says so in plain words, a turn
/// ends as it does without an answer, and nothing is spent. Once Jev knows the version again health says no more of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_of_jev_that_is_gone_is_said_by_health_and_the_work_goes_on() {
    let jev = FakeJev::start().unwrap();
    let version = theseus_judge::price::JEV_MODEL;
    jev.set_mode(FakeMode::Says(400, format!("Unknown model: {version}")));
    let r = rig_with(texts(2), Some(&jev), |_| {});
    let res = turn(&r.core, None, "Say done.").await;
    assert_eq!(res.stop_reason, "no_tool_calls");
    let rows = until_judged(&r.core.store, 1).await;
    assert_eq!(rows[0].1.data["outcome"]["class"], "model_gone");
    let h = r.core.health().judge.unwrap();
    assert_eq!(h.gone, version);
    assert_eq!(h.spend_today_usd, 0.0);
    jev.set_mode(FakeMode::Up);
    let res = turn(&r.core, Some(&res.session_id), "And again.").await;
    assert_eq!(res.stop_reason, "no_tool_calls");
    until_judged(&r.core.store, rows.len() + 1).await;
    assert_eq!(r.core.health().judge.unwrap().gone, "");
}

/// A day's limit of $0.00001 pauses the judge: the judgments that fit are made,
/// the next is skipped and counted, never queued, and one `judge.paused`
/// row says so however many are skipped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tiny_day_limit_pauses_the_judge_with_one_row() {
    let jev = FakeJev::start().unwrap();
    // 10 micros: it stops at ten times that, 100.
    let r = rig_with(texts(6), Some(&jev), |c| {
        c.judge.limit_usd_per_day = 0.00001
    });
    let sid = turn(&r.core, None, "one").await.session_id;
    for i in 2..=6 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        turn(&r.core, Some(&sid), &format!("turn {i}")).await;
    }
    // The day's first block, and its pause, are written between turns
    // (theseus-xkbs): a quiet stretch after the last.
    tokio::time::sleep(crate::memory_pass::QUIET + Duration::from_millis(800)).await;
    let made = jev.connections();
    assert!(
        (1..6).contains(&made),
        "{made} judgments were made under $0.00001"
    );
    let paused = kinds(&r.core.store, "judge.paused");
    assert_eq!(paused.len(), 1, "{paused:?}");
    assert_eq!(
        paused[0].data["limit_micros"], 100,
        "ten times the day's 10"
    );
    let h = r.core.health().judge.unwrap();
    assert!(h.paused);
    assert_eq!(h.calls_today as usize, made);
    assert_eq!(h.skipped_today as usize, 6 - made);
    assert!(h.spend_today_usd <= 0.0001, "{}", h.spend_today_usd);
}

/// A restart books the rest of today's block as spent at its first
/// judgment, never before: what the first daemon reserved past what it
/// settled (here, a block's rest after a stop) is booked conservatively.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_books_the_blocks_rest_at_its_first_judgment() {
    let jev = FakeJev::start().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let build = || {
        let cfg = config(dir.path(), Some(&jev));
        let store = Store::open(&dir.path().join("store")).unwrap();
        let mut p = Parts::for_tests(cfg, Arc::new(FakeProvider::scripted(texts(1))), store);
        p.secrets = board();
        let core = Core::build(p).unwrap();
        warm(&core);
        core
    };
    let core = build();
    let sid = turn(&core, None, "one").await.session_id;
    until_judged(&core.store, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let first = core.health().judge.unwrap().spend_today_usd;
    assert!(first > 0.0 && first < 0.01);
    drop(core);
    let core = build();
    // Before a judgment: the store's record, read; nothing booked.
    assert_eq!(core.health().judge.unwrap().spend_today_usd, first);
    assert!(kinds(&core.store, "judge.block_booked").is_empty());
    turn(&core, Some(&sid), "two").await;
    until_judged(&core.store, 2).await;
    let booked = kinds(&core.store, "judge.block_booked");
    assert_eq!(booked.len(), 1);
    assert_eq!(booked[0].data["reserved_micros"], 10_000);
    let spent = core.health().judge.unwrap().spend_today_usd;
    assert!(
        spent > 0.01,
        "the block's rest booked, then the second call: {spent}"
    );
}

/// The state's builder sees this turn's calls, each with its outcome, and
/// the operator's ask; the class says the turn used tools.
#[test]
fn the_loop_input_reads_the_turns_calls_and_the_ask() {
    use crate::node::Node;
    let sid = "ses_x";
    let mut ask = Node::user(sid, Some("turn_a"), "op", "Read the file.");
    ask.created_at_ms = 0;
    let mut call = Node::user(sid, Some("turn_a"), "op", "");
    call.body = crate::node::Body::ToolCall {
        tool_use_id: "tu1".into(),
        tool: "fs.read".into(),
        wire_name: "fs_read".into(),
        input: serde_json::json!({"path": "a.txt"}),
        assistant_node: "n1".into(),
        correlation_id: None,
        gate: None,
    };
    let end = LoopEnd {
        session_id: sid.into(),
        execution_id: "exe".into(),
        turn_id: "turn_a".into(),
        task: false,
        output: "It says hi.".into(),
        loops: 2,
        cost_usd: Some(0.01),
        tool_calls: 1,
        agreed: None,
    };
    let i = crate::judge::loop_end::input(&[ask, call], &end, 5 * 60_000);
    assert_eq!(i.ask, "Read the file.");
    assert_eq!(i.minutes_since_ask, 5);
    assert_eq!(i.tool_calls.len(), 1);
    assert_eq!(i.tool_calls[0].tool, "fs.read");
    assert_eq!(end.class(), "tools");
}

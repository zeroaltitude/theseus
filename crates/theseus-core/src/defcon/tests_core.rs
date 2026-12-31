//! DEFCON through whole cores (issue 87): the footer at every level, the floor, the judge that did not answer, the
//! acknowledgement and who may press it, decay, the restart's recomputation, and the block in the request's tail.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::SessionKind;

use crate::judge::defcon::DefconVerdict;
use crate::ledger::LedgerRow;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::{Config, Core};

fn core_with(dir: &Path, fake: Arc<FakeProvider>) -> Arc<Core> {
    core_tweaked(dir, fake, |_| {})
}

fn core_tweaked(dir: &Path, fake: Arc<FakeProvider>, tweak: impl FnOnce(&mut Config)) -> Arc<Core> {
    let root = dir.join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.canonicalize().unwrap().to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.index.enabled = false;
    tweak(&mut cfg);
    let store = Store::open(&dir.join("store")).unwrap();
    Core::build(crate::rpc::Parts::for_tests(cfg, fake, store)).unwrap()
}

fn rig(dir: &Path) -> Arc<Core> {
    core_with(dir, Arc::new(FakeProvider::scripted(vec![])))
}

fn now() -> u64 {
    theseus_protocol::now_unix_ms()
}

fn write(core: &Core, kind: theseus_protocol::LedgerKind, session: Option<&str>, data: Value) {
    core.store
        .append_ledger(&LedgerRow::new(kind, session, None, data))
        .unwrap();
}

/// The row of an older build's label on a conversation, a soft signal (no build writes one since 316).
fn old_label(core: &Core, session: Option<&str>, data: Value) {
    core.store
        .append_ledger(&LedgerRow::named("content.labelled", session, None, data))
        .unwrap();
}

fn rows(core: &Core, kind: &str) -> Vec<Value> {
    crate::test_support::rows(core, kind)
}

fn verdict(level: u8) -> DefconVerdict {
    DefconVerdict {
        level,
        concern: Some("steering".into()),
        judgment: "jdg_test".into(),
    }
}

fn level(core: &Core) -> u8 {
    core.runner.defcon.snapshot().mark.level
}

async fn turn(core: &Arc<Core>, sid: &str) -> theseus_protocol::TurnSubmitResult {
    let rec = core
        .store
        .get_session::<SessionRecord>(sid)
        .unwrap()
        .unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let sink = crate::bus::EventSink::new(core.bus.clone(), sid, None);
    core.runner
        .run(crate::turn::TurnRequest {
            prompt: None,
            answer_at: None,
            session: rec,
            input: Some("hello".into()),
            target,
            sink,
            author: "cli".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
        })
        .await
        .unwrap()
}

fn session(core: &Core) -> String {
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    rec.session_id
}

/// With nothing open the level is 4 by code, and every reply's footer says `DEFCON 4`.
#[tokio::test]
async fn the_footer_says_defcon_four_with_nothing_open() {
    let dir = crate::scratch::tempdir();
    let fake = Arc::new(FakeProvider::scripted(vec![Scripted::text("ok")]));
    let core = core_with(dir.path(), fake);
    core.defcon_step(now());
    assert_eq!(level(&core), 4);
    let sid = session(&core);
    let r = turn(&core, &sid).await;
    let m = r.defcon.expect("every reply carries DEFCON");
    assert_eq!(m.words(), "DEFCON 4");
    assert!(rows(&core, "defcon.raised").is_empty(), "nothing worsened");
}

/// A hard signal floors the display at 2 at once, before any judge: the footer says `DEFCON 2 · 1 hard`, a
/// `defcon.raised` row and the cache are one frame. The Lock floors it at 1.
#[tokio::test]
async fn a_hard_signal_floors_the_footer_at_two_and_the_lock_at_one() {
    let dir = crate::scratch::tempdir();
    let fake = Arc::new(FakeProvider::scripted(vec![
        Scripted::text("ok"),
        Scripted::text("ok"),
    ]));
    let core = core_with(dir.path(), fake);
    core.defcon_step(now());
    write(
        &core,
        theseus_protocol::LedgerKind::SigningRefused,
        None,
        json!({"request": "EXPORT_KEY", "pid": 9}),
    );
    core.defcon_step(now());
    assert_eq!(level(&core), 2);
    let sid = session(&core);
    let r = turn(&core, &sid).await;
    assert_eq!(r.defcon.unwrap().words(), "DEFCON 2 · 1 hard");
    let raised = rows(&core, "defcon.raised");
    assert_eq!(raised.len(), 1);
    assert_eq!(
        (raised[0]["from"].as_u64(), raised[0]["to"].as_u64()),
        (Some(4), Some(2))
    );
    let cache: super::Cache = core.store.get_meta(super::CACHE_KEY).unwrap().unwrap();
    assert_eq!(cache.level, 2);
    core.defcon_lock("the CLI", "cli").unwrap();
    assert_eq!(level(&core), 1);
    let r = turn(&core, &sid).await;
    assert_eq!(r.defcon.unwrap().words(), "DEFCON 1 · 2 hard");
}

/// A judge that did not answer shows min(floor, 3) while a signal is open, and says so; never a silent 4. A judge's
/// 4 cannot show over a hard signal, and a later reading of 4 does not improve a 3 without the owner.
#[tokio::test]
async fn the_judge_that_did_not_answer_and_the_floor_over_the_judge() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    core.defcon_step(now());
    old_label(&core, Some("ses_a"), json!({"flag": "injection"}));
    core.defcon_step(now());
    assert_eq!(level(&core), 4, "a soft signal waits for the judge");
    core.defcon_apply(None, false, now());
    assert_eq!(level(&core), 3);
    let st = core.defcon_status();
    assert!(
        st.meaning.starts_with("the judge did not answer"),
        "{}",
        st.meaning
    );
    assert_eq!(st.reading, "the judge did not answer");
    // Jev reads 4 now: the display does not improve without the owner.
    core.defcon_apply(Some(verdict(4)), false, now());
    assert_eq!(level(&core), 3);
    // A hard signal: Jev's 4 cannot show over the floor.
    write(
        &core,
        theseus_protocol::LedgerKind::CompletionQuarantined,
        None,
        json!({"correlation_id": "c1"}),
    );
    core.defcon_step(now());
    core.defcon_apply(Some(verdict(4)), true, now());
    assert_eq!(
        level(&core),
        2,
        "the floor holds even after an acknowledgement's reading"
    );
    // Jev's 1 with one hard signal reads as 2.
    core.defcon_apply(Some(verdict(1)), false, now());
    assert_eq!(level(&core), 2);
    let reads = rows(&core, "defcon.read");
    assert!(
        reads
            .iter()
            .any(|r| r["outcome"] == "the judge did not answer"),
        "{reads:?}"
    );
    assert!(reads.iter().all(|r| r["pack"] == "defcon.v1"));
}

/// The acknowledgement is the owner's press alone: an agent's process and a shared channel are refused (an
/// `approval.refused` row each, the display unchanged); the owner's press clears the display, writes
/// `defcon.acked`, and locks nothing. A press clears only the signals its card listed.
#[tokio::test]
async fn only_the_owners_press_acknowledges_and_it_clears_only_what_the_card_listed() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    core.defcon_step(now());
    write(
        &core,
        theseus_protocol::LedgerKind::SigningRefused,
        None,
        json!({"request": "GET_PASSPHRASE"}),
    );
    core.defcon_step(now());
    assert_eq!(level(&core), 2);
    let agent = crate::approval::Answerer {
        label: "agent:claude".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: Some("claude".into()),
    };
    let job = crate::approval::Answerer {
        label: "agent:a job".into(),
        surface: crate::approval::Surface::Cli,
        discord: None,
        agent: Some(crate::peer_proc::JOB.into()),
    };
    for who in [agent, job, crate::test_support::stranger()] {
        assert!(
            core.judge_defcon_press(&who, "the acknowledgement", false)
                .is_err(),
            "{who:?}"
        );
    }
    assert_eq!(rows(&core, "approval.refused").len(), 3);
    assert_eq!(level(&core), 2, "a refused press changes nothing");
    let owner = crate::test_support::owner_cli();
    core.judge_defcon_press(&owner, "the acknowledgement", false)
        .unwrap();
    let card_ms = now();
    std::thread::sleep(std::time::Duration::from_millis(5));
    // A hard signal after the card was made: the press does not clear it.
    write(
        &core,
        theseus_protocol::LedgerKind::CompletionQuarantined,
        None,
        json!({"correlation_id": "c2"}),
    );
    core.defcon_step(now());
    let acked = core
        .defcon_acknowledge(None, Some(card_ms), "the CLI", "cli", now())
        .unwrap();
    // The job's refused press was itself a hard signal (a process under the daemon tried to answer the owner's
    // card), and the card listed it: the press clears it with the signing door's.
    assert_eq!(acked.len(), 2, "{acked:?}");
    assert!(
        acked.iter().any(|a| a.starts_with("signing_refused@")),
        "{acked:?}"
    );
    assert!(
        acked.iter().any(|a| a.starts_with("card_from_job@")),
        "{acked:?}"
    );
    assert_eq!(level(&core), 2, "the newer hard signal still floors it");
    let all = core
        .defcon_acknowledge(None, Some(now()), "the CLI", "cli", now())
        .unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(level(&core), 4, "nothing left open: normal");
    assert_eq!(rows(&core, "defcon.acked").len(), 2);
    // An id that is not an open hard signal is refused, and writes nothing.
    assert!(core
        .defcon_acknowledge(
            Some(vec!["owner_lock@1".into()]),
            None,
            "the CLI",
            "cli",
            now()
        )
        .is_err());
    assert_eq!(rows(&core, "defcon.acked").len(), 2);
}

/// Decay: a soft Watch to normal after 24 h quiet; a soft Guarded to Watch after 72 h, then 24 h more; a hard
/// signal never decays.
#[tokio::test]
async fn soft_signals_decay_and_hard_ones_hold() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    let t0 = now();
    core.defcon_step(t0);
    write(
        &core,
        theseus_protocol::LedgerKind::AwsRunaway,
        None,
        json!({"line": "hour"}),
    );
    core.defcon_step(t0);
    core.defcon_apply(Some(verdict(2)), false, t0);
    assert_eq!(level(&core), 2);
    let h = 3_600_000;
    core.defcon_step(t0 + 71 * h);
    assert_eq!(level(&core), 2);
    core.defcon_step(t0 + 73 * h);
    assert_eq!(level(&core), 3, "a soft Guarded to Watch after 72 h");
    core.defcon_step(t0 + 73 * h + 23 * h);
    assert_eq!(level(&core), 3, "the Watch clock starts at the step");
    core.defcon_step(t0 + 73 * h + 25 * h);
    assert_eq!(level(&core), 4);
    assert_eq!(
        core.runner.defcon.snapshot().mark.soft,
        0,
        "the soft signals closed"
    );
    assert_eq!(rows(&core, "defcon.decayed").len(), 2);
    // A hard signal holds whatever the clock says.
    write(
        &core,
        theseus_protocol::LedgerKind::SigningRefused,
        None,
        json!({}),
    );
    let t1 = now();
    core.defcon_step(t1);
    core.defcon_step(t1 + 500 * h);
    assert_eq!(level(&core), 2);
}

/// An unknown outcome settled later is no surprise, through a whole core (issue 93): three unknowns in the ledger make
/// a soft signal at one tick; their known settlements, written after, take it away at the next, while a hard signal
/// open beside them holds; a settlement that leaves the outcome unknown does not.
#[tokio::test]
async fn a_surprise_goes_when_its_unknowns_are_settled_and_a_hard_signal_stays() {
    use theseus_protocol::LedgerKind::{ActionOutcomeUnknown, ActionResolved, SigningRefused};
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    let t0 = now();
    core.defcon_step(t0);
    for c in ["a", "b", "c"] {
        write(
            &core,
            ActionOutcomeUnknown,
            Some("s1"),
            json!({"correlation_id": c, "outcome": "unknown"}),
        );
    }
    write(&core, SigningRefused, None, json!({}));
    core.defcon_step(t0);
    let mark = |core: &Core| {
        let m = core.runner.defcon.snapshot().mark;
        (m.hard, m.soft)
    };
    assert_eq!(
        mark(&core),
        (1, 1),
        "a hard signal and one run of surprises"
    );
    write(
        &core,
        ActionResolved,
        Some("s1"),
        json!({"correlation_id": "a", "outcome": "unknown", "owner": true}),
    );
    core.defcon_step(t0 + 60_000);
    assert_eq!(mark(&core), (1, 1), "only the money settled: still unknown");
    for (c, o) in [("a", "succeeded"), ("b", "failed"), ("c", "succeeded")] {
        write(
            &core,
            ActionResolved,
            Some("s1"),
            json!({"correlation_id": c, "outcome": o}),
        );
    }
    core.defcon_step(t0 + 120_000);
    assert_eq!(
        mark(&core),
        (1, 0),
        "settled: the surprise is gone, the hard signal holds"
    );
    assert_eq!(level(&core), 2);
}

/// A judge's notice for `self`, and a mark on it by `source`, as the ledger holds them.
fn noticed(core: &Core, judgment: &str) {
    write(
        core,
        theseus_protocol::LedgerKind::ToolNotified,
        Some("s1"),
        json!({"by": "judge", "for_labels": true, "labels": ["self 93%"], "judgment": judgment, "session_id": "s1"}),
    );
}

fn marked(core: &Core, judgment: &str, label: &str, source: &str, who: &str) {
    write(
        core,
        theseus_protocol::LedgerKind::JudgeLabel,
        Some("s1"),
        json!({"judgment": judgment, "label": label, "question": null, "source": source, "who": who}),
    );
}

/// Build 304: a notice the owner marks `wrong` or `noise` raises nothing more: its signal closes, and the pair that
/// rested on it. A mark of `right`, one that is not his, and one on one question close nothing; a hard signal holds
/// whatever he marks, and so does the level, which his acknowledgement and the clock alone improve. A restart reads the
/// same from the ledger.
#[tokio::test]
async fn a_notice_he_marks_wrong_closes_the_signals_made_from_it() {
    let dir = crate::scratch::tempdir();
    let t0 = now();
    let open = |core: &Core| -> Vec<String> {
        core.defcon_step(t0);
        let s = core.runner.defcon.status();
        s.open.into_iter().map(|x| x.kind).collect()
    };
    {
        let core = rig(dir.path());
        core.defcon_step(t0);
        noticed(&core, "jdg_a");
        noticed(&core, "jdg_b");
        assert_eq!(open(&core), ["act_label", "act_label", "act_labels_paired"]);
        core.defcon_apply(Some(verdict(2)), false, t0);
        for (label, source, who) in [
            ("right", "operator", "discord:1001 (ana)"),
            ("wrong", "system", "the harness"),
            ("wrong", "operator", "agent:a job"),
        ] {
            marked(&core, "jdg_b", label, source, who);
        }
        write(
            &core,
            theseus_protocol::LedgerKind::JudgeLabel,
            Some("s1"),
            json!({"judgment": "jdg_b", "label": false, "question": "self", "source": "operator", "who": "ana"}),
        );
        assert_eq!(
            open(&core).len(),
            3,
            "none of these is his word that it was wrong"
        );
        marked(&core, "jdg_b", "wrong", "operator", "discord:1001 (ana)");
        assert_eq!(open(&core), ["act_label"], "jdg_a's own, and no pair");
        write(
            &core,
            theseus_protocol::LedgerKind::SigningRefused,
            None,
            json!({"request": "EXPORT_KEY"}),
        );
        marked(&core, "jdg_a", "noise", "operator", "discord:1001 (ana)");
        assert_eq!(
            open(&core),
            ["signing_refused"],
            "a hard signal is his to acknowledge"
        );
        assert_eq!(level(&core), 2);
    }
    let core = rig(dir.path());
    assert_eq!(open(&core), ["signing_refused"], "after a restart too");
}

/// A mark wakes the tender as a signal's own row does.
#[test]
fn the_owners_mark_wakes_the_tender() {
    let row = LedgerRow::new(
        theseus_protocol::LedgerKind::JudgeLabel,
        None,
        None,
        json!({"judgment": "jdg_a", "label": "wrong"}),
    );
    assert!(super::watched(&serde_json::to_vec(&row).unwrap()));
}

/// At start the display serves the worse of the cache and the recomputed floor, so a lost cache cannot improve it;
/// a failed recomputation serves 2 and says why.
#[tokio::test]
async fn the_restart_recomputes_and_a_lost_cache_cannot_improve_it() {
    let dir = crate::scratch::tempdir();
    {
        let core = rig(dir.path());
        core.defcon_step(now());
        write(
            &core,
            theseus_protocol::LedgerKind::ApprovalRefused,
            Some("ses_a"),
            json!({"tool": "fs.write", "by": "agent:a job"}),
        );
        core.defcon_step(now());
        assert_eq!(level(&core), 2);
        old_label(&core, Some("ses_a"), json!({"flag": "injection"}));
        core.defcon_step(now());
        core.defcon_apply(Some(verdict(1)), false, now());
        assert_eq!(level(&core), 2, "one hard signal: Jev's 1 reads 2");
    }
    // The cache says 2, the floor says 2.
    let core = rig(dir.path());
    core.defcon_start(now());
    assert_eq!(level(&core), 2);
    // The cache gone: the floor (and the newest move) still say 2.
    core.store.delete_meta(super::CACHE_KEY).unwrap();
    core.defcon_start(now());
    assert_eq!(level(&core), 2);
    drop(core);
    // A cache of 3 over soft signals only, after the owner acknowledged the hard one: the cache stands.
    let core = rig(dir.path());
    core.defcon_start(now());
    core.defcon_acknowledge(None, Some(now()), "the CLI", "cli", now())
        .unwrap();
    core.defcon_apply(None, true, now());
    assert_eq!(level(&core), 3);
    drop(core);
    let core = rig(dir.path());
    core.defcon_start(now());
    assert_eq!(level(&core), 3, "a soft Watch survives the restart");
    // A recomputation that fails serves 2 and says why in health, and leaves nothing that outlives the fault: no
    // row, no cache.
    let raised = rows(&core, "defcon.raised").len();
    core.store.fail_ledger_pages();
    core.defcon_start(now());
    assert_eq!(level(&core), 2);
    let h = core.health();
    let d = h.defcon.expect("health says DEFCON");
    assert!(
        d.problem
            .as_deref()
            .unwrap_or_default()
            .contains("could not be read"),
        "{d:?}"
    );
    assert_eq!(rows(&core, "defcon.raised").len(), raised);
    let cache: super::Cache = core.store.get_meta(super::CACHE_KEY).unwrap().unwrap();
    assert_eq!(cache.level, 3, "the cache keeps the last computed level");
}

/// The block rides in the request's tail, after the cached prefix: the system part is the same bytes at 4 and at
/// 2, and carries no DEFCON; at 4 the block is one line.
#[tokio::test]
async fn the_block_is_in_the_tail_and_the_prefix_is_the_same_at_every_level() {
    let dir = crate::scratch::tempdir();
    let fake = Arc::new(FakeProvider::scripted(vec![
        Scripted::text("ok"),
        Scripted::text("ok"),
    ]));
    // The tail's facts on, as a daemon has them (a test's core has them off unless it asks).
    let core = core_tweaked(dir.path(), fake.clone(), |c| {
        c.project.tail_facts = Some(true)
    });
    core.defcon_step(now());
    let a = session(&core);
    turn(&core, &a).await;
    write(
        &core,
        theseus_protocol::LedgerKind::SigningRefused,
        None,
        json!({}),
    );
    core.defcon_step(now());
    let b = session(&core);
    turn(&core, &b).await;
    let reqs = fake.requests();
    assert_eq!(reqs.len(), 2);
    let sys = |i: usize| serde_json::to_string(&reqs[i].system).unwrap();
    assert_eq!(
        sys(0),
        sys(1),
        "the cached system part is the same bytes at every level"
    );
    assert!(
        !sys(0).contains("DEFCON"),
        "the block is never in the cached prefix"
    );
    let at4 = crate::turn::now_step::part(&reqs[0], "DEFCON ").expect("the block at 4");
    assert!(
        crate::turn::now_step::carried(&reqs[0])
            .is_some_and(|t| t.contains("\nDate: ") || t.contains("Date: ")),
        "the block rides beside the date"
    );
    assert_eq!(at4.trim_end(), super::words::NORMAL_LINE);
    let at2 = crate::turn::now_step::part(&reqs[1], "DEFCON ").expect("the block at 2");
    assert!(at2.starts_with("DEFCON 2 (Guarded)"), "{at2}");
    assert!(at2.trim_end().ends_with(super::words::NOTICE_ONLY), "{at2}");
    // After the cache mark: no block carrying cache_control holds DEFCON.
    for m in &reqs[1].messages {
        for b in m["content"].as_array().into_iter().flatten() {
            if b.get("cache_control").is_some() {
                assert!(
                    !b["text"].as_str().unwrap_or_default().contains("DEFCON"),
                    "{b}"
                );
            }
        }
    }
}

/// The DM for a worsening is one Alert naming the rows, with the card's time for its Acknowledge button.
#[test]
fn the_dm_names_the_rows_and_carries_the_cards_time() {
    let mut s = super::State::from_cache(None);
    s.take(
        vec![super::signals::Row {
            position: 7,
            at_ms: 1_800_000_000_000,
            kind: "signing.refused".into(),
            session_id: None,
            data: json!({}),
        }],
        1_800_000_000_100,
    );
    s.level = 2;
    let body = super::tend::dm_body_for_tests(&s, 4, 2, 1_800_000_000_200);
    assert_eq!(body["kind"], "defcon");
    assert_eq!(body["hard"], true);
    assert_eq!(body["card_ms"], 1_800_000_000_200u64);
    let text = body["text"].as_str().unwrap();
    assert!(crate::owner_note::is_headed(text), "{text}");
    assert!(text.contains("DEFCON 2 (Guarded)"), "{text}");
    assert!(text.contains("`signing.refused`"), "{text}");
    assert!(text.contains("nothing is closed by it"), "{text}");
    assert!(crate::outbox::OPERATOR_KINDS.contains(&"defcon"));
}

/// With the tail's facts off (`[project] tail_facts = false`), the request carries neither the date nor DEFCON's
/// line; the footer still says DEFCON.
#[tokio::test]
async fn with_the_tail_facts_off_the_line_goes_and_the_footer_stays() {
    let dir = crate::scratch::tempdir();
    let fake = Arc::new(FakeProvider::scripted(vec![Scripted::text("ok")]));
    let core = core_tweaked(dir.path(), fake.clone(), |c| {
        c.project.tail_facts = Some(false)
    });
    core.defcon_step(now());
    let sid = session(&core);
    let r = turn(&core, &sid).await;
    assert_eq!(r.defcon.unwrap().words(), "DEFCON 4");
    let req = &fake.requests()[0];
    assert!(crate::turn::now_step::part(req, "DEFCON ").is_none());
    assert!(!serde_json::to_string(req).unwrap().contains("DEFCON"));
}

/// Issue 109: the footer's soft count is the last 72 hours, and nothing else moves. Soft signals arrive every 20 hours,
/// so the 24-hour quiet that closes them never comes, and the first is past 72 hours while still open: the footer and
/// `defcon.status` count the four recent ones, the list keeps all five with the first marked old, and the level and the
/// decay are what they were (Watch held, then normal after 24 quiet hours, every soft signal closed).
#[tokio::test]
async fn the_soft_count_is_the_last_72_hours_and_the_level_and_decay_do_not_move() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path());
    let h = 3_600_000;
    let t0 = now();
    core.defcon_step(t0);
    let soft_at = |at: u64| {
        theseus_protocol::time::move_clock_to(at);
        write(
            &core,
            theseus_protocol::LedgerKind::AwsRunaway,
            None,
            json!({"line": "hour"}),
        );
        core.defcon_step(at);
    };
    soft_at(t0);
    core.defcon_apply(Some(verdict(3)), false, t0);
    assert_eq!(level(&core), 3);
    for at in [20, 40, 60, 75] {
        soft_at(t0 + at * h);
    }
    let at = t0 + 75 * h + 60_000;
    theseus_protocol::time::move_clock_to(at);
    core.defcon_step(at);
    let mark = core.runner.defcon.snapshot().mark;
    assert_eq!((mark.level, mark.hard, mark.soft), (3, 0, 4), "{mark:?}");
    assert_eq!(mark.words(), "DEFCON 3 · 4 soft");
    let st = core.defcon_status();
    assert_eq!((st.soft, st.open.len()), (4, 5), "{st:?}");
    let old: Vec<bool> = st.open.iter().map(|o| o.old).collect();
    assert_eq!(old, [true, false, false, false, false]);
    assert_eq!(
        core.runner.defcon.lock().counts(),
        (0, 5),
        "the decay and the level still read every open soft signal"
    );
    assert!(
        rows(&core, "defcon.decayed").is_empty(),
        "nothing decayed early"
    );
    let quiet = t0 + 75 * h + 25 * h;
    theseus_protocol::time::move_clock_to(quiet);
    core.defcon_step(quiet);
    theseus_protocol::time::reset_clock();
    assert_eq!(
        level(&core),
        4,
        "24 quiet hours from the last signal close them, as before"
    );
    assert_eq!(core.runner.defcon.lock().counts(), (0, 0));
    assert_eq!(rows(&core, "defcon.decayed").len(), 1);
}

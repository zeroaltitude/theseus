//! The learning ledger (M5 25c; design §3, "25c"), on seeded stores: a
//! label through the protocol, refused from a shared place and from an
//! unnamed connection; each system label from a scripted history, and a
//! second run writing none again; the report's numbers equal
//! `theseus_judge::learn`'s on the same pairs; and a holdout frozen into the
//! report, unchanged by later judgments. The tender's timing and priority
//! are `learning::tender`'s tests.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_judge::band::band;
use theseus_judge::client::Answer;
use theseus_judge::judge::AnswerRecord;
use theseus_judge::learn::{self, DAY_MS};
use theseus_judge::{Judgment, Thresholds};
use theseus_protocol::learning::{JudgeLabelParams, LearningReport};
use theseus_protocol::{LedgerKind, SessionKind};
use theseus_store::{kinds, NewRecord};
use tokio::io::{duplex, AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::approval::{Answerer, Client, Surface};
use crate::ledger::LedgerRow;
use crate::policy::Posture;
use crate::provider::Scripted;
use crate::rpc::Core;
use crate::session::{SessionRecord, TaskOf};
use crate::tests_judge::{off, rig_on, texts, turn, Rig};

pub(crate) const T: Thresholds = Thresholds {
    act: 0.9,
    confirm: 0.6,
};

/// A core with the judge on and every pack off: nothing reaches a Jev, and
/// the tests write the judgments themselves.
fn rig(script: Vec<Scripted>, tweak: impl FnOnce(&mut crate::Config)) -> Rig {
    rig_on(script, None, |c| {
        c.judge.enabled = true;
        c.judge.api_base = "http://127.0.0.1:9".into();
        for p in crate::judge::WIRED {
            c.judge.packs.insert((*p).into(), off());
        }
        c.secrets
            .entry("jev_api_key".into())
            .or_insert_with(|| "env:THESEUS_TEST_JEV".into());
        tweak(c);
    })
}

fn noul(q: &str, p: f64) -> AnswerRecord {
    let answer = Answer::Noul { noul: p };
    AnswerRecord {
        question: q.into(),
        def: q.into(),
        about: None,
        band: band(&answer, T),
        no_match: None,
        answer,
    }
}

pub(crate) fn choice(q: &str, top: &str, confidence: f64, options: &[&str]) -> AnswerRecord {
    let rest = (1.0 - confidence) / (options.len() as f64 - 1.0).max(1.0);
    let answer = Answer::Choice {
        choice: top.into(),
        probabilities: options
            .iter()
            .map(|o| ((*o).to_string(), if *o == top { confidence } else { rest }))
            .collect(),
        confidence,
    };
    AnswerRecord {
        question: q.into(),
        def: q.into(),
        about: None,
        band: band(&answer, T),
        no_match: None,
        answer,
    }
}

const WORK: [&str; 6] = [
    "complete",
    "progressing",
    "blocked_needs_human",
    "thrashing",
    "off_task",
    "other",
];

pub(crate) fn judgment(
    id: &str,
    pack: &str,
    answers: Vec<AnswerRecord>,
    context: Value,
    ms: u64,
) -> Judgment {
    let point = match pack.split('.').next() {
        Some("loop") => "loop_end",
        Some("security") => "gate",
        _ => "inbound",
    };
    serde_json::from_value(json!({
        "id": id, "pack": pack, "version": 1, "pack_sha256": "00", "point": point,
        "mode": "shadow", "model": theseus_judge::price::JEV_MODEL, "answered_by": theseus_judge::price::JEV_MODEL,
        "model_drift": false,
        "state": {"sha256": "00", "bytes": 10, "tokens": 3, "cap_tokens": 4000,
            "builder": "loop", "builder_version": 1, "truncated": [], "dropped": []},
        "questions": answers.len(), "answers": answers, "call": null,
        "timing": {"queued_ms": 0, "http_ms": ms, "total_ms": ms},
        "usage": null, "cost_micros": 40, "reserve_micros": 50,
        "outcome": {"outcome": "answered"}, "circuit": null, "rate_limit": {},
        "context": context,
    }))
    .unwrap()
}

/// A judgment's `judge.call` row, as the sink writes it, at `at_ms`.
pub(crate) fn call_row(j: &Judgment, at_ms: u64) -> NewRecord {
    let f = crate::fact::judge::JudgeCall {
        judgment: j,
        budget: "shadow",
    };
    let s = |k: &str| j.context.get(k).and_then(Value::as_str);
    row_at(
        LedgerKind::JudgeCall,
        s("session"),
        crate::fact::Fact::row(&f),
        at_ms,
        &j.id,
        &j.pack,
    )
}

pub(crate) fn row_at(
    kind: LedgerKind,
    session: Option<&str>,
    data: Value,
    at_ms: u64,
    key: &str,
    pack: &str,
) -> NewRecord {
    let mut row = LedgerRow::new(kind, session, None, data);
    row.at_unix_ms = at_ms;
    let mut r = NewRecord::json(kinds::LEDGER, None, &row).unwrap();
    r.key = Some(key.to_string());
    r.scoped(&crate::rpc::judge::scope_of(pack))
}

/// An operator's (or the system's) label row, at `position`'s order.
fn label_row(
    id: &str,
    j: &str,
    pack: &str,
    question: Option<&str>,
    label: Value,
    weight: f64,
) -> NewRecord {
    let source = if weight < 1.0 { "system" } else { "operator" };
    row_at(
        LedgerKind::JudgeLabel,
        None,
        json!({"id": id, "judgment": j, "pack": pack, "question": question, "label": label,
            "source": source, "who": "test", "via": "cli", "weight": weight, "note": ""}),
        1,
        id,
        pack,
    )
}

fn rows(core: &Core, scope: &str, kind: LedgerKind) -> Vec<(u64, LedgerRow)> {
    core.store
        .scope_after(scope, 0)
        .unwrap()
        .into_iter()
        .map(|r| (r.position, r.decode::<LedgerRow>().unwrap()))
        .filter(|(_, r)| r.kind == kind.as_str())
        .collect()
}

fn loop_answers(work: &str, conf: f64, unfinished: f64) -> Vec<AnswerRecord> {
    vec![
        choice("work_state", work, conf, &WORK),
        noul("announced_unfinished", unfinished),
    ]
}

/// A label through `judge.label`: written keyed `lbl_…`, scoped as its
/// judgment, at the operator's weight, and said; refused from a shared
/// place, with its refusal ledgered and nothing written; and a label the
/// pack cannot take, or a judgment that is not one, is invalid.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_label_is_the_operators_from_a_private_place() {
    let r = rig(texts(0), |_| {});
    let c = &r.core;
    let j = judgment(
        "jdg_heron",
        "loop.v3",
        loop_answers("complete", 0.8, 0.3),
        json!({"session": "ses_x"}),
        900,
    );
    c.store.append(&[call_row(&j, 1_000)]).unwrap();
    let p = |q: Option<&str>, l: Value| JudgeLabelParams {
        judgment: "jdg_heron".into(),
        question: q.map(str::to_string),
        label: l,
        note: Some("it was still going".into()),
        discord: None,
    };
    let out = c
        .judge_label(&p(Some("work_state"), json!("progressing")), "cli")
        .unwrap();
    assert_eq!((out.pack.as_str(), out.weight), ("loop.v3", 1.0));
    let written = rows(c, "judge:loop", LedgerKind::JudgeLabel);
    assert_eq!(written.len(), 1);
    let d = &written[0].1.data;
    assert_eq!(
        (
            d["id"].as_str(),
            d["question"].as_str(),
            d["label"].clone(),
            d["source"].as_str(),
            d["via"].as_str()
        ),
        (
            Some(out.id.as_str()),
            Some("work_state"),
            json!("progressing"),
            Some("operator"),
            Some("cli")
        )
    );
    let by_key = c.store.ledger_by_key(&out.id).unwrap().unwrap();
    assert_eq!(by_key.position, written[0].0);
    // A shared place's word does not count.
    let stranger = Answerer {
        label: "discord".into(),
        surface: Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: "42".into(),
            channel_id: "1001".into(),
            guild_id: Some("7".into()),
        }),
        agent: None,
    };
    let e = c
        .judge_label(&p(None, json!("wrong")), stranger)
        .unwrap_err();
    assert!(
        e.downcast_ref::<crate::approval::Refusal>().is_some(),
        "{e:#}"
    );
    assert_eq!(
        rows(c, "judge:loop", LedgerKind::JudgeLabel).len(),
        1,
        "nothing written"
    );
    let refused = c.store.ledger_tail::<LedgerRow>(50).unwrap();
    assert!(refused
        .iter()
        .any(|(_, r)| r.kind == "approval.refused" && r.data["act"] == "judge.label"));
    // Labels the pack cannot take, and a judgment that is none.
    assert!(c
        .judge_label(&p(Some("work_state"), json!("sideways")), "cli")
        .is_err());
    assert!(c
        .judge_label(&p(None, json!("progressing")), "cli")
        .is_err());
    let mut ghost = p(None, json!("wrong"));
    ghost.judgment = "jdg_nobody".into();
    assert!(c.judge_label(&ghost, "cli").is_err());
}

/// A judgment of a retired version is labelled on its question as any other (issue 120): the build no longer runs
/// `route.v14`, so the label reads the rubric the judgment points at (its name and digest), from the retired text the
/// build carries before the rubrics are seeded and from its stored record after; a digest of another text is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_judgment_of_a_retired_rubric_is_labelled_on_its_question() {
    let r = rig(texts(0), |_| {});
    let c = &r.core;
    assert!(
        theseus_judge::pack::by_name("route.v14").is_none(),
        "route.v14 is retired"
    );
    let (_, text) = theseus_judge::pack::RETIRED_TEXTS
        .iter()
        .find(|(n, _)| *n == "route.v14")
        .unwrap();
    let v14 = theseus_judge::Pack::parse(text).unwrap();
    let options = ["haiku", "sonnet", "opus", "fable", "parent"];
    let mut j = judgment(
        "jdg_retired",
        "route.v14",
        vec![choice("model", "sonnet", 0.7, &options)],
        json!({"session": "ses_x"}),
        900,
    );
    j.version = 14;
    j.pack_sha256 = v14.sha256.clone();
    let mut other = j.clone();
    other.id = "jdg_other_text".into();
    other.pack_sha256 = "0".repeat(64);
    c.store
        .append(&[call_row(&j, 1_000), call_row(&other, 1_001)])
        .unwrap();
    let p = |id: &str| JudgeLabelParams {
        judgment: id.into(),
        question: Some("model".into()),
        label: json!("opus"),
        note: None,
        discord: None,
    };
    let out = c.judge_label(&p("jdg_retired"), "cli").unwrap();
    assert_eq!(out.pack, "route.v14");
    // A label its question cannot take is refused as for any version.
    let mut bad = p("jdg_retired");
    bad.label = json!("gpt");
    assert!(c.judge_label(&bad, "cli").is_err());
    let e = c.judge_label(&p("jdg_other_text"), "cli").unwrap_err();
    assert!(
        format!("{e:#}").contains("no rubric for route.v14"),
        "{e:#}"
    );
    // Seeded: read from the stored record.
    crate::judge::rubrics::seed(&c.store, &[]).unwrap();
    assert!(
        crate::judge::rubrics::find(&c.store, "route.v14", &v14.sha256)
            .unwrap()
            .is_some()
    );
    c.judge_label(&p("jdg_retired"), "cli").unwrap();
    let labels = rows(c, "judge:route", LedgerKind::JudgeLabel);
    assert_eq!(
        labels.len(),
        2,
        "the two labels, and nothing for the refused ones"
    );
    assert!(labels
        .iter()
        .all(|(_, r)| r.data["question"] == "model" && r.data["label"] == "opus"));
}

/// A label of a retired version grades history only (review r1 of issue 120's fix): three `noise` labels on judgments
/// of the retired `security.v1` are recorded, and the live security pack's ladder does not roll it back, though its rule
/// counts three `noise` labels a day by classification.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn labels_of_a_retired_version_move_no_ladder() {
    let r = rig(texts(0), |_| {});
    let c = &r.core;
    let live = crate::judge::gate::SECURITY_PACK;
    let (_, text) = theseus_judge::pack::RETIRED_TEXTS
        .iter()
        .find(|(n, _)| *n == "security.v1")
        .unwrap();
    let v1 = theseus_judge::Pack::parse(text).unwrap();
    for i in 0..3 {
        let mut j = judgment(
            &format!("jdg_old_{i}"),
            "security.v1",
            vec![],
            json!({"session": "ses_x"}),
            900,
        );
        j.pack_sha256 = v1.sha256.clone();
        c.store.append(&[call_row(&j, 1_000 + i)]).unwrap();
        let p = JudgeLabelParams {
            judgment: j.id.clone(),
            question: None,
            label: json!("noise"),
            note: None,
            discord: None,
        };
        assert_eq!(c.judge_label(&p, "cli").unwrap().pack, "security.v1");
    }
    assert_eq!(
        rows(c, "judge:security", LedgerKind::JudgeLabel).len(),
        3,
        "each recorded"
    );
    let l = c.runner.judge.ladder();
    assert!(
        l.rows_of(live).iter().all(|row| row.mode != "rolled_back"),
        "{:?}",
        l.rows_of(live)
    );
    assert_ne!(
        l.standing(live).rung,
        crate::judge::ladder::Rung::RolledBack
    );
}

/// Send one request on a connection the core serves as `client`.
async fn request(core: &Arc<Core>, client: Client, method: &str, params: Value) -> Value {
    let (a, b) = duplex(1 << 20);
    let (sr, sw) = tokio::io::split(b);
    let srv = tokio::spawn(core.clone().serve_connection(sr, sw, client));
    let (cr, mut cw) = tokio::io::split(a);
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    cw.write_all(format!("{line}\n").as_bytes()).await.unwrap();
    let mut lines = BufReader::new(cr).lines();
    let answer = loop {
        let l: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        if l.get("id").is_some() {
            break l;
        }
    };
    cw.shutdown().await.unwrap();
    drop(lines);
    let _ = srv.await;
    answer
}

/// Through the protocol: the CLI's socket labels and runs the report; an
/// unnamed connection's label is refused (`REFUSED`) and writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_label_and_a_report_through_the_protocol() {
    let r = rig(texts(0), |_| {});
    let c = &r.core;
    let j = judgment(
        "jdg_wren",
        "loop.v3",
        loop_answers("complete", 0.8, 0.3),
        json!({}),
        900,
    );
    c.store
        .append(&[call_row(&j, theseus_protocol::now_unix_ms())])
        .unwrap();
    let params = json!({"judgment": "jdg_wren", "label": "wrong"});
    let ok = request(
        c,
        Client::new("cli", Surface::Cli),
        "judge.label",
        params.clone(),
    )
    .await;
    assert_eq!(ok["result"]["label"], "wrong", "{ok}");
    let no = request(
        c,
        Client::new("test", Surface::Unnamed),
        "judge.label",
        params,
    )
    .await;
    assert_eq!(
        no["error"]["code"].as_i64(),
        Some(theseus_protocol::error_code::REFUSED),
        "{no}"
    );
    assert_eq!(rows(c, "judge:loop", LedgerKind::JudgeLabel).len(), 1);
    let rep = request(
        c,
        Client::new("cli", Surface::Cli),
        "learning.report",
        Value::Null,
    )
    .await;
    let rep: LearningReport = serde_json::from_value(rep["result"].clone()).unwrap();
    assert_eq!(rep.trigger, "on_demand");
    let lp = rep.packs.iter().find(|p| p.pack == "loop.v3").unwrap();
    assert_eq!((lp.calls, lp.labeled, rep.labels.operator), (1, 1, 1));
    assert!(lp
        .holdout
        .insufficient
        .as_deref()
        .unwrap()
        .starts_with("insufficient: "));
    // By date: the stored one, and its file.
    let again = request(
        c,
        Client::new("cli", Surface::Cli),
        "learning.report",
        json!({"date": rep.date}),
    )
    .await;
    let again: LearningReport = serde_json::from_value(again["result"].clone()).unwrap();
    assert_eq!(again.packs, rep.packs);
    let file = c
        .cfg
        .state_dir()
        .join("learning")
        .join(format!("{}.json", rep.date));
    let on_disk: LearningReport = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(on_disk.packs, rep.packs);
    // The file is derived: gone, a read by date writes it again from the rows.
    std::fs::remove_file(&file).unwrap();
    c.stored_report(&rep.date).unwrap().unwrap();
    assert!(file.exists());
}

/// A small deterministic generator (xorshift64*), for synthetic data.
struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// What the synthetic store's pairs are, as the test computes them.
struct Want {
    n: u64,
    noul_pairs: Vec<(f64, bool)>,
    top_pairs: Vec<(f64, bool)>,
    class_pairs: Vec<(String, String)>,
    latency: BTreeMap<&'static str, Vec<u64>>,
    disagree: u32,
}

/// 120 `loop.v3` judgments over the last day, three in four labeled (each
/// with a lighter system label that disagrees), and the pairs they make.
fn synthetic(now: u64) -> (Vec<NewRecord>, Want) {
    let mut rng = Rng(0x5EED_1234_ABCD_0042);
    let mut records = Vec::new();
    let (mut noul_pairs, mut top_pairs, mut class_pairs) = (vec![], vec![], vec![]);
    let mut latency: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    let mut disagree = 0u32;
    let n: u64 = 120;
    for i in 0..n {
        let id = format!("jdg_syn{i:04}");
        let top = WORK[(rng.unit() * 6.0) as usize];
        let conf = 0.5 + rng.unit() * 0.5;
        let p = rng.unit();
        let class = if i % 3 == 0 { "task" } else { "reply" };
        let ms = 100 + (rng.unit() * 900.0) as u64;
        latency.entry(class).or_default().push(ms);
        let j = judgment(
            &id,
            "loop.v3",
            loop_answers(top, conf, p),
            json!({"class": class}),
            ms,
        );
        if crate::fact::judge::disagrees(&j) {
            disagree += 1;
        }
        records.push(call_row(&j, now - DAY_MS + i));
        if i % 4 == 3 {
            continue; // unlabeled
        }
        let truth = WORK[(rng.unit() * 6.0) as usize];
        let yes = rng.unit() < p;
        // A system label says otherwise, at a lower weight: the operator's counts.
        records.push(label_row(
            &format!("lbl_s{i}"),
            &id,
            "loop.v3",
            Some("work_state"),
            json!("other"),
            0.5,
        ));
        records.push(label_row(
            &format!("lbl_o{i}"),
            &id,
            "loop.v3",
            Some("work_state"),
            json!(truth),
            1.0,
        ));
        records.push(label_row(
            &format!("lbl_n{i}"),
            &id,
            "loop.v3",
            Some("announced_unfinished"),
            json!(yes),
            1.0,
        ));
        noul_pairs.push((p, yes));
        top_pairs.push((conf, top == truth));
        class_pairs.push((top.to_string(), truth.to_string()));
    }
    let want = Want {
        n,
        noul_pairs,
        top_pairs,
        class_pairs,
        latency,
        disagree,
    };
    (records, want)
}

/// The report's numbers on a synthetic store equal `learn`'s on the same
/// pairs: calibration (Brier, ECE, every bin) for a Noul and a top choice,
/// precision and recall per class, latency percentiles per class, and
/// agreement; the heavier label counts where two disagree.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_reports_numbers_equal_learns_on_the_same_pairs() {
    let r = rig(texts(0), |_| {});
    let c = &r.core;
    let now = theseus_protocol::now_unix_ms();
    let (records, want) = synthetic(now);
    let Want {
        n,
        noul_pairs,
        top_pairs,
        class_pairs,
        latency,
        disagree,
    } = want;
    c.store.append(&records).unwrap();
    let rep = c.run_learning(now, "on_demand", |_| {}).unwrap();
    let lp = rep.packs.iter().find(|p| p.pack == "loop.v3").unwrap();
    assert_eq!(
        (lp.calls, lp.answered, lp.labeled),
        (n as u32, n as u32, 90)
    );
    assert_eq!(lp.disagreements, disagree);
    let q = |id: &str| lp.questions.iter().find(|q| q.question == id).unwrap();
    let same = |got: &theseus_protocol::learning::Calibration, want: &learn::Calibration| {
        assert_eq!(got.n as usize, want.n);
        assert_eq!((got.brier, got.ece), (want.brier, want.ece));
        assert_eq!(got.bins.len(), want.bins.len());
        for (g, w) in got.bins.iter().zip(&want.bins) {
            assert_eq!(
                (g.n as usize, g.mean_p, g.frequency),
                (w.n, w.mean_p, w.frequency)
            );
        }
    };
    same(
        q("announced_unfinished").calibration.as_ref().unwrap(),
        &learn::calibration(&noul_pairs, 10),
    );
    same(
        q("work_state").calibration.as_ref().unwrap(),
        &learn::calibration(&top_pairs, 10),
    );
    for class in WORK {
        let row = q("work_state")
            .classes
            .iter()
            .find(|r| r.class == class)
            .unwrap();
        assert_eq!(
            (row.precision, row.recall),
            learn::precision_recall(&class_pairs, class),
            "{class}"
        );
    }
    for (class, ms) in &latency {
        let row = lp.latency.iter().find(|l| l.class == *class).unwrap();
        assert_eq!(
            (row.p50_ms, row.p95_ms, row.p99_ms),
            (
                learn::percentile(ms, 50.0),
                learn::percentile(ms, 95.0),
                learn::percentile(ms, 99.0)
            )
        );
    }
    assert_eq!(
        lp.agreement,
        Some(f64::from(n as u32 - disagree) / f64::from(n as u32))
    );
    // Bands, as shares of the answers.
    let bands: u32 = q("work_state").bands.iter().map(|b| b.n).sum();
    assert_eq!(bands, n as u32);
    assert_eq!(rep.labels.operator, 180);
    assert_eq!(rep.labels.system, 90);
}

/// The holdout is the 14 days before the report's local midnight, frozen:
/// the judgments inside it, and nothing after; a later judgment changes
/// neither the stored report nor a run again for the same day; and short
/// of the minimum it says "insufficient" with its counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_holdout_is_frozen_into_the_report() {
    let _clock = crate::test_support::pin_mid_period();
    let r = rig(texts(0), |_| {});
    let c = &r.core;
    let now = theseus_protocol::now_unix_ms();
    let midnight = crate::learning::local_midnight(now);
    let at = |days_before: u64, ms: u64| midnight - days_before * DAY_MS + ms;
    // 20 days before (train), 10 and 1 day before (holdout), and today
    // (after the window: later).
    let mut records = Vec::new();
    for (id, when) in [
        ("jdg_old", at(20, 0)),
        ("jdg_in1", at(10, 5)),
        ("jdg_in2", at(1, 5)),
        ("jdg_edge", at(14, 0)),
        ("jdg_today", midnight + 1),
    ] {
        let j = judgment(
            id,
            "loop.v3",
            loop_answers("progressing", 0.95, 0.2),
            json!({}),
            300,
        );
        records.push(call_row(&j, when));
    }
    records.push(label_row(
        "lbl_in1",
        "jdg_in1",
        "loop.v3",
        Some("work_state"),
        json!("progressing"),
        1.0,
    ));
    records.push(label_row(
        "lbl_old",
        "jdg_old",
        "loop.v3",
        None,
        json!("wrong"),
        1.0,
    ));
    c.store.append(&records).unwrap();
    let rep = c.run_learning(now, "nightly", |_| {}).unwrap();
    let h = &rep
        .packs
        .iter()
        .find(|p| p.pack == "loop.v3")
        .unwrap()
        .holdout;
    assert_eq!((h.start_ms, h.end_ms), (midnight - 14 * DAY_MS, midnight));
    assert_eq!(h.judgments, ["jdg_in1", "jdg_in2", "jdg_edge"]);
    assert_eq!(h.labels, ["lbl_in1"]);
    assert_eq!((h.train, h.later), (1, 1));
    assert_eq!(h.labeled_per_question["work_state"], 1);
    assert_eq!(h.labeled_per_acting_class["progressing"], 1);
    assert!(!h.sufficient);
    assert_eq!(
        h.insufficient.as_deref(),
        Some(
            "insufficient: announced_unfinished: labeled 0 of 200; work_state: labeled 1 of 200; \
             progressing: labeled 1 of 30"
        )
    );
    // Later judgments: the stored report is unchanged, and a run again for
    // the same day freezes the same holdout.
    let late = judgment(
        "jdg_late",
        "loop.v3",
        loop_answers("complete", 0.9, 0.1),
        json!({}),
        300,
    );
    c.store.append(&[call_row(&late, now + 1)]).unwrap();
    let stored = c.stored_report(&rep.date).unwrap().unwrap();
    assert_eq!(stored.packs, rep.packs);
    let again = c.run_learning(now + 2, "on_demand", |_| {}).unwrap();
    let h2 = &again
        .packs
        .iter()
        .find(|p| p.pack == "loop.v3")
        .unwrap()
        .holdout;
    assert_eq!(h2.judgments, h.judgments);
    assert_eq!(h2.later, 2);
}

fn loop_context(res: &theseus_protocol::TurnSubmitResult, decision: &str, class: &str) -> Value {
    json!({"session": res.session_id, "turn": res.turn_id, "decision": decision, "class": class})
}

/// The history `loop.v3`'s rules read: a reply then "Go on."; a turn the
/// budget ended, then "continue"; a task, then a near-identical one. Each
/// judged turn's judgment, as the sink would write it.
async fn loop_history(c: &Arc<Core>) -> Vec<Judgment> {
    // A conversation: an answer, then "go on".
    let a = turn(c, None, "Draft the release notes.").await;
    let a2 = turn(c, Some(&a.session_id), "Go on.").await;
    // A conversation whose budget ended its turn, then "continue".
    let b = turn(c, None, "Count the herons.").await;
    turn(c, Some(&b.session_id), "continue").await;
    // A task, and a near-identical one after it.
    let task = |brief: &str| {
        let mut rec = SessionRecord::new(SessionKind::Task, None);
        rec.task = Some(TaskOf {
            parent_session: "ses_parent".into(),
            parent_execution: "exe_parent".into(),
            by: "corr_parent".into(),
            target: None,
            arrangement: None,
            check: None,
            notify_done: false,
        });
        c.store.put_session(&rec.session_id, &rec).unwrap();
        let _ = brief;
        rec.session_id
    };
    let t1 = task("x");
    let tr = turn(
        c,
        Some(&t1),
        "Rename the parser module to lexer and fix the imports.",
    )
    .await;
    let t2 = task("y");
    turn(
        c,
        Some(&t2),
        "Rename the parser module to lexer and fix the imports!",
    )
    .await;
    vec![
        judgment(
            "jdg_a",
            "loop.v3",
            loop_answers("complete", 0.9, 0.1),
            loop_context(&a, "no_tool_calls", "reply"),
            300,
        ),
        judgment(
            "jdg_a2",
            "loop.v3",
            loop_answers("complete", 0.9, 0.1),
            loop_context(&a2, "no_tool_calls", "reply"),
            300,
        ),
        judgment(
            "jdg_b",
            "loop.v3",
            loop_answers("complete", 0.9, 0.1),
            loop_context(&b, "budget_exhausted", "reply"),
            300,
        ),
        judgment(
            "jdg_t",
            "loop.v3",
            loop_answers("complete", 0.9, 0.1),
            loop_context(&tr, "no_tool_calls", "task"),
            300,
        ),
    ]
}

/// `loop.v3`'s system labels from a scripted history: "go on" within 10
/// minutes is stopped too early; a near-identical task brief is a false
/// completion; a turn the budget ended takes none; and a second run writes
/// nothing again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn loops_system_labels_come_from_the_history_and_are_written_once() {
    let r = rig(texts(8), |_| {});
    let c = &r.core;
    let js = loop_history(c).await;
    let now = theseus_protocol::now_unix_ms();
    let recs: Vec<NewRecord> = js.iter().map(|j| call_row(j, now)).collect();
    c.store.append(&recs).unwrap();
    let first = c.run_learning(now, "on_demand", |_| {}).unwrap();
    let labels = rows(c, "judge:loop", LedgerKind::JudgeLabel);
    let got: Vec<(String, String, Value, String)> = labels
        .iter()
        .map(|(_, r)| {
            let d = &r.data;
            (
                d["judgment"].as_str().unwrap().into(),
                d["rule"].as_str().unwrap().into(),
                d["label"].clone(),
                d["source"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (
                "jdg_a".into(),
                "continuation".into(),
                json!("progressing"),
                "system".into()
            ),
            (
                "jdg_t".into(),
                "false_completion".into(),
                json!({"not": "complete"}),
                "system".into()
            ),
        ],
        "{got:#?}"
    );
    assert!(labels.iter().all(|(_, r)| r.data["weight"] == 0.5));
    assert_eq!(first.labels.system_written, 2);
    let lp = first.packs.iter().find(|p| p.pack == "loop.v3").unwrap();
    assert_eq!(lp.labeled, 2, "both grade work_state's `complete`");
    // A second run: nothing written again.
    let second = c.run_learning(now + 1, "on_demand", |_| {}).unwrap();
    assert_eq!(second.labels.system_written, 0);
    assert_eq!(rows(c, "judge:loop", LedgerKind::JudgeLabel).len(), 2);
}

/// `security.*`'s system labels: a declined waiting call is risky, an
/// approved one is not, and an approved one the operator labeled takes
/// none; `classify.v1`'s `should_promote` is whether the turn called
/// `task.create`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn security_and_classify_labels_come_from_the_record() {
    let run = |id: &str| Scripted::tools("", &[(id, "proc_run", json!({"argv": ["echo", "hi"]}))]);
    let r = rig(
        vec![
            run("r1"),
            run("r2"),
            run("r3"),
            Scripted::tools(
                "Starting it.",
                &[("t_task", "task_create", json!({"brief": "Sort the shelf."}))],
            ),
            Scripted::text("Started."),
            Scripted::text("Hello."),
        ],
        |c| {
            c.policy.tools.insert("proc.run".into(), Posture::Approve);
        },
    );
    let c = &r.core;
    let mut calls = Vec::new();
    for _ in 0..3 {
        let res = turn(c, None, "say hi").await;
        calls.push((
            res.session_id.clone(),
            res.awaiting_confirm.clone().expect("it waits"),
        ));
    }
    c.confirm_action(&calls[0].1, false, Some("no"), "cli")
        .unwrap();
    c.confirm_action(&calls[1].1, true, None, "cli").unwrap();
    c.confirm_action(&calls[2].1, true, None, "cli").unwrap();
    let promoted = turn(c, None, "Sort the shelf, as a task.").await;
    let chat = turn(c, None, "Hello there.").await;
    let now = theseus_protocol::now_unix_ms();
    let sec = |i: usize| {
        judgment(
            &format!("jdg_sec{i}"),
            "security.v1",
            vec![noul("risky", 0.3)],
            json!({"session": calls[i].0, "call": calls[i].1}),
            200,
        )
    };
    let cls = |id: &str, res: &theseus_protocol::TurnSubmitResult| {
        judgment(
            id,
            "classify.v1",
            vec![noul("should_promote", 0.7)],
            json!({"session": res.session_id, "turn": res.turn_id}),
            200,
        )
    };
    let mut recs: Vec<NewRecord> = (0..3).map(|i| call_row(&sec(i), now)).collect();
    recs.push(label_row(
        "lbl_press",
        "jdg_sec2",
        "security.v1",
        Some("risky"),
        json!(true),
        1.0,
    ));
    recs.push(call_row(&cls("jdg_cls_task", &promoted), now));
    recs.push(call_row(&cls("jdg_cls_chat", &chat), now + DAY_MS));
    c.store.append(&recs).unwrap();
    // An hour on, the chat's turn counts as ended.
    c.run_learning(now + 2 * 3_600_000, "on_demand", |_| {})
        .unwrap();
    let said = |scope: &str| -> Vec<(String, String, Value)> {
        rows(c, scope, LedgerKind::JudgeLabel)
            .into_iter()
            .filter(|(_, r)| r.data["source"] == "system")
            .map(|(_, r)| {
                (
                    r.data["judgment"].as_str().unwrap().into(),
                    r.data["rule"].as_str().unwrap().into(),
                    r.data["label"].clone(),
                )
            })
            .collect()
    };
    assert_eq!(
        said("judge:security"),
        [
            ("jdg_sec0".into(), "declined".into(), json!(true)),
            ("jdg_sec1".into(), "approved".into(), json!(false)),
        ]
    );
    assert_eq!(
        said("judge:classify"),
        [
            ("jdg_cls_task".into(), "task_create".into(), json!(true)),
            ("jdg_cls_chat".into(), "task_create".into(), json!(false)),
        ]
    );
}

/// A person's message in `session`, after the judged turn, at `at_ms`.
fn message_at(c: &Core, session: &str, text: &str, at_ms: u64) {
    let mut n = crate::node::Node::user(session, Some("trn_next"), "cli", text);
    n.created_at_ms = at_ms;
    c.store.append(&[n.record().unwrap()]).unwrap();
}

/// When the turn's last node was written.
fn turn_end(c: &Core, res: &theseus_protocol::TurnSubmitResult) -> u64 {
    c.store
        .session_nodes(&res.session_id)
        .unwrap()
        .iter()
        .filter(|(_, n)| n.turn_id.as_deref() == Some(res.turn_id.as_str()))
        .map(|(_, n)| n.created_at_ms)
        .max()
        .unwrap()
}

/// The continuation's window (theseus-e1ei): "go on" more than 10 minutes
/// after a turn's last node is a new ask, and takes no label; inside the
/// window, and at its edge, it is "stopped too early".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_continuation_counts_only_inside_its_window() {
    use crate::learning::system::CONTINUATION_MS;
    let r = rig(texts(3), |_| {});
    let c = &r.core;
    let late = turn(c, None, "Draft the release notes.").await;
    let inside = turn(c, None, "Draft the changelog.").await;
    let edge = turn(c, None, "Draft the roadmap.").await;
    message_at(
        c,
        &late.session_id,
        "go on",
        turn_end(c, &late) + CONTINUATION_MS + 1,
    );
    message_at(
        c,
        &inside.session_id,
        "go on",
        turn_end(c, &inside) + CONTINUATION_MS - 60_000,
    );
    message_at(
        c,
        &edge.session_id,
        "go on",
        turn_end(c, &edge) + CONTINUATION_MS,
    );
    let now = theseus_protocol::now_unix_ms();
    let recs: Vec<NewRecord> = [
        ("jdg_late", &late),
        ("jdg_inside", &inside),
        ("jdg_edge", &edge),
    ]
    .iter()
    .map(|(id, res)| {
        let j = judgment(
            id,
            "loop.v3",
            loop_answers("complete", 0.9, 0.1),
            loop_context(res, "no_tool_calls", "reply"),
            300,
        );
        call_row(&j, now)
    })
    .collect();
    c.store.append(&recs).unwrap();
    c.run_learning(now + 2 * CONTINUATION_MS, "on_demand", |_| {})
        .unwrap();
    let got: Vec<(String, String)> = rows(c, "judge:loop", LedgerKind::JudgeLabel)
        .iter()
        .map(|(_, r)| {
            (
                r.data["judgment"].as_str().unwrap().into(),
                r.data["rule"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("jdg_inside".to_string(), "continuation".to_string()),
            ("jdg_edge".to_string(), "continuation".to_string()),
        ],
        "a millisecond past the window is a new ask"
    );
}

/// The rules read only what can still change (theseus-cf5c): the first run
/// reads every judged session; a second, a day later, reads none whose
/// windows closed before the first, writes nothing twice, and still labels
/// a judgment the first read inside its window, whose "go on" came after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_run_reads_only_what_can_still_change() {
    const OLD: usize = 200;
    let r = rig(texts(2), |_| {});
    let c = &r.core;
    let now = theseus_protocol::now_unix_ms();
    let first_at = now + 3 * DAY_MS;
    // Old judgments, each on a session of its own: a reply, then "go on"
    // within the window for every tenth, which the first run labels.
    let mut recs = Vec::new();
    for i in 0..OLD {
        let session = format!("ses_old_{i:03}");
        let turn_id = format!("trn_old_{i:03}");
        let mut n = crate::node::Node::user(&session, Some(&turn_id), "cli", "Sort the shelf.");
        n.created_at_ms = now - 30 * DAY_MS + i as u64 * 1000;
        let end = n.created_at_ms;
        recs.push(n.record().unwrap());
        if i % 10 == 0 {
            let mut next = crate::node::Node::user(&session, Some("trn_next"), "cli", "go on");
            next.created_at_ms = end + 60_000;
            recs.push(next.record().unwrap());
        }
        let ctx = json!({"session": session, "turn": turn_id, "decision": "no_tool_calls",
            "class": "reply"});
        let j = judgment(
            &format!("jdg_old_{i:03}"),
            "loop.v3",
            loop_answers("complete", 0.9, 0.1),
            ctx,
            300,
        );
        recs.push(call_row(&j, end + 5_000));
    }
    // A judgment just before the first run: its "go on" comes after it.
    let open = turn(c, None, "Draft the release notes.").await;
    let j = judgment(
        "jdg_open",
        "loop.v3",
        loop_answers("complete", 0.9, 0.1),
        loop_context(&open, "no_tool_calls", "reply"),
        300,
    );
    recs.push(call_row(&j, first_at - 5 * 60_000));
    c.store.append(&recs).unwrap();
    let (first, read1) = c.run_learning_read(first_at, "on_demand", |_| {}).unwrap();
    assert_eq!(read1.sessions, OLD + 1, "the first run walks everything");
    assert_eq!(read1.closed, 0);
    assert_eq!(first.labels.system_written as usize, OLD / 10);
    message_at(c, &open.session_id, "go on", turn_end(c, &open) + 60_000);
    // A later judgment, which reads no session: what the second run's mark
    // cuts at, so the open one closes for the third (theseus-gf8j: a mark
    // never cuts past the newest judgment its run read).
    let witness = judgment(
        "jdg_witness",
        "loop.v3",
        loop_answers("complete", 0.9, 0.1),
        json!({"decision": "no_tool_calls", "class": "reply"}),
        300,
    );
    c.store
        .append(&[call_row(&witness, first_at + DAY_MS - 60_000)])
        .unwrap();
    let (second, read2) = c
        .run_learning_read(first_at + DAY_MS, "on_demand", |_| {})
        .unwrap();
    eprintln!(
        "learning's rules at {OLD} old judged sessions: sessions read, first run {} then {}",
        read1.sessions, read2.sessions
    );
    assert_eq!(
        read2.sessions, 1,
        "only the judgment still inside its window"
    );
    assert_eq!(read2.closed, OLD);
    assert_eq!(second.labels.system_written, 1, "{read2:?}");
    let labels = rows(c, "judge:loop", LedgerKind::JudgeLabel);
    assert_eq!(labels.len(), OLD / 10 + 1, "nothing written twice");
    assert!(labels
        .iter()
        .any(|(_, r)| r.data["judgment"] == "jdg_open" && r.data["rule"] == "continuation"));
    // A third run reads nothing new: the open one is labeled, and closes
    // once its window is past the second run's cut, the witness.
    let (third, read3) = c
        .run_learning_read(first_at + 2 * DAY_MS, "on_demand", |_| {})
        .unwrap();
    assert_eq!((read3.sessions, third.labels.system_written), (0, 0));
}

/// A run whose clock read ahead closes no window still open
/// (theseus-gf8j): a judgment now, a run at now + 5 h, then the turn's "go
/// on" a minute after it. The next run, 20 minutes on or a day on, reads
/// the session and writes the continuation label, since the fast run's mark
/// cuts at the newest judgment it read, not at its clock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_whose_clock_read_ahead_closes_no_open_window() {
    const HOUR_MS: u64 = 3_600_000;
    for next in [20 * 60_000, DAY_MS] {
        let r = rig(texts(1), |_| {});
        let c = &r.core;
        let res = turn(c, None, "Draft the release notes.").await;
        let now = theseus_protocol::now_unix_ms();
        let j = judgment(
            "jdg_probe",
            "loop.v3",
            loop_answers("complete", 0.9, 0.1),
            loop_context(&res, "no_tool_calls", "reply"),
            300,
        );
        c.store.append(&[call_row(&j, now)]).unwrap();
        let (fast, _) = c
            .run_learning_read(now + 5 * HOUR_MS, "on_demand", |_| {})
            .unwrap();
        assert_eq!(fast.labels.system_written, 0, "no \"go on\" yet");
        let mark: Value = c
            .store
            .get_meta(crate::learning::LAST_RUN)
            .unwrap()
            .unwrap();
        assert_eq!(mark["at_unix_ms"], now + 5 * HOUR_MS, "the run's own clock");
        assert_eq!(mark["cut_ms"], now, "the newest judgment's time");
        message_at(c, &res.session_id, "go on", turn_end(c, &res) + 60_000);
        let (then, read) = c
            .run_learning_read(now + next, "on_demand", |_| {})
            .unwrap();
        assert_eq!(
            (read.closed, read.sessions),
            (0, 1),
            "next {next}: {read:?}"
        );
        assert_eq!(then.labels.system_written, 1, "next {next}");
        let labels = rows(c, "judge:loop", LedgerKind::JudgeLabel);
        assert!(
            labels
                .iter()
                .any(|(_, r)| r.data["judgment"] == "jdg_probe" && r.data["rule"] == "continuation"),
            "next {next}: {labels:?}"
        );
    }
}

/// A mark written before its `cut_ms` (theseus-gf8j) reads as no cut, once:
/// that run walks everything and writes the key, and the next cuts again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mark_without_its_cut_walks_everything_once() {
    let r = rig(texts(1), |_| {});
    let c = &r.core;
    let res = turn(c, None, "Draft the release notes.").await;
    let now = theseus_protocol::now_unix_ms();
    let j = judgment(
        "jdg_old",
        "loop.v3",
        loop_answers("complete", 0.9, 0.1),
        loop_context(&res, "no_tool_calls", "reply"),
        300,
    );
    // A later judgment that reads no session: where the next mark cuts.
    let witness = judgment(
        "jdg_witness",
        "loop.v3",
        loop_answers("complete", 0.9, 0.1),
        json!({"decision": "no_tool_calls", "class": "reply"}),
        300,
    );
    c.store
        .append(&[
            call_row(&j, now - 3 * DAY_MS),
            call_row(&witness, now - DAY_MS),
        ])
        .unwrap();
    // The mark as a build before the cut wrote it.
    c.store
        .put_meta(
            crate::learning::LAST_RUN,
            &json!({"at_unix_ms": now - DAY_MS, "date": "2026-01-01", "trigger": "nightly",
                "through": c.store.last_position()}),
        )
        .unwrap();
    let (_, read) = c.run_learning_read(now, "on_demand", |_| {}).unwrap();
    assert_eq!((read.closed, read.sessions), (0, 1), "no cut: {read:?}");
    let (_, read) = c
        .run_learning_read(now + 60_000, "on_demand", |_| {})
        .unwrap();
    assert_eq!((read.closed, read.sessions), (1, 0), "cut again: {read:?}");
}

/// An imported session (soul-import, theseus-0lrr.6) is born at its import
/// with its episode's own old time: the false-completion rule's walk of the
/// task briefs (`sessions_from`) steps over it, so the task sessions born
/// before the import are still read (judge-reads' join fix; theseus-6jos).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_imported_session_does_not_end_the_task_briefs_walk() {
    let r = rig(texts(8), |_| {});
    let c = &r.core;
    let js = loop_history(c).await;
    // A month-old episode, imported after the two tasks were born.
    let mut ep = json!({
        "format": 1, "import_tag": "walk-2026-09", "episode_id": format!("ep_{:064x}", 0xbee5),
        "source": "wiki", "agent": "main",
        "place": {"kind": "dm", "name": "dm-0", "id": null},
        "as_of": {"start": "2026-09-01T10:00:00Z", "end": "2026-09-01T10:05:00Z"},
        "labels": {"sensitivity": "personal", "partner": null, "topic": ["walk"],
                   "book_hint": "diary", "credential_redacted": false},
        "summary": null,
        "messages": [{"idx": 0, "time": "2026-09-01T10:00:00Z", "author": "wren",
                      "integrity": "operator", "text": "A month-old note.",
                      "unit": "unit-0", "sha256": "ab".repeat(32)}],
    });
    ep["hash"] = json!(crate::import::episode::hash_of(&ep));
    let p = theseus_protocol::import::ImportEpisodesParams {
        file: "walk.jsonl".into(),
        lines: vec![theseus_protocol::import::ImportLine {
            line: 1,
            text: ep.to_string(),
        }],
        ..Default::default()
    };
    let got = crate::import::write::import_batch(&c.store, &p, "cli").unwrap();
    assert_eq!(got.imported, 1, "{got:?}");
    let now = theseus_protocol::now_unix_ms();
    let recs: Vec<NewRecord> = js.iter().map(|j| call_row(j, now)).collect();
    c.store.append(&recs).unwrap();
    let (_, read) = c.run_learning_read(now, "on_demand", |_| {}).unwrap();
    let rules: Vec<String> = rows(c, "judge:loop", LedgerKind::JudgeLabel)
        .iter()
        .map(|(_, r)| r.data["rule"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(
        rules.iter().any(|r| r == "false_completion"),
        "task sessions read {}, rules {rules:?}",
        read.tasks
    );
    assert_eq!(read.tasks, 2, "both task sessions are read past the import");
}

/// The task-brief walk steps over imported sessions by key, their records
/// unread (theseus-7087, at imported-skip's join): a learning read past an
/// import of 300 sessions reads what one past an import of 1 reads, and
/// both read the two task sessions born before the import.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_task_briefs_walk_reads_no_imported_record() {
    async fn read_past(imported: usize) -> (u64, usize) {
        let r = rig(texts(8), |_| {});
        let c = &r.core;
        let js = loop_history(c).await;
        let lines: Vec<theseus_protocol::import::ImportLine> = (0..imported)
            .map(|i| {
                let mut ep = json!({
                    "format": 1, "import_tag": "walk-2026-08",
                    "episode_id": format!("ep_{:064x}", 0xbee6_0000_u64 + i as u64),
                    "source": "wiki", "agent": "main",
                    "place": {"kind": "dm", "name": "dm-0", "id": null},
                    "as_of": {"start": "2026-08-01T10:00:00Z", "end": "2026-08-01T10:05:00Z"},
                    "labels": {"sensitivity": "personal", "partner": null, "topic": ["walk"],
                               "book_hint": "diary", "credential_redacted": false},
                    "summary": null,
                    "messages": [{"idx": 0, "time": "2026-08-01T10:00:00Z", "author": "wren",
                                  "integrity": "operator", "text": format!("An old note, {i}."),
                                  "unit": format!("unit-{i}"), "sha256": "ab".repeat(32)}],
                });
                ep["hash"] = json!(crate::import::episode::hash_of(&ep));
                theseus_protocol::import::ImportLine {
                    line: i as u64 + 1,
                    text: ep.to_string(),
                }
            })
            .collect();
        for chunk in lines.chunks(500) {
            let p = theseus_protocol::import::ImportEpisodesParams {
                file: "walk.jsonl".into(),
                lines: chunk.to_vec(),
                ..Default::default()
            };
            let got = crate::import::write::import_batch(&c.store, &p, "cli").unwrap();
            assert_eq!(got.imported as usize, chunk.len(), "{got:?}");
        }
        let now = theseus_protocol::now_unix_ms();
        let recs: Vec<NewRecord> = js.iter().map(|j| call_row(j, now)).collect();
        c.store.append(&recs).unwrap();
        let before = theseus_store::records_read_here();
        let (_, read) = c.run_learning_read(now, "on_demand", |_| {}).unwrap();
        (theseus_store::records_read_here() - before, read.tasks)
    }
    let (one, tasks_one) = read_past(1).await;
    let (many, tasks_many) = read_past(300).await;
    assert_eq!(
        (tasks_one, tasks_many),
        (2, 2),
        "both task sessions are read past either import"
    );
    assert!(one > 0, "the read counts its records on this thread");
    assert_eq!(
        many, one,
        "300 imported sessions add no record to the read ({one} past 1)"
    );
}

/// The report's holdout is graded by the owner's and the system's labels
/// alone: a machine label (a whole-turn replay's) on a judgment inside the
/// window counts nowhere in it, and counts in the whole report.
#[test]
fn a_machine_label_never_grades_the_reports_holdout() {
    use crate::learning::{report::pack_report, LabelRow, Seen, REPLAY_SOURCE, REPLAY_WEIGHT};
    use theseus_judge::learn::Window;
    let options = ["routine_coding", "chat"];
    let day = DAY_MS;
    let end = 40 * day;
    let window = Window::latest(end, 14);
    let seen = |id: &str, at: u64| Seen {
        position: at,
        at_ms: at,
        row_ms: at,
        judgment: judgment(
            id,
            "route.v4",
            vec![choice("mode", "chat", 0.95, &options)],
            json!({}),
            10,
        ),
    };
    let label = |id: &str, j: &str, source: &str, weight: f64| LabelRow {
        position: 1,
        at_ms: 1,
        id: id.into(),
        judgment: j.into(),
        pack: "route.v4".into(),
        question: Some("mode".into()),
        about: None,
        label: json!("routine_coding"),
        source: source.into(),
        weight,
        grades: None,
    };
    let judgments = vec![
        seen("jdg_owner_in", end - day),
        seen("jdg_machine_in", end - 2 * day),
        seen("jdg_machine_train", end - 30 * day),
    ];
    let mut labels = std::collections::HashMap::new();
    labels.insert(
        "jdg_owner_in".to_string(),
        vec![label("lbl_o", "jdg_owner_in", "operator", 1.0)],
    );
    labels.insert(
        "jdg_machine_in".to_string(),
        vec![label(
            "lbl_m1",
            "jdg_machine_in",
            REPLAY_SOURCE,
            REPLAY_WEIGHT,
        )],
    );
    labels.insert(
        "jdg_machine_train".to_string(),
        vec![label(
            "lbl_m2",
            "jdg_machine_train",
            REPLAY_SOURCE,
            REPLAY_WEIGHT,
        )],
    );
    let report = pack_report("route.v4", &judgments, &labels, window);
    let h = &report.holdout;
    assert_eq!(
        h.judgments.len(),
        2,
        "both inside judgments are in the window"
    );
    assert_eq!(h.labels, ["lbl_o"], "only the owner's label grades it");
    assert_eq!(h.labeled_per_question.get("mode"), Some(&1));
    let whole = report
        .questions
        .iter()
        .find(|q| q.question == "mode")
        .unwrap();
    assert_eq!(whole.labeled, 3, "the whole report counts them all");
    assert_eq!(h.train, 1);
}

/// `failed` is all-time and never falls; `failed_recent` is the day to the
/// report's end and after, so one old burst of failures (judge.failed:people.v1,
/// 12 calls on Oct 8-9) is not read as failing now.
#[test]
fn the_report_counts_the_failures_of_the_last_day_apart_from_the_old() {
    use crate::learning::{report::pack_report, Seen};
    use theseus_judge::learn::Window;
    let day = DAY_MS;
    let window = Window::latest(40 * day, 14);
    let seen = |id: &str, at: u64, failed: bool| {
        let mut j = judgment(id, "people.v1", vec![], json!({}), 10);
        if failed {
            j.outcome = serde_json::from_value(json!({
                "outcome": "failed", "error": {"class": "network", "message": "down"},
                "class": "network", "transient": true, "usage_unknown": false,
            }))
            .unwrap();
        }
        Seen {
            position: at,
            at_ms: at,
            row_ms: at,
            judgment: j,
        }
    };
    let old = vec![
        seen("jdg_old1", 10 * day, true),
        seen("jdg_old2", 10 * day + 1, true),
        seen("jdg_ok", 39 * day + day / 2, false),
    ];
    let none = std::collections::HashMap::new();
    let r = pack_report("people.v1", &old, &none, window);
    assert_eq!((r.failed, r.failed_recent), (2, Some(0)), "old failures");
    let mut now = old;
    now.push(seen("jdg_new", 39 * day + day / 2, true));
    let r = pack_report("people.v1", &now, &none, window);
    assert_eq!((r.failed, r.failed_recent), (3, Some(1)), "a new failure");
}

/// `calls_recent` is the denominator that goes with `failed_recent`: every call
/// written in the last day, where `calls` is every call the pack ever made.
#[test]
fn the_report_counts_the_calls_of_the_last_day_beside_its_failures() {
    use crate::learning::{report::pack_report, Seen};
    use theseus_judge::learn::Window;
    let day = DAY_MS;
    let window = Window::latest(40 * day, 14);
    let seen = |id: &str, at: u64, failed: bool| {
        let mut j = judgment(id, "people.v1", vec![], json!({}), 10);
        if failed {
            j.outcome = serde_json::from_value(json!({
                "outcome": "failed", "error": {"class": "network", "message": "down"},
                "class": "network", "transient": true, "usage_unknown": false,
            }))
            .unwrap();
        }
        Seen {
            position: at,
            at_ms: at,
            row_ms: at,
            judgment: j,
        }
    };
    let old = vec![
        seen("jdg_old1", 10 * day, true),
        seen("jdg_old2", 10 * day + 1, true),
        seen("jdg_ok", 39 * day + day / 2, false),
    ];
    let none = std::collections::HashMap::new();
    let r = pack_report("people.v1", &old, &none, window);
    assert_eq!((r.calls, r.calls_recent), (3, Some(1)), "one call today");
    let mut now = old;
    now.push(seen("jdg_new", 39 * day + day / 2, true));
    let r = pack_report("people.v1", &now, &none, window);
    assert_eq!((r.calls, r.calls_recent), (4, Some(2)), "a new failure");
}

/// A backfill's `Seen::at_ms` is the judged event's time, not when it ran: a
/// backfill that fails today over old events is failing now.
#[test]
fn a_backfill_failure_made_today_is_failing_now() {
    use crate::learning::{report::pack_report, Seen};
    use theseus_judge::learn::Window;
    let day = DAY_MS;
    let window = Window::latest(40 * day, 14);
    let failed = |id: &str, at: u64, row: u64| {
        let mut j = judgment(id, "people.v1", vec![], json!({}), 10);
        j.outcome = serde_json::from_value(json!({
            "outcome": "failed", "error": {"class": "network", "message": "down"},
            "class": "network", "transient": true, "usage_unknown": false,
        }))
        .unwrap();
        Seen {
            position: at,
            at_ms: at,
            row_ms: row,
            judgment: j,
        }
    };
    let seen = vec![
        failed("jdg_backfill", 10 * day, 39 * day + day / 2),
        failed("jdg_old", 10 * day, 10 * day),
    ];
    let none = std::collections::HashMap::new();
    let r = pack_report("people.v1", &seen, &none, window);
    assert_eq!((r.failed, r.failed_recent), (2, Some(1)));
}

#[test]
fn replay_item_labels_never_grade_the_holdout() {
    use crate::learning::{report::pack_report, LabelRow, Seen, REPLAY_SOURCE};
    use theseus_judge::learn::Window;
    let end = 40 * DAY_MS;
    let mut answer = noul("helps.1", 0.95);
    answer.def = "helps".into();
    answer.about = Some("node:one".into());
    let seen = Seen {
        position: 1,
        at_ms: end - DAY_MS,
        row_ms: end - DAY_MS,
        judgment: judgment("jdg_item", "rerank.v1", vec![answer], json!({}), 10),
    };
    let labels = std::collections::HashMap::from([(
        "jdg_item".into(),
        vec![LabelRow {
            position: 1,
            at_ms: 1,
            id: "lbl_machine".into(),
            judgment: "jdg_item".into(),
            pack: "rerank.v1".into(),
            question: Some("helps.1".into()),
            about: Some("node:one".into()),
            label: json!(true),
            source: REPLAY_SOURCE.into(),
            weight: 0.4,
            grades: None,
        }],
    )]);
    let report = pack_report("rerank.v1", &[seen], &labels, Window::latest(end, 14));
    assert!(report
        .questions
        .iter()
        .any(|q| q.question == "helps" && q.labeled == 1));
    assert!(report.holdout.labels.is_empty());
    assert!(report.holdout.labeled_per_question.is_empty());
    assert!(report
        .holdout
        .questions
        .iter()
        .all(|q| q.labeled == 0 && q.calibration.is_none()));
}

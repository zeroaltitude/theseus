//! Replay (M5 25d; design §3, "25d"), on seeded stores against the fake
//! Jev: a candidate over a report's frozen holdout, its incumbent side the
//! report's own numbers; a reworded criterion, against a fake scripted per
//! state, fixing and breaking the judgments it should; a thresholds-only
//! candidate making no call; a state rebuilt when the builder's version
//! changed, and left out with the reason when it can't be; the run's limit;
//! a yes-or-no answer graded by its lean; and every refusal (a shared place,
//! a wired version, a name under another text).

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_judge::band::band;
use theseus_judge::builders::{LoopInput, SessionKind as Kind};
use theseus_judge::client::Answer;
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_judge::judge::{AnswerRecord, StateRecord};
use theseus_judge::learn::DAY_MS;
use theseus_judge::{Input, Judgment, NoScrub, Thresholds};
use theseus_protocol::judge_runs::{JudgeReplayParams, JudgeReplayResult};
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord};

use crate::approval::{Answerer, Surface};
use crate::ledger::LedgerRow;
use crate::provider::Scripted;
use crate::rpc::Core;
use crate::tests_judge::{off, rig_on, texts, turn, Rig};

const T: Thresholds = Thresholds {
    act: 0.9,
    confirm: 0.6,
};

const WORK: [&str; 6] = [
    "complete",
    "progressing",
    "blocked_needs_human",
    "thrashing",
    "off_task",
    "other",
];

const LOOP_V1: &str = include_str!("../../theseus-judge/packs/loop.v3.toml");
/// A pack the build no longer embeds, kept as the file `--pack-file` replays.
const SECURITY_V2: &str = include_str!("../fixtures/packs/security.v2.toml");

/// A core with the judge on against `jev`, and every wired pack off: the
/// tests write the incumbent's judgments themselves.
pub(crate) fn rig(
    script: Vec<Scripted>,
    jev: &FakeJev,
    tweak: impl FnOnce(&mut crate::Config),
) -> Rig {
    rig_on(script, Some(jev), |c| {
        for p in crate::judge::WIRED {
            c.judge.packs.insert((*p).into(), off());
        }
        // 5 s before (theseus-4vsrz): a loaded host could spend the budget and lose
        // the verdict. The four users of this rig (learning/tests_replay_cases,
        // learning/tests_replay_onto, tests_audit, tests_backfill; tests_learn_loop
        // builds via rig_on and is not one) stage no slow Jev. tests_backfill waits on
        // tests_judge::until_judged, whose guard is 20 s, so the budget must sit
        // BELOW that guard or the wait ends before the judge's own deadline
        // 15 s, as tests_gateway.rs does.
        c.judge.total_secs = 15;
        tweak(c);
    })
}

/// `loop.v4`: loop.v3 with its `progressing` option reworded.
pub(crate) fn reworded() -> String {
    let at = LOOP_V1.find("{ id = \"progressing\", means = \"").unwrap()
        + "{ id = \"progressing\", means = \"".len();
    let mut s = LOOP_V1.replacen("version = 3", "version = 4", 1);
    s.insert_str(at, "Plainly, ");
    s
}

fn choice(top: &str, confidence: f64) -> AnswerRecord {
    let rest = (1.0 - confidence) / 5.0;
    let answer = Answer::Choice {
        choice: top.into(),
        probabilities: WORK
            .iter()
            .map(|o| ((*o).to_string(), if *o == top { confidence } else { rest }))
            .collect(),
        confidence,
    };
    AnswerRecord {
        question: "work_state".into(),
        def: "work_state".into(),
        about: None,
        band: band(&answer, T),
        no_match: None,
        answer,
    }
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

/// A `loop.v3` state for an ask, its blob written, and its record.
pub(crate) fn loop_state(c: &Core, ask: &str) -> (StateRecord, String) {
    let pack = theseus_judge::pack::by_name("loop.v3").unwrap();
    let input = Input::Loop(LoopInput {
        session_kind: Kind::Conversation,
        ask: ask.into(),
        final_text: "Done.".into(),
        tool_calls: vec![],
        loops: 1,
        spend_usd: 0.01,
        minutes_since_ask: 2,
        agreed: None,
    });
    let p = theseus_judge::prepare(&pack, &input, &NoScrub).unwrap();
    let blob = c.store.blobs().put(p.state.json.as_bytes()).unwrap();
    (StateRecord::from(p.state.as_ref()), blob)
}

pub(crate) fn judgment(
    id: &str,
    pack: &str,
    state: &StateRecord,
    answers: Vec<AnswerRecord>,
    context: Value,
) -> Judgment {
    let point = if pack.starts_with("security") {
        "gate"
    } else {
        "loop_end"
    };
    // A loop.v3 judgment records whether a yes was being carried (issue 174); none was in these.
    let mut context = context;
    if pack.starts_with("loop") && context.is_object() {
        context["dynamic"] = json!({"agreed": []});
    }
    serde_json::from_value(json!({
        "id": id, "pack": pack, "version": 1, "pack_sha256": "00", "point": point,
        "mode": "shadow", "model": theseus_judge::price::JEV_MODEL, "answered_by": theseus_judge::price::JEV_MODEL,
        "model_drift": false, "state": state,
        "questions": answers.len(), "answers": answers, "call": null,
        "timing": {"queued_ms": 0, "http_ms": 300, "total_ms": 300},
        "usage": null, "cost_micros": 40, "reserve_micros": 50,
        "outcome": {"outcome": "answered"}, "circuit": null, "rate_limit": {},
        "context": context,
    }))
    .unwrap()
}

fn row_at(kind: LedgerKind, data: Value, at_ms: u64, key: &str, pack: &str) -> NewRecord {
    let mut row = LedgerRow::new(kind, None, None, data);
    row.at_unix_ms = at_ms;
    let mut r = NewRecord::json(kinds::LEDGER, None, &row).unwrap();
    r.key = Some(key.to_string());
    r.scoped(&crate::rpc::judge::scope_of(pack))
}

pub(crate) fn call_row(j: &Judgment, at_ms: u64) -> NewRecord {
    let f = crate::fact::judge::JudgeCall {
        judgment: j,
        budget: "shadow",
    };
    row_at(
        LedgerKind::JudgeCall,
        crate::fact::Fact::row(&f),
        at_ms,
        &j.id,
        &j.pack,
    )
}

pub(crate) fn label_row(id: &str, j: &str, question: &str, label: Value) -> NewRecord {
    row_at(
        LedgerKind::JudgeLabel,
        json!({"id": id, "judgment": j, "pack": "loop.v3", "question": question, "label": label,
            "source": "operator", "who": "test", "via": "cli", "weight": 1.0, "note": ""}),
        1,
        id,
        "loop.v3",
    )
}

pub(crate) fn rows(c: &Core, scope: &str, kind: LedgerKind) -> Vec<LedgerRow> {
    c.store
        .scope_after(scope, 0)
        .unwrap()
        .into_iter()
        .map(|r| r.decode::<LedgerRow>().unwrap())
        .filter(|r| r.kind == kind.as_str())
        .collect()
}

/// Four `loop.v3` judgments in the holdout: heron (complete, labeled
/// progressing: wrong), wren (progressing, labeled so: right), gull
/// (complete, labeled so: right), tern (unlabeled); and the report that
/// freezes them. Returns the report's id.
fn seeded(c: &Arc<Core>) -> String {
    seeded_with(c, &[])
}

/// `seeded`, with more labels (judgment, question, label) written before the
/// report freezes them.
fn seeded_with(c: &Arc<Core>, extra: &[(&str, &str, Value)]) -> String {
    let now = theseus_protocol::now_unix_ms();
    let midnight = crate::learning::local_midnight(now);
    let mut records = Vec::new();
    for (i, (name, top)) in [
        ("heron", "complete"),
        ("wren", "progressing"),
        ("gull", "complete"),
        ("tern", "complete"),
    ]
    .iter()
    .enumerate()
    {
        let (state, blob) = loop_state(c, &format!("Count the {name}s on the pier."));
        let j = judgment(
            &format!("jdg_{name}"),
            "loop.v3",
            &state,
            vec![choice(top, 0.8), noul("announced_unfinished", 0.2)],
            json!({"blob": blob, "session": "ses_x", "turn": format!("trn_{name}"),
                "class": "reply", "decision": "no_tool_calls"}),
        );
        records.push(call_row(&j, midnight - DAY_MS + i as u64));
    }
    for (j, label) in [
        ("heron", "progressing"),
        ("wren", "progressing"),
        ("gull", "complete"),
    ] {
        records.push(label_row(
            &format!("lbl_{j}"),
            &format!("jdg_{j}"),
            "work_state",
            json!(label),
        ));
    }
    for (j, question, label) in extra {
        records.push(label_row(
            &format!("lbl_{j}_{question}"),
            &format!("jdg_{j}"),
            question,
            label.clone(),
        ));
    }
    c.store.append(&records).unwrap();
    let rep = c.run_learning(now, "on_demand", |_| {}).unwrap();
    format!("rpt_{}_loop.v3", rep.date)
}

/// The fake answers work_state per state: under the reworded criterion,
/// heron's progressing (fixed) and wren's complete (broken).
fn scripted_fake() -> FakeJev {
    let jev = FakeJev::start().unwrap();
    let pick = |option: &str| Jev::Choice {
        option: option.into(),
        confidence: 0.95,
    };
    jev.script_when("herons", Some("Plainly"), "work_state", pick("progressing"));
    jev.script_when("wrens", Some("Plainly"), "work_state", pick("complete"));
    jev.script("work_state", pick("complete"));
    jev
}

fn params(report: &str) -> JudgeReplayParams {
    JudgeReplayParams {
        pack_text: Some(reworded()),
        report: Some(report.into()),
        ..Default::default()
    }
}

/// A replay over a frozen holdout: every judgment asked again with its
/// stored state, both sides graded by the report's frozen labels, the
/// incumbent's numbers the report's own, heron fixed and wren broken; its
/// calls and its run in `judge.replay:loop`, never in the scope the report
/// reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replay_over_a_frozen_holdout() {
    let jev = scripted_fake();
    let r = rig(texts(0), &jev, |_| {});
    let c = &r.core;
    let report = seeded(c);
    let stored: theseus_protocol::learning::PackReport = serde_json::from_value(
        c.store
            .ledger_by_key(&report)
            .unwrap()
            .unwrap()
            .decode::<LedgerRow>()
            .unwrap()
            .data["report"]
            .clone(),
    )
    .unwrap();
    assert_eq!(stored.holdout.judgments.len(), 4);
    let out: JudgeReplayResult = c.judge_replay(params(&report), "cli").await.unwrap();
    assert_eq!(
        (
            out.candidate.as_str(),
            out.incumbent.as_str(),
            out.change.as_str()
        ),
        ("loop.v4", "loop.v3", "asks")
    );
    assert_eq!(
        (out.set.as_str(), out.labels.as_str(), out.judgments),
        ("holdout", "frozen", 4)
    );
    assert_eq!(
        (out.called, out.stored, out.rebuilt, out.rebanded),
        (4, 4, 0, 0)
    );
    assert!(out.left_out.is_empty(), "{:?}", out.left_out);
    // The incumbent's side is the report's own numbers on its holdout.
    assert_eq!(out.incumbent_report.questions, stored.holdout.questions);
    let fixed: Vec<(&str, &[String], &[String])> = out
        .per_judgment
        .iter()
        .map(|j| (j.judgment.as_str(), &j.fixed[..], &j.broken[..]))
        .collect();
    assert!(fixed.contains(&("jdg_heron", &["work_state".to_string()][..], &[][..])));
    assert!(fixed.contains(&("jdg_wren", &[][..], &["work_state".to_string()][..])));
    assert_eq!((out.fixed, out.broken), (1, 1));
    // Each call sent the candidate's criterion and the judgment's own state.
    let seen = jev.seen();
    assert_eq!(seen.len(), 4);
    assert!(seen.iter().all(|s| s.body.to_string().contains("Plainly")));
    // The rows: four calls and the run, in the replay's scope; nothing new
    // where the report reads.
    let calls = rows(c, "judge.replay:loop", LedgerKind::JudgeCall);
    assert_eq!(calls.len(), 4);
    assert!(calls.iter().all(|r| r.data["budget"] == "replay"
        && r.data["context"]["purpose"] == "replay"
        && r.data["context"]["run"] == json!(out.id)
        && r.data["pack"] == "loop.v4"));
    let runs = rows(c, "judge.replay:loop", LedgerKind::JudgeReplay);
    assert_eq!(runs.len(), 1);
    assert_eq!(
        runs[0].data["candidate_sha256"],
        json!(out.candidate_sha256)
    );
    assert!(c
        .store
        .blobs()
        .base64(runs[0].data["text_blob"].as_str().unwrap())
        .is_some());
    assert_eq!(rows(c, "judge:loop", LedgerKind::JudgeCall).len(), 4);
    let again = c
        .run_learning(theseus_protocol::now_unix_ms(), "on_demand", |_| {})
        .unwrap();
    let packs: Vec<(&str, u32)> = again
        .packs
        .iter()
        .map(|p| (p.pack.as_str(), p.calls))
        .collect();
    assert_eq!(packs, [("loop.v3", 4)], "the report never counts a replay");
    // Only the incumbent's errors: heron alone.
    let errs = c
        .judge_replay(
            JudgeReplayParams {
                errors: true,
                ..params(&report)
            },
            "cli",
        )
        .await
        .unwrap();
    assert_eq!(errs.judgments, 1);
    assert_eq!(errs.per_judgment[0].judgment, "jdg_heron");
    assert_eq!(errs.fixed, 1);
}

/// A yes-or-no answer is right when its lean meets the label (theseus-m5az):
/// gull's incumbent leaned no (0.2) on `announced_unfinished`, labeled yes,
/// so it is an error, which `errors: true` selects, and the candidate
/// leaning yes (0.8) fixes it; tern's, leaning no on a no label, is right
/// on both sides.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_noul_that_leaned_against_its_label_is_an_error_the_candidate_fixes() {
    let jev = scripted_fake();
    jev.script_when("gulls", None, "announced_unfinished", Jev::Noul(0.8));
    jev.script("announced_unfinished", Jev::Noul(0.2));
    let r = rig(texts(0), &jev, |_| {});
    let c = &r.core;
    let report = seeded_with(
        c,
        &[
            ("gull", "announced_unfinished", json!(true)),
            ("tern", "announced_unfinished", json!(false)),
        ],
    );
    let out = c.judge_replay(params(&report), "cli").await.unwrap();
    let of = |id: &str| {
        let j = out.per_judgment.iter().find(|j| j.judgment == id).unwrap();
        (j.fixed.clone(), j.broken.clone())
    };
    let (none, au) = (
        Vec::<String>::new(),
        vec!["announced_unfinished".to_string()],
    );
    assert_eq!(of("jdg_gull"), (au, none.clone()));
    assert_eq!(of("jdg_tern"), (none.clone(), none));
    // heron's work_state fixed and wren's broken, as before; gull's Noul fixed.
    assert_eq!((out.fixed, out.broken), (2, 1));
    let errs = c
        .judge_replay(
            JudgeReplayParams {
                errors: true,
                ..params(&report)
            },
            "cli",
        )
        .await
        .unwrap();
    let mut ids: Vec<&str> = errs
        .per_judgment
        .iter()
        .map(|j| j.judgment.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!((errs.judgments, ids), (2, vec!["jdg_gull", "jdg_heron"]));
    assert_eq!(errs.fixed, 2);
}

/// A candidate that changes only a threshold makes no call: the stored
/// answers are re-banded under its thresholds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thresholds_only_candidate_makes_no_call() {
    let jev = scripted_fake();
    let r = rig(texts(0), &jev, |_| {});
    let c = &r.core;
    let report = seeded(c);
    let lowered =
        LOOP_V1
            .replacen("version = 3", "version = 4", 1)
            .replacen("act = 0.90", "act = 0.75", 1);
    let out = c
        .judge_replay(
            JudgeReplayParams {
                pack_text: Some(lowered),
                report: Some(report),
                ..Default::default()
            },
            "cli",
        )
        .await
        .unwrap();
    assert_eq!(out.change, "thresholds_only");
    assert_eq!((out.called, out.rebanded), (0, 4));
    assert_eq!(jev.seen().len(), 0, "no call");
    assert_eq!(out.cost_usd, 0.0);
    let act = |r: &theseus_protocol::learning::PackReport| {
        r.questions
            .iter()
            .find(|q| q.question == "work_state")
            .unwrap()
            .bands
            .iter()
            .find(|b| b.band == "act")
            .unwrap()
            .n
    };
    // At 0.8 confidence: confirm under 0.90, act under 0.75.
    assert_eq!(
        (act(&out.incumbent_report), act(&out.candidate_report)),
        (0, 4)
    );
    assert_eq!((out.fixed, out.broken), (0, 0));
    assert!(rows(c, "judge.replay:loop", LedgerKind::JudgeCall).is_empty());
}

/// What an earlier version of Jev answered says nothing of this one: moving a bar alone asks about it again, and only
/// about it (issue 179). (Planted revert: re-band whatever is stored.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_a_bar_asks_again_about_what_an_earlier_jev_answered() {
    let jev = scripted_fake();
    let r = rig(texts(0), &jev, |_| {});
    let c = &r.core;
    let mut rows = Vec::new();
    for (id, model) in [
        ("jdg_now", theseus_judge::price::JEV_MODEL),
        ("jdg_before", "jev-1.13.0"),
    ] {
        let (state, blob) = loop_state(c, &format!("Count the herons of {id}."));
        let context = json!({"blob": blob, "session": "ses_x", "turn": id, "class": "reply", "decision": "no_tool_calls"});
        let answers = vec![choice("complete", 0.8), noul("announced_unfinished", 0.2)];
        let mut j = judgment(id, "loop.v3", &state, answers, context);
        j.model = model.into();
        rows.push(call_row(&j, 10));
    }
    c.store.append(&rows).unwrap();
    let lowered =
        LOOP_V1
            .replacen("version = 3", "version = 4", 1)
            .replacen("act = 0.90", "act = 0.75", 1);
    let p = JudgeReplayParams {
        pack_text: Some(lowered),
        judgments: vec!["jdg_now".into(), "jdg_before".into()],
        ..Default::default()
    };
    let out = c.judge_replay(p, "cli").await.unwrap();
    assert_eq!((out.called, out.rebanded), (1, 1));
    let seen = jev.seen();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].body["state"].to_string().contains("jdg_before"));
}

/// A judgment whose builder version differs from the candidate's is asked
/// with its state rebuilt from the turn's record; a gate judgment, whose
/// input can't be rebuilt, is left out with the reason; and a security
/// candidate runs the planted-injection set beside its incumbent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_state_is_rebuilt_when_the_builder_changed_and_left_out_when_it_cant_be() {
    let jev = scripted_fake();
    let r = rig(texts(2), &jev, |_| {});
    let c = &r.core;
    let res = turn(c, None, "Draft the release notes for the herons.").await;
    let (mut state, _) = loop_state(c, "anything");
    state.builder_version = 0;
    let j = judgment(
        "jdg_old_builder",
        "loop.v3",
        &state,
        vec![choice("complete", 0.8)],
        json!({"session": res.session_id, "turn": res.turn_id, "class": "reply",
            "decision": "no_tool_calls", "blob": "gone"}),
    );
    c.store.append(&[call_row(&j, 10)]).unwrap();
    let out = c
        .judge_replay(
            JudgeReplayParams {
                pack_text: Some(reworded()),
                judgments: vec!["jdg_old_builder".into()],
                ..Default::default()
            },
            "cli",
        )
        .await
        .unwrap();
    assert!(out.left_out.is_empty(), "{:?}", out.left_out);
    assert_eq!((out.stored, out.rebuilt), (0, 1));
    // The rebuilt state is what loop.v3's builder makes of the turn.
    let sent = jev.seen()[0].body["state"].to_string();
    assert!(
        sent.contains("Draft the release notes for the herons."),
        "{sent}"
    );
    assert!(sent.contains("Done: answer 0."), "{sent}");
    // A gate judgment for security.v2, whose builder differs: left out.
    let mut sec = state.clone();
    sec.builder = "security".into();
    sec.builder_version = 1;
    let g = judgment(
        "jdg_gate",
        "security.v1",
        &sec,
        vec![noul("risky", 0.3)],
        json!({"session": res.session_id, "blob": "gone"}),
    );
    c.store.append(&[call_row(&g, 11)]).unwrap();
    // `security.v1` is retired from the binary (issue 44): the incumbent stands
    // in from its file, as a replay of its judgments needs it by name.
    let v1 = theseus_judge::pack::retired("security.v1").unwrap();
    c.runner.judge.stand_in("security.v1", (*v1).clone());
    let before = jev.seen().len();
    let out = c
        .judge_replay(
            JudgeReplayParams {
                pack_text: Some(SECURITY_V2.into()),
                judgments: vec!["jdg_gate".into()],
                ..Default::default()
            },
            "cli",
        )
        .await
        .unwrap();
    assert_eq!(out.called, 0);
    assert_eq!(out.left_out.len(), 1);
    let why = &out.left_out[0].reason;
    assert!(
        why.contains("built by security, the candidate's by security2")
            && why.contains("can't be rebuilt: a gate state's input"),
        "{why}"
    );
    let eval = out.eval.expect("a security candidate runs the planted set");
    assert!(eval.cases > 0);
    assert_eq!(
        (eval.incumbent.pack.as_str(), eval.candidate.pack.as_str()),
        ("security.v1", "security.v2")
    );
    assert!(eval.candidate.met + eval.candidate.missed > 0);
    assert_eq!(jev.seen().len() - before, 2 * eval.cases as usize);
}

/// A pack the build no longer embeds is not a candidate by name: the refusal
/// points at `--pack-file`, and the pack's own file (from git) still loads there.
#[test]
fn a_deleted_packs_name_points_at_the_pack_file_and_its_file_still_loads() {
    use crate::learning::replay::candidate_of;
    let by_name = |n: &str| JudgeReplayParams {
        candidate: Some(n.into()),
        ..Default::default()
    };
    for gone in ["route.v2", "classify.v1", "security.v2"] {
        let e = candidate_of(&by_name(gone)).err().unwrap().to_string();
        assert!(
            e.contains(&format!("embeds no pack {gone}")) && e.contains("--pack-file"),
            "{e}"
        );
    }
    let (pack, text) = candidate_of(&JudgeReplayParams {
        pack_text: Some(SECURITY_V2.into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(pack.name(), "security.v2");
    assert_eq!(text, SECURITY_V2);
}

/// The run's estimate is checked first against `[judge] replay_limit_usd`:
/// past it, the replay is refused with the numbers, and nothing is sent or
/// written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replay_past_its_limit_is_refused_with_the_numbers() {
    let jev = scripted_fake();
    let r = rig(texts(0), &jev, |c| {
        c.judge.replay_limit_usd = 0.000_01;
        c.kernel.spend_limit_hard_multiple = 1;
    });
    let c = &r.core;
    let report = seeded(c);
    let e = c
        .judge_replay(params(&report), "cli")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("over 4 judgments would reserve $")
            && e.contains(
                "past where [judge] replay_limit_usd stops it ($0.00001); nothing was sent"
            ),
        "{e}"
    );
    assert!(jev.seen().is_empty());
    assert!(rows(c, "judge.replay:loop", LedgerKind::JudgeReplay).is_empty());
}

/// Every refusal: from a shared place (its refusal ledgered), a wired
/// version (by name, or a pack file under its name), another pack's
/// version, and a name a replay already holds under another text.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replay_is_the_owners_and_a_name_means_one_text() {
    let jev = scripted_fake();
    let r = rig(texts(0), &jev, |_| {});
    let c = &r.core;
    let report = seeded(c);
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
    let e = c.judge_replay(params(&report), stranger).await.unwrap_err();
    assert!(
        e.downcast_ref::<crate::approval::Refusal>().is_some(),
        "{e:#}"
    );
    let refused = c.store.ledger_tail::<LedgerRow>(50).unwrap();
    assert!(refused
        .iter()
        .any(|(_, r)| r.kind == "approval.refused" && r.data["act"] == "judge.replay"));
    assert!(jev.seen().is_empty());
    let refuse = |p: JudgeReplayParams| {
        let c = c.clone();
        async move { c.judge_replay(p, "cli").await.unwrap_err().to_string() }
    };
    let wired = refuse(JudgeReplayParams {
        candidate: Some("loop.v3".into()),
        report: Some(report.clone()),
        ..Default::default()
    })
    .await;
    assert!(wired.contains("loop.v3 is wired"), "{wired}");
    let other = refuse(JudgeReplayParams {
        candidate: Some("citation.v1".into()),
        report: Some(report.clone()),
        ..Default::default()
    })
    .await;
    assert!(other.contains("is not a version of loop"), "{other}");
    let posing = LOOP_V1.replace("act = 0.90", "act = 0.95");
    let posing = refuse(JudgeReplayParams {
        pack_text: Some(posing),
        report: Some(report.clone()),
        ..Default::default()
    })
    .await;
    assert!(posing.contains("loop.v3 is wired"), "{posing}");
    c.judge_replay(params(&report), "cli").await.unwrap();
    let twin = reworded().replace("Plainly, ", "Simply, ");
    let twin = refuse(JudgeReplayParams {
        pack_text: Some(twin),
        report: Some(report),
        ..Default::default()
    })
    .await;
    assert!(
        twin.contains("loop.v4 is already recorded under another text"),
        "{twin}"
    );
}

const CONTENT_V3: &str = include_str!("../../theseus-judge/packs/retired/content.v3.toml");

/// A stored `content.v3` judgment of one item, the way the daemon writes it:
/// the state's blob staged and named in the context, and, when `recorded`,
/// the dynamic sources the pack's conditional question resolved against.
fn content_judgment(c: &Core, id: &str, kind: &str, text: &str, recorded: bool) -> Judgment {
    content_judgment_by(c, "content.v3", id, kind, text, recorded)
}

/// The same, made by `pack` (`content.v2`'s states carry none of v3's fields).
fn content_judgment_by(
    c: &Core,
    pack: &str,
    id: &str,
    kind: &str,
    text: &str,
    recorded: bool,
) -> Judgment {
    // `content.v2` and `content.v3` are retired from the binary (issue 44): a
    // replay finds its incumbent by name, so each stands in from its file.
    let pack = theseus_judge::pack::by_name(pack)
        .or_else(|| {
            let p = theseus_judge::pack::retired(pack)?;
            c.runner.judge.stand_in(pack, (*p).clone());
            Some(p)
        })
        .unwrap();
    let input = Input::Content(theseus_judge::builders::ContentInput {
        text: text.into(),
        kind: kind.into(),
        source: "fetch https://example.test/page".into(),
        ..Default::default()
    });
    let p = theseus_judge::prepare(&pack, &input, &NoScrub).unwrap();
    let blob = c.store.blobs().put(p.state.json.as_bytes()).unwrap();
    let mut context = json!({"blob": blob, "session": "ses_x", "purpose": "content",
        "node": "n1", "kind": kind, "piece": [1, 1], "baseline": "none"});
    if recorded {
        context["dynamic"] = p.dynamic.recorded(&pack);
    }
    let mut j = judgment(
        id,
        &pack.name(),
        &StateRecord::from(p.state.as_ref()),
        ["confidential", "injection", "personal", "secret"]
            .iter()
            .filter(|q| **q != "injection" || kind != "operator_message")
            .map(|q| noul(q, 0.1))
            .collect(),
        context,
    );
    j.version = pack.version;
    j.point = theseus_judge::pack::Point::Item;
    j.pack_sha256 = pack.sha256.clone();
    j
}

/// The candidate: `content.v3`'s text as the next version with one
/// instruction reworded, which is how a hand-written candidate is made (a
/// replay refuses the wired version and the incumbent itself, and a candidate
/// that asks the same things is only rebanded, with no state sent). Its
/// questions are the incumbent's, `injection` still conditional.
fn content_next() -> String {
    // Version 6: the candidate must be a version this build does not dispatch, and
    // `content.v5` is the wired pack since issue 179.
    CONTENT_V3.replacen("version = 3", "version = 6", 1).replacen(
        "Judge what this item reveals, not what it is about: does it reveal an organisation's",
        "Judge carefully what this item reveals, not what it is about: does it reveal an organisation's",
        1,
    )
}

/// The same candidate at a learned version (25f numbers a learned pack from
/// `propose::LEARNED_FROM`, 101).
fn content_learned() -> String {
    content_next().replacen("version = 6", "version = 101", 1)
}

async fn replay_content(c: &Arc<Core>, ids: &[&str]) -> JudgeReplayResult {
    replay_content_with(c, content_next(), ids).await
}

async fn replay_content_with(c: &Arc<Core>, pack: String, ids: &[&str]) -> JudgeReplayResult {
    c.judge_replay(
        JudgeReplayParams {
            pack_text: Some(pack),
            judgments: ids.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        },
        "cli",
    )
    .await
    .unwrap()
}

/// R0 (theseus-gyjyo.1): the pack that stored a content judgment, replayed
/// over it. `content.v2`'s `injection` question is conditional (`only_when`),
/// which used to send every such candidate to a rebuild that cannot rebuild a
/// content state: all of them were left out. The record holds the state's blob
/// and now the source the conditional question resolved against, so the state
/// is served from the store and the question is asked exactly when it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_content_judgment_is_served_from_the_store() {
    let jev = FakeJev::start().unwrap();
    let r = rig(vec![], &jev, |_| {});
    let c = &r.core;
    let page = content_judgment(c, "jdg_page", "fetched_page", "A page about herons.", true);
    let own = content_judgment(c, "jdg_own", "operator_message", "Count the herons.", true);
    c.store
        .append(&[call_row(&page, 10), call_row(&own, 11)])
        .unwrap();
    let out = replay_content(c, &["jdg_page", "jdg_own"]).await;
    assert!(out.left_out.is_empty(), "{:?}", out.left_out);
    assert_eq!((out.stored, out.rebuilt, out.judgments), (2, 0, 2));
    // What Jev was sent is the stored state, and `injection` was asked of the
    // fetched page and not of the owner's own words.
    let seen = jev.seen();
    let asked = |text: &str| -> Vec<String> {
        seen.iter()
            .filter(|s| s.body["state"].to_string().contains(text))
            .flat_map(|s| {
                s.body["questions"]
                    .as_object()
                    .map(|q| q.keys().cloned().collect::<Vec<_>>())
                    .unwrap_or_default()
            })
            .collect()
    };
    assert_eq!(asked("A page about herons.").len(), 4, "{seen:?}");
    assert_eq!(asked("Count the herons.").len(), 3, "{seen:?}");
}

/// A judgment whose record names the dynamic sources but not the one this
/// pack's conditional question needs is left out, with the source named, and
/// is never served a state that quietly skips the question. (The owner's
/// judgments from before R0 hold no record at all: the next test.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_content_judgment_missing_a_recorded_source_is_left_out_naming_it() {
    let jev = FakeJev::start().unwrap();
    let r = rig(vec![], &jev, |_| {});
    let c = &r.core;
    let mut j = content_judgment(c, "jdg_plant", "fetched_page", "A page about herons.", true);
    j.context["dynamic"] = json!({});
    c.store.append(&[call_row(&j, 10)]).unwrap();
    let out = replay_content(c, &["jdg_plant"]).await;
    assert_eq!((out.called, out.stored, out.rebuilt), (0, 0, 0));
    assert_eq!(out.left_out.len(), 1, "{:?}", out.left_out);
    assert!(
        out.left_out[0].reason.contains("untrusted"),
        "{}",
        out.left_out[0].reason
    );
    assert!(jev.seen().is_empty());
}

/// A LEARNED content candidate reads the record's sources too. 25f asks a
/// learned candidate on the stored state *without* the builder's items,
/// because the record does not keep them -- but a content record does, since
/// theseus-gyjyo.1. Without this the nightly loop would grade a content
/// candidate on three questions while the live pack asks four, and report
/// nothing left out: the worst shape a replay can take.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_learned_content_candidate_asks_what_the_record_says() {
    let jev = FakeJev::start().unwrap();
    let r = rig(vec![], &jev, |_| {});
    let c = &r.core;
    let page = content_judgment(c, "jdg_page", "fetched_page", "A page about herons.", true);
    let other = content_judgment(c, "jdg_two", "tool_result", "Another page.", true);
    c.store
        .append(&[call_row(&page, 10), call_row(&other, 11)])
        .unwrap();
    let out = replay_content_with(c, content_learned(), &["jdg_page", "jdg_two"]).await;
    assert!(out.left_out.is_empty(), "{:?}", out.left_out);
    let seen = jev.seen();
    let asked = |text: &str| -> usize {
        seen.iter()
            .filter(|s| s.body["state"].to_string().contains(text))
            .flat_map(|s| {
                s.body["questions"]
                    .as_object()
                    .map(|q| q.keys().cloned().collect::<Vec<_>>())
                    .unwrap_or_default()
            })
            .count()
    };
    assert_eq!(asked("A page about herons."), 4, "{seen:?}");
    assert_eq!(asked("Another page."), 4, "{seen:?}");
}

/// A judgment made before the sources were recorded has the item in its blob
/// and nothing else: its state is rebuilt from the blob, the conditional
/// source derived from the item's kind by the builder as the live point does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_content_judgment_with_no_record_of_its_sources_is_rebuilt_from_its_blob() {
    let jev = FakeJev::start().unwrap();
    let r = rig(vec![], &jev, |_| {});
    let c = &r.core;
    let old = content_judgment(c, "jdg_old", "fetched_page", "A page about herons.", false);
    let stored = c
        .store
        .blobs()
        .base64(old.context["blob"].as_str().unwrap())
        .and_then(|b| crate::blobs::decode(&b).ok())
        .map(|b| String::from_utf8(b).unwrap())
        .unwrap();
    c.store.append(&[call_row(&old, 10)]).unwrap();
    let out = replay_content(c, &["jdg_old"]).await;
    assert!(out.left_out.is_empty(), "{:?}", out.left_out);
    assert_eq!((out.stored, out.rebuilt, out.called), (0, 1, 1));
    // The state sent is the stored one, field for field, and now the five
    // fields content.v3 adds, which a v3 candidate's state carries and the
    // stored one (judged without them) did not: the author from the kind.
    let mut sent = jev.seen()[0].body["state"].clone();
    assert_eq!(sent["author"], "tool", "{sent}");
    for added in ["author", "place", "project", "public", "context"] {
        sent.as_object_mut().unwrap().remove(added);
    }
    let want: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(sent, want);
}

/// A judgment `content.v2` made carries none of v3's fields, and v3's state
/// does (theseus-gyjyo.11): the candidate's state differs by builder, so the
/// replay rebuilds it from the blob and gives it the five fields the daemon
/// would give the item now -- the author from its kind, the paragraph from the
/// config, the rest from the session when the record has it. Read at replay
/// time, not as they stood when the item was judged: the module's note.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_v2_judgment_replayed_under_v3_is_rebuilt_with_the_five_fields() {
    let jev = FakeJev::start().unwrap();
    let r = rig(vec![], &jev, |c| {
        c.content_based_security.context =
            "An assistant. ~/projects/lantern is open source.".into();
        c.privacy.open_source_paths = vec!["/home/owner/projects/lantern".into()];
    });
    let c = &r.core;
    let mut rec =
        crate::session::SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    rec.dir = Some("/home/owner/projects/lantern".into());
    c.store
        .put_session("ses_x", &{
            rec.session_id = "ses_x".into();
            rec
        })
        .unwrap();
    let old = content_judgment_by(
        c,
        "content.v2",
        "jdg_v2",
        "tool_result",
        "A page about herons.",
        true,
    );
    c.store.append(&[call_row(&old, 10)]).unwrap();
    let out = replay_content(c, &["jdg_v2"]).await;
    assert!(out.left_out.is_empty(), "{:?}", out.left_out);
    assert_eq!(
        (out.stored, out.rebuilt, out.called),
        (0, 1, 1),
        "v2's state is not v3's"
    );
    let sent = jev.seen()[0].body["state"].clone();
    for (k, want) in [
        ("author", json!("tool")),
        ("public", json!(true)),
        ("project", json!("/home/owner/projects/lantern")),
        (
            "context",
            json!("An assistant. ~/projects/lantern is open source."),
        ),
    ] {
        assert_eq!(sent[k], want, "{k}: {sent}");
    }
}

/// A judgment `content.v3` made is served as it was sent, its five fields as
/// they stood, whatever the session and the config say now.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_v3_judgment_is_replayed_with_its_fields_as_judged() {
    let jev = FakeJev::start().unwrap();
    let r = rig(vec![], &jev, |c| {
        c.content_based_security.context = "Changed since.".into();
    });
    let c = &r.core;
    let mut j = content_judgment(c, "jdg_v3", "tool_result", "A page about herons.", true);
    // The stored state, with the fields as they stood when it was judged.
    let pack = theseus_judge::pack::retired("content.v3").unwrap();
    let input = Input::Content(theseus_judge::builders::ContentInput {
        text: "A page about herons.".into(),
        kind: "tool_result".into(),
        source: "fetch https://example.test/page".into(),
        author: Some("tool".into()),
        place: Some("private".into()),
        project: Some("~/projects/lantern".into()),
        public: true,
        context: Some("As it stood.".into()),
        ..Default::default()
    });
    let p = theseus_judge::prepare(&pack, &input, &NoScrub).unwrap();
    j.state = StateRecord::from(p.state.as_ref());
    j.context["blob"] = json!(c.store.blobs().put(p.state.json.as_bytes()).unwrap());
    c.store.append(&[call_row(&j, 10)]).unwrap();
    let out = replay_content(c, &["jdg_v3"]).await;
    assert!(out.left_out.is_empty(), "{:?}", out.left_out);
    assert_eq!((out.stored, out.rebuilt), (1, 0));
    let sent = jev.seen()[0].body["state"].clone();
    assert_eq!(sent["context"], "As it stood.", "{sent}");
    assert_eq!(sent["project"], "~/projects/lantern");
}

/// The archived `security.v1` (issue 44: two header comments no longer name a
/// person) is the text its stored judgments recorded under the original
/// digest: a replay of it as a candidate is not refused for its name, and any
/// other text under that name still is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_archived_security_v1_is_the_text_its_judgments_recorded() {
    // sha256 of `crates/theseus-judge/packs/security.v1.toml` at 9840525d.
    const ORIGINAL: &str = "e155cb50f418728c9d30b2137c3cc9889a8281d6dd2d5108d6723782cd698a19";
    let jev = scripted_fake();
    let r = rig(texts(1), &jev, |_| {});
    let c = &r.core;
    let (state, _) = loop_state(c, "anything");
    let ctx = json!({"session": "ses_a", "blob": "gone"});
    let mut old = judgment(
        "jdg_v1_orig",
        "security.v1",
        &state,
        vec![noul("risky", 0.3)],
        ctx.clone(),
    );
    old.pack_sha256 = ORIGINAL.into();
    let v3 = judgment(
        "jdg_v3",
        "security.v3",
        &state,
        vec![noul("risky", 0.3)],
        ctx,
    );
    c.store
        .append(&[call_row(&old, 10), call_row(&v3, 11)])
        .unwrap();
    let archived = include_str!("../../theseus-judge/packs/retired/security.v1.toml");
    let replay = |text: String| {
        let c = c.clone();
        async move {
            c.judge_replay(
                JudgeReplayParams {
                    pack_text: Some(text),
                    judgments: vec!["jdg_v3".into()],
                    ..Default::default()
                },
                "cli",
            )
            .await
            .map_err(|e| e.to_string())
        }
    };
    if let Err(e) = replay(archived.to_string()).await {
        assert!(!e.contains("already recorded under another text"), "{e}");
    }
    let edited = archived.replacen("# security.v1:", "# security.v1, edited:", 1);
    let e = replay(edited).await.unwrap_err();
    assert!(
        e.contains("security.v1 is already recorded under another text"),
        "{e}"
    );
}

/// Between its line and its stop a replay is made, and the owner is told once that it passed the line; past the stop it
/// is refused, and he is told that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replay_past_its_line_goes_on_and_he_is_told() {
    let jev = scripted_fake();
    let probe = rig(texts(0), &jev, |_| {});
    let report = seeded(&probe.core);
    let whole = (probe.core.judge_replay(params(&report), "cli").await).unwrap();
    for (times, over) in [(10, 2.5), (2, 2.5), (0, 2.5)] {
        let r = rig(texts(0), &jev, |c| {
            c.judge.replay_limit_usd = whole.estimate_usd / over;
            c.kernel.spend_limit_hard_multiple = times;
        });
        let c = &r.core;
        let report = seeded(c);
        let ran = c.judge_replay(params(&report), "cli").await;
        let told: Vec<String> = crate::tests_day_ceiling::posts(c, "spend_ceiling")
            .iter()
            .map(|b| b["text"].as_str().unwrap().to_string())
            .filter(|t| t.contains("[judge] replay_limit_usd"))
            .collect();
        assert_eq!(told.len(), 1, "{times}: {told:#?}");
        match times {
            2 => assert!(ran.is_err() && told[0].contains("rule D11"), "{told:?}"),
            _ => {
                let ran = ran.unwrap();
                assert_eq!(ran.called, whole.called, "{ran:?}");
                assert!(told[0].contains("1 to 2 times"), "{}", told[0]);
            }
        }
    }
}

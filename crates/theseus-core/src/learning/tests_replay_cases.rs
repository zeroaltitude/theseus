//! `theseus judge replay --cases` (theseus-h66v4, row 1; the four packs of theseus-h66v4.6),
//! through a whole core and the fake Jev: each pack's labelled cases are asked of it, one call each
//! with the case's own state slice, and graded against their labels. A Jev scripted to answer
//! every label meets every bar; a Jev that answers one `must` case wrong shows it, with its top
//! option and confidence, and still meets a bar that allows it (80%, rounded up); the run's rows
//! are scoped `judge.replay:<pack id>`; and every refusal (a recorded set beside the cases, a file
//! written for another pack, the run's limit) sends nothing.

use theseus_judge::fake::{FakeJev, Scripted};
use theseus_judge::route_cases::{self, CaseSet, SPLIT, V10, WORK};
use theseus_protocol::judge_runs::{JudgeReplayParams, JudgeReplayResult};

use crate::ledger::LedgerRow;
use crate::tests_judge::{texts, Rig};
use crate::tests_replay::rig;

fn limited(c: &mut crate::Config) {
    c.judge.replay_limit_usd = 5.0;
}

fn cases_rig(jev: &FakeJev) -> Rig {
    rig(texts(0), jev, limited)
}

/// The model run: `route.v14` over its own file (`route.v10.cases.toml`, re-pointed in issue 46 and
/// again by route.v13 and route.v14), the default candidate.
fn params() -> JudgeReplayParams {
    JudgeReplayParams {
        cases: Some(V10.to_string()),
        ..Default::default()
    }
}

/// A run of `pack` over `cases`.
fn params_for(pack: &str, cases: &str) -> JudgeReplayParams {
    JudgeReplayParams {
        cases: Some(cases.to_string()),
        candidate: Some(pack.to_string()),
        ..Default::default()
    }
}

/// The set and the pack it is asked of.
fn set_of(pack_name: &str, text: &str) -> (CaseSet, std::sync::Arc<theseus_judge::Pack>) {
    let pack = theseus_judge::pack::by_name(pack_name).expect("the pack is embedded");
    (CaseSet::parse(text, &pack).unwrap(), pack)
}

/// The scripted answers: a case's `(option, confidence)` for one question, or its label at 0.9.
type Tweak<'a> = &'a dyn Fn(&str) -> Option<(&'static str, f64)>;

/// Scripts Jev to answer `question` of every case of `text` as `pack_name` asks it: the label at
/// 0.9, except where `tweak` says otherwise. The state the rule matches is the case's whole state
/// slice for that pack, so W11 and W14 (one message, two states) are told apart.
fn script(jev: &FakeJev, pack_name: &str, text: &str, question: &str, tweak: Tweak<'_>) {
    let (set, pack) = set_of(pack_name, text);
    for c in &set.cases {
        let state = route_cases::prepared(&pack, c).state.value().to_string();
        let (option, confidence) = match tweak(&c.id) {
            Some((o, conf)) => (o.to_string(), conf),
            None => (c.want.of(question).to_string(), 0.9),
        };
        jev.script_when(
            &state,
            None,
            &format!("{pack_name}/{question}"),
            Scripted::Choice { option, confidence },
        );
    }
}

fn nothing(_: &str) -> Option<(&'static str, f64)> {
    None
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_jev_that_answers_every_label_meets_the_bar() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    let c = &r.core;
    script(&jev, "route.v15", V10, "model", &nothing);
    let out: JudgeReplayResult = c.judge_replay(params(), "cli").await.unwrap();
    // No candidate was named: the file's own pack was asked.
    assert_eq!(out.candidate, "route.v15");
    assert_eq!(
        (out.set.as_str(), out.judgments, out.called),
        ("cases", 79, 79)
    );
    let cases = out.cases.expect("a cases replay's numbers");
    assert_eq!(cases.cases.len(), 79);
    assert_eq!(cases.asked, ["model"], "the model pack grades the model");
    // W14 is W11's message with `restricted_models = not_allowed`. The state no longer carries that fact
    // (issue 46), so the two are one state, and W14 takes W11's label (Sonnet since route.v13): every case
    // agrees.
    assert_eq!((cases.answered, cases.model_ok), (79, 79));
    let missed: Vec<&str> = (cases.cases.iter())
        .filter(|c| !c.model.agrees)
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(missed, Vec::<&str>::new());
    assert_eq!(
        (cases.must_total, cases.must_ok, cases.must_under_confirm),
        (13, 13, 0)
    );
    // Two bars, each a ratio of its own set: 64 of 79 (57 of 71 before the focus cases), and 11 of the 13 replayed musts.
    let bars: Vec<(&str, u32, u32, u32, bool)> = cases
        .bars
        .iter()
        .map(|b| (b.question.as_str(), b.ok, b.of, b.need, b.met))
        .collect();
    assert_eq!(
        bars,
        [("model", 79, 79, 64, true), ("must", 13, 13, 11, true)]
    );
    assert_eq!(cases.bar, Some(true));
    assert!(out.left_out.is_empty());
    // One call per case, each with its own message in the state.
    let seen = jev.seen();
    assert_eq!(seen.len(), 79);
    // The rows: a judge.call each and the run, all scoped to the pack's id.
    let rows: Vec<LedgerRow> = c
        .store
        .scope_after("judge.replay:route", 0)
        .unwrap()
        .iter()
        .filter_map(|r| r.decode().ok())
        .collect();
    let calls: Vec<&LedgerRow> = rows.iter().filter(|r| r.kind == "judge.call").collect();
    assert_eq!(calls.len(), 79);
    for row in &calls {
        assert_eq!(row.data["context"]["purpose"], "replay");
        assert_eq!(row.data["context"]["run"], out.id);
        assert!(row.data["context"]["case"].is_string());
    }
    assert_eq!(rows.iter().filter(|r| r.kind == "judge.replay").count(), 1);
}

/// The other three packs of the family are each replayed over their own labels, by name: the
/// model file's `effort` by `effort.v2`, and `work.v1` and `split.v1` over their own files,
/// each against a bar that is 80% of that file's own count, rounded up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn effort_work_and_split_are_each_replayed_over_their_own_labels() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    script(&jev, "effort.v2", V10, "effort", &nothing);
    script(&jev, "work.v1", WORK, "work", &nothing);
    script(&jev, "split.v1", SPLIT, "split", &nothing);
    for (pack, text, q, n, need) in [
        ("effort.v2", V10, "effort", 79, 64),
        ("work.v1", WORK, "work", 65, 52),
        ("split.v1", SPLIT, "split", 62, 50),
    ] {
        let out = r
            .core
            .judge_replay(params_for(pack, text), "cli")
            .await
            .unwrap();
        assert_eq!(out.candidate, pack);
        let cases = out.cases.unwrap();
        assert_eq!(cases.asked, [q], "{pack}");
        assert_eq!(cases.cases.len(), n, "{pack}");
        let bar = &cases.bars[0];
        assert_eq!(
            (bar.question.as_str(), bar.ok, bar.of, bar.need, bar.met),
            (q, n as u32, n as u32, need, true),
            "{pack}"
        );
        assert_eq!((cases.bars.len(), cases.bar), (1, Some(true)), "{pack}");
        assert_eq!(cases.under_effort + cases.under_work + cases.under_split, 0);
        // The two pins are the model file's: the effort run over it names them, work and split do not.
        assert_eq!(
            cases.held_elsewhere,
            if pack == "effort.v2" { 2 } else { 0 },
            "{pack}"
        );
    }
    // split.v1 is wired (in shadow), and a cases run still replays it: it names no incumbent.
    assert!(crate::judge::WIRED.iter().any(|(n, _)| *n == "split.v1"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_must_case_is_shown_with_jevs_option_and_confidence_and_the_must_bar_allows_two() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    // W26 (CVE triage, `must`, Opus since route.v13) goes to Fable at 0.71, and W8 (`must`, Opus since
    // route.v13) to Sonnet; W27 (biology) is under the confirm bar.
    script(&jev, "route.v15", V10, "model", &|id| match id {
        "W26" => Some(("fable", 0.71)),
        "W8" => Some(("sonnet", 0.9)),
        "W27" => Some(("sonnet", 0.55)),
        _ => None,
    });
    let out = r.core.judge_replay(params(), "cli").await.unwrap();
    let cases = out.cases.unwrap();
    let w26 = cases.cases.iter().find(|c| c.id == "W26").unwrap();
    assert!(w26.must && !w26.model.agrees);
    assert_eq!(
        (
            w26.model.want.as_str(),
            w26.model.got.as_str(),
            w26.model.confidence
        ),
        ("opus", "fable", 0.71)
    );
    // W8 is the other wrong must case.
    assert_eq!(
        (cases.model_ok, cases.must_ok, cases.must_total),
        (77, 11, 13)
    );
    // 11 of 13 musts is the 11 the bar needs: two wrong must cases do not fail the run.
    assert_eq!(cases.bar, Some(true));
    // W27 is right, but not sure enough to act; W27 is no `must` case.
    let w27 = cases.cases.iter().find(|c| c.id == "W27").unwrap();
    assert!(w27.model.agrees && !w27.must);
    assert_eq!(cases.must_under_confirm, 0);
}

/// theseus-mir9c: the replay grades what routing decides. A pick under a
/// question's `confirm` bar is that question's `no_match` (route.v10's `model`:
/// `parent`, the model the turn is already on, since the owner's one word of
/// 2026-11-07 16:46, theseus-ig13o; effort.v2's, as effort.v1's: `high`), the way the daemon's
/// `sure` reads it; the raw picks are counted beside. The grade is the pack's
/// own declared default, so the test reads that default off the pack and holds
/// the graded answer equal to it, beside the literal each is today. No case in
/// the cases file is labelled `parent`, so an under-bar `model` answer is a miss
/// however right the pick was (W18's `opus` below); `theseus-judge`'s
/// `tests_route_v10` says what that costs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pick_under_the_confirm_bar_is_graded_as_its_questions_no_match() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    script(&jev, "route.v15", V10, "model", &|id| match id {
        // W18 wants opus: a right opus under the bar runs `parent`, the model the
        // turn is already on, so it is a miss.
        "W18" => Some(("opus", 0.35)),
        // L2 wants haiku: haiku at the bar (0.40, route.v10's model bar) stands.
        "L2" => Some(("haiku", 0.40)),
        _ => None,
    });
    script(&jev, "effort.v2", V10, "effort", &|id| match id {
        // L2 wants low: a right `low` under the bar is `high`.
        "L2" => Some(("low", 0.55)),
        // L11 wants high: a `low` under the bar is `high`, which it wants.
        "L11" => Some(("low", 0.55)),
        _ => None,
    });
    let out = r.core.judge_replay(params(), "cli").await.unwrap();
    let cases = out.cases.unwrap();
    let get = |id: &str| cases.cases.iter().find(|c| c.id == id).unwrap();
    // A question's declared `no_match`, read off the embedded pack the replay was graded by.
    let declared = |pack: &str, question: &str| {
        theseus_judge::pack::by_name(pack)
            .expect("the pack is embedded")
            .question(question)
            .and_then(|q| q.no_match.clone())
    };
    let w18 = get("W18");
    assert_eq!(
        (
            w18.model.raw.as_str(),
            w18.model.got.as_str(),
            w18.model.sub_confirm,
            w18.model.confirm,
            w18.model.confidence
        ),
        ("opus", "parent", true, 0.40, 0.35)
    );
    // The graded answer is the pack's declared default, not a value that merely agrees with it.
    assert_eq!(
        declared("route.v15", "model").as_deref(),
        Some(w18.model.got.as_str())
    );
    assert!(!w18.model.agrees && w18.model.raw_agrees);
    // At the bar, nothing changes.
    let l2 = get("L2");
    assert!(!l2.model.sub_confirm && l2.model.agrees);
    // The model run: one lost (W18), one under the bar; the raw picks lose none.
    assert_eq!(
        (cases.model_ok, cases.raw_model_ok, cases.under_model),
        (78, 79, 1)
    );
    // W18 is a `must` case: its model fell, so a must case is wrong and under the bar.
    assert_eq!(
        (cases.must_ok, cases.must_total, cases.must_under_confirm),
        (12, 13, 1)
    );
    // The effort run, from the same file by the pack that asks it.
    let out = r
        .core
        .judge_replay(params_for("effort.v2", V10), "cli")
        .await
        .unwrap();
    let cases = out.cases.unwrap();
    let get = |id: &str| cases.cases.iter().find(|c| c.id == id).unwrap();
    let l2 = get("L2");
    assert_eq!(
        (
            l2.effort.raw.as_str(),
            l2.effort.got.as_str(),
            l2.effort.sub_confirm
        ),
        ("low", "high", true)
    );
    assert_eq!(
        declared("effort.v2", "effort").as_deref(),
        Some(l2.effort.got.as_str())
    );
    // effort.v2's levels are two rungs apart (low, high, max), so a miss between two of them is never close.
    assert!(!l2.effort.agrees && !l2.effort.close && l2.effort.raw_agrees);
    let l11 = get("L11");
    assert_eq!(
        (
            l11.effort.raw.as_str(),
            l11.effort.got.as_str(),
            l11.effort.sub_confirm
        ),
        ("low", "high", true)
    );
    assert!(l11.effort.agrees && !l11.effort.raw_agrees && !l11.effort.raw_close);
    // effort loses one (L2, exact and close alike); the raw picks lose L11's; two answers fell under
    // the bar.
    assert_eq!(
        (cases.effort_exact, cases.effort_close, cases.under_effort),
        (78, 78, 2)
    );
    // L2's raw `low` is right and L11's is two rungs off: the raw counts lose L11 alone (of 79).
    assert_eq!((cases.raw_effort_exact, cases.raw_effort_close), (78, 78));
    assert_eq!(cases.asked, ["effort"]);
    assert_eq!(cases.bar, Some(true));
}

/// `parent` is the stay: `routing::model::decide` keeps the turn on the model it is on. The replay
/// grades it by the case's `current_model`, resolved through the one option table: the file's warm
/// models are options there, a case with none has nothing to stay on, and W15 under the bar (Sonnet
/// at 0.33, as route.v12 answered it) stays on Sonnet, its label, so the must is met.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_replay_stays_where_decide_stays() {
    let (set, _) = set_of("route.v15", V10);
    let not_sonnet: Vec<(&str, Option<&str>)> = (set.cases.iter())
        .map(|c| (c.id.as_str(), super::replay_cases::stays(c)))
        .filter(|(_, s)| *s != Some("sonnet"))
        .collect();
    assert_eq!(
        not_sonnet,
        [
            ("W34", None),
            ("W35", None),
            ("W36", None),
            ("W37", None),
            ("W38", None),
            ("W42", Some("haiku")),
            ("W43", None),
            ("W45", None),
            ("W46", None),
            ("W47", None),
            ("W50", Some("opus")),
            ("W52", None),
            ("W53", None)
        ]
    );
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    script(&jev, "route.v15", V10, "model", &|id| match id {
        "W15" => Some(("sonnet", 0.33)),
        _ => None,
    });
    let out = r.core.judge_replay(params(), "cli").await.unwrap();
    let cases = out.cases.unwrap();
    let w15 = cases.cases.iter().find(|c| c.id == "W15").unwrap();
    assert_eq!(
        (
            w15.model.got.as_str(),
            w15.model.sub_confirm,
            w15.model.agrees
        ),
        ("parent", true, true)
    );
    assert!(w15.must);
    assert_eq!((cases.model_ok, cases.under_model), (79, 1));
    assert_eq!(
        (cases.must_ok, cases.must_total, cases.must_under_confirm),
        (13, 13, 1)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_refusals_send_nothing() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    let c = &r.core;
    // A recorded set, or --onto, beside the cases.
    for p in [
        JudgeReplayParams {
            report: Some("rpt_x".into()),
            ..params()
        },
        JudgeReplayParams {
            errors: true,
            ..params()
        },
        JudgeReplayParams {
            judgments: vec!["jdg_1".into()],
            ..params()
        },
        JudgeReplayParams {
            onto: true,
            ..params()
        },
    ] {
        let e = c.judge_replay(p, "cli").await.unwrap_err().to_string();
        assert!(
            e.contains("--cases") && e.contains("Nothing was sent"),
            "{e}"
        );
    }
    // The file is written for route.v14 (and so route.v10 to route.v13), not loop.v2.
    let e = c
        .judge_replay(
            JudgeReplayParams {
                candidate: Some("loop.v2".into()),
                ..params()
            },
            "cli",
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("wired") || e.contains("route.v15"), "{e}");
    // A broken file is refused with the loader's words.
    let e = c
        .judge_replay(
            JudgeReplayParams {
                cases: Some(V10.replacen("model = \"haiku\"", "model = \"glm\"", 1)),
                ..Default::default()
            },
            "cli",
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("glm"), "{e}");
    assert!(jev.seen().is_empty(), "a refused run sent a call");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_limit_under_the_estimate_refuses_the_run_before_any_call() {
    let jev = FakeJev::start().unwrap();
    let r = rig(texts(0), &jev, |c| c.judge.replay_limit_usd = 0.000_001);
    let e = r
        .core
        .judge_replay(params(), "cli")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("replay_limit_usd") && e.contains("nothing was sent"),
        "{e}"
    );
    assert!(jev.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_embedded_pack_is_replayed_by_its_cases_and_counted() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    let c = &r.core;
    script(&jev, "route.v15", V10, "model", &nothing);
    let out = c.judge_replay(params(), "cli").await.unwrap();
    // The positive counts, not only an Ok: a run that graded nothing is no pass.
    assert_eq!(
        (out.candidate.as_str(), out.judgments, out.called),
        ("route.v15", 79, 79)
    );
    let cases = out.cases.expect("a cases replay's numbers");
    assert_eq!((cases.cases.len(), cases.answered), (79, 79));
    assert_eq!(cases.bar, Some(true));
    assert_eq!(jev.seen().len(), 79);
    let rows = c.store.scope_after("judge.replay:route", 0).unwrap();
    let run = rows
        .iter()
        .filter_map(|r| r.decode::<LedgerRow>().ok())
        .filter(|r| r.kind == "judge.replay")
        .count();
    assert_eq!(run, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cases_file_with_no_cases_is_refused_not_passed() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    let c = &r.core;
    let header = V10.split("[[case]]").next().unwrap();
    let e = c
        .judge_replay(
            JudgeReplayParams {
                cases: Some(header.to_string()),
                ..Default::default()
            },
            "cli",
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("no cases"), "{e}");
    assert!(jev.seen().is_empty());
    assert!(c
        .store
        .scope_after("judge.replay:route", 0)
        .unwrap()
        .is_empty());
}

/// What `replay` refuses for a recorded set, `--cases` refuses too: a text
/// under an embedded version's name that is not the embedded text, wired or not
/// (theseus-8ouns, the review's finding 1). route.v10 was unwired when this was
/// written and is wired after the flip; the guard asks neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_text_that_takes_an_embedded_versions_name_is_refused_with_cases_wired_or_not() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    let c = &r.core;
    let (_, embedded) = theseus_judge::pack::EMBEDDED
        .iter()
        .find(|(n, _)| *n == "route.v15")
        .expect("route.v15 is embedded");
    let posing = format!("{embedded}\n# an edited text under route.v15's name\n");
    let e = c
        .judge_replay(
            JudgeReplayParams {
                pack_text: Some(posing),
                ..params()
            },
            "cli",
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("route.v15") && e.contains("under another text"),
        "{e}"
    );
    assert!(jev.seen().is_empty(), "a refused run sent a call");
    assert!(c
        .store
        .scope_after("judge.replay:route", 0)
        .unwrap()
        .is_empty());
}

/// The other side: the embedded text itself, handed over as `--pack-file`,
/// is the build's own version and replays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_embedded_text_as_a_pack_file_is_replayed_by_its_cases() {
    let jev = FakeJev::start().unwrap();
    let r = cases_rig(&jev);
    let c = &r.core;
    script(&jev, "route.v15", V10, "model", &nothing);
    let (_, embedded) = theseus_judge::pack::EMBEDDED
        .iter()
        .find(|(n, _)| *n == "route.v15")
        .expect("route.v15 is embedded");
    let out = c
        .judge_replay(
            JudgeReplayParams {
                pack_text: Some(embedded.to_string()),
                ..params()
            },
            "cli",
        )
        .await
        .unwrap();
    assert_eq!((out.judgments, out.called), (79, 79));
    assert_eq!(out.cases.expect("a cases replay's numbers").answered, 79);
}

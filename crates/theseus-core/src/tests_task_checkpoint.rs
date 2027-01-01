//! A running task's checkpoints (theseus-ypnxt.9): a task asks route.v8 about
//! its recent state at a loop boundary, and its model moves up, or back down
//! to its base, by routing's own rules. The rig is `tests_task_brief`'s (the
//! driver runs the tasks, a fake Jev answers the brief's class and each
//! checkpoint's, by the trigger line the checkpoint's text ends with), with a
//! provider that answers a script of loops, a little slowly, so a verdict
//! lands at a loop boundary.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_kernel::ExecState;

use crate::provider::{FakeProvider, Scripted};
use crate::routing::model::{OPUS, SONNET};
use crate::session::{SessionRecord, TargetRef};
use crate::test_support::until_event;
use crate::tests_route::{decided, mode, rig_parts, Rig};
use crate::tests_task_brief::{cli, params, BRIEF};
use crate::tests_tasks::exec;

/// A loop whose one tool call fails: a call with no input is invalid.
fn failing(n: usize) -> Scripted {
    Scripted::tools(
        &format!("Trying approach {n}."),
        &[(&format!("f{n}"), "text_diff", json!({}))],
    )
}

/// A loop whose one tool call works, and whose words are its own.
fn passing(n: usize) -> Scripted {
    Scripted::tools(
        &format!("Checking part {n}."),
        &[(
            &format!("p{n}"),
            "text_diff",
            json!({"a": "x\n", "b": "y\n"}),
        )],
    )
}

/// A script: `failing` loops, `passing` loops, then the report.
fn loops(failing_n: usize, passing_n: usize) -> Vec<Scripted> {
    let mut s: Vec<Scripted> = (0..failing_n).map(failing).collect();
    s.extend((0..passing_n).map(passing));
    s.push(Scripted::text("Done: the report."));
    s
}

/// The checkpoint's verdict when its text's last line holds `trigger`, in the
/// words of the class the old route pack asked: Jev's pick of the model that
/// class went to (route.v10 asks `model`, theseus-h66v4, row 6).
fn on_trigger(jev: &FakeJev, trigger: &str, class: &str) {
    let option = match class {
        "trivial" | "quick" => "haiku",
        "sophisticated" | "review" | "deep_coding" => "opus",
        _ => "sonnet",
    };
    on_trigger_pick(jev, trigger, option);
}

/// The checkpoint's verdict when its text's last line holds `trigger`: Jev's
/// pick of an option.
fn on_trigger_pick(jev: &FakeJev, trigger: &str, option: &str) {
    jev.script_when(
        trigger,
        None,
        "model",
        Jev::Choice {
            option: option.into(),
            confidence: 0.95,
        },
    );
}

/// Jev's pick of `option` for every ask that has no trigger of its own.
fn pick_baseline(jev: &FakeJev, option: &str) {
    jev.script(
        "model",
        Jev::Choice {
            option: option.into(),
            confidence: 0.95,
        },
    );
}

struct Task {
    rig: Rig,
    claude: Arc<FakeProvider>,
    jev: FakeJev,
}

/// [`task_with`] with the acting route pack asking `model` (theseus-ej6bj): Jev
/// decides each checkpoint, with no cap, base or step down.
async fn task_with_open(
    script: Vec<Scripted>,
    profile: Option<&str>,
    tweak: impl FnOnce(&mut crate::Config),
    verdicts: impl FnOnce(&FakeJev),
) -> Task {
    task_gated(script, profile, tweak, verdicts).await
}

/// A task from a Fable conversation whose brief is judged routine coding (the
/// rig's Haiku), running `script`, on a provider that takes 60 ms a loop.
async fn task_with(
    script: Vec<Scripted>,
    profile: Option<&str>,
    tweak: impl FnOnce(&mut crate::Config),
    verdicts: impl FnOnce(&FakeJev),
) -> Task {
    task_gated(script, profile, tweak, verdicts).await
}

async fn task_gated(
    script: Vec<Scripted>,
    profile: Option<&str>,
    tweak: impl FnOnce(&mut crate::Config),
    verdicts: impl FnOnce(&FakeJev),
) -> Task {
    let jev = FakeJev::start().unwrap();
    // The pack asks `model` and a verdict is a pick: the baseline is the cheap
    // one a routine brief starts on, as the class's was.
    pick_baseline(&jev, "haiku");
    verdicts(&jev);
    let claude = Arc::new(FakeProvider {
        delay_ms: 60,
        ..FakeProvider::scripted(script)
    });
    // A pick runs only where the provider's key is named (a placeholder is no
    // key, `Config::provider_without_key`): the open rule's picks must be able to run.
    let rig = task_rig(&jev, claude.clone(), |c| {
        c.name_every_provider_key();
        tweak(c);
    })
    .await;
    task_run(rig, jev, claude, profile).await
}

/// Everything `task_with` does before the task starts: the rig on `jev` and
/// `claude`, its driver running, and the home conversation on Fable.
async fn task_rig(
    jev: &FakeJev,
    claude: Arc<FakeProvider>,
    tweak: impl FnOnce(&mut crate::Config),
) -> Rig {
    task_rig_with(jev, claude, tweak, None).await
}

/// [`task_rig`] whose exits know `scrubber`'s values, every key named and its commands told, not asked.
async fn task_rig_knowing(
    jev: &FakeJev,
    claude: Arc<FakeProvider>,
    scrubber: Option<crate::scrub::Scrubber>,
) -> Rig {
    let tweak = |c: &mut crate::Config| {
        c.name_every_provider_key();
        c.policy.enforcement = crate::policy::Posture::Notify;
        c.tools.projects_dir = Some(std::env::temp_dir().to_string_lossy().into_owned());
    };
    task_rig_with(jev, claude, tweak, scrubber).await
}

async fn task_rig_with(
    jev: &FakeJev,
    claude: Arc<FakeProvider>,
    tweak: impl FnOnce(&mut crate::Config),
    scrubber: Option<crate::scrub::Scrubber>,
) -> Rig {
    let provider = claude.clone();
    let rig = rig_parts(
        Some(jev),
        4,
        |c| {
            tweak(c);
        },
        move |p| {
            p.providers.insert("anthropic".into(), provider);
            if let Some(s) = scrubber {
                p.scrubber = Arc::new(s);
            }
        },
    );
    rig.core.push.ensure(&rig.core).await.unwrap();
    tokio::spawn(crate::harness::drive(rig.core.clone()));
    let home = rig.core.home().unwrap();
    let (live, _) = rig.core.live_profile();
    let at = rig
        .core
        .runner
        .resolve_target(&live, Some("fable"), None, None)
        .unwrap();
    let mut rec: SessionRecord = rig
        .core
        .store
        .get_session(&home.session_id)
        .unwrap()
        .unwrap();
    rec.last_target = Some(TargetRef::from(&at));
    rig.core.store.put_session(&rec.session_id, &rec).unwrap();
    rig
}

/// The task, started on `rig` and run to the end of its first turn.
async fn task_run(
    rig: Rig,
    jev: FakeJev,
    claude: Arc<FakeProvider>,
    profile: Option<&str>,
) -> Task {
    let started = rig.core.task_start(&params(BRIEF, profile), cli()).unwrap();
    let id = started.session_id.replacen("ses_", "exe_", 1);
    // The task's first turn ends: the event the checks read, however long a starved host takes
    // (`tests_task_brief::run` waits the same way).
    until_event("the task's first turn", || {
        exec(&rig.core, &id).state == ExecState::Complete
    })
    .await;
    Task { rig, claude, jev }
}

impl Task {
    /// The model each loop's request went to, by its short name.
    fn models(&self) -> Vec<&'static str> {
        self.claude
            .requests()
            .iter()
            .map(|r| match r.model.as_str() {
                "claude-haiku-5-5" => "haiku",
                SONNET => "sonnet",
                OPUS => "opus",
                "claude-fable-5-2" => "fable",
                _ => "other",
            })
            .collect()
    }

    /// The checkpoints' `route.decided` rows, in order.
    fn checkpoints(&self) -> Vec<Value> {
        decided(&self.rig.core.store)
            .into_iter()
            .filter(|d| d["source"] == "task checkpoint")
            .collect()
    }
}

// A. What a task did before checkpoints, pinned.

/// A task started with a profile runs every loop on it, and the route pack is
/// asked nothing, whatever its loops do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pinned_task_runs_every_loop_on_its_profile_and_asks_nothing() {
    let t = task_with(
        loops(8, 0),
        Some("opus"),
        |_| {},
        |j| {
            on_trigger(j, "failing: ", "sophisticated");
        },
    )
    .await;
    assert_eq!(t.models(), ["opus"; 9]);
    assert_eq!(t.jev.connections(), 0, "a pinned task asks nothing");
    assert!(t.checkpoints().is_empty());
}

// B to E. The checkpoints and the rule.

/// Jev decides at each trigger (theseus-ej6bj, the owner: "I categorically
/// disagree with caps"): a task that recovers follows a cheaper verdict down at
/// once, as a dearer one took it up. There is no base to step back to, and no
/// second agreeing verdict to wait for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_task_follows_a_cheaper_verdict_down_at_once() {
    let t = task_with_open(
        loops(12, 0),
        None,
        |_| {},
        |j| {
            on_trigger_pick(j, "failing: 3 failed", "sonnet");
            on_trigger_pick(j, "failing: 7 failed", "haiku");
        },
    )
    .await;
    let rows = t.checkpoints();
    let seen: Vec<_> = rows
        .iter()
        .map(|d| {
            (
                d["reason"].as_str().unwrap().to_string(),
                d["switch"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        &seen[..2],
        [("verdict".to_string(), true), ("verdict".to_string(), true)],
        "{rows:?}"
    );
    let models = t.models();
    let up = models.iter().position(|m| *m == "sonnet").expect("up");
    let down = models.iter().rposition(|m| *m == "sonnet").expect("up") + 1;
    assert!(models[down..].iter().all(|m| *m == "haiku"), "{models:?}");
    assert!(down - up >= 3, "up for the loops between: {models:?}");
}

/// A task's brief asks the work question beside the model and the effort (theseus-h66v4.6 fix pass, F5), and a
/// checkpoint the model and the effort alone: nothing reads the work there (issue 176), nor the reply's shape at
/// either. The work label is what gives a turn the Deep tier, the coding
/// hint and the narrow reads; a task turn that never asked it got none of them, where route.v8's
/// `deep_coding` task brief got all three. A task's message is its parent's brief, so the split
/// question is not asked of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_task_asks_the_work_question_at_its_brief_and_not_at_a_checkpoint() {
    let t = task_with_open(
        loops(12, 0),
        None,
        |_| {},
        |j| {
            on_trigger_pick(j, "failing: 3 failed", "sonnet");
            on_trigger_pick(j, "failing: 7 failed", "haiku");
        },
    )
    .await;
    let asked = |q: &str| {
        t.jev
            .seen()
            .iter()
            .filter(|s| {
                s.body["questions"]
                    .as_object()
                    .is_some_and(|m| m.keys().any(|k| k == q))
            })
            .count()
    };
    let (model, effort, work) = (
        asked("route.v26/model"),
        asked("effort.v4/effort"),
        asked("work.v1/work"),
    );
    assert!(model >= 2, "the brief and a checkpoint at least: {model}");
    assert!(effort >= 2, "the effort beside the model: {effort}");
    assert_eq!(work, 1, "the work label at the brief alone");
    for shape in ["route.v26/tools", "route.v26/history"] {
        assert_eq!(asked(shape), 0, "{shape}");
    }
    assert_eq!(
        asked("split.v1/split"),
        0,
        "a task's message is no ask to divide"
    );
}

/// Nothing is a floor: a trivial verdict takes a task whose brief picked
/// Sonnet below it, to the profile the verdict names.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_cheap_verdict_takes_a_task_below_where_it_started() {
    let t = task_with_open(
        loops(8, 0),
        None,
        |_| {},
        |j| {
            pick_baseline(j, "sonnet");
            on_trigger_pick(j, "failing: ", "haiku");
        },
    )
    .await;
    let models = t.models();
    assert_eq!(models[0], "sonnet", "the brief's pick: {models:?}");
    assert_eq!(models.last(), Some(&"haiku"), "{models:?}");
    let rows = t.checkpoints();
    assert_eq!(
        (rows[0]["profile"].as_str(), rows[0]["switch"].as_bool()),
        (Some("haiku"), Some(true)),
        "{rows:?}"
    );
}

/// There is no cap on moves: `max_switches` is a retired key the loader reads
/// and ignores. Four verdicts that each name another profile make four moves,
/// up and down.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_task_has_no_cap_on_moves() {
    let t = task_with_open(
        loops(16, 0),
        None,
        |c| c.routing.task_checkpoints.max_switches = Some(1.into()),
        |j| {
            on_trigger_pick(j, "failing: 3 failed", "sonnet");
            on_trigger_pick(j, "failing: 7 failed", "opus");
            on_trigger_pick(j, "failing: 11 failed", "haiku");
            on_trigger_pick(j, "failing: 15 failed", "sonnet");
        },
    )
    .await;
    let rows = t.checkpoints();
    let reasons: Vec<_> = rows.iter().map(|d| d["reason"].as_str().unwrap()).collect();
    assert_eq!(reasons, ["verdict"; 4], "{rows:?}");
    let models = t.models();
    assert!(models.contains(&"opus"), "{models:?}");
    assert!(models.contains(&"haiku"), "{models:?}");
    assert_eq!(models.last(), Some(&"sonnet"), "{models:?}");
}

/// A conversation's turn the route placed has checkpoints too (theseus-a1wvq;
/// converted: before, its requests and frames were the same with checkpoints
/// on and off). Its loops fail, so it asks one, recorded as the turn's; the
/// verdict, `chat` again, keeps it where it is, so the requests to the model
/// are byte-identical, and only the checkpoint's own rows are added.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_turn_asks_a_checkpoint_and_stays_where_its_verdict_keeps_it() {
    async fn go(on: bool) -> (Vec<String>, usize) {
        let jev = FakeJev::start().unwrap();
        mode(&jev, "chat", 0.95);
        // A little slowly, so the verdict lands at a loop boundary.
        let claude = Arc::new(FakeProvider {
            delay_ms: 60,
            ..FakeProvider::scripted(loops(5, 0))
        });
        let provider = claude.clone();
        let rig = rig_parts(
            Some(&jev),
            1,
            move |c| c.routing.task_checkpoints.enabled = on,
            move |p| {
                p.providers.insert("anthropic".into(), provider);
            },
        );
        crate::tests_route::turn(&rig.core, None, "Please look into it.", None).await;
        let bodies = claude
            .requests()
            .iter()
            .map(|r| serde_json::to_string(r).unwrap())
            .collect();
        let asked = decided(&rig.core.store)
            .into_iter()
            .filter(|d| d["source"] == "turn checkpoint")
            .count();
        (bodies, asked)
    }
    let (on, off) = (go(true).await, go(false).await);
    assert_eq!(on.0.len(), 6);
    assert_eq!(on.0, off.0, "byte-identical requests");
    assert_eq!((on.1, off.1), (1, 0), "one checkpoint, the turn's");
}

/// The text a checkpoint sends is bounded whatever the task wrote.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_checkpoints_text_is_bounded_for_a_task_of_long_loops() {
    let long = "word ".repeat(300);
    let script: Vec<Scripted> = (0..12)
        .map(|n| {
            Scripted::tools(
                &format!("{long} {n}"),
                &[(&format!("f{n}"), "text_diff", json!({}))],
            )
        })
        .chain([Scripted::text("Done.")])
        .collect();
    let t = task_with(script, None, |_| {}, |j| on_trigger(j, "failing: ", "chat")).await;
    let body = t.jev.seen().last().unwrap().body.to_string();
    let at = body.find("Task: ").expect("the checkpoint's text");
    let end = body[at..]
        .find("in a row")
        .expect("the trigger line is kept")
        + at;
    let text = &body[at..end + "in a row".len()];
    let escapes = text.matches("\\n").count();
    assert!(
        (text.chars().count() - escapes)
            <= crate::routing::checkpoint::MAX_TOKENS * crate::routing::checkpoint::CHARS_PER_TOKEN,
        "{} characters",
        text.chars().count()
    );
}

// ---- Fable only where Opus failed, and the way back (build 324)

/// Jev's pick at the checkpoint whose text's last line holds `trigger`, as sure as `confidence`.
fn on_trigger_at(jev: &FakeJev, trigger: &str, option: &str, confidence: f64) {
    let option = option.into();
    jev.script_when(trigger, None, "model", Jev::Choice { option, confidence });
}

/// The live fault of 2026-12-31: work on Opus went to Fable at 0.51. A Fable pick under Fable's own bar is Opus's, so
/// the task stays there, and one that clears the bar still goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_on_opus_goes_to_fable_only_at_fables_own_bar() {
    for (confidence, to) in [(0.51, "opus"), (0.69, "opus"), (0.70, "fable")] {
        let t = task_with_open(
            loops(9, 0),
            None,
            |_| {},
            |j| {
                on_trigger_at(j, "failing: 3 failed", "opus", 0.9);
                on_trigger_at(j, "failing: 7 failed", "fable", confidence);
            },
        )
        .await;
        let models = t.models();
        assert_eq!(models.last(), Some(&to), "at {confidence}: {models:?}");
    }
}

/// The other half of it: once on Fable, answer after answer that was just unsure kept the task there. An
/// answer that is not Fable's name takes the task back to Opus; a Fable pick, however thin, keeps it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_on_fable_leaves_it_on_an_unsure_answer_and_stays_on_fables_name() {
    for (option, confidence, to) in [
        ("sonnet", 0.36, "opus"),
        ("parent", 0.8, "opus"),
        ("sonnet", 0.8, "sonnet"),
        ("fable", 0.45, "fable"),
    ] {
        let t = task_with_open(
            loops(9, 0),
            None,
            |_| {},
            |j| {
                on_trigger_at(j, "failing: 3 failed", "fable", 0.9);
                on_trigger_at(j, "failing: 7 failed", option, confidence);
            },
        )
        .await;
        let models = t.models();
        assert!(models.contains(&"fable"), "{option}: {models:?}");
        assert_eq!(
            models.last(),
            Some(&to),
            "{option} at {confidence}: {models:?}"
        );
    }
}

/// What the checkpoint tells Jev of silent work: the task's own order and not the harness's note before it, what each
/// loop called and how it ended, and which model ran them; never that nothing got on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_checkpoint_says_what_silent_loops_did() {
    let silent = |n: usize| {
        let input = json!({"a": "x\n", "b": "y\n"});
        Scripted::tools("", &[(&format!("p{n}"), "text_diff", input)])
    };
    let mut script: Vec<Scripted> = (0..9).map(silent).collect();
    script.push(Scripted::text("Done."));
    let t = task_with_open(script, None, |_| {}, |_| {}).await;
    let asked = (t.jev.seen().into_iter())
        .filter_map(|s| s.body["state"]["message"].as_str().map(str::to_string))
        .find(|m| m.contains("Now: "))
        .expect("a checkpoint");
    assert!(asked.starts_with(&format!("Task: {BRIEF}\n")), "{asked}");
    for said in [
        "- loop 7: (no words) — called text_diff: all ok; last line: ",
        "Ran by: Haiku for 8 loops (none with a failed call)\n",
        "Now: a routine look: 8 loops since a plan step was done or a new word said",
    ] {
        assert!(asked.contains(said), "{said:?} in {asked}");
    }
    assert!(!asked.contains("no progress"), "{asked}");
}

/// A known value of more than one line never leaves in part: a result is masked whole before its last line, or its
/// first failed one, is taken. The value is invented.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_checkpoint_takes_no_line_out_of_a_known_value() {
    const V: &str = "harbour-part-one\nharbour-part-two";
    let says = |n: usize| {
        let input = json!({"argv": ["printf", V]});
        Scripted::tools("", &[(&format!("p{n}"), "proc_run", input)])
    };
    let mut script: Vec<Scripted> = (0..9).map(says).collect();
    script.push(Scripted::text("Done."));
    let jev = FakeJev::start().unwrap();
    pick_baseline(&jev, "haiku");
    let claude = Arc::new(FakeProvider {
        delay_ms: 60,
        ..FakeProvider::scripted(script)
    });
    let known = crate::scrub::Scrubber::with_values(vec![(V.into(), "harbour".into())]);
    let rig = task_rig_knowing(&jev, claude.clone(), Some(known)).await;
    let t = task_run(rig, jev, claude, None).await;
    let asked = (t.jev.seen().into_iter())
        .filter_map(|s| s.body["state"]["message"].as_str().map(str::to_string))
        .find(|m| m.contains("Now: "))
        .expect("a checkpoint");
    assert!(
        asked.contains("called proc_run: all ok; last line: "),
        "{asked}"
    );
    assert!(!asked.contains("harbour-part"), "{asked}");
}

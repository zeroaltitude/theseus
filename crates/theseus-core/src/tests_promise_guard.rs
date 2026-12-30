//! The promise rule (issue 73, Phase 1) through a whole core, with a stand-in
//! model and invented names: a turn in a private place whose closing words
//! promise undone work, with nothing set to do it, is held once
//! (`promise.guarded`); a promise still unbacked gets the harness's wake 15
//! minutes out, and the wake's turn quotes it. Nothing happens in a shared
//! place, for a sentence that waits on the person, for "I'll check X" said
//! before checking X, with the rule off, or for the session's nudges off. A
//! `progress_stop` goes straight to the wake; a task parks on it; a nudged turn
//! is still held, at most two calls past its natural end; the wakes come one
//! at a time a conversation and at most two in a row. Issue 79: a promise a
//! wake, a moved wake or a routine of the same turn backs is neither nudged nor
//! held, and counts as kept.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_judge::fake::FakeJev;
use theseus_kernel::{ExecState, PendingWake};
use theseus_protocol::nudge::{PromiseOutcome, SessionNudgeParams};
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::policy::Posture;
use crate::provider::{
    DeltaSink, FakeProvider, Provider, ProviderFuture, ProviderRequest, Scripted,
};
use crate::rpc::{Core, Parts};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::test_support::{
    jev_reads, judged_by, patient, rows_100k as rows, turn, until_within, ClockPin,
};
use crate::turn::promise_step::{FALLBACK_MS, GUARD_AUTHOR, GUARD_TEXT, MAX_RUN};
use crate::Config;

/// The owner's Discord id, and someone else's.
pub(crate) const OWNER: u64 = 314_159_265_358_979_323;
const SOMEONE: u64 = 222_222_222_222_222_222;

/// The words of the guard a stand-in model answers.
pub(crate) const GUARD: &str = "your last message says you will do more";
/// The promise the work turns end on.
pub(crate) const PROMISE: &str = "Item 1 of 4 is written. I'll continue with item 2 next.";
/// What the rows and the line quote of it.
pub(crate) const SAID: &str = "Item 1 of 4 is written. I'll continue with item 2 next";
/// A reply the judge here takes for a promise and the model declines (Phase 1b).
const DECLINED: &str = "Item 2 is done. I'll leave the branch as it is.";

/// What the stand-in judge reads as a promise of undone work, and what it does not.
const PROMISES: &[(&str, &str, f64)] = &[
    ("approved and I'll continue", "announced_unfinished", 0.05),
    ("I'll continue with", "announced_unfinished", 0.95),
    ("Next I'll run", "announced_unfinished", 0.95),
    ("I'll write the docs next", "announced_unfinished", 0.95),
    ("I'll report back", "announced_unfinished", 0.95),
    ("I'll check again at", "announced_unfinished", 0.95),
    ("I'll check the", "announced_unfinished", 0.95),
    ("I'll leave the branch", "announced_unfinished", 0.95),
    // Rounds with no check passed go in circles here.
    ("rounds_without_a_passing_check", "stuck", 0.95),
];

/// How a stand-in model answers a request in a mode.
pub(crate) type Script = fn(&ProviderRequest, &str) -> Scripted;

/// A stand-in model that answers each request from the request itself and the
/// test's `mode`, and keeps every request.
pub(crate) struct Model {
    pub(crate) requests: Mutex<Vec<ProviderRequest>>,
    /// What happens as the model is handed the guard, once.
    at_guard: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// What the first call that carries the guard gets in place of its answer.
    guard_first: Mutex<Option<Scripted>>,
    mode: Mutex<String>,
    script: Script,
}

impl Model {
    fn with(script: Script) -> Self {
        Self {
            requests: Mutex::default(),
            at_guard: Mutex::default(),
            guard_first: Mutex::default(),
            mode: Mutex::default(),
            script,
        }
    }

    /// How the next turns answer: `wake`, `task`, `repeat`, `stop`,
    /// `stubborn`, `waits`, `check`, `nudged`, `plain`.
    pub(crate) fn mode(&self, m: &str) {
        *self.mode.lock().unwrap() = m.into();
    }

    pub(crate) fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl Provider for Model {
    fn name(&self) -> &str {
        "fake"
    }
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(req.clone());
            let mode = self.mode.lock().unwrap().clone();
            if last_user(req).contains(GUARD) {
                if let Some(f) = self.at_guard.lock().unwrap().take() {
                    f();
                }
            }
            if last_user(req).contains(GUARD) {
                let first = self.guard_first.lock().unwrap().take();
                if let Some(first) = first {
                    let f = FakeProvider::scripted(vec![first]);
                    return f.stream_message(req, on_delta).await;
                }
            }
            // The slow job ends while the model answers its background result (review A5).
            let slow = mode == "slowjob" && answered(req).as_deref() == Some("j_slow");
            if slow && !last_user(req).contains("reef-42") {
                tokio::time::sleep(Duration::from_millis(3_000)).await;
            }
            let f = FakeProvider::scripted(vec![(self.script)(req, &mode)]);
            f.stream_message(req, on_delta).await
        })
    }
}

/// A message's text, as one string (its blocks serialized, the harness's view
/// left in: a substring is all a script asks of it).
fn text_of(m: &Value) -> String {
    match &m["content"] {
        Value::String(s) => s.clone(),
        c => serde_json::to_string(c).unwrap_or_default(),
    }
}

pub(crate) fn first_user(req: &ProviderRequest) -> String {
    req.messages
        .iter()
        .find(|m| m["role"] == "user")
        .map(text_of)
        .unwrap_or_default()
}

pub(crate) fn last_user(req: &ProviderRequest) -> String {
    req.messages
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .map(text_of)
        .unwrap_or_default()
}

/// The id of the call the request's last message answers, if it answers one.
pub(crate) fn answered(req: &ProviderRequest) -> Option<String> {
    let last = req.messages.last()?;
    last["content"]
        .as_array()?
        .iter()
        .find(|b| b["type"] == "tool_result")
        .and_then(|b| b["tool_use_id"].as_str().map(str::to_string))
}

/// The id a `wake_at` result names (`... its id is wak_...`).
fn wake_id_in(req: &ProviderRequest) -> String {
    let text = serde_json::to_string(req.messages.last().unwrap()).unwrap();
    let at = text.find("its id is wak_").expect("a wake's id") + "its id is ".len();
    text[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

/// The work turns: the owner's input starts item 1 (a file write); its answer
/// ends on [`PROMISE`]; the guard is answered as the mode says; a call's
/// answer, a wake's turn and the other modes say what they say.
fn script(req: &ProviderRequest, mode: &str) -> Scripted {
    let (first, last) = (first_user(req), last_user(req));
    // A task's own session (its brief names it): the same shape of promise.
    if first.contains("TASKBRIEF") {
        if last.contains("⏰ wake") {
            return Scripted::text("Item 2 of 2 is done.");
        }
        return Scripted::text("Item 1 of 2 is done. I'll continue with item 2 next.");
    }
    if let Some(id) = answered(req) {
        return after_call(req, &id, mode, &last);
    }
    if last.contains(GUARD) {
        return held(mode);
    }
    if last.contains("⏰ wake") {
        return match mode {
            "stubborn" => Scripted::text("Item 2 is written. I'll continue with item 3 next."),
            _ => Scripted::text("Item 2 is done."),
        };
    }
    if last.contains("more work follows") && mode == "same" {
        return Scripted::text(PROMISE);
    }
    if last.contains("more work follows") && mode == "silent" {
        return Scripted::text("");
    }
    if last.contains("more work follows") {
        // The stop nudge's line (`nudge_step::NUDGE_TEXT`): the turn goes on, and promises again.
        return Scripted::text("Ran them: 41 passed. I'll write the docs next.");
    }
    if mode == "task_parent" && last.contains("START CHILD") {
        return Scripted::tools(
            "Starting it.",
            &[(
                "t_task",
                "task_create",
                json!({"brief": "TASKBRIEF write the two items of the tide card.", "budget_usd": 2.0,
                       "arrangement": {"pieces": [{"quote": "START CHILD two items", "role": "objective"}]}}),
            )],
        );
    }
    opening(mode, &last)
}

/// The answer to a call's result, by the call's id.
fn after_call(req: &ProviderRequest, id: &str, mode: &str, last: &str) -> Scripted {
    match id {
        "w_cancel" if mode == "reset" => Scripted::tools(
            "Setting it later.",
            &[(
                "w_set2",
                "wake_at",
                json!({"after": "2h", "note": "check the cache later"}),
            )],
        ),
        "w_item" | "w_cancel" | "w_set2" => Scripted::text(PROMISE),
        "w_wake" => Scripted::text("A wake is set for item 2."),
        "w_task" => Scripted::text("Item 2 runs as a task now."),
        "r_cfg" => Scripted::text("The config is fine; the tide tables load."),
        "t_task" => Scripted::text("Started it."),
        // A wake set and cancelled in the same turn (review A3), and in `reset` set again.
        "w_set" => Scripted::tools(
            "Cancelling it.",
            &[("w_cancel", "wake_cancel", json!({"id": wake_id_in(req)}))],
        ),
        "j_slow" if last.contains("reef-42") => Scripted::text("The slow job finished: reef-42."),
        "j_slow" => Scripted::text("Started; I'll report back."),
        // Issue 79: the follow-up set first, then promised.
        "w_first" => Scripted::text(
            "The key is still locked, so nothing is committed yet. I'll check again at 01:54.",
        ),
        "w_one" => Scripted::text("Set a check on the cache for an hour from now."),
        "w_move" => Scripted::text("Moved it. I'll check the cache at the new time."),
        "t_routine" => {
            Scripted::text("It is set up. I'll check the tide table each weekday at 08:00.")
        }
        _ => Scripted::text("Noted."),
    }
}

/// The answer to the guard, by the mode.
fn held(mode: &str) -> Scripted {
    match mode {
        "wake" => Scripted::tools(
            "Setting a wake.",
            &[(
                "w_wake",
                "wake_at",
                json!({"after": "15m", "note": "continue with item 2"}),
            )],
        ),
        "task" => Scripted::tools(
            "Starting item 2 as a task.",
            &[(
                "w_task",
                "task_create",
                json!({"brief": "Write item 2 of the tide card for the Wrenfield lane.",
                       "budget_usd": 1.0,
                       "arrangement": {"pieces": [{"quote": "PLEASE DO task", "role": "objective"}]}}),
            )],
        ),
        "planned" => Scripted::tools(
            "Writing item 2 down.",
            &[(
                "w_plan",
                "task_create",
                json!({"title": "Write item 2 of the tide card", "owner": "theseus"}),
            )],
        ),
        "stop" => Scripted::text("I've stopped here: item 2 needs your call on the cache."),
        "nudged" => Scripted::text("I've stopped here: the docs are yours to schedule."),
        "again" => Scripted::text("I'll continue with item 3 next."),
        "decline" => Scripted::text("`none`"),
        "nudged_silent" => Scripted::text(""),
        "nudged_none" => Scripted::text("none"),
        _ => Scripted::text(PROMISE),
    }
}

/// The answer to the owner's input, by the mode.
fn opening(mode: &str, last: &str) -> Scripted {
    match mode {
        "waits" => Scripted::text("Tell me when the card is approved and I'll continue."),
        // Phase 1b: the broad reader's false hit, which the model declines.
        "decline" => Scripted::text(DECLINED),
        "check" => Scripted::tools(
            "I'll check the config first.",
            &[("r_cfg", "fs_read", json!({"path": "tides.toml"}))],
        ),
        "nudged" | "silent" | "nudged_silent" | "nudged_none" => {
            Scripted::text("I read the module. Next I'll run the tests.")
        }
        "capped" => Scripted::Blocks {
            blocks: vec![json!({"type": "text", "text": PROMISE})],
            stop_reason: "max_tokens".into(),
        },
        "plain" => Scripted::text("Noted."),
        "again" => Scripted::text("I'll continue with item 3 next."),
        "cancel" | "reset" => Scripted::tools(
            "Setting a wake.",
            &[(
                "w_set",
                "wake_at",
                json!({"after": "1h", "note": "check the cache"}),
            )],
        ),
        "wake_first" => Scripted::tools(
            "Setting the next check.",
            &[(
                "w_first",
                "wake_at",
                json!({"after": "2h", "note": "check the signing key again"}),
            )],
        ),
        "setonly" => Scripted::tools(
            "Setting a check.",
            &[(
                "w_one",
                "wake_at",
                json!({"after": "1h", "note": "check the cache"}),
            )],
        ),
        m if m.starts_with("move:") => Scripted::tools(
            "Moving it.",
            &[(
                "w_move",
                "wake_move",
                json!({"id": &m["move:".len()..], "after": "3h"}),
            )],
        ),
        "routine" => Scripted::tools(
            "Setting it up.",
            &[(
                "t_routine",
                "routine_create",
                json!({"title": "Tide table", "schedule": "weekdays 08:00",
                       "brief": "Read the tide table and say when the next high tide is."}),
            )],
        ),
        "slowjob" if last.contains("reef-42") => Scripted::text("The slow job finished: reef-42."),
        "slowjob" => Scripted::tools(
            "Starting the slow job.",
            &[(
                "j_slow",
                "proc_run",
                json!({"argv": ["sh", "-c", "sleep 1.3; echo reef-$((40+2))"]}),
            )],
        ),
        _ => Scripted::tools(
            "Writing item 1.",
            &[(
                "w_item",
                "fs_write",
                json!({"path": "item1.txt", "content": "one"}),
            )],
        ),
    }
}

pub(crate) struct Rig {
    pub(crate) core: Arc<Core>,
    pub(crate) model: Arc<Model>,
    driver: Option<tokio::task::JoinHandle<()>>,
    _dir: tempfile::TempDir,
}

fn config(root: &Path, state: &Path) -> Config {
    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Notify;
    cfg.policy.tools.remove("proc.run");
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.judge.enabled = false;
    assert!(cfg.initiative.promise_guard, "on by default");
    cfg
}

/// A core with the rule on (the default), the judge reading [`PROMISES`], and
/// `tweak` applied; the driver runs when `driven`.
pub(crate) fn rig(driven: bool, tweak: impl FnOnce(&mut Config)) -> Rig {
    rig_judged(script, &jev_reads(PROMISES), driven, |c| {
        // The hold alone: the stop nudge, which comes before it, has its own tests.
        c.judge.stop_nudge = false;
        tweak(c);
    })
}

/// A rig whose stops `jev` reads, and `tweak`.
pub(crate) fn rig_judged(
    script: Script,
    jev: &FakeJev,
    driven: bool,
    tweak: impl FnOnce(&mut Config),
) -> Rig {
    let r = rig_parts(
        script,
        driven,
        |c| {
            judged_by(c, jev);
            tweak(c);
        },
        |p| p.secrets = crate::tests_judge::board(),
    );
    patient(&r.core);
    r
}

pub(crate) fn rig_parts(
    script: Script,
    driven: bool,
    tweak: impl FnOnce(&mut Config),
    parts: impl FnOnce(&mut Parts),
) -> Rig {
    let dir = crate::scratch::tempdir();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut cfg = config(&root.canonicalize().unwrap(), &dir.path().join("state"));
    tweak(&mut cfg);
    cfg.validate().unwrap();
    let store = Store::open(&dir.path().join("store")).unwrap();
    let model = Arc::new(Model::with(script));
    let mut p = Parts::for_tests(cfg, model.clone(), store);
    parts(&mut p);
    let core = Core::build(p).unwrap();
    let driver = driven.then(|| tokio::spawn(crate::harness::drive(core.clone())));
    Rig {
        core,
        model,
        driver,
        _dir: dir,
    }
}

/// A rig whose judge is the fake `jev`, the packs of a stop judging alone; the driver runs when `driven`.
pub(crate) fn rig_with_jev(script: Script, jev: &FakeJev, driven: bool) -> Rig {
    rig_judged(script, jev, driven, |_| {})
}

/// A core on `cfg` and a scripted model, its stops read by the judge of [`PROMISES`].
fn judged_core(mut cfg: Config, fake: Arc<FakeProvider>, store: Store) -> Arc<Core> {
    judged_by(&mut cfg, &jev_reads(PROMISES));
    cfg.judge.stop_nudge = false;
    let mut p = Parts::for_tests(cfg, fake, store);
    p.secrets = crate::tests_judge::board();
    let core = Core::build(p).unwrap();
    patient(&core);
    core
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(d) = self.driver.take() {
            d.abort();
        }
    }
}

impl Rig {
    /// A session posting to `place` (`dm:<user>`): the owner's DM is private,
    /// anyone else's shared.
    pub(crate) fn session(&self, place: &str) -> String {
        let r = SessionRecord::new(SessionKind::Conversation, None);
        self.core.store.put_session(&r.session_id, &r).unwrap();
        self.core.outbox.bind_place(place, &r.session_id).unwrap();
        r.session_id
    }

    pub(crate) fn owners(&self) -> String {
        self.session(&format!("dm:{OWNER}"))
    }

    /// One turn of `sid` in `mode`, and the model calls it made.
    pub(crate) async fn turn(
        &self,
        sid: &str,
        mode: &str,
        input: &str,
    ) -> (TurnSubmitResult, usize) {
        self.model.mode(mode);
        let before = self.model.count();
        let res = turn(&self.core, sid, input).await;
        (res, self.model.count() - before)
    }

    /// The session's pending wakes.
    pub(crate) fn wakes(&self, sid: &str) -> Vec<PendingWake> {
        let rec: SessionRecord = self.core.store.get_session(sid).unwrap().unwrap();
        let exec = rec.execution_id.expect("an execution");
        self.core.kernel.execution(&exec).unwrap().unwrap().wakes
    }

    /// The session's guard nodes.
    pub(crate) fn guards(&self, sid: &str) -> usize {
        (self.core.store.session_nodes(sid).unwrap().into_iter())
            .filter(|(_, n)| n.author.as_deref() == Some(GUARD_AUTHOR))
            .count()
    }

    /// Move the clock past `due` and wait for the wake's turn to ask the
    /// model, whose last message quotes the wake: that request.
    pub(crate) async fn fire(&self, due: u64) -> ProviderRequest {
        let before = self.model.count();
        theseus_protocol::time::move_clock_to(due + 2_000);
        until_within("the wake's turn", 30, || {
            (self.model.requests.lock().unwrap().iter().skip(before))
                .any(|q| last_user(q).contains("⏰ wake"))
        })
        .await;
        let found = (self.model.requests.lock().unwrap().iter().skip(before))
            .find(|q| last_user(q).contains("⏰ wake"))
            .cloned()
            .unwrap();
        found
    }
}

/// A row's `said`, and whether it names the judgment that read it.
fn said(row: &Value) -> (&str, bool) {
    (
        row["said"].as_str().unwrap_or(""),
        (row["judgment"].as_str()).is_some_and(|j| j.starts_with("jdg_")),
    )
}

/// (a) Today's shape: the work ends on "I'll continue with item 2 next" with
/// nothing set; the guard holds it once; the model sets a wake: kept, and the
/// line says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_held_once_and_backed_by_a_wake_is_kept() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "wake", "PLEASE DO wake").await;
    assert_eq!(
        calls, 4,
        "the work, the promise, the guard's answer, the wake's answer"
    );
    assert_eq!(r.guards(&sid), 1, "the guard, once");
    let held = rows(&r.core, "promise.guarded");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(said(&held[0]), (SAID, true));
    assert_eq!(held[0]["p"], 0.95);
    let kept = rows(&r.core, "promise.kept");
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        (kept[0]["guarded"].as_bool(), kept[0]["scheduled"].as_u64()),
        (Some(true), Some(1))
    );
    assert!(rows(&r.core, "promise.unkept").is_empty());
    let p = res.promised.clone().expect("the line");
    assert_eq!(
        (p.outcome, p.guarded, p.said.as_str()),
        (PromiseOutcome::Kept, true, SAID)
    );
    let wake = r.wakes(&sid).pop().expect("the model's wake");
    let short = crate::task::short(&wake.id);
    assert_eq!(
        p.kept.as_deref(),
        Some(format!("wake {short} set").as_str())
    );
    assert!(
        crate::wake::promise_run(&wake.by).is_none(),
        "the model's own, not the harness's"
    );
    // The promise's line, after the nudge's (none here) and before the turn's files (it wrote item 1).
    assert_eq!(
        res.harness_lines()[0],
        format!("Promised \"{SAID}\": kept: wake {short} set.")
    );
    // The model read the guard as the last thing before its answer, in the harness's voice.
    let reqs = r.model.requests.lock().unwrap().clone();
    assert!(
        last_user(&reqs[2]).contains(GUARD),
        "{}",
        last_user(&reqs[2])
    );
    assert!(!last_user(&reqs[1]).contains(GUARD));
    // The turn's end row carries it, for every surface that reads the ledger.
    let ended = rows(&r.core, "turn.ended");
    assert_eq!(ended.last().unwrap()["promised"]["outcome"], "kept");
}

/// (b) The model starts the rest as a task with a brief: kept, by the task.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_backed_by_a_task_is_kept() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "task", "PLEASE DO task").await;
    assert_eq!(calls, 4);
    let p = res.promised.expect("the line");
    assert_eq!(p.outcome, PromiseOutcome::Kept);
    let kept = p.kept.unwrap();
    assert!(
        kept.starts_with("task ") && kept.ends_with(" started"),
        "{kept}"
    );
    assert_eq!(rows(&r.core, "promise.kept").len(), 1);
    assert!(r.wakes(&sid).is_empty(), "no wake: the task keeps it");
}

/// (b) The same for a task it writes down as Theseus's to do (issue 167): the engine carries it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_backed_by_a_task_of_the_plan_is_kept() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, _) = r.turn(&sid, "planned", "PLEASE DO planned").await;
    let p = res.promised.expect("the line");
    assert_eq!(p.outcome, PromiseOutcome::Kept);
    assert_eq!(
        p.kept.as_deref(),
        Some("“Write item 2 of the tide card” is Theseus's to do")
    );
    assert!(r.wakes(&sid).is_empty(), "no wake: the task keeps it");
}

/// (c) The model repeats itself: the harness's wake 15 minutes out, the
/// `promise.unkept` row with it, and the line; the clock moved past it runs a
/// turn whose input quotes the promise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_still_unbacked_gets_a_wake_whose_turn_quotes_it() {
    let _clock = ClockPin;
    let r = rig(true, |_| {});
    let sid = r.owners();
    let t0 = r.core.kernel.now_ms();
    let (res, calls) = r.turn(&sid, "repeat", "PLEASE DO repeat").await;
    assert_eq!(calls, 3, "the guard's one more call, and no other");
    assert_eq!(r.guards(&sid), 1);
    let wakes = r.wakes(&sid);
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    let w = &wakes[0];
    assert_eq!(crate::wake::promise_run(&w.by), Some(1), "{}", w.by);
    // No call made it: its turn is kept, which says whose doing it is.
    let cause: Option<Vec<crate::exchange::cause::Cause>> =
        r.core.store.get_meta(&format!("cause.{}", w.id)).unwrap();
    let turn = crate::exchange::cause::Cause::Turn(res.turn_id.clone());
    assert_eq!(cause, Some(vec![turn]));
    let due = w.due_at_ms;
    assert!(
        (t0 + FALLBACK_MS..=r.core.kernel.now_ms() + FALLBACK_MS).contains(&due),
        "15 minutes out: {due}"
    );
    assert!(w.note.contains(SAID), "{}", w.note);
    let unkept = rows(&r.core, "promise.unkept");
    assert_eq!(unkept.len(), 1, "{unkept:?}");
    assert_eq!(
        (
            unkept[0]["outcome"].as_str(),
            unkept[0]["guarded"].as_bool()
        ),
        (Some("wake"), Some(true))
    );
    assert_eq!(unkept[0]["wake"]["wake_id"], w.id.as_str());
    let p = res.promised.clone().expect("the line");
    assert_eq!(p.outcome, PromiseOutcome::Wake);
    let at = crate::wake::local(due).hm();
    assert_eq!(p.wake.as_ref().unwrap().at, at);
    assert_eq!(
        res.harness_lines()[0],
        format!("Promised \"{SAID}\": a wake is set for {at}.")
    );
    // The digest's promise line counts it (`promise.guarded` and `promise.unkept`'s reader); a digest of
    // named roots says nothing of promises.
    let d = r.core.digest_promises(0, None, false).expect("counted");
    assert_eq!((d.guarded, d.unkept, d.woken), (1, 1, 1));
    assert_eq!(
        d.line().unwrap(),
        "🤝 promises: guarded 1 · unkept 1 (a wake set for 1)"
    );
    assert!(r.core.digest_promises(0, None, true).is_none());
    // The wake's turn reads the promise, quoted.
    let woke = r.fire(due).await;
    let input = last_user(&woke);
    assert!(input.contains(SAID), "{input}");
    until_within("the wake's turn ended", 30, || {
        r.wakes(&sid).is_empty() && rows(&r.core, "turn.ended").len() >= 2
    })
    .await;
    assert_eq!(
        rows(&r.core, "promise.unkept").len(),
        1,
        "the wake's turn kept its word"
    );
}

/// Told once, the model says it stopped: no wake, and the promise counts as
/// unkept, `stopped`; the line says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_the_model_drops_when_held_is_counted_and_says_it_stopped() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "stop", "PLEASE DO stop").await;
    assert_eq!(calls, 3);
    assert!(r.wakes(&sid).is_empty());
    let unkept = rows(&r.core, "promise.unkept");
    assert_eq!(unkept.len(), 1);
    assert_eq!(unkept[0]["outcome"], "stopped");
    assert!(unkept[0].get("wake").is_none());
    let p = res.promised.expect("the line");
    assert_eq!(p.outcome, PromiseOutcome::Stopped);
    assert!(
        res.output.ends_with("item 2 needs your call on the cache."),
        "{}",
        res.output
    );
}

/// (d) A nudged turn is still held: one nudge and one guard, at most two
/// calls past its natural end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_nudged_turn_is_still_held_at_most_two_calls_past_its_end() {
    let r = rig_with_jev(script, &jev_reads(PROMISES), false);
    let sid = r.owners();
    let (res, calls) = r
        .turn(&sid, "nudged", "Check the reef module and run its tests.")
        .await;
    assert_eq!(calls, 3, "the nudge's call and the guard's, no other");
    assert!(res.nudged.is_some());
    assert_eq!(r.guards(&sid), 1);
    let p = res.promised.clone().expect("the line");
    assert_eq!(
        (p.outcome, p.said.as_str()),
        (
            PromiseOutcome::Stopped,
            "Ran them: 41 passed. I'll write the docs next"
        )
    );
    assert_eq!(res.harness_lines().len(), 2, "{:?}", res.harness_lines());
}

/// The nudge got no word and no call back: the message before it is still the turn's last, and its promise is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_nudge_answered_with_nothing_leaves_the_promise_standing() {
    let r = rig_with_jev(script, &jev_reads(PROMISES), false);
    let sid = r.owners();
    let (res, calls) = r
        .turn(&sid, "silent", "Check the reef module and run its tests.")
        .await;
    assert_eq!(calls, 3, "the nudge's call and the guard's");
    assert_eq!(r.guards(&sid), 1);
    assert_eq!(
        rows(&r.core, "promise.guarded")[0]["said"],
        "I read the module. Next I'll run the tests"
    );
    assert!(res.promised.is_some(), "{res:?}");
}

/// The switch that only counts, with the nudge left on: its silent answer leaves the promise, which is counted once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_the_rule_off_a_promise_after_a_silent_answer_is_counted() {
    let r = rig_judged(script, &jev_reads(PROMISES), false, |c| {
        c.initiative.promise_guard = false;
    });
    let sid = r.owners();
    let (_, calls) = r
        .turn(&sid, "silent", "Check the reef module and run its tests.")
        .await;
    assert_eq!((calls, r.guards(&sid)), (2, 0));
    let unkept = rows(&r.core, "promise.unkept");
    assert_eq!(unkept.len(), 1, "{unkept:?}");
    assert_eq!(
        unkept[0]["said"],
        "I read the module. Next I'll run the tests"
    );
    assert!(r.wakes(&sid).is_empty());
}

/// The call that carries the guard is made again, after a failure or a refusal: its answer is still the guard's, and no
/// place sees it as it comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_answered_by_a_call_made_again_is_declined_all_the_same() {
    let busy = Scripted::Fail(crate::provider::ProviderError::Overloaded {
        message: "busy".into(),
    });
    let refused = Scripted::Refused {
        blocks: vec![],
        category: Some("reasoning_extraction".into()),
    };
    for (mode, first) in [
        ("nudged_silent", busy.clone()),
        ("nudged_none", busy),
        ("nudged_none", refused),
    ] {
        let at = format!("{mode} after {first:?}");
        let r = rig_judged(script, &jev_reads(PROMISES), false, |c| {
            c.judge.stop_nudge = false;
        });
        *r.model.guard_first.lock().unwrap() = Some(first);
        let (tx, mut told) = tokio::sync::mpsc::unbounded_channel();
        *r.core.bus.tap.lock().unwrap() = Some(tx);
        let sid = r.owners();
        let (res, calls) = r
            .turn(&sid, mode, "Check the reef module and run its tests.")
            .await;
        assert_eq!((calls, r.guards(&sid)), (3, 1), "{at}: the first call too");
        let outcome = res.promised.expect("the line").outcome;
        assert_eq!(outcome, PromiseOutcome::Declined, "{at}");
        assert_eq!(
            res.output, "I read the module. Next I'll run the tests.",
            "{at}"
        );
        assert!(r.wakes(&sid).is_empty(), "{at}");
        let mut answered = Vec::new();
        while let Ok(m) = told.try_recv() {
            let theseus_protocol::Message::Notification(n) = m else {
                continue;
            };
            let text = n.params["text"].as_str().unwrap_or_default().to_string();
            assert_ne!(text, "none", "{at}: {}", n.method);
            if n.method == theseus_protocol::notify::MODEL_ANSWERED {
                answered.push(text);
            }
        }
        assert!(answered.len() >= 2, "{at}: {answered:?}");
        assert_eq!(answered.last().unwrap(), "", "{at}: {answered:?}");
    }
}

/// An answer cut at the output cap: nothing sends that turn on, and its promise is counted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_cut_at_the_output_cap_is_counted() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "capped", "PLEASE DO capped").await;
    assert_eq!((calls, res.stop_reason.as_str()), (1, "max_tokens"));
    assert_eq!(rows(&r.core, "promise.unkept").len(), 1);
    assert_eq!(r.guards(&sid), 0);
}

/// A guard answered with nothing is a decline, whatever the nudge before it was sent for: no wake, for either promise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_answered_with_nothing_revives_no_older_promise() {
    let r = rig_with_jev(script, &jev_reads(PROMISES), false);
    let sid = r.owners();
    let (res, calls) = r
        .turn(
            &sid,
            "nudged_silent",
            "Check the reef module and run its tests.",
        )
        .await;
    assert_eq!((calls, r.guards(&sid)), (3, 1));
    assert_eq!(
        res.promised.expect("the line").outcome,
        PromiseOutcome::Declined
    );
    assert!(r.wakes(&sid).is_empty());
}

/// The judge fails after the guard: nobody read the answer, so the line does not say that it stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_nobody_read_is_not_called_stopped() {
    let jev = jev_reads(PROMISES);
    let r = rig_judged(script, &jev, false, |c| c.judge.stop_nudge = false);
    let down = jev.clone();
    *r.model.at_guard.lock().unwrap() = Some(Box::new(move || {
        down.set_mode(theseus_judge::fake::FakeMode::Status(500));
    }));
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "stop", "PLEASE DO stop").await;
    assert_eq!((calls, r.guards(&sid)), (3, 1));
    let p = res.promised.expect("the line");
    assert_eq!(p.outcome, PromiseOutcome::Unbacked, "{p:?}");
    assert_eq!(p.why.as_deref(), Some("the judge gave no answer"));
}

/// A turn that says the same to its nudge and to its guard gets the wake, and takes nothing from the turns after it: the
/// next conversation's promise is held as this one's was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_that_repeats_itself_does_not_end_the_reading_of_promises() {
    let r = rig_with_jev(script, &jev_reads(PROMISES), false);
    for _ in 0..2 {
        let sid = r.owners();
        let (res, _) = r.turn(&sid, "same", "PLEASE DO same").await;
        assert!(res.nudged.is_some());
        assert_eq!(r.guards(&sid), 1);
        assert_eq!(r.wakes(&sid).len(), 1);
    }
    let now = r
        .core
        .runner
        .judge
        .ladder()
        .standing(crate::judge::LOOP_PACK);
    assert_eq!(now.rung, crate::judge::ladder::Rung::Live);
}

/// Each stop is judged once, live, at the stop: the one held, and the one after it. Nothing is judged again
/// after the turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_stop_is_judged_once_and_live() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (_, calls) = r.turn(&sid, "stop", "PLEASE DO stop").await;
    assert_eq!(calls, 3);
    let held = rows(&r.core, "promise.guarded");
    crate::tests_judge::until_judged(&r.core.store, 2).await;
    let js: Vec<Value> = crate::tests_judge::judged(&r.core.store)
        .into_iter()
        .map(|(_, j)| j.data)
        .collect();
    assert_eq!(js.len(), 2, "{js:#?}");
    assert!(js.iter().all(|j| j["mode"] == "live"), "{js:#?}");
    assert!(js.iter().any(|j| j["id"] == held[0]["judgment"]));
}

/// The judge gives no answer: the turn ends on its words as it is, nothing held, nothing set, nothing counted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_answer_the_turn_ends_as_it_is() {
    let jev = jev_reads(PROMISES);
    jev.set_mode(theseus_judge::fake::FakeMode::Status(500));
    let r = rig_judged(script, &jev, false, |_| {});
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "repeat", "PLEASE DO repeat").await;
    assert_eq!(calls, 2, "the work and its promise");
    assert!(res.promised.is_none() && r.wakes(&sid).is_empty());
    for kind in ["promise.guarded", "promise.kept", "promise.unkept"] {
        assert!(rows(&r.core, kind).is_empty(), "{kind}");
    }
}

/// (e) A shared place: nothing is held, set or counted, and its stop is never waited on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_place_is_never_held_and_gets_no_wake() {
    let r = rig(false, |_| {});
    let sid = r.session(&format!("dm:{SOMEONE}"));
    assert_eq!(
        r.core.runner.class_of(&sid),
        crate::places::PlaceClass::Shared
    );
    let (res, calls) = r.turn(&sid, "repeat", "PLEASE DO repeat").await;
    assert_eq!(calls, 2, "the work and its promise, no guard");
    assert!(res.promised.is_none() && res.harness_lines().is_empty());
    assert_eq!(r.guards(&sid), 0);
    assert!(r.wakes(&sid).is_empty());
    assert!(rows(&r.core, "promise.unkept").is_empty());
    assert!(rows(&r.core, "promise.guarded").is_empty());
}

/// (f) A sentence that waits on the person, and (g) "I'll check X" said just
/// before checking X: no promise, nothing happens; nor for a plain reply.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn waiting_on_the_person_or_checking_now_is_no_promise() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    for (mode, want) in [("waits", 1), ("check", 2), ("plain", 1)] {
        let (res, calls) = r.turn(&sid, mode, "Look at the tide card.").await;
        assert_eq!(calls, want, "{mode}");
        assert!(res.promised.is_none(), "{mode}");
    }
    assert_eq!(r.guards(&sid), 0);
    assert!(r.wakes(&sid).is_empty());
    for kind in ["promise.guarded", "promise.kept", "promise.unkept"] {
        assert!(rows(&r.core, kind).is_empty(), "{kind}");
    }
}

/// The rule off (`[initiative] promise_guard = false`), or the session's own
/// nudges off: the turn ends on its promise as it did before the rule, counted
/// and nothing else. This is the shape of the bug the rule closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_the_rule_off_a_promise_is_only_counted() {
    let r = rig(false, |c| c.initiative.promise_guard = false);
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "repeat", "PLEASE DO repeat").await;
    assert_eq!(calls, 2);
    assert!(res.promised.is_none() && r.wakes(&sid).is_empty());
    assert!(
        res.output.ends_with("I'll continue with item 2 next."),
        "{}",
        res.output
    );
    assert_eq!(rows(&r.core, "promise.unkept").len(), 1);

    let r = rig(false, |_| {});
    let sid = r.owners();
    r.core
        .session_nudge(SessionNudgeParams {
            session_id: sid.clone(),
            on: false,
        })
        .unwrap();
    let (res, calls) = r.turn(&sid, "repeat", "PLEASE DO repeat").await;
    assert_eq!(calls, 2, "the session's own switch lowers it");
    assert!(res.promised.is_none() && r.wakes(&sid).is_empty());
}

/// (h) A turn the progress check stopped is not sent back to work: its
/// promise goes straight to the wake, with no loop of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_progress_stop_that_promises_goes_straight_to_the_wake() {
    let dir = crate::scratch::tempdir();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let cfg = config(&root, &dir.path().join("state"));
    let fail = |id: &str| {
        let input = json!({"argv": ["sh", "-c", "exit 1"], "cwd": root.display().to_string()});
        Scripted::tools("Running the check.", &[(id, "proc_run", input)])
    };
    let fake = Arc::new(FakeProvider::scripted(vec![
        fail("c1"),
        fail("c2"),
        fail("c3"),
        Scripted::text("Done: the parser. The check still fails; I'll continue with it next."),
        Scripted::text("An answer no turn asks for."),
    ]));
    let store = Store::open(&dir.path().join("store")).unwrap();
    let core = judged_core(cfg, fake.clone(), store);
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let sid = rec.session_id.clone();
    // 600 s, 540 used: the progress check's stop. The deadline is the turn's that arrived then.
    let start = Instant::now() - Duration::from_secs(540);
    crate::turn::clock_step::set_deadline(&sid, start, Some(600)).unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    let res = core
        .runner
        .run(crate::turn::TurnRequest {
            prompt: None,
            session: rec,
            input: Some("Build the tide tables and make the check pass.".into()),
            target,
            sink: crate::bus::EventSink::new(core.bus.clone(), &sid, None),
            author: "test".into(),
            attachments: vec![],
            arrived: Some(start),
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap();
    assert_eq!(fake.requests().len(), 4, "no loop past the stop's");
    assert_eq!(res.stop_reason, crate::turn::progress_step::PROGRESS_STOP);
    let p = res.promised.expect("the line");
    assert_eq!((p.outcome, p.guarded), (PromiseOutcome::Wake, false));
    assert_eq!(
        p.said,
        "Done: the parser. The check still fails; I'll continue with it next"
    );
    assert!(rows(&core, "promise.guarded").is_empty());
    let rec: SessionRecord = core.store.get_session(&sid).unwrap().unwrap();
    let e = core
        .kernel
        .execution(&rec.execution_id.unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(e.wakes.len(), 1);
    assert_eq!(crate::wake::promise_run(&e.wakes[0].by), Some(1));
}

/// (i) In a task: the harness's wake parks it instead of letting it report;
/// the wake's turn continues it, and it reports once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_parks_on_the_wake_instead_of_reporting() {
    let _clock = ClockPin;
    let r = rig(true, |_| {});
    let parent = r.owners();
    let (_, _) = r
        .turn(&parent, "task_parent", "START CHILD two items")
        .await;
    let rec: SessionRecord = r.core.store.get_session(&parent).unwrap().unwrap();
    let task = || {
        let tasks = r.core.kernel.tasks(rec.execution_id.as_deref()).unwrap();
        assert_eq!(tasks.len(), 1, "{tasks:?}");
        tasks.into_iter().next().unwrap()
    };
    until_within("the task parks on the harness's wake", 30, || {
        let t = task();
        t.state == ExecState::Waiting && !t.wakes.is_empty()
    })
    .await;
    let t = task();
    assert_eq!(crate::wake::promise_run(&t.wakes[0].by), Some(1));
    let held = rows(&r.core, "promise.guarded");
    assert_eq!(held.len(), 1, "the task's turn was held once");
    assert!(
        rows(&r.core, "task.ended").is_empty(),
        "parked, not reported"
    );
    r.fire(t.wakes[0].due_at_ms).await;
    until_within("the task reports", 30, || {
        !rows(&r.core, "task.ended").is_empty()
    })
    .await;
    assert_eq!(rows(&r.core, "task.ended").len(), 1, "once");
}

/// A `--stdio` daemon's task (its place kind is the task's, not headless): held
/// by nothing and given no wake, since that daemon's client ends it; the task
/// reports at once, as it did before the rule.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_on_a_stdio_daemon_is_neither_held_nor_woken() {
    let r = rig(true, |_| {});
    r.core.runner.failed_turns.leave_to_the_client();
    let parent = r.owners();
    let (_, _) = r
        .turn(&parent, "task_parent", "START CHILD two items")
        .await;
    until_within("the task reports", 30, || {
        !rows(&r.core, "task.ended").is_empty()
    })
    .await;
    let rec: SessionRecord = r.core.store.get_session(&parent).unwrap().unwrap();
    let tasks = r.core.kernel.tasks(rec.execution_id.as_deref()).unwrap();
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    assert!(tasks[0].wakes.is_empty(), "no wake: {:?}", tasks[0].wakes);
    assert!(rows(&r.core, "promise.guarded").is_empty(), "never held");
    let unkept = rows(&r.core, "promise.unkept");
    assert_eq!(
        (unkept.len(), unkept[0]["outcome"].as_str()),
        (1, Some("unbacked"))
    );
    // The task's one turn asked the model once: no guard's call.
    let task_calls = (r.model.requests.lock().unwrap().iter())
        .filter(|q| first_user(q).contains("TASKBRIEF"))
        .count();
    assert_eq!(task_calls, 1);
}

/// One at a time a conversation: a newer promise's wake replaces the one still
/// pending, which is cancelled.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_newer_promise_moves_the_conversations_one_wake() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    r.turn(&sid, "repeat", "PLEASE DO repeat").await;
    let first = r.wakes(&sid);
    assert_eq!(first.len(), 1);
    let (res, _) = r.turn(&sid, "again", "And the next one, please.").await;
    assert_eq!(
        res.promised.expect("the line").outcome,
        PromiseOutcome::Wake
    );
    let now = r.wakes(&sid);
    assert_eq!(now.len(), 1, "one at a time: {now:?}");
    assert_ne!(now[0].id, first[0].id);
    assert!(
        now[0].note.contains("I'll continue with item 3 next"),
        "the newer promise's own words: {}",
        now[0].note
    );
}

/// At most two in a row: a turn the second promise wake started that ends on
/// another unbacked promise gets no third, and says why.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_most_two_promise_wakes_in_a_row() {
    let _clock = ClockPin;
    let r = rig(true, |_| {});
    let sid = r.owners();
    r.turn(&sid, "stubborn", "PLEASE DO stubborn").await;
    for n in 1..=MAX_RUN {
        let w = r.wakes(&sid);
        assert_eq!(w.len(), 1, "wake {n}: {w:?}");
        assert_eq!(crate::wake::promise_run(&w[0].by), Some(n));
        let ended = rows(&r.core, "turn.ended").len();
        r.fire(w[0].due_at_ms).await;
        until_within("the wake's turn ended", 30, || {
            rows(&r.core, "turn.ended").len() > ended
        })
        .await;
    }
    assert!(r.wakes(&sid).is_empty(), "no third: {:?}", r.wakes(&sid));
    let last = rows(&r.core, "turn.ended").pop().unwrap();
    assert_eq!(last["promised"]["outcome"], "unbacked");
    assert!(
        last["promised"]["why"]
            .as_str()
            .unwrap()
            .contains("in a row"),
        "{last}"
    );
}

/// A wake the turn set and then cancelled keeps nothing: the promise is held,
/// and still unbacked gets the harness's wake (review A3). Set again after the
/// cancel, the new wake keeps it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_cancelled_in_the_same_turn_backs_nothing() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, _) = r
        .turn(&sid, "cancel", "Set a check on the cache, then work.")
        .await;
    assert_eq!(r.guards(&sid), 1, "held: the cancelled wake keeps nothing");
    let p = res.promised.expect("the line");
    assert_eq!(p.outcome, PromiseOutcome::Wake);
    let w = r.wakes(&sid);
    assert_eq!(w.len(), 1, "the harness's alone: {w:?}");
    assert_eq!(crate::wake::promise_run(&w[0].by), Some(1));

    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, _) = r
        .turn(&sid, "reset", "Set a check on the cache, then work.")
        .await;
    assert_eq!(r.guards(&sid), 0, "the wake set again keeps it");
    assert!(res.promised.is_none());
    let kept = rows(&r.core, "promise.kept");
    assert_eq!((kept.len(), kept[0]["scheduled"].as_u64()), (1, Some(2)));
    let w = r.wakes(&sid);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        crate::wake::promise_run(&w[0].by).is_none(),
        "the model's own"
    );
}

/// A job that ends while the model gives its last answer backs the promise
/// that answer makes: no guard, no wake, and the turn's end still counts it
/// kept once it has taken the result (review A5).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_that_ends_during_the_last_answer_still_backs_the_promise() {
    // The job (1.3 s, in the background after 1 s) ends while the model gives its answer (3 s): the turn's end
    // takes its result, and the driver runs the turn that reads it.
    let r = rig(true, |c| c.tools.proc_sync_secs = 1);
    let sid = r.owners();
    // The heartbeat drains the spool as the daemon's notify loop does, so the job's completion is taken while
    // the model answers: the turn's end then takes it as a late result (`take_late`), which is A5's path.
    let core = r.core.clone();
    let ticker = tokio::spawn(async move {
        loop {
            core.heartbeat("test");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    r.turn(&sid, "slowjob", "Run the slow job.").await;
    until_within("the turn that reads the result", 30, || {
        rows(&r.core, "turn.ended").len() >= 2
    })
    .await;
    ticker.abort();
    let read = (r.model.requests.lock().unwrap().iter()).any(|q| last_user(q).contains("reef-42"));
    assert!(read, "the continuation read the job's result");
    assert_eq!(r.guards(&sid), 0, "never held");
    assert!(rows(&r.core, "promise.guarded").is_empty());
    let unkept = rows(&r.core, "promise.unkept");
    assert!(unkept.is_empty(), "{unkept:?}");
    let kept = rows(&r.core, "promise.kept");
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["said"], "Started; I'll report back");
    assert!(said(&kept[0]).1, "{kept:?}");
    assert!(r.wakes(&sid).is_empty());
}

/// An answer cut at the window takes its closing-words mark with it: the
/// retry's promise is still read (review A1). A turn the window cut is at its
/// edge (no later request may grow past the refused one), so no guard's call is
/// made: the promise goes straight to the harness's wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_after_an_answer_cut_at_the_window_is_still_held() {
    use crate::provider::WINDOW_EXCEEDED;
    let dir = crate::scratch::tempdir();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let cfg = config(&root.canonicalize().unwrap(), &dir.path().join("state"));
    let long = "A long half of the tide table, row after row of it. ".repeat(30);
    let cut = Scripted::Billed {
        usage: theseus_protocol::Usage {
            input_tokens: 190_000,
            output_tokens: 10_000,
            ..Default::default()
        },
        then: Box::new(Scripted::Blocks {
            blocks: vec![
                json!({"type": "text", "text": long}),
                json!({"type": "tool_use", "id": "toolu_cut", "name": "fs_read", "input": {}}),
            ],
            stop_reason: WINDOW_EXCEEDED.into(),
        }),
    };
    let fake = Arc::new(FakeProvider::scripted(vec![
        Scripted::text("The harbor opens at dawn."),
        cut,
        Scripted::text("I'll continue with the tide table next."),
        Scripted::text("An answer no turn asks for."),
    ]));
    let store = Store::open(&dir.path().join("store")).unwrap();
    let core = judged_core(cfg, fake.clone(), store);
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let sid = rec.session_id.clone();
    turn(&core, &sid, "when does the harbor open?").await;
    let res = turn(&core, &sid, "and the tide table?").await;
    assert_eq!(
        fake.requests().len(),
        3,
        "the first turn's call, the cut call and its retry: no guard's call"
    );
    assert!(
        !res.output.contains("row after row"),
        "the cut answer is left out"
    );
    let p = res.promised.expect("the retry's promise was read");
    assert_eq!(
        (p.outcome, p.guarded, p.said.as_str()),
        (
            PromiseOutcome::Wake,
            false,
            "I'll continue with the tide table next"
        )
    );
    assert!(rows(&core, "promise.guarded").is_empty());
    let rec: SessionRecord = core.store.get_session(&sid).unwrap().unwrap();
    let e = core
        .kernel
        .execution(&rec.execution_id.unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(e.wakes.len(), 1, "the harness's wake");
}

/// (j) A plain turn writes nothing of the rule and is held to its frames as
/// ever (`tests_m3::a_plain_turn_stays_within_its_frame_budget` holds the count).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plain_turn_writes_nothing_of_the_rule() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "plain", "hello").await;
    assert_eq!(calls, 1);
    assert!(res.promised.is_none());
    assert!(
        rows(&r.core, "promise.guarded").is_empty() && rows(&r.core, "promise.unkept").is_empty()
    );
    assert!(res.harness_lines().is_empty());
    // The guard's text is the harness's own: no sentence of the model's is in its node.
    assert!(!GUARD_TEXT.contains(SAID));
}

/// Issue 79, line 1 (2026-12-05 23:54): the turn set its wake, then said "I'll check again at 01:54". loop.v3
/// called that announced work (p 0.9, its act line) and the stop nudge sent the turn on, so the reply went out
/// twice. A promise the turn already backs is neither nudged nor held, and counts as kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_its_turn_set_a_wake_for_is_neither_nudged_nor_held() {
    let r = rig_with_jev(script, &jev_reads(PROMISES), false);
    assert!(r.core.cfg.judge.stop_nudge, "only the wake is in its way");
    let sid = r.owners();
    let (res, calls) = r
        .turn(&sid, "wake_first", "Is the signing key unlocked yet?")
        .await;
    assert_eq!(
        calls, 2,
        "the wake's call and its answer: no nudge, no guard"
    );
    assert!(res.nudged.is_none(), "{:?}", res.nudged);
    assert!(rows(&r.core, "turn.nudged").is_empty());
    assert_eq!(r.guards(&sid), 0);
    let kept = rows(&r.core, "promise.kept");
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        said(&kept[0]).0,
        "The key is still locked, so nothing is committed yet. I'll check again at 01:54"
    );
    assert!(said(&kept[0]).1, "{kept:?}");
    assert_eq!(kept[0]["scheduled"].as_u64(), Some(1));
    assert!(rows(&r.core, "promise.unkept").is_empty());
    assert!(
        res.promised.is_none(),
        "the harness did nothing, so no line"
    );
    assert!(
        res.output.ends_with("I'll check again at 01:54."),
        "said once: {}",
        res.output
    );
}

/// Issue 79: a wake the turn moved is one it set; it keeps the promise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_backed_by_a_wake_the_turn_moved_is_kept() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    r.turn(&sid, "setonly", "Set a check on the cache.").await;
    let set = r.wakes(&sid);
    assert_eq!(set.len(), 1, "{set:?}");
    let short = crate::task::short(&set[0].id);
    let (res, calls) = r
        .turn(&sid, &format!("move:{short}"), "Make it later.")
        .await;
    assert_eq!(calls, 2, "the move and its answer: nothing held");
    assert_eq!(r.guards(&sid), 0);
    assert!(res.promised.is_none());
    let kept = rows(&r.core, "promise.kept");
    assert_eq!(kept.len(), 1, "{kept:?}");
    let quoted = "Moved it. I'll check the cache at the new time";
    assert_eq!(kept[0]["said"], quoted);
    assert!(rows(&r.core, "promise.unkept").is_empty());
    let now = r.wakes(&sid);
    assert_eq!(
        (now.len(), now[0].id.as_str()),
        (1, set[0].id.as_str()),
        "the one wake, moved"
    );
    assert!(now[0].due_at_ms > set[0].due_at_ms);
}

/// Issue 79: a routine the turn made keeps its promise, as a wake does. Its card is the owner's; the turn that
/// runs it after the yes promises, and nothing holds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_promise_backed_by_a_routine_the_turn_made_is_kept() {
    let r = rig(true, |_| {});
    let sid = r.owners();
    r.turn(
        &sid,
        "routine",
        "Read me the tide table each weekday morning.",
    )
    .await;
    let card = (r.core.confirm_list().unwrap().into_iter())
        .find(|c| c.tool == "routine.create")
        .expect("the routine's card");
    r.core
        .confirm_action(&card.correlation_id, true, None, "cli")
        .unwrap();
    until_within("the turn after the yes promised", 30, || {
        !rows(&r.core, "promise.kept").is_empty() || !rows(&r.core, "promise.guarded").is_empty()
    })
    .await;
    assert_eq!(r.guards(&sid), 0, "the routine keeps it");
    let kept = rows(&r.core, "promise.kept");
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        kept[0]["said"],
        "It is set up. I'll check the tide table each weekday at 08:00"
    );
    assert!(rows(&r.core, "promise.unkept").is_empty());
    assert!(r.wakes(&sid).is_empty(), "no wake of the harness's");
}

/// The loops of the turns' reply posts, in order.
fn posted_loops(core: &Core) -> Vec<u64> {
    (core.kernel.outbox_actions().unwrap().into_iter())
        .filter(|a| crate::outbox::kind_of(a) == "reply")
        .flat_map(|a| (crate::outbox::body_of(&a)["loops"].as_array().cloned()).unwrap_or_default())
        .filter_map(|l| l[0].as_u64())
        .collect()
}

/// Phase 1b: the judge takes "I'll leave the branch as it is" for a promise; held, the model answers
/// `none`. That answer was the harness's: the post and the output hold the reply alone, no line shows, the turn
/// records `declined`, and nothing counts as unkept or kept. Its row of the guard stays: it was held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_guard_declined_with_none_posts_nothing_and_counts_nothing() {
    let r = rig(false, |_| {});
    let sid = r.owners();
    let (res, calls) = r.turn(&sid, "decline", "Is the branch ready?").await;
    assert_eq!(calls, 2, "the reply and the guard's answer");
    assert_eq!(r.guards(&sid), 1);
    assert_eq!(res.output, DECLINED, "the decline left the output");
    let p = res.promised.clone().expect("recorded");
    assert_eq!(
        (p.outcome, p.guarded, p.said.as_str()),
        (
            PromiseOutcome::Declined,
            true,
            "Item 2 is done. I'll leave the branch as it is"
        )
    );
    assert!(res.harness_lines().is_empty(), "{:?}", res.harness_lines());
    let held = rows(&r.core, "promise.guarded");
    assert_eq!((held.len(), said(&held[0]).1), (1, true));
    assert!(rows(&r.core, "promise.unkept").is_empty());
    assert!(rows(&r.core, "promise.kept").is_empty());
    assert!(r.wakes(&sid).is_empty());
    let ended = rows(&r.core, "turn.ended");
    assert_eq!(ended.last().unwrap()["promised"]["outcome"], "declined");
    assert_eq!(
        posted_loops(&r.core),
        vec![0],
        "the guard's answer goes to no place"
    );
    assert!(crate::turn::promise_step::declines(" `none`. "));
    assert!(!crate::turn::promise_step::declines("none of it is done"));
}

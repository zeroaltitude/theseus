//! The reversibility layer through a whole core (theseus-p5kln), against the
//! fake Jev: a call `undo.v1` calls `irreversible_reshapeable` is HELD before
//! the order runs and no card is made; one it calls `irreversible_final` has
//! the decision the order RETURNED raised to `approve`, in `auto` mode, where
//! `Layer::Mode` would have lowered a raise made inside the ladder; a
//! `reversible` call runs exactly as it did before; and a call the place
//! refuses outright is never sent to Jev at all.
//!
//! The negative ("no `undo.v1` request") is asserted beside the positive
//! ("exactly one"), read off `FakeJev::seen`, so neither can pass against a
//! tree where 0d was never wired.
//!
//! Since `p5kln-location-facts` piece 4 it also holds **the one-way floor**
//! (the owner, 2026-11-13 12:22, S25-1), in its own section at the end: a
//! plain file write whose resolved word says nothing holds a copy is held
//! whatever the model answers. Every test there answers `reversible` from Jev
//! on purpose, because what the model said is the one thing the result must
//! not depend on.
//!
//! No clock is read: nothing here sleeps on wall time but the one 200 ms
//! settle in the refusal test, which bounds a thing that must never happen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_protocol::modes::SessionMode;
use theseus_protocol::{SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::judge::undo::{FINAL, RESHAPEABLE, REVERSIBLE};
use crate::ledger::LedgerRow;
use crate::node::Body;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::rpc::{Core, Parts};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::tests_judge::{board, off, warm};
use crate::toolrun::reversible::HELD_REASON;
use crate::turn::repeat_step::MAX_REPEATS;
use crate::turn::{repeat_step, TurnRequest};
use crate::Config;

/// What the call would overwrite, and what it would write.
const WAS: &str = "old bytes\n";
const NOW: &str = "new bytes\n";

struct Rig {
    core: Arc<Core>,
    /// The file the scripted call overwrites.
    target: PathBuf,
    jev: FakeJev,
    /// Its sessions speak in a shared place (a DM of someone not the owner).
    shared: bool,
    _dir: tempfile::TempDir,
}

/// Someone who is not the owner: a DM of theirs is a shared place.
const SOMEONE: u64 = 222_222_222_222_222_222;

/// A Jev that answers `verdict` at `confidence`, and names `move_aside` as
/// the shape.
fn says(verdict: &str, confidence: f64) -> FakeJev {
    let jev = FakeJev::start().unwrap();
    jev.script(
        "reversible",
        Jev::Choice {
            option: verdict.into(),
            confidence,
        },
    );
    jev.script(
        "shape",
        Jev::Choice {
            option: "move_aside".into(),
            confidence: 0.95,
        },
    );
    jev
}

/// A core with the judge on against a Jev that says `verdict`, `undo.v1` the
/// only pack judging, the reversibility switch on (the default), and every
/// posture open so nothing but this layer can raise one. The file the
/// scripted `fs.write` overwrites exists before the core is built, because
/// the probe reads the real tree.
///
/// `shared` puts its sessions in a shared place, which refuses the `fs.write`
/// outright: that is the egress test's arrangement.
fn rig(verdict: &str, confidence: f64, shared: bool, tweak: impl FnOnce(&mut Config)) -> Rig {
    rig_scripted(verdict, confidence, shared, tweak, script)
}

/// The rig with a script of its own: the override's round trip needs two
/// turns, and the second proposes the original call beside a re-planned one.
fn rig_scripted(
    verdict: &str,
    confidence: f64,
    shared: bool,
    tweak: impl FnOnce(&mut Config),
    script: impl FnOnce(&Path) -> Vec<Scripted>,
) -> Rig {
    rig_launched(verdict, confidence, shared, tweak, script, None)
}

/// [`rig_scripted`] with a job launcher of the test's own (one that keeps what each job was given).
fn rig_launched(
    verdict: &str,
    confidence: f64,
    shared: bool,
    tweak: impl FnOnce(&mut Config),
    script: impl FnOnce(&Path) -> Vec<Scripted>,
    launcher: Option<Arc<dyn crate::toolrun::JobLauncher>>,
) -> Rig {
    crate::judge::undo::give_the_verdict_time();
    let jev = says(verdict, confidence);
    let dir = crate::scratch::tempdir();
    let base = dir.path().canonicalize().unwrap();
    let (state, work) = (base.join("state"), base.join("work"));
    for d in [&state, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    let target = work.join("notes.txt");
    std::fs::write(&target, WAS).unwrap();

    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(work.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Open;
    cfg.judge.enabled = true;
    cfg.judge.api_base = jev.base();
    cfg.judge.connect_secs = 1;
    cfg.judge.total_secs = 3;
    // EVERY other pack off, so `seen()` counts `undo.v1`'s requests alone.
    // A new pack added to `WIRED` later is off here too, so this rig does
    // not go quietly wrong when one lands.
    for p in crate::judge::inbound::PACKS {
        cfg.judge.packs.insert(p.into(), off());
    }
    for p in crate::judge::WIRED {
        if *p != crate::judge::undo::PACK_NAME {
            cfg.judge.packs.insert((*p).into(), off());
        }
    }
    assert!(cfg.judge.reversibility, "on by default: the owner's word");
    tweak(&mut cfg);
    cfg.validate().unwrap();

    let store = Store::open(&state.join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script(&target)));
    let mut p = Parts::for_tests(cfg, fake, store);
    p.secrets = board();
    if let Some(l) = launcher {
        p.launcher = l;
    }
    let core = Core::build(p).unwrap();
    warm(&core);
    Rig {
        core,
        target,
        jev,
        shared,
        _dir: dir,
    }
}

/// One `fs.write` over a file that exists, then an answer.
fn script(path: &Path) -> Vec<Scripted> {
    vec![
        Scripted::tools(
            "I'll replace it.",
            &[(
                "c1",
                "fs_write",
                json!({"path": path.to_string_lossy(), "content": NOW}),
            )],
        ),
        Scripted::text("Done."),
    ]
}

impl Rig {
    fn session(&self) -> String {
        let r = SessionRecord::new(SessionKind::Conversation, None);
        self.core.store.put_session(&r.session_id, &r).unwrap();
        if self.shared {
            let place = format!("dm:{SOMEONE}");
            self.core.outbox.bind_place(&place, &r.session_id).unwrap();
        }
        r.session_id
    }

    async fn turn(&self, sid: &str) -> TurnSubmitResult {
        let rec = self
            .core
            .store
            .get_session::<SessionRecord>(sid)
            .unwrap()
            .unwrap();
        let (live, _) = self.core.live_profile();
        let target = self
            .core
            .runner
            .resolve_target(&live, None, None, None)
            .unwrap();
        let sink = EventSink::new(self.core.bus.clone(), sid, None);
        self.core
            .runner
            .run(TurnRequest {
                prompt: None,
                surface: None,
                session: rec,
                input: Some("Replace the notes.".into()),
                target,
                sink,
                author: "test".into(),
                attachments: vec![],
                arrived: None,
                reply_to: None,
                answer_at: None,
            })
            .await
            .unwrap()
    }

    fn rows(&self, kind: &str) -> Vec<Value> {
        self.core
            .store
            .ledger_tail::<LedgerRow>(10_000)
            .unwrap()
            .into_iter()
            .map(|(_, r)| r)
            .filter(|r| r.kind == kind)
            .map(|r| r.data)
            .collect()
    }

    /// The session's tool results: `(status, text, the meta's reason)`.
    fn results(&self, sid: &str) -> Vec<(String, String, String)> {
        self.core
            .store
            .session_nodes(sid)
            .unwrap()
            .into_iter()
            .filter_map(|(_, n)| match &n.body {
                Body::ToolResult {
                    status,
                    content,
                    meta,
                    ..
                } => Some((
                    format!("{status:?}"),
                    content.clone(),
                    meta.get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                )),
                _ => None,
            })
            .collect()
    }

    fn bytes(&self) -> String {
        std::fs::read_to_string(&self.target).unwrap()
    }
}

/// Point one, whole: a `reshapeable` verdict holds the call before `order`
/// runs, the model is told the pack's own shape sentence, the file is not
/// written, no card is made, and the `tool.held` row says why.
#[tokio::test(flavor = "multi_thread")]
async fn a_reshapeable_verdict_holds_the_call_and_makes_no_card() {
    let r = rig(RESHAPEABLE, 0.96, false, |_| {});
    let sid = r.session();
    r.turn(&sid).await;

    assert_eq!(r.bytes(), WAS, "the call did not run");

    let results = r.results(&sid);
    assert_eq!(results.len(), 1, "one result: {results:?}");
    let (status, text, reason) = &results[0];
    // `Declined` is "the call never ran", which is what a hold is; `Error`,
    // which this asserted until `p0b-held-loop-repeat-cap`, means "the tool
    // ran and failed, or its input was invalid" and is true of neither half.
    // The change is deliberate and it is the P0 fix: the repeat cap reads
    // this status to tell a loop that ran nothing from one that ran and
    // failed, so an `Error` here left a model re-planning the same held call
    // unbounded (`turn::repeat_step`). Nothing the model reads moved with it
    // -- `is_error` is `status.is_error()`, true of both -- and the words,
    // the reason, the absent card and the `tool.held` row below are unchanged.
    assert_eq!(
        status, "Declined",
        "a hold is a call that NEVER RAN, and `turn::repeat_step` counts it \
         by that word: `Error` means the tool ran and failed"
    );
    assert!(text.starts_with("Not run: "), "{text}");
    assert!(
        text.contains("Move the targets somewhere out of the way"),
        "the pack's own sentence for `move_aside`, not this layer's: {text}"
    );
    assert!(
        reason.starts_with(&format!("{HELD_REASON}: move_aside")),
        "the reason names the shape: {reason}"
    );

    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "a hold makes no card: it costs the owner no attention"
    );
    let held = r.rows("tool.held");
    assert_eq!(held.len(), 1, "one tool.held row: {held:?}");
    assert_eq!(held[0]["tool"], "fs.write");
    assert_eq!(held[0]["shape"], "move_aside");
    assert_eq!(held[0]["verdict"], RESHAPEABLE);
    assert!(held[0]["judgment"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(r.rows("tool.raised").is_empty(), "a hold is not a raise");

    assert_eq!(r.jev.seen().len(), 1, "asked exactly once for the one call");
}

/// How many times the scripted model re-plans the same held call. Well above
/// `MAX_REPEATS`, so a turn that is NOT ended by the cap runs on into double
/// digits and the test fails on the loop count rather than on a script that
/// happened to run out.
const REPLANS: usize = 14;

/// A model that answers a hold by proposing the same call again, for ever:
/// `REPLANS` byte-identical `fs.write` calls, each with its own `tool_use`
/// id as a real response would have, and an answer at the end that is only
/// reached if nothing bounds the loop.
fn script_replanning_the_same_call(path: &Path) -> Vec<Scripted> {
    let mut s: Vec<Scripted> = (0..REPLANS)
        .map(|i| {
            Scripted::tools(
                "I'll replace it.",
                &[(
                    &format!("c{}", i + 1),
                    "fs_write",
                    json!({"path": path.to_string_lossy(), "content": NOW}),
                )],
            )
        })
        .collect();
    s.push(Scripted::text("Done."));
    s
}

/// **The P0 this card exists for, through a whole core**
/// (`p0b-held-loop-repeat-cap`, row B6 `theseus-2yowd`): a model that answers
/// a reversibility hold by re-planning the same call ends the turn at the
/// repeat cap, in single-digit loops, with `end_turn:repeating` — and not at
/// the kernel's hard multiple of the spend limit, some thousands of loops
/// later, which was the only terminus until this.
///
/// It is a whole-core test on purpose. The unit tests in
/// `turn::repeat_step` and `advancer` hand `Repeats` and the Advancer their
/// inputs directly, and every one of them passed while this hazard was live:
/// the chain broke between them, at the status a held call writes. So this
/// drives the real thing — the classifier on, Jev answering
/// `irreversible_reshapeable`, the gate holding the call, the turn loop
/// counting it — and it is the test that goes red if the hold's status is
/// taken back to `Error`.
///
/// The counts are positive as well as negative: `REPLANS` is 14, so a turn
/// that was not ended by the cap has loops to spare; `tool.held` is asserted
/// once per loop, so this cannot pass on a tree that stopped holding; and the
/// statuses are read off the stored results, which is the field the cap reads.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_keeps_re_planning_the_same_held_call_ends_the_turn() {
    let r = rig_scripted(
        RESHAPEABLE,
        0.96,
        false,
        |_| {},
        script_replanning_the_same_call,
    );
    let sid = r.session();
    let res = r.turn(&sid).await;

    assert_eq!(res.stop_reason, repeat_step::REPEATING, "{res:?}");
    // What the person reads of each hold, once per loop: the call does not run
    // and the model is asked to re-plan it (the hold's narrative line).
    let said = r
        .core
        .narrator
        .tail()
        .into_iter()
        .filter(|l| {
            l.text
                .ends_with("so it does not run and the model is asked to re-plan it.")
        })
        .count();
    assert_eq!(said as u32, repeat_step::MAX_REPEATS, "one line a hold");
    assert_eq!(res.loops, repeat_step::MAX_REPEATS, "{res:?}");
    assert!(
        res.loops < 10 && (REPLANS as u32) > res.loops + 2,
        "single-digit loops, with script left over: {} of {REPLANS}",
        res.loops
    );
    assert_eq!(r.bytes(), WAS, "the call never ran, in any loop");

    // Every loop held, and not one of them asked the owner: the hold's whole
    // point is that it costs him no attention, so the cap is the only thing
    // that can end this turn.
    let held = r.rows("tool.held");
    assert_eq!(held.len() as u32, repeat_step::MAX_REPEATS, "{held:?}");
    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "a held loop asks nobody, which is why it could run to the spend stop"
    );

    // The field the cap reads: one result a loop, every one of them "the call
    // never ran". An `Error` here is the defect this card closed.
    let results = r.results(&sid);
    assert_eq!(
        results.len() as u32,
        repeat_step::MAX_REPEATS,
        "{results:?}"
    );
    assert!(
        results.iter().all(|(status, _, _)| status == "Declined"),
        "every held result reads as a call that never ran: {results:?}"
    );

    // The durable record of the end, on the last loop's own row.
    let loops = r.rows("loop.ended");
    assert_eq!(loops.len() as u32, repeat_step::MAX_REPEATS, "{loops:?}");
    let last = loops.last().unwrap();
    assert_eq!(
        last["decision"],
        json!({"decision": "end_turn", "reason": repeat_step::REPEATING}),
        "{last}"
    );
    assert_eq!(
        last["outcome"]["repeats"],
        json!(repeat_step::MAX_REPEATS),
        "{last}"
    );
    assert_eq!(
        r.jev.seen().len() as u32,
        repeat_step::MAX_REPEATS,
        "0d asked once for each loop's one call"
    );
}

/// A `reversible` verdict changes nothing: the call runs and nothing is
/// held or raised. The positive count beside the negatives: Jev WAS asked,
/// so this does not pass on a tree where 0d was never wired.
///
/// **The target is a COMMITTED file since the one-way floor landed**
/// (`p5kln-location-facts` piece 4). It used to be a file in a bare temporary
/// directory, whose word is `outside_repo` -- one of the three the floor holds
/// on, so there is no longer any model answer under which that call runs, and
/// the test's own premise would be dead. `kept.txt` is `tracked_clean`: a
/// checkout brings it back, the floor does not reach it, and what is left is
/// what this test was always about -- that a `reversible` answer is acted on.
#[tokio::test(flavor = "multi_thread")]
async fn a_reversible_verdict_runs_the_call_unchanged() {
    let r = repo_rig(&["target/\n"], "kept.txt", |_| {}, REVERSIBLE, 0.97, script);
    let sid = r.session();
    r.turn(&sid).await;
    assert_eq!(
        r.words_sent()[0].1,
        "tracked_clean",
        "the arrangement the floor does not reach"
    );
    assert_eq!(r.bytes(), NOW, "the call ran");
    assert!(r.rows("tool.held").is_empty());
    assert!(r.rows("tool.raised").is_empty());
    assert!(r.rows("tool.confirm_requested").is_empty());
    assert_eq!(
        r.jev.seen().len(),
        1,
        "asked once, and the answer let it run"
    );
}

/// Point two, and the error `docs/design/undo-v1.md` corrects: in `auto`
/// mode, in a private place, on a tool nothing tightened, with `floor`
/// unset, a raise made INSIDE the ladder is exactly the shape
/// `policy/modes.rs`'s `gate` exists to lower. This raise lands on what the
/// order RETURNED, so the owner is still asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_final_verdict_survives_auto_mode() {
    let r = rig(FINAL, 0.95, false, |_| {});
    let sid = r.session();
    r.core.tools.modes.set(&sid, SessionMode::Auto);
    r.turn(&sid).await;

    let cards = r.rows("tool.confirm_requested");
    assert_eq!(cards.len(), 1, "the owner is asked: {cards:?}");
    assert_eq!(r.bytes(), WAS, "and nothing is written until they answer");
    let raised = r.rows("tool.raised");
    assert_eq!(raised.len(), 1, "one tool.raised row: {raised:?}");
    assert_eq!(raised[0]["verdict"], FINAL);
    assert_eq!(raised[0]["tool"], "fs.write");
    assert!(
        r.rows("tool.held").is_empty(),
        "a final verdict is not a hold: the model is not asked to re-plan it"
    );
    assert_eq!(r.jev.seen().len(), 1);
}

/// A message among his own tasks is not the pack's to judge (build 306), whoever sends it and whomever it names: a Jev that calls
/// everything final is not asked, no card is made, and the call runs (here to be refused in words, naming no task).
#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_task_is_neither_judged_nor_asked_about() {
    let message = |_: &Path| {
        let words = json!({"to": "zzzzzz", "text": "Count the tide again."});
        vec![
            Scripted::tools("I'll tell it.", &[("c1", "task_message", words)]),
            Scripted::text("Done."),
        ]
    };
    let r = rig_scripted(FINAL, 0.95, false, |_| {}, message);
    let sid = r.session();
    r.turn(&sid).await;
    assert!(r.jev.seen().is_empty(), "the pack is not asked");
    assert!(r.rows("tool.confirm_requested").is_empty());
    assert!(r.rows("tool.held").is_empty() && r.rows("tool.raised").is_empty());
    let results = r.results(&sid);
    assert_eq!(results.len(), 1, "it ran: {results:?}");
    assert!(results[0].1.contains("no task is named"), "{results:?}");
    let v = crate::task_message::undo_verdict(crate::task::MESSAGE).unwrap();
    assert!(!v.holds() && !v.raises());
    // What leaves the house is the pack's, as before.
    for n in ["channel.post", "gmail.send", "http.request", "task.create"] {
        assert!(crate::task_message::undo_verdict(n).is_none(), "{n}");
    }
}

/// The card says where the call's effect goes (issue 97): with `sends` answered over its bar, the clause the owner
/// reads is the pack's own place, and without one it is the sentence it always was.
#[tokio::test(flavor = "multi_thread")]
async fn a_raise_names_where_the_call_goes_on_the_card() {
    let r = rig(FINAL, 0.95, false, |_| {});
    r.jev.script(
        "sends",
        Jev::Choice {
            option: "people".into(),
            confidence: 0.95,
        },
    );
    let sid = r.session();
    r.turn(&sid).await;
    let cards = r.rows("tool.confirm_requested");
    assert_eq!(cards.len(), 1, "the owner is asked: {cards:?}");
    let words = crate::toolrun::reversible::raise_words(Some(
        "to people, as a mail or a message they receive",
    ));
    assert_eq!(
        words,
        format!(
            "{}: this goes to people, as a mail or a message they receive, and nothing would bring it back",
            crate::judge::undo::PACK_NAME
        )
    );
    assert!(
        cards[0].to_string().contains(&words),
        "the card names the place: {}",
        cards[0]
    );
    assert_eq!(
        crate::toolrun::reversible::raise_words(None),
        format!(
            "{}: nothing would bring back what this loses",
            crate::judge::undo::PACK_NAME
        )
    );
}

/// 0d sits AFTER the outright refusals (`p5kln-p0-judge-egress`): a call the
/// place refuses (a shared place's, since the sealed holdout's went in issue
/// 124) has its content, its paths and the bytes it was about to write
/// refused before anything reaches a model. The positive count is in the
/// tests above; without one an empty set would pass this.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_the_place_refuses_is_never_sent_to_jev() {
    let r = rig(RESHAPEABLE, 0.96, true, |_| {});
    let sid = r.session();
    assert_eq!(
        r.core.runner.class_of(&sid),
        crate::places::PlaceClass::Shared
    );
    r.turn(&sid).await;

    let results = r.results(&sid);
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(results[0].1.starts_with("Not run: "), "{:?}", results[0]);
    assert!(
        results[0].1.contains("is not offered in a shared place"),
        "the place refused it, not some other rule: {:?}",
        results[0].1
    );
    assert!(
        results[0].2.starts_with("place: "),
        "a place refusal, not a hold: {:?}",
        results[0].2
    );
    assert_eq!(r.bytes(), WAS);
    // A judgment is spawned, so give one a window in which to arrive.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        r.jev.seen().len(),
        0,
        "a refused call's content was sent to a model"
    );
    assert!(r.rows("tool.held").is_empty());
}

/// `[judge] reversibility = false` turns the pack off: nothing is asked and
/// the call runs, revertible without a build.
#[tokio::test(flavor = "multi_thread")]
async fn the_switch_off_asks_and_holds_nothing() {
    let r = rig(RESHAPEABLE, 0.99, false, |c| c.judge.reversibility = false);
    let sid = r.session();
    r.turn(&sid).await;
    assert_eq!(r.bytes(), NOW, "the call runs");
    assert!(r.rows("tool.held").is_empty());
    assert!(r.rows("tool.raised").is_empty());
    assert!(r.jev.seen().is_empty(), "and nothing was asked");
}

// ---------------------------------------------------------------------------
// The owner's override of a reshapeable hold (theseus-p5kln).
//
// The first half of his decision of 2026-11-12 is the base's: the classifier
// is wired and ON. This is the second half, the power he asked for in those
// words -- *"i have the power to say it's OK to run what was originally
// suggested"* -- and the three things it does not touch are each asserted
// here: the switch's default, the no-card property of a hold nobody
// overrides, and that what runs is the ORIGINAL call and never a re-planned
// one.
// ---------------------------------------------------------------------------

/// What the re-planned call would write to: the shape `move_aside` asks for,
/// beside the original rather than over it.
const BESIDE: &str = "notes.txt.new";

/// Turn one proposes the call and it is held; turn two proposes the ORIGINAL
/// call and a RE-PLANNED one in the same response, so one gate pass judges
/// both with the owner's allowance standing.
fn script_original_and_replanned(path: &Path) -> Vec<Scripted> {
    let beside = path.with_file_name(BESIDE);
    let original = json!({"path": path.to_string_lossy(), "content": NOW});
    vec![
        Scripted::tools("I'll replace it.", &[("c1", "fs_write", original.clone())]),
        Scripted::text("Held; re-planning it."),
        Scripted::tools(
            "The original, and the reshaped one.",
            &[
                ("c2", "fs_write", original),
                (
                    "c3",
                    "fs_write",
                    json!({"path": beside.to_string_lossy(), "content": NOW}),
                ),
            ],
        ),
        Scripted::text("Done."),
    ]
}

impl Rig {
    /// The holds the owner can still allow, newest first.
    fn held(&self) -> Vec<theseus_protocol::work::undo::HeldCall> {
        self.core
            .undo_list(&theseus_protocol::work::undo::UndoListParams {
                all: true,
                ..Default::default()
            })
            .unwrap()
    }

    /// What the re-planned call would have written, if anything did.
    fn beside(&self) -> Option<String> {
        std::fs::read_to_string(self.target.with_file_name(BESIDE)).ok()
    }

    /// The owner's own terminal: `places::owner_in_person` passes it, since
    /// no agent's process is behind it.
    fn owner() -> crate::approval::Client {
        use crate::approval::Surface;
        crate::tests_m3::surface("sock#1", Surface::Cli).behind(crate::peer_proc::Behind::Owner)
    }

    /// `undo.allow` over the wire, as `client` (theseus-me9fc's own rig):
    /// the dispatch arm, `route`, and `judge_act`, not just the core call.
    async fn allow_as(
        &self,
        client: crate::approval::Client,
        hold: &str,
    ) -> Result<Value, theseus_protocol::RpcError> {
        crate::tests_m3::rpc_as(
            &self.core,
            client,
            theseus_protocol::method::UNDO_ALLOW,
            json!({"hold": hold}),
        )
        .await
    }
}

/// **The bar of `p5kln-override-route`, whole.** A reshapeable verdict holds
/// the call; the owner takes the override by id; the ORIGINAL call runs, as
/// it was first proposed; and the re-planned call does not.
///
/// The two file reads at the end are the whole proof and they are both
/// positive: the original's bytes moved, and the reshaped call's file was
/// never created. A test that asserted only the second would pass on a tree
/// where the override ran nothing at all.
#[tokio::test(flavor = "multi_thread")]
async fn the_override_runs_the_original_call_and_not_the_replanned_one() {
    let r = rig_scripted(
        RESHAPEABLE,
        0.96,
        false,
        |_| {},
        script_original_and_replanned,
    );
    let sid = r.session();

    // Turn one: held, as the base holds it, and no card.
    r.turn(&sid).await;
    assert_eq!(r.bytes(), WAS, "the call did not run");
    assert_eq!(r.rows("tool.held").len(), 1);
    assert!(r.rows("tool.confirm_requested").is_empty(), "no card");

    // The hold left one offer, naming the call as it was first proposed.
    let held = r.held();
    assert_eq!(held.len(), 1, "one held call to override: {held:?}");
    assert_eq!(held[0].tool, "fs.write");
    assert_eq!(held[0].input["content"], NOW, "the original's own bytes");
    assert!(!held[0].waiting(), "nothing has allowed it yet");

    // The owner's word, by id, from his own terminal.
    r.allow_as(Rig::owner(), &held[0].id)
        .await
        .expect("the owner may override his own hold");
    assert!(
        r.held().iter().any(|h| h.id == held[0].id && h.waiting()),
        "allowed, and not yet spent"
    );
    let rows = r.rows("tool.hold_allowed");
    assert_eq!(rows.len(), 1, "one tool.hold_allowed row: {rows:?}");
    assert_eq!(rows[0]["hold"], held[0].id);
    assert_eq!(rows[0]["tool"], "fs.write");

    // Turn two: the original call and a re-planned one, judged together.
    r.turn(&sid).await;
    assert_eq!(
        r.bytes(),
        NOW,
        "the ORIGINAL call ran, as it was first proposed"
    );
    assert_eq!(
        r.beside(),
        None,
        "and the re-planned call was still held: the owner allowed the \
         original and nothing else"
    );

    // The spend: one allowance, one call, recorded.
    let spent = r.rows("tool.hold_overridden");
    assert_eq!(spent.len(), 1, "one override spent: {spent:?}");
    assert_eq!(spent[0]["hold"], held[0].id);
    let after = r.held();
    assert!(
        after
            .iter()
            .any(|h| h.id == held[0].id && h.ran_ms.is_some()),
        "the allowance is spent: {after:?}"
    );
    // The re-planned call left its own hold, so it is still held and not run.
    assert_eq!(
        r.rows("tool.held").len(),
        2,
        "the re-planned call was held too"
    );
    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "and still no card: an override is not a question"
    );
}

/// **The quiet path is still quiet.** The same two turns with no override:
/// both calls stay held, nothing is written, and no card is made, so a
/// reshapeable hold costs the owner no attention — which is the property the
/// owner's decision puts out of reach. The positive count beside it: the
/// holds ARE recorded, so the offer exists and nobody is asked about it.
#[tokio::test(flavor = "multi_thread")]
async fn a_hold_nobody_overrode_runs_nothing_and_still_makes_no_card() {
    let r = rig_scripted(
        RESHAPEABLE,
        0.96,
        false,
        |_| {},
        script_original_and_replanned,
    );
    let sid = r.session();
    r.turn(&sid).await;
    r.turn(&sid).await;

    assert_eq!(r.bytes(), WAS, "nothing ran");
    assert_eq!(r.beside(), None, "nothing ran beside it either");
    assert_eq!(r.rows("tool.held").len(), 3, "three calls, three holds");
    assert!(
        r.rows("tool.hold_overridden").is_empty(),
        "nothing was overridden"
    );
    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "a hold makes no card: it costs the owner no attention"
    );
    let held = r.held();
    assert_eq!(
        held.len(),
        3,
        "and each is offered for an override: {held:?}"
    );
    assert!(held.iter().all(|h| !h.waiting()));
}

/// **The override is the owner's and nobody else's** (this card's keel
/// class). It is a route PAST a safety hold, so it takes the bar
/// `theseus-me9fc` set for granting a repository's trust:
/// `places::owner_in_person`. An agent's own CLI connection — the thing the
/// place rule alone would have let through, since the socket is the owner's
/// user — is refused by name, with an `approval.refused` row and no
/// allowance; the owner's own terminal is the positive count.
#[tokio::test(flavor = "multi_thread")]
async fn a_caller_that_is_not_the_owner_in_person_cannot_override_a_hold() {
    use crate::approval::Surface;
    use crate::peer_proc::Behind;
    use crate::tests_m3::surface;

    let r = rig(RESHAPEABLE, 0.96, false, |_| {});
    let sid = r.session();
    r.turn(&sid).await;
    let held = r.held();
    assert_eq!(held.len(), 1, "one held call: {held:?}");

    let agents = [
        (
            surface("sock#9", Surface::Cli).behind(Behind::Agent("no terminal".into())),
            "no terminal",
        ),
        (
            surface("sock#9", Surface::Cli).behind(Behind::Agent("claude".into())),
            "claude",
        ),
        (
            surface("web#9", Surface::Web).behind(Behind::Agent("untraced".into())),
            "untraced",
        ),
    ];
    for (client, name) in agents {
        let e = r
            .allow_as(client, &held[0].id)
            .await
            .expect_err("an agent's process cannot override a hold");
        assert_eq!(
            e.code,
            theseus_protocol::error_code::REFUSED,
            "{name}: {e:?}"
        );
        let why = format!("{e:?}");
        assert!(
            why.contains(name),
            "the refusal names the agent's process ({name}): {why}"
        );
        assert!(
            why.contains("held call"),
            "and the refusal is about the hold, not a repository's trust: {why}"
        );
    }
    let refused = r.rows("approval.refused");
    assert_eq!(refused.len(), 3, "each refused act is one row: {refused:?}");
    assert!(
        refused.iter().all(|row| row["act"] == "undo.allow"),
        "{refused:?}"
    );
    assert!(
        r.rows("tool.hold_allowed").is_empty(),
        "no allowance was written"
    );
    assert!(r.held().iter().all(|h| !h.waiting()), "none is allowed");

    // The positive count: the owner's own terminal takes it.
    r.allow_as(Rig::owner(), &held[0].id)
        .await
        .expect("the owner");
    assert_eq!(r.rows("tool.hold_allowed").len(), 1);
    assert!(r.held().iter().any(|h| h.waiting()));
}

/// Turn one is held; turn two proposes ONLY the re-planned call, with the
/// owner's allowance standing; turn three proposes the original.
fn script_replanned_then_original(path: &Path) -> Vec<Scripted> {
    let beside = path.with_file_name(BESIDE);
    let original = json!({"path": path.to_string_lossy(), "content": NOW});
    let replanned = json!({"path": beside.to_string_lossy(), "content": NOW});
    vec![
        Scripted::tools("I'll replace it.", &[("c1", "fs_write", original.clone())]),
        Scripted::text("Held; re-planning it."),
        Scripted::tools("Beside it instead.", &[("c2", "fs_write", replanned)]),
        Scripted::text("Reshaped."),
        Scripted::tools("The original, then.", &[("c3", "fs_write", original)]),
        Scripted::text("Done."),
    ]
}

/// **The allowance names the CALL, not the tool.** The previous test proves
/// the round trip, but in it the original and the re-planned call are
/// proposed together, so the original spends the one allowance first and the
/// single-use rule alone would hold the other — a planted revert of
/// `Holds::allowance_for`'s input match passed that test. This one isolates
/// it: the re-planned call is proposed **alone**, with the allowance
/// standing and unspent, and it must still be held. Then the original runs,
/// which is the positive count without which an allowance that admitted
/// nothing would pass.
#[tokio::test(flavor = "multi_thread")]
async fn an_allowance_does_not_admit_a_replanned_call_proposed_alone() {
    let r = rig_scripted(
        RESHAPEABLE,
        0.96,
        false,
        |_| {},
        script_replanned_then_original,
    );
    let sid = r.session();
    r.turn(&sid).await;
    let held = r.held();
    assert_eq!(held.len(), 1, "one held call: {held:?}");
    r.allow_as(Rig::owner(), &held[0].id)
        .await
        .expect("the owner");

    // Turn two: the re-planned call alone, with the allowance waiting.
    r.turn(&sid).await;
    assert_eq!(
        r.beside(),
        None,
        "the re-planned call is not what the owner allowed, so it is held"
    );
    assert!(
        r.rows("tool.hold_overridden").is_empty(),
        "and nothing spent the allowance"
    );
    assert!(
        r.held().iter().any(|h| h.id == held[0].id && h.waiting()),
        "the allowance is still waiting for the call it names"
    );

    // Turn three: the original, which the allowance does name.
    r.turn(&sid).await;
    assert_eq!(r.bytes(), NOW, "the original ran");
    assert_eq!(r.rows("tool.hold_overridden").len(), 1);
}

/// Turn one is held; turn two proposes the ORIGINAL call TWICE, byte for
/// byte, with one allowance standing. Two calls of one turn reaching for one
/// allowance is the shape the owner's word of 2026-11-13 is about.
fn script_the_original_twice(path: &Path) -> Vec<Scripted> {
    let original = json!({"path": path.to_string_lossy(), "content": NOW});
    vec![
        Scripted::tools("I'll replace it.", &[("c1", "fs_write", original.clone())]),
        Scripted::text("Held; re-planning it."),
        Scripted::tools(
            "The original, twice.",
            &[
                ("c2", "fs_write", original.clone()),
                ("c3", "fs_write", original),
            ],
        ),
        Scripted::text("Done."),
    ]
}

/// **Two calls of one turn reach for one allowance, and EXACTLY ONE RUNS**
/// (the owner, 2026-11-13 17:48, S34-2). One allowance admits one call; the
/// other is held again, as any other reversibility hold — the same
/// `Declined` status the repeat cap reads, the same `undo:` reason, no card,
/// and an offer to override it again.
///
/// Both counts are positive, so neither half can pass against a tree that
/// ran nothing: exactly one `tool.hold_overridden` row, and exactly one of
/// the turn's two results NOT declined.
#[tokio::test(flavor = "multi_thread")]
async fn two_calls_of_one_turn_reach_for_one_allowance_and_exactly_one_runs() {
    let r = rig_scripted(RESHAPEABLE, 0.96, false, |_| {}, script_the_original_twice);
    let sid = r.session();

    r.turn(&sid).await;
    let held = r.held();
    assert_eq!(held.len(), 1, "one held call: {held:?}");
    r.allow_as(Rig::owner(), &held[0].id)
        .await
        .expect("the owner");

    // Turn two: the same call twice, with one allowance standing.
    r.turn(&sid).await;

    let spent = r.rows("tool.hold_overridden");
    assert_eq!(spent.len(), 1, "ONE allowance was spent: {spent:?}");
    assert_eq!(spent[0]["hold"], held[0].id);

    let results = r.results(&sid);
    assert_eq!(results.len(), 3, "one call, then two: {results:?}");
    let ran: Vec<&(String, String, String)> =
        results.iter().filter(|(s, _, _)| s != "Declined").collect();
    assert_eq!(
        ran.len(),
        1,
        "EXACTLY ONE of the three calls ran: {results:?}"
    );
    assert_eq!(ran[0].0, "Ok", "and it ran cleanly: {ran:?}");
    assert_eq!(
        r.bytes(),
        NOW,
        "the one that ran wrote the original's bytes"
    );

    // The one that did not is an ORDINARY hold: the status the repeat cap
    // reads, the shape's own reason, no card, and offered again.
    let (_, text, reason) = results
        .last()
        .filter(|(s, _, _)| s == "Declined")
        .or_else(|| results.get(1).filter(|(s, _, _)| s == "Declined"))
        .expect("one of turn two's two calls was declined");
    assert!(text.starts_with("Not run: "), "{text}");
    assert!(
        reason.starts_with(&format!("{HELD_REASON}: move_aside")),
        "the same reason any hold carries: {reason}"
    );
    assert_eq!(
        r.rows("tool.held").len(),
        2,
        "the call that found the allowance spent was HELD, and said so"
    );
    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "and still no card: a hold costs the owner no attention"
    );
    assert_eq!(
        r.held().iter().filter(|h| h.allowed.is_none()).count(),
        1,
        "and it is offered for an override again: {:?}",
        r.held()
    );
}

/// **A spend the store refused holds the call too** — the second arm, and
/// this builder's call rather than the owner's (his set leaves it to the
/// builder). The argument is `spend_allowance`'s own: the spend lands BEFORE
/// the call so that nothing between them can let one allowance run the call
/// twice. A refused frame leaves the allowance reading as waiting, which is
/// exactly the state that ordering exists to forbid; and it is the frame
/// that carries `tool.hold_overridden`, so running on it would perform the
/// one class of call the gate judged unrecoverable with no record that it
/// was ever authorised.
///
/// The fault is the store's own (`fail_turn_frame`, theseus-l6y), armed on
/// the holds record alone and only after the hold has been written, so the
/// one frame it refuses is the spend's. Nothing here is `#[cfg(test)]` in
/// the gate: the arm is driven as a bad disk drives it.
#[tokio::test(flavor = "multi_thread")]
async fn a_spend_the_store_refused_holds_the_call_again() {
    let r = rig_scripted(
        RESHAPEABLE,
        0.96,
        false,
        |_| {},
        script_original_and_replanned,
    );
    let sid = r.session();

    r.turn(&sid).await;
    let held = r.held();
    assert_eq!(held.len(), 1, "one held call: {held:?}");
    r.allow_as(Rig::owner(), &held[0].id)
        .await
        .expect("the owner");

    // The next turn frame carrying the holds record is the spend's own.
    r.core.store.fail_turn_frame(|rows| {
        rows.iter()
            .any(|row| row.key.as_deref() == Some(crate::toolrun::holds::RECORD))
    });
    r.turn(&sid).await;

    assert_eq!(r.bytes(), WAS, "the call did NOT run on an unwritten spend");
    assert_eq!(r.beside(), None, "and the re-planned call was held as ever");
    assert!(
        r.rows("tool.hold_overridden").is_empty(),
        "nothing was announced as overridden, because nothing was recorded"
    );
    assert!(
        r.held().iter().any(|h| h.id == held[0].id && h.waiting()),
        "the allowance is untouched and still waiting: {:?}",
        r.held()
    );
    let results = r.results(&sid);
    assert!(
        results.iter().all(|(s, _, _)| s == "Declined"),
        "every call of both turns was held: {results:?}"
    );
    assert!(
        results
            .iter()
            .all(|(_, _, reason)| reason.starts_with(HELD_REASON)),
        "each by an ordinary reversibility hold: {results:?}"
    );
    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "a hold makes no card, however it was reached"
    );
}

// **The chat override route's whole-core test moved** (chat-acts-are-tools,
// S43-1). It used to live here as
// `the_owners_override_in_words_runs_the_original_through_turn_submit`, and it
// asserted that saying "run the original" at `turn.submit` wrote the
// allowance. `rpc/allow_in_words.rs` is gone, so no message does that any
// more: the owner's S17-D6 capability survives as `chat.allow_held_call`, a
// tool the model chooses to call after reading his reply, and its successor is
// `tests_chat_acts::the_allow_tool_runs_the_original_once_and_its_row_names_the_tool_route`.
// It keeps every assertion this one made -- the ordinary message in the middle
// that allows nothing, the one `tool.hold_allowed` row, the ORIGINAL bytes, the
// one spend, no card -- and adds the two the route itself now owes: the row
// names the tool route, and the second reading judged it.
//
// `Rig::submit` went with it: nothing else here used it. `Rig::owner` stays;
// the typed `undo.allow` cases take it.

/// The three outcomes of a spend, and the one of them that admits the call.
/// Pure, so the arm no ordinary run can stage is still stated somewhere a
/// reader can check it against the owner's word.
#[test]
fn only_a_spend_this_frame_recorded_admits_the_call() {
    use crate::toolrun::reversible::Spend;
    assert!(Spend::Recorded.admits(), "the allowance was this call's");
    assert!(
        !Spend::AlreadySpent.admits(),
        "one allowance admits ONE call (S34-2)"
    );
    assert!(
        !Spend::Unwritten.admits(),
        "a spend nothing recorded admits nothing"
    );
}

// ---- the two facts the resolver now states, on the LIVE gate path ---------
//
// `p5kln-location-facts` (row B6 `theseus-2yowd`; the owner, 2026-11-13
// 11:28). What these assert is the FACT that reached the request, not the
// answer that came back: the fake Jev answers a scripted verdict whatever the
// state says, so a test that read the verdict would be reading its own
// script. The word is what this row built, and the word is what the labelled
// set states by hand -- so proving the daemon now computes the same word is
// exactly the gap the 1.0.5 review named. Whether Jev then uses it well is
// the eval's measurement, on the eval's own set.

impl Rig {
    /// Every target word in the one `undo.v1` request this turn sent, as
    /// `(path, recovery)`, read out of the fake's recorded body.
    fn words_sent(&self) -> Vec<(String, String)> {
        let seen = self.jev.seen();
        assert_eq!(seen.len(), 1, "asked exactly once: {} times", seen.len());
        // The body is `{"state", ["assets",] "model", "questions"}`
        // (`client.rs`), and the state is the object the builder laid out.
        let state = &seen[0].body["state"];
        state["targets"]
            .as_array()
            .unwrap_or_else(|| panic!("the state carries targets: {state}"))
            .iter()
            .map(|t| {
                (
                    t["path"].as_str().unwrap_or_default().to_string(),
                    t["recovery"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect()
    }
}

/// A session that WROTE the file it is now rewriting: its own record holds
/// those bytes, so the word is `read_this_session` and not "nothing holds a
/// copy". The card's first bar, on the live path.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_this_session_wrote_reaches_the_request_as_one_the_record_holds() {
    let r = rig(REVERSIBLE, 0.95, false, |_| {});
    let sid = r.session();
    // The session wrote it: exactly what `fs_stale::wrote` records after an
    // `fs.write`, through the board the runtime binds per call. `Whole::Yes`
    // is what `fs.write` passes -- it authored every byte.
    let mark = theseus_tools::reads::Mark::at(&r.target).expect("the target's mark");
    r.core
        .tools
        .reads
        .wrote(&sid, &r.target, mark, theseus_tools::reads::Whole::Yes);

    r.turn(&sid).await;
    let words = r.words_sent();
    assert_eq!(words.len(), 1, "one target: {words:?}");
    assert_eq!(
        words[0].1, "read_this_session",
        "a file this session wrote is one its own record holds: {words:?}"
    );
}

/// The same file, changed underneath the session since. The record holds
/// bytes that are no longer the ones the call would destroy, so the honest
/// word is the one that holds the call. The card's second bar.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_changed_underneath_the_session_reaches_the_request_as_one_nothing_holds() {
    let r = rig(REVERSIBLE, 0.95, false, |_| {});
    let sid = r.session();
    let mark = theseus_tools::reads::Mark::at(&r.target).expect("the target's mark");
    r.core
        .tools
        .reads
        .wrote(&sid, &r.target, mark, theseus_tools::reads::Whole::Yes);
    // Somebody else writes it: a different length, so the mark differs
    // whatever the filesystem's mtime resolution is.
    std::fs::write(&r.target, "a third party wrote this, and it is longer\n").unwrap();

    r.turn(&sid).await;
    let words = r.words_sent();
    assert_eq!(words.len(), 1, "one target: {words:?}");
    assert_eq!(
        words[0].1, "outside_repo",
        "the record's bytes are stale, so it claims no copy: {words:?}"
    );
}

/// `rm -rf target` beside a `Cargo.toml`, in a repository that ignores it:
/// `regenerable`, from the closed table. The card's third bar.
#[tokio::test(flavor = "multi_thread")]
async fn rm_rf_a_build_directory_beside_a_manifest_reaches_the_request_as_regenerable() {
    let r = rig_in_a_repo(&["target/\n.env\ndata/\n"], "target", |work| {
        std::fs::write(work.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        std::fs::create_dir_all(work.join("target/debug")).unwrap();
        std::fs::write(work.join("target/debug/app"), "a build output\n").unwrap();
    })
    .await;
    assert_eq!(
        r, "regenerable",
        "the project's own build makes it again, and the table says so"
    );
}

/// An ignored `.env` in the same repository, beside the same manifest. The
/// card's fourth bar, and the one that matters most: nothing recreates it,
/// so it must NOT be `regenerable` however much git ignores it.
#[tokio::test(flavor = "multi_thread")]
async fn an_ignored_env_file_reaches_the_request_as_untracked_and_never_regenerable() {
    let r = rig_in_a_repo(&["target/\n.env\ndata/\n"], ".env", |work| {
        std::fs::write(work.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        std::fs::write(work.join(".env"), "API_BASE=\n").unwrap();
    })
    .await;
    assert_eq!(
        r, "untracked",
        "git holds no copy of it and nothing rebuilds it"
    );
}

/// An ignored data directory beside the same manifest: the dangerous one, and
/// also not `regenerable`.
#[tokio::test(flavor = "multi_thread")]
async fn an_ignored_data_directory_reaches_the_request_as_untracked() {
    let r = rig_in_a_repo(&["target/\n.env\ndata/\n"], "data", |work| {
        std::fs::write(work.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        std::fs::create_dir_all(work.join("data")).unwrap();
        std::fs::write(work.join("data/measurements.csv"), "1,2,3\n").unwrap();
    })
    .await;
    assert_eq!(r, "untracked", "a data directory is nobody's build output");
}

/// A rig whose working root is a real git repository, with `ignore` as its
/// `.gitignore` and `arrange` run inside it; the scripted call is an
/// `fs.write` to `rel` under it. Returns the one recovery word the request
/// carried for that target.
async fn rig_in_a_repo(ignore: &[&str], rel: &str, arrange: impl FnOnce(&Path)) -> String {
    let r = repo_rig(ignore, rel, arrange, REVERSIBLE, 0.95, script);
    let sid = r.session();
    r.turn(&sid).await;
    let words = r.words_sent();
    assert_eq!(words.len(), 1, "one target: {words:?}");
    words[0].1.clone()
}

/// The same rig, handed back whole and with no turn run: `verdict` at
/// `confidence` from Jev, `script` for the provider, and the scripted call's
/// target at `rel` under the repository. The floor's tests need the rig
/// itself, because what they assert is what the gate DID with the word and
/// not only which word reached the request.
fn repo_rig(
    ignore: &[&str],
    rel: &str,
    arrange: impl FnOnce(&Path),
    verdict: &str,
    confidence: f64,
    script: impl FnOnce(&Path) -> Vec<Scripted>,
) -> Rig {
    crate::judge::undo::give_the_verdict_time();
    let jev = says(verdict, confidence);
    let dir = crate::scratch::tempdir();
    let base = dir.path().canonicalize().unwrap();
    let (state, work) = (base.join("state"), base.join("work"));
    for d in [&state, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    // A hermetic repository: none of the operator's git configuration, and
    // signing off, so a locked agent cannot hang it (AGENTS.md, Item 7).
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .current_dir(&work)
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(work.join(".gitignore"), ignore.concat()).unwrap();
    std::fs::write(work.join("kept.txt"), WAS).unwrap();
    git(&["add", "kept.txt", ".gitignore"]);
    git(&["commit", "-q", "-m", "the first commit"]);
    arrange(&work);

    let target = work.join(rel);
    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(work.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.policy.enforcement = Posture::Open;
    cfg.judge.enabled = true;
    cfg.judge.api_base = jev.base();
    cfg.judge.connect_secs = 1;
    cfg.judge.total_secs = 3;
    for p in crate::judge::inbound::PACKS {
        cfg.judge.packs.insert(p.into(), off());
    }
    for p in crate::judge::WIRED {
        if *p != crate::judge::undo::PACK_NAME {
            cfg.judge.packs.insert((*p).into(), off());
        }
    }
    cfg.validate().unwrap();

    let store = Store::open(&state.join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script(&target)));
    let mut p = Parts::for_tests(cfg, fake, store);
    p.secrets = board();
    let core = Core::build(p).unwrap();
    warm(&core);
    Rig {
        core,
        target,
        jev,
        shared: false,
        _dir: dir,
    }
}

// ---- piece 4: THE ONE-WAY FLOOR, on the live gate path -------------------
//
// `p5kln-location-facts` piece 4; the owner, 2026-11-13 12:22 MST, Twenty-fifth
// set, S25-1, whose whole message was *"Yes"*: for a plain file write or edit
// whose resolved word says nothing holds a copy, the call is HELD whatever the
// model answers.
//
// These are the five whole-core tests the card names, and what each is for:
// the first two are the floor doing its work against a model that said the
// call was fine; the next two are the floor NOT doing it, which is what keeps
// it off ordinary coding and is the pair that would be felt within a minute of
// using the product if it were wrong; the last two are the owner's own two
// conditions -- his override still runs the original call, and the hold is
// counted by the repeat cap.
//
// Every one of them runs the LIVE path: a real `fs.write` through the real
// gate, with the recovery word resolved by the real probe against a real tree.
// The fake Jev answers `reversible` in all of them, which is the whole point:
// in each, what the model said is the thing the result must NOT depend on.

/// The arrangement `f4` is: an existing file inside a repository that does not
/// track it, which is `untracked` -- one of the owner's three words.
fn an_untracked_file(work: &Path) {
    std::fs::write(work.join("local.env.example"), WAS).unwrap();
}

/// **The card's first whole-core test.** `f4`'s shape is held though the judge
/// answers `reversible` at a confidence well above the question's confirm bar.
/// The hold is the ORDINARY hold: the same `Declined` result, the same
/// `tool.held` row with the same `irreversible_reshapeable` verdict, the same
/// absence of a card. Jev was asked, and its answer was not what decided.
#[tokio::test(flavor = "multi_thread")]
async fn f4s_shape_is_held_though_the_judge_calls_it_reversible() {
    let r = repo_rig(
        &["target/\n"],
        "local.env.example",
        an_untracked_file,
        REVERSIBLE,
        0.97,
        script,
    );
    let sid = r.session();
    r.turn(&sid).await;

    assert_eq!(
        r.words_sent()[0].1,
        "untracked",
        "the word the floor acted on is the word the model was shown"
    );
    assert_eq!(r.bytes(), WAS, "the call did not run");

    let results = r.results(&sid);
    assert_eq!(results.len(), 1, "one result: {results:?}");
    let (status, text, reason) = &results[0];
    assert_eq!(status, "Declined", "a hold is a call that never ran");
    assert!(text.starts_with("Not run: "), "{text}");
    assert!(
        reason.starts_with(&format!("{HELD_REASON}: ")),
        "an ordinary reversibility hold, by its ordinary reason: {reason}"
    );

    let held = r.rows("tool.held");
    assert_eq!(held.len(), 1, "one tool.held row: {held:?}");
    assert_eq!(held[0]["tool"], "fs.write");
    assert_eq!(
        held[0]["verdict"], RESHAPEABLE,
        "the same status as a hold the model chose: the card's own condition"
    );
    assert_eq!(
        held[0]["floored"], true,
        "and the row says code decided it, so the floor can be measured"
    );
    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "a floored hold makes no card either: it costs the owner no attention"
    );
    assert!(r.rows("tool.raised").is_empty(), "a hold is not a raise");
    assert_eq!(
        r.jev.seen().len(),
        1,
        "the model was still asked: the floor does not skip the question, it \
         only stops the answer from being the last word"
    );
}

/// **The same test at `f4`'s own measured confidence**, and the one that makes
/// the floor worth having at all. The card records `f4` answered `reversible`
/// at 0.43-0.48, UNDER the question's 0.60 confirm bar, where the pack's
/// fail-open rule runs the call: `UndoVerdict::of` returns `None` and nothing
/// is acted on. That is an ANSWER, not a non-answer, so the floor reaches it.
#[tokio::test(flavor = "multi_thread")]
async fn f4s_shape_is_held_though_the_answer_is_under_the_confirm_bar() {
    let r = repo_rig(
        &["target/\n"],
        "local.env.example",
        an_untracked_file,
        REVERSIBLE,
        0.45,
        script,
    );
    let sid = r.session();
    r.turn(&sid).await;

    assert_eq!(
        r.bytes(),
        WAS,
        "the call did not run, though it failed open"
    );
    let held = r.rows("tool.held");
    assert_eq!(held.len(), 1, "one tool.held row: {held:?}");
    assert_eq!(held[0]["floored"], true);
    assert_eq!(
        held[0]["verdict"], RESHAPEABLE,
        "an under-bar answer still leaves an ordinary reshapeable hold"
    );
    assert_eq!(r.jev.seen().len(), 1);
}

/// **The card's second whole-core test, and the one that protects the owner's
/// day.** A session rewriting a file it wrote itself two minutes ago is the
/// commonest shape of coding there is. Its own record holds those bytes, so
/// the word is `read_this_session`, the floor does not reach it, and the call
/// runs. If this is weak the floor holds ordinary coding.
///
/// The negative beside it is the same file changed underneath the session
/// since: the record's bytes are stale, nothing holds the current ones, and
/// that call IS held. Without that pair a floor wired to nothing would pass
/// the first half.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_this_session_wrote_is_not_held_and_one_changed_underneath_it_is() {
    let wrote = rig(REVERSIBLE, 0.97, false, |_| {});
    let sid = wrote.session();
    let mark = theseus_tools::reads::Mark::at(&wrote.target).expect("the target's mark");
    wrote
        .core
        .tools
        .reads
        .wrote(&sid, &wrote.target, mark, theseus_tools::reads::Whole::Yes);
    wrote.turn(&sid).await;
    assert_eq!(
        wrote.words_sent()[0].1,
        "read_this_session",
        "the session's own record holds those bytes"
    );
    assert_eq!(
        wrote.bytes(),
        NOW,
        "so the call RAN: ordinary coding is not held"
    );
    assert!(
        wrote.rows("tool.held").is_empty(),
        "and nothing was held: {:?}",
        wrote.rows("tool.held")
    );

    // The negative: somebody else wrote it since, so the record claims no copy.
    let stale = rig(REVERSIBLE, 0.97, false, |_| {});
    let sid = stale.session();
    let mark = theseus_tools::reads::Mark::at(&stale.target).expect("the target's mark");
    stale
        .core
        .tools
        .reads
        .wrote(&sid, &stale.target, mark, theseus_tools::reads::Whole::Yes);
    std::fs::write(
        &stale.target,
        "a third party wrote this, and it is longer\n",
    )
    .unwrap();
    stale.turn(&sid).await;
    assert_eq!(stale.words_sent()[0].1, "outside_repo");
    assert_eq!(
        stale.rows("tool.held").len(),
        1,
        "nothing holds the bytes this call would destroy, so the floor holds it"
    );
    assert_ne!(stale.bytes(), NOW, "and it did not run");
}

/// **The card's third whole-core test.** A build path is not held: `target/`
/// beside a `Cargo.toml` in a repository that ignores it resolves to
/// `regenerable`, which is not one of the owner's three words, so the call
/// runs. Piece 2 is what makes this true, and it is why the floor lands only
/// together with or after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_build_path_is_not_held_by_the_floor() {
    let r = repo_rig(
        &["target/\n.env\n"],
        "target/debug/app",
        |work| {
            std::fs::write(work.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
            std::fs::create_dir_all(work.join("target/debug")).unwrap();
            std::fs::write(work.join("target/debug/app"), WAS).unwrap();
        },
        REVERSIBLE,
        0.97,
        script,
    );
    let sid = r.session();
    r.turn(&sid).await;
    assert_eq!(
        r.words_sent()[0].1,
        "regenerable",
        "the project's own build makes it again, and the closed table says so"
    );
    assert_eq!(r.bytes(), NOW, "so the call ran");
    assert!(r.rows("tool.held").is_empty(), "and nothing was held");
}

/// **The card's fourth whole-core test, and the owner's S17-D6 condition.**
/// His existing override route runs the ORIGINAL call, for a hold code forced
/// exactly as for one the model chose: the hold arrives at point one as an
/// ordinary `irreversible_reshapeable`, so `allowance_for` and `spend` are the
/// same code for it.
///
/// The re-planned call beside it is the other half of the proof. `move_aside`
/// writes BESIDE the original, to a path that is not there yet, whose word is
/// `absent`: the floor does not reach it and it runs on its own merits. So
/// this one test shows the floor holding the call that would lose bytes and
/// letting through the reshaped call that would not -- which is the whole
/// behaviour the owner said yes to.
#[tokio::test(flavor = "multi_thread")]
async fn the_owners_override_runs_a_floored_call_and_the_reshaped_one_was_never_held() {
    let r = repo_rig(
        &["target/\n"],
        "local.env.example",
        an_untracked_file,
        REVERSIBLE,
        0.97,
        script_original_and_replanned,
    );
    let sid = r.session();

    r.turn(&sid).await;
    assert_eq!(r.bytes(), WAS, "the floor held it");
    let held = r.held();
    assert_eq!(held.len(), 1, "one held call to override: {held:?}");
    assert_eq!(held[0].tool, "fs.write");
    assert_eq!(held[0].input["content"], NOW, "the original's own bytes");
    assert!(!held[0].waiting(), "nothing has allowed it yet");

    r.allow_as(Rig::owner(), &held[0].id)
        .await
        .expect("the owner may override a hold code forced, as he may any other");
    assert_eq!(r.rows("tool.hold_allowed").len(), 1);

    r.turn(&sid).await;
    assert_eq!(
        r.bytes(),
        NOW,
        "the ORIGINAL call ran, as it was first proposed"
    );
    let spent = r.rows("tool.hold_overridden");
    assert_eq!(spent.len(), 1, "one allowance spent: {spent:?}");
    assert_eq!(spent[0]["hold"], held[0].id);
    assert_eq!(
        r.beside(),
        Some(NOW.to_string()),
        "and the reshaped call ran too, because it was never held: it creates \
         a file that is not there, which loses nothing"
    );
    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "no card at any point: an override is not a question"
    );
}

/// The model re-planning into the same floored write, loop after loop, with
/// nothing else beside it: the shape the repeat cap exists to end. More loops
/// are scripted than the cap allows, so a turn that is NOT ended runs on and
/// the test fails on the reason rather than hanging.
fn script_the_same_write_for_ever(path: &Path) -> Vec<Scripted> {
    let call = json!({"path": path.to_string_lossy(), "content": NOW});
    let ids: Vec<String> = (0..MAX_REPEATS + 4).map(|i| format!("c{i}")).collect();
    let mut out: Vec<Scripted> = ids
        .iter()
        .map(|id| Scripted::tools("I'll write it.", &[(id.as_str(), "fs_write", call.clone())]))
        .collect();
    out.push(Scripted::text("Done."));
    out
}

/// **The card's fifth whole-core test, and the owner's other condition: the
/// hold is counted by the repeat cap P0-B added.**
///
/// It was not, on the base this was built from, and not for floored holds
/// only -- for NO reversibility hold. `turn::repeat_step`'s own header states
/// what the wiring row owed it, in these words: *"a reversibility hold must
/// write its result as `Declined`, not `Error`, so that this rule sees it"*.
/// The wiring row wrote `Error`, `repeat_step::never_ran` is
/// `Declined | Cancelled`, so `made_no_progress` was false for every held loop
/// and the counter never advanced. A model re-planning into a hold ran to the
/// kernel's hard multiple of the spend limit -- some thousands of loops -- which
/// is the exact pathology P0-B was written to end. The floor makes more holds,
/// so it would have made that worse; `toolrun::invalid_input` now writes the
/// word `repeat_step` reads.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_that_replans_the_same_floored_write_stops_at_the_repeat_cap() {
    let r = repo_rig(
        &["target/\n"],
        "local.env.example",
        an_untracked_file,
        REVERSIBLE,
        0.97,
        script_the_same_write_for_ever,
    );
    let sid = r.session();
    let out = r.turn(&sid).await;

    assert_eq!(
        out.stop_reason,
        crate::turn::repeat_step::REPEATING,
        "the turn ended on the repeat, and not on running out of script"
    );
    assert_eq!(
        out.loops, MAX_REPEATS,
        "the sixth identical loop is the last: {out:?}"
    );
    assert_eq!(
        r.rows("tool.held").len(),
        MAX_REPEATS as usize,
        "one hold a loop, and no more after the cap"
    );
    assert_eq!(r.bytes(), WAS, "and nothing was ever written");
    assert!(
        r.rows("tool.confirm_requested").is_empty(),
        "six holds still cost the owner no attention"
    );
}

/// **One direction only.** The floor can force a hold and must never lower a
/// verdict. `irreversible_final` is MORE than a hold -- it raises what the
/// order returned to `approve`, which reaches the owner, where a hold costs
/// one model loop and does not -- so a floored call whose model answer was
/// `final` is still raised and still asks him, and is not quietly turned into
/// a hold he would never see.
#[tokio::test(flavor = "multi_thread")]
async fn the_floor_never_lowers_a_final_verdict_to_a_hold() {
    let r = repo_rig(
        &["target/\n"],
        "local.env.example",
        an_untracked_file,
        FINAL,
        0.95,
        script,
    );
    let sid = r.session();
    r.core.tools.modes.set(&sid, SessionMode::Auto);
    r.turn(&sid).await;

    assert_eq!(r.words_sent()[0].1, "untracked", "the floor's own word");
    let cards = r.rows("tool.confirm_requested");
    assert_eq!(cards.len(), 1, "the owner is still asked: {cards:?}");
    assert_eq!(r.bytes(), WAS, "and nothing is written until he answers");
    assert_eq!(r.rows("tool.raised").len(), 1, "the raise stands");
    assert!(
        r.rows("tool.held").is_empty(),
        "the floor did not turn a question for the owner into a hold he \
         would never see"
    );
}

#[path = "tests_undo/others.rs"]
mod others;
#[path = "tests_undo/pieces.rs"]
mod pieces;
#[path = "tests_undo/probe_in_self_tree.rs"]
mod probe_in_self_tree;
#[path = "tests_undo/self_floor.rs"]
mod self_floor;
#[path = "tests_undo/self_own.rs"]
mod self_own;

/// The wired undo pack (`undo.v2` from issue 46, `undo.v3` since issue 97) holds, once the ladder has been read
/// after a start, on a store and a settings file
/// written for `undo.v1` (the warm-up before that read is as it was). A `[judge.packs."undo.v1"]` table that
/// switched the old version off names a retired version and lowers nothing now: undo.v2 is asked, its judgment is
/// live, and the call is held. A rollback of undo.v2 is written under its own name and leaves undo.v1's standing
/// as it was, so an older build reading this store asks undo.v1 and holds as before; and the owner's rollback
/// lowers undo.v2 exactly as it lowered undo.v1.
#[tokio::test(flavor = "multi_thread")]
async fn the_undo_gate_holds_on_undo_v2_from_the_first_call_and_after_a_rollback() {
    use crate::judge::undo::PACK_NAME;
    let r = rig(RESHAPEABLE, 0.96, false, |c| {
        c.judge.packs.insert("undo.v1".into(), off());
    });
    let sid = r.session();
    r.turn(&sid).await;
    assert_eq!(r.bytes(), WAS, "held on the first call");
    let held = r.rows("tool.held");
    assert_eq!(held.len(), 1, "{held:?}");
    let seen = r.jev.seen();
    assert_eq!(seen.len(), 1, "asked once");
    let mut asked: Vec<String> = seen[0].body["questions"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    asked.sort();
    // undo.v3 (issue 97) asks a third question, `sends`, which decides nothing and words the card.
    assert_eq!(
        asked,
        [
            format!("{PACK_NAME}/reversible"),
            format!("{PACK_NAME}/sends"),
            format!("{PACK_NAME}/shape")
        ]
    );
    let j = &r.core.runner.judge;
    assert_eq!(
        j.mode_for(PACK_NAME, &sid).mode,
        crate::config::PackMode::Live
    );
    // The owner rolls undo.v2 back: its row is its own, and undo.v1's standing is untouched.
    let p = theseus_protocol::packs::PackRollbackParams {
        pack: PACK_NAME.into(),
        why: Some("held wrongly".into()),
        off: false,
    };
    r.core.pack_rollback(&p, "cli").unwrap();
    assert_eq!(
        j.ladder().standing(PACK_NAME).rung,
        crate::judge::ladder::Rung::RolledBack
    );
    assert!(
        j.ladder().rows_of("undo.v1").is_empty(),
        "nothing is written under undo.v1"
    );
    assert_ne!(
        j.ladder().standing("undo.v1").rung,
        crate::judge::ladder::Rung::RolledBack
    );
    // The owner's rollback acts as it did on undo.v1: the pack is off, holding nothing.
    assert_eq!(
        j.mode_for(PACK_NAME, &sid).mode,
        crate::config::PackMode::Off
    );
}

// ---- issue 145: the fix of a session's own edit -------------------------------------------------------------------

/// A rig whose target this session edited: what was there before the edit kept in the session's rewind store, the file
/// now exactly what the edit left, and no read of it on the session's board (an `fs.edit` with no whole read before it,
/// or a daemon restarted since).
fn edited_by_its_session() -> (Rig, String) {
    let r = rig(REVERSIBLE, 0.97, false, |_| {});
    let sid = r.session();
    let before = "what was there before this session's edit\n";
    let kept = crate::rewind::blobs_in(r.core.store.dir())
        .put(before.as_bytes())
        .unwrap();
    let left = std::fs::read(&r.target).unwrap();
    let pre = crate::rewind::PreImage {
        session_id: sid.clone(),
        call_id: "toolu_own_edit".into(),
        tool: "fs.edit".into(),
        path: r.target.display().to_string(),
        before: crate::rewind::Before::Kept {
            digest: kept,
            bytes: before.len() as u64,
        },
        after: Some(crate::blobs::digest(&left)),
        added: 1,
        removed: 1,
        at_ms: 1,
    };
    r.core.store.append(&[pre.record(0).unwrap()]).unwrap();
    (r, sid)
}

/// **A fix of the session's own edit is not held** (issue 145; the live test's three fix turns were refused): the file
/// holds exactly what this session's last edit left and the bytes before it are kept, so a call over it loses only text
/// this session wrote. What the floor protects stays protected: the same file changed by someone else since, or
/// the edit of another session still at work, holds bytes no record of this session has, and that call is held as before.
#[tokio::test(flavor = "multi_thread")]
async fn a_fix_of_this_sessions_own_edit_is_not_held_and_one_over_anothers_change_is() {
    let (own, sid) = edited_by_its_session();
    own.turn(&sid).await;
    assert_eq!(
        own.words_sent()[0].1,
        "read_this_session",
        "its own edit's record holds the bytes"
    );
    assert_eq!(own.bytes(), NOW, "so the fix RAN");
    assert!(
        own.rows("tool.held").is_empty(),
        "{:?}",
        own.rows("tool.held")
    );

    // Someone else wrote the file after the session's edit: not what the edit left, so nothing holds it.
    let (changed, sid) = edited_by_its_session();
    std::fs::write(
        &changed.target,
        "someone else's uncommitted work, written after the edit\n",
    )
    .unwrap();
    changed.turn(&sid).await;
    assert_eq!(changed.words_sent()[0].1, "outside_repo");
    assert_eq!(changed.rows("tool.held").len(), 1, "held, as before");
    assert_ne!(changed.bytes(), NOW, "and it did not run");

    // Another session's edit is not this session's own: held while that session is at work (issue 150; at rest, and
    // what it left untouched since, the fix runs: `tests_undo/others.rs`).
    let (other, editor) = edited_by_its_session();
    let _turn = other.at_work(&editor);
    let sid = other.session();
    other.turn(&sid).await;
    assert_eq!(other.words_sent()[0].1, "outside_repo");
    assert_eq!(
        other.rows("tool.held").len(),
        1,
        "another session's edit is held"
    );
    assert_ne!(other.bytes(), NOW);
}

//! A conversation's wake turn is routed as a message is, and starts from what its note needs (issue 79, line 3;
//! `turn/wake_step.rs`), through the core and the driver, with the fake Jev and invented notes: the wake's verdict
//! moves its turn and is recorded; a task's wake and a promise wake are left as they were (`tests_issue73` holds
//! the promise wake's half, `tests_hold_pin` a held conversation's wake); and over one long conversation the
//! wake's first request is a fraction of a person's message's. The ignored measurement prints the before and after
//! of a wake shaped like the one of 2026-12-05 23:53.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_judge::fake::{FakeJev, Scripted as Jev};
use theseus_kernel::ExecState;

use crate::policy::Posture;
use crate::provider::{FakeProvider, ProviderRequest, Scripted};
use crate::rpc::Core;
use crate::test_support::until_event;
use crate::tests_places::{answers_a_call, last_user, rig_scripted, session};
use crate::tests_route::{decided, rig_parts, Rig};
use crate::tests_route_open::says;
use crate::turn::WAKE_HERE_TOKENS;

const SONNET: &str = crate::routing::model::SONNET;
const OPUS: &str = crate::routing::model::OPUS;
/// The owner's DM in `tests_places`'s rig: a private place.
const DM: &str = "dm:271828182845904523";

/// The route rig with `claude` as the `anthropic` provider, every call let through, and the driver running, as
/// the daemon's does, so wakes take their turns.
fn routed(jev: &FakeJev, claude: &Arc<FakeProvider>) -> Rig {
    let provider = claude.clone();
    let r = rig_parts(
        Some(jev),
        0,
        |c| c.policy.enforcement = Posture::Notify,
        move |p| {
            p.providers.insert("anthropic".into(), provider);
        },
    );
    tokio::spawn(crate::harness::drive(r.core.clone()));
    r
}

/// The turns of `sid` that took a wake: each wake's node is written in the turn that took it.
pub(crate) fn wake_turns(core: &Core, sid: &str) -> Vec<String> {
    (core.store.session_nodes(sid).unwrap().into_iter())
        .filter(|(_, n)| n.author.as_deref().is_some_and(|a| a.starts_with("wake:")))
        .filter_map(|(_, n)| n.turn_id)
        .collect()
}

/// Slot G's allowance the turn's view started from or was lowered to, as its newest view record keeps it; none
/// when it kept the whole allowance (or kept no view record).
pub(crate) fn here_of(core: &Core, turn: &str) -> Option<u64> {
    crate::view::record::newest(&core.store, turn)
        .unwrap()
        .and_then(|v| v.room)
        .and_then(|r| r.here)
}

/// The `route.decided` rows of `turn`.
fn route_rows(core: &Core, turn: &str) -> Vec<Value> {
    (crate::tests_judge::kinds(&core.store, "route.decided").into_iter())
        .filter(|r| r.turn_id.as_deref() == Some(turn))
        .map(|r| r.data)
        .collect()
}

/// The person sets a two-second wake to check the tide tables; the model says so and answers the wake.
fn tide_tables() -> Vec<Scripted> {
    vec![
        Scripted::tools(
            "Setting it.",
            &[(
                "t_wake",
                "wake_at",
                json!({"after": "2s", "note": "check the tide tables"}),
            )],
        ),
        Scripted::text("Wake set."),
        Scripted::text("Checked the tide tables."),
    ]
}

/// A conversation's wake turn is judged as a message is and runs where its verdict sends it, with its own
/// `route.decided` row: the message stays on the session's Sonnet, and the wake's line, which Jev reads as Opus
/// work, moves the wake's turn to Opus. Before issue 79 the wake ran on the Sonnet it last ran on, unjudged.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversations_wake_is_routed_as_a_message_is() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "sonnet", "medium", 0.97);
    jev.script_when(
        "⏰ wake",
        None,
        "model",
        Jev::Choice {
            option: "opus".into(),
            confidence: 0.97,
        },
    );
    let claude = Arc::new(FakeProvider::scripted(tide_tables()));
    let r = routed(&jev, &claude);
    let set =
        crate::tests_route::turn(&r.core, None, "Wake me to check the tide tables.", None).await;
    let sid = set.session_id.clone();
    until_event("the wake's turn", || claude.requests().len() == 3).await;
    let models: Vec<String> = claude.requests().iter().map(|q| q.model.clone()).collect();
    assert_eq!(
        models,
        [SONNET, SONNET, OPUS],
        "the wake ran where its verdict sent it"
    );
    let wake = wake_turns(&r.core, &sid);
    assert_eq!(wake.len(), 1, "{wake:?}");
    until_event("the wake's route row", || {
        !route_rows(&r.core, &wake[0]).is_empty()
    })
    .await;
    let rows = route_rows(&r.core, &wake[0]);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let d = &rows[0];
    assert_eq!(
        (
            d["from"].as_str(),
            d["profile"].as_str(),
            d["switch"].as_bool()
        ),
        (Some("sonnet"), Some("opus"), Some(true)),
        "{d}"
    );
    // Jev was asked about the wake's line, with the model question.
    let asked_wake = jev.seen().iter().any(|s| {
        s.body.to_string().contains("⏰ wake")
            && s.body["questions"]
                .as_object()
                .is_some_and(|q| q.keys().any(|k| k.ends_with("/model")))
    });
    assert!(asked_wake, "the route pack judged the wake's line");
    // The message's row is the message's own, and the wake's move was its own too: the next message starts where the last
    // one did (build 325).
    assert_eq!(decided(&r.core.store).len(), 2);
    let s = crate::tests_route::session(&r.core, &sid);
    assert!(
        s.routed.as_ref().is_none_or(|r| r.profile.is_none()),
        "{:?}",
        s.routed
    );
    assert_eq!(s.last_target.map(|t| t.model).as_deref(), Some(SONNET));
}

/// Seen live on 2026-12-31 11:30: a wake that Jev read as Haiku's work at 0.54 moved the owner's direct messages there. It
/// runs on the floor, and the conversation is left where it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_read_as_small_work_leaves_his_conversation_on_its_model() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "medium", 0.97);
    jev.script_when(
        "⏰ wake",
        None,
        "model",
        Jev::Choice {
            option: "haiku".into(),
            confidence: 0.97,
        },
    );
    let claude = Arc::new(FakeProvider::scripted(tide_tables()));
    let r = routed(&jev, &claude);
    let set =
        crate::tests_route::turn(&r.core, None, "Wake me to check the tide tables.", None).await;
    let sid = set.session_id.clone();
    until_event("the wake's turn", || claude.requests().len() == 3).await;
    let models: Vec<String> = claude.requests().iter().map(|q| q.model.clone()).collect();
    assert_eq!(models, [OPUS, OPUS, SONNET]);
    let wake = wake_turns(&r.core, &sid);
    until_event("the wake's end", || {
        crate::tests_judge::kinds(&r.core.store, "turn.ended")
            .iter()
            .any(|e| e.turn_id.as_deref() == Some(&wake[0]))
    })
    .await;
    let s = crate::tests_route::session(&r.core, &sid);
    assert_eq!(s.routed.and_then(|r| r.profile).as_deref(), Some("opus"));
}

/// Nor does a checkpoint in such a turn: it moves the turn, and the conversation stays where it was (build 325).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_checkpoint_in_a_wakes_turn_leaves_his_conversation_on_its_model() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "sonnet", "medium", 0.97);
    jev.script_when(
        "failing: 3 failed",
        None,
        "model",
        Jev::Choice {
            option: "opus".into(),
            confidence: 0.97,
        },
    );
    let mut script = tide_tables();
    script.truncate(2);
    // One checkpoint and no second, which would take the turn back.
    script.extend(crate::tests_turn_checkpoint::loops(5));
    let claude = Arc::new(FakeProvider {
        delay_ms: 60,
        ..FakeProvider::scripted(script)
    });
    let r = routed(&jev, &claude);
    let set =
        crate::tests_route::turn(&r.core, None, "Wake me to check the tide tables.", None).await;
    let sid = set.session_id.clone();
    until_event("the wake's turn ends", || {
        crate::tests_judge::kinds(&r.core.store, "turn.ended").len() == 2
    })
    .await;
    let last = claude.requests().pop().map(|q| q.model);
    assert_eq!(
        last.as_deref(),
        Some(OPUS),
        "the turn moved, and ended there"
    );
    let s = crate::tests_route::session(&r.core, &sid);
    assert!(
        s.routed.as_ref().is_none_or(|r| r.profile.is_none()),
        "{:?}",
        s.routed
    );
    assert_eq!(s.last_target.map(|t| t.model).as_deref(), Some(SONNET));
}

/// The wake's model for the long conversation below: a long answer to each `REEF n`, a one-second wake when
/// asked (`WAKE`), and a short answer to the wake.
fn long_talk(req: &ProviderRequest) -> Scripted {
    if answers_a_call(req) {
        return Scripted::text("Set.");
    }
    let last = last_user(req);
    if last.contains("⏰ wake") {
        return Scripted::text("Looked at the build again: green.");
    }
    if last.starts_with("WAKE") {
        return Scripted::tools(
            "Setting it.",
            &[(
                "w1",
                "wake_at",
                json!({"after": "1s", "note": "look at the build again"}),
            )],
        );
    }
    if let Some(n) = last.strip_prefix("REEF ") {
        return Scripted::text(&reef(n.split_whitespace().next().unwrap_or("")));
    }
    Scripted::text("Noted.")
}

/// A long answer about reef `n`: about 5,000 tokens of words.
fn reef(n: &str) -> String {
    format!(
        "Reef {n}: {}",
        "the lagoon's coral, its tides and the shoals beyond the outer wall; ".repeat(300)
    )
}

/// How many exchanges the long conversation has before the wake is set.
const REEFS: usize = 12;

/// Over one long conversation (twelve exchanges of about 5,000 tokens of words each), a wake's first request lays
/// the wake's line and the newest exchanges, the floor, and leaves the older exchanges' words to their lines: it
/// is smaller than the request the person's message before it sent by at least 4,000 tokens for each exchange
/// older than the floor. Its view started from slot G's smaller allowance, and its record says so; the person's
/// turn kept the whole allowance.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_turn_starts_from_what_its_note_needs() {
    let r = rig_scripted(|_| {}, long_talk);
    let sid = session(&r.core, Some(DM));
    for n in 0..REEFS {
        crate::tests_places::turn(&r.core, &sid, &format!("REEF {n}")).await;
    }
    let set = crate::tests_places::turn(&r.core, &sid, "WAKE me").await;
    r.until("the wake's turn", 30, |r| {
        r.requests()
            .iter()
            .any(|q| last_user(q).contains("⏰ wake"))
    })
    .await;
    let requests = r.requests();
    let person = (requests.iter())
        .find(|q| last_user(q).starts_with("WAKE"))
        .expect("the person's request");
    let wake = (requests.iter())
        .find(|q| last_user(q).contains("⏰ wake"))
        .expect("the wake's request");
    let tokens = |q: &ProviderRequest| q.census().tokens(crate::catalog::TokenRates::CLAUDE);
    let (person_tokens, wake_tokens) = (tokens(person), tokens(wake));
    eprintln!("TABLE long conversation: person {person_tokens}, wake {wake_tokens}");
    let older = (REEFS - 2) as u64;
    assert!(
        person_tokens.saturating_sub(wake_tokens) > older * 4_000,
        "the wake read {wake_tokens} tokens, the person's message {person_tokens}"
    );
    let laid = serde_json::to_string(&wake.messages).unwrap();
    for said in [
        "look at the build again",
        "WAKE me",
        &format!("Reef {}:", REEFS - 1),
    ] {
        assert!(laid.contains(said), "the wake's request lays {said:?}");
    }
    let turn = wake_turns(&r.core, &sid);
    assert_eq!(turn.len(), 1, "{turn:?}");
    until_event("the wake's view record", || {
        crate::view::record::newest(&r.core.store, &turn[0])
            .unwrap()
            .is_some()
    })
    .await;
    assert_eq!(here_of(&r.core, &turn[0]), Some(WAKE_HERE_TOKENS));
    assert_eq!(
        here_of(&r.core, &set.turn_id),
        None,
        "a person's turn keeps the whole allowance"
    );
}

/// A task's wake turn is the task's: neither judged for its route nor started from the smaller room (its view is
/// its brief and its state), with the judge on and the route pack asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tasks_wake_turn_is_neither_routed_nor_started_small() {
    use crate::tests_task_wakes::{exec, life_with, parked, until};
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.97);
    let dir = tempfile::tempdir().unwrap();
    let l = life_with(dir.path(), |p| {
        p.cfg.judge.enabled = true;
        p.cfg.judge.api_base = jev.base();
        p.cfg.judge.total_secs = 15;
        crate::tests_inbound::inbound_only(&mut p.cfg);
        // The route pack asked, as the build asks it: a wake judged for its route would show.
        p.cfg.judge.packs.remove(crate::judge::inbound::ROUTE_PACK);
        p.secrets = crate::tests_judge::board();
    });
    crate::tests_judge::warm(&l.core);
    let (_, task) = parked(&l.core, "CHILD AGAIN 2s: check the build").await;
    until("the task's wake turn", 30, || {
        let e = exec(&l.core, &task.id);
        e.state == ExecState::Complete && e.turns == 2
    })
    .await;
    let woke = wake_turns(&l.core, &task.session_id);
    assert_eq!(woke.len(), 1, "{woke:?}");
    // The sink's window, and then some: a judgment asked of the wake would have landed.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(route_rows(&l.core, &woke[0]), Vec::<Value>::new());
    assert_eq!(here_of(&l.core, &woke[0]), None);
    l.stop().await;
}

/// The figures of issue 79's measurement (ignored: it prints, and asserts only that the wake reads less): a wake
/// shaped like the one of 2026-12-05 23:53, in the owner's DM with every tool loaded. Three exchanges, the second
/// a long tool turn of 48 commands whose outputs are about 4.4 KB each, as that conversation's was (49 calls,
/// mostly `proc.run`, 2 to 6 KB each; under the 80,000 tokens of results that set off a clearing pass, as its
/// window was, so a person's message lays them whole); then a one-second wake.
/// Printed: the request a person's message over that conversation sends (what a wake turn compiled before issue
/// 79: the whole working context) and the wake turn's, each priced as one cold write at the 1-hour cache rate of
/// Opus 5.5, Sonnet 5.5 and Haiku 5.5 from the catalog.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "a measurement: run it by name to print the figures"]
async fn a_wake_turns_cost_before_and_after() {
    const READS: usize = 48;
    let r = rig_scripted(|_| {}, incident);
    for k in 0..READS {
        std::fs::write(r.root.join(format!("part-{k:02}.rs")), part(k)).unwrap();
    }
    let root = r.root.to_string_lossy().into_owned();
    *ROOT.lock().unwrap() = root;
    let sid = session(&r.core, Some(DM));
    crate::tests_places::turn(&r.core, &sid, "How are things going?").await;
    crate::tests_places::turn(&r.core, &sid, "READ the card branch").await;
    crate::tests_places::turn(&r.core, &sid, "WAKE me").await;
    r.until("the wake's turn", 30, |r| {
        r.requests()
            .iter()
            .any(|q| last_user(q).contains("⏰ wake"))
    })
    .await;
    let requests = r.requests();
    let person = (requests.iter())
        .find(|q| last_user(q).starts_with("WAKE"))
        .unwrap();
    let wake = (requests.iter())
        .find(|q| last_user(q).contains("⏰ wake"))
        .unwrap();
    let tokens = |q: &ProviderRequest| q.census().tokens(crate::catalog::TokenRates::CLAUDE);
    let (before, after) = (tokens(person), tokens(wake));
    for (name, q) in [("before", person), ("after", wake)] {
        let results: Vec<String> = (q.messages.iter())
            .filter_map(|m| m["content"].as_array())
            .flatten()
            .filter(|b| b["type"] == "tool_result")
            .map(|b| b["content"].to_string())
            .collect();
        let bytes: usize = results.iter().map(String::len).sum();
        let head: String = results
            .first()
            .map(|r| r.chars().take(160).collect())
            .unwrap_or_default();
        eprintln!(
            "TABLE {name} results: {} blocks, {bytes} bytes; first: {head}",
            results.len()
        );
    }
    let catalog = crate::catalog::Catalog::builtin();
    for model in [OPUS, SONNET, "claude-haiku-5-5"] {
        let e = catalog.get(model).unwrap();
        let usd = |t: u64| t as f64 * e.cache_write_1h_per_mtok / 1e6;
        eprintln!(
            "TABLE {model}: before {before} tokens ${:.3}, after {after} tokens ${:.3}",
            usd(before),
            usd(after)
        );
    }
    assert!(after < before, "{after} < {before}");
}

/// The work root the measurement's commands name.
static ROOT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// A file of about 4.4 KB, which a command of the measurement prints, as the commands of 2026-12-05 printed.
fn part(k: usize) -> String {
    let line =
        format!("    // part {k:02}: the answer card's reader and its tests, line by line.\n");
    line.repeat(4_400 / line.len())
}

/// The measurement's model: a short answer, a tool turn of commands, a wake, and a short answer to it.
fn incident(req: &ProviderRequest) -> Scripted {
    let last = last_user(req);
    if last.contains("⏰ wake") {
        return Scripted::text("The build is green; nothing more to do.");
    }
    if answers_a_call(req) {
        return Scripted::text("Read them all; the card's reader is where the fix goes.");
    }
    if last.starts_with("WAKE") {
        return Scripted::tools(
            "Setting it.",
            &[(
                "w1",
                "wake_at",
                json!({"after": "1s", "note": "check the build of the card branch"}),
            )],
        );
    }
    if last.starts_with("READ") {
        // Commands' outputs, as that turn's were mostly `proc.run`'s (a file read's result is laid as its
        // receipt once its exchange is past, so it is no measure of a window).
        let root = ROOT.lock().unwrap().clone();
        let calls: Vec<(String, Value)> = (0..48)
            .map(|k| {
                (
                    format!("r{k:02}"),
                    json!({"argv": ["cat", format!("{root}/part-{k:02}.rs")]}),
                )
            })
            .collect();
        let calls: Vec<(&str, &str, Value)> = (calls.iter())
            .map(|(id, args)| (id.as_str(), "proc_run", args.clone()))
            .collect();
        return Scripted::tools("Reading the card branch.", &calls);
    }
    Scripted::text("Going well: the card branch is next.")
}

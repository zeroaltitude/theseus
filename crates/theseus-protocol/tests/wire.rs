//! The notifications' bytes on the wire (theseus-0g4, finding 12). Each case is
//! one notification as the daemon sends it, with fixed values: its line is
//! compared with `tests/wire/<case>.json`, byte for byte.
//!
//! The fixtures were captured from the senders as they stood at 2ae535d. A
//! payload the sender built with `json!` is built here with the same `json!`
//! (the sender's file is named on each), so the fixture is that expression's
//! output. `THESEUS_GOLDEN=write` rewrites the fixtures; a change that means to
//! change the wire does that, and says so.

use std::path::PathBuf;

use serde::Serialize;
use serde_json::{json, Value};
use theseus_protocol::*;

const S: &str = "ses_q7f3k2";
const T: &str = "turn_m4p8z1";
const X: &str = "exe_q7f3k2";

/// The line the daemon writes for this notification.
fn line(method: &str, params: impl Serialize) -> String {
    serde_json::to_string(&Message::Notification(Notification::new(method, params))).unwrap()
}

fn fixture(name: &str) -> PathBuf {
    [
        env!("CARGO_MANIFEST_DIR"),
        "tests",
        "wire",
        &format!("{name}.json"),
    ]
    .iter()
    .collect()
}

/// Compare with the fixture, or write it under `THESEUS_GOLDEN=write`.
fn wire(name: &str, got: &str) {
    let path = fixture(name);
    if std::env::var("THESEUS_GOLDEN").as_deref() == Ok("write") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{got}\n")).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e} (write it with THESEUS_GOLDEN=write)",
            path.display()
        )
    });
    assert_eq!(
        got,
        want.trim_end_matches('\n'),
        "{name}: the bytes on the wire changed"
    );
}

// ------------------------------------------------- values the senders hold

fn plan(argv: bool) -> Value {
    let mut p =
        json!({"resources": [{"path": "/w/notes", "access": "read"}], "summary": "list notes"});
    if argv {
        p["argv"] = json!(["make", "notes"]);
        p["resources"] = json!([{"path": "/w/notes", "access": "exec"}]);
        p["summary"] = json!("run make notes");
    }
    p
}

fn proposal(tool: &str) -> Value {
    json!({"tool": tool, "args": {"path": "notes"}, "resource": "/w/notes",
           "policy_context": {}})
}

// ----------------------------------------- toolrun.rs: the gate's record

/// `toolrun.rs`, `gate()`: the record a tool-call node keeps and
/// `tool.proposed` shows.
fn gate_record(
    result: Value,
    decision: Option<Value>,
    plan: Option<Value>,
    proposal: Value,
) -> Value {
    json!({
        "result": result,
        "validated": decision.is_some(),
        "decision": decision,
        "plan": plan,
        "proposal": proposal,
    })
}

fn proposed(tool: &str, gate: Value) -> String {
    line(
        notify::TOOL_PROPOSED,
        json!({"session_id": S, "turn_id": T, "tool_use_id": "tu_1", "tool": tool, "input": {"path": "notes"}, "gate": gate}),
    )
}

#[test]
fn tool_proposed() {
    wire(
        "tool_proposed_allow",
        &proposed(
            "fs.list",
            gate_record(
                json!({"gate": "allow"}),
                Some(json!({"posture": "open", "reason": "fs.list — open (policy.tools)"})),
                Some(plan(false)),
                proposal("fs.list"),
            ),
        ),
    );
    wire(
        "tool_proposed_notify",
        &proposed(
            "proc.run",
            gate_record(
                json!({"gate": "allow"}),
                Some(
                    json!({"posture": "notify", "reason": "proc.run — notify (enforcement = notify)",
                    "notify": {"kind": "notify", "setting": "enforcement = notify",
                               "rule": "proc.run — notify (enforcement = notify)"},
                    "granted": "gh got GH_TOKEN"}),
                ),
                Some(plan(true)),
                proposal("proc.run"),
            ),
        ),
    );
    wire(
        "tool_proposed_confirm",
        &proposed(
            "fs.write",
            gate_record(
                json!({"gate": "needs_confirm", "by": "operator"}),
                Some(
                    json!({"posture": "approve", "reason": "write outside the roots: fs.write — approve",
                    "floor": true}),
                ),
                Some(plan(false)),
                proposal("fs.write"),
            ),
        ),
    );
    wire(
        "tool_proposed_invalid",
        &proposed(
            "fs.read",
            gate_record(
                json!({"gate": "deny", "reason": "validation: missing field `path`"}),
                None,
                None,
                proposal("fs.read"),
            ),
        ),
    );
}

// ------------------------------------------------------ turn.rs, loops

/// A loop's words, or its whole answer, one that is no planning: an answer
/// that is says so (`plans`), and no other words do.
fn delta(loop_index: u32, text: &str) -> ModelDelta {
    ModelDelta {
        turn_id: T.into(),
        loop_index,
        text: text.into(),
        plans: false,
    }
}

#[test]
fn an_answer_that_is_planning_says_so_and_no_other_words_do() {
    let said = |d: &ModelDelta| serde_json::to_value(d).unwrap().get("plans").cloned();
    let mut d = delta(0, "Look first.");
    assert_eq!(said(&d), None);
    d.plans = true;
    assert_eq!(said(&d), Some(json!(true)));
}

#[test]
fn turn_and_loop() {
    wire(
        "turn_started",
        &line(
            notify::TURN_STARTED,
            TurnStarted {
                session_id: S.into(),
                turn_id: T.into(),
                execution_id: Some(X.into()),
                continuation: false,
            },
        ),
    );
    wire(
        "loop_started",
        &line(
            notify::LOOP_STARTED,
            LoopStarted {
                turn_id: T.into(),
                loop_index: 0,
                model: "glm-x".into(),
                tools_offered: 14,
            },
        ),
    );
    wire(
        "model_delta",
        &line(notify::MODEL_DELTA, delta(1, "Two files:\n- a.md")),
    );
    // turn.rs, the provider's thinking deltas.
    let (tid, i, text) = (T, 1u32, "Look first.\n");
    wire(
        "model_thinking",
        &line(
            notify::MODEL_THINKING,
            json!({"turn_id": tid, "loop_index": i, "text": text}),
        ),
    );
    for (name, provider_stop_reason) in [
        ("loop_ended", Some("tool_use")),
        ("loop_ended_budget", None),
    ] {
        wire(
            name,
            &line(
                notify::LOOP_ENDED,
                LoopEnded {
                    turn_id: T.into(),
                    loop_index: 0,
                    provider_stop_reason: provider_stop_reason.map(Into::into),
                    tool_calls: 2,
                    advancer: "until_no_tool_calls".into(),
                    decision: "continue".into(),
                },
            ),
        );
    }
    let ended: TurnSubmitResult = serde_json::from_value(json!({
        "session_id": S, "turn_id": T, "loops": 2, "output": "Two files.",
        "stop_reason": "end_turn", "provider_stop_reason": "end_turn", "model": "glm-x",
        "provider": "zed", "profile": "quick",
        "usage": {"input_tokens": 5230, "output_tokens": 212, "cache_read_input_tokens": 4096,
                  "cache_creation_input_tokens": 1024, "cache_creation_1h_input_tokens": 1024},
        "elapsed_ms": 3021, "first_token_ms": 640, "request_id": "req_a1",
        "trace": {"name": "turn", "kind": "turn", "start_us": 0, "end_us": 3_021_000,
                  "children": [{"name": "loop 0", "kind": "loop", "start_us": 10, "end_us": 99,
                                "attrs": {"model": "glm-x"}}]},
        "execution_id": X, "cost_usd": 0.0031, "tool_calls": 3, "awaiting_confirm": "act_k4",
        "stop_details": {"category": "none"}, "continuation": true
    }))
    .unwrap();
    wire("turn_ended", &line(notify::TURN_ENDED, &ended));
    // Its session's total (theseus-c0bb): a result without one, an older
    // daemon's as above, keeps its bytes.
    let mut total = ended;
    total.session_cost_usd = Some(0.0412);
    wire("turn_ended_total", &line(notify::TURN_ENDED, &total));
    for (name, class, then) in [
        ("turn_failed_backoff", Some("rate_limited"), Some("backoff")),
        ("turn_failed_plain", None, None),
    ] {
        wire(
            name,
            &line(
                notify::TURN_FAILED,
                TurnFailed {
                    session_id: S.into(),
                    turn_id: class.map(|_| T.into()),
                    execution_id: Some(X.into()),
                    continuation: class.is_none(),
                    class: class.map(Into::into),
                    error: "429 Too Many Requests".into(),
                    then: then.map(Into::into),
                },
            ),
        );
    }
}

// --------------------------------------------- turn.rs, the compile step

/// `turn.rs`, the loop's compile: the summary the ledger, the trace, and
/// `context.compiled` share.
#[test]
fn context_compiled() {
    let summary = |recompile: bool| {
        let mut summary = json!({
            "session_id": S,
            "turn_id": T,
            "loop": 1u32,
            "decision": if recompile { "recompile" } else { "append" },
            "trigger": if recompile { Some("window") } else { None },
            "compilation_id": "cmp_b2",
            "strategy": "fresh",
            "prefix_nodes": 2usize,
            "tail_nodes": 6usize,
            "messages": 7usize,
            "est_tokens": 4210u64,
            "digest": "9f2c1a0b7d3e4f51",
            "repairs": if recompile { vec!["tu_lost1".to_string()] } else { vec![] },
            "tools": 14usize,
            "nodes_scanned": 11usize,
        });
        if recompile {
            summary["context_files"] = json!([
                {"path": "/w/AGENTS.md", "digest": "a1b2c3d4e5f60718", "bytes": 2048,
                 "public": true},
                {"path": "/w/persona/clerk.md", "bytes": 65536, "cut": true, "persona": "clerk",
                 "digest": "0f1e2d3c4b5a6978"},
                {"path": "/w/missing.md", "bytes": 0, "missing": "not found"},
                {"path": "/w/notes.md", "bytes": 0, "withheld": "not public, in a shared place"}
            ]);
            summary["persona"] = json!("clerk");
            // The place rule: a shared place's compile, and the file it withheld.
            summary["class"] = json!("shared");
            summary["withheld"] = json!(1);
            // Its situation (M6 35a): an append from a daemon before it has none.
            summary["situation"] = json!({"kind": "recompile", "trigger": "window"});
        } else {
            // CONTINUE's candidate signals (M5 25b): an append that fired one.
            summary["signals"] = json!([{"name": "dormancy", "value": 412,
                "detail": "the new input came 6 hours 52 minutes after the node before it"}]);
        }
        summary["cache"] = json!({
            "breakpoints": if recompile { vec!["header", "conversation"] } else { vec![] },
            "ttl": "1h",
            "conversation_ttl": "5m",
        });
        summary
    };
    wire(
        "context_compiled_recompile",
        &line(notify::CONTEXT_COMPILED, summary(true)),
    );
    wire(
        "context_compiled_append",
        &line(notify::CONTEXT_COMPILED, summary(false)),
    );
}

// ---------------------------------------------------- toolrun.rs, calls

#[test]
fn tool_started_and_ended() {
    // `run_harness` and `run_inproc`.
    for (name, backend) in [
        ("tool_started_harness", "harness"),
        ("tool_started_inproc", "inproc"),
    ] {
        wire(
            name,
            &line(
                notify::TOOL_STARTED,
                json!({"session_id": S, "turn_id": T, "tool_use_id": "tu_3", "tool": "fs.read", "correlation_id": "act_k3", "backend": backend}),
            ),
        );
    }
    // A job's start: its pid, argv, and directory, and what the broker gave it.
    for (name, granted, withheld) in [
        ("tool_started_job", None, vec![]),
        (
            "tool_started_job_granted",
            Some("gh got GH_TOKEN"),
            vec!["git got no GIT_TOKEN".to_string()],
        ),
    ] {
        let (pid, argv, cwd) = (4242u32, vec!["make", "notes"], PathBuf::from("/w/notes"));
        wire(
            name,
            &line(
                notify::TOOL_STARTED,
                json!({"session_id": S, "turn_id": T, "tool_use_id": "tu_2", "tool": "proc.run", "correlation_id": "act_k2", "backend": "job", "pid": pid, "argv": argv, "cwd": cwd, "granted": granted, "withheld": withheld}),
            ),
        );
    }
    // `announce_end`: a result node's line.
    for (name, correlation_id, exit_code, stopped_by, late) in [
        ("tool_ended_ok", Some("act_k2"), Some(json!(0)), None, false),
        (
            "tool_ended_stopped",
            Some("act_k3"),
            None,
            Some(json!("the CLI")),
            true,
        ),
        ("tool_ended_unknown_tool", None, None, None, false),
    ] {
        let mut meta = json!({});
        if let Some(c) = exit_code {
            meta["exit_code"] = c;
        }
        if let Some(by) = stopped_by {
            meta["stopped_by"] = by;
        }
        let content = "a.md\nb.md\n".repeat(300);
        wire(
            name,
            &line(
                notify::TOOL_ENDED,
                json!({
                    "session_id": S,
                    "turn_id": T,
                    "tool_use_id": "tu_2",
                    "tool": "proc.run",
                    "status": "ok",
                    "duration_ms": Some(1520u64),
                    "correlation_id": correlation_id,
                    "late": late,
                    "truncated": true,
                    "bytes": 70_000u64,
                    "node_id": "nod_r2",
                    "exit_code": meta.get("exit_code"),
                    "stopped_by": meta.get("stopped_by"),
                    "preview": content.chars().take(2000).collect::<String>(),
                }),
            ),
        );
    }
    // `node_written`.
    wire(
        "node_written",
        &line(
            notify::NODE_WRITTEN,
            json!({"session_id": S, "node_id": "nod_r2", "kind": "tool_result"}),
        ),
    );
}

/// `toolrun.rs`, `notified`: a `notify` posture's notice.
#[test]
fn policy_notified() {
    for (name, granted, task) in [
        ("policy_notified", None, None),
        (
            "policy_notified_task",
            Some("gh got GH_TOKEN"),
            Some("t4sk01"),
        ),
    ] {
        let mut v = json!({"session_id": S, "turn_id": T,
            "tool_use_id": "tu_2", "correlation_id": "act_k2", "tool": "proc.run",
            "input": {"argv": ["make", "notes"]}, "summary": "run make notes", "kind": "notify",
            "setting": "enforcement = notify", "rule": "proc.run — notify (enforcement = notify)", "granted": granted});
        if let Some(t) = task {
            v["task"] = json!(t);
        }
        wire(name, &line(notify::POLICY_NOTIFIED, v));
    }
}

// --------------------------------------------------- confirmations

fn confirm(budget: bool) -> ConfirmRequest {
    serde_json::from_value(if budget {
        json!({"correlation_id": "act_b5", "session_id": S, "execution_id": X,
               "tool": "budget.reset", "input": {}, "reason": "The session reached its $1.00 limit",
               "by": "operator", "requested_at_ms": 1_759_300_200_000u64, "expires_at_ms": 0,
               "budget": {"spent_usd": 1.0, "limit_usd": 1.0, "needed_usd": 0.02,
                          "lifetime_usd": 3.5},
               "task": {"task_id": "ses_t4sk01", "short": "t4sk01", "title": "Index the notes"}})
    } else {
        json!({"correlation_id": "act_k4", "session_id": S, "execution_id": X,
               "tool": "fs.write", "input": {"path": "/srv/motd", "text": "hello"},
               "resource": "/srv/motd", "reason": "write outside the roots (/w)",
               "by": "operator", "requested_at_ms": 1_759_300_100_000u64,
               "expires_at_ms": 1_759_301_000_000u64, "floor": true})
    })
    .unwrap()
}

#[test]
fn confirm_requested_and_resolved() {
    wire(
        "confirm_requested_tool",
        &line(notify::CONFIRM_REQUESTED, confirm(false)),
    );
    wire(
        "confirm_requested_budget",
        &line(notify::CONFIRM_REQUESTED, confirm(true)),
    );
    let (by, corr) = ("the CLI", "act_k4");
    // rpc/confirms.rs: an answer to a tool call, and one to a budget question.
    wire(
        "confirm_resolved_answer",
        &line(
            notify::CONFIRM_RESOLVED,
            json!({"session_id": S, "correlation_id": corr, "approved": true, "by": by}),
        ),
    );
    wire(
        "confirm_resolved_budget",
        &line(
            notify::CONFIRM_RESOLVED,
            json!({"session_id": S, "correlation_id": "act_b5", "approved": false, "by": "discord:ana"}),
        ),
    );
    // rpc/confirms.rs: a raised limit withdrew the budget question.
    wire(
        "confirm_resolved_withdrawn",
        &line(
            notify::CONFIRM_RESOLVED,
            json!({"session_id": S, "correlation_id": "act_b5", "approved": false, "withdrawn": true, "by": "config"}),
        ),
    );
    // rpc/driver.rs: a cancel, and a stop.
    wire(
        "confirm_resolved_cancelled",
        &line(
            notify::CONFIRM_RESOLVED,
            json!({"session_id": S, "correlation_id": corr, "approved": false, "cancelled": true, "by": by}),
        ),
    );
    wire(
        "confirm_resolved_stopped",
        &line(
            notify::CONFIRM_RESOLVED,
            json!({"session_id": S, "correlation_id": corr, "approved": false, "stopped": true, "by": by}),
        ),
    );
    // turn.rs: new input superseded the budget question; toolrun.rs: a call's.
    wire(
        "confirm_resolved_superseded",
        &line(
            notify::CONFIRM_RESOLVED,
            json!({"session_id": S, "correlation_id": "act_b5", "approved": false, "superseded": true, "by": "the web UI"}),
        ),
    );
    wire(
        "confirm_resolved_superseded_call",
        &line(
            notify::CONFIRM_RESOLVED,
            json!({"session_id": S, "correlation_id": corr, "approved": false, "superseded": true}),
        ),
    );
}

// ---------------------------------------------- policy, labels, refusals

fn tighten_result(changed: bool) -> TightenResult {
    TightenResult {
        tool: "proc.run".into(),
        by: "the CLI".into(),
        tightening: Tightening {
            tool: "proc.run".into(),
            posture: "approve".into(),
            by: "the CLI".into(),
            who: "sock#3".into(),
            via: "cli".into(),
            at_ms: 1_759_300_300_250,
            correlation_id: Some("act_k2".into()),
            session_id: Some(S.into()),
            digest: Some("d1g35t".into()),
        },
        posture: "approve".into(),
        setting: "tightened by the CLI".into(),
        config_posture: "notify".into(),
        config_setting: "enforcement = notify".into(),
        changed,
        already: !changed,
    }
}

#[test]
fn policy_and_labels() {
    wire(
        "policy_tightened",
        &line(notify::POLICY_TIGHTENED, tighten_result(true)),
    );
    wire(
        "policy_untightened",
        &line(notify::POLICY_UNTIGHTENED, tighten_result(false)),
    );
    let label = json!({"flag": "injection", "node": "nod_e1", "kind": "fetched_page",
        "source": "http.fetch notes.example/today", "confidence": 0.93, "band": "act",
        "at_ms": 1_759_300_300_000u64});
    let labelled: theseus_protocol::LabelRaised =
        serde_json::from_value(json!({"session_id": S, "label": label})).unwrap();
    wire(
        "session_labelled",
        &line(notify::SESSION_LABELLED, labelled),
    );
    let unlabelled: theseus_protocol::UnlabelResult = serde_json::from_value(json!({
        "session_id": S, "flag": "injection", "by": "the CLI", "who": "sock#3", "via": "cli",
        "how": "content.unlabel", "at_ms": 1_759_300_400_000u64, "label": label}))
    .unwrap();
    wire(
        "session_unlabelled",
        &line(notify::SESSION_UNLABELLED, unlabelled),
    );
    wire(
        "profile_changed",
        &line(
            notify::PROFILE_CHANGED,
            ProfileChanged {
                previous: "quick".into(),
                live: "deep".into(),
                by: "the CLI".into(),
            },
        ),
    );
}

/// A conversation's mode and plan items, as `session.mode` sends them
/// (theseus-lyxy).
#[test]
fn session_mode() {
    use theseus_protocol::modes::{PlanItem, PlanState, SessionMode, SessionModeChanged};
    wire(
        "session_mode",
        &line(
            notify::SESSION_MODE,
            SessionModeChanged {
                session_id: S.into(),
                mode: SessionMode::Edits,
                plan: vec![
                    PlanItem {
                        id: "tsk_x1".into(),
                        title: "add the function".into(),
                        state: PlanState::Done,
                    },
                    PlanItem {
                        id: "tsk_x2".into(),
                        title: "test it".into(),
                        state: PlanState::Doing,
                    },
                ],
                by: "plan approved".into(),
            },
        ),
    );
}

/// A conversation's project changed, as `session.project` sends it: ids alone (issue 157).
#[test]
fn session_project() {
    wire(
        "session_project",
        &line(
            notify::SESSION_PROJECT,
            theseus_protocol::projects::SessionProjectChanged {
                session_id: S.into(),
                project: Some("tsk_x1".into()),
                by: "the CLI".into(),
            },
        ),
    );
}

/// The ops verbs' params and answers (theseus-jid7t.2), one fixture a verb.
#[test]
fn ops_verbs() {
    use theseus_protocol::ops::*;
    let both = |p: serde_json::Value, r: serde_json::Value| {
        serde_json::to_string(&serde_json::json!({"params": p, "result": r})).unwrap()
    };
    let p = SessionProfileParams {
        session_id: S.into(),
        profile: Some("sonnet".into()),
        author: None,
        discord: None,
    };
    let r = SessionProfileResult {
        session_id: S.into(),
        profile: Some("sonnet".into()),
        previous: None,
        refused: None,
    };
    wire("ops/session_profile", &both(json!(p), json!(r)));
    let p = TaskRehomeParams {
        task: "ses_t1".into(),
        home: "thread:harbor".into(),
        author: None,
        discord: None,
    };
    let r = TaskRehomeResult {
        task: "ses_t1".into(),
        from: Some("discord:dm:a1".into()),
        to: None,
        note: "the budget stays carved from its original parent".into(),
    };
    wire("ops/task_rehome", &both(json!(p), json!(r)));
    let p = TaskRescheduleParams {
        task: "ses_t1".into(),
        start_at_ms: Some(1_790_000_000_000),
        start_after_ms: None,
        start_when: None,
        author: None,
        discord: None,
    };
    let r = TaskRescheduleResult {
        task: "ses_t1".into(),
        starts_at_ms: 1_790_000_000_000,
        previous: 1_789_990_000_000,
    };
    wire("ops/task_reschedule", &both(json!(p), json!(r)));
    let p = theseus_protocol::ops::TaskBudgetParams {
        task: "ses_t1".into(),
        limit_usd: 3.5,
        author: None,
        discord: None,
    };
    let r = theseus_protocol::ops::TaskBudgetResult {
        task: "ses_t1".into(),
        from_usd: 2.0,
        to_usd: 3.5,
        spent_usd: 1.25,
        changed: true,
        note: "it goes on with the new budget".into(),
    };
    wire("ops/task_budget", &both(json!(p), json!(r)));
}

/// An older daemon's `session.list` and `profile.list` rows, which carry neither
/// the data mark nor the origin, still decode, and a mark rides the wire as a word.
#[test]
fn the_ops_fields_are_optional_on_the_wire() {
    use theseus_protocol::ops::DataMark;
    let s: SessionInfo = serde_json::from_value(json!({"session_id": S, "kind": "conversation",
        "label": null, "created_at_unix_ms": 1, "turns": 0}))
    .unwrap();
    assert_eq!(s.data, None);
    assert!(!serde_json::to_string(&s).unwrap().contains("\"data\""));
    let p: ProfileInfo = serde_json::from_value(json!({"name": "a", "provider": "b", "model": "c",
        "max_output_tokens": 1, "has_system": false, "live": false}))
    .unwrap();
    assert_eq!(p.origin, None);
    assert_eq!(p.cleared, None);
    assert!(!serde_json::to_string(&p).unwrap().contains("cleared"));
    let marked = SessionInfo {
        data: Some(DataMark::Sensitive),
        ..s
    };
    assert_eq!(serde_json::to_value(&marked).unwrap()["data"], "sensitive");
    assert!(DataMark::Open < DataMark::Private && DataMark::Private < DataMark::Sensitive);
}

#[test]
fn narrative_line() {
    wire(
        "narrative_line",
        &line(
            notify::NARRATIVE_LINE,
            NarrativeLine {
                seq: 7,
                at_unix_ms: 1_759_300_500_000,
                part: NarrativePart::Tool,
                session_id: Some(S.into()),
                turn_id: None,
                text: "The model called fs.read.".into(),
            },
        ),
    );
}

// ------------------------------- the typed events write the captured bytes

/// The typed event, as a sender builds it, writes the fixture's bytes.
fn typed(name: &str, e: Event) {
    wire(name, &serde_json::to_string(&Message::from(e)).unwrap());
}

fn plan_typed(argv: bool) -> Plan {
    Plan {
        resources: vec![Resource {
            path: "/w/notes".into(),
            access: if argv { Access::Exec } else { Access::Read },
        }],
        argv: argv.then(|| vec!["make".into(), "notes".into()]),
        url: None,
        summary: if argv { "run make notes" } else { "list notes" }.into(),
        ..Default::default()
    }
}

fn proposal_typed(tool: &str) -> Proposal {
    Proposal {
        tool: tool.into(),
        args: json!({"path": "notes"}),
        resource: Some("/w/notes".into()),
        policy_context: json!({}),
    }
}

fn proposed_typed(tool: &str, gate: GateRecord) -> Event {
    Event::ToolProposed(ToolProposed {
        session_id: S.into(),
        turn_id: T.into(),
        tool_use_id: "tu_1".into(),
        tool: tool.into(),
        input: json!({"path": "notes"}),
        gate,
    })
}

#[test]
fn typed_tool_proposed() {
    let allow = GateResult {
        gate: "allow".into(),
        ..Default::default()
    };
    typed(
        "tool_proposed_allow",
        proposed_typed(
            "fs.list",
            GateRecord {
                result: allow.clone(),
                validated: true,
                decision: Some(GateDecision {
                    posture: Some("open".into()),
                    reason: "fs.list — open (policy.tools)".into(),
                    ..Default::default()
                }),
                plan: Some(plan_typed(false)),
                proposal: proposal_typed("fs.list"),
            },
        ),
    );
    typed(
        "tool_proposed_notify",
        proposed_typed(
            "proc.run",
            GateRecord {
                result: allow,
                validated: true,
                decision: Some(GateDecision {
                    posture: Some("notify".into()),
                    reason: "proc.run — notify (enforcement = notify)".into(),
                    notify: Some(Notice {
                        kind: "notify".into(),
                        setting: "enforcement = notify".into(),
                        rule: "proc.run — notify (enforcement = notify)".into(),
                    }),
                    granted: Some("gh got GH_TOKEN".into()),
                    ..Default::default()
                }),
                plan: Some(plan_typed(true)),
                proposal: proposal_typed("proc.run"),
            },
        ),
    );
    typed(
        "tool_proposed_confirm",
        proposed_typed(
            "fs.write",
            GateRecord {
                result: GateResult {
                    gate: "needs_confirm".into(),
                    reason: None,
                    by: Some("operator".into()),
                },
                validated: true,
                decision: Some(GateDecision {
                    posture: Some("approve".into()),
                    reason: "write outside the roots: fs.write — approve".into(),
                    floor: true,
                    ..Default::default()
                }),
                plan: Some(plan_typed(false)),
                proposal: proposal_typed("fs.write"),
            },
        ),
    );
    typed(
        "tool_proposed_invalid",
        proposed_typed(
            "fs.read",
            GateRecord {
                result: GateResult {
                    gate: "deny".into(),
                    reason: Some("validation: missing field `path`".into()),
                    by: None,
                },
                validated: false,
                decision: None,
                plan: None,
                proposal: proposal_typed("fs.read"),
            },
        ),
    );
}

/// The context files a recompile's summary carries (an append has none).
fn summary_files(recompile: bool) -> Vec<ContextFileRef> {
    if !recompile {
        return vec![];
    }
    vec![
        ContextFileRef {
            path: "/w/AGENTS.md".into(),
            digest: Some("a1b2c3d4e5f60718".into()),
            bytes: 2048,
            cut: false,
            missing: None,
            persona: None,
            level: Default::default(),
            public: true,
            withheld: None,
        },
        ContextFileRef {
            path: "/w/persona/clerk.md".into(),
            digest: Some("0f1e2d3c4b5a6978".into()),
            bytes: 65536,
            cut: true,
            missing: None,
            persona: Some("clerk".into()),
            level: Default::default(),
            public: false,
            withheld: None,
        },
        ContextFileRef {
            path: "/w/missing.md".into(),
            digest: None,
            bytes: 0,
            cut: false,
            missing: Some("not found".into()),
            persona: None,
            level: Default::default(),
            public: false,
            withheld: None,
        },
        ContextFileRef {
            path: "/w/notes.md".into(),
            digest: None,
            bytes: 0,
            cut: false,
            missing: None,
            persona: None,
            level: Default::default(),
            public: false,
            withheld: Some("not public, in a shared place".into()),
        },
    ]
}

/// A `context.compiled` for a recompile, or an append (the shapes' sample).
fn summary(recompile: bool) -> ContextCompiled {
    ContextCompiled {
        session_id: S.into(),
        turn_id: T.into(),
        loop_index: 1,
        decision: if recompile { "recompile" } else { "append" }.into(),
        trigger: recompile.then(|| "window".into()),
        compilation_id: "cmp_b2".into(),
        strategy: "fresh".into(),
        prefix_nodes: 2,
        tail_nodes: 6,
        messages: 7,
        est_tokens: 4210,
        estimate: None,
        digest: "9f2c1a0b7d3e4f51".into(),
        repairs: if recompile {
            vec!["tu_lost1".into()]
        } else {
            vec![]
        },
        tools: 14,
        nodes_scanned: 11,
        decoded: 0,
        stubs: 0,
        context_files: summary_files(recompile),
        persona: recompile.then(|| "clerk".into()),
        cache: CacheSummary {
            breakpoints: if recompile {
                vec!["header".into(), "conversation".into()]
            } else {
                vec![]
            },
            ttl: "1h".into(),
            conversation_ttl: "5m".into(),
            layers: Default::default(),
        },
        // The place rule: a shared place's compile, which withheld one file;
        // an append from a daemon before it has neither.
        class: recompile.then_some(PlaceClass::Shared),
        withheld: if recompile { 1 } else { 0 },
        // CONTINUE's candidate signals (M5 25b): an append that fired one;
        // a recompile from a daemon before them has none.
        signals: if recompile {
            vec![]
        } else {
            vec![theseus_protocol::signals::CompileSignal {
                name: "dormancy".into(),
                value: 412,
                detail: "the new input came 6 hours 52 minutes after the node before it".into(),
            }]
        },
        tasks: None,
        project: None,
        situation: recompile.then(|| theseus_protocol::Situation::Recompile {
            trigger: "window".into(),
        }),
        standing_here: vec![],
        walk_tokens: 0,
    }
}

#[test]
fn typed_model_thinking_and_context() {
    typed(
        "model_thinking",
        Event::ModelThinking(delta(1, "Look first.\n")),
    );
    typed(
        "model_answered",
        Event::ModelAnswered(delta(0, "Good evening. What can I do for you?")),
    );
    typed(
        "context_compiled_recompile",
        Event::ContextCompiled(summary(true)),
    );
    typed(
        "context_compiled_append",
        Event::ContextCompiled(summary(false)),
    );
}

#[test]
fn typed_tool_started_ended_and_written() {
    for (name, backend) in [
        ("tool_started_harness", "harness"),
        ("tool_started_inproc", "inproc"),
    ] {
        typed(
            name,
            Event::ToolStarted(ToolStarted {
                session_id: S.into(),
                turn_id: T.into(),
                tool_use_id: "tu_3".into(),
                tool: "fs.read".into(),
                correlation_id: "act_k3".into(),
                backend: backend.into(),
                ..Default::default()
            }),
        );
    }
    for (name, granted, withheld) in [
        ("tool_started_job", None, vec![]),
        (
            "tool_started_job_granted",
            Some("gh got GH_TOKEN"),
            vec!["git got no GIT_TOKEN".to_string()],
        ),
    ] {
        typed(
            name,
            Event::ToolStarted(ToolStarted {
                session_id: S.into(),
                turn_id: T.into(),
                tool_use_id: "tu_2".into(),
                tool: "proc.run".into(),
                correlation_id: "act_k2".into(),
                backend: "job".into(),
                pid: Some(4242),
                argv: Some(vec!["make".into(), "notes".into()]),
                cwd: Some("/w/notes".into()),
                granted: Some(granted.map(Into::into)),
                withheld: Some(withheld),
                class: None,
                egress: None,
            }),
        );
    }
    for (name, correlation_id, exit_code, stopped_by, late) in [
        ("tool_ended_ok", Some("act_k2"), Some(0), None, false),
        (
            "tool_ended_stopped",
            Some("act_k3"),
            None,
            Some("the CLI"),
            true,
        ),
        ("tool_ended_unknown_tool", None, None, None, false),
    ] {
        typed(
            name,
            Event::ToolEnded(ToolEnded {
                session_id: S.into(),
                turn_id: T.into(),
                tool_use_id: "tu_2".into(),
                tool: "proc.run".into(),
                status: "ok".into(),
                duration_ms: Some(1520),
                correlation_id: correlation_id.map(Into::into),
                late,
                truncated: true,
                bytes: 70_000,
                node_id: "nod_r2".into(),
                exit_code,
                stopped_by: stopped_by.map(Into::into),
                cut_at_ms: None,
                preview: "a.md\nb.md\n".repeat(300).chars().take(2000).collect(),
                scratch: None,
                reached: None,
                verified: None,
                diff: None,
                subagent: None,
            }),
        );
    }
    typed(
        "node_written",
        Event::NodeWritten(NodeWritten {
            session_id: S.into(),
            node_id: "nod_r2".into(),
            kind: "tool_result".into(),
        }),
    );
}

#[test]
fn typed_tool_started_in_l1_with_egress() {
    // An L1 job with an egress list (M4 18c): its class and its hosts.
    typed(
        "tool_started_l1_egress",
        Event::ToolStarted(ToolStarted {
            session_id: S.into(),
            turn_id: T.into(),
            tool_use_id: "tu_3".into(),
            tool: "proc.run".into(),
            correlation_id: "act_k4".into(),
            backend: "job".into(),
            pid: Some(4243),
            argv: Some(vec!["python3".into(), "fetch.py".into()]),
            cwd: Some("/w/notes".into()),
            granted: Some(None),
            withheld: Some(vec![]),
            class: Some("l1".into()),
            egress: Some(vec!["api.example.test:443".into()]),
        }),
    );
}

#[test]
fn typed_policy_notified_and_resolved() {
    for (name, granted, task) in [
        ("policy_notified", None, None),
        (
            "policy_notified_task",
            Some("gh got GH_TOKEN"),
            Some("t4sk01"),
        ),
    ] {
        typed(
            name,
            Event::PolicyNotified(PolicyNotified {
                session_id: S.into(),
                turn_id: T.into(),
                tool_use_id: "tu_2".into(),
                correlation_id: "act_k2".into(),
                tool: "proc.run".into(),
                input: json!({"argv": ["make", "notes"]}),
                summary: "run make notes".into(),
                notice: Notice {
                    kind: "notify".into(),
                    setting: "enforcement = notify".into(),
                    rule: "proc.run — notify (enforcement = notify)".into(),
                },
                granted: granted.map(Into::into),
                task: task.map(Into::into),
                by: None,
                judgment: None,
            }),
        );
    }
    let resolved = |corr: &str, by: Option<&str>| ConfirmResolved {
        session_id: S.into(),
        correlation_id: corr.into(),
        by: by.map(Into::into),
        ..Default::default()
    };
    for (name, r) in [
        (
            "confirm_resolved_answer",
            ConfirmResolved {
                approved: true,
                ..resolved("act_k4", Some("the CLI"))
            },
        ),
        (
            "confirm_resolved_budget",
            resolved("act_b5", Some("discord:ana")),
        ),
        (
            "confirm_resolved_withdrawn",
            ConfirmResolved {
                withdrawn: true,
                ..resolved("act_b5", Some("config"))
            },
        ),
        (
            "confirm_resolved_cancelled",
            ConfirmResolved {
                cancelled: true,
                ..resolved("act_k4", Some("the CLI"))
            },
        ),
        (
            "confirm_resolved_stopped",
            ConfirmResolved {
                stopped: true,
                ..resolved("act_k4", Some("the CLI"))
            },
        ),
        (
            "confirm_resolved_superseded",
            ConfirmResolved {
                superseded: true,
                ..resolved("act_b5", Some("the web UI"))
            },
        ),
        (
            "confirm_resolved_superseded_call",
            ConfirmResolved {
                superseded: true,
                ..resolved("act_k4", None)
            },
        ),
    ] {
        typed(name, Event::ConfirmResolved(r));
    }
}

/// A followed job's output (theseus-e1hu4): a chunk from a byte, and the end.
#[test]
fn typed_action_output() {
    typed(
        "action_output_chunk",
        Event::ActionOutputChunk(ActionOutputChunk {
            id: "act_k5".into(),
            offset: 4096,
            text: "leg 7\nleg 8\n".into(),
        }),
    );
    typed(
        "action_output_end",
        Event::ActionOutputEnd(ActionOutputEnd {
            id: "act_k5".into(),
            outcome: "succeeded".into(),
        }),
    );
}

/// `calendar.changed` carries labels and nothing else; `calendar.window`'s
/// answer (in `wire/calendar/`, which is no notification) round-trips with
/// the optional fields of a busy block left off the wire.
#[test]
fn calendar_window_and_changed() {
    use calendar::{
        CalendarChanged, CalendarEvent, CalendarStatus, CalendarWindow, CalendarWindowResult,
    };
    typed(
        "calendar_changed",
        Event::CalendarChanged(CalendarChanged {
            labels: vec!["Work".into(), "Personal".into()],
        }),
    );
    let result = CalendarWindowResult {
        calendars: vec![
            CalendarWindow {
                id: "personal.cal.example.test".into(),
                label: "Personal".into(),
                color: "#c9a24a".into(),
                sensitive: false,
                status: CalendarStatus::Ok,
                detail: String::new(),
                events: vec![CalendarEvent {
                    key: "3f9a1c0b7d2e4a58".into(),
                    start_ms: 1_761_148_800_000,
                    end_ms: 1_761_150_600_000,
                    title: Some("Dentist".into()),
                    location: Some("Room 4".into()),
                    call: Some("https://meet.example.test/x-y-z".into()),
                    attendees: 2,
                    self_response: Some("accepted".into()),
                    organizer_self: true,
                    html_link: "https://calendar.example.test/e/p1".into(),
                    ..Default::default()
                }],
            },
            CalendarWindow {
                id: "work.cal.example.test".into(),
                label: "Work".into(),
                color: "#5fa08d".into(),
                sensitive: true,
                status: CalendarStatus::BusyOnly,
                detail: "only free/busy of `Work` is shared".into(),
                events: vec![CalendarEvent {
                    key: "a1b2c3d4e5f60718".into(),
                    start_ms: 1_761_149_700_000,
                    end_ms: 1_761_152_400_000,
                    busy: true,
                    ..Default::default()
                }],
            },
            CalendarWindow {
                id: "club.cal.example.test".into(),
                label: "Club".into(),
                color: "#5f7fb8".into(),
                status: CalendarStatus::AuthLapsed,
                detail: "run `theseus google auth`".into(),
                ..Default::default()
            },
        ],
    };
    let got = serde_json::to_string(&result).unwrap();
    wire("calendar/window", &got);
    let again: CalendarWindowResult = serde_json::from_str(&got).unwrap();
    assert_eq!(again, result);
    assert!(
        !got.contains("\"title\":null") && got.contains("\"status\":\"busy_only\""),
        "{got}"
    );
    // A 5xx is its own word on the wire, and reads back.
    assert_eq!(
        serde_json::to_string(&CalendarStatus::Unreachable).unwrap(),
        "\"unreachable\""
    );
    assert_eq!(
        serde_json::from_str::<CalendarStatus>("\"unreachable\"").unwrap(),
        CalendarStatus::Unreachable
    );
}

/// Every fixture decodes as its `Event` and writes the same bytes again: what a
/// client reads is what the daemon sent.
#[test]
fn every_fixture_decodes_as_an_event_and_writes_the_same_bytes() {
    let dir = fixture("x");
    let dir = dir.parent().unwrap();
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        if path.is_dir() {
            continue; // `work/`: the work view's shapes (tests/work.rs).
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let line = text.trim_end_matches('\n');
        let Message::Notification(note) = serde_json::from_str(line).unwrap() else {
            panic!("{}: not a notification", path.display());
        };
        let event = Event::from_notification(&note.method, &note.params)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
            .unwrap_or_else(|| panic!("{}: an unknown method", path.display()));
        assert_eq!(event.method(), note.method);
        let again = serde_json::to_string(&Message::from(event)).unwrap();
        assert_eq!(again, line, "{}", path.display());
        n += 1;
    }
    assert_eq!(n, 48);
}

/// Every line of a real daemon's capture (`theseus --json watch`, its path in
/// `THESEUS_WIRE_CAPTURE`) decodes as its `Event` and writes the same bytes
/// again: the typed structs cover what a daemon sends.
#[test]
#[ignore = "reads THESEUS_WIRE_CAPTURE, a capture of `theseus --json watch`"]
fn a_captured_session_decodes_and_writes_the_same_bytes() {
    let path = std::env::var("THESEUS_WIRE_CAPTURE").expect("THESEUS_WIRE_CAPTURE");
    let mut methods = std::collections::BTreeMap::<String, usize>::new();
    for (i, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
        let Message::Notification(note) = serde_json::from_str(line).unwrap() else {
            panic!("line {}: not a notification", i + 1);
        };
        let event = Event::from_notification(&note.method, &note.params)
            .unwrap_or_else(|e| panic!("line {} ({}): {e}", i + 1, note.method))
            .unwrap_or_else(|| panic!("line {}: unknown method {}", i + 1, note.method));
        let again = serde_json::to_string(&Message::from(event)).unwrap();
        assert_eq!(again, line, "line {} ({})", i + 1, note.method);
        *methods.entry(note.method).or_default() += 1;
    }
    eprintln!("{methods:?}");
}

/// A `context.compiled` row from a daemon before the cut still reads: its cache summary's
/// `stubbed` list (the cold rewrite's stubs, gone with the transcript, issue 44) is ignored.
#[test]
fn an_old_cache_summary_with_stubs_still_reads() {
    let old = json!({
        "breakpoints": ["header", "conversation"],
        "ttl": "1h",
        "conversation_ttl": "5m",
        "stubbed": [{"node_id": "nod_1", "index": 0, "name": "big.pdf", "tokens": 31000}],
    });
    let c: CacheSummary = serde_json::from_value(old).unwrap();
    assert_eq!(c.breakpoints, vec!["header", "conversation"]);
    assert_eq!((c.ttl.as_str(), c.conversation_ttl.as_str()), ("1h", "5m"));
}

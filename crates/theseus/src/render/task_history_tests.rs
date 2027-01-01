use serde_json::json;
use theseus_protocol::tasks::{TaskOrigin, TaskRecord, TaskState};
use theseus_protocol::{TaskDetail, TaskInfo, TaskListResult};

use super::*;

/// 2026-10-17 12:00 at UTC−7 (the tests' zone).
const NOW: u64 = 1_792_263_600_000;
const HOUR: u64 = 3_600_000;

fn info(short: &str, title: &str, state: &str, ended_ago: u64, spent: f64) -> TaskInfo {
    serde_json::from_value(json!({
        "task_id": format!("ses_00000000000000{short}"), "short": short,
        "execution_id": format!("exe_{short}"), "parent_session_id": "ses_home",
        "parent_execution_id": "exe_home", "title": title, "state": state,
        "spent_usd": spent, "limit_usd": 2.0, "cost_usd": spent, "turns": 3,
        "created_at_ms": NOW - ended_ago - 30 * 60_000, "updated_at_ms": NOW - ended_ago,
        "target": "discord:dm:42",
    }))
    .unwrap()
}

fn line(t: &TaskInfo, report: &str) -> TaskDetail {
    TaskDetail {
        task_id: t.task_id.clone(),
        report_line: Some(report.into()),
        ..Default::default()
    }
}

fn three() -> TaskListResult {
    let a = info("a1b2c3", "Paint the quay", "complete", HOUR / 2, 0.4);
    let b = info("b2c3d4", "Sound the channel", "failed", 3 * HOUR, 1.25);
    let c = info(
        "c3d4e5",
        "Chart the buoys",
        "cancelled",
        3 * 86_400_000,
        0.0,
    );
    let details = vec![
        line(&a, "Painted the quay railings green."),
        line(&b, "the model was unavailable"),
        line(&c, "stopped by you"),
    ];
    TaskListResult {
        needs: None,
        stages: Default::default(),
        at_work: Vec::new(),
        not_landed: Vec::new(),
        start_usd: None,
        more: Default::default(),
        next: Default::default(),
        late: Default::default(),
        tasks: vec![a, b, c],
        records: vec![],
        details,
        shelves: Default::default(),
    }
}

#[test]
fn the_list_is_a_line_a_task_with_its_end_its_money_and_its_report() {
    let l = lines(&three(), NOW, 100, "ended tasks", false);
    assert_eq!(
        l,
        [
            "✓ a1b2c3  Paint the quay     done 30m ago        $0.40  Painted the quay railings green.",
            "✗ b2c3d4  Sound the channel  failed 3h00m ago    $1.25  the model was unavailable",
            "○ c3d4e5  Chart the buoys    stopped 2026-10-14     $0  stopped by you",
        ]
    );
}

/// A search looks in every drawer, so each find says the one it is in, by the daemon's word and not by how it ended.
#[test]
fn a_find_says_which_drawer_it_is_in() {
    let mut r = three();
    for (t, s) in r.tasks.iter_mut().zip(["agents", "needs_you", "dropped"]) {
        t.shelf = Shelf::parse(s);
    }
    r.tasks[2].state = "complete".into();
    let l = lines(&r, NOW, 72, "tasks", true);
    assert!(l[0].contains("done 30m ago · in Agents"), "{}", l[0]);
    assert!(!l[1].contains(" · in "), "it is shown now: {}", l[1]);
    assert!(l[2].contains(" · in Won't do"), "{}", l[2]);
}

#[test]
fn the_report_gives_way_to_the_width() {
    let l = lines(&three(), NOW, 80, "ended tasks", false);
    assert!(l[0].ends_with('…'), "{}", l[0]);
    assert!(l[0].chars().count() <= 80, "{}", l[0]);
    // Too narrow for a useful report: the line stops at the money.
    let l = lines(&three(), NOW, 60, "ended tasks", false);
    assert!(l[0].ends_with("$0.40"), "{}", l[0]);
}

#[test]
fn an_empty_answer_says_so_in_words() {
    let none = TaskListResult {
        needs: None,
        stages: Default::default(),
        at_work: Vec::new(),
        not_landed: Vec::new(),
        start_usd: None,
        more: Default::default(),
        next: Default::default(),
        late: Default::default(),
        tasks: vec![],
        records: vec![],
        details: vec![],
        shelves: Default::default(),
    };
    assert_eq!(
        lines(&none, NOW, 80, "ended tasks", false),
        ["no ended tasks"]
    );
    assert_eq!(lines(&none, NOW, 80, "tasks", false), ["no tasks"]);
}

#[test]
fn nothing_open_says_what_ended_today() {
    assert_eq!(nothing_open(0), "no tasks");
    assert_eq!(
        nothing_open(3),
        "no open tasks · 3 ended today: theseus tasks --ended"
    );
}

#[test]
fn since_reads_an_age_or_a_day() {
    assert_eq!(since_ms("24h", NOW).unwrap(), NOW - 24 * HOUR);
    assert_eq!(since_ms("7d", NOW).unwrap(), NOW - 7 * 86_400_000);
    assert_eq!(since_ms("2w", NOW).unwrap(), NOW - 14 * 86_400_000);
    assert_eq!(since_ms("30m", NOW).unwrap(), NOW - 30 * 60_000);
    // 2026-10-15 at UTC−7 midnight is 07:00 UTC.
    assert_eq!(since_ms("2026-10-15", NOW).unwrap(), 1_792_047_600_000);
    assert_eq!(since_ms("2026-10-17", NOW).unwrap(), NOW - 12 * HOUR);
    assert!(since_ms("soon", NOW).is_err());
    assert!(since_ms("2027-01-01", NOW)
        .unwrap_err()
        .to_string()
        .contains("future"));
}

fn record(id: &str, title: &str, state: TaskState, session: Option<&str>) -> TaskRecord {
    TaskRecord {
        id: id.into(),
        title: title.into(),
        state,
        session: session.map(Into::into),
        origin: TaskOrigin::default(),
        ..Default::default()
    }
}

fn one(state: &str, pending: u32, paused: bool, report: Option<&str>) -> TaskListResult {
    let mut t = info("a1b2c3", "Paint the quay", state, HOUR, 0.4);
    t.pending_confirms = pending;
    let mut rec = record(
        "tsk_a1b2c3",
        "Paint the quay",
        TaskState::InProgress,
        Some(&t.task_id),
    );
    rec.objective = "Paint the railings along the quay.\nTwo coats.".into();
    let d = TaskDetail {
        task_id: t.task_id.clone(),
        report_line: report.map(|r| r.lines().next().unwrap().into()),
        report: report.map(Into::into),
        paused,
    };
    TaskListResult {
        needs: None,
        stages: Default::default(),
        at_work: Vec::new(),
        not_landed: Vec::new(),
        start_usd: None,
        more: Default::default(),
        next: Default::default(),
        late: Default::default(),
        tasks: vec![t],
        records: vec![
            rec,
            record("tsk_step001", "Scrape", TaskState::Done, None),
            record(
                "tsk_d4e5f6",
                "Buy paint",
                TaskState::InProgress,
                Some("ses_kid"),
            ),
        ],
        details: vec![d],
        shelves: Default::default(),
    }
}

fn text(r: &TaskListResult) -> String {
    show(r).unwrap().join("\n")
}

#[test]
fn show_of_a_running_task_has_its_commands_and_no_report() {
    let s = text(&one("running", 0, false, None));
    for want in [
        "◐ Paint the quay  ·  running",
        "reports   discord:dm:42",
        "spent     $0.40 of $2",
        "started   2026-10-17",
        "Brief\n  Paint the railings along the quay.\n  Two coats.",
        "Plan\n  ✓ Scrape",
        "Children\n  ◐ ",
        "theseus chat --task a1b2c3",
        "theseus task pause a1b2c3",
        "theseus cancel a1b2c3",
    ] {
        assert!(s.contains(want), "missing {want:?} in:\n{s}");
    }
    assert!(!s.contains("Report") && !s.contains("ended "), "{s}");
}

#[test]
fn show_of_an_asking_task_says_how_to_answer() {
    let s = text(&one("running", 1, false, None));
    assert!(s.contains("theseus answer ID …"), "{s}");
}

#[test]
fn show_of_a_paused_task_offers_resume() {
    let s = text(&one("running", 0, true, None));
    assert!(
        s.contains("·  paused") && s.contains("theseus task resume a1b2c3"),
        "{s}"
    );
    assert!(!s.contains("task pause"), "{s}");
}

#[test]
fn show_of_an_ended_task_has_the_whole_report_and_no_stop_command() {
    let s = text(&one(
        "complete",
        0,
        false,
        Some("Painted it.\nTwo coats, green."),
    ));
    for want in [
        "✓ Paint the quay  ·  done",
        "ended     2026-10-17",
        "Report\n  Painted it.\n  Two coats, green.",
        "theseus chat --task a1b2c3",
    ] {
        assert!(s.contains(want), "missing {want:?} in:\n{s}");
    }
    assert!(
        !s.contains("theseus cancel") && !s.contains("task pause"),
        "{s}"
    );
}

#[test]
fn show_of_a_step_with_no_task_is_refused_in_words() {
    let r = TaskListResult {
        needs: None,
        stages: Default::default(),
        at_work: Vec::new(),
        not_landed: Vec::new(),
        start_usd: None,
        more: Default::default(),
        next: Default::default(),
        late: Default::default(),
        tasks: vec![],
        records: vec![record("tsk_step001", "Scrape", TaskState::Done, None)],
        details: vec![],
        shelves: Default::default(),
    };
    let said = show(&r).unwrap_err().to_string();
    assert_eq!(said, "that is a step with no task: it has no run to show");
}

fn route_row(position: u64, data: serde_json::Value) -> LedgerEntry {
    LedgerEntry {
        position,
        at_unix_ms: 0,
        kind: "route.decided".into(),
        session_id: Some("ses_00000000000000a1b2c3".into()),
        turn_id: None,
        data,
    }
}

/// A task's model is its brief's pick and each move a checkpoint made, in order; a
/// checkpoint that left the task where it was is no line, and a step back down says so.
#[test]
fn a_tasks_model_lines_are_its_brief_and_each_move() {
    let rows = [
        route_row(
            30,
            json!({"source": "task checkpoint", "switch": true, "profile": "haiku_high",
            "from": "sonnet", "reason": "step_down", "trigger": "quiet", "loop": 14}),
        ),
        route_row(
            10,
            json!({"source": "task brief", "switch": true, "profile": "haiku_high",
            "from": "fable", "reason": "verdict"}),
        ),
        route_row(
            20,
            json!({"source": "task checkpoint", "switch": true, "profile": "sonnet",
            "from": "haiku_high", "reason": "verdict", "trigger": "failing", "loop": 6}),
        ),
        route_row(
            25,
            json!({"source": "task checkpoint", "switch": false, "profile": "sonnet",
            "from": "sonnet", "reason": "cache_hold", "trigger": "quiet", "loop": 9}),
        ),
        route_row(
            5,
            json!({"source": null, "switch": true, "profile": "opus", "from": "sonnet"}),
        ),
    ];
    assert_eq!(
        model_lines(&rows),
        [
            "haiku_high (task brief)",
            "sonnet (from haiku_high, loop 7: failing)",
            "haiku_high (from sonnet, loop 15: step down)"
        ]
    );
    let s = text(&one("running", 0, false, None));
    let with = show_with(
        &TaskListResult {
            needs: None,
            stages: Default::default(),
            at_work: Vec::new(),
            not_landed: Vec::new(),
            start_usd: None,
            more: Default::default(),
            next: Default::default(),
            late: Default::default(),
            tasks: one("running", 0, false, None).tasks,
            records: one("running", 0, false, None).records,
            details: one("running", 0, false, None).details,
            shelves: Default::default(),
        },
        &model_lines(&rows),
    )
    .unwrap();
    let at = with
        .iter()
        .position(|l| l.starts_with("  model     "))
        .expect("a model line");
    assert_eq!(with[at], "  model     haiku_high (task brief)");
    assert_eq!(
        with[at + 1],
        "            sonnet (from haiku_high, loop 7: failing)"
    );
    // A task no checkpoint moved prints what it did before.
    let without: Vec<String> = with
        .iter()
        .filter(|l| !l.contains("(task brief)") && !l.contains("(from "))
        .cloned()
        .collect();
    assert_eq!(
        without.join("\n") + "\n",
        s.replace("\r", "") + if s.ends_with('\n') { "" } else { "\n" }
    );
}

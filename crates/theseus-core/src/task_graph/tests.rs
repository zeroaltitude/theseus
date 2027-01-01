//! The task graph's pure rules (39a): the compare of compare-and-swap, a
//! scope's tasks, a task session's state as it reads, and the view's bound.

use super::*;

fn task(id: &str, origin: &str, parent: Option<&str>, state: TaskState) -> TaskRecord {
    NewTask {
        id: id.into(),
        title: &format!("chart the {id} soundings"),
        objective: "chart the harbour".into(),
        acceptance: vec!["every buoy has a depth".into()],
        parent: parent.map(String::from),
        deps: vec![],
        session: None,
        origin: TaskOrigin {
            session: origin.into(),
            principal: "operator".into(),
            by_model: false,
            ..Default::default()
        },
        state,
    }
    .build(1_790_000_000_000)
}

/// An edit names the version it read: the same one passes, any other is
/// refused with the record as it is now, and the message says both.
#[test]
fn a_stale_version_is_refused_with_the_task_as_it_is_now() {
    let mut t = task("tsk_harbour", "ses_lighthouse", None, TaskState::Accepted);
    assert!(check(&t, 1).is_ok());
    t.version = 3;
    t.title = "chart the outer harbour".into();
    let stale = check(&t, 2).unwrap_err();
    assert_eq!((stale.named, stale.now.version), (2, 3));
    let m = stale.message();
    assert!(
        m.contains("tsk_harbour changed since you read it: v2 → v3"),
        "{m}"
    );
    assert!(m.contains("\"chart the outer harbour\""), "{m}");
    assert!(
        check(&t, 4).is_err(),
        "a version from the future is no better"
    );
}

/// A conversation sees the tasks it started and everything under them; a
/// task's own session its subtree and its parent's line; another
/// conversation nothing of them.
#[test]
fn a_scope_is_the_conversations_tasks_or_a_tasks_subtree() {
    let all = vec![
        task("tsk_aaaa01", "ses_lighthouse", None, TaskState::Accepted),
        task(
            "tsk_aaaa02",
            "ses_lighthouse",
            Some("tsk_aaaa01"),
            TaskState::Accepted,
        ),
        task(
            "tsk_bbbb01",
            "ses_lighthouse",
            Some("tsk_aaaa02"),
            TaskState::Done,
        ),
        task("tsk_cccc01", "ses_ferry", None, TaskState::Accepted),
    ];
    let ids = |v: Vec<&TaskRecord>| v.into_iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    assert_eq!(
        ids(scope(&all, "ses_lighthouse")),
        ["tsk_aaaa01", "tsk_aaaa02", "tsk_bbbb01"]
    );
    assert_eq!(ids(scope(&all, "ses_ferry")), ["tsk_cccc01"]);
    assert!(scope(&all, "ses_quay").is_empty());
    // A task session's own task: its parent's line, then its subtree.
    assert_eq!(
        ids(scope(&all, "ses_aaaa02")),
        ["tsk_aaaa01", "tsk_aaaa02", "tsk_bbbb01"]
    );
}

/// A project's plan is shown to a conversation only while it is attached there, the one its own model made included
/// (issue 157); a loose step stays, and so do what runs under the plan and that run's own checklist.
#[test]
fn a_plan_is_shown_only_where_it_is_attached() {
    let mut project = task("tsk_plan01", "ses_lighthouse", None, TaskState::Accepted);
    project.kind = theseus_protocol::tasks::TaskKind::Project;
    let under =
        |id: &str, parent: &str| task(id, "ses_lighthouse", Some(parent), TaskState::Accepted);
    let mut run = under("tsk_run001", "tsk_step01");
    run.session = Some("ses_run001".into());
    let all = vec![
        project,
        under("tsk_step01", "tsk_plan01"),
        run,
        under("tsk_check1", "tsk_run001"),
        task("tsk_loose1", "ses_lighthouse", None, TaskState::Accepted),
    ];
    let ids = |p: Option<&str>| {
        let kept = filed(all.clone(), p);
        kept.into_iter().map(|t| t.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(Some("tsk_plan01")).len(), 5);
    for elsewhere in [None, Some("tsk_other1")] {
        assert_eq!(ids(elsewhere), ["tsk_run001", "tsk_check1", "tsk_loose1"]);
    }
}

fn exec(state: theseus_kernel::ExecState, wake: Option<Wake>) -> Execution {
    let mut e: Execution = serde_json::from_value(serde_json::json!({
        "id": "exe_aaaa02", "schema": 2, "session_id": "ses_aaaa02", "kind": "task",
        "state": "running", "authority": {"principal": "operator", "ceilings": {}},
        "budget": {"limit_micros": 1000000, "spent_micros": 0, "reserved_micros": 0,
                   "held_unknown_micros": 0, "reservations": {}, "resets": 0},
        "outstanding": [], "queued_results": [], "turns": 0, "interrupted": 0,
        "resume_pending": false, "created_at_ms": 0, "updated_at_ms": 0
    }))
    .unwrap();
    e.state = state;
    e.wake = wake;
    e
}

/// A task with a session reads its execution's running state; its record's
/// own state once closed; a plan item always its own.
#[test]
fn a_task_sessions_state_follows_its_execution_when_read() {
    use theseus_kernel::ExecState as X;
    let mut t = task("tsk_aaaa02", "ses_lighthouse", None, TaskState::InProgress);
    t.session = Some("ses_aaaa02".into());
    assert_eq!(execution_of(&t).as_deref(), Some("exe_aaaa02"));
    let at = |e: &Execution| state_now(&t, Some(e));
    assert_eq!(at(&exec(X::Running, None)), TaskState::InProgress);
    assert_eq!(
        at(&exec(
            X::Waiting,
            Some(Wake::Confirm {
                confirm_id: "c".into()
            })
        )),
        TaskState::WaitingHuman
    );
    assert_eq!(
        at(&exec(
            X::Waiting,
            Some(Wake::Budget {
                correlation_id: "b".into()
            })
        )),
        TaskState::Suspended
    );
    assert_eq!(at(&exec(X::Cancelled, None)), TaskState::Suspended);
    t.state = TaskState::Done;
    assert_eq!(
        state_now(&t, Some(&exec(X::Running, None))),
        TaskState::Done
    );
    let item = task("tsk_cccc01", "ses_ferry", None, TaskState::Accepted);
    assert_eq!(
        state_now(&item, Some(&exec(X::Running, None))),
        TaskState::Accepted
    );
}

/// The view: a line per open task with its id, title, state, owner, deps, a
/// line of acceptance, and version; a closed subtree on one line with its
/// count; nothing for a scope without tasks.
#[test]
fn the_view_shows_open_tasks_and_folds_closed_subtrees() {
    let mut all = vec![
        task("tsk_aaaa01", "ses_lighthouse", None, TaskState::Accepted),
        task("tsk_bbbb01", "ses_lighthouse", None, TaskState::Done),
        task(
            "tsk_bbbb02",
            "ses_lighthouse",
            Some("tsk_bbbb01"),
            TaskState::Done,
        ),
        task(
            "tsk_bbbb03",
            "ses_lighthouse",
            Some("tsk_bbbb01"),
            TaskState::Abandoned,
        ),
    ];
    all[0].deps = vec!["tsk_bbbb01".into()];
    let v = view::render_for(&all, "ses_lighthouse", None).unwrap();
    let lines: Vec<&str> = v.text.lines().collect();
    assert!(lines[0].starts_with("[The task graph in this conversation's scope: 1 open, 3 closed."));
    assert_eq!(
        lines[1],
        "- tsk_aaaa01 \"chart the tsk_aaaa01 soundings\" [accepted] owner agent, the operator's \
         objective, deps tsk_bbbb01, accept: every buoy has a depth, v1"
    );
    assert_eq!(
        lines[2],
        "- tsk_bbbb01 \"chart the tsk_bbbb01 soundings\" [done], and 2 under it, all closed, v1"
    );
    assert_eq!(lines.len(), 3);
    assert_eq!(
        (
            v.summary.open,
            v.summary.closed,
            v.summary.lines,
            v.summary.left_out
        ),
        (1, 3, 2, 0)
    );
    assert!(view::render_for(&all, "ses_quay", None).is_none());
}

/// Past about 1,500 tokens the view shows open tasks only, then as many as
/// fit, and counts what it left out.
#[test]
fn the_view_is_bounded_and_counts_what_it_left_out() {
    let mut all = Vec::new();
    for i in 0..200 {
        let state = if i % 2 == 0 {
            TaskState::Accepted
        } else {
            TaskState::Done
        };
        all.push(task(&format!("tsk_{i:06}"), "ses_lighthouse", None, state));
    }
    let v = view::render_for(&all, "ses_lighthouse", None).unwrap();
    assert!(v.summary.tokens <= view::MAX_TOKENS + 40, "{:?}", v.summary);
    assert_eq!(v.summary.open, 100);
    assert_eq!(v.summary.closed, 100);
    assert!(
        v.summary.left_out >= 100,
        "every closed one first: {:?}",
        v.summary
    );
    assert_eq!(v.summary.lines + v.summary.left_out, 200);
    assert!(!v.text.contains("[done]"), "open tasks only past the bound");
    assert!(
        v.text.ends_with(&format!(
            "({} more left out past the view's bound; task.list or `theseus tasks` shows them all.)",
            v.summary.left_out
        )),
        "{}",
        v.text
    );
}

/// A check's basis over `ses_maker`, which excludes it (theseus-w8ys).
fn basis_over_maker() -> theseus_protocol::TaskCheck {
    theseus_protocol::TaskCheck {
        checked_task: "ses_maker".into(),
        checked_short: "maker".into(),
        report_node: "msg_report".into(),
        report_at_ms: 1,
        excluded_sessions: vec!["ses_maker".into()],
        admitted: vec![],
        profile: "sonnet".into(),
        provider: "anthropic".into(),
        model: "claude-sonnet-5-5".into(),
        overlaps: vec![],
        at_ms: 1,
    }
}

/// In a check's view, the checked task (with its deps and acceptance), a
/// task under it, and a record of an excluded session show id, title, and
/// state alone, counted as `restricted`; the check's own line is whole, and
/// the parent conversation's view is as `render` always made it.
#[test]
fn a_check_sees_the_checked_task_by_title_and_state() {
    let mut maker = task("tsk_maker", "ses_lighthouse", None, TaskState::Done);
    maker.session = Some("ses_maker".into());
    maker.deps = vec!["tsk_tide".into()];
    let tide = task("tsk_tide", "ses_lighthouse", None, TaskState::Accepted);
    let mut sub = task(
        "tsk_sub",
        "ses_lighthouse",
        Some("tsk_maker"),
        TaskState::Accepted,
    );
    sub.origin.by_model = true;
    // The check, under the checked task; another check under its subtask.
    let mut check = task(
        "tsk_check",
        "ses_lighthouse",
        Some("tsk_maker"),
        TaskState::InProgress,
    );
    check.session = Some("ses_check".into());
    let mut under_sub = task(
        "tsk_check2",
        "ses_lighthouse",
        Some("tsk_sub"),
        TaskState::InProgress,
    );
    under_sub.session = Some("ses_check2".into());
    let all = vec![maker, tide, sub.clone(), check.clone(), under_sub];
    let basis = basis_over_maker();

    let v = view::render_for(&all, "ses_check", Some(&basis)).unwrap();
    let lines: Vec<&str> = v.text.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "- tsk_maker \"chart the tsk_maker soundings\" [done]",
            &format!("  - {}", line(&check))
        ],
        "{}",
        v.text
    );
    assert_eq!(v.summary.restricted, 1);
    assert_eq!(
        v.text.matches("every buoy").count(),
        1,
        "the check's own acceptance alone: {}",
        v.text
    );

    // A task under the checked one shows bare too.
    let v = view::render_for(&all, "ses_check2", Some(&basis)).unwrap();
    assert_eq!(
        v.text.lines().nth(1).unwrap(),
        "- tsk_sub \"chart the tsk_sub soundings\" [accepted]",
        "{}",
        v.text
    );
    assert_eq!(v.summary.restricted, 1);

    // The ids a check sees bare: the checked task's subtree, and the
    // excluded session's record.
    let ids = view::restricted_ids(&all, &basis, "ses_check");
    let mut ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["tsk_check2", "tsk_maker", "tsk_sub"], "never its own");

    // The conversation's view is unchanged: whole lines, nothing restricted.
    let v = view::render_for(&all, "ses_lighthouse", None).unwrap();
    assert_eq!(v, view::render_for(&all, "ses_lighthouse", None).unwrap());
    assert!(v.text.contains(&line(&sub)), "{}", v.text);
    assert_eq!(v.summary.restricted, 0);
}

/// A change's board is its home's (39b): a plan item's home is its root's
/// origin session; a task session's own plan items, which no place routes,
/// belong to its parent's board.
#[test]
fn a_tasks_home_is_its_roots_origin_or_a_task_sessions_parents() {
    let mut delegated = task(
        "tsk_000delegate",
        "ses_lighthouse",
        None,
        TaskState::Accepted,
    );
    delegated.session = Some("ses_000delegate".into());
    let reef = task("tsk_reef", "ses_lighthouse", None, TaskState::Accepted);
    let north = task(
        "tsk_north",
        "ses_lighthouse",
        Some("tsk_reef"),
        TaskState::Accepted,
    );
    let inside = task("tsk_inside", "ses_000delegate", None, TaskState::Accepted);
    let under = task(
        "tsk_under",
        "ses_000delegate",
        Some("tsk_inside"),
        TaskState::Accepted,
    );
    let elsewhere = task("tsk_buoy", "ses_harbour", None, TaskState::Accepted);
    let all = vec![delegated, reef, north, inside, under, elsewhere];
    for t in &all[..5] {
        assert_eq!(home(&all, t), "ses_lighthouse", "{}", t.id);
    }
    assert_eq!(home(&all, &all[5]), "ses_harbour");
    assert_eq!(homed(&all, "ses_lighthouse").len(), 5);
}

/// What the model is told about abandoning is true in both postures: it asks
/// unless the operator set `task.close` to notify (theseus-3i6d1).
#[test]
fn the_models_words_on_abandoning_name_the_notify_posture() {
    use theseus_tools::Tool;
    let all = vec![task(
        "tsk_aaaa01",
        "ses_lighthouse",
        None,
        TaskState::Accepted,
    )];
    let head = view::render_for(&all, "ses_lighthouse", None).unwrap().text;
    let head = head.lines().next().unwrap().to_string();
    let desc = tools::TaskClose.description();
    for (what, text) in [("head", head.as_str()), ("description", desc)] {
        assert!(
            text.contains("abandon") && text.contains("notify") && !text.contains("task.close"),
            "{what}: {text}"
        );
    }
}

/// A run's ids and the short forms surfaces show name its task; a miss says
/// what to give instead.
#[test]
fn a_runs_id_or_a_shown_short_name_names_its_task() {
    let mut t = task(
        "tsk_0000lantern",
        "ses_lighthouse",
        None,
        TaskState::Accepted,
    );
    t.session = Some("ses_0000beacon".into());
    let all = vec![t];
    for name in [
        "ses_0000beacon",
        "exe_0000beacon",
        "task beacon",
        "tsk_…lantern",
        "…beacon",
    ] {
        assert_eq!(resolve(&all, name).unwrap().id, "tsk_0000lantern", "{name}");
    }
    let miss = resolve(&all, "exe_0000harbour").unwrap_err();
    assert!(
        miss.contains("no task is named") && miss.contains("tsk_"),
        "{miss}"
    );
}

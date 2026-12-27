//! What a snapshot keeps in sight though what it hangs from is quiet or over (`keep.rs`; issues 155, 156 and 40).

use theseus_protocol::work::panel::PanelPart;
use theseus_protocol::work::{attention_of, WorkKind, WorkState, WorkView};

use super::views::blank;
use super::{Scope, WorkBoard};

fn put(
    w: &mut WorkBoard,
    id: &str,
    parent: Option<&str>,
    state: WorkState,
    f: impl Fn(&mut WorkView),
) {
    let kind = if parent.is_some() {
        WorkKind::Task
    } else {
        WorkKind::Conversation
    };
    let mut v = blank(id, kind, 1_000);
    v.parent = parent.map(str::to_string);
    v.root = "exe_home".into();
    v.state = state;
    v.ended_at_ms = state.ended().then_some(2_000);
    f(&mut v);
    v.attention = attention_of(&v);
    w.install(v);
}

fn home() -> WorkBoard {
    let mut w = WorkBoard::default();
    put(&mut w, "exe_home", None, WorkState::Ready, |_| {});
    w
}

fn ids(w: &WorkBoard, ended: usize) -> Vec<String> {
    let (_, views, _) = w.snapshot_with(0, ended, &Scope::default());
    views.into_iter().map(|v| v.id).collect()
}

fn part(role: &str, ended: bool) -> PanelPart {
    PanelPart {
        id: "pnl_1".into(),
        title: "Cache design".into(),
        role: role.into(),
        order: 0,
        round: 1,
        at_round: 1,
        rounds: 2,
        check_of: None,
        verdict: None,
        passed: None,
        finding: None,
        ended: ended.then(|| "every check passed".into()),
    }
}

/// Issue 155: a task that failed days ago under a conversation at rest was in no snapshot, so after a reload or a restart
/// no surface showed it and there was nothing to dismiss.
#[test]
fn a_failure_under_a_quiet_conversation_is_always_in_the_snapshot_until_it_is_dismissed() {
    let mut w = home();
    put(
        &mut w,
        "exe_gulls",
        Some("exe_home"),
        WorkState::Failed,
        |_| {},
    );
    assert_eq!(ids(&w, 0), ["exe_home", "exe_gulls"]);
    put(
        &mut w,
        "exe_gulls",
        Some("exe_home"),
        WorkState::Failed,
        |v| v.dismissed = true,
    );
    assert!(ids(&w, 0).is_empty(), "a dismissed failure asks for no one");
}

/// The way to it goes through a task that has ended, and that task never leaves the board from over it.
#[test]
fn a_failure_under_a_task_that_ended_is_in_the_snapshot_and_keeps_it_on_the_board() {
    let mut w = home();
    put(&mut w, "exe_a", Some("exe_home"), WorkState::Done, |_| {});
    put(&mut w, "exe_b", Some("exe_a"), WorkState::Failed, |_| {});
    put(&mut w, "exe_c", Some("exe_home"), WorkState::Done, |_| {});
    assert_eq!(ids(&w, 0), ["exe_home", "exe_a", "exe_b"]);
    let over = |id: &str| (2_000, id.to_string());
    let left = w.leaving(vec![over("exe_a"), over("exe_c")], 0);
    assert_eq!(left, ["exe_c"], "what a failure hangs from stays");
}

/// An ended panel of two, one failed and one done, that cost 25 and 50 cents, and `newer` tasks that ended after them.
fn a_panel_of_two(ended: WorkState, newer: u64) -> WorkBoard {
    let mut w = home();
    for (id, role, state, at, cost) in [
        ("exe_arch", "architect", WorkState::Done, 10, 0.25),
        ("exe_check", "checker", ended, 11, 0.5),
    ] {
        put(&mut w, id, Some("exe_home"), state, |v| {
            v.panel = Some(part(role, true));
            v.ended_at_ms = Some(at);
            v.cost = Some(theseus_protocol::work::Cost {
                spent_usd: cost,
                limit_usd: 1.0,
                turn_usd: None,
            });
        });
    }
    for n in 0..newer {
        let id = format!("exe_n{n:03}");
        put(&mut w, &id, Some("exe_home"), WorkState::Done, |v| {
            v.ended_at_ms = Some(100 + n)
        });
    }
    w
}

/// A panel that ended with a failure still asks, and the role that did well is told with it however many tasks ended since:
/// alone, the failed one would stand for the whole panel, at its own cost.
#[test]
fn an_ended_panel_that_still_asks_is_kept_with_every_role() {
    let w = a_panel_of_two(WorkState::Failed, 40);
    let (_, views, _) = w.snapshot_with(0, 30, &Scope::default());
    let g = theseus_protocol::work::panel::groups(views.iter());
    assert_eq!(g.len(), 1);
    let ids: Vec<&str> = g[0].tasks().map(|v| v.id.as_str()).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    let cost: f64 = (g[0].tasks().filter_map(|v| v.cost))
        .map(|c| c.spent_usd)
        .sum();
    assert_eq!(cost, 0.75);
    assert_eq!(views.iter().filter(|v| v.id.contains("exe_n")).count(), 30);
}

/// The allowance never cuts through a panel: the newest finished task being one of its roles, both come.
#[test]
fn a_settled_panel_comes_whole_or_not_at_all() {
    let w = a_panel_of_two(WorkState::Done, 0);
    assert_eq!(ids(&w, 1), ["exe_home", "exe_arch", "exe_check"]);
    let w = a_panel_of_two(WorkState::Done, 3);
    assert!(!ids(&w, 3).iter().any(|i| i == "exe_arch"));
}

/// Nor does the board let one role go: not while another asks, and not while another is among the newest.
#[test]
fn a_panel_leaves_the_board_whole() {
    let all = |w: &WorkBoard| -> Vec<(u64, String)> {
        (w.views.values())
            .filter(|v| v.state.ended())
            .map(|v| (v.ended_at_ms.unwrap(), v.id.clone()))
            .collect()
    };
    let w = a_panel_of_two(WorkState::Failed, 4);
    assert_eq!(w.leaving(all(&w), 2), ["exe_n000", "exe_n001"]);
    let w = a_panel_of_two(WorkState::Done, 4);
    assert!(w.leaving(all(&w), 5).is_empty(), "one is among the newest");
    assert_eq!(w.leaving(all(&w), 4), ["exe_arch", "exe_check"]);
}

/// A task that works under one that ended is in the snapshot, with the one it hangs from.
#[test]
fn a_task_that_works_under_an_ended_one_is_in_the_snapshot() {
    let mut w = home();
    put(&mut w, "exe_a", Some("exe_home"), WorkState::Done, |_| {});
    put(&mut w, "exe_b", Some("exe_a"), WorkState::Running, |_| {});
    assert_eq!(ids(&w, 0), ["exe_home", "exe_a", "exe_b"]);
}

/// Issue 40: a paused task is held by the owner, and a held row under a quiet conversation was in no snapshot either.
#[test]
fn a_paused_task_is_in_the_snapshot() {
    let mut w = home();
    put(
        &mut w,
        "exe_held",
        Some("exe_home"),
        WorkState::Waiting,
        |v| v.paused = true,
    );
    assert_eq!(ids(&w, 0), ["exe_home", "exe_held"]);
}

/// A role that reported stays beside the others while its panel lives. One cleared does not: the daemon lets that happen only
/// to a panel its conversation left (`rpc/list_clear.rs`).
#[test]
fn a_panels_role_stays_while_the_panel_lives() {
    let mut w = home();
    put(&mut w, "exe_arch", Some("exe_home"), WorkState::Done, |v| {
        v.panel = Some(part("architect", false))
    });
    assert_eq!(ids(&w, 0), ["exe_home", "exe_arch"]);
    put(&mut w, "exe_arch", Some("exe_home"), WorkState::Done, |v| {
        v.panel = Some(part("architect", false));
        v.cleared_at_ms = Some(3_000);
    });
    assert!(ids(&w, 0).is_empty());
    put(&mut w, "exe_arch", Some("exe_home"), WorkState::Done, |v| {
        v.panel = Some(part("architect", true))
    });
    assert!(ids(&w, 0).is_empty());
}

/// Finished tasks come only as many as are asked for, the newest first, and never one the owner reviewed.
#[test]
fn finished_tasks_not_reviewed_come_as_asked() {
    let mut w = home();
    for (id, at) in [("exe_1", 10), ("exe_2", 20), ("exe_3", 30)] {
        put(&mut w, id, Some("exe_home"), WorkState::Done, |v| {
            v.ended_at_ms = Some(at);
            v.cleared_at_ms = (id == "exe_3").then_some(40);
        });
    }
    assert!(ids(&w, 0).is_empty());
    assert_eq!(ids(&w, 1), ["exe_home", "exe_2"]);
    assert_eq!(ids(&w, 9), ["exe_home", "exe_1", "exe_2"]);
}

/// A task's end is told though the one it hangs from ended long before. While the child waited it held its parent on the
/// board; the step that ended it let the parent go with everything under it, so the child left in the very step it ended
/// and every surface that follows the board kept its last word, "needs you".
#[test]
fn a_child_that_ends_long_after_its_parent_does_not_leave_the_board_in_that_step() {
    let mut w = home();
    put(&mut w, "exe_a", Some("exe_home"), WorkState::Done, |v| {
        v.ended_at_ms = Some(10)
    });
    put(&mut w, "exe_b", Some("exe_a"), WorkState::Cancelled, |v| {
        v.ended_at_ms = Some(9_000)
    });
    for n in 0..60u64 {
        let id = format!("exe_n{n:03}");
        put(&mut w, &id, Some("exe_home"), WorkState::Done, |v| {
            v.ended_at_ms = Some(100 + n)
        });
    }
    let (mut gone, mut before) = (Vec::new(), std::collections::HashMap::new());
    let f = super::tests::frame(9_000);
    let changed = ["exe_b".to_string()].into();
    w.prune(&f, &changed, &mut gone, &mut before);
    assert!(w.views.contains_key("exe_b"), "the end is told: {gone:?}");
    assert!(w.views.contains_key("exe_a"), "with what it hangs from");
    // The 49 newest others stay beside it; the older leave, and the two do when they are the oldest.
    let left: Vec<&str> = gone.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(left.len(), 11, "{left:?}");
    for n in 60..120u64 {
        let id = format!("exe_n{n:03}");
        put(&mut w, &id, Some("exe_home"), WorkState::Done, |v| {
            v.ended_at_ms = Some(10_000 + n)
        });
    }
    let changed = ["exe_n119".to_string()].into();
    w.prune(&f, &changed, &mut gone, &mut before);
    assert!(!w.views.contains_key("exe_a") && !w.views.contains_key("exe_b"));
}

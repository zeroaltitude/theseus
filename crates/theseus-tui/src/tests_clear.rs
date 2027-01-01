//! Clearing rows from the list (issue 139): `x` on the row under the cursor
//! sends `list.clear` for a done task or a quiet session, and refuses a row
//! that works or needs you with words; `X` shows the count, takes the days,
//! and asks once; the push's `cleared_at_ms` hides a row and its going away
//! brings it back; a task that works keeps its cleared conversation in the
//! tree; `C` shows the cleared rows and `u` brings one back; `?` lists the keys.

use crossterm::event::KeyCode;
use serde_json::json;
use theseus_protocol::error_code;

use crate::tests::*;

const DAY: u64 = 86_400_000;

/// The harbour, its old notes cleared by the owner.
fn cleared(mut v: theseus_protocol::ExecutionView, position: u64) -> serde_json::Value {
    v.position = position;
    v.cleared_at_ms = Some(T0);
    changed(&v)
}

/// Put the cursor on the one row a filter finds, and keep the filter.
async fn pick(rig: &mut Rig, text: &str) {
    rig.press(&[KeyCode::Char('/')]).await;
    rig.type_text(text).await;
    rig.press(&[KeyCode::Enter]).await;
}

/// `x` on a quiet session sends `list.clear` for it, and the footer says it
/// was cleared; the push's mark takes the row out of the list.
#[tokio::test]
async fn x_clears_the_quiet_session_under_the_cursor() {
    let world = harbour_world();
    world.lock().unwrap().answers.insert(
        "list.clear".into(),
        Ok(
            json!({"cleared": [{"session_id": "ses_old001", "execution_id": "exe_ses_old001"}],
                  "at_ms": T0}),
        ),
    );
    let mut rig = Rig::new(120, 24, script(world));
    rig.shows("old notes").await;
    pick(&mut rig, "old").await;
    rig.press(&[KeyCode::Char('x')]).await;
    rig.asked("list.clear", 1).await;
    assert_eq!(
        rig.daemon().asked("list.clear"),
        [json!({"sessions": ["ses_old001"]})]
    );
    rig.shows("✓ cleared old notes from the list").await;
    rig.press(&[KeyCode::Esc]).await;
    rig.daemon().notify(
        "execution.changed",
        cleared(conv(50, "ses_old001", "cancelled", None, 0.30), 101),
    );
    rig.settle().await;
    let screen = rig.screen().join("\n");
    assert!(!screen.contains("old notes"), "{screen}");
    assert!(screen.contains("DM"), "the rest stay: {screen}");
}

/// A done task is cleared by its execution.
#[tokio::test]
async fn x_clears_a_done_task_by_its_execution() {
    let mut rig = harbour_rig(120, 24);
    rig.shows("DM").await;
    pick(&mut rig, "sum the").await;
    rig.press(&[KeyCode::Char('x')]).await;
    rig.asked("list.clear", 1).await;
    assert_eq!(
        rig.daemon().asked("list.clear"),
        [json!({"executions": ["exe_ses_sum001"]})]
    );
}

/// A row that works, or waits on you, is refused with words, and nothing is
/// sent; so is a conversation with a task under it not done.
#[tokio::test]
async fn x_refuses_a_row_that_works_or_needs_you_with_words() {
    let mut rig = harbour_rig(120, 24);
    rig.shows("DM").await;
    pick(&mut rig, "tide").await;
    rig.press(&[KeyCode::Char('x')]).await;
    rig.shows("not cleared: it is working").await;
    rig.press(&[KeyCode::Esc]).await;
    pick(&mut rig, "spec").await;
    rig.press(&[KeyCode::Char('x')]).await;
    rig.shows("not cleared: it waits on you").await;
    rig.press(&[KeyCode::Esc]).await;
    pick(&mut rig, "DM").await;
    rig.press(&[KeyCode::Char('x')]).await;
    rig.shows("not cleared: 1 of its tasks is not done").await;
    rig.settle().await;
    assert!(rig.daemon().asked("list.clear").is_empty());
}

/// The daemon's refusals are said: a row it would not clear, and a caller
/// that is not the owner.
#[tokio::test]
async fn the_daemons_refusals_are_said() {
    let world = harbour_world();
    world.lock().unwrap().answers.insert(
        "list.clear".into(),
        Ok(json!({"cleared": [], "at_ms": T0,
                  "refused": [{"id": "ses_old001", "why": "it has something scheduled: a wake at 09:00"}]})),
    );
    let mut rig = Rig::new(120, 24, script(world.clone()));
    rig.shows("old notes").await;
    pick(&mut rig, "old").await;
    rig.press(&[KeyCode::Char('x')]).await;
    rig.shows("not cleared: it has something scheduled: a wake at 09:00")
        .await;
    world.lock().unwrap().answers.insert(
        "list.clear".into(),
        Err((error_code::REFUSED, "only the owner clears".into())),
    );
    rig.press(&[KeyCode::Char('x')]).await;
    rig.shows("refused: only the owner clears").await;
}

/// `X` shows what it would clear and the days, which the owner types; esc
/// clears nothing, and enter sends one `list.clear` for every done task and
/// every quiet session idle longer than the days.
#[tokio::test]
async fn bulk_clear_shows_the_count_takes_the_days_and_asks_once() {
    let world = harbour_world();
    world.lock().unwrap().answers.insert(
        "list.clear".into(),
        Ok(json!({"cleared": [
            {"session_id": "ses_old001", "execution_id": "exe_ses_old001"},
            {"session_id": "ses_sum001", "execution_id": "exe_ses_sum001"}], "at_ms": T0})),
    );
    let mut rig = Rig::new(120, 24, script(world));
    rig.shows("DM").await;
    NOW.with(|n| n.set(T0 + 8 * DAY));
    rig.press(&[KeyCode::Char('X')]).await;
    rig.shows("clear 1 done task, 1 conversation idle over N days? enter clears, esc keeps · N: 7")
        .await;
    rig.press(&[KeyCode::Esc]).await;
    rig.shows("nothing cleared").await;
    rig.press(&[KeyCode::Char('X'), KeyCode::Backspace, KeyCode::Char('9')])
        .await;
    rig.shows("clear 1 done task, 0 conversations idle over N days")
        .await;
    rig.press(&[KeyCode::Backspace, KeyCode::Char('7')]).await;
    rig.shows("clear 1 done task, 1 conversation idle over N days")
        .await;
    rig.settle().await;
    assert!(rig.daemon().asked("list.clear").is_empty(), "nothing yet");
    rig.press(&[KeyCode::Enter]).await;
    rig.asked("list.clear", 1).await;
    assert_eq!(
        rig.daemon().asked("list.clear"),
        [json!({"sessions": ["ses_old001"], "executions": ["exe_ses_sum001"]})]
    );
    rig.shows("✓ cleared 1 done task and 1 conversation from the list")
        .await;
    NOW.with(|n| n.set(T0));
}

/// A cleared row leaves the list and its counts; `C` shows it, `u` brings it
/// back through `list.unclear`, and a view without the mark (something
/// happened in it) is in the list again by itself.
#[tokio::test]
async fn the_cleared_filter_shows_cleared_rows_and_u_brings_one_back() {
    let mut rig = harbour_rig(120, 24);
    rig.shows("old notes").await;
    rig.daemon().notify(
        "execution.changed",
        cleared(conv(50, "ses_old001", "cancelled", None, 0.30), 101),
    );
    rig.settle().await;
    assert!(!rig.screen().join("\n").contains("old notes"));
    rig.press(&[KeyCode::Char('C')]).await;
    rig.shows("only cleared").await;
    rig.shows("old notes").await;
    assert!(!rig.screen().join("\n").contains("spec review"));
    rig.press(&[KeyCode::Down, KeyCode::Char('u')]).await;
    rig.asked("list.unclear", 1).await;
    assert_eq!(
        rig.daemon().asked("list.unclear"),
        [json!({"sessions": ["ses_old001"]})]
    );
    // Something happened in it: the push's view no longer says cleared.
    rig.daemon().notify(
        "execution.changed",
        changed(&conv(102, "ses_old001", "cancelled", None, 0.30)),
    );
    rig.settle().await;
    assert!(
        !rig.screen().join("\n").contains("old notes"),
        "not cleared now"
    );
    rig.press(&[KeyCode::Char('a')]).await;
    rig.shows("old notes").await;
}

/// A cleared conversation stays in the tree while a task under it works, and
/// leaves with its tasks once none does.
#[tokio::test]
async fn a_working_task_keeps_its_cleared_conversation_in_the_tree() {
    let mut rig = harbour_rig(120, 24);
    rig.shows("check the tide").await;
    rig.daemon().notify(
        "execution.changed",
        cleared(conv(90, "ses_dm0001", "waiting", input(), 0.42), 101),
    );
    rig.settle().await;
    let screen = rig.screen().join("\n");
    assert!(
        screen.contains("DM") && screen.contains("check the tide"),
        "{screen}"
    );
    rig.daemon().notify(
        "execution.changed",
        changed(&task(102, "ses_tide01", "ses_dm0001", "complete", 0.10)),
    );
    rig.settle().await;
    let screen = rig.screen().join("\n");
    assert!(!screen.contains("check the tide"), "{screen}");
    assert!(!screen.contains("DM"), "{screen}");
}

/// `u` off the cleared rows says where they are; `?` lists the new keys.
#[tokio::test]
async fn u_elsewhere_says_where_and_help_lists_the_keys() {
    let mut rig = harbour_rig(120, 40);
    rig.shows("DM").await;
    rig.press(&[KeyCode::Char('u')]).await;
    rig.shows("u brings a cleared row back: C shows them").await;
    rig.press(&[KeyCode::Char('?')]).await;
    rig.shows("C: only the cleared, u brings one back").await;
    rig.shows("x X        reviewed: clear the row (or its panel)")
        .await;
}

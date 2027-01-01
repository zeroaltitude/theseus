//! The one status text (build 325).

use serde_json::json;
use theseus_protocol::work::changes::{ChangeRow, ChangeStage, WorkChangesResult};
use theseus_protocol::work::WorkView;

use super::{text, Read};

const HOUR: u64 = 3_600_000;

fn task(
    id: &str,
    parent: Option<&str>,
    title: &str,
    state: &str,
    label: &str,
    shelf: &str,
) -> WorkView {
    serde_json::from_value(json!({
        "id": id, "kind": "task", "position": 1, "at_ms": 1, "parent": parent, "root": "exe_talk", "title": title,
        "state": state, "attention": {"level": "working", "label": label, "since_ms": 10 * HOUR},
        "started_at_ms": 9 * HOUR, "state_since_ms": 10 * HOUR, "shelf": shelf,
        "cost": {"spent_usd": 3.5, "limit_usd": 10.0},
    }))
    .unwrap()
}

fn change(title: &str, stage: ChangeStage, since_ms: u64, waits_on: Option<&str>) -> ChangeRow {
    ChangeRow {
        id: title.into(),
        title: title.into(),
        stage,
        since_ms: Some(since_ms),
        waits: None,
        waits_on: waits_on.map(str::to_string),
        ask: None,
        round: None,
        note: None,
        session_id: None,
        branch: None,
        commit: None,
    }
}

/// Seen live: two tasks were active, one of them waiting on the other, and the owner read that nothing was in flight.
#[test]
fn a_waiting_task_and_the_one_under_it_are_both_in_flight() {
    let said = text(&Read {
        now_ms: 12 * HOUR,
        views: vec![
            task(
                "exe_reef",
                None,
                "Chart the reef",
                "waiting",
                "waiting for a task",
                "in_flight",
            ),
            task(
                "exe_buoy",
                Some("exe_reef"),
                "Move the buoy",
                "running",
                "turn 4",
                "in_flight",
            ),
            task(
                "exe_late",
                None,
                "Paint the hull",
                "waiting",
                "sleeping",
                "scheduled",
            ),
            task(
                "exe_held",
                None,
                "Dredge the canal",
                "waiting",
                "paused by you",
                "paused",
            ),
        ],
        needs: Some(vec![]),
        changes: Some(WorkChangesResult::default()),
        ..Read::default()
    });
    assert!(
        said.starts_with("**Running: 2 tasks**\n- Chart the reef · waiting for a task, for 2 h"),
        "{said}"
    );
    assert!(
        said.contains("\n  - Move the buoy · turn 4, for 2 h"),
        "{said}"
    );
    assert!(said.contains("$3.50 of $10"), "{said}");
    assert!(
        said.contains("**Held or blocked: 1**\n- Dredge the canal · paused by you"),
        "{said}"
    );
    assert!(
        !said.contains("Paint the hull"),
        "a task set for later does not run: {said}"
    );
}

/// What landed is today's alone, and what is finished and not live says why.
#[test]
fn landed_is_today_and_not_live_says_why() {
    let said = text(&Read {
        now_ms: 40 * HOUR,
        day_ms: 30 * HOUR,
        needs: Some(vec!["May it delete the old charts?".into()]),
        changes: Some(WorkChangesResult {
            finished: vec![
                change("The tide table", ChangeStage::Live, 31 * HOUR, None),
                change("An older one", ChangeStage::Live, 20 * HOUR, None),
                change("One that failed", ChangeStage::Failed, 32 * HOUR, None),
            ],
            in_flight: vec![
                change(
                    "The lamp",
                    ChangeStage::Merged,
                    33 * HOUR,
                    Some("the install"),
                ),
                change("Still written", ChangeStage::Working, 33 * HOUR, None),
            ],
            ..Default::default()
        }),
        spent_usd: 12.345,
        ..Read::default()
    });
    assert!(said.contains("**Running: no task**"), "{said}");
    assert!(said.contains("**Waits for you: 1 ("), "{said}");
    assert!(
        said.contains("**Landed today: 1**\n- The tide table\n"),
        "{said}"
    );
    assert!(
        !said.contains("An older one") && !said.contains("One that failed"),
        "{said}"
    );
    assert!(
        said.contains(
            "**Finished, not live: 1**\n- The lamp · on main, not installed; waits on the install"
        ),
        "{said}"
    );
    assert!(!said.contains("Still written"), "{said}");
    assert!(
        said.contains("**Today cost $12.35**") || said.contains("**Today cost $12.34**"),
        "{said}"
    );
}

/// What was not read is said: never "nothing".
#[test]
fn what_could_not_be_read_is_said() {
    let said = text(&Read::default());
    assert!(said.contains("Waits for you: could not be read"), "{said}");
    assert!(
        said.contains("Landed, and not live yet: could not be read"),
        "{said}"
    );
}

/// A busy day fits one message: a longer one would be refused by the chat, and he would have nothing.
#[test]
fn a_busy_day_fits_one_message_and_counts_the_rest() {
    let long = "a title that goes on for as long as anybody would write one, and then a little longer than that";
    let said = text(&Read {
        now_ms: 12 * HOUR,
        views: (0..40)
            .map(|i| {
                task(
                    &format!("exe_{i}"),
                    None,
                    long,
                    "running",
                    long,
                    "in_flight",
                )
            })
            .collect(),
        needs: Some(vec![long.into(); 30]),
        changes: Some(WorkChangesResult {
            finished: vec![change(long, ChangeStage::Live, HOUR, None); 30],
            in_flight: vec![change(long, ChangeStage::Merged, HOUR, Some(long)); 30],
            ..Default::default()
        }),
        ..Read::default()
    });
    assert!(said.encode_utf16().count() <= super::FITS, "{}", said.len());
    assert!(said.starts_with("**Running: 40 tasks**\n- "), "{said}");
    assert!(said.contains("more\n"), "{said}");
}

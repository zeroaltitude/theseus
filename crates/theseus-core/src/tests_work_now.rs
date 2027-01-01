//! The one status text (build 325).

use serde_json::json;
use theseus_protocol::work::WorkView;

use super::{text, Read};
use crate::landing::book::{Landing, Step};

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

fn landing(title: &str, step: Step, at_ms: u64) -> Landing {
    Landing {
        title: title.into(),
        at_ms,
        ended_ms: match step {
            Step::Waits | Step::Merged => 0,
            _ => at_ms,
        },
        step,
        ..Landing::default()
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
        landings: Some(vec![]),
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

/// What landed is today's alone, what came back says why, and a landing under way is work (seen live 01-01: nothing worked,
/// it was said, while a landing ran whose turn had ended).
#[test]
fn landed_is_today_and_a_landing_under_way_runs() {
    let said = text(&Read {
        now_ms: 40 * HOUR,
        day_ms: 30 * HOUR,
        needs: Some(vec!["May it delete the old charts?".into()]),
        landings: Some(vec![
            landing("An older one", Step::Live, 20 * HOUR),
            landing("The tide table", Step::Live, 31 * HOUR),
            landing("The bell", Step::Stopped("a red test".into()), 32 * HOUR),
            landing("The lamp", Step::Merged, 38 * HOUR),
        ]),
        spent_usd: 12.345,
        ..Read::default()
    });
    for has in [
        "**Running: 1 task**\n- The lamp · landing, for 2 h\n",
        "**Waits for you: 1 (",
        "**Landed today: 1**\n- The tide table\n",
        "**Did not land: 1**\n- The bell · a red test\n",
        "**Today cost $12.3",
    ] {
        assert!(said.contains(has), "{has}: {said}");
    }
    assert!(!said.contains("An older one"), "{said}");
}

/// What was not read is said: never "nothing".
#[test]
fn what_could_not_be_read_is_said() {
    let said = text(&Read::default());
    assert!(said.contains("Waits for you: could not be read"), "{said}");
    assert!(said.contains("Landed today: could not be read"), "{said}");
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
        landings: Some(vec![landing(long, Step::Live, HOUR); 30]),
        ..Read::default()
    });
    assert!(said.encode_utf16().count() <= super::FITS, "{}", said.len());
    assert!(said.starts_with("**Running: 40 tasks**\n- "), "{said}");
    assert!(said.contains("more\n"), "{said}");
}

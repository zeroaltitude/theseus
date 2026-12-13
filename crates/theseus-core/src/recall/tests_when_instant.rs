//! The history tool's `when`, `from` and `to` read the full timestamp the tools print (RFC 3339), not only a
//! day or a minute: such a call failed as "does not read as a time".

use super::when::read_local;
use crate::view::history::HistoryArgs;

/// 2026-12-12 12:00 UTC.
const NOW: u64 = 1_797_076_800_000;

/// Unix ms of 2026-12-11 17:50:00 UTC (10:50 at -07:00).
const INSTANT: u64 = 1_797_011_400_000;

#[test]
fn a_timestamp_with_seconds_and_an_offset_is_that_second() {
    for text in [
        "2026-12-11T10:50:00-07:00",
        "2026-12-11T17:50:00Z",
        "2026-12-11T17:50:00+00:00",
        "2026-12-11 18:50:00+0100",
        "2026-12-11T17:50:00.250Z",
    ] {
        let w = read_local(text, NOW).unwrap_or_else(|| panic!("{text:?}"));
        assert_eq!(w.from_ms, Some(INSTANT), "{text:?}");
        assert_eq!(w.to_ms, Some(INSTANT + 1_000), "{text:?}");
    }
}

#[test]
fn a_timestamp_with_z_and_no_seconds_is_that_minute() {
    let w = read_local("2026-12-11T17:50Z", NOW).expect("a minute");
    assert_eq!(
        (w.from_ms, w.to_ms),
        (Some(INSTANT), Some(INSTANT + 60_000))
    );
}

#[test]
fn a_malformed_timestamp_is_still_refused() {
    for text in [
        "2026-12-11T10:50:00-7:00",
        "2026-12-11T10:50:00-25:00",
        "2026-12-11T10:50:61Z",
        "2026-12-11T10:50:00.Z",
        "2026-12-11T10:50:0Z",
        "2026-12-11T10:50:00+ab:cd",
        "2026-12-13T10:50:00Z",
        "2026-12-11T10:50+😀",
        "2026-12-11T10:50:00+1€",
        "2026-12-11 09:00-10:00",
        "2026-12-11T10:50-07:00",
    ] {
        assert_eq!(read_local(text, NOW), None, "{text:?}");
    }
}

#[test]
fn the_history_tool_reads_a_timestamp_for_when_from_and_to() {
    let from = HistoryArgs {
        from: Some("2026-12-04T20:30:00-07:00".into()),
        to: Some("2026-12-11T10:50:00-07:00".into()),
        ..Default::default()
    };
    let w = crate::history_tool::span_of(&from, NOW)
        .expect("a span")
        .expect("one is named");
    assert_eq!(w.from_ms, Some(1_796_441_400_000));
    assert_eq!(w.to_ms, Some(INSTANT + 1_000));
}

#[test]
fn a_refusal_says_how_to_read_without_a_time() {
    let a = HistoryArgs {
        when: Some("all".into()),
        ..Default::default()
    };
    let e = crate::history_tool::span_of(&a, NOW).unwrap_err();
    assert!(e.contains("leave when, from and to out"), "{e}");
}

/// Through the tool's own run a time that does not read is a refusal: its row is marked `refused`, for which
/// no cause is filed, and the model is still told how to read with no time limit.
#[tokio::test]
async fn a_time_that_does_not_read_is_a_refusal_through_the_tools_run() {
    use crate::tests_places::{answers_a_call, result_of, rig_scripted, session, turn};
    let r = rig_scripted(
        |_| {},
        |req| match answers_a_call(req) {
            true => crate::provider::Scripted::text("Read."),
            false => crate::provider::Scripted::tools(
                "",
                &[("h1", "context_history", serde_json::json!({"when": "all"}))],
            ),
        },
    );
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "look back").await;
    let said = result_of(&r.core, &sid, "h1");
    assert!(said.contains("leave when, from and to out"), "{said}");
    let rows = crate::test_support::ledger_rows_2k(&r.core, "action.failed");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].data["failure"], "refused", "{rows:?}");
}

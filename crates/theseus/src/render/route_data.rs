//! The status line's route words: `pinned` from the route's recorded reason
//! (theseus-h66v4.3). The data rule's words (theseus-a1wvq.11) went with the
//! restricted-origin rule (2026-11-21).

use theseus_protocol::route::TurnRoute;
use theseus_protocol::TurnSubmitResult;

use super::status_line;

fn result(mode: Option<&str>) -> TurnSubmitResult {
    TurnSubmitResult {
        route: Some(TurnRoute {
            mode: mode.map(Into::into),
            reason: "verdict".into(),
            from: "sonnet".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The status line already says `pinned` from the route's recorded reason
/// (theseus-h66v4.3 left it alone): a pin on the config's own profile and model
/// reads pinned, and the same turn chosen by Jev, or run on the default when
/// Jev said nothing, does not.
#[test]
fn the_status_line_says_pinned_by_the_reason_and_not_by_the_model() {
    let ran = |reason: &str, mode: Option<&str>| {
        let mut r = result(mode);
        r.profile = "sonnet".into();
        r.provider = "anthropic".into();
        r.model = "claude-sonnet-5-5".into();
        r.route.as_mut().unwrap().reason = reason.into();
        status_line(&r)
    };
    assert!(
        ran("pinned", None).contains(" \u{b7} route pinned \u{b7} "),
        "{}",
        ran("pinned", None)
    );
    assert!(ran("pinned", Some("quick")).contains("quick (pinned)"));
    for other in ["verdict", "no_verdict", "shadow"] {
        assert!(!ran(other, None).contains("pinned"), "{other}");
    }
}

/// Why the turn ran on its model (issue 131, build 259): the daemon's phrase rides the status line beside the route's
/// words; a result with none (an older daemon) reads as it did.
#[test]
fn the_status_line_says_why_the_turn_ran_on_its_model() {
    let mut r = result(Some("gpt_oss"));
    r.profile = "gpt_oss".into();
    r.provider = "cerebras".into();
    r.model = "gpt-oss-120b".into();
    let before = status_line(&r);
    r.route.as_mut().unwrap().why = Some("Jev: quick reply".into());
    let line = status_line(&r);
    assert!(
        line.contains(" \u{b7} gpt_oss (verdict) \u{b7} Jev: quick reply \u{b7} "),
        "{line}"
    );
    assert_eq!(line.replacen(" \u{b7} Jev: quick reply", "", 1), before);
    r.route.as_mut().unwrap().mode = None;
    r.route.as_mut().unwrap().reason = "pinned".into();
    r.route.as_mut().unwrap().why = Some("pinned by you".into());
    assert!(
        status_line(&r).contains(" \u{b7} route pinned \u{b7} pinned by you \u{b7} "),
        "{}",
        status_line(&r)
    );
}

/// `ask --trace` (build 259): routing's mark names where the turn ran and the daemon's phrase, which the clipped row
/// cut off; a mark with no phrase is the clipped row it was.
#[test]
fn the_traces_route_mark_says_why() {
    use super::{span_lines, Frame};
    let mark = |attrs: serde_json::Value| theseus_protocol::Span {
        name: "route".into(),
        kind: "mark".into(),
        start_us: 10,
        end_us: Some(10),
        attrs,
        children: vec![],
    };
    let line = |s: &theseus_protocol::Span| span_lines(s, 0, &Frame::turn(s))[0].text.clone();
    let with = mark(
        serde_json::json!({"profile": "gpt_oss", "reason": "verdict", "from": "sonnet",
        "why": "Jev: quick reply", "est_tokens": 65000}),
    );
    assert!(
        line(&with).ends_with("route [mark]  \u{2192} gpt_oss (verdict): Jev: quick reply"),
        "{}",
        line(&with)
    );
    let without = mark(serde_json::json!({"profile": "sonnet", "reason": "verdict"}));
    assert!(
        line(&without).contains("route [mark]  {"),
        "{}",
        line(&without)
    );
}

//! The rollback census: every rollback rule an embedded pack declares that no
//! production code can ever feed.
//!
//! A `RollbackRule` is counted only from a `CanaryEvent` handed to
//! `Ladder::land`. Four `CanaryEvent` kinds (`TaskSpend`, `OperatorStop`,
//! `OnPath`, `RoleSwitch`) have no production constructor, so the four rules
//! they feed (`spend_ratio`, `operator_stop_within_nudge`, `on_path_p95`,
//! `switches_per_exchange`) are declared and can never fire. This test holds
//! that list, positively: a pack that gains or loses a `[[rollback]]`
//! declaration moves it and is seen rather than silent.
//!
//! What it does NOT see is production code. It reads only `embedded()` and the
//! hand-written `FEEDABLE` below, so `FEEDABLE` is hand-maintained: wiring a
//! producer for one of the four kinds requires a hand edit here (`FEEDABLE` and
//! `EXPECTED_DEAD`), and nothing enforces it. Until that edit, a rule that now
//! fires is still held as dead.
//! No clock is read.

use crate::pack::embedded;

/// The rules a production site can feed, each with its producer.
const FEEDABLE: [&str; 5] = [
    // `NudgedTurnEnded`: theseus-core `turn/nudge_step.rs:204`.
    "nudge_loop",
    // `Notice`: theseus-core `judge/notice.rs:184` and `:461`.
    "notices_per_day",
    // `Label`: `judge/notice.rs:185`, `judge/inbound.rs:660`, `judge/mod.rs:430`.
    "labels_per_day",
    // `Pinned`: `judge/inbound.rs:640`.
    "pins_per_day",
    // `BreakerOpened`: `judge/sink.rs:426`.
    "opens_per_day",
];

/// Every (pack, rule) pair declared and unfed, sorted.
const EXPECTED_DEAD: [(&str, &str); 0] = [];

#[test]
fn the_rollback_rules_no_production_code_can_feed_are_exactly_these() {
    let packs = embedded().as_ref().expect("the embedded packs parse");
    let mut declared = 0;
    let mut dead: Vec<(String, &str)> = Vec::new();
    for p in packs {
        for r in &p.rollback {
            declared += 1;
            if !FEEDABLE.contains(&r.name()) {
                dead.push((p.name(), r.name()));
            }
        }
    }
    dead.sort();
    let expected: Vec<(String, &str)> = EXPECTED_DEAD
        .iter()
        .map(|(p, r)| ((*p).to_string(), *r))
        .collect();
    assert_eq!(
        declared, 12,
        "the embedded packs declare 12 rollback rules in all (15 left with the versions issue 44 retired, 3 with route.v10 in issue 46, \
         route.v12 declares two where route.v11 declared three, classify.v5 and classify.v6 none where classify.v4 declared one, \
         loop.v2 one where loop.v1 declared four, and undo.v2 one where undo.v1 declared two (undo.v3, issue 97, the same one); security.v4 declares \
         the two its pack's adoption gave security.v3, which declared none, both fed; and security.v5, the gate's \
         from issue 77, declares v4's two, both fed; security.v6, the gate's since issue 105, declares v5's two, both fed; directive.v3, capture's since issue 101, declares directive.v2's one beside it; route.v23 (issue 131's third part; route.v21 since its second, route.v20 since issue 131, route.v19 since issue 120, route.v17 since issue 119, route.v15 since issue 101's second part), route.v14's two)"
    );
    assert_eq!(
        dead, expected,
        "the declared rollback rules no code feeds changed"
    );
}

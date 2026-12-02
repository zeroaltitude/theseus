//! The effort ceiling (effort.v2, `CatalogEntry::effort_ceiling`): Opus 5.5
//! runs hard work at `high` where Jev says `max`, so hard work moves to a
//! stronger model before it moves to a higher effort (the Opus-max vs
//! Fable-high pilot, 2026-12-02). A `[catalog]` table lifts the ceiling, and a
//! model without one runs Jev's level. The rig is `tests_route`'s.

use serde_json::Value;
use theseus_judge::fake::FakeJev;

use crate::provider::ProviderRequest;
use crate::tests_route::{decided, opus_uncapped, rig, turn};
use crate::tests_route_open::says;

/// The top-level effort a request carries.
fn top(req: &ProviderRequest) -> Option<&str> {
    req.output_config.as_ref()?.get("effort")?.as_str()
}

/// What the row says of the effort: Jev's level, and the level run.
fn said_and_ran(row: &Value) -> (Option<&str>, Option<&str>) {
    (row["effort"].as_str(), row["effort_ran"].as_str())
}

/// Jev says max for a review on Opus: the request carries Opus's ceiling,
/// `high`, and the row keeps what Jev said beside it. A `[catalog]` table that
/// lifts the ceiling runs `max`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opus_runs_a_max_answer_at_its_ceiling_and_a_catalog_table_lifts_it() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.95);
    let r = rig(Some(&jev), 1, |_| {});
    let res = turn(&r.core, None, "Review this plan for mistakes.", None).await;
    assert_eq!(res.profile, "opus", "{:?}", res.route);
    let req = &r.claude.requests()[0];
    assert_eq!(
        (req.model.as_str(), top(req)),
        ("claude-opus-5-5", Some("high"))
    );
    let row = &decided(&r.core.store)[0];
    assert_eq!(said_and_ran(row), (Some("max"), Some("high")), "{row}");
    let jev = FakeJev::start().unwrap();
    says(&jev, "opus", "max", 0.95);
    let r = rig(Some(&jev), 1, opus_uncapped);
    let res = turn(&r.core, None, "Review this plan for mistakes.", None).await;
    assert_eq!(res.profile, "opus", "{:?}", res.route);
    assert_eq!(top(&r.claude.requests()[0]), Some("max"));
    let row = &decided(&r.core.store)[0];
    assert_eq!(said_and_ran(row), (Some("max"), Some("max")), "{row}");
}

/// Fable 5.2, the model hard work moves to, has no ceiling: Jev's `max` runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_without_a_ceiling_runs_jevs_max() {
    let jev = FakeJev::start().unwrap();
    says(&jev, "fable", "max", 0.95);
    let r = rig(Some(&jev), 1, |_| {});
    let res = turn(
        &r.core,
        None,
        "How should the whole store recover from a torn write? Think as hard as you can.",
        None,
    )
    .await;
    assert_eq!(res.profile, "fable", "{:?}", res.route);
    let row = &decided(&r.core.store)[0];
    assert_eq!(said_and_ran(row), (Some("max"), Some("max")), "{row}");
}

//! The least budget a refused task is told to give pays for its first call, as the call is really reserved: with the tools
//! and words it carries. Under it, a task that was let in ended `spend_hard_stop` before its first call.

use theseus_kernel::ExecState;
use theseus_protocol::task_start::TaskStartParams;

use crate::approval::{Answerer, Surface};
use crate::provider::Scripted;
use crate::tests_tasks::{exec, rig, until};

#[tokio::test]
async fn the_least_it_names_pays_for_the_first_call() {
    let r = rig(|_| Scripted::text("Counted 14 boats."), |_| {});
    let by = || Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    };
    let dear = {
        let costs = crate::one_call::costs(&r.core.cfg, &r.core.catalog, 0);
        costs.into_iter().max_by_key(|(_, c)| *c).unwrap().0
    };
    let params = |usd: f64| TaskStartParams {
        brief: "Count the boats at the north pier, then the south. ".repeat(600),
        budget_usd: Some(usd),
        profile: Some(dear.clone()),
        ..Default::default()
    };
    let e = r.core.task_start(&params(0.01), by()).unwrap_err().message;
    let least: f64 = e
        .split("Give it at least $")
        .nth(1)
        .and_then(|s| s.split([',', ' ']).next())
        .map(|s| s.trim_end_matches('.'))
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("{e}"));
    let started = r.core.task_start(&params(least), by()).unwrap();
    let id = started.session_id.replacen("ses_", "exe_", 1);
    until("the task ended", || {
        let e = exec(&r.core, &id);
        e.state == ExecState::Failed || e.budget.spent_micros > 0
    })
    .await;
    let ran = exec(&r.core, &id);
    assert_ne!(ran.state, ExecState::Failed, "${least} was said to do");
}

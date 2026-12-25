//! The core's own fixer and approver: one turn each, in a `"self"` session of its own, as the
//! review's check turn is (`review::CheckTurn`), so the turn's self-budget step reserves and
//! settles each call against the day's self spend exactly as the review's are.
//!
//! The fixer's session is given the item's tree as its own (`Board::roots`, which `own_tree`
//! reads): the file tools write there, its commands run on the machine with the item's build
//! folder, exactly as the builder's do (issue 96). The code commits what it leaves, and its root
//! is taken back when its turn ends.
//!
//! Each session is registered for its role before its first turn (`rsi::roles`): what it is
//! offered is that role's, and `self.propose_change` refuses it. Each turn has a wall-clock limit,
//! `[self_fix] turn_minutes` ([`within`]), as the review's turn now does.

use std::sync::Arc;
use std::time::Duration;

use theseus_protocol::{SessionOpenParams, TurnSubmitResult};

use super::{answered, ApproveAsk, FixAsk, FixFut, Fixed, Fixer};
use crate::rpc::Core;
use crate::rsi::join::review::{self, said, Review};
use crate::rsi::roles::Role;
use crate::turn::{Target, TurnRequest};
use crate::verdict_form::{given, Owed};

/// The most of a diff the fixer is given, in characters.
const DIFF_CHARS: usize = 40_000;

/// The fixer's text (issue 96: an open problem, not a list of rules): what failed, the evidence,
/// how anyone would know it is fixed, the tree it works in, what happens to its change after it,
/// and how to answer.
pub fn fix_prompt(a: &FixAsk) -> String {
    let (head, cut) = crate::scrub::safe::head(&a.diff, DIFF_CHARS);
    let mut diff = head.to_string();
    if cut {
        diff.push_str("\n[the diff is cut here: read the rest from the tree]");
    }
    format!(
        "You are the fixer of a change Theseus made to its own source, on branch {branch} for \
         backlog item {item}. Its {point} failed, and the failure is below with the item's \
         evidence and the branch's diff.\n\n\
         The problem: make the {point} pass by repairing what is wrong, wherever it is. You have \
         the whole tree at `{tree}` (the branch, checked out): the code, its tests, and the \
         gate's own scripts when the fault is in them. Edit it with the file tools by absolute \
         path, and run what you need from that tree with proc.run: your commands run on the \
         machine, as the gate's do. You decide how. {code_tools}\n\n\
         It is done when the failure below is gone for the right reason: the change does what \
         it set out to do, and the test or check that failed passes because what it checks is \
         now true.\n\n\
         What happens to your change, so you can judge it as the others will: Theseus commits \
         and signs what you leave in the tree's files, as one commit (a fix of up to {lines} \
         lines in {files} files is made at this point; a larger one is the builder's next \
         attempt). The model that built the branch reads that commit alone and accepts or \
         rejects it, and the gate runs again. Then the join's independent review reads the \
         whole branch on another model, and the owner's one card before it is published names \
         every protected thing it touches (a keel file, a test removed or loosened, a raised \
         limit): you may change any of them when the fault needs it. {testimony}\n\n\
         When you are finished, answer with `verdict_give`: `done` and one sentence of why it repairs \
         the fault, or `none` and why it cannot be repaired here. Without it nothing of your change is \
         kept.\n\n\
         ## What failed\n\n```text\n{failure}\n```\n\n## The item's evidence\n\n{evidence}\n\n\
         ## The branch's diff against main\n\n```diff\n{diff}\n```",
        branch = a.branch,
        item = a.item,
        point = match a.point {
            super::Point::Gate => "gate",
            super::Point::Review => "independent review",
        },
        tree = a.tree,
        lines = a.lines,
        files = a.files,
        failure = a.failure,
        evidence = a.evidence,
        testimony = crate::rsi::backlog::brief::TESTIMONY,
        code_tools = crate::rsi::backlog::brief::CODE_TOOLS,
    )
}

/// The approver's text: the fix's commit alone, its reason, the fault it answered. The approver is
/// the independent read of the fix (issue 36): what it judges is said as the questions it answers.
pub fn approve_prompt(a: &ApproveAsk) -> String {
    let (diff, _) = crate::scrub::safe::head(&a.diff, DIFF_CHARS);
    format!(
        "You built branch {branch} of Theseus's own source, for backlog item {item}. Its {point} \
         failed, and another model, {fixer}, repaired it with the one commit below, which may \
         touch any file of the tree, its tests and the gate's scripts included. Nobody approves \
         their own work, so you read that commit alone and judge it: does it repair the fault \
         for the right reason? Does what failed now pass because what it checks is true, or \
         because the check was changed to agree (a loosened assertion, a test skipped, a \
         constant or a limit an assertion reads moved to fit)? Does it keep what the change is \
         for? A test changed to describe what is true is a repair; a test changed so a fault \
         cannot be seen is not.\n\n\
         Answer with `verdict_give`: accept or reject, and one reason each. Without it your answer \
         counts as a reject.\n\n## The fault it answered\n\n```text\n{failure}\n```\n\n\
         ## The fixer's reason\n\n{reason}\n\n## The commit {head}, alone\n\n```diff\n{diff}\n```",
        branch = a.branch,
        item = a.item,
        point = a.point.words().trim_start_matches("at "),
        fixer = a.fixer,
        failure = a.failure,
        reason = a.reason,
        head = a.head,
    )
}

/// The core's fixer and approver: a turn each.
pub struct Turns;

/// `session` works in the tree named `slug`, as that item's builder does: what `own_tree` reads
/// for a self session's own tree and its build folder.
pub(crate) fn confine(core: &Core, session: &str, slug: &str) {
    core.tools
        .self_pr
        .roots
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(session.to_string(), slug.to_string());
}

/// `session`'s tree taken back.
pub(crate) fn release(core: &Core, session: &str) {
    core.tools
        .self_pr
        .roots
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(session);
}

/// The wall-clock limit of a fixer's, an approver's and a reviewer's turn.
pub(crate) fn limit(core: &Core) -> Duration {
    Duration::from_secs(core.cfg.self_fix.turn_minutes.max(1) * 60)
}

/// The limit of a reviewer's turn: [`limit`] while `[self_fix]` is on; none with it off, where a
/// review runs as long as it did before issue 36.
pub(crate) fn review_limit(core: &Core) -> Option<Duration> {
    core.cfg.self_fix.on().then(|| limit(core))
}

/// The class of a turn stopped at its limit: a failure that does not clear by itself, so a review
/// stopped there three times in a row holds the change for the owner (`join::unreviewable`), and a
/// fixer or an approver stopped there is a fix that did not hold.
pub const LIMIT_CLASS: &str = "turn_limit";

/// Until `session`'s turn has run for `limit`: what it stood in line to compile is no time of its own (issue 171).
async fn past(core: &Core, session: &str, limit: Duration) {
    let t0 = tokio::time::Instant::now();
    loop {
        let whole = limit + core.tools.self_pr.turns.waited(session);
        match whole.saturating_sub(t0.elapsed()) {
            Duration::ZERO => return,
            left => tokio::time::sleep(left).await,
        }
    }
}

/// `turn` (of `session`, whose execution is `exec`) to its end, or stopped once it has run for
/// `limit`: its execution is stopped, the turn is let reach its next step, and the answer is a
/// failed turn of [`LIMIT_CLASS`] that says it ran past its limit.
pub(crate) async fn within(
    core: &Core,
    session: &str,
    exec: Option<&str>,
    limit: Duration,
    turn: impl std::future::Future<Output = anyhow::Result<TurnSubmitResult>>,
) -> anyhow::Result<TurnSubmitResult> {
    tokio::pin!(turn);
    tokio::select! {
        r = &mut turn => r,
        () = past(core, session, limit) => {
            // Its execution is stopped, and the turn is given a minute to reach its next step and
            // settle what it holds; a turn with no execution has nothing to stop or wait for.
            if let Some(e) = exec {
                if let Err(err) = core.stop_execution(e, "self loop: the turn ran past its limit").await {
                    tracing::warn!(error = %format!("{err:#}"), "a self turn past its limit was not stopped");
                }
                let _ = tokio::time::timeout(Duration::from_secs(60), &mut turn).await;
            }
            Err(anyhow::Error::new(crate::turn::TurnError {
                class: LIMIT_CLASS.into(),
                transient: false,
                usage_unknown: true,
                turn_id: session.to_string(),
                session_id: session.to_string(),
                elapsed_ms: u64::try_from(limit.as_millis()).unwrap_or(u64::MAX),
                trace: None,
                usage: theseus_protocol::Usage::default(),
                cost_usd: None,
                tool_calls: 0,
                source: anyhow::anyhow!(
                    "it ran past its limit of {} minutes, [self_fix] turn_minutes, and was stopped",
                    limit.as_secs() / 60
                ),
            }))
        }
    }
}

/// One turn in a new `"self"` session opened for `role`: its output, cost, profile and model.
pub(in crate::rsi::join) async fn turn(
    core: &Arc<Core>,
    role: Role,
    label: String,
    author: &str,
    input: String,
    target: Target,
    root: Option<&str>,
) -> anyhow::Result<(String, TurnSubmitResult)> {
    // Its role rides in the frame that opens its session (`rsi::roles`), so no reader ever finds the session
    // without it.
    let rec = core.open_session_with(
        SessionOpenParams {
            label: Some(label),
            ..SessionOpenParams::default()
        },
        (
            theseus_kernel::Authority {
                principal: crate::rsi::SELF_PRINCIPAL.into(),
                ..Default::default()
            },
            None,
        ),
        &|rec| Ok(vec![role.record(&rec.session_id)?]),
    )?;
    let session = rec.session_id.clone();
    let exec = rec.execution_id.clone();
    core.tools.self_pr.remember_role(&session, role);
    if let Some(slug) = root {
        confine(core, &session, slug);
    }
    let sink = crate::bus::EventSink::new(core.bus.clone(), &session, None);
    let run = core.runner.run(TurnRequest {
        session: rec,
        input: Some(input),
        target,
        sink,
        author: author.into(),
        attachments: vec![],
        arrived: None,
        reply_to: None,
        surface: None,
        answer_at: None,
        prompt: None,
    });
    let r = within(core, &session, exec.as_deref(), limit(core), run).await;
    if root.is_some() {
        release(core, &session);
    }
    Ok((session, r?))
}

impl Fixer for Turns {
    fn fix<'a>(&'a self, core: &'a Arc<Core>, ask: &'a FixAsk) -> FixFut<'a> {
        Box::pin(async move {
            let (session, r) = turn(
                core,
                Role::Fixer,
                format!("self fix: {}", ask.branch),
                "self:fix",
                fix_prompt(ask),
                ask.target.clone(),
                Some(&ask.slug),
            )
            .await?;
            let form = given(&core.store, &session, Owed::Fix);
            let model = review::author(core, &session, form.as_ref(), r.model);
            let (done, why) = answered(form);
            Ok(Fixed {
                done,
                why,
                cost_usd: r.cost_usd.unwrap_or(0.0),
                session: Some(session),
                profile: r.profile,
                model,
            })
        })
    }

    fn approve<'a>(&'a self, core: &'a Arc<Core>, ask: &'a ApproveAsk) -> review::Fut<'a> {
        Box::pin(async move {
            let (session, r) = turn(
                core,
                Role::Approver,
                format!("self fix check: {}", ask.branch),
                "self:fix-check",
                approve_prompt(ask),
                ask.target.clone(),
                None,
            )
            .await?;
            let form = given(&core.store, &session, Owed::Approval);
            let model = review::author(core, &session, form.as_ref(), r.model);
            let (word, form) = said(form, "reject", "the approver gave no verdict");
            Ok(Review {
                accept: word == "accept",
                reasons: form.reasons,
                cost_usd: r.cost_usd.unwrap_or(0.0),
                session: Some(session),
                profile: r.profile,
                model,
                ..Review::default()
            })
        })
    }
}

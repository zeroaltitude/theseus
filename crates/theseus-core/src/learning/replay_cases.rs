//! `theseus judge replay --cases` (theseus-h66v4, row 1): a pack's labelled
//! cases, asked of Jev through the judge's client and graded against the
//! labels (`theseus_judge::route_cases`'s pure half). The cases are written
//! down (route.v10's 58, from the owner's labels and the design), not
//! recorded judgments, so no ledger judgment is read and no incumbent is
//! named: the run is the candidate beside its own labels.
//!
//! - **The candidate** is `candidate_of`'s: an embedded version by name, a pack
//!   file's text, or, when neither is given, the pack the cases file says it
//!   is written for. A wired version replays (the flip makes the pack in use
//!   the one to measure, theseus-8ouns); only a text under a wired name that is
//!   not the dispatched one is refused. A file with no cases is refused.
//! - **The run** is [`replay`](super::replay)'s: each call a `judge.call` row
//!   (`purpose: replay`) scoped `judge.replay:<pack id>`, the run a
//!   `judge.replay` row in the same frame, priced and reserved against
//!   `[judge] replay_limit_usd` (refused with the numbers before any call),
//!   never the judge's day budget. A run cut short by the limit grades the
//!   cases it reached and leaves out every one after, each with the limit's
//!   words.
//! - **Spend and consent**: the cases are written, and a labelled message from
//!   the owner's own history was already sent to Jev when it was judged, so no
//!   consent key is needed, as `--onto`'s is, over recorded history. The run
//!   is the owner's, from a private place (`judge_act`).

use std::sync::Arc;

use anyhow::{bail, Context as _};
use serde_json::json;
use theseus_judge::price::{micros_to_usd, usd_to_micros};
use theseus_judge::route_cases::{self, CaseSet, Check, Graded};
use theseus_judge::{Judgment, Outcome};
use theseus_protocol::judge_runs::{
    JudgeReplayParams, JudgeReplayResult, ReplayBar, ReplayCase, ReplayCases, ReplayCheck,
    ReplayLeftOut,
};

use super::replay::{candidate_of, Caller};
use crate::rpc::Core;

/// What `--cases` refuses, since its run would ignore it: a recorded set (a
/// report, ids, errors, a split) or `--onto`. `candidate` and `pack_text` it
/// honours.
pub(crate) fn ignored_with_cases(p: &JudgeReplayParams) -> Option<String> {
    let (flag, what) = if p.onto {
        ("--onto", "replays the import's labelled sessions")
    } else if p.report.is_some() {
        ("--report", "names a report whose holdout is the set")
    } else if p.split.is_some() {
        ("--split", "is for a report's holdout")
    } else if p.errors {
        (
            "--errors",
            "is for a report's judgments the incumbent got wrong",
        )
    } else if !p.judgments.is_empty() {
        ("--judgments", "names judgments by id")
    } else {
        return None;
    };
    Some(format!(
        "--cases replays the cases file's own labels; {flag} {what} and is not used with it. \
         Nothing was sent."
    ))
}

/// The `model` option a case's turn is already on, which `parent` keeps (`routing::model::decide`
/// stays on the turn's own model): its `current_model` through the one option table. `None` for a
/// case on no model.
pub(crate) fn stays(c: &route_cases::Case) -> Option<&'static str> {
    (crate::routing::model::OPTIONS.iter())
        .find(|(_, model)| *model == c.state.current_model)
        .map(|(option, _)| *option)
}

fn check(c: &Check) -> ReplayCheck {
    ReplayCheck {
        want: c.want.clone(),
        got: c.got.clone(),
        confidence: c.confidence,
        agrees: c.agrees,
        close: c.close,
        raw: c.raw.clone(),
        confirm: c.confirm,
        sub_confirm: c.sub_confirm,
        raw_agrees: c.raw_agrees,
        raw_close: c.raw_close,
    }
}

/// The wire report: each case, the totals, and the bars.
fn report(pack: &theseus_judge::Pack, graded: &[Graded]) -> ReplayCases {
    let asked = route_cases::graded_questions(pack);
    let t = route_cases::totals(graded, &asked);
    ReplayCases {
        pack: pack.name(),
        cases: graded
            .iter()
            .map(|g| ReplayCase {
                id: g.id.clone(),
                must: g.must,
                answered: g.answered,
                model: check(&g.model),
                effort: check(&g.effort),
                work: check(&g.work),
                split: check(&g.split),
            })
            .collect(),
        asked: t.asked.clone(),
        answered: t.answered,
        model_ok: t.model_ok,
        effort_exact: t.effort_exact,
        effort_close: t.effort_close,
        work_ok: t.work_ok,
        split_ok: t.split_ok,
        under_model: t.under_model,
        under_effort: t.under_effort,
        under_work: t.under_work,
        under_split: t.under_split,
        bars: t
            .bars
            .iter()
            .map(|b| ReplayBar {
                question: b.question.clone(),
                ok: b.ok,
                of: b.of,
                need: b.need,
                met: b.met,
            })
            .collect(),
        must_total: t.must_total,
        must_ok: t.must_ok,
        must_under_confirm: t.must_under_confirm,
        raw_model_ok: t.raw_model_ok,
        raw_effort_exact: t.raw_effort_exact,
        raw_effort_close: t.raw_effort_close,
        raw_work_ok: t.raw_work_ok,
        raw_split_ok: t.raw_split_ok,
        // The two pins are the model file's: a work or split file holds none.
        held_elsewhere: match t.asked.iter().any(|q| q == "model" || q == "effort") {
            true => route_cases::PINNED,
            false => 0,
        },
        bar: t.bar,
    }
}

impl Core {
    /// `judge.replay { cases }`: the owner's run, from a private place, on a
    /// learning thread as `judge_replay`'s are.
    pub(super) async fn cases_replay_run(
        self: &Arc<Self>,
        p: JudgeReplayParams,
        who: crate::approval::Answerer,
    ) -> anyhow::Result<JudgeReplayResult> {
        if let Some(why) = ignored_with_cases(&p) {
            bail!("{why}");
        }
        self.judge_act(
            &who,
            crate::rpc::Act::JudgeRun {
                method: theseus_protocol::method::JUDGE_REPLAY,
                what: "replay of a pack over a cases file",
            },
        )?;
        let core = Arc::downgrade(self);
        let rt = tokio::runtime::Handle::current();
        let (who_s, via) = (who.who(), who.via());
        let rx = super::tender::on_low_thread(move || match core.upgrade() {
            Some(c) => c.cases_replay(&rt, &p, &who_s, &via),
            None => Err(anyhow::anyhow!("the daemon stopped before the replay ran")),
        })?;
        rx.await.context("the replay's thread ended")?.1
    }

    /// The run itself: see the module's doc.
    pub(crate) fn cases_replay(
        &self,
        rt: &tokio::runtime::Handle,
        p: &JudgeReplayParams,
        who: &str,
        via: &str,
    ) -> anyhow::Result<JudgeReplayResult> {
        let _rt = rt.enter();
        let text = p.cases.as_deref().context("no cases file was sent")?;
        let mut named = p.clone();
        if named.candidate.is_none() && named.pack_text.is_none() {
            named.candidate = Some(route_cases::declared_pack(text).map_err(anyhow::Error::msg)?);
        }
        let (pack, pack_text) = candidate_of(&named)?;
        // A wired version replays by its cases: the run reads no recorded
        // judgment and names its own pack, so "this build dispatches it" says
        // nothing of the replay. What stays refused is what `replay` refuses of
        // an embedded name, wired or not: a text that is not the embedded one,
        // whose rows would record a name under two texts (and `replay` refuses
        // the name afterwards).
        if let Some(e) = theseus_judge::pack::by_name(&pack.name()) {
            if !theseus_judge::pack::same_text(&e.name(), &e.sha256, &pack.sha256) {
                bail!(
                    "{} is this build's embedded version, under another text (sha256 {}); give \
                     the candidate a version of its own",
                    pack.name(),
                    e.sha256
                );
            }
        }
        let set = CaseSet::parse(text, &pack).map_err(anyhow::Error::msg)?;
        // A run that grades nothing is not a pass: `bar` reads "not judged" for
        // any set but the design's, and a client that reads only the exit
        // code would take an empty file for a clean run.
        if set.cases.is_empty() {
            bail!(
                "the cases file holds no cases: nothing to replay over {}. Nothing was sent.",
                pack.name()
            );
        }
        let id = crate::new_id("rpl");
        let context = json!({"purpose": "replay", "run": id});
        let asks: Vec<_> = set
            .cases
            .iter()
            .map(|c| {
                let mut a = route_cases::ask(&pack, c, &context);
                a.id = Some(theseus_judge::new_id());
                a
            })
            .collect();
        let built = self.runner.judge.jev()?;
        let mut caller = Caller::new(rt, built, usd_to_micros(self.cfg.judge.replay_limit_usd))
            .with_ceiling(&self.runner);
        let estimate = caller.estimate(asks.iter());
        if estimate > caller.limit {
            self.outbox.notify_estimate_refused(
                "replay",
                micros_to_usd(caller.limit),
                micros_to_usd(estimate),
            );
            bail!(
                "the replay of {} over {} cases would reserve {}, past [judge] replay_limit_usd \
                 ({}); nothing was sent",
                pack.name(),
                set.cases.len(),
                crate::narrative::dollars(estimate),
                crate::narrative::dollars(caller.limit)
            );
        }
        let mut judgments: Vec<Judgment> = Vec::new();
        for a in asks {
            match caller.ask(a) {
                Some(j) => judgments.push(j),
                None => break,
            }
        }
        let reached = judgments.len();
        let why = caller.left_reason();
        let left_out: Vec<ReplayLeftOut> = set.cases[reached..]
            .iter()
            .map(|c| ReplayLeftOut {
                judgment: c.id.clone(),
                reason: why.clone(),
            })
            .collect();
        let graded: Vec<Graded> = set
            .cases
            .iter()
            .enumerate()
            .map(|(i, c)| route_cases::grade(&pack, c, judgments.get(i), stays(c)))
            .collect();
        let result = JudgeReplayResult {
            id,
            candidate: pack.name(),
            candidate_sha256: pack.sha256.clone(),
            incumbent: pack.name(),
            change: "asks".into(),
            set: "cases".into(),
            labels: "cases".into(),
            judgments: set.cases.len() as u32,
            called: judgments
                .iter()
                .filter(|j| j.outcome == Outcome::Answered)
                .count() as u32,
            left_out,
            estimate_usd: micros_to_usd(estimate),
            limit_usd: micros_to_usd(caller.limit),
            cost_usd: micros_to_usd(caller.spent),
            cases: Some(report(&pack, &graded)),
            ..JudgeReplayResult::default()
        };
        self.write_onto_replay(&pack.id, &pack_text, &result, &caller.called, who, via)?;
        Ok(result)
    }
}

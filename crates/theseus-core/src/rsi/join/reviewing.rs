//! The review's phases of one branch (theseus-pw1q.9): the independence
//! check, the planted revert, the reviewer, and the verdict's row.
//!
//! Independence is checked twice. Before the turn, on the model the review asks for, so a review that
//! could not be independent is not paid for. After it, on the model that answered (the turn's own
//! result): a turn is moved by routing, or by a refusal's fallback, and the model it asked for is
//! only a request. The verdict records the model that answered. A review that ran on the model that
//! built the branch, or did not say what ran, is `refused`: it never accepts a branch.

use anyhow::Result;
use serde_json::Value;
use theseus_protocol::tasks::{TaskEvidence, TaskState};
use theseus_store::NewRecord;

use super::contribute::sending::Sending;
use super::contribute::Kept;
use super::planted::{self, Outcome};
use super::proof_check;
use super::review::Ask;
use super::unreviewable::{self, HOLD_AFTER};
use super::{blocking, git, remote_of, scratch, Run, Said};
use crate::fact::rsi_join::{SelfNotReviewed, SelfReviewVerdict, TestSaid};
use crate::job_model::How;
use crate::turn::Target;

/// Who would review, and whether that review would be independent. The fixer (`fix`) is resolved
/// by the same rule, on the same profile, and refused the same way.
pub(crate) struct Reviewer {
    pub(crate) target: Option<Target>,
    /// `fable (claude-fable-5-2)`.
    pub(crate) name: String,
    /// The model it asks to run on; empty when none resolved.
    pub(crate) model: String,
    /// The builder's model, which the model that answers must not be.
    pub(crate) builder: Option<String>,
    pub(crate) refusal: Option<String>,
}

/// A verdict's words as `who` is named: the reviewer, and the model it asked for.
fn said_of(
    who: &Reviewer,
    verdict: &'static str,
    planted: &'static str,
    reasons: Vec<String>,
    cost_usd: f64,
) -> Said {
    Said {
        reviewer: who.name.clone(),
        model: who.model.clone(),
        asked: who.model.clone(),
        verdict,
        planted,
        checked: None,
        tests: vec![],
        lines: None,
        reasons,
        cost_usd,
    }
}

/// What `r` said of each of the tests it was `asked` about, by the test's own name.
fn tests_said(asked: &[String], r: &super::review::Review) -> Vec<TestSaid> {
    (asked.iter().enumerate())
        .filter_map(|(n, test)| {
            let name = proof_check::finding(n);
            let a = r.tests.iter().find(|t| t.finding.trim() == name)?;
            Some(TestSaid {
                test: test.clone(),
                right: a.right,
                why: a.why.clone(),
            })
        })
        .collect()
}

/// A pin is held where it names: the turn is the owner's choice, so routing never moves it
/// (`Target::chosen`, as a message sent with `-P` is). Jev's pick is not held.
fn held(mut t: Target, how: How) -> Target {
    if matches!(how, How::Pinned) {
        t.chosen = Some(format!("profile {}", t.profile));
    }
    t
}

/// Why a review that ran on `ran` does not count against a branch built on `builder`; none when it
/// is another model. A model that is not known cannot be shown to differ.
pub(crate) fn not_independent(builder: &str, ran: &str) -> Option<String> {
    if ran.is_empty() {
        return Some(
            "the review did not say which model answered, so it cannot be shown independent of \
             the model that built the branch"
                .into(),
        );
    }
    crate::catalog::same_model(builder, ran).then(|| {
        format!(
            "the review ran on {ran}, the model that built the branch: it does not count, and an \
             independent review is on another model, so set [self] reviewer_profile to one"
        )
    })
}

/// The model the session `builder` last ran on: the model that built a branch.
pub(crate) fn builder_model(core: &crate::rpc::Core, builder: Option<&str>) -> Option<String> {
    builder_target(core, builder).map(|t| t.model)
}

/// The profile and the model the session `builder` last ran on.
pub(crate) fn builder_target(
    core: &crate::rpc::Core,
    builder: Option<&str>,
) -> Option<crate::session::TargetRef> {
    builder
        .and_then(|s| {
            core.store
                .get_session::<crate::session::SessionRecord>(s)
                .ok()
                .flatten()
        })
        .and_then(|r| r.last_target)
}

impl Run<'_> {
    /// [`reviewer_for`] this branch.
    async fn reviewer(&self) -> Reviewer {
        let built =
            (self.b.model.clone()).or_else(|| builder_model(self.core, self.b.session.as_deref()));
        reviewer_for(self.core, built, &self.b.why).await
    }
}

/// The reviewer's target against the builder's model: `[self]
/// reviewer_profile` when it is set (a pin), else Jev's choice for the
/// review, told the builder's model (route.v10, theseus-ej6bj). Review
/// independence holds either way: a reviewer on the builder's model is
/// refused, as it always was, and the rule is not a cap. `builder` is the
/// model that built the branch, `why` the change's own words.
pub(crate) async fn reviewer_for(
    core: &std::sync::Arc<crate::rpc::Core>,
    builder: Option<String>,
    why: &str,
) -> Reviewer {
    let live = core.live_profile().0;
    let site = crate::job_model::Site {
        name: "self reviewer",
        pin: core.cfg.self_improve.reviewer_profile.as_deref(),
        job: theseus_judge::builders::JobKind::SelfReviewer {
            diff_summary: why.to_string(),
            builder_model: builder.clone(),
            // The change is the assistant's own code, written from the
            // owner's sessions: owner material, US options only.
            private: true,
        },
    };
    let target = core
        .runner
        .job_target(&live, site)
        .await
        .map(|(t, how)| held(t, how));
    let profile = match &target {
        Ok(t) => t.profile.clone(),
        Err(e) => e.profile.clone(),
    };
    let refusal = match (&target, &builder) {
        (Err(e), _) => Some(format!("[self] reviewer_profile {e}")),
        (_, None) => Some(
            "the builder's model is not known, so no review can be shown independent of it".into(),
        ),
        (Ok(t), Some(m)) if crate::catalog::same_model(m, &t.model) => Some(format!(
            "the reviewer would run on {m}, the model that built the branch: an independent \
             review is on another model, so set [self] reviewer_profile to one"
        )),
        _ => None,
    };
    let target = target.ok();
    Reviewer {
        name: target
            .as_ref()
            .map_or_else(|| profile.clone(), |t| format!("{profile} ({})", t.model)),
        model: target.as_ref().map(|t| t.model.clone()).unwrap_or_default(),
        builder,
        target,
        refusal,
    }
}

impl Run<'_> {
    /// The review, or by the choice of the model that handed the change in none (`unreviewed`): the verdict written, or
    /// none when a halt stopped it.
    pub(super) async fn review(&mut self) -> Result<Option<String>> {
        // None begins while he holds everything; a pass that runs ends here.
        if self.core.kernel.held_since().is_some() {
            return Ok(None);
        }
        match self.chosen_unread().await? {
            Some(c) => self.unreviewed(c).await,
            None => self.read_by_another().await,
        }
    }

    /// The review by another model.
    async fn read_by_another(&mut self) -> Result<Option<String>> {
        let who = self.reviewer().await;
        let said = |verdict, planted, reasons, cost_usd| {
            said_of(&who, verdict, planted, reasons, cost_usd)
        };
        if let Some(v) = self.ended_early(&who).await? {
            return Ok(Some(v.into()));
        }
        let Some(target) = who.target.clone() else {
            return Ok(None);
        };
        let public = match self.public_or_back().await? {
            Ok(public) => public,
            Err(ended) => return Ok(ended.map(str::to_string)),
        };
        let Some(planted) = self.planted().await else {
            return Ok(None);
        };
        if let Some(why) = planted.reason() {
            self.verdict(said("reject", planted.name(), vec![why], 0.0))?;
            return Ok(Some("reject".into()));
        }
        if !self.phase("review") {
            return Ok(None);
        }
        let remote = remote_of(&self.core.cfg);
        // The reviewer's own place to write, and what it leaves is removed whatever it says:
        // a tree it left under the self trees held the pipeline's slot for good (`scratch`).
        let (p, b) = (self.place.clone(), self.b.branch.clone());
        let own = blocking(move || Ok(scratch::open(&p, &b))).await?;
        let place = self.place.clone();
        let closed = |own: scratch::Scratch| {
            let p = place.clone();
            blocking(move || Ok(scratch::close(&p, &own)))
        };
        let ask = match self.ask(&remote, target, &own.dir).await {
            Ok(a) => Ask {
                proof: planted.ask_text(&a.scratch),
                // Where the change would be public, the reviewer reads the very bytes that would be; and only a
                // review that was given the whole of them counts for a standing yes.
                diff: public.as_ref().map_or(a.diff, |(_, diff)| diff.clone()),
                public: public.map(|(s, diff)| {
                    let whole = diff.chars().count() <= super::review::DIFF_CHARS;
                    self.public = whole.then_some(s.commit);
                    (s.title, s.text)
                }),
                ..a
            },
            Err(e) => {
                let _ = closed(own).await;
                return Err(e);
            }
        };
        let core = self.core.clone();
        let reviewed = self.seams.reviewer.review(&core, &ask).await;
        let left = closed(own).await.unwrap_or_default();
        if !left.is_empty() {
            tracing::warn!(
                branch = %self.b.branch,
                trees = ?left,
                "self-review: the reviewer left a tree under the self trees; it was removed, so it holds no slot"
            );
        }
        let r = match reviewed {
            Ok(r) => r,
            Err(e) => {
                let why = format!("the reviewer did not answer: {e:#}");
                self.stopped_review(&why, unreviewable::Cause::of(&e));
                return Ok(None);
            }
        };
        // What the turn says answered, not what it was asked for.
        let ran = Said {
            reviewer: match r.profile.as_str() {
                "" => r.model.clone(),
                p => format!("{p} ({})", r.model),
            },
            model: r.model.clone(),
            ..said("", planted.name(), vec![], r.cost_usd)
        };
        self.ran_elsewhere(&who.model, &r.model);
        let builder = who.builder.as_deref().unwrap_or_default();
        if let Some(why) = not_independent(builder, &r.model) {
            self.verdict(Said {
                verdict: "refused",
                reasons: vec![why],
                ..ran
            })?;
            return Ok(Some("refused".into()));
        }
        let (v, reasons, checked) = self.judged(&planted, &ask.tests, &r);
        self.verdict(Said {
            verdict: v,
            reasons,
            checked,
            tests: tests_said(&ask.tests, &r),
            lines: r
                .lines
                .clone()
                .and_then(|l| l.kept(&ask, &self.core.tools.scrubber)),
            ..ran
        })?;
        Ok(Some(v.into()))
    }

    /// The log's word of a review that ran on another model than it asked for.
    fn ran_elsewhere(&self, asked: &str, ran: &str) {
        if !ran.is_empty() && ran != asked {
            tracing::warn!(branch = %self.b.branch, %asked, %ran,
                "self-review: the review ran on another model than it asked for");
        }
    }

    /// What it would be in public, made and checked before anything is spent on its review. An error ends the review: with
    /// a rejection when it holds what must not be public, whose builder is told what kind of thing and where.
    pub(super) async fn public_or_back(
        &mut self,
    ) -> Result<std::result::Result<Option<(Sending, String)>, Option<&'static str>>> {
        self.public = None;
        Ok(match self.public_text().await? {
            Ok(public) => Ok(public),
            Err(kept) => {
                let mut c = self.change()?;
                self.kept_back(&mut c, &kept)?;
                Err(match kept {
                    Kept::Holds(_) | Kept::Private(_) | Kept::Unsure(_) => Some("reject"),
                    // No verdict: the pass goes on with the rest, and comes back to it.
                    Kept::Waits(_) => Some("waits"),
                    Kept::Unread(_) => None,
                })
            }
        })
    }

    /// A review that ends before its planted revert runs, its verdict written: no independent
    /// reviewer could run (`refused`), or, with a reviewer, a head that holds a fixer's commit no
    /// other model approved or was not built by a builder (`not_a_builders`, issue 36, round 2),
    /// which every head that reaches a review is checked for, whatever path led to it.
    async fn ended_early(&mut self, who: &Reviewer) -> Result<Option<&'static str>> {
        if let Some(why) = who.refusal.clone() {
            self.verdict(said_of(who, "refused", "not-run", vec![why], 0.0))?;
            return Ok(Some("refused"));
        }
        if who.target.is_none() {
            return Ok(None);
        }
        if let Some(why) = self.not_a_builders().await {
            self.verdict(said_of(who, "reject", "not-run", vec![why], 0.0))?;
            return Ok(Some("reject"));
        }
        Ok(None)
    }

    /// The verdict a review comes to: an accept that leaves out what it owes is a reject that says so
    /// (`proof_check::falls_short`: how a build-broke proof was checked, and an answer for each of the `tests` the
    /// change removes or changes), and a reviewer's own no may be the fix it may ask for (`word`, issue 36).
    fn judged(
        &self,
        planted: &Outcome,
        tests: &[String],
        r: &super::review::Review,
    ) -> (&'static str, Vec<String>, Option<&'static str>) {
        let checked = proof_check::how(planted, r, planted::REVIEWER_CAN_RUN_THE_EXPERIMENT);
        if r.accept {
            return match proof_check::falls_short(planted, tests, r) {
                None => ("accept", r.reasons.clone(), checked),
                Some(why) => {
                    let reasons = [why].into_iter().chain(r.reasons.iter().cloned());
                    ("reject", reasons.collect(), checked)
                }
            };
        }
        let (v, reasons) = self.word(r);
        (v, reasons, checked)
    }

    /// The verdict's word (issue 36): a `fix` is one only while `[self_fix]` is on and this head
    /// was not fixed at review already; a second `fix` is a reject, and says so.
    fn word(&self, r: &super::review::Review) -> (&'static str, Vec<String>) {
        match (r.accept, r.fix) {
            (true, _) => ("accept", r.reasons.clone()),
            (false, true) if self.b.fixed.is_some() => {
                let mut why = vec![
                    "it asked for a second fix at review, which is a reject: a branch is fixed at \
                     review once"
                        .to_string(),
                ];
                why.extend(r.reasons.iter().cloned());
                ("reject", why)
            }
            (false, true) if self.core.cfg.self_fix.on() => ("fix", r.reasons.clone()),
            _ => ("reject", r.reasons.clone()),
        }
    }

    /// A review whose turn failed. A failure that will not clear by itself, the same one for the
    /// [`HOLD_AFTER`]th time in a row, holds the change for the owner with one card; any other is
    /// a stop the next pass tries again, after a wait that grows while the reason is transient
    /// (`unreviewable`).
    fn stopped_review(&mut self, why: &str, cause: Option<unreviewable::Cause>) {
        let Some(cause) = cause else {
            return self.stop("review", why, Value::Null);
        };
        let repeats = unreviewable::run_with(&self.earlier, "review", &cause);
        let numbers = cause.numbers(repeats);
        if cause.transient || repeats < HOLD_AFTER {
            return self.stop("review", why, numbers);
        }
        self.card(unreviewable::card(
            &self.b.branch,
            &self.b.item,
            &cause.class,
            repeats,
            why,
        ));
        self.hold(
            "review",
            &format!(
                "the review failed the same way {repeats} times ({}), so it waits on the owner's card",
                cause.class
            ),
            numbers,
        );
    }

    /// Why this head may not be reviewed: a fixer's commit in it that no other model approved
    /// (`fix::unapproved`), or a build by a session the loop opened for another job than a build
    /// (`rsi::roles`). None when it may.
    pub(super) async fn not_a_builders(&self) -> Option<String> {
        if let Some(s) = self.b.session.as_deref() {
            match self.core.tools.self_pr.role_in(&self.core.store, s) {
                Ok(Some(role)) if role != crate::rsi::roles::Role::Builder => {
                    return Some(format!(
                        "it was built by a session the self loop opened as {}, not by a builder",
                        role.words()
                    ));
                }
                Ok(_) => {}
                Err(e) => {
                    return Some(format!(
                        "the job of the session that built it cannot be read ({e:#})"
                    ))
                }
            }
        }
        let (s, p, r, h) = (
            self.core.store.clone(),
            self.place.clone(),
            remote_of(&self.core.cfg),
            self.b.head.clone(),
        );
        let found = blocking(move || {
            let main = git::main_of(&p, &r)?;
            super::fix::unapproved(&s, &p, &p.repo, &format!("{main}..{h}"))
        })
        .await;
        match found {
            Ok(w) => w,
            Err(e) => Some(format!(
                "whether the branch holds an unapproved fix could not be read: {e:#}"
            )),
        }
    }

    /// The planted revert on the remote's main; none when it stopped.
    pub(super) async fn planted(&mut self) -> Option<Outcome> {
        if !self.phase("planted") {
            return None;
        }
        let (p, t, b, h, r) = (
            self.place.clone(),
            self.seams.tests.clone(),
            self.b.branch.clone(),
            self.b.head.clone(),
            remote_of(&self.core.cfg),
        );
        let planted = blocking(move || {
            git::fetch(&p, &r)?;
            let base = git::main_of(&p, &r)?;
            planted::run(&p, &*t, &b, &base, &h)
        })
        .await;
        match planted {
            Ok(o) => Some(o),
            Err(e) => {
                let why = format!("the planted revert could not run: {e:#}");
                self.stopped_planted(&why, planted::Undecided::of(&e));
                None
            }
        }
    }

    /// What the reviewer is given: the diff, the report, the evidence.
    async fn ask(&self, remote: &str, target: Target, scratch: &std::path::Path) -> Result<Ask> {
        let (p, r, h) = (self.place.clone(), remote.to_string(), self.b.head.clone());
        let (diff, tests) = blocking(move || {
            let main = git::main_of(&p, &r)?;
            let tests = crate::rsi::review_choice::tests_named(&p, &r, &h)?;
            Ok((git::diff(&p, &main, &h, 3)?, tests))
        })
        .await?;
        let report = self
            .b
            .report
            .as_deref()
            .and_then(|r| std::fs::read_to_string(r).ok())
            .unwrap_or_else(|| "(no frozen report)".into());
        let evidence = crate::task_graph::get(&self.core.store, &self.b.item)
            .ok()
            .flatten()
            .map(|t| {
                let mut e = format!("{}\n\n{}\n", t.title, t.objective);
                for ev in &t.evidence {
                    let note = ev.note.as_deref().map(|n| format!(": {n}"));
                    e.push_str(&format!("- {}{}\n", ev.identity, note.unwrap_or_default()));
                }
                e
            })
            .unwrap_or_else(|| format!("(item {} is not on the backlog)", self.b.item));
        Ok(Ask {
            branch: self.b.branch.clone(),
            head: self.b.head.clone(),
            item: self.b.item.clone(),
            diff,
            report,
            evidence,
            proof: String::new(),
            tests,
            lines: self.b.lines.clone(),
            target,
            built_ms: self.b.at_ms,
            scratch: scratch.display().to_string(),
            repo: self.place.repo.display().to_string(),
            offer_fix: (self.core.cfg.self_fix.on() && self.b.fixed.is_none())
                .then_some((self.core.cfg.self_fix.lines, self.core.cfg.self_fix.files)),
            fixed: self.b.fixed.clone(),
            public: None,
        })
    }

    /// The item back on the backlog, `proposed` again with `note` among its
    /// evidence under `identity`: its record, for the caller's frame; none
    /// when the item is not on the backlog.
    pub(super) fn reopened(&self, identity: String, note: String) -> Result<Option<NewRecord>> {
        let Some(mut t) = crate::task_graph::get(&self.core.store, &self.b.item)?
            // One he dropped or set aside meanwhile stays so.
            .filter(|t| !super::contribute::talk::stopped(t))
        else {
            return Ok(None);
        };
        let now = theseus_protocol::now_unix_ms();
        // One the owner asked for stays with the session that has it (`owner_work`), and the loop builds nothing of it.
        if !crate::rsi::owner_work::taken(&t) {
            t.state = TaskState::Proposed;
            t.session = None;
        }
        t.version += 1;
        t.updated_at_ms = now;
        t.evidence.push(TaskEvidence {
            node: None,
            identity,
            note: Some(note),
            by: "self-join".into(),
            at_ms: now,
        });
        Ok(Some(crate::task_graph::record(&t)?))
    }

    /// Whether the change is one the owner asked for, built outside the loop.
    pub(super) fn owners(&self) -> bool {
        crate::task_graph::get(&self.core.store, &self.b.item)
            .ok()
            .flatten()
            .is_some_and(|t| crate::rsi::owner_work::taken(&t))
    }

    /// The verdict's row; a reject puts the item back on the backlog in its
    /// frame.
    pub(super) fn verdict(&mut self, v: Said) -> Result<()> {
        let reasons = v.reasons.clone();
        // The checks of what may be public are no review of the code (`contribute/ours.rs`).
        let back = match v.model.is_empty() && v.reviewer.ends_with(super::contribute::ours::PUBLIC)
        {
            true => "was sent back before its review, by what may be public",
            false if self.unread => "was sent back by the checks every change gets",
            false => "was sent back by its review",
        };
        if v.verdict == "fix" {
            self.asked.clone_from(&reasons);
        }
        let fact = SelfReviewVerdict {
            item: self.b.item.clone(),
            branch: self.b.branch.clone(),
            head: self.b.head.clone(),
            reviewer: v.reviewer.clone(),
            model: v.model,
            asked: v.asked,
            verdict: v.verdict.into(),
            planted_revert: v.planted.into(),
            proof_check: v.checked.map(Into::into),
            tests: v.tests,
            lines: v.lines.zip(self.b.lines.clone()),
            reasons: v.reasons,
            cost_usd: v.cost_usd,
            public: self.public.clone(),
        };
        let rec = self.core.rec(None);
        let _one = self
            .core
            .rsi
            .backlog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let choice = (self.b.choice.clone()).filter(|_| v.verdict == super::unreviewed::WORD);
        let unread = choice.as_ref().map(|choice| SelfNotReviewed {
            verdict: &fact,
            choice,
        });
        let mut frame = vec![match &unread {
            Some(f) => rec.row(f)?,
            None => rec.row(&fact)?,
        }];
        if v.verdict == "reject" {
            let identity = format!(
                "review:{}@{}",
                self.b.branch,
                &self.b.head[..self.b.head.len().min(12)]
            );
            let joined = reasons.join("; ");
            let (note, _) = crate::scrub::safe::head(&joined, 1_000);
            frame.extend(self.reopened(identity, format!("rejected by {}: {note}", v.reviewer))?);
        }
        self.core.store.append(&frame)?;
        match &unread {
            Some(f) => rec.announce(f),
            None => rec.announce(&fact),
        }
        drop(_one);
        if fact.verdict == "reject" && self.owners() {
            self.card(crate::rsi::owner_work::back_card(
                &self.b.branch,
                &self.b.item,
                back,
                &reasons.join("; "),
            ));
        }
        self.pass
            .reviewed
            .push((self.b.branch.clone(), v.verdict.into()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::not_independent;

    #[test]
    fn a_review_is_independent_only_of_another_model() {
        let builder = "claude-sonnet-5-5";
        assert_eq!(not_independent(builder, "claude-opus-5-5"), None);
        assert_eq!(not_independent(builder, "claude-sonnet-5-50"), None);
        assert!(not_independent(builder, builder).is_some());
        assert!(not_independent(builder, "claude-sonnet-5-5-20261101").is_some());
        assert!(
            not_independent(builder, "").is_some(),
            "unknown is not independent"
        );
    }
}

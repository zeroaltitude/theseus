//! One session's pass (theseus-wy7y): the extraction, the exclusions, and
//! Jev's judgment of each kept candidate, shared by the live point and the
//! backfill. The extraction's row (and the caller's mark, when it has one)
//! is one frame, written between turns; the judgments are the sink's rows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use theseus_judge::builders::{PeopleInput, PersonCandidate};
use theseus_judge::price::Micros;
use theseus_judge::{Ask, DecisionPoint, Input, JevError, Judge, Judgment, Outcome, Urgency};
use theseus_ontology::{handles_of, Ontology};
use theseus_store::{kinds, NewRecord};

use super::{extract, fold, nearest, Line, PACK, SCOPE};
use crate::config::PackMode;
use crate::judge::{spend, Built, JudgeService, ScrubWith};
use crate::ledger::LedgerRow;
use crate::provider::Provider;
use crate::rpc::Core;

/// The pause before a failed judgment is asked again, in seconds: at least
/// this, or Jev's `retry-after` when longer, and never more than the cap.
const RETRY_PAUSE_SECS: u64 = 2;
const RETRY_CAP_SECS: u64 = 10;

const RUN_TOO_SMALL: &str = "the people run cap cannot hold this extraction";
pub(super) const RUN_CAP: &str = "the people run cap stopped candidate judging";

pub(crate) type Extractor = (crate::turn::Target, Arc<dyn Provider>);

/// One session to pass over.
pub struct Session<'a> {
    pub sid: &'a str,
    pub title: &'a str,
    pub lines: Vec<Line>,
    /// `live`, or `backfill:<tag>`.
    pub purpose: &'a str,
    /// A record the pass's frame carries (the caller's mark).
    pub mark: Option<NewRecord>,
    /// The names this session must not be asked about again: proposed
    /// before (and so answered, or waiting), or held by it.
    pub known: HashSet<String>,
}

/// What one pass did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pass {
    pub candidates: u64,
    pub excluded: u64,
    pub judged: u64,
    /// The extractor's cost and Jev's.
    pub spent: Micros,
    pub failed: bool,
    /// Judging stopped at the run cap: keep this cursor open.
    pub incomplete: bool,
    /// The names it asked Jev about, folded.
    pub asked: Vec<String>,
}

/// A pass that did not end: why, and what it had paid by then.
#[derive(Debug, Clone, PartialEq)]
pub struct Unpassed {
    pub why: String,
    pub spent: Micros,
}

impl Unpassed {
    fn paid(why: String, spent: Micros) -> Self {
        Self { why, spent }
    }
}

impl std::fmt::Display for Unpassed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// Nothing was paid yet.
impl From<String> for Unpassed {
    fn from(why: String) -> Self {
        Self { why, spent: 0 }
    }
}

/// What the extractor's answer held: the model that served it, its usage,
/// the candidates it found (each with its node ids), and why the pass failed,
/// if it did.
struct Heard {
    model: String,
    usage: Option<theseus_protocol::Usage>,
    found: Vec<(PersonCandidate, Vec<String>)>,
    failed: Option<String>,
}

/// Read the extractor's answer to the request made of `asked`: a cut answer,
/// one without a `propose_people` call, and a request that failed are each a
/// failed pass with nothing found.
fn heard(
    answered: &anyhow::Result<crate::provider::ModelResponse>,
    asked: &str,
    lines: &[Line],
) -> Heard {
    let (model, usage, found, failed) = match answered {
        // A cut answer's tool input is empty or partial: never a whole one.
        Ok(r) if crate::provider::hit_cap(r.stop_reason.as_deref()) => (
            r.model.clone(),
            Some(r.usage.clone()),
            Vec::new(),
            Some(crate::provider::cap_phrase(extract::MAX_TOKENS)),
        ),
        Ok(r) => match extract::parse(&r.content, lines) {
            Some(found) => (r.model.clone(), Some(r.usage.clone()), found, None),
            None => (
                r.model.clone(),
                Some(r.usage.clone()),
                Vec::new(),
                Some("the answer held no propose_people call".to_string()),
            ),
        },
        Err(e) => (asked.to_string(), None, Vec::new(), Some(format!("{e:#}"))),
    };
    Heard {
        model,
        usage,
        found,
        failed,
    }
}

impl Core {
    /// The extractor for a pass over `lines` lines: `[people] extract_profile`
    /// when it is set (a pin), else Jev's choice for the job (route.v10,
    /// theseus-ej6bj).
    pub(crate) async fn people_extractor(
        &self,
        lines: u32,
    ) -> Result<(crate::turn::Target, Arc<dyn Provider>), String> {
        let (live, _) = self.live_profile();
        let site = crate::job_model::Site {
            name: "people",
            pin: self.runner.cfg.people.extract_profile.as_deref(),
            job: theseus_judge::builders::JobKind::People { lines },
        };
        let (target, _) = self
            .runner
            .job_target(&live, site)
            .await
            .map_err(|e| format!("[people] extract_profile {e}"))?;
        self.people_provider(target)
    }

    /// The model a plan prices its passes on before any is asked: the pin, or
    /// the live profile (where a pass Jev gave no pick runs). Each pass asks
    /// for its own model, and is priced and held on that.
    pub(crate) fn people_priced_on(
        &self,
    ) -> Result<(crate::turn::Target, Arc<dyn Provider>), String> {
        let profile = self.runner.cfg.people.extract_profile.as_deref();
        let (live, _) = self.live_profile();
        let target = self
            .runner
            .resolve_target(&live, profile, None, None)
            .map_err(|e| format!("[people] extract_profile {profile:?} does not resolve: {e:#}"))?;
        self.people_provider(target)
    }

    fn people_provider(
        &self,
        target: crate::turn::Target,
    ) -> Result<(crate::turn::Target, Arc<dyn Provider>), String> {
        let provider = self
            .runner
            .providers
            .get(&target.provider)
            .cloned()
            .ok_or_else(|| format!("no provider {:?} for {}", target.provider, target.profile))?;
        Ok((target, provider))
    }

    /// The extraction's request for `lines`, scrubbed.
    pub(crate) fn people_request(
        &self,
        model: &str,
        title: &str,
        lines: &[Line],
    ) -> crate::provider::ProviderRequest {
        let scrubber = self.runner.judge.scrubber.clone();
        let how = self.runner.catalog.forcing(model);
        extract::request(model, how, title, lines, &|t| scrubber.scrub(t).0)
    }

    /// The names each session was asked about before (`people.v1`'s
    /// judgments in its scope), folded, by session: one scan.
    pub(crate) fn people_known(&self) -> anyhow::Result<HashMap<String, HashSet<String>>> {
        let mut out: HashMap<String, HashSet<String>> = HashMap::new();
        for r in self.store.scope_after(SCOPE, 0)? {
            let Ok(row) = r.decode::<LedgerRow>() else {
                continue;
            };
            if row.kind != "judge.call" {
                continue;
            }
            let (Some(sid), Some(name)) = (
                row.session_id.clone(),
                row.data["context"]["candidate"]["name"].as_str(),
            ) else {
                continue;
            };
            out.entry(sid).or_default().insert(fold(name));
        }
        Ok(out)
    }

    /// The people a session holds now, as names: each one's name and its
    /// `name:` handles, folded.
    pub(crate) fn people_held_by(o: &Ontology, sid: &str) -> HashSet<String> {
        o.memberships(sid)
            .iter()
            .filter(|m| m.kind() == theseus_ontology::person::KIND)
            .filter_map(|m| o.category(&m.category))
            .flat_map(|c| {
                let mut v = vec![fold(&c.name)];
                v.extend(
                    handles_of(c)
                        .iter()
                        .filter_map(|h| h.strip_prefix("name:"))
                        .map(fold),
                );
                v
            })
            .collect()
    }

    /// One session's pass. `Err` says why nothing was asked (no extractor,
    /// no price, the day's ceiling); a failed call is a pass that failed,
    /// its row written.
    pub(crate) async fn propose_people(&self, s: Session<'_>) -> Result<Pass, Unpassed> {
        let extractor = self.people_extractor(s.lines.len() as u32).await?;
        self.propose_people_on(s, extractor, None).await
    }

    /// Whether anyone would judge the names a pass over `sid` finds: off there (a canary's control arm, say), no model
    /// is asked for, or paid.
    pub(super) fn people_judged_in(&self, sid: &str) -> bool {
        let j = &self.runner.judge;
        theseus_store::blocking(|| j.read_ladder());
        j.mode_for(&j.placed(PACK, sid), sid).on()
    }

    /// Execute exactly the extractor the run admitted, under its remaining cap.
    pub(crate) async fn propose_people_on(
        &self,
        s: Session<'_>,
        (target, provider): Extractor,
        cap: Option<Micros>,
    ) -> Result<Pass, Unpassed> {
        let request = self.people_request(&target.model, s.title, &s.lines);
        let need = self
            .audit_reserve(&request)
            .ok_or_else(|| format!("no price for {}", target.model))?;
        if cap.is_some_and(|cap| need > cap) {
            return Err(Unpassed::paid(RUN_TOO_SMALL.into(), 0));
        }
        let id = crate::new_id("ppl");
        let charge = self.runner.day_charge(&id, need, "people")?;
        let started_ms = theseus_protocol::now_unix_ms();
        let mut quiet = |_: crate::provider::Delta<'_>| {};
        let answered = provider.stream_message(&request, &mut quiet).await;
        let cost = answered.as_ref().map_or(need, |r| {
            self.runner.priced(r, &target.model, need, started_ms)
        });
        self.runner.day_settle(charge, cost);
        let mut pass = Pass {
            spent: cost,
            ..Pass::default()
        };
        let Heard {
            model,
            usage,
            found,
            failed,
        } = heard(&answered, &target.model, &s.lines);
        pass.failed = failed.is_some();
        pass.candidates = found.len() as u64;
        let o =
            match self.runner.ontology.held() {
                Some(o) => o,
                None => self.runner.ontology.snapshot(&self.store).map_err(|e| {
                    Unpassed::paid(format!("the ontology was not read: {e:#}"), cost)
                })?,
            };
        let not = self.not_people(&s.lines, &o);
        let mut known = s.known.clone();
        known.extend(Self::people_held_by(&o, s.sid));
        let (mut kept, mut excluded) = (Vec::new(), Vec::new());
        for (c, nodes) in found.iter().cloned() {
            let folded = fold(&c.name);
            if not.excludes(&c) || known.contains(&folded) {
                excluded.push(c.name.clone());
            } else {
                known.insert(folded.clone());
                pass.asked.push(folded);
                kept.push((c, nodes));
            }
        }
        pass.excluded = excluded.len() as u64;
        let (judgments, jev, incomplete) = self
            .runner
            .judge
            .judge_people(
                s.sid,
                s.title,
                s.purpose,
                (&id, cap.map(|cap| cap.saturating_sub(cost))),
                kept,
                &o,
            )
            .await;
        pass.incomplete = incomplete;
        pass.failed |= incomplete;
        let failed = failed.or_else(|| incomplete.then(|| RUN_CAP.to_string()));
        pass.judged = judgments.len() as u64;
        pass.spent += jev;
        let names: Vec<String> = found.iter().map(|(c, _)| c.name.clone()).collect();
        let f = crate::fact::people::PeopleExtracted {
            id: &id,
            purpose: s.purpose,
            profile: &target.profile,
            model: &model,
            cost_usd: theseus_kernel::micros_to_usd(cost),
            input_tokens: usage.as_ref().map_or(0, |u| u.input_tokens),
            output_tokens: usage.as_ref().map_or(0, |u| u.output_tokens),
            candidates: &names,
            excluded: &excluded,
            judgments: &judgments,
            failed: failed.as_deref(),
        };
        let mut records = Vec::new();
        let spent = pass.spent;
        let paid = |why| Unpassed::paid(why, spent);
        let mut row = crate::fact::row(&f, Some(s.sid), None).map_err(|e| paid(e.to_string()))?;
        row.key = Some(id.clone());
        records.push(row.scoped(SCOPE));
        if !incomplete {
            records.extend(s.mark);
        }
        let records = (self.runner.day_frame(&id, records)).map_err(|e| paid(e.to_string()))?;
        self.people_write(&records)
            .await
            .map_err(|e| paid(format!("the extraction's row was not written: {e:#}")))?;
        self.rec(Some(s.sid)).announce(&f);
        Ok(pass)
    }

    /// One frame, written between turns (the memory pass's writer
    /// handshake), as consolidation's are.
    pub(crate) async fn people_write(&self, records: &[NewRecord]) -> anyhow::Result<()> {
        let w = self.runner.pass.writing().await;
        let written = theseus_store::blocking(|| self.store.append(records));
        drop(w);
        written?;
        Ok(())
    }
}

impl JudgeService {
    /// `people.v1` on each kept candidate, one judgment each, in one
    /// decision point: their ids and Jev's cost. None asked when the pack is
    /// off, the client cannot be built, or the day's budget is spent.
    pub(crate) async fn judge_people(
        &self,
        sid: &str,
        title: &str,
        purpose: &str,
        (extraction, cap): (&str, Option<Micros>),
        kept: Vec<(PersonCandidate, Vec<String>)>,
        o: &Ontology,
    ) -> (Vec<String>, Micros, bool) {
        // The version standing in people's place (issue 118).
        let name = self.placed(PACK, sid);
        if kept.is_empty() || self.mode_for(&name, sid).mode == PackMode::Off {
            return (Vec::new(), 0, false);
        }
        let Some(pack) = self.pack(&name) else {
            return (Vec::new(), 0, false);
        };
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        let built = match self.built() {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge: the Jev client was not built; people not judged");
                return (Vec::new(), 0, false);
            }
        };
        let scrub = ScrubWith(self.scrubber.clone());
        let mut asks = Vec::new();
        for (candidate, nodes) in kept {
            let input = PeopleInput {
                session_title: title.to_string(),
                held: nearest(o, &candidate),
                candidate: candidate.clone(),
            };
            let input = Input::People(input);
            let Ok(state) = theseus_judge::prepare(&pack, &input, &scrub) else {
                continue;
            };
            let blob = match theseus_store::blocking(|| {
                self.store.blobs().put(state.state.json.as_bytes())
            }) {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!(error = %e, "judge: the state's blob was not written; not judged");
                    continue;
                }
            };
            let context = json!({
                "session": sid, "purpose": purpose, "extraction": extraction,
                "baseline": "no_membership", "decision": "no_membership", "blob": blob,
                "on_path_ms": 0, "candidate": candidate, "evidence_nodes": nodes,
            });
            let mode = self.ask_mode(&pack.name(), &context);
            let mut ask = Ask::new(pack.clone(), &state, mode, context);
            ask.id = Some(format!("jdg_{}", uuid::Uuid::now_v7().simple()));
            asks.push(ask);
        }
        self.judge_asks(&built, &today, asks, cap).await
    }

    /// The asks, judged in one decision point; a judgment that failed for a
    /// transient reason (a timeout, the network, a 429 or a 5xx) is asked
    /// once more, after a pause. The backfill passes a session once and the
    /// failed judgment still counts as asked (`people_known`), so with no
    /// second ask the name was never judged. The retry is a judgment of its
    /// own (a new id, `retry_of` naming the failed one) and the failed row
    /// stays in the ledger; the ids returned are those that stand. The second
    /// round reserves its own cost, as the first did, and is not asked when
    /// the reservation is refused.
    async fn judge_asks(
        &self,
        built: &Built,
        today: &str,
        asks: Vec<Ask>,
        cap: Option<Micros>,
    ) -> (Vec<String>, Micros, bool) {
        let need = built.judge.inner().reserve_micros(&asks);
        if cap.is_some_and(|cap| need > cap) {
            return (Vec::new(), 0, true);
        }
        if asks.is_empty() || !self.reserve(today, need) {
            return (Vec::new(), 0, false);
        }
        let judgments = built
            .judge
            .judge(DecisionPoint {
                asks: asks.clone(),
                urgency: Urgency::Background,
            })
            .await;
        let (mut ids, mut spent_all) = self.settle_round(today, need, &judgments);
        // (index in `asks`, retry-after, the failure's class)
        let failed: Vec<(usize, u64, String)> = judgments
            .iter()
            .enumerate()
            .filter_map(|(i, j)| match &j.outcome {
                Outcome::Failed {
                    error,
                    class,
                    transient: true,
                    ..
                } => Some((i, retry_after(error), class.clone())),
                _ => None,
            })
            .collect();
        if failed.is_empty() {
            return (ids, spent_all, false);
        }
        let pause = failed.iter().map(|f| f.1).max().unwrap_or(0);
        let pause = Duration::from_secs(pause.clamp(RETRY_PAUSE_SECS, RETRY_CAP_SECS));
        let again: Vec<Ask> = failed
            .iter()
            .map(|(i, _, class)| {
                let mut ask = asks[*i].clone();
                ask.context["retry_of"] = json!(judgments[*i].id);
                ask.context["retry_after_failure"] = json!(class);
                ask.id = Some(format!("jdg_{}", uuid::Uuid::now_v7().simple()));
                ask
            })
            .collect();
        let need = built.judge.inner().reserve_micros(&again);
        tokio::time::sleep(pause).await;
        // The retry is a judgment of the day it is made on.
        let today = &spend::local_day(theseus_protocol::now_unix_ms());
        if cap.is_some_and(|cap| spent_all.saturating_add(need) > cap) {
            return (ids, spent_all, true);
        }
        if !self.reserve(today, need) {
            return (ids, spent_all, false);
        }
        let retried = built
            .judge
            .judge(DecisionPoint {
                asks: again,
                urgency: Urgency::Background,
            })
            .await;
        let (_, spent) = self.settle_round(today, need, &retried);
        spent_all += spent;
        // `Judge::judge` gives one judgment per ask, in the asks' order
        // (theseus-judge's `judge.rs`): `again` was built from `failed`, so the
        // zip pairs each retry with the ask it repeats. A change there would
        // silently mis-attribute these ids as well as the costs.
        debug_assert_eq!(retried.len(), failed.len());
        for ((i, _, _), j) in failed.iter().zip(&retried) {
            ids[*i] = j.id.clone();
        }
        (ids, spent_all, false)
    }

    /// One round's judgments settled against its reservation: their ids and
    /// what they cost.
    pub(in crate::judge) fn settle_round(
        &self,
        today: &str,
        need: Micros,
        judgments: &[Judgment],
    ) -> (Vec<String>, Micros) {
        let mut spent_all = 0;
        let mut ids = Vec::new();
        let share = need / judgments.len().max(1) as u64;
        for (i, j) in judgments.iter().enumerate() {
            let share = share + u64::from(i == 0) * (need % judgments.len() as u64);
            let (called, failed, unknown) = match &j.outcome {
                Outcome::Answered => (true, false, false),
                Outcome::Failed { usage_unknown, .. } => (true, true, *usage_unknown),
                Outcome::Skipped { .. } => (false, false, false),
            };
            let spent = j.cost_micros.unwrap_or(if unknown { share } else { 0 });
            self.budget.settle(today, share, spent, called, failed);
            spent_all += spent;
            ids.push(j.id.clone());
        }
        (ids, spent_all)
    }
}

/// How long Jev asked to wait, in seconds, when it said (a 429's `retry-after`).
fn retry_after(e: &JevError) -> u64 {
    match e {
        JevError::RateLimited {
            retry_after_secs: Some(s),
            ..
        } => *s,
        _ => 0,
    }
}

/// A record of `kind` META, keyed.
pub(crate) fn meta<T: serde::Serialize>(key: &str, value: &T) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(key), value)
}

#[cfg(test)]
mod reservation_tests {
    #[tokio::test]
    async fn a_batch_releases_its_whole_reservation() {
        use crate::judge::spend::{self, BLOCK_MICROS};
        let _clock = crate::test_support::pin_mid_period();
        let r = crate::tests_judge::rig_with(vec![], None, |_| {});
        let svc = &r.core.runner.judge;
        let today = spend::local_day(theseus_protocol::now_unix_ms());
        assert!(svc.reserve(&today, 5));
        let mut judgments: Vec<_> = (0..3).map(crate::tests_sink_backlog::settled).collect();
        for j in &mut judgments {
            j.cost_micros = Some(0);
        }
        svc.settle_round(&today, 5, &judgments);
        assert!(
            !svc.budget.needs_frame(&today, BLOCK_MICROS),
            "no fractional reservation remains in flight"
        );
    }
}

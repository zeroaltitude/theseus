//! `turn.replay` (own-benchmark): a past turn's first request, rebuilt
//! byte for byte (`rebuild.rs`), sent to the named profile with no tool run,
//! the reply and its price returned beside the original's. Nothing judges the
//! two. It writes a `turn.replayed` row and nothing else: no node, no
//! session, no execution. The owner's run (`judge_act(Act::JudgeRun)`):
//! it spends money and sends a session's text to a profile.
//!
//! `scope: "whole_turn"` runs the turn's tools too, on a scratch copy of its
//! directory (`whole/`); the first request and its price are the same.
//!
//! Anything goes (2026-11-22): any turn, whatever place it was said in, is
//! replayed on any provider's model, with no rule for what crosses. The act
//! gate is the caller's (`judge_act`), and the spend checks are as they were.

use std::sync::Arc;
use std::time::Instant;

use anyhow::{bail, Context};
use serde_json::Value;
use theseus_protocol::own_bench::{TurnReplayParams, TurnReplayResult};

use super::rebuild::{Original, Said};
use super::{parse_effort, BY_OWNER, REPLAY_MAX_TOKENS};
use crate::fact::own_bench::TurnReplayed;
use crate::rpc::Core;

/// The only scope: the turn's first request, no tool run.
pub const FIRST_LOOP: &str = "first_loop";

/// A replay the caller's cap would not pay for: its reservation against what
/// was left, in micros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapReached {
    pub need: u64,
    pub left: u64,
}

impl std::fmt::Display for CapReached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the next replay would reserve {} micro-dollars with {} left under the cap",
            self.need, self.left
        )
    }
}

impl std::error::Error for CapReached {}

/// A model's answer as the replay's reply: its text, the calls it asked for
/// by name, its tokens, and what the call cost in micros.
pub(super) fn said_of_response(resp: &crate::provider::ModelResponse, cost: u64) -> Said {
    Said {
        model: resp.model.clone(),
        text: resp.text.clone(),
        tool_calls: resp
            .content
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
            .filter_map(|b| b.get("name").and_then(Value::as_str).map(str::to_string))
            .collect(),
        input_tokens: resp.usage.input_tokens
            + resp.usage.cache_read_input_tokens
            + resp.usage.cache_creation_input_tokens,
        output_tokens: resp.usage.output_tokens,
        cost_usd: theseus_kernel::micros_to_usd(cost),
    }
}

/// The effort the original turn ran at, as a word; empty: the profile's own.
fn from_effort(original: &Original) -> String {
    original
        .spec
        .turn_effort
        .or(original.spec.effort)
        .map(super::effort_word)
        .unwrap_or_default()
}

impl Core {
    /// `turn.replay`: the owner's run, from a private place.
    pub async fn turn_replay(
        self: &Arc<Self>,
        p: TurnReplayParams,
        who: impl Into<crate::approval::Answerer>,
    ) -> anyhow::Result<TurnReplayResult> {
        let who = who.into();
        self.judge_act(
            &who,
            crate::rpc::Act::JudgeRun {
                method: theseus_protocol::method::TURN_REPLAY,
                what: "a replay of a past turn",
            },
        )?;
        let mut spent = 0;
        self.replay_turn_with(&p, BY_OWNER, None, &mut spent, None)
            .await
    }

    /// One turn replayed on `p.profile`, and written as a `turn.replayed`
    /// row. No owner check and no cap of its own: those are the callers'.
    /// `minted` is a flow loaded in the replayed model's tool set (a
    /// whole-turn replay's arm B): the mint step's A/B replay.
    ///
    /// `left` is what a caller's cap still allows, in micros (the owner's run
    /// has none): the call's reservation is checked against it BEFORE the call,
    /// and `CapReached` is the refusal. `spent` is set to what the call cost,
    /// reservation if it failed, even when the replay then fails.
    pub(crate) async fn replay_turn_with(
        self: &Arc<Self>,
        p: &TurnReplayParams,
        by: &str,
        left: Option<u64>,
        spent: &mut u64,
        minted: Option<super::whole::hands::Minted>,
    ) -> anyhow::Result<TurnReplayResult> {
        let t0 = Instant::now();
        let scope = p.scope.as_deref().unwrap_or(FIRST_LOOP);
        if scope != FIRST_LOOP && scope != super::whole::WHOLE_TURN {
            bail!(
                "the scope {scope:?} is not one: {FIRST_LOOP:?} or {:?} replays",
                super::whole::WHOLE_TURN
            );
        }
        let whole = scope == super::whole::WHOLE_TURN;
        let (live, _) = self.live_profile();
        let target = self
            .runner
            .resolve_target(&live, Some(&p.profile), None, None)?;
        let effort = match p.effort.as_deref() {
            Some(e) => Some(parse_effort(e).with_context(|| format!("{e:?} is not an effort"))?),
            None => target.effort,
        };
        // Its money is counted under it, and its notices are its own.
        let run = crate::new_id("rpl");
        let me = self.clone();
        let (session, turn) = (p.session.clone(), p.turn.clone());
        let original = tokio::task::spawn_blocking(move || me.rebuild_first(&session, &turn))
            .await
            .context("the rebuild did not finish")??;
        let provider = self
            .runner
            .providers
            .get(&target.provider)
            .cloned()
            .with_context(|| format!("the provider {:?} is not configured", target.provider))?;
        let request = self.replay_request(p, &original, &target, effort);
        let (replay, whole_done, original_said) = if whole {
            let done = self
                .replay_whole(
                    p,
                    &original,
                    (provider.as_ref(), &request),
                    &target,
                    (&run, left, minted),
                    spent,
                )
                .await?;
            (done.replay, Some(done.whole), done.original)
        } else {
            let replay = self
                .call_replay(&run, provider.as_ref(), &request, &target, left, spent)
                .await?;
            (replay, None, original.said.clone())
        };
        let mut result = TurnReplayResult {
            session: p.session.clone(),
            turn: p.turn.clone(),
            profile: target.profile.clone(),
            effort: effort.map(super::effort_word),
            scope: scope.to_string(),
            request_digest: original.digest.clone(),
            original: original_said,
            cost_usd: replay.cost_usd,
            replay,
            elapsed_ms: 0,
            whole: whole_done,
        };
        result.elapsed_ms = t0.elapsed().as_millis() as u64;
        let from_effort = from_effort(&original);
        self.rec(Some(&p.session))
            .in_turn(Some(&p.turn))
            .record(&TurnReplayed {
                by,
                result: &result,
                from_model: &original.compilation.manifest.model,
                from_effort: &from_effort,
            });
        Ok(result)
    }

    /// The replay's one model call: its reservation checked against what
    /// the caller's cap leaves BEFORE the call, held on the day ceiling, and
    /// settled at its price.
    async fn call_replay(
        &self,
        run: &str,
        provider: &dyn crate::provider::Provider,
        request: &crate::provider::ProviderRequest,
        target: &crate::turn::Target,
        left: Option<u64>,
        spent: &mut u64,
    ) -> anyhow::Result<Said> {
        let (resp, cost) = self
            .call_model(run, provider, request, target, left, spent)
            .await?;
        Ok(said_of_response(&resp, cost))
    }

    /// The replay's one model call, as the model answered it. What it costs
    /// stays in the day's record of `run`: its row is not one the day counts,
    /// and a replay that fails writes none.
    pub(super) async fn call_model(
        &self,
        run: &str,
        provider: &dyn crate::provider::Provider,
        request: &crate::provider::ProviderRequest,
        target: &crate::turn::Target,
        left: Option<u64>,
        spent: &mut u64,
    ) -> anyhow::Result<(crate::provider::ModelResponse, u64)> {
        let need = self
            .audit_reserve(request)
            .context("the model has no price in the catalog: a replay needs one to reserve")?;
        if let Some(l) = left.filter(|l| need > *l) {
            // Who gave the cap tells the owner (theseus-3i6d1, D18): a caller's is the caller's, one replay's the whole loop's.
            return Err(CapReached { need, left: l }.into());
        }
        let charge = self
            .runner
            .day_charge(run, need, "a replay")
            .map_err(|why| anyhow::anyhow!("{why}"))?;
        // A caller's deadline may drop this call, which may have been billed.
        *spent = need;
        let started_ms = theseus_protocol::now_unix_ms();
        let mut quiet = |_: crate::provider::Delta<'_>| {};
        let answered = provider.stream_message(request, &mut quiet).await;
        let cost = answered.as_ref().map_or(need, |r| {
            self.runner.priced(r, &target.model, need, started_ms)
        });
        self.runner.day_settle(charge, cost);
        *spent = cost;
        let resp = answered.with_context(|| format!("{} did not answer", target.profile))?;
        Ok((resp, cost))
    }

    /// The same request for the other model: the original's system, tools
    /// and messages, that model's thinking and effort.
    pub(super) fn replay_request(
        &self,
        p: &TurnReplayParams,
        original: &Original,
        target: &crate::turn::Target,
        effort: Option<crate::config::Effort>,
    ) -> crate::provider::ProviderRequest {
        let mut spec = self
            .runner
            .built_parts(
                &p.session,
                target,
                original.session.kind,
                Some(original.compilation.manifest.memberships.as_slice()),
            )
            .spec;
        let kept = &original.spec;
        spec.system_text.clone_from(&kept.system_text);
        spec.context_text.clone_from(&kept.context_text);
        spec.session_text.clone_from(&kept.session_text);
        spec.tools.clone_from(&kept.tools);
        spec.context_files.clone_from(&kept.context_files);
        spec.guidance.clone_from(&kept.guidance);
        spec.memberships.clone_from(&kept.memberships);
        spec.effort = effort;
        spec.turn_effort = None;
        spec.max_tokens = target.max_tokens.min(REPLAY_MAX_TOKENS);
        let o = original;
        self.rendered(
            &spec,
            (&o.compilation, &o.nodes, &o.session, &o.sources, &o.view),
        )
    }
}

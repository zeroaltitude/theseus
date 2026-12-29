//! Self-improvement's methods (theseus-pw1q.2, theseus-pw1q.4): `self.halt`
//! (anyone's), `self.resume` (the owner's alone, from any place; the CLI
//! sends a job's `THESEUS_SESSION` so the core refuses and ledgers it),
//! `self.log`, `self.digest`, `self.branches` (theseus-pw1q.8), `self.exams` and `self.pipeline`
//! (theseus-pw1q.16) (reads), and `self.file` (theseus-cux0o: a person's own
//! finding onto the backlog, the owner's as `self.drop` is). The work is
//! `crate::rsi`'s.

use std::sync::Arc;

use serde_json::Value;
use theseus_protocol::handed::SelfHandedParams;
use theseus_protocol::patterns::SelfPatternsParams;
use theseus_protocol::rsi::{
    SelfBacklogParams, SelfDropParams, SelfFileParams, SelfHaltParams, SelfMoveParams,
    SelfPauseParams, SelfResumeParams, SelfRetryParams, SelfRevertParams,
};
use theseus_protocol::{error_code, method};

use super::server::{or_empty, route, Conn, RpcFailure};
use super::Core;
use crate::approval::Refusal;

/// The methods routed here.
pub(super) const OWN: [&str; 18] = [
    method::SELF_HALT,
    method::SELF_RESUME,
    method::SELF_LOG,
    method::SELF_DIGEST,
    method::SELF_BACKLOG,
    method::SELF_DROP,
    method::SELF_MOVE,
    method::SELF_RETRY,
    method::SELF_FILE,
    method::SELF_BRANCHES,
    method::SELF_EXAMS,
    method::SELF_NARROW,
    method::SELF_REVERT,
    method::SELF_PIPELINE,
    method::SELF_PATTERNS,
    method::SELF_PAUSE,
    method::SELF_HANDED,
    method::SELF_HAND_IN,
];

impl Core {
    pub(super) fn rpc_self(
        &self,
        m: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        let params = or_empty(params);
        match m {
            method::SELF_HALT => route(params, |p: SelfHaltParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                Ok(self.self_halt(&p, &who)?)
            }),
            method::SELF_RESUME => route(params, |p: SelfResumeParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.self_resume(&p, &who).map_err(refused)
            }),
            method::SELF_LOG => route(params, |p| Ok(self.self_log(&p)?)),
            method::SELF_BACKLOG => {
                route(params, |p: SelfBacklogParams| Ok(self.self_backlog(&p)?))
            }
            method::SELF_DROP => route(params, |p: SelfDropParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.self_drop(&p, &who).map_err(word_refused)
            }),
            method::SELF_MOVE => route(params, |p: SelfMoveParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.self_move(&p, &who).map_err(word_refused)
            }),
            method::SELF_RETRY => route(params, |p: SelfRetryParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.self_retry(&p, &who).map_err(word_refused)
            }),
            method::SELF_FILE => route(params, |p: SelfFileParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.self_file(&p, &who).map_err(word_refused)
            }),
            method::SELF_PAUSE => route(params, |p: SelfPauseParams| {
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                self.self_pause(&p, &who).map_err(pause_refused)
            }),
            method::SELF_HANDED => route(params, |_: SelfHandedParams| Ok(self.self_handed()?)),
            method::SELF_BRANCHES => route(params, |p| Ok(self.self_branches(&p)?)),
            method::SELF_PIPELINE => route(params, |p| Ok(self.self_pipeline(&p)?)),
            method::SELF_EXAMS => route(params, |p| Ok(self.self_exams(&p, true)?)),
            _ => route(params, |p| Ok(self.self_digest(&p)?)),
        }
    }
}

impl Core {
    /// `self.narrow` (theseus-pw1q.15): reads and the owner's answers on the
    /// hand roles' narrower policies. Async (AWS), so `rpc_prefixed` calls it
    /// ahead of `rpc_self`.
    pub(super) async fn rpc_self_narrow(
        &self,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        let p: theseus_protocol::rsi::SelfNarrowParams = super::server::parse(or_empty(params))?;
        let who = conn.answerer(p.author.clone(), p.discord.clone());
        let r = self.self_narrow(&p, &who).await.map_err(narrow_refused)?;
        super::server::reply(r)
    }
}

impl Core {
    /// The two of `self.*` that go through git before they answer.
    pub(super) async fn rpc_self_awaited(
        self: Arc<Self>,
        name: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        match name {
            method::SELF_HAND_IN => self.rpc_self_hand_in(params, conn).await,
            _ => self.rpc_self_revert(params, conn).await,
        }
    }

    /// `self.hand_in`: a builder's finished branch, looked at whole before it answers (build 307).
    async fn rpc_self_hand_in(
        self: Arc<Self>,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        let p: theseus_protocol::handed::SelfHandInParams = super::server::parse(or_empty(params))?;
        let who = conn.answerer(None, None);
        let r = self
            .self_hand_in(p, &who)
            .await
            .map_err(|e| match e.downcast::<Refusal>() {
                Ok(r) => RpcFailure::new(error_code::REFUSED, format!("Not handed in: {}.", r.why)),
                Err(e) => word_refused(e),
            })?;
        super::server::reply(r)
    }
}

impl Core {
    /// `self.patterns`: the owner's read of the pattern miner's night. It
    /// mines the window from the store, so it runs on the blocking pool, not
    /// on the request's runtime worker.
    pub(super) async fn rpc_self_patterns(
        self: Arc<Self>,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        let p: SelfPatternsParams = super::server::parse(or_empty(params))?;
        let who = conn.answerer(p.author.clone(), p.discord.clone());
        let r = tokio::task::spawn_blocking(move || self.self_patterns(&p, &who))
            .await
            .map_err(|e| RpcFailure::invalid(anyhow::anyhow!("the mining did not finish: {e}")))?
            .map_err(word_refused)?;
        super::server::reply(r)
    }
}

impl Core {
    /// `self.revert`: the owner's veto of a self-join (theseus-pw1q.10). It
    /// runs the whole revert, gate included, before it answers.
    async fn rpc_self_revert(
        self: Arc<Self>,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        let p: SelfRevertParams = serde_json::from_value(or_empty(params))
            .map_err(|e| RpcFailure::new(error_code::INVALID_PARAMS, e.to_string()))?;
        let who = conn.answerer(p.author.clone(), p.discord.clone());
        let r = self
            .self_revert(&p, &who, &crate::rsi::revert::Seams::default())
            .await
            .map_err(revert_refused)?;
        super::server::reply(r)
    }
}

/// A refused veto answers as the owner's acts do; a bad merge name is the
/// caller's mistake; any other error is the daemon's.
fn revert_refused(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<crate::rsi::revert::BadMerge>() {
        Ok(b) => RpcFailure::new(error_code::INVALID_PARAMS, b.to_string()),
        Err(e) => match e.downcast::<Refusal>() {
            Ok(r) => RpcFailure {
                code: error_code::REFUSED,
                message: format!(
                    "a veto of a self-join from {} does not count: {}. Nothing was reverted.",
                    r.who, r.why
                ),
                data: serde_json::json!({"who": r.who, "via": r.via, "why": r.why}),
            },
            Err(e) => e.into(),
        },
    }
}

/// A refused resume, as the owner's acts answer one; any other error is the
/// daemon's.
fn refused(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<Refusal>() {
        Ok(r) => RpcFailure {
            code: error_code::REFUSED,
            message: format!(
                "a resume of self-improvement from {} does not count: {}. It stays halted.",
                r.who, r.why
            ),
            data: serde_json::json!({"who": r.who, "via": r.via, "why": r.why}),
        },
        Err(e) => e.into(),
    }
}

/// A refused clear of the pause: the owner's word, in the words of the pause.
fn pause_refused(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<Refusal>() {
        Ok(r) => RpcFailure {
            code: error_code::REFUSED,
            message: format!(
                "clearing the pause from {} does not count: {}. The pause is as it was.",
                r.who, r.why
            ),
            data: serde_json::json!({"who": r.who, "via": r.via, "why": r.why}),
        },
        Err(e) => e.into(),
    }
}

/// A refused drop or move, as the owner's acts answer one; an item that is
/// not on the backlog is the caller's mistake; any other error is the daemon's.
fn word_refused(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<crate::rsi::backlog::BadItem>() {
        Ok(b) => RpcFailure::new(error_code::INVALID_PARAMS, b.to_string()),
        Err(e) => match e.downcast::<Refusal>() {
            Ok(r) => RpcFailure {
                code: error_code::REFUSED,
                message: format!(
                    "a word on the self backlog from {} does not count: {}. The backlog is as it was.",
                    r.who, r.why
                ),
                data: serde_json::json!({"who": r.who, "via": r.via, "why": r.why}),
            },
            Err(e) => e.into(),
        },
    }
}

/// A refused change to a hand role's policy, as the owner's acts answer
/// one; a proposal that is not there or not in the state is the caller's
/// mistake; any other error is the daemon's.
fn narrow_refused(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<crate::rsi::backlog::BadItem>() {
        Ok(b) => RpcFailure::new(error_code::INVALID_PARAMS, b.to_string()),
        Err(e) => match e.downcast::<Refusal>() {
            Ok(r) => RpcFailure {
                code: error_code::REFUSED,
                message: format!(
                    "a change to a hand role's policy from {} does not count: {}. The policy is as it was.",
                    r.who, r.why
                ),
                data: serde_json::json!({"who": r.who, "via": r.via, "why": r.why}),
            },
            Err(e) => e.into(),
        },
    }
}

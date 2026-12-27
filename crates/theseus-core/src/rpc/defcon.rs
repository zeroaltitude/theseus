//! `defcon.status`, `defcon.ack` and `defcon.lock` (issue 87, slice 4).
//!
//! - **`defcon.status`** is a read: anyone's, inside a job too, as `ledger.verify` is.
//! - **`defcon.ack`** and **`defcon.lock`** are the owner's presses, as `proc.sudo`'s button is (design §1.4 and
//!   §4.5): an agent's or a job's process is refused first (the connection's own peer reading, never a label the
//!   request supplies), then the general rule (`judge_act`: the owner, from a private place), then the owner in
//!   person (`places::owner_in_person_of`: the CLI or the web UI with no agent behind it, or a DM; never a channel).
//!   A refusal is an `approval.refused` row, as every refused act is. The press clears the display, and that is
//!   all: it locks nothing and unlocks nothing. There is no other way to lower the display, and no RPC that appends
//!   a row.

use theseus_protocol::defcon::{DefconAckParams, DefconLockParams, DefconStatus};
use theseus_protocol::error_code;

use super::confirms::Act;
use super::server::{Conn, RpcFailure};
use super::Core;
use crate::approval::{Answerer, Refusal};

/// What `defcon.ack` answers: the acknowledged signals, and the level now.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DefconAckResult {
    pub acked: Vec<String>,
    pub level: u8,
    /// The soft signals still open after it: the judge reads them again, and may raise the level.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub soft_open: usize,
    /// For a reset to normal: the level before it, and the soft signals it closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<DefconResetResult>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DefconResetResult {
    pub from: u8,
    pub soft_closed: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn refused(r: Refusal) -> RpcFailure {
    let mut f = RpcFailure::new(error_code::REFUSED, format!("refused: {}", r.why));
    f.data = serde_json::json!({"why": r.why});
    f
}

impl Core {
    /// `defcon.*`'s dispatch.
    pub(super) async fn rpc_defcon(
        self: std::sync::Arc<Self>,
        name: &str,
        params: serde_json::Value,
        conn: Conn<'_>,
    ) -> Result<serde_json::Value, RpcFailure> {
        use theseus_protocol::method;
        let p = |v: serde_json::Value| match v {
            serde_json::Value::Null => Ok(serde_json::json!({})),
            v => Ok::<_, RpcFailure>(v),
        };
        match name {
            method::DEFCON_STATUS => super::server::reply(self.rpc_defcon_status().await?),
            method::DEFCON_ACK => {
                let params = serde_json::from_value(p(params)?)
                    .map_err(|e| RpcFailure::invalid(e.into()))?;
                super::server::reply(self.rpc_defcon_ack(params, conn).await?)
            }
            method::DEFCON_LOCK => {
                let params = serde_json::from_value(p(params)?)
                    .map_err(|e| RpcFailure::invalid(e.into()))?;
                super::server::reply(self.rpc_defcon_lock(params, conn).await?)
            }
            other => Err(RpcFailure::new(
                error_code::METHOD_NOT_FOUND,
                format!("no method {other}"),
            )),
        }
    }

    /// The owner's press, judged: an agent's or a job's process first, then the general rule, then in person.
    pub(crate) fn judge_defcon_press(
        &self,
        who: &Answerer,
        what: &str,
        lock: bool,
    ) -> Result<(), RpcFailure> {
        let act = Act::Defcon { what, lock };
        if who.agent.is_some() {
            let r = Refusal {
                who: who.who(),
                via: who.via(),
                why: format!(
                    "{} is not the owner: DEFCON's {} is the owner's press",
                    who.who(),
                    if lock { "Lock" } else { "acknowledgement" }
                ),
            };
            self.refused(act, who, &r).map_err(RpcFailure::invalid)?;
            return Err(refused(r));
        }
        self.judge_act(who, act)
            .map_err(|e| match e.downcast::<Refusal>() {
                Ok(r) => refused(r),
                Err(e) => RpcFailure::invalid(e),
            })?;
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "DEFCON is cleared by the owner's own press",
            "DEFCON is acknowledged",
        );
        if let Err(why) = verdict {
            let r = Refusal {
                who: who.who(),
                via: who.via(),
                why,
            };
            self.refused(act, who, &r).map_err(RpcFailure::invalid)?;
            return Err(refused(r));
        }
        Ok(())
    }

    /// `Err` when `who` may not approve `a`, a `defcon.ack` call's card (issue 102): the owner in person, as a
    /// command run as root is (`sudo_card.rs`). An agent's or a job's process, and a channel, are refused, and the
    /// card keeps waiting; a no is anyone's that the place rule lets answer at all. A yes in words is refused by
    /// `judge_typed_settings` (`defcon::ack_tool::BY_PRESS`).
    pub(super) fn judge_defcon_card(
        &self,
        who: &Answerer,
        a: &theseus_kernel::Action,
        approve: bool,
    ) -> anyhow::Result<()> {
        if !approve || a.tool != crate::defcon::ack_tool::TOOL {
            return Ok(());
        }
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "DEFCON is acknowledged by the owner's own press",
            "DEFCON is acknowledged",
        );
        let Err(why) = verdict else {
            return Ok(());
        };
        let r = Refusal {
            who: who.who(),
            via: who.via(),
            why,
        };
        self.refused(Act::Answer { action: a, approve }, who, &r)?;
        Err(r.into())
    }

    pub(super) async fn rpc_defcon_status(
        self: &std::sync::Arc<Self>,
    ) -> Result<DefconStatus, RpcFailure> {
        let core = self.clone();
        tokio::task::spawn_blocking(move || core.defcon_status())
            .await
            .map_err(|e| RpcFailure::new(error_code::INTERNAL, e.to_string()))
    }

    pub(super) async fn rpc_defcon_ack(
        self: &std::sync::Arc<Self>,
        p: DefconAckParams,
        conn: Conn<'_>,
    ) -> Result<DefconAckResult, RpcFailure> {
        let who = conn.answerer(p.author.clone(), p.discord.clone());
        if p.reset {
            return self.rpc_defcon_reset(&p, &who).await;
        }
        let what = match (&p.signal, p.signals.len()) {
            (_, n) if n > 0 => format!(
                "the acknowledgement of the {n} DEFCON signal{} the owner was shown",
                if n == 1 { "" } else { "s" }
            ),
            (Some(id), _) => format!(
                "the acknowledgement of DEFCON signal {}",
                // plain cut: a signal's id as the presser gave it, for the refusal's words alone
                id.chars().take(80).collect::<String>()
            ),
            (None, _) => "the acknowledgement of DEFCON's open hard signals".to_string(),
        };
        self.judge_defcon_press(&who, &what, false)?;
        // Exactly the signals the surface listed, when it names them; else one, or every one the card listed.
        let ids = if p.signals.is_empty() {
            p.signal.clone().map(|s| vec![s])
        } else {
            let mut listed = p.signals.clone();
            if let Some(one) = &p.signal {
                listed.push(one.clone());
            }
            listed.sort();
            listed.dedup();
            Some(listed)
        };
        let before = if p.signals.is_empty() && (p.all || p.signal.is_none()) {
            p.before_ms.or(Some(theseus_protocol::now_unix_ms()))
        } else {
            None
        };
        let by = who.who();
        let via = who.via();
        let core = self.clone();
        let acked = tokio::task::spawn_blocking(move || {
            core.defcon_acknowledge(ids, before, &by, &via, theseus_protocol::now_unix_ms())
        })
        .await
        .map_err(|e| RpcFailure::new(error_code::INTERNAL, e.to_string()))?
        .map_err(RpcFailure::invalid)?;
        Ok(DefconAckResult {
            acked,
            level: self.runner.defcon.snapshot().mark.level,
            soft_open: self.runner.defcon.lock().counts().1,
            reset: None,
        })
    }

    /// `defcon.ack` with `reset` (`theseus defcon ack --reset`): the owner's press, judged as any acknowledgement, over
    /// every signal the tender has read.
    pub(crate) async fn rpc_defcon_reset(
        self: &std::sync::Arc<Self>,
        p: &DefconAckParams,
        who: &Answerer,
    ) -> Result<DefconAckResult, RpcFailure> {
        if p.signal.is_some() || !p.signals.is_empty() {
            return Err(RpcFailure::invalid(anyhow::anyhow!(
                "a reset covers every open signal: name none with it"
            )));
        }
        self.judge_defcon_press(who, "the reset of DEFCON to normal", false)?;
        let (by, via) = (who.who(), who.via());
        let core = self.clone();
        let closed =
            tokio::task::spawn_blocking(move || crate::defcon::reset::press_now(&core, &by, &via))
                .await
                .map_err(|e| RpcFailure::new(error_code::INTERNAL, e.to_string()))?
                .map_err(RpcFailure::invalid)?;
        Ok(DefconAckResult {
            level: closed.level,
            soft_open: self.runner.defcon.lock().counts().1,
            reset: Some(DefconResetResult {
                from: closed.from,
                soft_closed: closed.soft.len(),
            }),
            acked: closed.hard,
        })
    }

    pub(super) async fn rpc_defcon_lock(
        self: &std::sync::Arc<Self>,
        p: DefconLockParams,
        conn: Conn<'_>,
    ) -> Result<DefconStatus, RpcFailure> {
        let who = conn.answerer(p.author.clone(), p.discord.clone());
        self.judge_defcon_press(&who, "the owner's DEFCON Lock", true)?;
        let (by, via) = (who.who(), who.via());
        let core = self.clone();
        tokio::task::spawn_blocking(move || {
            core.defcon_lock(&by, &via)?;
            anyhow::Ok(core.defcon_status())
        })
        .await
        .map_err(|e| RpcFailure::new(error_code::INTERNAL, e.to_string()))?
        .map_err(RpcFailure::invalid)
    }
}

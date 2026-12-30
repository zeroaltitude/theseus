//! `standing.list`: the history of the owner's standing records (theseus-a7vi), a read. Nothing writes one and no request
//! carries one since build 315.

use theseus_protocol::{StandingInfo, StandingKind, StandingListParams, StandingListResult};

use super::server::{route, Conn, RpcFailure};
use super::Core;
use crate::approval::Answerer;
use crate::standing;

impl Core {
    pub(super) fn rpc_standing(
        &self,
        params: serde_json::Value,
        conn: Conn<'_>,
    ) -> Result<serde_json::Value, RpcFailure> {
        route(params, |p: StandingListParams| {
            self.standing_list(conn.answerer(p.author, p.discord))
        })
    }

    /// Every record, by its start, with how it ended. The text of a preference or a fact is for the owner, from a
    /// private place; to anyone else it reads `(private)`.
    pub fn standing_list(
        &self,
        who: impl Into<Answerer>,
    ) -> Result<StandingListResult, RpcFailure> {
        let all = theseus_store::blocking(|| standing::read_all(&self.store))
            .map_err(RpcFailure::invalid)?;
        let owner =
            crate::places::owner_in_private(&who.into(), &self.runner.place_rule, &self.cfg)
                .is_ok();
        let now = theseus_protocol::now_unix_ms();
        let records = all
            .iter()
            .map(|r| (r, standing::state(&all, r, now)))
            .filter(|(_, state)| *state != "ending")
            .map(|(r, state)| {
                let by = all.iter().find(|e| e.ends.as_deref() == Some(&r.id));
                let mut record = r.clone();
                if !owner && record.kind != StandingKind::Order {
                    record.text = "(private)".into();
                }
                StandingInfo {
                    ended_ms: match state {
                        "expired" => r.until_ms,
                        _ => by.map(|e| e.since_ms),
                    },
                    replaced_by: by.filter(|e| !e.text.is_empty()).map(|e| e.id.clone()),
                    record,
                    state: state.into(),
                }
            })
            .collect();
        Ok(StandingListResult { records })
    }
}

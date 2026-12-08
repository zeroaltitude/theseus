//! The reach tender (issue 87, slice 2; `docs/design/work-hosts.md` §2.4): every listed host
//! probed once after serving, in the background, and on the owner's `theseus hosts probe`. Each
//! probe leaves one row: `host.reached`, `host.unreachable`, or `host.key_mismatch` (quarantined).
//!
//! The design's five-minute probe runs only while a host job is outstanding or one was placed in
//! the last hour. No job is placed on a host before slice 3, so in this slice the tender is the
//! probe after serving and the owner's own: the daemon stays quiet by construction.

use std::sync::Arc;

use theseus_protocol::hosts::HostProbe;

use crate::fact::hosts::{HostKeyMismatch, HostReached, HostUnreachable};

impl crate::Core {
    /// After serving: every listed host probed in the background, when any is listed.
    pub fn hosts_after_serving(self: &Arc<Self>) {
        if !self.tools.hosts.listed() {
            return;
        }
        let core = self.clone();
        tokio::spawn(async move {
            let _ = core.probe_hosts(None).await;
        });
    }

    /// Probe `only`, or every listed host in order, each with its row.
    pub(crate) async fn probe_hosts(&self, only: Option<&str>) -> Result<Vec<HostProbe>, String> {
        let names: Vec<String> = match only {
            Some(n) => vec![n.to_string()],
            None => super::health::in_order(self.tools.hosts.config())
                .into_iter()
                .map(|(n, _)| n.to_string())
                .collect(),
        };
        let mut out = Vec::new();
        for name in names {
            let p = self.tools.hosts.probe(&name).await?;
            self.host_row(&p);
            out.push(p);
        }
        Ok(out)
    }

    /// A probe's row, written now unless the stop's last checkpoint is written.
    fn host_row(&self, p: &HostProbe) {
        use crate::fact::Fact;
        let (kind, row) = match p.state.as_str() {
            "up" => (HostReached::KIND, HostReached { probe: p }.row()),
            "quarantined" => (
                HostKeyMismatch::KIND,
                HostKeyMismatch { host: &p.host }.row(),
            ),
            _ => (HostUnreachable::KIND, HostUnreachable { probe: p }.row()),
        };
        if let Some(kind) = kind {
            self.ledger_unless_closed(&crate::ledger::LedgerRow::new(kind, None, None, row));
        }
    }
}

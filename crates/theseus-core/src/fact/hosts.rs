//! The work hosts' facts (issue 87, slice 2; `crate::hosts`): `host.reached` when a probe found a
//! host up, `host.unreachable` when it found it down, refusing Theseus's key, or answering what
//! cannot be read, and `host.key_mismatch` when its host key was not the pinned one, which
//! quarantines it. No row holds a key, an agent socket's path or an address: the host's name, its
//! reach, the outcome and the measured headroom.

use serde_json::{json, Value};
use theseus_protocol::hosts::HostProbe;
use theseus_protocol::LedgerKind;

use super::Fact;

/// A probe found the host up (`host.reached`), with what it measured.
pub struct HostReached<'a> {
    pub probe: &'a HostProbe,
}

impl Fact for HostReached<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::HostReached);

    fn row(&self) -> Value {
        let p = self.probe;
        json!({"host": p.host, "reach": p.reach, "took_ms": p.took_ms, "cpus": p.cpus,
            "mem_available_mb": p.mem_available_mb, "mem_total_mb": p.mem_total_mb,
            "psi_some_avg10": p.psi_some_avg10, "load5": p.load5,
            "disk_free_gb": p.disk_free_gb, "caps": p.caps,
            "credential_files": p.credential_files.len()})
    }
}

/// A probe did not reach the host, or could not read it (`host.unreachable`): its state and why.
pub struct HostUnreachable<'a> {
    pub probe: &'a HostProbe,
}

impl Fact for HostUnreachable<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::HostUnreachable);

    fn row(&self) -> Value {
        let p = self.probe;
        json!({"host": p.host, "reach": p.reach, "state": p.state, "took_ms": p.took_ms,
            "why": p.why})
    }
}

/// The host offered a key that is not the pinned one (`host.key_mismatch`): it is quarantined
/// until the owner pins its key again, which is a host-list change and takes his press.
pub struct HostKeyMismatch<'a> {
    pub host: &'a str,
}

impl Fact for HostKeyMismatch<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::HostKeyMismatch);

    fn row(&self) -> Value {
        json!({"host": self.host, "quarantined": true})
    }
}

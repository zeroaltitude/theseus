//! `hosts.list` and `hosts.probe` (issue 87, slice 2): the owner's view of the work hosts and a
//! probe on demand. Nothing here sends a job or changes a setting: a host is added, changed or
//! re-pinned only in the config, by the owner's own edit or his press of Approve on Theseus's card
//! (`config_change::press`).

use std::sync::Arc;

use serde_json::Value;
use theseus_protocol::error_code;
use theseus_protocol::hosts::{HostsListParams, HostsProbeParams, HostsProbeResult};
use theseus_protocol::method;

use super::server::{or_empty, parse, reply, RpcFailure};
use super::Core;

/// Whether `rpc_prefixed` routes `name` here: the hosts' methods, and `tool.defer`, which shares
/// the arm so that `rpc_prefixed` stays within clippy's length.
pub(super) fn routed(name: &str) -> bool {
    name == method::HOSTS_LIST || name == method::HOSTS_PROBE || name == method::TOOL_DEFER
}

impl Core {
    /// The hosts' methods, and `tool.defer`, from `rpc_prefixed`'s one arm.
    pub(super) async fn rpc_hosts(
        self: Arc<Self>,
        name: &str,
        params: Value,
    ) -> Result<Value, RpcFailure> {
        match name {
            method::TOOL_DEFER => reply(self.tool_defer()),
            method::HOSTS_LIST => {
                let _: HostsListParams = parse(or_empty(params))?;
                reply(self.tools.hosts.list().await)
            }
            method::HOSTS_PROBE => {
                let p: HostsProbeParams = parse(or_empty(params))?;
                let probes = self
                    .probe_hosts(p.host.as_deref())
                    .await
                    .map_err(|why| RpcFailure::new(error_code::INVALID_PARAMS, why))?;
                reply(HostsProbeResult { probes })
            }
            other => Err(RpcFailure::new(
                error_code::METHOD_NOT_FOUND,
                format!("unknown method {other:?}"),
            )),
        }
    }
}

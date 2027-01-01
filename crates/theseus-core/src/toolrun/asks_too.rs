//! A tool that does another's act in its own way asks where that one asks, so it is no way round the owner's posture.

use theseus_protocol::Plan;

use super::ToolRuntime;
use crate::policy::Posture;

impl ToolRuntime {
    /// Handing work to a profile starts a task, so it asks where `task.create` asks (issue 28); a draft writes files, so
    /// it asks where `fs.write` asks (build 323).
    pub(super) fn asks_too(&self, tool: &str, plan: Plan) -> Plan {
        let asks = |act: &str| self.posture_now(act).posture == Posture::Approve;
        let plan = crate::profile_tool::ask_if_task_asks(tool, asks(crate::task::CREATE), plan);
        crate::draft::ask_if_write_asks(tool, || asks("fs.write"), plan)
    }
}

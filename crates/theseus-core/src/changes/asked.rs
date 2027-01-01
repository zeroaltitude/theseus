//! Which changes wait for the owner. **A change waits on him where an entry of his one list is about it** (`needs_rows`, what
//! Work, Ops and every count show), and nowhere else: a question that is open, or a run that ended badly and that he has not put
//! away. A blocked turn he dismissed and a task parked on input wait for nobody.
//! The row names that entry, so that a page leads to the place where it is answered.

use anyhow::Result;
use theseus_protocol::work::changes::{ChangeRow, ChangeWaits as Waits};

use crate::rpc::Core;

/// One entry of the list, and what it is about.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub id: String,
    /// The session that asks, or that failed.
    pub session: String,
}

#[derive(Debug, Default)]
pub struct Asked(pub Vec<Entry>);

impl Asked {
    pub fn read(core: &Core) -> Result<Self> {
        let mut out = Vec::new();
        for c in core.confirm_list()? {
            out.push(Entry {
                id: c.correlation_id,
                session: c.session_id,
            });
        }
        let list = core.task_list(theseus_protocol::TaskListParams {
            needs: true,
            bare: true,
            ..Default::default()
        });
        let list = list.map_err(|e| anyhow::anyhow!(e.message))?;
        for id in list.needs.unwrap_or_default().into_keys() {
            // A run's own id; a question's is there already, and a task of his is no change.
            if let Some(e) = core.kernel.execution(&id)? {
                out.push(Entry {
                    id,
                    session: e.session_id,
                });
            }
        }
        Ok(Self(out))
    }

    /// `r`, waiting on the owner by its entry or not at all.
    pub fn place(&self, r: &mut ChangeRow) {
        if r.stage.is_over() {
            return;
        }
        // What its session asks is about the change only where the session's own state is what the change waits by.
        let waits = r.waits == Some(Waits::Owner);
        let session = r.session_id.as_deref().filter(|_| waits);
        let asks = self.0.iter().find(|e| Some(e.session.as_str()) == session);
        r.ask = asks.map(|e| e.id.clone());
        if waits && r.ask.is_none() {
            (r.waits, r.waits_on) = (None, None);
        }
    }
}

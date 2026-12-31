//! Which changes wait for the owner. **A change waits on him where an entry of his one list is about it** (`needs_rows`, what
//! Work, Ops and every count show), and nowhere else: a question that is open, or a run that ended badly and that he has not put
//! away. A blocked turn he dismissed, a task parked on input and a branch that the loop holds with no question wait for nobody.
//! The row names that entry, so that a page leads to the place where it is answered.

use anyhow::Result;
use theseus_protocol::work::changes::{ChangeRow, ChangeStage as Stage, ChangeWaits as Waits};

use crate::rpc::Core;

/// One entry of the list, and what it is about.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub id: String,
    /// The session that asks, or that failed.
    pub session: String,
    /// A question that is open, and not a run that ended badly.
    pub asks: bool,
    /// The loop's item and the branch that a card of Theseus's own names.
    pub item: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Default)]
pub struct Asked(pub Vec<Entry>);

impl Asked {
    pub fn read(core: &Core) -> Result<Self> {
        let mut out = Vec::new();
        for c in core.confirm_list()? {
            let own = theseus_protocol::work::ask::card_at_once(&c.tool);
            let of = |k: &str| c.input[k].as_str().filter(|s| own && !s.is_empty());
            out.push(Entry {
                item: of("item").map(str::to_string),
                branch: of("branch").map(str::to_string),
                id: c.correlation_id,
                session: c.session_id,
                asks: true,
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
                    ..Entry::default()
                });
            }
        }
        Ok(Self(out))
    }

    /// The card about the loop's `item`, or about `branch`.
    pub fn about(&self, item: Option<&str>, branch: Option<&str>) -> Option<&str> {
        let is =
            |has: &Option<String>, want: Option<&str>| want.is_some() && has.as_deref() == want;
        let mut all = self.0.iter();
        let e = all.find(|e| is(&e.item, item) || is(&e.branch, branch))?;
        Some(&e.id)
    }

    /// `r`, waiting on the owner by its entry or not at all.
    pub fn place(&self, r: &mut ChangeRow) {
        if r.stage.is_over() {
            return;
        }
        let item = r.id.strip_prefix("self:");
        let by_card = self.about(item, r.branch.as_deref());
        // What its session asks is about the change where the session's own state is what it waits by, and where the loop
        // opened that session for this change alone.
        let by_state = r.waits == Some(Waits::Owner);
        let by_session = || {
            let s = r.session_id.as_deref()?;
            let mut all = self.0.iter();
            let e = all.find(|e| e.session == s && (by_state || (item.is_some() && e.asks)))?;
            Some(e.id.as_str())
        };
        r.ask = by_card.or_else(by_session).map(str::to_string);
        if r.ask.is_some() {
            (r.waits, r.waits_on) = (Some(Waits::Owner), Some("the owner".into()));
            // Nothing is merged while it waits for his yes.
            if r.stage == Stage::Merging {
                r.stage = Stage::Ready;
            }
        } else if r.waits == Some(Waits::Owner) {
            (r.waits, r.waits_on) = (None, None);
        }
    }
}

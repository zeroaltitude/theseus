//! The facts of issue 98: `group.granted`, the owner's press of a group's offer; `group.covered`, a call a group
//! covered, which ran with a notice instead of undo's card; `grant.ended`, a standing grant ended before its hours
//! were up; and `tool.hinted`, a program call whose result named the typed act that does part of it. Each names
//! calls by their plan's summary, as `tool.raised` does, and never the output.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;

use super::Fact;

/// The owner pressed a group's offer.
pub struct GroupGranted<'a> {
    pub session: &'a str,
    pub group: &'a str,
    pub kind: &'a str,
    /// The call he allowed, as the plan summarised it (clipped).
    pub call: &'a str,
    /// The judgment that read that call.
    pub judgment: &'a str,
    pub until_ms: u64,
    pub by: &'a str,
}

impl Fact for GroupGranted<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::GroupGranted);

    fn row(&self) -> Value {
        json!({
            "session": self.session, "group": self.group, "kind": self.kind, "call": self.call,
            "judgment": self.judgment, "until_ms": self.until_ms, "by": self.by,
        })
    }
}

/// A call a group covered: the group, the judgment that read this call, the one the group was granted on, and the
/// call.
pub struct GroupCovered<'a> {
    pub group: &'a str,
    pub kind: &'a str,
    pub judgment: &'a str,
    pub granted_on: &'a str,
    pub tool: &'a str,
    pub summary: &'a str,
}

impl Fact for GroupCovered<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::GroupCovered);

    fn row(&self) -> Value {
        json!({
            "group": self.group, "kind": self.kind, "judgment": self.judgment,
            "granted_on": self.granted_on, "tool": self.tool, "summary": self.summary,
        })
    }
}

/// A standing grant ended by a person before its hours were up.
pub struct GrantEnded<'a> {
    pub id: &'a str,
    pub session: &'a str,
    /// `group`, `github` or `contribute`, whose `session` is empty.
    pub kind: &'a str,
    pub words: &'a str,
    pub by: &'a str,
}

impl Fact for GrantEnded<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::GrantEnded);

    fn row(&self) -> Value {
        json!({
            "id": self.id, "session": self.session, "kind": self.kind, "words": self.words, "by": self.by,
        })
    }
}

/// A program call's result named the typed acts that do part of it.
pub struct ToolHinted<'a> {
    pub correlation_id: &'a str,
    pub judgment: &'a str,
    pub summary: &'a str,
}

impl Fact for ToolHinted<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ToolHinted);

    fn row(&self) -> Value {
        json!({
            "correlation_id": self.correlation_id, "judgment": self.judgment, "summary": self.summary,
        })
    }
}

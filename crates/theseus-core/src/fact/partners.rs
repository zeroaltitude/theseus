//! What became of the servers this one is paired with (374): a pairing, its end, a question one asked, and who was sent away.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;

use super::Fact;

/// Two owners said yes.
pub struct PartnerPaired<'a> {
    pub id: &'a str,
    pub name: &'a str,
}

impl Fact for PartnerPaired<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PartnerPaired);

    fn row(&self) -> Value {
        json!({"id": self.id, "name": self.name})
    }
}

pub struct PartnerEnded<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub why: &'a str,
}

impl Fact for PartnerEnded<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PartnerEnded);

    fn row(&self) -> Value {
        json!({"id": self.id, "name": self.name, "why": self.why})
    }
}

/// A question of a partner's, answered or not, and what it cost here.
pub struct PartnerCall<'a> {
    pub id: &'a str,
    pub tool: &'a str,
    pub ms: u64,
    pub usd: f64,
    pub ok: bool,
}

impl Fact for PartnerCall<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PartnerCall);

    fn row(&self) -> Value {
        json!({"id": self.id, "tool": self.tool, "ms": self.ms, "usd": self.usd, "ok": self.ok})
    }
}

/// Somebody was sent away at the door: at most one row a minute for each reason, with the number it stands for.
pub struct PartnerRefused<'a> {
    pub why: &'a str,
    pub from: &'a str,
    pub times: u32,
}

impl Fact for PartnerRefused<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PartnerRefused);

    fn row(&self) -> Value {
        json!({"why": self.why, "from": self.from, "times": self.times})
    }
}

//! Point two's question before undo raises a program call to a card (issue 98): does a group the owner allowed in
//! this conversation cover it, and if not, may its card offer one? `toolrun/reversible.rs` asks it; nothing else
//! lowers a raise.

use serde_json::Value;
use theseus_judge::builders::{CallGroup, CallKindInput};
use theseus_tools::{Backend, Plan, Tool};

use super::{digest, Group, SETTING};
use crate::policy::{Decision, Notice, Posture};
use crate::toolrun::order::At;
use crate::toolrun::{ToolRuntime, TurnCtx};

impl ToolRuntime {
    /// `d` is the decision the order returned for a call undo would raise. `Some`: a group covers the call, and this
    /// is the decision it runs under, `d`'s own posture or `notify`, with the group's notice; the covering is
    /// recorded. `None`: no group covers it, and the raise goes ahead; when the call's judgment allows one, its card
    /// may offer a group (`Board::offer`).
    ///
    /// Nothing is asked, and `None` comes back, for a call that is not a program's, a call some other layer already
    /// makes wait (the raise changes nothing, and no group lowers another layer's word), the explain probe (no
    /// session), and a session the `injection` flag marks. Every failure of the judgment is `None` too.
    pub(crate) async fn grouped(
        &self,
        tc: &TurnCtx<'_>,
        at: &At<'_>,
        tool: &dyn Tool,
        plan: &Plan,
        input: &Value,
        d: &Decision,
    ) -> Option<Decision> {
        let session = at.session?;
        if tool.backend() != Backend::Job || d.posture == Posture::Approve || d.floor {
            return None;
        }
        if flagged(at) {
            return None;
        }
        let judge = self.judge.get()?;
        let now = theseus_protocol::now_unix_ms();
        let groups = self.call_groups.open(session, now);
        let said = judge
            .judge_call_kind(session, input_of(tool.name(), input, &groups))
            .await?;
        let kind = said.groupable()?;
        if let Some(g) = groups.iter().find(|g| said.belongs(&g.id, g.kind)) {
            tc.record(&crate::fact::call_groups::GroupCovered {
                group: &g.id,
                kind: g.kind.id(),
                judgment: &said.judgment,
                granted_on: &g.judgment,
                tool: tool.name(),
                summary: &plan.summary,
            });
            return Some(covered(d, g, tool.name()));
        }
        let call = digest(tool.name(), input);
        self.call_groups
            .offer(session, &call, kind, &plan.summary, &said.judgment);
        None
    }
}

/// The pack's input for a program call: its argv, or its batch's steps, its directory, and the groups standing.
pub(crate) fn input_of(tool: &str, input: &Value, groups: &[Group]) -> CallKindInput {
    let words = |v: &Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|w| w.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let steps = input
        .get("steps")
        .and_then(Value::as_array)
        .map(|s| s.iter().map(|step| words(&step["argv"])).collect())
        .unwrap_or_default();
    CallKindInput {
        tool: tool.to_string(),
        argv: input.get("argv").map(words).unwrap_or_default(),
        steps,
        cwd: input.get("cwd").and_then(Value::as_str).map(str::to_string),
        groups: groups
            .iter()
            .map(|g| CallGroup {
                key: g.id.clone(),
                kind: g.kind.id().to_string(),
                call: g.call.clone(),
            })
            .collect(),
    }
}

/// The decision a covered call runs under: what the order said, at least `notify`, with a notice naming the group and
/// how to end it. A granted secret and what the call reaches outside the roots stay as the order said.
fn covered(d: &Decision, g: &Group, tool: &str) -> Decision {
    let setting = format!(
        "{SETTING}{} (until it lapses, or `theseus grants end {}`)",
        g.words(),
        g.id
    );
    let rule = format!("{tool} — notify ({setting})");
    Decision {
        notify: Some(Notice {
            kind: "notify".into(),
            setting,
            rule: rule.clone(),
        }),
        granted: d.granted.clone(),
        outside: d.outside.clone(),
        ..Decision::new(Posture::Notify, rule)
    }
}

/// Whether the session carries the `injection` flag: no group covers its calls.
fn flagged(at: &At<'_>) -> bool {
    (at.labels)().is_some_and(|f| f.has(crate::content::Flag::Injection))
}

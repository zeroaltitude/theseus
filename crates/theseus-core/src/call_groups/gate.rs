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
    /// Nothing is asked, and `None` comes back, for a call that is not a program's, a command as root, a call some other layer already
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
        if tool.backend() != Backend::Job
            || tool.name() == crate::sudo::TOOL
            || d.posture == Posture::Approve
            || d.floor
        {
            return None;
        }
        if flagged(at) {
            return None;
        }
        let judge = self.judge.get()?;
        let now = theseus_protocol::now_unix_ms();
        let groups = self.call_groups.open(session, now);
        // What the call does, as the owner's card shows it: the plan's summary names each step and the directory it
        // runs in, resolved (a batch step's own included), and `command` as the line it runs; the call's environment
        // is said beside it (review r1). The group's own call is kept in exactly these words.
        let evidence = evidence(plan, input);
        let asked = CallKindInput {
            tool: tool.name().to_string(),
            argv: vec![evidence.clone()],
            steps: vec![],
            cwd: None,
            groups: groups_of(&groups),
        };
        let said = judge.judge_call_kind(session, asked).await?;
        let kind = said.groupable()?;
        // Read again after the judgment, which may take seconds: a group the owner ended or that lapsed meanwhile,
        // and a flag raised meanwhile, cover nothing (review r1).
        let standing = self
            .call_groups
            .open(session, theseus_protocol::now_unix_ms());
        let covering = standing
            .iter()
            .find(|g| groups.iter().any(|j| j.id == g.id) && said.belongs(&g.id, g.kind));
        if flagged(at) {
            return None;
        }
        if let Some(g) = covering {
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
            .offer(session, &call, kind, &evidence, &said.judgment);
        None
    }
}

/// The groups as the pack's state names them.
fn groups_of(groups: &[Group]) -> Vec<CallGroup> {
    groups
        .iter()
        .map(|g| CallGroup {
            key: g.id.clone(),
            kind: g.kind.id().to_string(),
            call: g.call.clone(),
        })
        .collect()
}

/// A program call as the gate judges it for a group, and as a group keeps its own call: one JSON object, so no two
/// different calls read alike (review r2). `runs` is the plan's summary, each step with the directory it runs in,
/// resolved; then the call's own `argv` or `command` or `steps` (each step's argv and directory) and `cwd`, as arrays and
/// strings with their boundaries; and `env`, its names and values as an object. Null fields are left out. The state
/// scrubs every secret value it knows.
pub(crate) fn evidence(plan: &Plan, input: &Value) -> String {
    let mut e = serde_json::Map::new();
    e.insert("runs".into(), Value::String(plan.summary.clone()));
    for k in ["argv", "command", "steps", "cwd", "env"] {
        if let Some(v) = input.get(k).filter(|v| !v.is_null()) {
            e.insert(k.into(), v.clone());
        }
    }
    Value::Object(e).to_string()
}

/// The steering line's input for a program call, read before its plan reaches the job: its argv (or `command`), or its
/// batch's steps, its directory, and the groups standing. Only the line reads it; a group reads [`evidence`].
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
    // `command` runs as `bash -c` (`proc.run`'s plan).
    let argv = match input.get("command").and_then(Value::as_str) {
        Some(line) => vec!["bash".to_string(), "-c".to_string(), line.to_string()],
        None => input.get("argv").map(words).unwrap_or_default(),
    };
    CallKindInput {
        tool: tool.to_string(),
        argv,
        steps,
        cwd: input.get("cwd").and_then(Value::as_str).map(str::to_string),
        groups: groups_of(groups),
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

#[cfg(test)]
mod tests {
    use serde_json::json;
    use theseus_tools::Plan;

    use super::evidence;

    fn plan() -> Plan {
        Plan {
            summary: "run `bash -c x` in /w".into(),
            ..Default::default()
        }
    }

    /// Two environments whose names and values joined by spaces read alike stay apart, and so do two argvs whose
    /// words joined read alike (review r2).
    #[test]
    fn calls_that_differ_never_read_alike() {
        let a = json!({"command": "x", "env": {"A": "x", "B": "echo B=gh pr merge 7"}});
        let b = json!({"command": "x", "env": {"A": "x B=echo", "B": "gh pr merge 7"}});
        assert_ne!(evidence(&plan(), &a), evidence(&plan(), &b));
        let a = json!({"argv": ["sh", "-c", "a b"]});
        let b = json!({"argv": ["sh", "-c a", "b"]});
        assert_ne!(evidence(&plan(), &a), evidence(&plan(), &b));
        let a = json!({"steps": [{"argv": ["gh", "pr", "comment"], "cwd": "/r1"}]});
        let b = json!({"steps": [{"argv": ["gh", "pr", "comment"], "cwd": "/r2"}]});
        assert_ne!(evidence(&plan(), &a), evidence(&plan(), &b));
        let v: serde_json::Value = serde_json::from_str(&evidence(&plan(), &a)).unwrap();
        assert_eq!(v["runs"], "run `bash -c x` in /w");
        assert!(v.get("env").is_none());
    }
}

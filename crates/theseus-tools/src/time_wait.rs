//! `time.wait` (the owner's amendment to #230, 2026-12-05: default safe tools for common looks): a bounded pause. It
//! is what `sleep N` was run in a shell for, as a tool that holds no job, no process and no card, and that a person's
//! message ends at once, as it ends a `job.wait`. Like the job tools, it plans here by its input alone and the core
//! runs it (it needs the turn's session, to hear a message that arrives behind it): `toolrun/time_wait.rs`.
//!
//! **Bounded.** It waits at most `[tools] job_wait_max_secs` (1,800 s by default), the longest one `job.wait` waits,
//! however long the call asks, and says so when it cut the ask; it never waits less than a second. `why` is what it
//! waits for, in a few words: it is the plan's summary, so the owner's card, the narrative and the ledger say what
//! the model was waiting for.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    parse, Access, AsyncRun, Backend, Plan, Resource, Retry, Tool, ToolClass, ToolCtx, ToolFailure,
};

/// The tool's canonical name, and its family (the core runs it by name).
pub const WAIT: &str = "time.wait";
pub const FAMILY: &str = "time";

/// The longest `why` kept in a summary, in characters.
pub const WHY_CHARS: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Args {
    pub secs: u64,
    #[serde(default)]
    pub why: Option<String>,
}

pub struct TimeWait;

impl Tool for TimeWait {
    fn name(&self) -> &'static str {
        WAIT
    }
    fn description(&self) -> &'static str {
        "Pause for `secs` seconds (at most the longest job_wait allows), then say how long it waited. A message \
         from the person ends it early. For `sleep`; to wait for a job, job_wait ends when the job does."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["secs"],
            "properties": {
                "secs": {"type": "integer", "minimum": 1, "description": "Seconds to wait."},
                "why": {"type": "string", "description": "What it waits for, in a few words: it is shown with the wait."}
            },
            "additionalProperties": false
        })
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn backend(&self) -> Backend {
        Backend::Async
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    /// Past the longest wait any config allows, and a margin: the same as `job.wait`'s.
    fn deadline(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs(
            crate::jobs::WAIT_SECS_MAX + 30,
        ))
    }
    /// The input alone: a wait names no path and touches nothing, so its plan reads the working directory, as
    /// every job tool's does.
    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let a: Args = parse(input)?;
        if a.secs == 0 {
            return Err("secs must be at least 1".into());
        }
        let summary = match a.why.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
            Some(w) => format!("wait {} s: {}", a.secs, ctx.cut.get().head(w, WHY_CHARS).0),
            None => format!("wait {} s", a.secs),
        };
        Ok(Plan {
            summary,
            resources: vec![Resource {
                path: ctx.cwd.clone(),
                access: Access::Read,
            }],
            ..Default::default()
        })
    }
    fn run_async(&self, _: &Value, _: &ToolCtx) -> AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "time.wait runs through its session's turn",
        ))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_is_a_read_that_plans_by_its_input_alone() {
        let d = tempfile::tempdir().unwrap();
        let c = ToolCtx::for_tests(d.path());
        let t = TimeWait;
        assert_eq!(
            (t.class(), t.retry(), t.backend()),
            (ToolClass::Read, Retry::SafeToRepeat, Backend::Async)
        );
        assert_eq!((t.wire_name().as_str(), t.family()), ("time_wait", FAMILY));
        let p = t.plan(&json!({"secs": 30}), &c).unwrap();
        assert_eq!(p.summary, "wait 30 s");
        assert_eq!(
            (p.resources[0].access, &p.resources[0].path),
            (Access::Read, &c.cwd)
        );
        let p = t
            .plan(&json!({"secs": 5, "why": "  the deploy to settle  "}), &c)
            .unwrap();
        assert_eq!(p.summary, "wait 5 s: the deploy to settle");
        let long = "w".repeat(500);
        let p = t.plan(&json!({"secs": 5, "why": long}), &c).unwrap();
        assert_eq!(p.summary.chars().count(), "wait 5 s: ".len() + WHY_CHARS);
        assert_eq!(
            t.plan(&json!({"secs": 5, "why": " "}), &c).unwrap().summary,
            "wait 5 s"
        );
        assert!(t.deadline().unwrap().as_secs() > crate::jobs::WAIT_SECS_MAX);
    }

    #[test]
    fn the_input_is_checked() {
        let d = tempfile::tempdir().unwrap();
        let c = ToolCtx::for_tests(d.path());
        for bad in [
            json!({}),
            json!({"secs": 0}),
            json!({"secs": -1}),
            json!({"secs": "5"}),
            json!({"secs": 5, "env": 1}),
            json!({"seconds": 5}),
        ] {
            assert!(TimeWait.plan(&bad, &c).is_err(), "{bad}");
        }
        let s = TimeWait.input_schema();
        assert_eq!(s["required"], json!(["secs"]));
        for k in ["oneOf", "anyOf", "allOf"] {
            assert!(s.get(k).is_none(), "{k}");
        }
        assert!(crate::default_registry().get("time.wait").is_some());
    }
}

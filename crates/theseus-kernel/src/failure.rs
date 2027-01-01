//! How a failed job failed, in one word, for its ledger row.
//!
//! A job's wrapper reports `Outcome::Failed` for a command that exited
//! non-zero (the command's own answer, like a `grep` that finds nothing) and
//! equally for a job that timed out, was stopped, was killed by a signal or
//! never started. The `action.failed` row carried only "failed", so the
//! nightly read could not tell them apart and filed every one under one
//! cause, `action.failed:wrapper`. The wrapper's completion detail holds the
//! facts; this reads them into a class the row keeps.

use serde_json::{json, Value};

use crate::types::{Completion, Outcome};

/// The class of a failed completion's detail; `None` when the detail names
/// none of them (an in-process call, a provider, an older wrapper).
pub fn classify(detail: Option<&Value>) -> Option<&'static str> {
    let d = detail?;
    let set = |k: &str| d.get(k).is_some_and(|v| !v.is_null());
    let flag = |k: &str| d.get(k).and_then(Value::as_bool).unwrap_or(false);
    if set("spawn_error") {
        Some("spawn")
    } else if flag("stopped") {
        Some("stopped")
    } else if flag("timed_out") {
        Some("timeout")
    } else if set("signal") {
        Some("signal")
    } else if set("exit_code") {
        Some("exit")
    } else if d.pointer("/sandbox/error").is_some() {
        // An L1 sandbox that did not start: the command never ran.
        Some("spawn")
    } else if d.pointer("/meta/refusal").and_then(Value::as_bool) == Some(true) {
        // An in-process tool's own "no" (`ToolFailure::refusal`): the answer
        // the model reads and changes its call by, as an exit is a job's.
        Some("refused")
    } else {
        None
    }
}

/// Stamp `failure` on the ledger row of a failed completion whose detail
/// names how it failed; any other row is left as it was.
pub fn stamp(data: &mut Value, c: &Completion) {
    if c.outcome != Outcome::Failed {
        return;
    }
    if let Some(f) = classify(c.detail.as_ref()) {
        data["failure"] = json!(f);
    }
    // The program a job ran, which its wrapper named: a test runner's exit is read apart from a shell's.
    if let Some(p) = c.detail.as_ref().and_then(|d| d["program"].as_str()) {
        data["program"] = json!(p);
    }
    if let Some(why) = error_of(c.detail.as_ref()) {
        data["detail"] = json!({ "error": why });
    }
}

/// A job's completion detail as its wrapper begins it: the program it runs, where that has a plain name.
pub fn begun(argv: &[String]) -> Value {
    program(argv).map_or_else(|| json!({}), |p| json!({ "program": p }))
}

/// The name of the program `argv` runs, without its folder: a short plain token, or nothing. It goes into rows that
/// are read without the call's own words, so no argument and no other text is ever part of it.
fn program(argv: &[String]) -> Option<&str> {
    let name = argv.first()?.rsplit('/').next()?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "._+-".contains(c);
    (!name.is_empty() && name.len() <= 32 && name.chars().all(plain)).then_some(name)
}

/// The most of a failure's words a row keeps.
const ERROR_MAX: usize = 500;

/// The words a failed completion's detail gives for why it failed
/// (`detail.error`), cut to [`ERROR_MAX`] characters; `None` when it gave
/// none. Without them the row said only "failed after N ms", and the item
/// filed for it could not tell a patch that did not apply from a fault.
fn error_of(detail: Option<&Value>) -> Option<String> {
    let s = detail?.get("error")?.as_str()?.trim();
    (!s.is_empty()).then(|| s.chars().take(ERROR_MAX).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_non_zero_exit_is_an_exit_and_a_signal_is_a_signal() {
        let exit = json!({"exit_code": 1, "signal": null});
        assert_eq!(classify(Some(&exit)), Some("exit"));
        let sig = json!({"exit_code": null, "signal": 9});
        assert_eq!(classify(Some(&sig)), Some("signal"));
    }

    #[test]
    fn a_timeout_a_stop_and_a_spawn_failure_outrank_the_exit_they_leave() {
        let t = json!({"timed_out": true, "exit_code": null, "signal": 9});
        assert_eq!(classify(Some(&t)), Some("timeout"));
        // The limit a cut job records (issue 37) does not change its class, so the nightly read's cause
        // `action.failed:<producer>:timeout` is the one it was.
        let cut = json!({"timed_out": true, "limit_ms": 2000, "silent_ms": 2013, "exit_code": null, "signal": 9});
        assert_eq!(classify(Some(&cut)), Some("timeout"));
        let s = json!({"stopped": true, "signal": 15});
        assert_eq!(classify(Some(&s)), Some("stopped"));
        let p = json!({"spawn_error": "No such file"});
        assert_eq!(classify(Some(&p)), Some("spawn"));
        let l1 = json!({"sandbox": {"error": {"stage": "clone", "error": "EPERM"}}});
        assert_eq!(classify(Some(&l1)), Some("spawn"));
    }

    #[test]
    fn a_program_is_a_plain_name_and_goes_into_the_row() {
        let argv = |a: &str| [a.to_string(), "--secret-looking".into()];
        assert_eq!(program(&argv("/usr/bin/cargo")), Some("cargo"));
        assert_eq!(program(&argv("say these words")), None);
        assert_eq!(program(&argv(&"x".repeat(33))), None);
        assert_eq!(program(&[]), None);
        let c: Completion = serde_json::from_value(json!({
            "correlation_id": "c", "outcome": Outcome::Failed, "started_at_ms": 1, "finished_at_ms": 2,
            "producer": "wrapper", "detail": {"exit_code": 101, "program": "cargo"},
        }))
        .unwrap();
        let mut row = json!({});
        stamp(&mut row, &c);
        assert_eq!(row, json!({"failure": "exit", "program": "cargo"}));
    }

    #[test]
    fn a_detail_that_says_nothing_is_no_class() {
        assert_eq!(classify(None), None);
        assert_eq!(classify(Some(&json!({"bytes": 3}))), None);
    }
}

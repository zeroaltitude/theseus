//! The figures of Theseus's own last day, for the look at it: what failed and how often, what the owner corrected, what stands still
//! and what cost most. From the ledger, the landings and the tasks; no model is asked, and none of it leaves the machine but to the
//! model that reads it.

use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::Value;
use theseus_kernel::ExecState;
use theseus_protocol::today::one_line;
use theseus_protocol::LedgerKind;

use crate::external::{source, Source};
use crate::landing::book;
use crate::ledger::LedgerRow;
use crate::rpc::Core;
use crate::task_graph as graph;
use crate::toolrun::reversible::HELD_REASON;

/// What tells of a failure or a correction.
const KINDS: [LedgerKind; 16] = [
    LedgerKind::ActionFailed,
    LedgerKind::ActionOutcomeUnknown,
    LedgerKind::ToolInvalidInput,
    LedgerKind::TurnFailed,
    LedgerKind::ExecutionFailed,
    LedgerKind::JobWrapperLost,
    LedgerKind::ProviderError,
    LedgerKind::McpFailed,
    LedgerKind::LspFailed,
    LedgerKind::PromiseUnkept,
    LedgerKind::TaskEnded,
    LedgerKind::SelfRootInstall,
    LedgerKind::RouteCorrected,
    LedgerKind::JudgeLabel,
    LedgerKind::InitiativeRated,
    LedgerKind::ConfigUndone,
];
/// How many lines of each, and how long one is.
const LINES: usize = 30;
const COSTS: usize = 6;
const LONG: usize = 240;
/// Work that waits for longer stands still.
const STILL_MS: u64 = 2 * 86_400_000;

/// What a row says of why, in one line.
fn why(d: &Value) -> String {
    let said = [
        "/reason",
        "/why",
        "/detail/error",
        "/error",
        "/label",
        "/to",
        "/how",
    ];
    let first = said.iter().find_map(|p| d.pointer(p)?.as_str());
    one_line(first.unwrap_or_default(), LONG)
}

/// What the harness itself says of how a call ended, in fixed words: the exit status, the program, and for an unknown
/// outcome why nothing could tell it. Safe to show whoever's words the rest of the row holds.
fn code(d: &Value) -> String {
    let exit = d["exit_code"].as_i64().map(|c| c.to_string());
    let program = d["program"].as_str().map(str::to_string);
    let lost = d["producer"]
        .as_str()
        .and_then(|p| p.strip_prefix("reconciler:"))
        .filter(|r| {
            r.len() <= 40
                && r.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_:".contains(c))
        })
        .map(str::to_string);
    let all: Vec<String> = [exit, program, lost].into_iter().flatten().collect();
    all.join(" ")
}

/// A kind that is written of what went well too counts only where it did not.
fn counts(r: &LedgerRow) -> bool {
    let is = |k: &str, v: &str| r.data[k].as_str() == Some(v);
    match LedgerKind::parse(&r.kind) {
        Some(LedgerKind::TaskEnded) => !is("state", "complete"),
        Some(LedgerKind::SelfRootInstall) => is("step", "failed") || is("step", "rolled_back"),
        // The system's own labels are no word of his.
        Some(LedgerKind::JudgeLabel) => is("source", "operator"),
        // A reversibility hold writes this kind too, and is the gate at work, not a bad input.
        Some(LedgerKind::ToolInvalidInput) => {
            !(r.data["reason"].as_str()).is_some_and(|s| s.starts_with(&format!("{HELD_REASON}: ")))
        }
        _ => true,
    }
}

pub(super) fn figures(core: &Core, since: u64, now: u64) -> Result<String> {
    // By what they are: how many, and the last one's words.
    let mut seen: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for kind in KINDS {
        for r in core.ledger_rows(kind, None, Some(since), Some(now))? {
            if !counts(&r) {
                continue;
            }
            let d = &r.data;
            let call = || {
                let a = core.kernel.action(d["correlation_id"].as_str()?).ok()??;
                Some(a.tool)
            };
            let tool = d["tool"].as_str().map(str::to_string).or_else(call);
            let (tool, how) = (tool.unwrap_or_default(), d["failure"].as_str());
            // Whose words they are is the tool's to say: what a server, a page or a mail answered is counted, and not repeated.
            let others = match kind {
                LedgerKind::McpFailed => true,
                LedgerKind::ActionFailed
                | LedgerKind::ActionOutcomeUnknown
                | LedgerKind::ToolInvalidInput => {
                    !matches!(source(&tool), Some(Source::Owner | Source::Theseus))
                }
                _ => false,
            };
            let why = match others {
                true => "(others' words, left out; the ledger look quotes them)".to_string(),
                false => why(d),
            };
            // Two that differ in a number are one.
            let alike: String = (why.chars().filter(|c| !c.is_ascii_digit()).take(60)).collect();
            let mut what = [kind.as_str(), &tool, how.unwrap_or_default()].join(" ");
            what.truncate(what.trim_end().len());
            let code = code(d);
            if !code.is_empty() {
                what = format!("{what} {code}");
            }
            let one = seen.entry(format!("{what}|{alike}")).or_default();
            *one = (one.0 + 1, format!("{what}: {why}"));
        }
    }
    let mut seen: Vec<(usize, String)> = seen.into_values().collect();
    seen.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let mut out = String::from("## What failed, and what the owner corrected\n");
    for (n, what) in seen.iter().take(LINES) {
        out.push_str(&format!("- {n} times {what}\n"));
    }
    if seen.len() > LINES {
        out.push_str(&format!(
            "- and {} kinds more, each less often\n",
            seen.len() - LINES
        ));
    }
    out.push_str("\n## Finished work that did not go live\n");
    for l in book::read(&core.store)?
        .iter()
        .filter(|l| l.ended_ms > since)
    {
        if let book::Step::Stopped(why) | book::Step::NotLive(why) = &l.step {
            out.push_str(&format!("- {}: {}\n", l.title, one_line(why, LONG)));
        }
    }
    let title = |s: &str| {
        let t = graph::get(&core.store, &graph::of_session(s)).ok()??;
        Some(t.title)
    };
    out.push_str("\n## Work that has stood still for two days or more\n");
    for e in core.kernel.tasks(None)? {
        let still = matches!(e.state, ExecState::Blocked | ExecState::Waiting);
        // What waits for a time of its own does not.
        let timed = e.wakes.iter().any(|w| w.due_at_ms > now);
        if still && !timed && now.saturating_sub(e.updated_at_ms) > STILL_MS {
            let t = title(&e.session_id).unwrap_or_default();
            out.push_str(&format!("- {}\n", one_line(&t, LONG)));
        }
    }
    let mut ended: Vec<(f64, String)> = vec![];
    for r in core.ledger_rows(LedgerKind::TaskEnded, None, Some(since), Some(now))? {
        let e = (r.data["task"].as_str()).map(|id| core.kernel.execution(id));
        if let Some(e) = e.transpose()?.flatten() {
            let t = title(&e.session_id).unwrap_or_default();
            ended.push((
                r.data["spent_usd"].as_f64().unwrap_or(0.0),
                one_line(&t, LONG),
            ));
        }
    }
    ended.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.push_str("\n## The tasks that cost most\n");
    for (usd, t) in ended.iter().take(COSTS) {
        out.push_str(&format!("- ${usd:.2} {t}\n"));
    }
    Ok(out)
}

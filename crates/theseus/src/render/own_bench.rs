//! `theseus model replay` in words (theseus-pw1q.12): pure functions of the
//! daemon's answer.

use theseus_protocol::own_bench::TurnReplayResult;

use super::postmortem::usd;

/// A replay: both replies side by side, and the price.
pub fn replay_lines(r: &TurnReplayResult) -> Vec<String> {
    let mut out = vec![format!(
        "Turn {} replayed on {} ({}{}) in {} ms, {}; the request was the original byte for byte ({}).",
        r.turn,
        r.profile,
        r.replay.model,
        r.effort
            .as_deref()
            .map(|e| format!(", {e}"))
            .unwrap_or_default(),
        r.elapsed_ms,
        usd(r.cost_usd),
        &r.request_digest[..r.request_digest.len().min(12)],
    )];
    let side = |name: &str, x: &theseus_protocol::own_bench::ReplayReply| {
        let calls = if x.tool_calls.is_empty() {
            String::new()
        } else {
            format!(" [asked to call: {}]", x.tool_calls.join(", "))
        };
        format!(
            "  {name} ({}, {} out, {}): {}{calls}",
            x.model,
            x.output_tokens,
            usd(x.cost_usd),
            x.text.trim().replace('\n', " ")
        )
    };
    out.push(side("original", &r.original));
    out.push(side("replay  ", &r.replay));
    if let Some(w) = &r.whole {
        out.extend(whole_lines(w));
    }
    out
}

/// What a whole-turn replay did beyond its reply.
fn whole_lines(w: &theseus_protocol::own_bench::WholeReplay) -> Vec<String> {
    let mut out = Vec::new();
    out.push(format!(
        "  whole turn: {} model calls{}; {}",
        w.loops,
        w.capped
            .as_deref()
            .map(|c| format!(" (stopped at its {c} cap)"))
            .unwrap_or_default(),
        if w.calls.is_empty() {
            "no tool calls".to_string()
        } else {
            w.calls
                .iter()
                .map(|c| match (c.exit, &c.why) {
                    (Some(e), _) => format!("{} {} (exit {e})", c.tool, c.how),
                    (None, Some(why)) => format!("{} {}: {why}", c.tool, c.how),
                    (None, None) => format!("{} {}", c.tool, c.how),
                })
                .collect::<Vec<_>>()
                .join(", ")
        }
    ));
    let paths = |p: &[String]| {
        if p.is_empty() {
            "none".to_string()
        } else {
            p.join(", ")
        }
    };
    let word = |b: bool| if b { "same" } else { "differ" };
    out.push(format!(
        "  paths changed: {} (original: {}); tests {}; paths {}; exit codes {}.",
        paths(&w.changed),
        paths(&w.original_changed),
        w.same.tests.map_or("not run on either side", word),
        word(w.same.files),
        word(w.same.exits),
    ));
    for (name, runs) in [("original", &w.original_tests), ("replay", &w.tests)] {
        for t in runs {
            out.push(format!(
                "  {name} test run: {} -> {}",
                t.argv.join(" "),
                t.exit
                    .map_or("no exit".to_string(), |e| format!("exit {e}"))
            ));
        }
    }
    for c in &w.caveats {
        out.push(format!("  caveat: {c}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::own_bench::{TestRun, WholeCall, WholeReplay, WholeSame};

    /// A whole replay says what ran, what was stubbed, and the facts.
    #[test]
    fn a_whole_replay_is_worded() {
        let w = WholeReplay {
            loops: 3,
            capped: Some("loops".into()),
            calls: vec![
                WholeCall {
                    tool: "fs_edit".into(),
                    how: "ran".into(),
                    ..Default::default()
                },
                WholeCall {
                    tool: "proc_run".into(),
                    how: "ran".into(),
                    exit: Some(0),
                    ..Default::default()
                },
                WholeCall {
                    tool: "wake_at".into(),
                    how: "stub".into(),
                    ..Default::default()
                },
            ],
            changed: vec!["a.rs".into()],
            original_changed: vec!["a.rs".into()],
            tests: vec![TestRun {
                argv: vec!["cargo".into(), "test".into()],
                exit: Some(0),
            }],
            original_tests: vec![TestRun {
                argv: vec!["cargo".into(), "test".into()],
                exit: Some(101),
            }],
            same: WholeSame {
                tests: Some(false),
                files: true,
                exits: false,
            },
            caveats: vec!["2 programs ran".into()],
            ..WholeReplay::default()
        };
        let got = whole_lines(&w);
        assert_eq!(
            got,
            [
                "  whole turn: 3 model calls (stopped at its loops cap); fs_edit ran, proc_run ran (exit 0), wake_at stub",
                "  paths changed: a.rs (original: a.rs); tests differ; paths same; exit codes differ.",
                "  original test run: cargo test -> exit 101",
                "  replay test run: cargo test -> exit 0",
                "  caveat: 2 programs ran",
            ]
        );
    }
}

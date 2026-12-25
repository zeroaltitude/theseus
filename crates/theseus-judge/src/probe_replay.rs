//! `jev-probe --replay FILE` (issue 101, part 2; `docs/design/judge-focus.md`): one pack asked about each builder
//! input of a JSON-lines file (`{"id": …, "input": {…}}`, as `theseus-sim judge-input-replay` writes them), one call
//! each, in order. It prints one JSON line per input with NUMBERS ONLY: the id, the `model` choice, its confidence
//! and band, every option's probability, the call's cost, and then a summary line. The inputs hold a person's words
//! and are never printed. `--replay-max-usd` stops before a call that could pass the cap (what was spent plus the
//! call's own reserve), and says where it stopped.
//!
//! The probe holds no vault values, so it scrubs nothing itself (`NoScrub`): its input must already be scrubbed by
//! whoever wrote it. `theseus-sim judge-input-replay` scrubs every text it reads from a store with the daemon's
//! own exact-value scrubber over the config's resolved secrets, and refuses to run without them.

use std::io::BufRead;
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};

use crate::breaker::BreakerConfig;
use crate::builders::{prepare, InboundInput, Input};
use crate::client::{JevClient, Urgency};
use crate::judge::{Ask, DecisionPoint, JevJudge, Judge, Mode, Outcome};
use crate::pack::{by_name, Pack};
use crate::price;
use crate::state::NoScrub;

/// The pack `--pack` names, from `--replay-pack-file` when given (a retired or candidate version), else embedded.
pub(crate) fn pack_of(name: &str, file: Option<&std::path::Path>) -> Result<Arc<Pack>> {
    match file {
        Some(p) => {
            let text =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            let pack = Pack::parse(&text).map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?;
            if pack.name() != name {
                bail!("{} holds {}, not {name}", p.display(), pack.name());
            }
            Ok(Arc::new(pack))
        }
        None => by_name(name).with_context(|| format!("no embedded pack {name}")),
    }
}

/// `--dump-route-cases`: the cases file at `path`, read for `pack`, one `{"id", "input"}` line each on stdout.
pub(crate) fn dump_route_cases(pack: &Pack, path: &std::path::Path) -> Result<()> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let set = crate::route_cases::CaseSet::parse(&text, pack).map_err(|e| anyhow::anyhow!(e))?;
    for c in &set.cases {
        println!(
            "{}",
            json!({"id": c.id, "input": crate::route_cases::input(c)})
        );
    }
    Ok(())
}

/// The run: every line of `path`, asked of `pack`, numbers printed.
pub(crate) async fn replay(
    client: JevClient,
    pack: Arc<Pack>,
    path: &std::path::Path,
    cap_usd: Option<f64>,
) -> Result<()> {
    let cap = cap_usd.map(price::usd_to_micros);
    let file = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let judge = JevJudge::new(client, price::builtin(), BreakerConfig::default());
    let (mut spent, mut asked, mut failed) = (0u64, 0u64, 0u64);
    for (n, line) in std::io::BufReader::new(file).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line).with_context(|| format!("line {}", n + 1))?;
        let id = v["id"].as_str().unwrap_or_default().to_string();
        // focus.v1's own input (issue 115), else the inbound input every route-family pack reads.
        let input = match pack.builder {
            crate::pack::Builder::Focus => Input::Focus(
                serde_json::from_value(v["input"].clone())
                    .with_context(|| format!("line {}: the focus input", n + 1))?,
            ),
            // A people pack's own input (issue 117's measurement): one candidate and the held people.
            // tools.v1's own input (issue 137's measurement): a message and the place's tools.
            crate::pack::Builder::People
            | crate::pack::Builder::PeopleSeen
            | crate::pack::Builder::Tools => Input::parse(pack.builder, &v["input"].to_string())
                .with_context(|| format!("line {}: the people input", n + 1))?,
            _ => {
                let mut i = serde_json::from_value::<InboundInput>(v["input"].clone())
                    .with_context(|| format!("line {}: the input", n + 1))?;
                // A route version that reads the step up is shown it as the daemon shows it (issue 120).
                if crate::builders::reads_next_model_up(&pack) {
                    if let Some(f) = i.route.as_mut() {
                        f.step_up();
                    }
                }
                Input::Inbound(i)
            }
        };
        let prepared = prepare(&pack, &input, &NoScrub)?;
        let ask = Ask::new(
            pack.clone(),
            &prepared,
            Mode::Measured,
            json!({"probe": true}),
        );
        let need = judge
            .reserve_micros(std::slice::from_ref(&ask))
            .unwrap_or(0);
        if cap.is_some_and(|c| spent.saturating_add(need) > c) {
            println!(
                "{}",
                json!({"stopped": {"before_line": n + 1, "spent_micros": spent, "reserve_micros": need}})
            );
            break;
        }
        let js = judge
            .judge(DecisionPoint {
                asks: vec![ask],
                urgency: Urgency::Background,
            })
            .await;
        let Some(j) = js.into_iter().next() else {
            failed += 1;
            continue;
        };
        spent += j.cost_micros.unwrap_or(0);
        asked += 1;
        let model = j.answer("model");
        let out = match (&j.outcome, model) {
            (Outcome::Answered, Some(a)) => match &a.answer {
                crate::client::Answer::Choice {
                    choice,
                    confidence,
                    probabilities,
                    ..
                } => json!({
                    "id": id, "choice": choice, "confidence": confidence, "band": a.band.band,
                    "probabilities": probabilities, "cost_micros": j.cost_micros,
                    "tokens": j.state.tokens, "truncated": j.state.truncated,
                }),
                _ => json!({"id": id, "error": "not a choice"}),
            },
            // A pack with no `model` question (focus.v1, issue 115): every choice it answered.
            (Outcome::Answered, None) => json!({
                "id": id, "answers": choices(&j), "cost_micros": j.cost_micros,
                "tokens": j.state.tokens, "truncated": j.state.truncated,
            }),
            _ => {
                failed += 1;
                json!({"id": id, "error": "no answer"})
            }
        };
        println!("{out}");
    }
    println!(
        "{}",
        json!({"summary": {"asked": asked, "failed": failed, "spent_micros": spent, "pack": pack.name()}})
    );
    Ok(())
}

/// Every choice a judgment answered, by question: the choice, its confidence and band, and every option's
/// probability; and every Noul's probability and band (a people pack's, issue 117) (ids and numbers only).
fn choices(j: &crate::judge::Judgment) -> Value {
    let mut out = serde_json::Map::new();
    for a in &j.answers {
        match &a.answer {
            crate::client::Answer::Choice {
                choice,
                confidence,
                probabilities,
                ..
            } => {
                out.insert(
                    a.question.clone(),
                    json!({"choice": choice, "confidence": confidence, "band": a.band.band, "probabilities": probabilities}),
                );
            }
            crate::client::Answer::Noul { noul } => {
                out.insert(
                    a.question.clone(),
                    json!({"noul": noul, "band": a.band.band}),
                );
            }
            _ => {}
        }
    }
    Value::Object(out)
}

//! `theseus-sim judge-focus-marks` (issue 115; `docs/design/judge-focus.md`, section 8): the route inputs of a
//! replay, marked by the daemon's own rule (`theseus_judge::builders::focus_marks`) from `focus.v1`'s recorded
//! answers. It reads `judge-input-replay`'s `new.jsonl` and `topics.jsonl` and the `jev-probe --replay --pack
//! focus.v1` output for the same ids, and writes `marked.jsonl`: one `{"id", "input"}` line for each message the
//! focus judgment answered, the input carrying its marks when the rule gives any and none when it does not (as the
//! live path builds it). What it prints is counts only. Its output holds the owner's words: a working file.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{json, Value};
use theseus_judge::builders::{focus_marks, FocusAnswer, InboundInput};

pub struct Opts {
    pub replay: PathBuf,
    pub focus: PathBuf,
    pub out: PathBuf,
}

fn lines(p: &Path) -> Result<Vec<Value>> {
    let f = std::fs::File::open(p).with_context(|| format!("reading {}", p.display()))?;
    std::io::BufReader::new(f)
        .lines()
        .filter(|l| l.as_ref().map_or(true, |l| !l.trim().is_empty()))
        .map(|l| Ok(serde_json::from_str(&l?)?))
        .collect()
}

/// Whether a band reaches its question's confirm bar.
fn sure(band: &Value) -> bool {
    matches!(band.as_str(), Some("confirm" | "act"))
}

/// The focus answer of one probe output line, as the marks read it.
pub fn answer_of(line: &Value) -> Option<(String, bool, Option<String>)> {
    let a = &line["answers"];
    let focus = a["focus"]["choice"].as_str()?.to_string();
    let resumed = a["resumed"]["choice"]
        .as_str()
        .filter(|c| *c != "none_listed" && sure(&a["resumed"]["band"]))
        .map(str::to_string);
    Some((focus, sure(&a["focus"]["band"]), resumed))
}

fn ids(v: &Value) -> Vec<Vec<String>> {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    x.as_array()
                        .map(|t| {
                            t.iter()
                                .filter_map(|s| s.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn main(o: Opts) -> Result<()> {
    if o.out.exists() {
        anyhow::bail!("{} exists: refusing to overwrite", o.out.display());
    }
    let inputs: BTreeMap<String, Value> = lines(&o.replay.join("new.jsonl"))?
        .into_iter()
        .filter_map(|l| Some((l["id"].as_str()?.to_string(), l["input"].clone())))
        .collect();
    let topics: BTreeMap<String, Value> = lines(&o.replay.join("topics.jsonl"))?
        .into_iter()
        .filter_map(|l| Some((l["id"].as_str()?.to_string(), l)))
        .collect();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&o.out)?);
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for line in lines(&o.focus)? {
        let Some(id) = line["id"].as_str() else {
            continue;
        };
        let (Some(input), Some(t), Some((focus, is_sure, resumed))) =
            (inputs.get(id), topics.get(id), answer_of(&line))
        else {
            *counts.entry("unanswered".into()).or_default() += 1;
            continue;
        };
        let mut input: InboundInput = serde_json::from_value(input.clone())?;
        let a = FocusAnswer {
            focus: &focus,
            sure: is_sure,
            resumed: resumed.as_deref(),
        };
        let marks = focus_marks(&a, &ids(&t["here"]), &ids(&t["everywhere"]));
        let key = match (&marks, is_sure) {
            (Some(_), _) => format!("marked_{focus}"),
            (None, false) => "unmarked_unsure".to_string(),
            (None, true) => format!("unmarked_{focus}"),
        };
        *counts.entry(key).or_default() += 1;
        input.focus = marks.map(Box::new);
        writeln!(out, "{}", json!({"id": id, "input": input}))?;
    }
    out.flush()?;
    println!("{}", serde_json::to_string(&counts)?);
    eprintln!(
        "judge-focus-marks: wrote {} (a working file; delete after use)",
        o.out.display()
    );
    Ok(())
}

//! `theseus-sim judge-input-replay` (issue 101, part 2; `docs/design/judge-focus.md`): the recorded route judgments
//! of a COPY of a store, each with the state it was asked on and the state the new inbound builder would ask it on
//! (HERE and EVERYWHERE, the previous message and the last reply from HERE alone), as of that message.
//!
//! For every `judge.call` row of `--pack` (the route pack that acted, `route.v14`) in the last `--days` days before
//! the store's newest such row:
//! - its stored state (the blob its row names), read back into the builder's input. The input is rebuilt from the
//!   state's own fields, so a field the builder clipped stays clipped; whether the rebuilt input gives the stored
//!   bytes again is counted (`sha_match`), never assumed;
//! - HERE and EVERYWHERE as of the message, from the view's own reader (`view::select::glance`) through a timeline
//!   that pages from the judged turn (`At::before`), at the message's place (its mark's, or the turn's exchange's; a
//!   task's turn at the task's own place), with an unscoped gate (a self-loop reviewer's narrower scope is not
//!   applied here, and is said so in the report);
//! - `judge::inbound::focus` over the rebuilt input, the same function the daemon runs.
//!
//! It writes five files into `--out` (a directory it creates 0700): `old.jsonl` and `new.jsonl`, one
//! `{"id", "input"}` line per judgment for `jev-probe --replay`, and `meta.jsonl`, the recorded answer and what
//! differs, in numbers. For a person's own message (issue 115), also `focus.jsonl` (its `focus.v1` input as of the
//! message, through the daemon's own topic reader, `judge::focus::topics_of`) and `topics.jsonl` (each HERE and
//! EVERYWHERE exchange's topic ids), which `judge-focus-marks` reads. The two input files hold the owner's words: they are working files, never a report or a
//! fixture, and are deleted after the measurement. What it PRINTS is counts only.
//!
//! The store is opened as a store is (its recovery may write), so it must be a copy, never the daemon's own.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use theseus_core::store::Store;
use theseus_core::view::select::glance::{glance, At};
use theseus_core::view::timeline::Cursor;
use theseus_judge::builders::{
    route_state, FocusInput, InboundInput, Objective, PersonaInput, PreviousTurn, PricePeriod,
    RestrictedModels, RouteFacts, SwitchCost, EVERYWHERE_LINES, HERE_EXCHANGES,
};
use theseus_judge::state::NoScrub;

const DAY_MS: u64 = 86_400_000;

pub struct Opts {
    pub store: PathBuf,
    pub days: u64,
    pub pack: String,
    pub out: PathBuf,
    /// The config whose `[secrets]` the daemon resolves: every value is read (1Password with `op_token_file`,
    /// or the local `env:`/`file:` entry) and scrubbed out of every text this tool reads from the store, as the
    /// live path's `ScrubWith` does, before anything is written for `jev-probe`. No config, no run.
    pub config: PathBuf,
    pub op_token_file: PathBuf,
}

/// The daemon's own exact-value scrubber over the config's resolved secrets; any value that cannot be read
/// stops the run (fail closed: an unscrubbed copy never leaves for the judge).
fn scrubber(config: &Path, token_file: &Path) -> Result<theseus_core::scrub::Scrubber> {
    let text =
        std::fs::read_to_string(config).with_context(|| format!("reading {}", config.display()))?;
    let table: toml::Table = toml::from_str(&text).context("the config")?;
    let secrets = table
        .get("secrets")
        .and_then(|s| s.as_table())
        .cloned()
        .unwrap_or_default();
    let reader = theseus_core::secrets::OpReader::from_env(token_file.to_str())?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut values = Vec::new();
    for (name, v) in &secrets {
        let Some(reference) = v.as_str() else {
            continue;
        };
        let value = if let Some(var) = reference.strip_prefix("env:") {
            // Trimmed, and an empty one refused, as the daemon resolves a local entry (`secrets::local_value`).
            let v = std::env::var(var).unwrap_or_default().trim().to_string();
            if v.is_empty() {
                bail!("[secrets] {name}: env unset or empty");
            }
            v
        } else if let Some(path) = reference.strip_prefix("file:") {
            let path = theseus_core::config::expand(path);
            std::fs::read_to_string(&path)
                .with_context(|| format!("[secrets] {name}: file not read"))?
                .trim()
                .to_string()
        } else {
            let r = theseus_core::secrets::SecretRef::parse(reference)?;
            rt.block_on(reader.read(&r))
                .with_context(|| format!("[secrets] {name}: not read"))?
                .expose()
                .to_string()
        };
        if !value.is_empty() {
            values.push((value, name.clone()));
        }
    }
    if values.is_empty() {
        bail!("the config's [secrets] gave no value to scrub: refusing to write unscrubbed copies");
    }
    Ok(theseus_core::scrub::Scrubber::with_values(values))
}

/// Every text the replay read from the store into `input` (HERE, EVERYWHERE and the two fields from HERE),
/// scrubbed; the number of values replaced.
fn scrub_new(input: &mut InboundInput, s: &theseus_core::scrub::Scrubber) -> u32 {
    let mut n = 0;
    let mut one = |t: &mut String| {
        let (out, k) = s.scrub(t);
        *t = out;
        n += k;
    };
    for t in [&mut input.previous_human_message, &mut input.last_reply]
        .into_iter()
        .flatten()
    {
        one(t);
    }
    if let Some(h) = input.here.as_mut() {
        for l in &mut h.lines {
            one(&mut l.said);
            if let Some(r) = l.reply.as_mut() {
                one(r);
            }
        }
    }
    for l in &mut input.everywhere {
        one(&mut l.said);
        if let Some(d) = l.did.as_mut() {
            one(d);
        }
    }
    n
}

/// The builder's input from a stored route-slice state: its own fields back into the input they came from.
pub fn input_of_state(v: &Value) -> Option<InboundInput> {
    let o = v.as_object()?;
    let s = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    let boxed = |k: &str| s(k).map(String::into_boxed_str);
    let facts = RouteFacts {
        price_period: match s("price_period").as_deref() {
            Some("peak") => PricePeriod::Peak,
            _ => PricePeriod::OffPeak,
        },
        restricted_models: RestrictedModels::Allowed,
        last_reply_model: boxed("last_reply_model"),
        task_models: o
            .get("task_models")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|m| m.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        est_tokens: o.get("est_tokens").and_then(Value::as_u64),
        current_model: boxed("current_model"),
        switch_cost: s("switch_cost").as_deref().and_then(SwitchCost::parse),
        cheaper_model: boxed("cheaper_model"),
        previous_turn: o.get("previous_turn").and_then(|p| {
            Some(Box::new(PreviousTurn {
                effort: p.get("effort")?.as_str()?.to_string(),
                failed: p.get("failed")?.as_bool()?,
            }))
        }),
        objective: s("objective").map(|t| Box::new(Objective(t))),
        next_model_up: None,
    };
    let personas = o
        .get("personas")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    Some(PersonaInput {
                        id: p.get("id")?.as_str()?.to_string(),
                        name: p.get("name")?.as_str()?.to_string(),
                        card: p.get("card")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(InboundInput {
        message: s("message").unwrap_or_default(),
        author: s("author").unwrap_or_default(),
        place_kind: s("place_kind").unwrap_or_default(),
        previous_human_message: s("previous_human_message"),
        last_reply: s("last_reply"),
        in_thread: o.get("in_thread").and_then(Value::as_bool).unwrap_or(false),
        personas,
        speaker: s("speaker"),
        categories: o
            .get("session_categories")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        route: Some(facts),
        ..InboundInput::default()
    })
}

/// When judgment `id` was minted: a `jdg_<uuid v7>` carries its millisecond in its first 48 bits, and the turn
/// mints the id before the point builds its state, so nothing written after it was in that state. The ledger row's
/// own time is later, by as long as the sink waited to write it (17 minutes for one checkpoint of 2026-12-05).
pub fn minted_ms(id: &str) -> Option<u64> {
    let hex = id.strip_prefix("jdg_")?;
    u64::from_str_radix(hex.get(..12)?, 16).ok()
}

/// The `model` answer a judgment row holds: its choice, confidence and every option's probability.
fn recorded(data: &Value) -> Option<Value> {
    let a = data["answers"]
        .as_array()?
        .iter()
        .find(|a| a["question"] == "model")?;
    Some(json!({
        "choice": a["answer"]["choice"],
        "confidence": a["answer"]["confidence"],
        "probabilities": a["answer"]["probabilities"],
        "band": a["band"]["band"],
    }))
}

/// Where the judged message was said, and by whom: its node's mark, else its turn's exchange; a task's turn at
/// the task's own place.
fn place_of(
    store: &Store,
    session: &str,
    node: &str,
    turn: &str,
) -> (Option<String>, Option<String>) {
    let marked = (!node.is_empty())
        .then(|| theseus_core::exchange::mark(store, node).ok().flatten())
        .flatten();
    let (place, person) = match marked {
        Some(m) => (Some(m.place.clone()), m.person()),
        None => match theseus_core::exchange::exchange(store, turn).ok().flatten() {
            Some(e) => (Some(e.place), e.person),
            None => (None, None),
        },
    };
    match theseus_core::task_graph::place::of_task_session(store, session) {
        Some(own) => (Some(own), person),
        // As the live path's anchor falls back (`view_gate::place_name`): the session's own place, its directory's
        // here (a binding's target is a mark's place already).
        None => (
            place.or_else(|| {
                let rec: Option<theseus_core::session::SessionRecord> =
                    store.get_session(session).ok().flatten();
                let dir = rec.and_then(|r| r.dir);
                Some(theseus_core::exchange::place_of(None, dir.as_deref()))
            }),
            person,
        ),
    }
}

/// The state a judgment row names, from its blob.
fn stored_state(store: &Store, d: &Value) -> Option<Value> {
    let digest = d["context"]["blob"]
        .as_str()
        .or_else(|| d["state"]["sha256"].as_str())
        .unwrap_or_default();
    store
        .blobs()
        .base64(digest)
        .and_then(|b| theseus_core::blobs::decode(&b).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// Whether `old` rebuilds the stored `state`'s bytes, and the names of the fields that differ when it does not.
fn rebuilds(old: &InboundInput, state: &Value, d: &Value) -> (bool, Vec<String>) {
    let cap = d["state"]["cap_tokens"].as_u64().unwrap_or(3000);
    let rebuilt = route_state(old, cap, &NoScrub).state;
    let sha_match = d["state"]["sha256"].as_str() == Some(rebuilt.sha256.as_str());
    let rv = rebuilt.value();
    let differs = state
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, v)| rv.get(k.as_str()) != Some(v))
                .map(|(k, _)| k.clone())
                .chain(
                    rv.as_object()
                        .into_iter()
                        .flat_map(|r| r.keys())
                        .filter(|k| !o.contains_key(*k))
                        .cloned(),
                )
                .collect()
        })
        .unwrap_or_default();
    (sha_match, differs)
}

/// HERE and EVERYWHERE as of the judgment's minting (`minted_ms`): what the live path saw at that moment (a
/// checkpoint sees what other places said while its turn ran), never a reply or summary written after it, through
/// the session's fork cut. `Ok(None)`: no place to read. `Err(why)`: excluded, and counted under `why`.
fn as_of(
    store: &Store,
    (session, turn, seen_at): (&str, &str, u64),
    place: Option<&str>,
    person: Option<&str>,
) -> std::result::Result<Option<theseus_core::view::select::glance::Glance>, &'static str> {
    let Some(place) = place.filter(|p| *p != "unknown") else {
        return Ok(None);
    };
    let a = At {
        place,
        person,
        turn: Some(turn),
        before: Some(Cursor {
            at_ms: seen_at,
            turn_id: turn.to_string(),
        }),
        now_ms: seen_at,
        here: HERE_EXCHANGES,
        everywhere: EVERYWHERE_LINES,
    };
    let cut =
        theseus_core::fork::cut::Cut::of(store, session).map_err(|_| "cut_unread_excluded")?;
    let sessions = theseus_core::view::select::glance::Sessions::with_cut(cut);
    let gate = theseus_core::view::permit::Permit::unscoped();
    // A place whose `/new` mark postdates the message: its HERE then is not known. Excluded and counted, never
    // replayed as a first message.
    glance(store, &gate, &sessions, &a)
        .map(Some)
        .map_err(|_| "excluded_mark_after_message")
}

/// One judgment's numbers for the meta file.
struct Row<'a> {
    id: &'a str,
    at: u64,
    session: &'a str,
    node: &'a str,
    rec: Value,
    sha_match: bool,
    differs: Vec<String>,
}

type Out = std::io::BufWriter<std::fs::File>;

/// One judgment's two inputs and its numbers-only meta line.
fn write_row(
    (old_f, new_f, meta_f): &mut (&mut Out, &mut Out, &mut Out),
    r: &Row<'_>,
    (old, new): (&InboundInput, &InboundInput),
    read: Option<&theseus_core::view::select::glance::Glance>,
) -> Result<()> {
    let here_n = read.map_or(0, |g| g.here.len());
    let every_n = read.map_or(0, |g| g.everywhere.len());
    writeln!(old_f, "{}", json!({"id": r.id, "input": old}))?;
    writeln!(new_f, "{}", json!({"id": r.id, "input": new}))?;
    writeln!(
        meta_f,
        "{}",
        json!({
            "id": r.id, "at_ms": r.at, "session": r.session, "place_kind": old.place_kind,
            "source": if r.node.is_empty() { "no node (a checkpoint, brief or wake)" } else { "message" },
            "recorded": r.rec, "sha_match": r.sha_match, "differs": r.differs, "here": here_n, "everywhere": every_n,
            "prev_same": old.previous_human_message == new.previous_human_message,
            "last_same": old.last_reply == new.last_reply,
            "had_prev": old.previous_human_message.is_some(), "has_prev": new.previous_human_message.is_some(),
            "had_last": old.last_reply.is_some(), "has_last": new.last_reply.is_some(),
        })
    )?;
    Ok(())
}

/// A judgment's recorded `model` answer, its stored state, and the input read back from it; `Err(why)`: left out,
/// counted under `why`. A background job's route ask builds its own input (`builders::job_input`) and never read a
/// transcript: not a person's turn, and not this replay's.
fn old_of(
    store: &Store,
    d: &Value,
) -> std::result::Result<(Value, Value, InboundInput), &'static str> {
    let rec = recorded(d).ok_or("no_model_answer")?;
    let state = stored_state(store, d).ok_or("state_missing")?;
    let old = input_of_state(&state).ok_or("state_unread")?;
    if old.place_kind == "job" {
        return Err("job_asks_skipped");
    }
    Ok((rec, state, old))
}

/// The new output directory, made 0700 (it is refused if it exists), and its five files: `old.jsonl`, `new.jsonl`,
/// `meta.jsonl`, `focus.jsonl` and `topics.jsonl`, in that order.
fn out_files(dir: &Path) -> Result<[Out; 5]> {
    if dir.exists() {
        bail!("{} exists: refusing to overwrite", dir.display());
    }
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let file = |n: &str| -> Result<Out> {
        Ok(std::io::BufWriter::new(std::fs::File::create(dir.join(n))?))
    };
    Ok([
        file("old.jsonl")?,
        file("new.jsonl")?,
        file("meta.jsonl")?,
        file("focus.jsonl")?,
        file("topics.jsonl")?,
    ])
}

pub fn run(o: Opts) -> Result<()> {
    let [mut old_f, mut new_f, mut meta_f, mut focus_f, mut topics_f] = out_files(&o.out)?;
    let scrub = scrubber(&o.config, &o.op_token_file)?;
    let store = Store::open(&o.store).with_context(|| format!("opening {}", o.store.display()))?;
    let rows = judge_rows(&store)?;
    let newest = rows.iter().map(|(at, _)| *at).max().unwrap_or(0);
    let since = newest.saturating_sub(o.days * DAY_MS);
    // The ontology as the store holds it now: the topics' names and the exchanges' filings (issue 115).
    let onto = theseus_core::ontology::Board::default().snapshot(&store)?;
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for (at, r) in rows.into_iter().filter(|(at, _)| *at >= since) {
        let d = &r["data"];
        if d["pack"] != o.pack.as_str() {
            continue;
        }
        *counts.entry("judgments").or_default() += 1;
        let (rec, state, old) = match old_of(&store, d) {
            Ok(x) => x,
            Err(why) => {
                *counts.entry(why).or_default() += 1;
                continue;
            }
        };
        let (sha_match, differs) = rebuilds(&old, &state, d);
        *counts
            .entry(if sha_match {
                "sha_match"
            } else {
                "sha_differs"
            })
            .or_default() += 1;
        let session = r["session_id"].as_str().unwrap_or_default();
        let turn = d["context"]["turn"].as_str().unwrap_or_default();
        let node = d["context"]["node"].as_str().unwrap_or_default();
        let (place, person) = place_of(&store, session, node, turn);
        let id = d["id"].as_str().unwrap_or_default();
        // As of the moment the judgment was minted; a row whose id carries no time is excluded and counted.
        let Some(seen_at) = minted_ms(id).filter(|m| *m <= at) else {
            *counts.entry("excluded_no_mint_time").or_default() += 1;
            continue;
        };
        let mut new = old.clone();
        let read = match as_of(
            &store,
            (session, turn, seen_at),
            place.as_deref(),
            person.as_deref(),
        ) {
            Ok(r) => r,
            Err(why) => {
                *counts.entry(why).or_default() += 1;
                continue;
            }
        };
        *counts
            .entry(if read.is_some() {
                "place_read"
            } else {
                "place_unread"
            })
            .or_default() += 1;
        theseus_core::judge::inbound::focus(&mut new, read.as_ref(), seen_at);
        *counts.entry("scrubbed_values").or_default() += u64::from(scrub_new(&mut new, &scrub));
        // A person's message (issue 115): its focus input as of the message, and each exchange's topics.
        let task = theseus_core::task_graph::place::of_task_session(&store, session).is_some();
        if let (Some(g), false, false) = (read.as_ref(), node.is_empty(), task) {
            write_focus(
                (&store, &onto, &scrub),
                (id, g, seen_at, &new),
                (&mut focus_f, &mut topics_f),
                &mut counts,
            )?;
        }
        let row = Row {
            id,
            at,
            session,
            node,
            rec,
            sha_match,
            differs,
        };
        write_row(
            &mut (&mut old_f, &mut new_f, &mut meta_f),
            &row,
            (&old, &new),
            read.as_ref(),
        )?;
    }
    for f in [
        &mut old_f,
        &mut new_f,
        &mut meta_f,
        &mut focus_f,
        &mut topics_f,
    ] {
        f.flush()?;
    }
    println!("{}", serde_json::to_string(&counts)?);
    Ok(())
}

/// A person's message's focus input as of the message (issue 115), through the daemon's own topic reader, scrubbed,
/// for `jev-probe --replay --pack focus.v1`; and each HERE and EVERYWHERE exchange's topic ids, for
/// `judge-focus-marks`.
fn write_focus(
    (store, onto, scrub): (
        &Store,
        &theseus_ontology::Ontology,
        &theseus_core::scrub::Scrubber,
    ),
    (id, g, seen_at, new): (
        &str,
        &theseus_core::view::select::glance::Glance,
        u64,
        &InboundInput,
    ),
    (focus_f, topics_f): (&mut Out, &mut Out),
    counts: &mut BTreeMap<&'static str, u64>,
) -> Result<()> {
    let t = theseus_core::judge::focus::topics_of(store, onto, g, seen_at);
    let mut topics = t.recent;
    for x in &mut topics {
        let (out, k) = scrub.scrub(&x.name);
        x.name = out;
        *counts.entry("scrubbed_values").or_default() += u64::from(k);
    }
    let fi = FocusInput {
        message: new.message.clone(),
        place_kind: new.place_kind.clone(),
        here: new.here.as_deref().cloned(),
        everywhere: new.everywhere.clone(),
        topics,
    };
    *counts.entry("focus_inputs").or_default() += 1;
    if t.here.iter().chain(&t.everywhere).any(|x| !x.is_empty()) {
        *counts.entry("focus_with_a_filed_exchange").or_default() += 1;
    }
    writeln!(focus_f, "{}", json!({"id": id, "input": fi}))?;
    writeln!(
        topics_f,
        "{}",
        json!({"id": id, "here": t.here, "everywhere": t.everywhere})
    )?;
    Ok(())
}

/// Every `judge.call` row, with its time, oldest first.
fn judge_rows(store: &Store) -> Result<Vec<(u64, Value)>> {
    use theseus_store::pages::ledger_kind;
    let tag = ledger_kind(theseus_protocol::LedgerKind::JudgeCall.as_str());
    let mut out = Vec::new();
    let mut before = None;
    loop {
        let page = theseus_store::Page {
            kind: theseus_store::kinds::LEDGER,
            tags: vec![tag.clone()],
            after: None,
            before,
            since_ms: None,
            until_ms: None,
            limit: 1000,
        };
        let Some(got) = store.ledger_page(&page)? else {
            bail!("the store keeps no page index for judge rows");
        };
        for r in &got.records {
            let v: Value = r.decode()?;
            let at = v["at_unix_ms"].as_u64().unwrap_or(0);
            out.push((at, v));
        }
        match (got.more, got.first) {
            (true, Some(first)) => before = Some(first),
            _ => break,
        }
    }
    out.sort_by_key(|(at, _)| *at);
    Ok(out)
}

/// For `main`: run and say where the files are.
pub fn main(o: Opts) -> Result<()> {
    let out = o.out.clone();
    run(o)?;
    eprintln!(
        "judge-input-replay: wrote {} (working files; delete after use)",
        show(&out)
    );
    Ok(())
}

fn show(p: &Path) -> String {
    p.display().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_judgment_ids_mint_time_is_its_uuid_v7_millisecond() {
        assert_eq!(
            super::minted_ms("jdg_01a249ecaeac73cf8c8098b7a6f2e94c"),
            Some(0x01a2_49ec_aeac)
        );
        assert_eq!(super::minted_ms("jdg_zz"), None);
        assert_eq!(super::minted_ms("call_01a249ecaeac"), None);
    }
}

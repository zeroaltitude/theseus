//! `look.classifications` (issue 118; `docs/design/judge-rubrics.md`, section 4): Jev's classifications as one thing,
//! by the moment in the loop each is bound to, and a search of their past judgments; and its writes (below).
//!
//! - **`stages`** (the default): for each lifecycle stage, its classifications: the version in place and its stored
//!   record, its mode and what acts on it, its questions with their kinds, categories and bars, and how many versions
//!   the store holds. `stage` and `classification` narrow it.
//! - **`show`**: one rubric whole, by its record id (`rb_route_14`) or its name (`route.v14`).
//! - **`search`**: past judgments, newest first, by any keys together; one line each.
//! - **`update`**, **`create`**, **`remove`**, **`place`**: the writes, in `classifications_change.rs`: a drafted
//!   version, a new classification asked in shadow, a retirement, and a move on the ladder, where making a version
//!   act, and turning off or loosening one that acts, is a card in the owner's DM that no tool answers.
//!
//! **Who may see what.** The look's wall is the owner's own turn in a private place (`look::refusal`), as the raw
//! history's is for a call's content (issue 110). The input sent to Jev is conversation content: it follows history's
//! erasure (a judgment whose node is erased shows none and is never matched by `text`), and the input of a
//! conversation whose data is marked private or sensitive is not shown or searched here (the page says so).
//!
//! **Bounded**: a search reads at most [`READ_MOST`] judgments a call and shows at most [`SHOW_MOST`]; the page says how
//! far back it read and gives `before` to go on. An input is cut at [`INPUT_CHARS`] characters.

use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Value};
use theseus_judge::pack::{self, Pack, STAGES};
use theseus_protocol::LedgerKind;

use crate::judge::rubrics;
use crate::ledger::LedgerRow;
use crate::Core;

/// Judgments one search reads at most.
pub const READ_MOST: usize = 5_000;
/// Judgments one search shows at most, and by default.
pub const SHOW_MOST: usize = 50;
pub const SHOW_DEFAULT: usize = 20;
/// Characters of one judgment's input shown.
pub const INPUT_CHARS: usize = 1_500;
/// Label rows read at most, to answer `label` and to show each judgment's; and a page of them.
const LABELS_MOST: usize = 100_000;
const LABEL_PAGE: usize = 1_000;
/// Judgments asked of the index a page.
const PAGE: usize = 200;

pub fn schema() -> Value {
    let s = |d: &str| json!({"type": "string", "description": d});
    json!({
        "type": "object",
        "properties": {
            "do": {"type": "string", "enum": ["stages", "show", "search", "update", "create", "remove", "place"]},
            "stage": s("one stage"),
            "classification": s("route, or one version: route.v14"),
            "rubric": s("a record id: rb_route_14"),
            "from": s("since: 2h, 3d or a UTC time"),
            "to": s("until, as from"),
            "channel": s("place kind: dm, discord_channel, cli, task_checkpoint"),
            "session": {"type": "string"},
            "turn": {"type": "string"},
            "call": {"type": "string"},
            "question": s("a question id: model"),
            "answer": s("its answer: opus; true or false"),
            "band": {"type": "string", "enum": ["act", "confirm", "escalate"]},
            "label": s("the owner's label, or * for any"),
            "text": s("words in the input sent to Jev"),
            "show_input": {"type": "boolean"},
            "before": {"type": "integer", "description": "the position a page ended at"},
            "limit": {"type": "integer", "description": "default 20, at most 50"},
            "toml": s("update, create: the new version's whole text"),
            "version": s("place: the version moved"),
            "move_to": {"type": "string", "enum": ["shadow", "canary", "live", "off"]},
            "share": {"type": "number", "description": "a canary's share"},
            "why": s("a line for the record and the card")
        },
        "additionalProperties": false
    })
}

/// What a call asks, checked whole before it runs.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    pub what: String,
    pub stage: Option<String>,
    pub classification: Option<String>,
    pub rubric: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub channel: Option<String>,
    pub session: Option<String>,
    pub turn: Option<String>,
    pub call: Option<String>,
    pub question: Option<String>,
    pub answer: Option<String>,
    pub band: Option<String>,
    pub label: Option<String>,
    pub text: Option<String>,
    pub show_input: bool,
    pub before: Option<u64>,
    pub limit: usize,
    /// The writes' (`classifications_change.rs`): a version's whole text, the version moved, where, its share, why.
    pub toml: Option<String>,
    pub version: Option<String>,
    pub move_to: Option<String>,
    pub share: Option<f64>,
    pub why: Option<String>,
}

/// The `do`s that write.
pub const WRITES: [&str; 4] = ["update", "create", "remove", "place"];

impl Ask {
    /// Whether this call writes.
    pub fn writes(&self) -> bool {
        WRITES.contains(&self.what.as_str())
    }
}

pub fn ask_of(input: &Value) -> Result<Ask, String> {
    let s = |k: &str| {
        input
            .get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let what = s("do").unwrap_or_else(|| "stages".into());
    if !["stages", "show", "search"].contains(&what.as_str()) && !WRITES.contains(&what.as_str()) {
        return Err(format!(
            "`do` is stages, show, search, update, create, remove or place, not {what:?}"
        ));
    }
    let stage = s("stage");
    if let Some(st) = &stage {
        if !STAGES.contains(&st.as_str()) {
            return Err(format!(
                "no stage {st:?}: the stages are {}",
                STAGES.join(", ")
            ));
        }
    }
    if let Some(b) = s("band") {
        if !["act", "confirm", "escalate"].contains(&b.as_str()) {
            return Err(format!("`band` is act, confirm or escalate, not {b:?}"));
        }
    }
    let ask = Ask {
        stage,
        classification: s("classification"),
        rubric: s("rubric"),
        from: s("from"),
        to: s("to"),
        channel: s("channel"),
        session: s("session"),
        turn: s("turn"),
        call: s("call"),
        question: s("question"),
        answer: s("answer"),
        band: s("band"),
        label: s("label"),
        text: s("text").map(|t| t.to_lowercase()),
        show_input: input
            .get("show_input")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        before: input.get("before").and_then(Value::as_u64),
        limit: input
            .get("limit")
            .and_then(Value::as_u64)
            .map_or(SHOW_DEFAULT, |n| usize::try_from(n).unwrap_or(SHOW_MOST))
            .clamp(1, SHOW_MOST),
        toml: input
            .get("toml")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
            .map(str::to_string),
        version: s("version"),
        move_to: s("move_to"),
        share: input.get("share").and_then(Value::as_f64),
        why: s("why"),
        what,
    };
    if ask.what == "show" && ask.rubric.is_none() && ask.classification.is_none() {
        return Err(
            "show names a `rubric` (rb_route_14) or a version (`classification`: route.v14)".into(),
        );
    }
    if ask.answer.is_some() && ask.question.is_none() {
        return Err("`answer` needs the `question` it answers".into());
    }
    Ok(ask)
}

impl Ask {
    pub fn summary(&self) -> String {
        match self.what.as_str() {
            "show" => format!(
                "show {}",
                self.rubric
                    .as_deref()
                    .or(self.classification.as_deref())
                    .unwrap_or("")
            ),
            "search" => "search past judgments".into(),
            "update" => format!(
                "write a new version of {}",
                self.classification.as_deref().unwrap_or("a classification")
            ),
            "create" => format!(
                "create a classification {}",
                self.stage.as_deref().unwrap_or("")
            ),
            "remove" => format!("remove {}", self.classification.as_deref().unwrap_or("")),
            "place" => format!(
                "move {} to {}",
                self.version
                    .as_deref()
                    .or(self.classification.as_deref())
                    .unwrap_or(""),
                self.move_to.as_deref().unwrap_or("?")
            ),
            _ => format!(
                "the classifications{}",
                self.stage
                    .as_deref()
                    .map(|s| format!(" at {s}"))
                    .unwrap_or_default()
            ),
        }
    }
}

/// The answer, read (or written) on the blocking pool. `asker` is the asking session (its own input is always its
/// own), `turn` the owner's turn that asks.
pub fn words(core: &Core, ask: &Ask, asker: &str, turn: &str) -> Result<String, String> {
    use super::classifications_change as change;
    match ask.what.as_str() {
        "show" => show(core, ask),
        "search" => search(core, ask, asker),
        "update" => change::update(core, ask, turn),
        "create" => change::create(core, ask),
        "remove" => change::remove(core, ask, turn),
        "place" => change::place(core, ask, turn),
        _ => stages(core, ask),
    }
    .map_err(|e| format!("{e:#}"))
}

fn id_of(name: &str) -> &str {
    name.rsplit_once(".v").map_or(name, |(id, _)| id)
}

fn kind_words(q: &pack::QuestionDef) -> String {
    let cats = match q.kind {
        theseus_judge::client::Kind::Choice => {
            let mut c: Vec<String> = q.options.iter().map(|o| o.id.clone()).collect();
            if let Some(src) = &q.options_from {
                c.push(format!(
                    "(+ {})",
                    serde_json::to_value(src)
                        .unwrap_or_default()
                        .as_str()
                        .unwrap_or("dynamic")
                ));
            }
            format!("choice [{}]", c.join(", "))
        }
        theseus_judge::client::Kind::Score => format!("score [{}]", q.levels.join(" < ")),
        theseus_judge::client::Kind::Noul => "yes/no (a probability)".into(),
    };
    format!(
        "{}: {cats}; act {:.2}, confirm {:.2}{}",
        q.id,
        q.thresholds.act,
        q.thresholds.confirm,
        if q.decides { "; decides" } else { "" }
    )
}

fn stages(core: &Core, ask: &Ask) -> anyhow::Result<String> {
    let packs = pack::embedded()
        .as_ref()
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let listed: HashMap<String, theseus_protocol::packs::PackInfo> = core
        .pack_list()
        .packs
        .into_iter()
        .map(|p| (p.pack.clone(), p))
        .collect();
    let stored = rubrics::read_all(&core.store)?;
    let learned = core.runner.judge.lineage().all(&core.store);
    let created = crate::judge::created::read(&core.store)?;
    // The version in place per classification: the wired one, else the newest embedded.
    let mut in_place: BTreeMap<String, &std::sync::Arc<Pack>> = BTreeMap::new();
    for p in packs.iter() {
        let wired = crate::judge::WIRED.iter().any(|(n, _)| *n == p.name());
        let e = in_place.entry(p.id.clone()).or_insert(p);
        let e_wired = crate::judge::WIRED.iter().any(|(n, _)| *n == e.name());
        if (wired && !e_wired) || (wired == e_wired && p.version > e.version) {
            *e = p;
        }
    }
    let want = ask.classification.as_deref().map(id_of);
    let mut out = String::from(
        "Jev's classifications by lifecycle stage (record: the stored rubric; mode: what this daemon does with it).\n",
    );
    for stage in STAGES {
        if ask.stage.as_deref().is_some_and(|s| s != stage) {
            continue;
        }
        let here: Vec<_> = in_place
            .iter()
            .filter(|(id, p)| p.point.stage() == stage && want.is_none_or(|w| w == id.as_str()))
            .collect();
        if here.is_empty() && !created.iter().any(|c| c.stage == stage) {
            continue;
        }
        out.push_str(&format!("\n## {stage}\n"));
        for (id, p) in here {
            let name = p.name();
            let s = stored.get(id.as_str());
            let record = s
                .and_then(|s| s.find(&name, &p.sha256))
                .map_or_else(|| "not yet stored".to_string(), |r| r.id.clone());
            let versions = s.map_or(0, |s| s.rubrics.len());
            let (mode, why) = listed.get(&name).map_or_else(
                || {
                    (
                        crate::judge::wired_mode(&name).as_str().to_string(),
                        "wired by this build".to_string(),
                    )
                },
                |i| (i.acts.clone(), i.why.clone()),
            );
            let action = serde_json::to_value(p.action).unwrap_or_default();
            out.push_str(&format!(
                "- {name} ({record}; {versions} stored versions): {mode} ({why}); action {}. {}\n",
                action.as_str().unwrap_or("none"),
                p.description
            ));
            for q in &p.questions {
                out.push_str(&format!("  - {}\n", kind_words(q)));
            }
            // Its learned and drafted versions, each where the ladder stands it (issue 118).
            let others: Vec<String> = learned
                .iter()
                .filter(|l| l.pack.id == id.as_str())
                .map(|l| {
                    let n = l.name();
                    let mode = listed.get(&n).map_or("off", |i| i.mode.as_str());
                    format!("{n} ({mode}, {})", l.proposal)
                })
                .collect();
            if !others.is_empty() {
                out.push_str(&format!("  - other versions: {}\n", others.join("; ")));
            }
        }
        created_lines(&mut out, &created, &stored, stage, want);
    }
    out.push_str(
        "\nSearch keys for past judgments: from, to, channel, session, turn, call, classification (or a version), rubric, \
         question and answer, band, label, text (the input sent to Jev).\n",
    );
    Ok(out)
}

/// The classifications created here at `stage` (issue 118): asked in shadow, acted on by nothing.
fn created_lines(
    out: &mut String,
    created: &[crate::judge::created::Creation],
    stored: &BTreeMap<String, rubrics::Stored>,
    stage: &str,
    want: Option<&str>,
) {
    for c in created
        .iter()
        .filter(|c| c.stage == stage && want.is_none_or(|w| w == c.classification))
    {
        let s = stored.get(&c.classification);
        let newest = s.and_then(|s| {
            s.rubrics
                .iter()
                .rev()
                .find(|r| r.source == crate::judge::created::CREATED)
        });
        let retired = s.is_some_and(crate::judge::created::retired);
        out.push_str(&format!(
            "- {} ({}; created here; {} stored versions): {}. Nothing acts on its answers.\n",
            newest.map_or_else(|| c.classification.clone(), |r| r.name.clone()),
            newest.map_or("no record", |r| r.id.as_str()),
            s.map_or(0, |s| s.rubrics.len()),
            if retired {
                "retired: asked no more"
            } else {
                "shadow: asked and recorded"
            },
        ));
        if !retired {
            if let Some(p) = newest.and_then(rubrics::Rubric::pack) {
                for q in &p.questions {
                    out.push_str(&format!("  - {}\n", kind_words(q)));
                }
            }
        }
    }
}

fn show(core: &Core, ask: &Ask) -> anyhow::Result<String> {
    let r = match (&ask.rubric, &ask.classification) {
        (Some(id), _) => {
            let class = id
                .strip_prefix("rb_")
                .and_then(|rest| rest.rsplit_once('_'))
                .map(|(c, _)| c.to_string())
                .unwrap_or_default();
            rubrics::read(&core.store, &class)?
                .rubrics
                .into_iter()
                .find(|r| &r.id == id)
        }
        (None, Some(name)) => rubrics::read(&core.store, id_of(name))?
            .rubrics
            .into_iter()
            .rev()
            .find(|r| &r.name == name),
        (None, None) => None,
    };
    let Some(r) = r else {
        return Ok(format!(
            "No stored rubric {}: the records are written after the daemon serves; `stages` lists what this build has.",
            ask.rubric.as_deref().or(ask.classification.as_deref()).unwrap_or("")
        ));
    };
    Ok(format!(
        "{} = {} (classification {}, record {} of its own, {}, stage {}, sha256 {}):\n\n{}",
        r.id, r.name, r.classification, r.n, r.source, r.stage, r.sha256, r.text
    ))
}

/// One judgment's deciding answers, as a line's part.
fn answers(d: &Value) -> String {
    d["answers"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    let ans = &x["answer"];
                    let v = ans["choice"]
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| ans["score"].as_f64().map(|p| format!("level {p:.1}")))
                        .or_else(|| ans["noul"].as_f64().map(|p| format!("{p:.2}")))
                        .unwrap_or_else(|| "?".into());
                    let conf = ans["confidence"]
                        .as_f64()
                        .map(|c| format!(" {c:.2}"))
                        .unwrap_or_default();
                    format!(
                        "{}={v}{conf} {}",
                        x["question"].as_str().unwrap_or("?"),
                        x["band"].as_str().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn answered(d: &Value, question: &str, answer: Option<&str>, band: Option<&str>) -> bool {
    d["answers"].as_array().is_some_and(|a| {
        a.iter().any(|x| {
            x["question"].as_str() == Some(question)
                && band.is_none_or(|b| x["band"].as_str() == Some(b))
                && answer.is_none_or(|want| {
                    let ans = &x["answer"];
                    ans["choice"].as_str() == Some(want)
                        || ans["score"]
                            .as_f64()
                            .is_some_and(|p| format!("{p:.0}") == want)
                        || ans["noul"]
                            .as_f64()
                            .is_some_and(|p| (p >= 0.5) == (want == "true"))
                })
        })
    })
}

/// The owner's labels, by judgment id, newest first: `question=value`; and whether every label row was read (review
/// r1: a search that read only the newest labels would show an older labelled judgment as unlabelled, silently). Read
/// page by page to the oldest, at most [`LABELS_MOST`] rows; past that the search says so.
fn labels(core: &Core) -> (HashMap<String, Vec<String>>, Option<String>) {
    use theseus_store::pages::ledger_kind;
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let (mut read, mut before) = (0usize, None);
    loop {
        let page = theseus_store::Page {
            kind: theseus_store::kinds::LEDGER,
            tags: vec![ledger_kind(LedgerKind::JudgeLabel.as_str())],
            after: None,
            before,
            since_ms: None,
            until_ms: None,
            limit: LABEL_PAGE,
        };
        let p = match core.store.ledger_page(&page) {
            Ok(Some(p)) => p,
            Ok(None) => {
                return (
                    out,
                    Some(
                        "the store's index is still being built, so labels were not all read"
                            .into(),
                    ),
                )
            }
            Err(e) => {
                return (
                    out,
                    Some(format!("the labels could not all be read ({e:#})")),
                )
            }
        };
        for r in p.records.iter().rev() {
            read += 1;
            let Ok(row) = r.decode::<LedgerRow>() else {
                continue;
            };
            let d = &row.data;
            if let Some(j) = d["judgment"].as_str() {
                let q = d["question"].as_str().unwrap_or("");
                let v = d["label"]
                    .as_str()
                    .map_or_else(|| d["label"].to_string(), str::to_string);
                out.entry(j.to_string()).or_default().push(if q.is_empty() {
                    v
                } else {
                    format!("{q}={v}")
                });
            }
        }
        match (p.more, p.first) {
            (true, Some(first)) if read < LABELS_MOST => before = Some(first),
            (true, _) => {
                return (
                    out,
                    Some(format!("only the newest {read} label rows were read")),
                );
            }
            _ => return (out, None),
        }
    }
}

/// The input a judgment was asked on, when it may be shown: `Err` says why not.
fn input_of(
    core: &Core,
    d: &Value,
    session: Option<&str>,
    asker: &str,
) -> Result<String, &'static str> {
    if let Some(node) = d["context"]["node"].as_str() {
        if matches!(core.store.get_node(node), Ok(Some((_, n))) if matches!(n.body, crate::node::Body::Erased { .. }))
        {
            return Err("erased");
        }
    }
    if let Some(s) = session.filter(|s| *s != asker) {
        if !matches!(
            crate::content_wait::mark_of(&core.store, s),
            theseus_protocol::ops::DataMark::Open
        ) {
            return Err("its conversation is marked private or sensitive");
        }
    }
    let digest = d["context"]["blob"]
        .as_str()
        .or_else(|| d["state"]["sha256"].as_str())
        .unwrap_or_default();
    let bytes = core
        .store
        .blobs()
        .base64(digest)
        .and_then(|b| crate::blobs::decode(&b).ok())
        .ok_or("its input is no longer stored")?;
    Ok(core
        .tools
        .scrubber
        .scrub(&String::from_utf8_lossy(&bytes))
        .0)
}

/// What a search keeps, settled from its call: the keys a `judge.call` row is read against.
struct Filter<'a> {
    ask: &'a Ask,
    since: Option<u64>,
    until: Option<u64>,
    rubric: Option<rubrics::Rubric>,
    scope: Option<String>,
    version: Option<&'a str>,
    labelled: HashMap<String, Vec<String>>,
    /// Why not every label row was read, if not.
    labels_short: Option<String>,
}

/// A record id's classification (`rb_route_14` is route's).
fn class_of_id(id: &str) -> String {
    id.strip_prefix("rb_")
        .and_then(|rest| rest.rsplit_once('_'))
        .map(|(c, _)| c.to_string())
        .unwrap_or_default()
}

impl<'a> Filter<'a> {
    fn of(core: &Core, ask: &'a Ask) -> anyhow::Result<Self> {
        let now = theseus_protocol::now_unix_ms();
        let at = |t: &Option<String>| {
            t.as_deref()
                .map(|t| super::since_ms(t, now))
                .transpose()
                .map_err(anyhow::Error::msg)
        };
        // The rubric a search names: its version's name and digest.
        let rubric = match &ask.rubric {
            Some(id) => Some(
                rubrics::read(&core.store, &class_of_id(id))?
                    .rubrics
                    .into_iter()
                    .find(|r| &r.id == id)
                    .ok_or_else(|| anyhow::anyhow!("no stored rubric {id}"))?,
            ),
            None => None,
        };
        let class = rubric
            .as_ref()
            .map(|r| r.classification.clone())
            .or_else(|| ask.classification.as_deref().map(|c| id_of(c).to_string()));
        let (labelled, labels_short) = labels(core);
        Ok(Self {
            since: at(&ask.from)?,
            until: at(&ask.to)?,
            scope: class.as_deref().map(crate::rpc::judge::scope_of),
            version: ask.classification.as_deref().filter(|c| c.contains(".v")),
            rubric,
            labelled,
            labels_short,
            ask,
        })
    }

    /// Whether the row `d` (judgment `id`) is kept by every key but `text`.
    fn keeps(&self, d: &Value, id: &str) -> bool {
        let ask = self.ask;
        let name = d["pack"].as_str().unwrap_or_default();
        let ctx = &d["context"];
        let band_any = |b: &str| {
            d["answers"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x["band"].as_str() == Some(b)))
        };
        self.version.is_none_or(|v| name == v)
            && self.rubric.as_ref().is_none_or(|rb| {
                name == rb.name
                    && pack::same_text(name, &rb.sha256, d["pack_sha256"].as_str().unwrap_or(""))
            })
            && ask
                .turn
                .as_deref()
                .is_none_or(|t| ctx["turn"].as_str() == Some(t))
            && ask.call.as_deref().is_none_or(|c| {
                ctx["call"].as_str() == Some(c) || d["correlation_id"].as_str() == Some(c)
            })
            && ask
                .channel
                .as_deref()
                .is_none_or(|c| ctx["place_kind"].as_str() == Some(c))
            && match ask.question.as_deref() {
                Some(q) => answered(d, q, ask.answer.as_deref(), ask.band.as_deref()),
                None => ask.band.as_deref().is_none_or(band_any),
            }
            && ask.label.as_deref().is_none_or(|l| {
                self.labelled.get(id).is_some_and(|ls| {
                    l == "*" || ls.iter().any(|x| x == l || x.ends_with(&format!("={l}")))
                })
            })
    }

    /// The line a kept judgment is shown as, with its input when asked.
    fn line(
        &self,
        core: &Core,
        row: &LedgerRow,
        input: Option<Result<String, &'static str>>,
    ) -> String {
        let d = &row.data;
        let (id, name) = (
            d["id"].as_str().unwrap_or_default(),
            d["pack"].as_str().unwrap_or_default(),
        );
        let rec = rubrics::find(&core.store, name, d["pack_sha256"].as_str().unwrap_or(""))
            .ok()
            .flatten()
            .map_or_else(|| "not yet stored".to_string(), |r| r.id);
        let stage = d["point"]
            .as_str()
            .and_then(|p| serde_json::from_value::<pack::Point>(json!(p)).ok())
            .map_or("?", pack::Point::stage);
        let mut line = format!(
            "- {id} {} {name} ({rec}) {stage} channel={} session={} turn={}: {}",
            crate::arrangement::utc(row.at_unix_ms),
            d["context"]["place_kind"]
                .as_str()
                .unwrap_or("not recorded"),
            row.session_id.as_deref().unwrap_or("-"),
            d["context"]["turn"].as_str().unwrap_or("-"),
            answers(d),
        );
        if let Some(ls) = self.labelled.get(id) {
            line.push_str(&format!("; labelled {}", ls.join(", ")));
        }
        line.push('\n');
        if self.ask.show_input {
            match input {
                Some(Ok(t)) => {
                    // The input was scrubbed of every known value as it was read (`input_of`): none is left whole.
                    // plain cut: scrubbed just above, so no known value is left to cut through
                    let cut: String = t.chars().take(INPUT_CHARS).collect();
                    let tail = if cut.len() < t.len() { " [cut]" } else { "" };
                    line.push_str(&format!("  input: {cut}{tail}\n"));
                }
                Some(Err(why)) => line.push_str(&format!("  input not shown: {why}\n")),
                None => {}
            }
        }
        line
    }
}

/// Where a search stopped: what it read and showed, and where a later call goes on.
#[derive(Default)]
struct Walk {
    read: usize,
    shown: Vec<String>,
    more: bool,
    oldest: Option<u64>,
    /// The last record read whole: a later call goes on before it.
    last: Option<u64>,
    /// The record being read.
    pending: Option<u64>,
}

impl Walk {
    fn said(&self, labels_short: Option<&str>) -> String {
        let mut said = format!(
            "{} judgments shown (newest first), of {} read{}.\n",
            self.shown.len(),
            self.read,
            self.oldest
                .map(|t| format!(", back to {}", crate::arrangement::utc(t)))
                .unwrap_or_default()
        );
        said.push_str(&self.shown.concat());
        if let Some(why) = labels_short {
            said.push_str(&format!(
                "Labels: {why}, so a judgment labelled earlier may show as unlabelled here and a `label` search may \
                 miss it.\n"
            ));
        }
        match (self.more, self.last) {
            (true, Some(p)) => {
                said.push_str(&format!("More remain: search again with before={p}.\n"))
            }
            (true, None) => said.push_str("More remain.\n"),
            (false, _) => said.push_str("Nothing older matches.\n"),
        }
        said
    }
}

fn search(core: &Core, ask: &Ask, asker: &str) -> anyhow::Result<String> {
    use theseus_store::pages::{ledger_kind, ledger_kind_session};
    let f = Filter::of(core, ask)?;
    let kind = LedgerKind::JudgeCall.as_str();
    let tag = match ask.session.as_deref() {
        Some(s) => ledger_kind_session(kind, s),
        None => ledger_kind(kind),
    };
    let mut w = Walk::default();
    let mut before = ask.before;
    'pages: loop {
        let page = theseus_store::Page {
            kind: theseus_store::kinds::LEDGER,
            tags: vec![tag.clone()],
            after: None,
            before,
            since_ms: f.since,
            until_ms: f.until,
            limit: PAGE,
        };
        let Some(out) = core.store.ledger_page(&page)? else {
            return Ok(
                "The store's index is still being built after the start: search again in a minute."
                    .into(),
            );
        };
        for r in out.records.iter().rev() {
            if w.read == READ_MOST {
                w.last = w.pending.or(w.last);
                w.more = true;
                break 'pages;
            }
            w.read += 1;
            if let Some(p) = w.pending.replace(r.position) {
                w.last = Some(p);
            }
            if f.scope
                .as_ref()
                .is_some_and(|s| r.scope.as_deref() != Some(s.as_str()))
            {
                continue;
            }
            let Ok(row) = r.decode::<LedgerRow>() else {
                continue;
            };
            w.oldest = Some(row.at_unix_ms);
            if !f.keeps(&row.data, row.data["id"].as_str().unwrap_or_default()) {
                continue;
            }
            let input = (ask.text.is_some() || ask.show_input)
                .then(|| input_of(core, &row.data, row.session_id.as_deref(), asker));
            if let Some(t) = &ask.text {
                if !matches!(&input, Some(Ok(text)) if text.to_lowercase().contains(t.as_str())) {
                    continue;
                }
            }
            if w.shown.len() == ask.limit {
                // This match is not shown: the next call begins with it.
                w.more = true;
                break 'pages;
            }
            w.shown.push(f.line(core, &row, input));
        }
        match (out.more, out.first) {
            (true, Some(first)) => before = Some(first),
            _ => break,
        }
    }
    if !w.more {
        w.last = w.pending.or(w.last);
    }
    Ok(w.said(f.labels_short.as_deref()))
}

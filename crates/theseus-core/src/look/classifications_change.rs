//! The classifications tool's writes (issue 118, lines Update, Create, Remove and the owner's press;
//! `docs/design/judge-rubrics.md`, section 5). Each runs on the owner's own turn in a private place (the look's
//! wall), on the blocking pool, and writes one frame.
//!
//! - **`update`**: a new version of a classification, its whole TOML. For one the build has, it is a drafted
//!   version: a `pack.version` row as a learned version is (its parent the version in place, its root the build's),
//!   standing nowhere until a move places it, and its `rubric.version` record (source `drafted`) in the same frame.
//!   The old versions stay stored and replayable. For a created classification it is that classification's next
//!   version, asked from the next message on.
//! - **`create`**: a new classification at a stage where a point can ask it ([`created::ASKED_AT`]): asked in shadow
//!   and recorded, and nothing acts on its answers until code is written to.
//! - **`remove`**: a created classification is retired (a `rubric.live` row, `retired`): no longer asked, its past
//!   judgments kept. A version the build has is turned off on the ladder instead, since code still names it.
//! - **`place`**: a version moved on the ladder. Making one act, and turning off or loosening one that acts, is the
//!   owner's press: a card in his DM (`Core::tool_move`), which no tool answers. A draft and a shadow run in the place
//!   of a version that does not act take none.
//!
//! **What the tool refuses**, with the reason: a version whose text does not load under this build's rules, a version
//! number that is not the classification's next, a version asked at another point or on another state than its
//! classification's, a new action (acting is code's), a question or category code reads taken away or renamed (code
//! reads them by id; wording, descriptions, bars and new categories are free), and a version of a classification no
//! point asks (`citation.v1`, `precedence.v1`: a draft of one would stand nowhere). Since bundle 246 every point the
//! build has asks the version standing in its root's place ([`crate::judge::ASKED_IN_PLACE`]), so every
//! classification a point asks takes a draft, the route pack, people, focus and the rest included.

use std::sync::PoisonError;

use anyhow::{bail, Result};
use serde_json::json;
use theseus_judge::pack::{self, Action, Pack};
use theseus_protocol::LedgerKind;

use super::classifications::Ask;
use crate::judge::ladder::Rung;
use crate::judge::lineage::{self, Learned};
use crate::judge::{created, rubrics};
use crate::rpc::packs::{Moved, ToolMove};
use crate::Core;

/// The longest name a created classification may have.
const ID_MOST: usize = 32;

/// The classifications a draft may be written for: those whose point asks the version standing in its root's place
/// (`JudgeService::placed`), so a placed draft is the one asked (review r1 of bundle 245). Since bundle 246 that is
/// every root a point asks ([`crate::judge::ASKED_IN_PLACE`]).
fn draftable() -> &'static [&'static str] {
    &crate::judge::ASKED_IN_PLACE
}

/// Where `new` drops what code reads of `root`: a question's id or kind, a category of one (an option of a choice, a
/// level of a scale), or where its options or per-item Nouls come from and when it is asked (`options_from`, `per`,
/// `only_when`). Wording, descriptions, bars and added categories are the version's own.
fn drops_what_code_reads(root: &Pack, new: &Pack) -> Option<String> {
    for q in &root.questions {
        let Some(n) = new.questions.iter().find(|n| n.id == q.id) else {
            return Some(format!("question {:?} is gone", q.id));
        };
        if std::mem::discriminant(&n.kind) != std::mem::discriminant(&q.kind) {
            return Some(format!("question {:?} changes its kind", q.id));
        }
        // Where its options or per-item Nouls come from, and when it is asked, are code's too (review r1): a
        // people gate without its `per` answers about no one, and a focus without its topics chooses none.
        if n.options_from != q.options_from || n.per != q.per || n.only_when != q.only_when {
            return Some(format!(
                "question {:?} changes where its options or items come from, or when it is asked",
                q.id
            ));
        }
        for o in &q.options {
            if !n.options.iter().any(|m| m.id == o.id) {
                return Some(format!("question {:?} loses its category {:?}", q.id, o.id));
            }
        }
        for l in &q.levels {
            if !n.levels.contains(l) {
                return Some(format!("question {:?} loses its level {l:?}", q.id));
            }
        }
    }
    None
}

/// A created classification's next version: one past the highest stored.
fn next_created(stored: &rubrics::Stored) -> u32 {
    stored.rubrics.iter().map(|r| r.version).max().unwrap_or(0) + 1
}

/// A drafted version's number: in the learned versions' range, one past the highest learned or drafted (review r1:
/// the learning loop takes numbers from the same range, and a write of either checks the name is free under the
/// records' writer, so the two never hold one name for two texts). A shipped version's numbers stay below it.
fn next_drafted(core: &Core, classification: &str, stored: &rubrics::Stored) -> u32 {
    let mut taken = vec![newest_version(core, classification, stored)];
    taken.extend(stored.rubrics.iter().map(|r| r.version));
    theseus_judge::propose::next_version(&taken)
}

/// Whether a version of this name is held already (a learned one written meanwhile).
fn held(core: &Core, name: &str) -> bool {
    core.runner.judge.lineage().get(&core.store, name).is_some()
}

/// A classification's id from a name or an id (`route.v14` is route's).
fn id_of(name: &str) -> &str {
    name.rsplit_once(".v").map_or(name, |(id, _)| id)
}

/// The text a call gives, parsed under this build's loader: the loader's own words when it does not load.
fn parsed(ask: &Ask) -> Result<(String, Pack)> {
    let Some(text) = ask.toml.as_deref() else {
        bail!(
            "{} takes `toml`: the new version's whole text (`show` gives the one in place)",
            ask.what
        );
    };
    match Pack::parse(text) {
        Ok(p) => Ok((text.to_string(), p)),
        Err(e) => bail!("the text does not load, so nothing was written: {e}"),
    }
}

/// The highest version number `classification` has anywhere: this build's, retired, learned or stored.
fn newest_version(core: &Core, classification: &str, stored: &rubrics::Stored) -> u32 {
    let mut n = stored.rubrics.iter().map(|r| r.version).max().unwrap_or(0);
    let embedded = pack::embedded()
        .as_ref()
        .map(Vec::as_slice)
        .unwrap_or_default();
    n = n.max(
        embedded
            .iter()
            .filter(|p| p.id == classification)
            .map(|p| p.version)
            .max()
            .unwrap_or(0),
    );
    for (name, _) in pack::RETIRED_TEXTS {
        if let Some((id, v)) = name.rsplit_once(".v") {
            if id == classification {
                n = n.max(v.parse().unwrap_or(0));
            }
        }
    }
    for l in core.runner.judge.lineage().all(&core.store) {
        if l.pack.id == classification {
            n = n.max(l.pack.version);
        }
    }
    n
}

/// The version of `classification` this build wires: its root.
fn root_of(classification: &str) -> Option<std::sync::Arc<Pack>> {
    let packs = pack::embedded().as_ref().ok()?;
    let mut family: Vec<&std::sync::Arc<Pack>> =
        packs.iter().filter(|p| p.id == classification).collect();
    family.sort_by_key(|p| p.version);
    let wired = family
        .iter()
        .find(|p| crate::judge::WIRED.iter().any(|(n, _)| *n == p.name()));
    wired.or(family.last()).map(|p| (*p).clone())
}

/// Whether `classification` was created at run time.
fn is_created(core: &Core, classification: &str) -> Result<bool> {
    Ok(created::read(&core.store)?
        .iter()
        .any(|c| c.classification == classification))
}

/// The record `text` already has in `stored`, if any: a repeated call writes nothing.
fn already(stored: &rubrics::Stored, p: &Pack) -> Option<String> {
    stored
        .rubrics
        .iter()
        .find(|r| r.name == p.name() && pack::same_text(&r.name, &r.sha256, &p.sha256))
        .map(|r| r.id.clone())
}

/// A rubric record of `p` numbered after `stored`'s newest.
fn record_of(stored: &rubrics::Stored, p: &Pack, text: &str, source: &str) -> rubrics::Rubric {
    let n = stored.rubrics.last().map_or(0, |r| r.n) + 1;
    rubrics::Rubric {
        id: rubrics::id_of(&p.id, n),
        classification: p.id.clone(),
        n,
        name: p.name(),
        version: p.version,
        sha256: p.sha256.clone(),
        source: source.to_string(),
        stage: p.point.stage().to_string(),
        text: text.to_string(),
        at_ms: theseus_protocol::now_unix_ms(),
    }
}

/// The live row that says what a created classification asks: its newest version, in shadow, or retired.
fn live_record(
    stored: &rubrics::Stored,
    classification: &str,
    rubric: Option<&rubrics::Rubric>,
) -> Result<theseus_store::NewRecord> {
    let ln = stored.newest_live().map_or(0, |l| l.n) + 1;
    let lid = rubrics::live_id_of(classification, ln);
    let data = match rubric {
        Some(r) => {
            json!({"id": lid, "classification": classification, "n": ln, "rubric": r.id, "name": r.name, "mode": "shadow"})
        }
        None => json!({"id": lid, "classification": classification, "n": ln, "mode": "retired"}),
    };
    rubrics::record(LedgerKind::RubricLive, &lid, classification, data)
}

/// `update`: a new version of a classification.
pub fn update(core: &Core, ask: &Ask, turn: &str) -> Result<String> {
    let Some(class) = ask.classification.as_deref().map(id_of) else {
        bail!("update names the `classification` it writes a new version of");
    };
    let (text, p) = parsed(ask)?;
    if p.id != class {
        bail!(
            "the text's id is {:?}, not {class:?}: a new version keeps its classification's id",
            p.id
        );
    }
    let _one = rubrics::WRITER
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let stored = rubrics::read(&core.store, class)?;
    if let Some(id) = already(&stored, &p) {
        return Ok(format!(
            "{} is already stored with this text, as {id}: nothing was written.",
            p.name()
        ));
    }
    let created_here = is_created(core, class)?;
    let next = match created_here {
        true => next_created(&stored),
        false => next_drafted(core, class, &stored),
    };
    if p.version != next {
        bail!("{class}'s next version is {next}: write `version = {next}`");
    }
    if p.action != Action::None && created_here {
        bail!("a created classification's `action` stays \"none\": nothing acts on its answers until code is written to");
    }
    if created_here {
        return update_created(core, class, &p, &text, &stored);
    }
    let Some(root) = root_of(class) else {
        bail!("no classification {class} that this build asks: `stages` lists them, and `create` makes a new one");
    };
    let root_name = root.name();
    if !draftable().contains(&root_name.as_str()) {
        bail!(
            "no point asks {class} ({root_name} is in the build, and nothing asks it), so a draft of it would stand \
             nowhere. Drafts are written for every classification a point asks: {}",
            draftable().iter().map(|n| id_of(n)).collect::<Vec<_>>().join(", ")
        );
    }
    if held(core, &p.name()) {
        bail!("{} is taken already: write the next version", p.name());
    }
    if p.point != root.point || p.builder != root.builder {
        bail!(
            "a new version of {class} is asked where {root_name} is: keep `point = {:?}` and `state = {:?}`",
            json!(root.point).as_str().unwrap_or(""),
            json!(root.builder).as_str().unwrap_or("")
        );
    }
    if p.action != root.action {
        bail!("a new version keeps {root_name}'s `action`: what acts on an answer is code's to change");
    }
    if let Some(what) = drops_what_code_reads(&root, &p) {
        bail!(
            "{what}: code reads {root_name}'s questions and categories by id, so a version keeps every one (its words, \
             descriptions and bars are free, and a new category may be added)"
        );
    }
    let j = &core.runner.judge;
    let parent = j.placed_read(&root_name, "");
    let l = Learned {
        pack: std::sync::Arc::new(p.clone()),
        text: text.clone(),
        parent: parent.clone(),
        root: root_name.clone(),
        proposal: format!("drafted on the owner's turn {turn}"),
        at_ms: theseus_protocol::now_unix_ms(),
    };
    let r = record_of(&stored, &p, &text, rubrics::DRAFTED);
    let f = crate::fact::judge_runs::PackVersioned { learned: &l };
    let mut version = crate::fact::row(&f, None, None)?;
    version.key = Some(lineage::key(&l.name()));
    let records = vec![
        version.scoped(&lineage::scope(&root_name)),
        rubrics::record(LedgerKind::RubricVersion, &r.id, class, r.data())?,
    ];
    core.store.append(&records)?;
    j.lineage().add(l.clone());
    if let Err(e) = lineage::write_files(&lineage::state_of(&core.store), std::slice::from_ref(&l))
    {
        tracing::warn!(error = %format!("{e:#}"), "judge: the drafted version's file was not written; its row holds it");
    }
    Ok(format!(
        "Drafted {} ({}), from {parent}. It stands nowhere: nothing asks it until it is placed. `place` it in shadow \
         to run it in {parent}'s place; where {parent} acts, that is the owner's press, and so is making it act.",
        r.name, r.id
    ))
}

/// `update` of a classification created here: its next version, asked from the next message on.
fn update_created(
    core: &Core,
    class: &str,
    p: &Pack,
    text: &str,
    stored: &rubrics::Stored,
) -> Result<String> {
    let first = stored.rubrics.iter().find(|r| r.source == created::CREATED);
    let kept = first
        .and_then(rubrics::Rubric::pack)
        .map(|f| (f.point, f.builder));
    if kept.is_some_and(|k| k != (p.point, p.builder)) {
        bail!("{class} keeps the point and state it was created at: a new version names them as its first did");
    }
    if !created::can_ask(p.point, p.builder) {
        bail!("no point asks a created classification on that point and state");
    }
    let stage = p.point.stage();
    let r = record_of(stored, p, text, created::CREATED);
    let records = vec![
        rubrics::record(LedgerKind::RubricVersion, &r.id, class, r.data())?,
        live_record(stored, class, Some(&r))?,
    ];
    core.store.append(&records)?;
    core.runner.judge.created().read(&core.store);
    Ok(format!(
        "Wrote {} ({}), {class}'s version asked {stage} from the next message on, in shadow. The versions before it \
         stay stored, with their judgments.",
        r.name, r.id
    ))
}

/// Whether `id` is a name a created classification may take: lower-case letters, digits and `_`, from a letter.
fn good_id(id: &str) -> bool {
    id.len() <= ID_MOST
        && id.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `create`: a new classification at a stage a point can ask it.
pub fn create(core: &Core, ask: &Ask) -> Result<String> {
    let Some(stage) = ask.stage.as_deref() else {
        bail!("create names the `stage` it is asked at");
    };
    if !created::stages().contains(&stage) {
        bail!(
            "{stage:?} is no stage: a classification can be created at {}",
            created::stages().join(", ")
        );
    }
    let (text, p) = parsed(ask)?;
    if !good_id(&p.id) {
        bail!("{:?} is not a name a classification can take: lower-case letters, digits and _, from a letter, at most {ID_MOST}", p.id);
    }
    if pack::readable_ids().contains(&p.id) {
        bail!(
            "{} is the build's own classification: `update` writes a new version of it",
            p.id
        );
    }
    let _one = rubrics::WRITER
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if is_created(core, &p.id)? {
        let stored = rubrics::read(&core.store, &p.id)?;
        if let Some(id) = already(&stored, &p) {
            return Ok(format!(
                "{} is already created with this text, as {id}: nothing was written.",
                p.name()
            ));
        }
        bail!(
            "{} was created already: `update` writes its next version",
            p.id
        );
    }
    if p.version != 1 {
        bail!("a new classification begins at `version = 1`");
    }
    if p.point.stage() != stage || !created::can_ask(p.point, p.builder) {
        bail!(
            "a classification created {stage} is asked where the build asks one there, on the state that point builds: \
             name one of {}",
            created::offered(stage).join("; ")
        );
    }
    if p.action != Action::None {
        bail!("a created classification's `action` is \"none\": it is asked and recorded, and nothing acts on its answers until code is written to");
    }
    let stored = rubrics::Stored::default();
    let r = record_of(&stored, &p, &text, created::CREATED);
    let records = vec![
        created::record(&p.id, stage)?,
        rubrics::record(LedgerKind::RubricVersion, &r.id, &p.id, r.data())?,
        live_record(&stored, &p.id, Some(&r))?,
    ];
    core.store.append(&records)?;
    core.runner.judge.created().read(&core.store);
    Ok(format!(
        "Created {} ({}) {stage}: from the next time that point asks, it is asked in shadow beside the classification \
         the build asks there, on the same state, at the sample its text sets, and each answer is recorded and \
         searchable here. Nothing acts on its answers until code is written to. `remove` retires it.",
        r.name, r.id
    ))
}

/// `remove`: a created classification retired, or a version the build has turned off.
pub fn remove(core: &Core, ask: &Ask, turn: &str) -> Result<String> {
    let Some(name) = ask.classification.as_deref() else {
        bail!("remove names the `classification` (or a version) it removes");
    };
    let class = id_of(name);
    {
        let _one = rubrics::WRITER
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if is_created(core, class)? {
            let stored = rubrics::read(&core.store, class)?;
            if created::retired(&stored) {
                return Ok(format!("{class} is retired already: nothing was written."));
            }
            core.store.append(&[live_record(&stored, class, None)?])?;
            core.runner.judge.created().read(&core.store);
            return Ok(format!(
                "Retired {class}: it is asked no more. Its versions and its past judgments stay stored, searchable here."
            ));
        }
    }
    // A version the build has, or one drafted from it: off on the ladder, since code still names its classification.
    let version = match name.contains(".v") {
        true => name.to_string(),
        false => match root_of(class) {
            Some(root) => core.runner.judge.placed_read(&root.name(), ""),
            None => bail!("no classification {class}: `stages` lists them"),
        },
    };
    let said = place_with(
        core,
        &version,
        Rung::Off,
        None,
        ask.why.as_deref().unwrap_or(""),
        turn,
    )?;
    Ok(format!(
        "{class} is one this build asks, so it is switched off, not retired: code still names it. {said}"
    ))
}

/// `place`: a version moved on the ladder.
pub fn place(core: &Core, ask: &Ask, turn: &str) -> Result<String> {
    let Some(version) = ask
        .version
        .as_deref()
        .or(ask.classification.as_deref().filter(|c| c.contains(".v")))
    else {
        bail!("place names the `version` it moves (split.v2)");
    };
    let Some(to) = ask.move_to.as_deref() else {
        bail!("place says where it goes: `move_to` shadow, canary, live or off");
    };
    let rung = match to {
        "shadow" | "canary" | "live" | "off" => Rung::parse(to).expect("a rung"),
        other => bail!("`move_to` is shadow, canary, live or off, not {other:?}"),
    };
    place_with(
        core,
        version,
        rung,
        ask.share,
        ask.why.as_deref().unwrap_or(""),
        turn,
    )
}

fn place_with(
    core: &Core,
    version: &str,
    to: Rung,
    share: Option<f64>,
    why: &str,
    turn: &str,
) -> Result<String> {
    let class = id_of(version);
    if is_created(core, class)? {
        bail!(
            "{class} was created here: it is asked in shadow, and nothing reads its answers, so it cannot act until code \
             is written to. `remove` retires it"
        );
    }
    match core.tool_move(&ToolMove {
        pack: version,
        to,
        share,
        why,
        turn,
    })? {
        Moved::Written(said) => Ok(said),
        Moved::Card { said, .. } => Ok(said),
    }
}

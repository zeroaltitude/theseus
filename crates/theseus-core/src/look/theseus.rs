//! `look.theseus`: Theseus tells the owner's own turn what it is running as
//! (issue 26): the profiles and the one that is live, the providers and
//! whether each one's key resolved, the daemon's health and the build.
//!
//! A turn used to run Theseus's own command line for this, and the shell is
//! the wrong way to look: its answer comes back as terminal text, and a card
//! for a look is a question the owner should not be asked. The daemon knows
//! all of it already; this words it.
//!
//! **What it never gives.** A key's value, the vault item it comes from, and
//! the text of a failure: a provider's key is `ready`, `still resolving` or
//! `not resolved`, and where it is read from is `vault`, `environment` or
//! `file`, as health says it. Paths, references and the settings file's text
//! are not here; `config.show` reads settings.
//!
//! **`process` and `log`** (the owner's amendment to #230, 2026-12-05) look at the daemon as a process (`process.rs`:
//! its pid, uptime and memory, the binary and build it runs, and its user unit's state and last start) and at the
//! journal lines of the theseus user units (`journal.rs`: `since`, `match` and `limit`): what `pgrep`, `ps`,
//! `systemctl --user status` and `journalctl --user` were run for. Neither is in "everything": a call names them.
//! Each asks one fixed program (`system.rs`) with an argument list no model text reaches, a line of the journal is
//! cleaned, cut and masked for every value the vault has given, and the daemon's environment is in neither.

use std::fmt::Write;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::scrub::{Cuts, Scrubber};
use crate::secrets::{SecretState, Source};
use crate::turn::Target;
use crate::Core;
use theseus_protocol::PlaceClass;

pub(crate) mod journal;
mod ledger;
mod lists;
mod person;
mod process;
mod spend;
mod system;

pub(crate) use person::refused_in as person_refused_in;
pub(super) use person::{ask_from as person_ask_of, read as person_read, PersonAsk};
pub(crate) use system::System;

/// The parts of the look, in the order they are given.
const PARTS: [&str; 4] = ["profiles", "providers", "health", "build"];
/// What may be asked for: the four, and the ontology, which only a call that names it gets (it lists
/// the owner's topics and people, so it is not part of "everything"); the daemon as a process and its journal
/// (`process.rs`, `journal.rs`), which a call names; and this turn's view (issue 44, `look/view.rs`), which the
/// look reads with the turn's own presence. The parts that run a program (`process`, `log`) and `view` come last,
/// in this order, after the words the others give.
const ASKABLE: [&str; 13] = [
    "profiles",
    "providers",
    "health",
    "build",
    "ontology",
    "proposals",
    "person",
    "sessions",
    "ledger",
    "spend",
    "process",
    "log",
    "view",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    what: Option<Vec<String>>,
    /// The `proposals` part: how many people at most.
    #[serde(default)]
    limit: Option<u32>,
    /// The `proposals` part: only those whose best proposal reaches this.
    #[serde(default)]
    min_confidence: Option<f64>,
    /// The `log` part: only lines since this (`30m`, `2h`, `1d`, or a time in UTC).
    #[serde(default)]
    since: Option<String>,
    /// The `log` part: only lines that hold this text.
    #[serde(default, rename = "match")]
    contains: Option<String>,
    /// The `person` part: who, by name or by id (`person.rs`).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    id: Option<String>,
    /// The `sessions` part: those opened before this cursor (`lists.rs`).
    #[serde(default)]
    before: Option<u64>,
    /// The `ledger` and `spend` parts (`ledger.rs`, `spend.rs`): the window's end, a kind, a session, how to group.
    #[serde(default)]
    until: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    by: Option<String>,
}

/// What the `proposals` part is asked: a page, and a floor on Jev's confidence.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ask {
    limit: u32,
    min_confidence: Option<f64>,
    /// The `ontology` part: only categories and people whose name or id holds this (any case).
    matching: Option<String>,
}

/// The people one call lists, unless it asks for fewer or more.
const PROPOSALS_PAGE: u32 = 25;
/// The most one call lists: the answer is words in the model's context.
const PROPOSALS_CEILING: u32 = 100;

/// Whether a call names a part.
fn names(i: &Input, part: &str) -> bool {
    i.what
        .as_ref()
        .is_some_and(|w| w.iter().any(|p| p.trim() == part))
}

/// What the `proposals` and `log` parts are asked, checked. A page, a floor and a window mean something for their
/// own part only, so a call that gives them without naming it is refused rather than answered with them dropped;
/// and `limit` is a page of proposals or of lines, so a call that names both parts and gives it is refused too.
pub(super) fn ask_of(input: &Value) -> Result<Ask, String> {
    let i: Input = serde_json::from_value(input.clone()).map_err(|e| format!("bad input: {e}"))?;
    let (proposals, log) = (names(&i, "proposals"), names(&i, "log"));
    let (led, spnd) = (names(&i, "ledger"), names(&i, "spend"));
    let onto = names(&i, "ontology");
    if i.min_confidence.is_some() && !proposals {
        return Err("`min_confidence` is for the `proposals` part: name it in `what`".into());
    }
    if i.since.is_some() && !log && !led && !spnd {
        return Err(
            "`since` is for the `log`, `ledger` and `spend` parts: name one in `what`".into(),
        );
    }
    if i.contains.is_some() && !log && !onto {
        // What narrows the parts the call did name. `kind` is the ledger's alone: `spend` refuses it
        // (`spend::ask`), also when both are named, so it is said only for the ledger asked without the spend.
        let narrowed = match (led, spnd) {
            (false, false) => {
                return Err(
                    "`match` is for the `log` and `ontology` parts: name one in `what`".into(),
                )
            }
            (true, false) => "the `ledger` part is narrowed by `kind`, `session`, `since` and `until`",
            (false, true) => "the `spend` part is narrowed by `session`, `since` and `until`",
            (true, true) => "the `ledger` and `spend` parts asked together are narrowed by `session`, `since` and `until`",
        };
        return Err(format!(
            "`match` is for the `log` and `ontology` parts; {narrowed}"
        ));
    }
    if i.contains.is_some() && log && onto {
        return Err("`match` filters log lines or the ontology, and this call asks for both: ask for them in two calls".into());
    }
    let paged = [proposals, log, led, spnd].iter().filter(|p| **p).count();
    if i.limit.is_some() && paged == 0 {
        return Err(
            "`limit` is for the `proposals`, `log`, `ledger` and `spend` parts: name one in `what`"
                .into(),
        );
    }
    if i.limit.is_some() && paged > 1 {
        return Err("`limit` is one part's page, and this call asks for several: ask for them in separate calls".into());
    }
    let limit = i.limit.unwrap_or(PROPOSALS_PAGE);
    if proposals && !(1..=PROPOSALS_CEILING).contains(&limit) {
        return Err(format!("`limit` is 1 to {PROPOSALS_CEILING}"));
    }
    if let Some(c) = i.min_confidence {
        if !(0.0..=1.0).contains(&c) {
            return Err("`min_confidence` is a probability, 0 to 1".into());
        }
    }
    if log {
        window(&i)?;
    }
    ledger::check(&i, led, spnd)?;
    person::ask_of(&i)?;
    lists::check(&i, names(&i, "sessions"))?;
    let matching = match i.contains.as_deref().map(str::trim) {
        Some("") if onto => {
            return Err("`match` is empty: name the text to look for, or drop it".into())
        }
        Some(m) if onto => Some(m.to_lowercase()),
        _ => None,
    };
    Ok(Ask {
        limit,
        min_confidence: i.min_confidence,
        matching,
    })
}

/// The `log` part's window, checked: `limit` 1 to 500 (100), `since` a span or a time in UTC, `match` some text.
fn window(i: &Input) -> Result<journal::LogAsk, String> {
    let limit = i.limit.unwrap_or(journal::DEFAULT);
    if !(1..=journal::CEILING).contains(&limit) {
        return Err(format!(
            "`limit` is 1 to {} for the `log` part",
            journal::CEILING
        ));
    }
    let since = i.since.as_deref().map(journal::since_of).transpose()?;
    let contains = match i.contains.as_deref().map(str::trim) {
        None => None,
        Some("") => return Err("`match` is empty: name the text to look for, or drop it".into()),
        Some(m) if m.chars().count() > journal::MATCH_CHARS => {
            return Err(format!(
                "`match` is at most {} characters",
                journal::MATCH_CHARS
            ));
        }
        Some(m) => Some(m.to_string()),
    };
    Ok(journal::LogAsk {
        since,
        contains,
        limit,
    })
}

/// The `log` part's window, when the call names the part.
fn log_ask_of(input: &Value) -> Result<Option<journal::LogAsk>, String> {
    let i: Input = serde_json::from_value(input.clone()).map_err(|e| format!("bad input: {e}"))?;
    names(&i, "log").then(|| window(&i)).transpose()
}

/// The parts asked for: all of them when none is named.
pub(super) fn parts_of(input: &Value) -> Result<Vec<&'static str>, String> {
    let i: Input = serde_json::from_value(input.clone()).map_err(|e| format!("bad input: {e}"))?;
    let Some(what) = i.what.filter(|w| !w.is_empty()) else {
        return Ok(PARTS.to_vec());
    };
    let mut out = Vec::new();
    for w in &what {
        let part = ASKABLE.iter().find(|p| **p == w.trim()).ok_or_else(|| {
            format!(
                "`{w}` is not a part of the look: choose from {}",
                ASKABLE.join(", ")
            )
        })?;
        if !out.contains(part) {
            out.push(*part);
        }
    }
    out.sort_by_key(|p| ASKABLE.iter().position(|x| x == p));
    Ok(out)
}

/// The words for each part asked for.
pub(super) fn words(core: &Core, target: Option<&Target>, parts: &[&str], ask: &Ask) -> String {
    let mut out = String::new();
    for p in parts {
        let part = match *p {
            // Read with the turn's presence, by the look itself (`look/view.rs`); and the two that run a
            // program, which `programs` answers.
            "view" | "process" | "log" => continue,
            "profiles" => profiles(core, target),
            "providers" => providers(core),
            "health" => health(core),
            "ontology" => ontology(core, ask.matching.as_deref()),
            "proposals" => proposals(core, ask),
            // The person is read with the turn's lens, by the look itself (`look.rs`); the lists, with the
            // call's input, by `programs`.
            "person" | "sessions" | "ledger" | "spend" => continue,
            _ => build(core),
        };
        out.push_str(&part);
        out.push('\n');
    }
    out
}

/// The words of the parts that run a program, `process` then `log`, as they are given (after the others' words, as
/// `view`'s are), and the log's counts; with them the list that reads the call's own input (`sessions`),
/// first, and whether `sessions` printed a title (text from outside). The journal is asked for on this task and read, cleaned and masked on a
/// blocking thread, with the scrubber and the cuts the call was given. A program that gave no answer is said in
/// the part's place and costs the call nothing else.
pub(super) async fn programs(
    core: &Arc<Core>,
    system: &System,
    parts: &[&str],
    input: &Value,
    scrubber: Arc<Scrubber>,
    cuts: Cuts,
    class: PlaceClass,
) -> (String, Option<Value>, bool) {
    let mut out = String::new();
    let mut outside = false;
    if parts.contains(&"sessions") {
        let (said, titled) = lists::sessions(core, lists::before_of(input));
        out.push_str(&said);
        out.push('\n');
        outside = titled;
    }
    // The ledger and the spend are store reads, on the blocking pool; each says whether it printed stored text.
    for part in ["ledger", "spend"]
        .into_iter()
        .filter(|p| parts.contains(p))
    {
        let (core, scrubber, input) = (core.clone(), scrubber.clone(), input.clone());
        let read = tokio::task::spawn_blocking(move || {
            let cuts = scrubber.cuts();
            let Ok(i) = serde_json::from_value::<Input>(input) else {
                return (String::new(), false);
            };
            match part {
                "ledger" => ledger::words_with(&core, &i, &cuts, class == PlaceClass::Private),
                _ => spend::words(&core, &i, class, &cuts),
            }
        })
        .await;
        let (said, stored) =
            read.unwrap_or_else(|e| (format!("The {part} could not be read: {e}\n"), false));
        out.push_str(&said);
        out.push('\n');
        outside |= stored;
    }
    if parts.contains(&"process") {
        out.push_str(&process::words(core, system).await);
        out.push('\n');
    }
    let mut meta = None;
    if parts.contains(&"log") {
        // The window was checked by `ask_of` before the call ran.
        let Ok(Some(ask)) = log_ask_of(input) else {
            return (out, meta, outside);
        };
        let now = i64::try_from(theseus_protocol::now_unix_ms() / 1000).unwrap_or(0);
        let args = journal::journal_args(ask.since.map(|s| journal::since_secs(s, now)));
        match system::run(&system.journalctl, &args, system.wait).await {
            Err(f) => {
                let _ = writeln!(
                    out,
                    "Journal of the theseus user units: not read, {}.",
                    f.words("journalctl")
                );
            }
            Ok(raw) => {
                let read = tokio::task::spawn_blocking(move || {
                    journal::words(&raw, &ask, now, &|s| scrubber.scrub(s).0, &cuts)
                })
                .await;
                match read {
                    Ok((said, counts)) => {
                        out.push_str(&said);
                        meta = Some(counts);
                    }
                    Err(e) => {
                        let _ = writeln!(
                            out,
                            "Journal of the theseus user units: it could not be read: {e}"
                        );
                    }
                }
            }
        }
        out.push('\n');
    }
    (out, meta, outside)
}

/// The most of each list the ontology part gives.
const KINDS_MAX: usize = 12;
const CATEGORIES_MAX: usize = 40;
const PEOPLE_MAX: usize = 30;
const PROPOSALS_MAX: u32 = 10;

/// The ontology (issue 28, step 5), as `theseus ontology kinds|categories|proposals` read it: the kinds
/// table, the category tree, the people the ontology holds, and Jev's unanswered proposals. Each category and
/// person is shown with its id, which `context.history` takes as a `label` (issue 85); `matching` keeps only those
/// whose name or id holds it, so any of the hundreds can be found past the lists' bounds.
///
/// **What it never gives**: a person's handles (their Discord ids, addresses and names in other
/// places), a session's memberships (which conversation is in which category), a proposal's session
/// or its title, and the guidance text. A category is its id, name, kind, depth and how many sessions it
/// holds; a person is their id, name and how many; a proposal is Jev's confidence and band.
/// An id is the ontology's own slug of the name (`Ontology::mint_id`), never a handle.
/// Every list is bounded and says what it left out.
fn ontology(core: &Core, matching: Option<&str>) -> String {
    use theseus_protocol::{OntologyListParams, OntologyProposalsParams};
    let list = match core.ontology_list(&OntologyListParams {
        session_id: None,
        memberships: Some(false),
    }) {
        Ok(l) => l,
        Err(_) => return "Ontology: it could not be read just now.\n".into(),
    };
    let mut out = format!("Ontology: {} kinds.\n", list.kinds.len());
    for k in list.kinds.iter().take(KINDS_MAX) {
        let _ = writeln!(
            out,
            "- kind {} · {} · {} per session · precedence {} · rule {}",
            clean(&k.name),
            k.basis,
            k.per_session,
            k.precedence,
            k.rule
        );
    }
    let kept = |c: &&theseus_protocol::OntologyCategory| {
        matching
            .is_none_or(|m| c.name.to_lowercase().contains(m) || c.id.to_lowercase().contains(m))
    };
    let (people, topics): (Vec<_>, Vec<_>) = (list.categories.iter())
        .filter(kept)
        .partition(|c| c.kind == "person");
    let matched = matching.map_or_else(String::new, |m| {
        format!(", those that hold \"{}\"", clean(m))
    });
    let _ = writeln!(
        out,
        "Categories ({}{matched}, in their tree; context.history takes an id as its label):",
        topics.len()
    );
    for c in topics.iter().take(CATEGORIES_MAX) {
        let _ = writeln!(
            out,
            "{}- {} {} ({}) · {} session{}{}",
            "  ".repeat(c.depth.saturating_sub(1) as usize),
            clean(&c.kind),
            clean(&c.name),
            clean(&c.id),
            c.members,
            if c.members == 1 { "" } else { "s" },
            if c.guidance.is_some() {
                " · has guidance"
            } else {
                ""
            }
        );
    }
    if topics.len() > CATEGORIES_MAX {
        let _ = writeln!(out, "… and {} more", topics.len() - CATEGORIES_MAX);
    }
    let _ = writeln!(
        out,
        "People held ({}{matched}; handles are not shown):",
        people.len()
    );
    for c in people.iter().take(PEOPLE_MAX) {
        let _ = writeln!(
            out,
            "- {} ({}) · {} session{}",
            clean(&c.name),
            clean(&c.id),
            c.members,
            if c.members == 1 { "" } else { "s" }
        );
    }
    if people.len() > PEOPLE_MAX {
        let _ = writeln!(out, "… and {} more", people.len() - PEOPLE_MAX);
    }
    match core.ontology_proposals(&OntologyProposalsParams {
        limit: Some(PROPOSALS_MAX),
        ..Default::default()
    }) {
        Err(_) => out.push_str("Proposals: they could not be read just now.\n"),
        Ok(r) if r.proposals.is_empty() => out.push_str("Proposals: none wait.\n"),
        Ok(r) => {
            let _ = writeln!(
                out,
                "Proposals of Jev's that wait for the owner ({} shown, {} more, {} hidden); only they accept or reject:",
                r.proposals.len(),
                r.more,
                r.hidden
            );
            for p in &r.proposals {
                let _ = writeln!(out, "- a person · {:.2} · {}", p.confidence, p.band);
            }
        }
    }
    out
}

/// A name as one short line (a title or a name is the owner's own words, and may hold newlines).
fn clean(s: &str) -> String {
    crate::secrets::look::clean(s)
}

/// Jev's unanswered proposals, paged, for the owner and Theseus to go through together: a person once,
/// however many sessions proposed them, with the bare first names listed inside their full name's row
/// (`ontology.proposals` with `by_person`, as the cockpit lists them).
fn proposals(core: &Core, ask: &Ask) -> String {
    use theseus_protocol::OntologyProposalsParams;
    match core.ontology_proposals(&OntologyProposalsParams {
        limit: Some(ask.limit),
        by_person: true,
        min_confidence: ask.min_confidence,
        ..Default::default()
    }) {
        Err(_) => "Proposals: they could not be read just now.\n".into(),
        Ok(r) => proposals_words(&r, ask),
    }
}

/// The words for a listing. **What it never gives**: a handle, a session or its title, or the role line
/// Jev kept for a person; a person is their name, how many sessions, how sure Jev is, and its row's key,
/// which is what an answer to the row names. Every list says what it left out.
fn proposals_words(r: &theseus_protocol::OntologyProposalsResult, ask: &Ask) -> String {
    if r.people.is_empty() {
        let hidden = if r.hidden > 0 {
            format!(
                " ({} more are the owner's and his agents' names, never listed)",
                r.hidden
            )
        } else {
            String::new()
        };
        return format!("Proposals: none wait{}{hidden}.\n", floor(ask));
    }
    let mut out = format!(
        "Proposals of Jev's that wait for the owner{}; only the owner answers them. People: {} shown, {} more. \
         {} hidden (the owner's and his agents' names, never listed).\n",
        floor(ask),
        r.people.len(),
        r.people_more,
        r.hidden
    );
    for g in &r.people {
        // What was judged (a person: the kind is code's, never the model's), new or matched, and the real-person
        // score beside Jev's confidence (issue 117).
        let mut line = format!(
            "- {} · {}, {} · {} session{} · {:.2}",
            clean(&g.name),
            if g.kind.is_empty() {
                "person"
            } else {
                g.kind.as_str()
            },
            if g.new {
                "new"
            } else {
                "matched to a held person"
            },
            g.sessions,
            if g.sessions == 1 { "" } else { "s" },
            g.confidence_min
        );
        if (g.confidence_max - g.confidence_min).abs() > 0.005 {
            let _ = write!(line, "–{:.2}", g.confidence_max);
        }
        if !g.bands.is_empty() {
            let _ = write!(line, " · {}", g.bands.join("/"));
        }
        if let (Some(lo), Some(hi)) = (g.real_min, g.real_max) {
            let _ = write!(line, " · real {lo:.2}");
            if (hi - lo).abs() > 0.005 {
                let _ = write!(line, "–{hi:.2}");
            }
        }
        if !g.first_names.is_empty() {
            let names: Vec<String> = g.first_names.iter().map(|n| clean(n)).collect();
            let _ = write!(line, " · first names inside: {}", names.join(", "));
        }
        if !g.ambiguous.is_empty() {
            let names: Vec<String> = g.ambiguous.iter().map(|n| clean(n)).collect();
            let _ = write!(
                line,
                " · AMBIGUOUS, a first name of: {} (never taken in bulk)",
                names.join(", ")
            );
        }
        let _ = write!(line, " · key {}", clean(&g.key));
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// The floor, said when one was set.
fn floor(ask: &Ask) -> String {
    match ask.min_confidence {
        Some(c) => format!(" at {c:.2} or more"),
        None => String::new(),
    }
}

fn profiles(core: &Core, target: Option<&Target>) -> String {
    let list = core.profile_list();
    let mut out = format!(
        "Profiles (the live one is {}: {}):\n",
        list.live, list.live_source
    );
    for p in &list.profiles {
        let _ = write!(
            out,
            "- {}{} · {} · {}",
            p.name,
            if p.live { " (live)" } else { "" },
            p.provider,
            p.model
        );
        if let Some(e) = &p.effort {
            let _ = write!(out, " · effort {e}");
        }
        if let Some(o) = &p.origin {
            let _ = write!(out, " · origin {o}");
        }
        out.push('\n');
    }
    if let Some(t) = target {
        let _ = writeln!(
            out,
            "This conversation runs on {} ({}).",
            t.profile, t.model
        );
    }
    out
}

/// How a provider's key stands, from the board: never the value or why.
fn key_state(core: &Core, secret: &str) -> &'static str {
    match core.secrets.state_of(secret) {
        Some(SecretState::Ready(_)) => "ready",
        Some(SecretState::Resolving) => "still resolving",
        Some(SecretState::Failed(_)) => "not resolved",
        None => "not configured",
    }
}

fn source_of(core: &Core, secret: &str) -> &'static str {
    match core.cfg.secrets.get(secret).map(|r| Source::of(r)) {
        Some(Source::Env) => "environment",
        Some(Source::File) => "file",
        Some(Source::Vault) => "vault",
        None => "nowhere",
    }
}

fn providers(core: &Core) -> String {
    let mut out =
        String::from("Providers (each one's key: its state and where it is read from):\n");
    for (name, p) in &core.cfg.providers {
        let _ = writeln!(
            out,
            "- {name}: key {} · from the {}",
            key_state(core, &p.api_key_secret),
            source_of(core, &p.api_key_secret)
        );
    }
    out
}

fn health(core: &Core) -> String {
    let h = core.health();
    let mut out = String::from("Health:\n");
    let _ = writeln!(
        out,
        "- up {} s · {} sessions · {} turns · {} provider errors · {} ledger rows",
        h.uptime_secs, h.sessions, h.turns, h.provider_errors, h.ledger_rows
    );
    let _ = writeln!(
        out,
        "- kernel {} · turns held {}/{} · {} · a job's default budget ${:.2}",
        if h.kernel.accepting {
            "accepting"
        } else {
            "not accepting"
        },
        u64::from(h.kernel.turns_held) + h.kernel.calls_behind,
        h.kernel.admission_ceiling,
        match h.kernel.spend_limit_usd > 0.0 {
            true => format!(
                "spend limit ${:.2} a conversation",
                h.kernel.spend_limit_usd
            ),
            false => "no spend limit a conversation".to_string(),
        },
        core.cfg.kernel.spend_limit_usd / 4.0
    );
    let failed: Vec<&str> = h.secrets.failed.iter().map(|f| f.name.as_str()).collect();
    let _ = writeln!(
        out,
        "- secrets {} ({} ready, {} resolving{})",
        h.secrets.state,
        h.secrets.ready.len(),
        h.secrets.resolving.len(),
        match failed.is_empty() {
            true => String::new(),
            false => format!(", not resolved: {}", failed.join(", ")),
        }
    );
    let _ = writeln!(out, "- settings: {} ({})", h.config.source, h.config.state);
    out
}

fn build(core: &Core) -> String {
    let h = core.health();
    let mut out = format!("Build: Theseus {} · protocol {}", h.version, h.protocol);
    if let Some(c) = &h.build.commit {
        let _ = write!(out, " · commit {c}");
    }
    out.push('\n');
    if let Some(i) = &h.identity {
        let named = i.name.as_deref().unwrap_or("none");
        let _ = writeln!(
            out,
            "This server's name among others: {named}{}",
            i.name_lacks
                .as_ref()
                .map_or(String::new(), |w| format!(" ({w})"))
        );
        let _ = match i.state.as_str() {
            "ready" => writeln!(out, "Identity: {}, made {} ({}); another program gets both public keys from identity.get, \
                 and a proof of them from identity.prove", i.id, crate::owner_note::day(i.made_at_ms), i.origin),
            s => writeln!(out, "Identity: {s}: {}", i.why.as_deref().unwrap_or_default()),
        };
    }
    out
}

/// The tool's input schema.
pub(super) fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "what": {
                "type": "array",
                "description": "Parts: profiles, providers, health, build, ontology, proposals, person (alone; name or id), sessions (before), process (the daemon's pid, uptime, memory, binary, unit), log (its journal), view (this turn's context), ledger (kind or family `action.`; by kind|tool|day; id jdg_ opens), spend (by day|place|session|model|person|topic). Omit: profiles, providers, health, build.",
                "items": {"type": "string", "enum": ASKABLE}
            },
            "limit": {
                "type": "integer",
                "description": "proposals: at most this many (1-100, 25). log: lines (1-500, 100). ledger: rows (1-100, 20). spend: groups."
            },
            "min_confidence": {
                "type": "number",
                "description": "proposals: only those at least this sure (0-1)."
            },
            "since": {
                "type": "string",
                "description": "log, ledger, spend: only since this: 30m, 2h, 1d, or a UTC time such as 2026-12-05 09:00."
            },
            "match": {
                "type": "string",
                "description": "log: only lines that hold this text (case matters). ontology: only categories whose name or id holds it. Not for ledger or spend."
            },
            "name": {"type": "string"},
            "id": {"type": "string"},
            "before": {"type": "integer"},
            "until": {"type": "string"},
            "kind": {"type": "string", "description": "ledger: a kind, a family (action. or action.*), or several, comma-separated."},
            "session": {"type": "string"},
            "by": {"type": "string"}
        },
        "additionalProperties": false
    })
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ledger;
#[cfg(test)]
mod tests_parts;
#[cfg(test)]
mod tests_person;
#[cfg(test)]
mod tests_refused_shapes;

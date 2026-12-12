//! The `ran` record (`ran.<turn>`, issue 103): what an exchange's own tool calls were, written by code when its
//! turn ends, from the turn's tool-call and tool-result nodes, so that "did I do X?" asked right after a turn
//! reads a true answer. The `did` line ([`super::did`]) is written later by a small model from the person's
//! message and the final reply alone, and never reads the calls; this record sits beside it under its own key.
//! Neither replaces the other: a reader shows the `did` line (or the reply's beginning) and, where the calls may
//! be shown, the calls too.
//!
//! Each call keeps its tool, a short digest of its command or argument, and its outcome. A digest is built by
//! code: a program's argv (a long absolute path shortened to its last part), else the gate's own one-line plan,
//! else the input's first short values. Every value the vault has given is scrubbed first, on each whole
//! argument or value, before anything else changes it; then the argument after a secret-named flag (or a
//! short flag known to take one) is hidden whole, as is the value of `--name=value`, `NAME=value` or a field
//! named like a secret, a URL's credentials, and any word shaped like a secret (`secret_shaped`); an argument
//! holding part of a vault value split across arguments is hidden; the whole line is scrubbed once more; and the
//! digest is cut at [`DIGEST_CHARS`]. At most [`MAX_CALLS`] calls
//! are kept, and how many more there were. Nothing here is sent to a model on its own: the history tool and the
//! ledger look read it, for the owner in a private place only.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_store::{kinds, NewRecord};

use crate::node::{Body, Node, ResultStatus};
use crate::scrub::Scrubber;
use crate::store::Store;

/// A turn's calls: `ran.<turn id>`.
pub const RAN_PREFIX: &str = "ran.";
/// A digest's characters at most.
pub const DIGEST_CHARS: usize = 72;
/// The calls a record keeps at most; the rest are counted.
pub const MAX_CALLS: usize = 24;
/// The calls a line names at most, by default; the rest are counted.
pub const LINE_CALLS: usize = 3;
/// What a masked word reads as.
pub const SECRET: &str = "[secret]";

/// One exchange's calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RanLine {
    pub turn_id: String,
    pub session_id: String,
    pub calls: Vec<Ran>,
    /// Calls past [`MAX_CALLS`], not kept.
    #[serde(default)]
    pub more: u32,
    pub at_ms: u64,
}

/// One call: its tool, its digest, its outcome, and whether its tool only reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    pub tool_use_id: String,
    pub tool: String,
    pub digest: String,
    pub outcome: String,
    #[serde(default)]
    pub read: bool,
}

/// Exchange `turn`'s record, if one was written.
pub fn ran(store: &Store, turn: &str) -> anyhow::Result<Option<RanLine>> {
    store.get_meta(&format!("{RAN_PREFIX}{turn}"))
}

/// Exchange `ex`'s record: the one written as its turn ended, else one built now from the exchange's own nodes
/// (`history_tool::raw::own_nodes`), masked as a written one is: an exchange from before the record was written
/// (build 239) shows its calls too (issue 110). Nothing is written. None when it made no call, its nodes cannot be
/// read, or it is a rebuilt exchange with no message (no run of records to read).
pub fn of_exchange(
    store: &Store,
    ex: &crate::exchange::Exchange,
    scrubber: &Scrubber,
    read: &dyn Fn(&str) -> bool,
) -> Option<RanLine> {
    if let Some(r) = ran(store, &ex.turn_id).ok().flatten() {
        return Some(r);
    }
    // A rebuilt exchange with no message has no run to read: finding its nodes would read its whole session, once for
    // every line of a page (its calls are found by a raw search, `history_tool::raw`).
    if !crate::history_tool::raw::has_run(ex) {
        return None;
    }
    let most = crate::history_tool::raw::RANGE_MOST;
    let (nodes, _) = crate::history_tool::raw::own_nodes(store, ex, most).ok()?;
    of_nodes(
        (&ex.turn_id, &ex.session_id),
        nodes.iter().map(|n| &**n),
        scrubber,
        read,
    )
}

/// A record's record.
pub fn ran_record(r: &RanLine) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&format!("{RAN_PREFIX}{}", r.turn_id)), r)
}

/// Turn `turn`'s calls in `session`, read from its nodes (each call matched to its result by its id), with
/// `read` saying which tools only read. None when the turn made no call.
pub fn of_nodes<'n>(
    (turn, session): (&str, &str),
    nodes: impl Iterator<Item = &'n Node>,
    scrubber: &Scrubber,
    read: &dyn Fn(&str) -> bool,
) -> Option<RanLine> {
    let mut calls: Vec<Ran> = Vec::new();
    let mut results: Vec<(String, String)> = Vec::new();
    for n in nodes.filter(|n| n.turn_id.as_deref() == Some(turn)) {
        match &n.body {
            Body::ToolCall {
                tool_use_id,
                tool,
                input,
                gate,
                ..
            } => {
                let plan = gate.as_ref().and_then(|g| g.plan.as_ref());
                calls.push(Ran {
                    tool_use_id: tool_use_id.clone(),
                    tool: tool.clone(),
                    digest: digest(tool, input, plan.map(|p| p.summary.as_str()), scrubber),
                    outcome: "no result".into(),
                    read: read(tool),
                });
            }
            Body::ToolResult { tool_use_id, .. } => {
                if let Some(o) = outcome(&n.body) {
                    results.push((tool_use_id.clone(), o));
                }
            }
            _ => {}
        }
    }
    if calls.is_empty() {
        return None;
    }
    // A late result of the same call (a job's) arrives after its first: the newest one stands.
    for (id, o) in results {
        if let Some(c) = calls.iter_mut().find(|c| c.tool_use_id == id) {
            c.outcome = o;
        }
    }
    let more = calls.len().saturating_sub(MAX_CALLS);
    calls.truncate(MAX_CALLS);
    Some(RanLine {
        turn_id: turn.into(),
        session_id: session.into(),
        calls,
        more: u32::try_from(more).unwrap_or(u32::MAX),
        at_ms: theseus_protocol::now_unix_ms(),
    })
}

/// A result's outcome in a word or two: a program's exit code, else how the call ended.
pub fn outcome(body: &Body) -> Option<String> {
    let Body::ToolResult {
        status,
        is_error,
        meta,
        ..
    } = body
    else {
        return None;
    };
    let exit = meta.get("exit_code").and_then(Value::as_i64);
    Some(match (status, exit) {
        (ResultStatus::Background, _) => "running as a job".into(),
        (ResultStatus::Ok | ResultStatus::Error, Some(0)) => "ok".into(),
        (ResultStatus::Ok | ResultStatus::Error, Some(code)) => format!("exit {code}"),
        (ResultStatus::Ok, None) if !is_error => "ok".into(),
        (ResultStatus::Ok | ResultStatus::Error, None) => "failed".into(),
        (ResultStatus::Declined, _) => "declined".into(),
        (ResultStatus::Unknown, _) => "outcome unknown".into(),
        (ResultStatus::Cancelled, _) => "cancelled".into(),
    })
}

/// A call's digest: a program's argv (each step's, joined by `&&`), else the plan's line, else the input's first
/// short values. Every value the vault has given is scrubbed first, on each whole argument or value before
/// anything else touches it, so a value holding blanks is still matched whole; then what may be a secret is
/// masked ([`mask_argv`], [`mask`]); then it is one line, cut at [`DIGEST_CHARS`].
pub fn digest(tool: &str, input: &Value, plan: Option<&str>, scrubber: &Scrubber) -> String {
    let raw = match argvs(input) {
        Some(steps) if tool == "proc.run" || tool == "proc.sudo" => steps
            .iter()
            .map(|argv| mask_argv(argv, scrubber))
            .collect::<Vec<_>>()
            .join(" && "),
        _ => match plan.map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => mask(&scrubber.scrub(p).0),
            None => values_line(input, scrubber),
        },
    };
    // Once more on the whole line, before the cut: what joining has put back together (a value split across the
    // input's values) is still matched whole, and never cut into a fragment the scrubber cannot see.
    let one = scrubber.scrub(&raw).0.replace('`', "'");
    super::cut(&one, DIGEST_CHARS)
}

/// A program call's argv, or each of its steps' argv; none for a call that holds neither.
fn argvs(input: &Value) -> Option<Vec<Vec<String>>> {
    let list = |v: &Value| -> Option<Vec<String>> {
        v.as_array().map(|a| {
            a.iter()
                .map(|s| s.as_str().unwrap_or_default().to_string())
                .collect()
        })
    };
    match (input.get("argv"), input.get("steps")) {
        (Some(argv), _) => list(argv).map(|a| vec![a]),
        (None, Some(steps)) => Some(
            steps
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| list(&s["argv"]))
                .collect(),
        ),
        _ => None,
    }
}

/// How a program's flag carries a secret in the argument after it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    /// The whole argument is the secret.
    Whole,
    /// `user:secret`: what follows the first colon.
    AfterColon,
}

/// The short flags that take a secret, by program (its file name): `redis-cli -a`, `sshpass -p`, `curl -u`,
/// and a registry login's `-p` (`docker`, `podman`, `helm`, `nerdctl` with `login` in the argv).
fn short_flag(prog: &str, argv: &[String], flag: &str) -> Option<Next> {
    let login = argv.iter().any(|a| a == "login");
    match (prog, flag) {
        ("redis-cli", "-a") | ("sshpass", "-p") => Some(Next::Whole),
        ("curl", "-u" | "--user") => Some(Next::AfterColon),
        ("docker" | "podman" | "helm" | "nerdctl", "-p") if login => Some(Next::Whole),
        _ => None,
    }
}

/// The most arguments a vault value is looked for across ([`split_values`]).
const SPAN: usize = 8;

/// Which arguments hold part of a vault value split across them (`printf '%s %s' 'correct horse' 'battery
/// staple'`): each run of up to [`SPAN`] arguments, joined by a blank as a shell would print them, is scrubbed,
/// and every argument of the shortest run that holds a value is marked (its start moved right while the run
/// still holds it, so the arguments before the value stay shown). Each argument is already scrubbed alone.
fn split_values(args: &[String], scrubber: &Scrubber) -> Vec<bool> {
    let holds = |run: &[String]| scrubber.scrub(&run.join(" ")).1 > 0;
    let mut hidden = vec![false; args.len()];
    for i in 0..args.len() {
        for j in i + 1..args.len().min(i + SPAN) {
            if holds(&args[i..=j]) {
                let start = (i..j).rev().find(|&k| holds(&args[k..=j])).unwrap_or(i);
                hidden[start..=j].iter_mut().for_each(|h| *h = true);
                break;
            }
        }
    }
    hidden
}

/// A secret flag's value shown: `user:[secret]` for [`Next::AfterColon`] with a colon, else `[secret]`.
fn hidden_value(how: Next, v: &str) -> String {
    match (how, v.split_once(':')) {
        (Next::AfterColon, Some((user, _))) => format!("{user}:{SECRET}"),
        _ => SECRET.into(),
    }
}

/// A program call's argv as one line, masked argument by argument: each argument scrubbed of the vault's
/// values first, whole, and any argument holding part of a vault value split across arguments hidden
/// ([`split_values`]); the argument after a secret-named long flag (`--password`, `--token`, ...) or a short
/// flag that takes one ([`short_flag`]) hidden whole, blanks and all, and so is its value attached (`-uann:pw`,
/// `--user=ann:pw`); `--name=value` and `NAME=value` with a secret's name hide all of the value; `mysql
/// -p<password>` hides what is attached; any other argument is masked word by word ([`mask`]).
pub fn mask_argv(argv: &[String], scrubber: &Scrubber) -> String {
    mask_argv_with(argv, scrubber, false).join(" ")
}

/// [`mask_argv`] as a raw read shows a call (`history_tool::raw`, issue 110): one shown argument for each argument of
/// `argv`, every secret hidden as the digest hides it, and nothing else changed: no path shortened, every blank kept
/// ([`mask_spaced`]).
pub fn mask_argv_raw(argv: &[String], scrubber: &Scrubber) -> Vec<String> {
    mask_argv_with(argv, scrubber, true)
}

/// [`mask_argv`]'s arguments, each shown as the digest shows it, or, `raw`, as [`mask_argv_raw`] does.
fn mask_argv_with(argv: &[String], scrubber: &Scrubber, raw: bool) -> Vec<String> {
    let plain = |a: &str| match raw {
        true => mask_spaced(a),
        false => mask(a),
    };
    let prog = argv
        .first()
        .map(|a| a.rsplit('/').next().unwrap_or(a).to_string())
        .unwrap_or_default();
    let args: Vec<String> = argv.iter().map(|a| scrubber.scrub(a).0).collect();
    let split = split_values(&args, scrubber);
    let mut out: Vec<String> = Vec::new();
    let mut hide: Option<Next> = None;
    for (i, a) in args.iter().enumerate() {
        if let Some(how) = hide.take() {
            out.push(hidden_value(how, a));
            continue;
        }
        if split[i] {
            out.push(SECRET.into());
            continue;
        }
        if i == 0 {
            out.push(plain(a));
            continue;
        }
        if let Some(flag) = a.strip_prefix("--") {
            match flag.split_once('=') {
                Some((name, v)) if secret_name(name) && !v.is_empty() => {
                    out.push(format!("--{name}={SECRET}"));
                    continue;
                }
                Some((name, v)) if !v.is_empty() => {
                    if let Some(how) = short_flag(&prog, argv, &format!("--{name}")) {
                        out.push(format!("--{name}={}", hidden_value(how, v)));
                        continue;
                    }
                }
                None if secret_name(flag) => {
                    out.push(a.clone());
                    hide = Some(Next::Whole);
                    continue;
                }
                _ => {}
            }
        }
        if let Some(how) = short_flag(&prog, argv, a) {
            out.push(a.clone());
            hide = Some(how);
            continue;
        }
        let attached = (a.len() > 2 && !a.starts_with("--"))
            // plain cut: a short flag's two ASCII bytes; `get` is None off a character boundary
            .then(|| a.get(..2).zip(a.get(2..)))
            .flatten();
        if let Some((flag, v)) = attached {
            if let Some(how) = short_flag(&prog, argv, flag) {
                out.push(format!("{flag}{}", hidden_value(how, v)));
                continue;
            }
        }
        let mysql = matches!(
            prog.as_str(),
            "mysql" | "mariadb" | "mysqldump" | "mysqladmin"
        );
        if mysql && a.starts_with("-p") && a.len() > 2 {
            out.push(format!("-p{SECRET}"));
            continue;
        }
        if let Some((name, v)) = a.split_once('=') {
            if !name.contains(char::is_whitespace) && secret_name(name) && !v.is_empty() {
                out.push(format!("{name}={SECRET}"));
                continue;
            }
        }
        out.push(plain(a));
    }
    out
}

/// The input's string and number values, in the order the keys most often name what a call acted on; each
/// scrubbed of the vault's values first, a field whose name is a secret's shown as `[secret]`, the rest masked.
fn values_line(input: &Value, scrubber: &Scrubber) -> String {
    const FIRST: [&str; 10] = [
        "path", "url", "query", "repo", "words", "open", "what", "kind", "name", "id",
    ];
    let Some(m) = input.as_object() else {
        return String::new();
    };
    let shown = |k: &str, v: &Value| -> Option<String> {
        let text = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Array(a) => a
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(","),
            _ => return None,
        };
        if text.trim().is_empty() {
            return None;
        }
        Some(match secret_name(k) {
            true => SECRET.into(),
            false => mask(&scrubber.scrub(&text).0),
        })
    };
    let named = FIRST
        .iter()
        .filter_map(|k| m.get(*k).and_then(|v| shown(k, v)));
    let rest = (m.iter())
        .filter(|(k, _)| !FIRST.contains(&k.as_str()))
        .filter_map(|(k, v)| shown(k, v));
    named.chain(rest).take(3).collect::<Vec<_>>().join(" ")
}

/// Names a flag or a variable holds a secret under.
const SECRET_NAMES: [&str; 9] = [
    "token",
    "secret",
    "passw",
    "passphrase",
    "apikey",
    "api-key",
    "api_key",
    "credential",
    "auth",
];

pub(crate) fn secret_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    SECRET_NAMES.iter().any(|s| n.contains(s))
        || n == "key"
        || n.ends_with("_key")
        || n.ends_with("-key")
}

/// `text`, its words split at blanks, each masked: a word shaped like a secret; the value of `--flag=value` or
/// `NAME=value` whose name holds a secret's; the word after such a flag, and the value after `Bearer`, `Basic`
/// or an `Authorization:` header (its scheme word kept); a URL's credentials. The words are joined by single
/// blanks.
pub fn mask(text: &str) -> String {
    masked_words(text.split_whitespace(), false).join(" ")
}

/// [`mask`], every blank between the words kept as it was (line breaks too), and no path shortened: a raw read shows a
/// call's input as it was written, only its secrets masked (`history_tool::raw`, issue 110).
pub fn mask_spaced(text: &str) -> String {
    // The text as runs: a blank run, then a word, and so on; a word is masked as `mask` masks it.
    let mut runs: Vec<(bool, &str)> = Vec::new();
    let mut start = 0;
    let mut blank = None;
    for (i, c) in text.char_indices() {
        let b = c.is_whitespace();
        if blank.is_some_and(|was| was != b) {
            runs.push((blank == Some(true), &text[start..i]));
            start = i;
        }
        blank = Some(b);
    }
    if let Some(b) = blank {
        runs.push((b, &text[start..]));
    }
    let words = runs.iter().filter(|(b, _)| !b).map(|(_, w)| *w);
    let mut masked = masked_words(words, true).into_iter();
    runs.iter()
        .map(|(b, r)| match b {
            true => (*r).to_string(),
            false => masked.next().unwrap_or_default(),
        })
        .collect()
}

/// The words of [`mask`] and [`mask_spaced`], each masked, one for each word given; `raw` keeps a long path whole.
fn masked_words<'a>(words: impl Iterator<Item = &'a str>, raw: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut hide_next = false;
    for w in words {
        let lower = w.to_ascii_lowercase();
        let bare = lower.trim_matches(|c| matches!(c, '"' | '\'' | ':'));
        // A scheme word keeps the value after it hidden: `Authorization: Bearer <value>`.
        if matches!(bare, "bearer" | "basic" | "authorization") || (hide_next && bare == "token") {
            out.push(w.into());
            hide_next = true;
            continue;
        }
        if hide_next {
            out.push(SECRET.into());
            hide_next = false;
            continue;
        }
        if let Some(flag) = w.strip_prefix("--").filter(|f| !f.contains('=')) {
            out.push(w.into());
            hide_next = secret_name(flag);
            continue;
        }
        out.push(mask_word(w, raw));
    }
    out
}

fn mask_word(w: &str, raw: bool) -> String {
    if let Some((name, value)) = w.split_once('=') {
        let name_bare = name.trim_start_matches('-');
        if !value.is_empty() && secret_name(name_bare) {
            return format!("{name}={SECRET}");
        }
    }
    if let Some((scheme, rest)) = w.split_once("://") {
        if let Some((cred, host)) = rest.split_once('@').filter(|(c, _)| !c.contains('/')) {
            if !cred.is_empty() {
                return format!("{scheme}://{SECRET}@{}", mask_word(host, raw));
            }
        }
    }
    if crate::rsi::mine::read::secret_shaped(w) {
        return SECRET.into();
    }
    match raw {
        true => w.to_string(),
        false => short_path(w),
    }
}

/// A long absolute path as its last part (`…/name`): the digest names what was acted on, not where it lives.
fn short_path(w: &str) -> String {
    let parts = w.split('/').filter(|p| !p.is_empty()).count();
    match (
        w.starts_with('/'),
        parts > 2,
        w.rsplit('/').find(|p| !p.is_empty()),
    ) {
        (true, true, Some(last)) => format!("\u{2026}/{last}"),
        _ => w.to_string(),
    }
}

/// The record as one line: at most `most` calls, those matching `words` first (any of its words, in a digest
/// or a tool's name, any case), then calls that change something, then reads, shown in the order they ran,
/// each as ``tool `digest`: outcome``, and how many more there were.
pub fn line(r: &RanLine, most: usize, words: &[String]) -> String {
    let words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let hits = |c: &Ran| {
        let hay = format!("{} {}", c.tool, c.digest).to_lowercase();
        words.iter().any(|w| hay.contains(w.as_str()))
    };
    let mut order: Vec<usize> = (0..r.calls.len()).collect();
    order.sort_by_key(|&i| {
        let c = &r.calls[i];
        (!hits(c), c.read, i)
    });
    let mut chosen: Vec<usize> = order.into_iter().take(most).collect();
    chosen.sort_unstable();
    let mut out = chosen
        .iter()
        .map(|&i| {
            let c = &r.calls[i];
            format!("{} `{}`: {}", c.tool, c.digest, c.outcome)
        })
        .collect::<Vec<_>>()
        .join("; ");
    let left = (r.calls.len() - chosen.len()) as u64 + u64::from(r.more);
    if left > 0 {
        out.push_str(&format!(
            "; {left} more call{}",
            if left == 1 { "" } else { "s" }
        ));
    }
    out
}

/// Whether every word of `words` is in one of the record's calls (any case): a words search's other way in.
pub fn matches(r: &RanLine, words: &[String]) -> bool {
    !words.is_empty()
        && words.iter().all(|w| {
            let w = w.to_lowercase();
            r.calls.iter().any(|c| {
                format!("{} {}", c.tool, c.digest)
                    .to_lowercase()
                    .contains(&w)
            })
        })
}

/// The call `tool_use_id` of exchange `turn`'s record, if both are on record.
pub fn call(store: &Store, turn: &str, tool_use_id: &str) -> Option<Ran> {
    ran(store, turn)
        .ok()
        .flatten()?
        .calls
        .into_iter()
        .find(|c| c.tool_use_id == tool_use_id)
}

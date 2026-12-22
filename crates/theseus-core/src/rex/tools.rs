//! The Rex tools (issue 83, line 2): the owner's own, in his own private place.
//!
//! - `rex.list`: every session of a server and its panes, each with its label, its id and what its
//!   program reports (one Lua listing, `SNAPSHOT_LUA`).
//! - `rex.read`: a pane's screen, its last lines (`rex capture --trim`), capped twice (here, and as
//!   every tool result is), scrubbed as every result is, and marked outside text.
//! - `rex.open`: a new pane running a command, placed in a new session (`rex new`), a new window in a
//!   named session (`rex run --session`), or split beside a pane named by its block id (`rex run
//!   --split <side> --block <pane>`; issue 138).
//! - `rex.type`: text typed into a pane (`rex send`), and Enter after it if asked.
//! - `rex.key`: keys pressed in a pane (`rex send-key`), such as `enter` or `ctrl+c`.
//!
//! **Who.** All five are refused at the gate, before any card, unless the turn is the owner's own
//! in a private place (the settings' wall, `config_change::wall`: never a shared place, a task, a
//! routine's run, the self loop, a job or a connected client, and never another participant's turn
//! in a channel he trusts) and its message did not come through an agent's process. A shared place
//! is not offered them (`places::offered`). The wall is asked again where an approved call runs.
//!
//! **Every act asks by default** ([`asks`]): `rex.open`, `rex.type` and `rex.key` take `approve`
//! after every layer of the gate, so no posture, grant, mode, routine, standing record, allow list or
//! judgment lowers it. One press runs one call. Only the owner's own press of Approve answers the
//! card (his DM, his terminal or the web UI; never an agent's process, never a channel, never a yes
//! in words: [`BY_PRESS`]). The card shows the exact text (every character a surface would not show
//! written out), the pane by its id and the names a listing last saw for it, the server by its name
//! and address, and where a new pane goes ([`preview`]).
//!
//! **Told, on the owner's own line** (issue 138; `told.rs`): only his own `[policy.tools]` line for
//! the act saying `notify` (the settings refuse any other but `approve`: `config::rex`) makes it run
//! without a card, and he is told at once, before `rex` runs, with the card's own words
//! ([`Ran::Told`]): in the place the card would have gone, or, in a session with no place (his
//! terminal, the web UI), as a `policy.notified` of its own (`by: rex`) and its `tool.notified` row.
//! A notice that cannot be written, or a place that cannot be looked up, refuses the act. The floor keeps the card whatever the line says: the session's `injection`
//! label, outside text in it with no content verdict, or words too long for one notice
//! (`told::floor`). The wall below runs before all of it, so a told act is refused where a carded one
//! is.
//!
//! **Reads** follow the place rule and the policy as every read does: no card at the default
//! posture.
//!
//! **Which pane.** An act names a pane by its block id (`block:<uuid>`, from `rex_list`), never by a
//! label, so the pane on the card is the pane that is typed into. A server is one `[rex.servers]`
//! names, by its name; with one named, it is the default.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::{Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use super::{one_line, Board, Rex, KEY, LIST, OPEN, READ, TYPE};
use crate::policy::{Decision, Posture};
use crate::toolrun::TurnCtx;

/// What a yes typed or spoken in words is told.
pub const BY_PRESS: &str = "typing into, pressing keys in or opening a pane of a terminal multiplexer is the \
     owner's own press of Approve on its card, or `theseus answer` from his own terminal: a yes in words does not count";

/// Why the gate asks, at every posture.
const ASKS: &str =
    "a Rex pane is the owner's own terminal: every call waits for his own press, and no \
     setting but his own [policy.tools] line for it lowers that";

/// What a read's lines default to, and the most it gives.
pub const READ_LINES: usize = 60;
pub const READ_MAX_LINES: usize = 400;
/// The most characters a read gives, after its lines are cut (the newest part is kept).
pub const READ_BYTES: usize = 32 * 1024;
/// The most characters `rex.type` types in one call, and keys `rex.key` presses.
pub const TYPE_CHARS: usize = 4000;
pub const MAX_KEYS: usize = 16;
/// The most characters a card shows of the text or the command, every unseen character written
/// out: a call whose text shows longer is refused, so a card never cuts what is sent.
pub const SHOWN_CHARS: usize = 8000;

/// Where a card's server is kept, by the question's id: what the owner was shown is what is reached.
pub const CARD_KEY: &str = "rex.card.";

/// Register the five tools on a daemon started from a settings file that names a Rex server, as the
/// owner's other tools are registered: a default config names none, so a request's tools are not
/// moved by them.
pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if (cfg.config_file.is_some() || cfg.config_copy.is_some()) && cfg.rex.any() {
        for name in super::NAMES {
            r.register(Arc::new(RexTool(name)));
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    pane: Option<String>,
    #[serde(default)]
    lines: Option<usize>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    argv: Option<Vec<String>>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    enter: bool,
    #[serde(default)]
    keys: Option<Vec<String>>,
    #[serde(default)]
    placement: Option<String>,
    #[serde(default)]
    direction: Option<String>,
}

/// Where `rex.open` may put its pane (issue 138), and the sides of a split.
pub const PLACEMENTS: [&str; 3] = ["new_session", "window", "split"];
pub const DIRECTIONS: [&str; 4] = ["right", "left", "above", "below"];

/// Where `rex.open` puts its pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place<'a> {
    /// A new session, named `label` (`rex new`): the default with no `session`.
    Session,
    /// A new window in the session `session` names (`rex run --session`): the default when one is
    /// named.
    Window(&'a str),
    /// A new pane beside a pane, named by its block id, on one of its sides (`rex run --split
    /// <direction> --block <pane>`).
    Split(&'a str, &'a str),
}

/// The placement `rex.open`'s input asks for, checked: a window names its session, a split its pane
/// (by its block id, never a label) and its side, and nothing is given that its placement does not
/// take.
fn place(i: &Input) -> Result<Place<'_>, String> {
    let default = match i.session {
        Some(_) => "window",
        None => "new_session",
    };
    let p = i.placement.as_deref().unwrap_or(default);
    if i.direction.is_some() && p != "split" {
        return Err("invalid input: `direction` is for placement \"split\"".into());
    }
    if i.pane.is_some() && p != "split" {
        return Err(
            "invalid input: `pane` names the pane a split goes beside: give it with placement \"split\""
                .into(),
        );
    }
    match p {
        "new_session" if i.session.is_some() => {
            Err("invalid input: a new session takes no `session` (`label` \
             names it); placement \"window\" opens a window in a session"
                .into())
        }
        "new_session" => Ok(Place::Session),
        "window" => match i.session.as_deref() {
            Some(s) => Ok(Place::Window(s)),
            None => Err(
                "invalid input: placement \"window\" opens a window in a session: name it with \
                 `session` (a label or id from rex_list)"
                    .into(),
            ),
        },
        "split" => {
            if i.session.is_some() {
                return Err(
                    "invalid input: a split goes in the session of the pane it goes beside: give \
                     `pane` and `direction`, not `session`"
                        .into(),
                );
            }
            let pane = i.pane.as_deref().ok_or(
                "invalid input: a split names the pane it goes beside by its id (`pane`: `block:...`, from \
                 rex_list)",
            )?;
            let pane = pane_id(Some(pane))?;
            match i.direction.as_deref() {
                Some(d) if DIRECTIONS.contains(&d) => Ok(Place::Split(pane, d)),
                Some(d) => Err(format!(
                    "invalid input: `direction` is right, left, above or below, not {:?}",
                    one_line(d, 20)
                )),
                None => Err(
                    "invalid input: a split needs its `direction`: right, left, above or below"
                        .into(),
                ),
            }
        }
        other => Err(format!(
            "invalid input: `placement` is new_session, window or split, not {:?}",
            one_line(other, 20)
        )),
    }
}

/// A split's side in words: "to the right of", "above".
fn side(direction: &str) -> &'static str {
    match direction {
        "right" => "to the right of",
        "left" => "to the left of",
        "above" => "above",
        _ => "below",
    }
}

/// Each tool's input, read and checked: what it may name and how long.
fn parse(tool: &str, input: &Value) -> Result<Input, String> {
    let i: Input =
        serde_json::from_value(input.clone()).map_err(|e| format!("invalid input: {e}"))?;
    let given = |k: bool, n: &str| match k {
        true => Err(format!("invalid input: {tool} takes no `{n}`")),
        false => Ok(()),
    };
    if tool != READ {
        given(i.lines.is_some(), "lines")?;
    }
    if tool != OPEN {
        given(i.session.is_some(), "session")?;
        given(i.label.is_some(), "label")?;
        given(i.argv.is_some() || i.command.is_some(), "command")?;
        given(i.cwd.is_some(), "cwd")?;
        given(i.placement.is_some(), "placement")?;
        given(i.direction.is_some(), "direction")?;
    }
    if tool != TYPE {
        given(i.text.is_some(), "text")?;
        given(i.enter, "enter")?;
    }
    if tool != KEY {
        given(i.keys.is_some(), "keys")?;
    }
    match tool {
        LIST => given(i.pane.is_some(), "pane")?,
        // A split's pane is its placement's to check.
        OPEN => {}
        _ => {
            pane_id(i.pane.as_deref())?;
        }
    }
    match tool {
        OPEN => {
            place(&i)?;
            if shown_argv(&program(&i)?).chars().count() > SHOWN_CHARS {
                return Err(format!(
                    "invalid input: the command is at most {SHOWN_CHARS} characters as its card shows it"
                ));
            }
            for (n, v) in [
                ("session", &i.session),
                ("label", &i.label),
                ("cwd", &i.cwd),
            ] {
                if let Some(v) = v {
                    plain_word(n, v)?;
                }
            }
        }
        TYPE => match i.text.as_deref() {
            Some(t)
                if !t.is_empty()
                    && t.chars().count() <= TYPE_CHARS
                    && shown(t).chars().count() <= SHOWN_CHARS => {}
            _ => {
                return Err(format!(
                    "invalid input: `text` is 1 to {TYPE_CHARS} characters, and at most {SHOWN_CHARS} as its \
                     card shows it"
                ))
            }
        },
        KEY => keys(&i)?,
        _ => {}
    }
    Ok(i)
}

/// A pane, as an act names it: its block id.
fn pane_id(p: Option<&str>) -> Result<&str, String> {
    let p = p.ok_or("invalid input: name the pane by its id (`block:...`, from rex_list)")?;
    let ok = p.strip_prefix("block:").is_some_and(|r| {
        !r.is_empty() && r.len() <= 64 && r.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
    });
    match ok {
        true => Ok(p),
        false => Err(format!(
            "invalid input: `pane` is a pane's id as rex_list gives it (`block:` and its uuid), not {:?}",
            one_line(p, 80)
        )),
    }
}

/// A session, a label or a directory: printable, at most 256 characters, not an option.
fn plain_word(name: &str, v: &str) -> Result<(), String> {
    if v.trim().is_empty() || v.len() > 256 || v.starts_with('-') || v.chars().any(char::is_control)
    {
        return Err(format!(
            "invalid input: `{name}` is 1 to 256 printable characters and does not begin with `-`"
        ));
    }
    Ok(())
}

/// What `rex.open` runs: `argv`, or `command` in `/bin/sh -c`.
fn program(i: &Input) -> Result<Vec<String>, String> {
    const ONE_OF: &str =
        "give exactly one of argv (one program, no shell) and command (a line run in sh)";
    match (&i.argv, &i.command) {
        (Some(_), Some(_)) | (None, None) => Err(format!("invalid input: {ONE_OF}")),
        (Some(a), None) if a.first().is_none_or(|p| p.trim().is_empty()) => {
            Err("invalid input: argv must name a program".into())
        }
        (Some(a), None) if a.iter().map(String::len).sum::<usize>() > TYPE_CHARS => Err(format!(
            "invalid input: argv is at most {TYPE_CHARS} characters"
        )),
        (Some(a), None) => Ok(a.clone()),
        (None, Some(c)) if c.trim().is_empty() || c.len() > TYPE_CHARS => Err(format!(
            "invalid input: command is 1 to {TYPE_CHARS} characters"
        )),
        (None, Some(c)) => Ok(vec!["/bin/sh".into(), "-c".into(), c.clone()]),
    }
}

/// `rex.key`'s keys, in Rex's key syntax: letters, digits, `+`, `_`, `-` and brackets.
fn keys(i: &Input) -> Result<(), String> {
    let ks = i.keys.as_deref().unwrap_or_default();
    let ok = |k: &String| {
        (1..=32).contains(&k.len())
            && !k.starts_with('-')
            && k.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+_-[]".contains(&b))
    };
    match !ks.is_empty() && ks.len() <= MAX_KEYS && ks.iter().all(ok) {
        true => Ok(()),
        false => Err(format!(
            "invalid input: `keys` is 1 to {MAX_KEYS} keys in Rex's syntax, such as enter, ctrl+c, up, y"
        )),
    }
}

/// The text as the owner reads it on a card: every character as it is, except one a surface would
/// not show (a line break, a tab, an escape, a zero-width mark), which is written out.
pub fn shown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => out.push_str(&theseus_protocol::diff::post_shown(&c.to_string())),
        }
    }
    out
}

/// A program and its arguments as a card shows them: each word as a shell would need it quoted
/// (plain when it needs none), every unseen character written out, so two commands never show alike.
pub fn shown_argv(argv: &[String]) -> String {
    argv.iter()
        .map(|w| {
            let plain = !w.is_empty()
                && w.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c));
            match plain {
                true => w.clone(),
                false => format!("'{}'", shown(w).replace('\'', r"'\''")),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The server a call names, or the one the settings name when they name one; with its address.
fn server_of(board: &Board, i: &Input) -> Result<Rex, String> {
    let names: Vec<&String> = board.cfg.servers.keys().collect();
    let name = match (&i.server, names.as_slice()) {
        (Some(s), _) => s.clone(),
        (None, [one]) => (*one).clone(),
        (None, []) => return Err("no Rex server is named in [rex.servers]".into()),
        (None, many) => {
            return Err(format!(
                "name the server: one of {}",
                many.iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
    };
    board.rex(&name).ok_or_else(|| {
        format!(
            "{:?} is not a server [rex.servers] names; the ones named: {}",
            one_line(&name, 40),
            names
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

/// The pane as a card and a result name it: its names, when a listing saw them, and its id.
fn pane_words(board: &Board, server: &str, pane: &str) -> String {
    match board.named(server, pane) {
        Some(n) => format!(
            "the pane \u{201c}{}\u{201d} in session \u{201c}{}\u{201d} ({pane})",
            one_line(&n.pane, 60),
            one_line(&n.session, 60)
        ),
        None => format!("the pane {pane} (its name not yet listed: rex_list lists it)"),
    }
}

/// One call's words, for its plan, its card and its line: what it does, where, and exactly what. The
/// text an act sends, or the command it runs, is on a line of its own, whole.
fn summary(board: Option<&Board>, tool: &str, i: &Input) -> String {
    let kept = board.and_then(|b| server_of(b, i).ok()).map(|r| Shown {
        server: r.name,
        address: r.server,
    });
    summary_on(board, kept.as_ref(), tool, i)
}

/// [`summary`], naming the server `on` (an act's card names the server it kept).
fn summary_on(board: Option<&Board>, on: Option<&Shown>, tool: &str, i: &Input) -> String {
    let server = on.map(|s| s.server.clone());
    let on = match on {
        Some(s) => format!("Rex server {} ({})", s.server, s.address),
        None => format!(
            "Rex server {}",
            i.server.as_deref().unwrap_or("(the one the settings name)")
        ),
    };
    let pane = |p: &str| match (board, &server) {
        (Some(b), Some(s)) => pane_words(b, s, p),
        _ => format!("the pane {p}"),
    };
    let p = i.pane.as_deref().unwrap_or_default();
    match tool {
        LIST => format!("list the sessions and panes of {on}"),
        READ => format!(
            "read the last {} lines of {} on {on}",
            i.lines.unwrap_or(READ_LINES).min(READ_MAX_LINES),
            pane(p)
        ),
        TYPE => format!(
            "type into {} on {on}{}, exactly:\n{}",
            pane(p),
            if i.enter { ", then press Enter" } else { "" },
            shown(i.text.as_deref().unwrap_or_default()),
        ),
        KEY => format!(
            "press these keys in {} on {on}:\n{}",
            pane(p),
            i.keys.as_deref().unwrap_or_default().join(" "),
        ),
        _ => {
            let run = program(i).map(|a| shown_argv(&a)).unwrap_or_default();
            let labelled = i
                .label
                .as_deref()
                .map(|l| format!(", labelled \u{201c}{}\u{201d}", shown(l)))
                .unwrap_or_default();
            let at = match place(i) {
                Ok(Place::Window(s)) => {
                    format!(
                        "a new window in session \u{201c}{}\u{201d}{labelled}",
                        shown(s)
                    )
                }
                Ok(Place::Split(p, d)) => {
                    format!("a new pane split {} {}{labelled}", side(d), pane(p))
                }
                Ok(Place::Session) | Err(_) => format!(
                    "a new session \u{201c}{}\u{201d}",
                    shown(i.label.as_deref().unwrap_or("theseus"))
                ),
            };
            let cwd = i
                .cwd
                .as_deref()
                .map(|c| format!(", in {}", shown(c)))
                .unwrap_or_default();
            format!("open {at} on {on}{cwd}, running:\n{run}")
        }
    }
}

/// One Rex tool, by its name.
pub struct RexTool(pub &'static str);

impl Tool for RexTool {
    fn name(&self) -> &'static str {
        self.0
    }

    fn description(&self) -> &'static str {
        match self.0 {
            LIST => "List the owner's Rex terminal multiplexer: each session, its panes with their labels and ids, and what each pane's program reports (working, blocked with its message, done). Only in his own private conversation. `server` names one from the settings; with one named, it is the default.",
            READ => "Read a Rex pane's screen: its last `lines` lines (default 60, at most 400), scrubbed and capped. The pane is its id from rex_list (`block:...`). Only in the owner's own private conversation; what a screen says is outside text.",
            OPEN => "Open a new Rex pane running a command. `placement`: new_session (a new session named `label`; the default with no `session`), window (a new window in `session`, a label or id from rex_list; the default when `session` is given), or split (beside the pane `pane`, its id from rex_list, on the side `direction`: right, left, above or below). `argv` runs one program; `command` runs a line in sh. The owner sees the exact command, where it opens and the server: on a card he presses (one press runs one call), or as a notice when his own settings say so.",
            TYPE => "Type text into a Rex pane, such as an answer to a program that waits on a question; `enter` presses Enter after it. The pane is its id from rex_list. The owner sees the exact text, the pane and the server: on a card he presses (one press runs one call), or as a notice when his own settings say so.",
            _ => "Press keys in a Rex pane, in Rex's key syntax: enter, escape, tab, up, down, ctrl+c, y. The pane is its id from rex_list. The owner sees the keys, the pane and the server: on a card he presses (one press runs one call), or as a notice when his own settings say so.",
        }
    }

    fn input_schema(&self) -> Value {
        let server = json!({"type": "string", "description": "The server's name in the settings ([rex.servers]); default: the one named, when one is."});
        let pane = json!({"type": "string", "description": "The pane's id from rex_list: `block:` and its uuid."});
        let (props, required) = match self.0 {
            LIST => (json!({"server": server}), json!([])),
            READ => (
                json!({"server": server, "pane": pane, "lines": {"type": "integer", "minimum": 1, "maximum": READ_MAX_LINES, "description": "How many of the screen's last lines (default 60)."}}),
                json!(["pane"]),
            ),
            OPEN => (
                json!({
                    "server": server,
                    "placement": {"type": "string", "enum": PLACEMENTS, "description": "Where the pane opens: new_session, window (in `session`) or split (beside `pane`, on the side `direction`). Default: window when `session` is given, else new_session."},
                    "session": {"type": "string", "description": "For a window: the session to open it in, by its label or id from rex_list."},
                    "pane": {"type": "string", "description": "For a split: the pane it goes beside, by its id from rex_list (`block:` and its uuid)."},
                    "direction": {"type": "string", "enum": DIRECTIONS, "description": "For a split: the side of `pane` the new pane goes on."},
                    "label": {"type": "string", "description": "The new pane's label (and a new session's name)."},
                    "argv": {"type": "array", "items": {"type": "string"}, "minItems": 1, "description": "One program and its arguments, run with no shell. Give exactly one of argv and command."},
                    "command": {"type": "string", "description": "A line run in sh."},
                    "cwd": {"type": "string", "description": "The directory it starts in."}
                }),
                json!([]),
            ),
            TYPE => (
                json!({"server": server, "pane": pane, "text": {"type": "string", "minLength": 1, "maxLength": TYPE_CHARS, "description": "The exact text typed, as a person would type it."}, "enter": {"type": "boolean", "description": "Press Enter after the text."}}),
                json!(["pane", "text"]),
            ),
            _ => (
                json!({"server": server, "pane": pane, "keys": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": MAX_KEYS, "description": "The keys, in order, in Rex's syntax (enter, ctrl+c, up, y)."}}),
                json!(["pane", "keys"]),
            ),
        };
        json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
    }

    fn class(&self) -> ToolClass {
        match self.0 {
            LIST | READ => ToolClass::Read,
            _ => ToolClass::Run,
        }
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        match self.0 {
            LIST | READ => Retry::SafeToRepeat,
            _ => Retry::NonRepeatable,
        }
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = parse(self.0, input)?;
        Ok(Plan {
            summary: summary(None, self.0, &i),
            authority: super::is_act(self.0).then(|| ASKS.into()),
            ..Default::default()
        })
    }
}

/// The decision for a call of `tool`: for an act of Rex's, `approve` whatever came before, with its
/// own reason; any other call's, as it was. The gate applies it after every layer.
pub fn asks(tool: &str, d: Decision, summary: &str) -> Decision {
    if !super::is_act(tool) {
        return d;
    }
    Decision {
        posture: Posture::Approve,
        reason: format!("{summary}: {tool} — approve ({ASKS})"),
        notify: None,
        floor: false,
        granted: None,
        outside: d.outside,
        own_text: d.own_text,
    }
}

/// Why this turn may not call `tool`, or none (always none for any other tool): the settings' wall,
/// then an agent's input.
pub fn refusal(tc: &TurnCtx<'_>, tool: &str) -> Option<String> {
    refusal_since(tc, tool, None)
}

/// [`refusal`], for an approved call asked again where it runs (`since`: its `tool_use_id`).
fn refusal_since(tc: &TurnCtx<'_>, tool: &str, since: Option<&str>) -> Option<String> {
    if !super::is_tool(tool) {
        return None;
    }
    if let Some(why) = crate::config_change::wall::refusal_since(tc, since) {
        return Some(crate::config_change::wall::words(
            why,
            tool,
            "reach the owner's terminal panes",
        ));
    }
    let kept = tc
        .store
        .get_meta::<String>(&crate::rpc::agent_input_key(tc.session_id))
        .ok()
        .flatten();
    tc.sink.agent.clone().or(kept).map(|agent| {
        format!(
            "{tool} is the owner's own act, and this message came through a process that is not his own hand \
             ({agent}): it is not offered. The owner asks in his own words, from a DM, his own terminal or the web UI"
        )
    })
}

/// The server an act's card showed, kept by its question's id.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Shown {
    pub server: String,
    pub address: String,
}

/// A card's preview: the call's own words, whole (`post`: every surface shows it uncut). An act's
/// server is kept under the question's id (`asked`) the first time, and every drawing of the card
/// names the server kept, so what the owner presses for is the server the run reaches, or none
/// ([`run`]).
pub fn preview(
    board: &Board,
    store: Option<&crate::store::Store>,
    tool: &str,
    input: &Value,
    asked: &str,
) -> Option<theseus_protocol::ConfirmPreview> {
    let i = parse(tool, input).ok()?;
    if !super::is_act(tool) {
        return Some(theseus_protocol::ConfirmPreview {
            kind: theseus_protocol::ConfirmPreview::TEXT.into(),
            body: summary(Some(board), tool, &i),
        });
    }
    let key = format!("{CARD_KEY}{asked}");
    let store = store?;
    let kept = match store.get_meta::<Shown>(&key).ok()? {
        Some(k) => k,
        None => {
            let rex = server_of(board, &i).ok()?;
            let shown = Shown {
                server: rex.name,
                address: rex.server,
            };
            store.put_meta(&key, &shown).ok()?;
            shown
        }
    };
    Some(theseus_protocol::ConfirmPreview {
        kind: theseus_protocol::ConfirmPreview::POST.into(),
        body: summary_on(Some(board), Some(&kept), tool, &i),
    })
}

/// The card's plain line: what it does and where; the exact text is the preview's.
pub fn plain(tool: &str, input: &Value) -> String {
    match parse(tool, input) {
        Ok(i) => one_line(&summary(None, tool, &i), 300),
        Err(_) => format!("{tool} on a Rex pane"),
    }
}

/// How an act came to run, as its runtime read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    /// The owner pressed Approve on its card.
    Pressed,
    /// Told (issue 138): the owner's own `[policy.tools]` line says `notify` (its words, as the
    /// notice names it), and the floor was clear when it was asked again where the call runs
    /// (`told.rs`).
    Told(String),
    /// It was to be told, and the floor holds now, or the line no longer says `notify`: why.
    Held(String),
    /// Neither pressed nor told.
    Unasked,
}

/// The notice a told act posts (`told::notice`), drawn with the server the settings name now and
/// scrubbed as a card's preview is; none for an input that does not parse or names no server.
pub fn told_notice(
    board: &Board,
    scrubber: &crate::scrub::Scrubber,
    tool: &str,
    input: &Value,
) -> Option<String> {
    let words = card_words(board, tool, input)?;
    Some(scrubber.scrub(&super::told::notice(tool, &words)).0)
}

/// A told act's card words, as its card would draw them now: the exact text with every unseen
/// character written out, the command shell-quoted, the pane by its id with the names a listing saw,
/// the server by its name and address, and where a new pane goes. Unscrubbed.
fn card_words(board: &Board, tool: &str, input: &Value) -> Option<String> {
    let i = parse(tool, input).ok()?;
    let rex = server_of(board, &i).ok()?;
    let on = Shown {
        server: rex.name,
        address: rex.server,
    };
    Some(summary_on(Some(board), Some(&on), tool, &i))
}

/// The owner's own notice of a told act in a session with no place of its own (the terminal, the
/// web UI; issue 138, the review of round 1): `policy.notified`, `by: rex`, whose summary is the
/// card's words, scrubbed as a card's preview is. The CLI prints it as its `! notified:` lines, the
/// chat as the told act's lines, and the web UI reads its `tool.notified` row.
fn told_here(
    board: &Board,
    tc: &TurnCtx<'_>,
    tool: &str,
    input: &Value,
    (setting, tool_use_id, correlation_id): (&str, &str, &str),
) -> Option<theseus_protocol::PolicyNotified> {
    let words = card_words(board, tool, input)?;
    Some(theseus_protocol::PolicyNotified {
        session_id: tc.session_id.into(),
        turn_id: tc.turn_id.into(),
        tool_use_id: tool_use_id.into(),
        correlation_id: correlation_id.into(),
        tool: tool.into(),
        input: input.clone(),
        summary: tc.scrubber.scrub(&words).0,
        notice: theseus_protocol::Notice {
            kind: "notify".into(),
            setting: setting.into(),
            rule: format!("{tool} — notify ({setting})"),
        },
        granted: None,
        task: None,
        by: Some(theseus_protocol::PolicyNotified::BY_REX.into()),
        judgment: None,
    })
}

/// A test's seam: the sessions whose next lookup of their place fails, as an unreadable outbox does.
#[cfg(test)]
static PLACE_FAULT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Make the next lookup of `session`'s place by a told act fail (a test's).
#[cfg(test)]
pub(crate) fn fail_next_place_lookup(session: &str) {
    PLACE_FAULT
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(session.into());
}

/// Where a told act's notice goes: the session's own place, or none for a session that has no place
/// (the terminal, the web UI). `Err` when the outbox could not say (its index unreadable), which is
/// never read as "no place" (the review of round 1): `Outbox::target` would make it `None`.
fn place_of(tc: &TurnCtx<'_>) -> anyhow::Result<Option<String>> {
    #[cfg(test)]
    {
        let mut faults = PLACE_FAULT.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(i) = faults.iter().position(|s| s == tc.session_id) {
            faults.remove(i);
            anyhow::bail!("the outbox's index could not be read");
        }
    }
    tc.outbox.try_target(tc.session_id)
}

/// Tell the owner of a told act, before rex runs, with the card's words: in the place its card would
/// have gone, or, for a session with no place of its own (the terminal, the web UI), as its own
/// `policy.notified` and `tool.notified` row, written in a frame of its own ([`told_here`]). `Err`
/// when the notice could not be written, or where it goes could not be read: then nothing is sent.
/// `call` is the owner's line's words and the call's (`tool_use_id`, correlation id).
fn tell(
    board: &Board,
    tc: &TurnCtx<'_>,
    tool: &str,
    input: &Value,
    call: (&str, &str, &str),
) -> Result<(), String> {
    let text = told_notice(board, tc.scrubber, tool, input)
        .filter(|n| super::told::fits(n))
        .ok_or_else(|| {
            format!(
                "Refused: {tool}'s notice could not show all of it in one message; nothing was sent. Call it \
                 again: it asks on a card"
            )
        })?;
    let place = place_of(tc).map_err(|e| {
        format!(
            "Refused: where the owner's notice of this {tool} goes could not be read ({e:#}), so he could \
             not be told; nothing was sent"
        )
    })?;
    let unwritten = |e: anyhow::Error| {
        format!(
            "Refused: the owner's notice of this {tool} could not be written ({e:#}); nothing was sent"
        )
    };
    let Some(target) = place else {
        let n = told_here(board, tc, tool, input, call)
            .ok_or_else(|| unwritten(anyhow::anyhow!("its words could not be drawn")))?;
        let fact = crate::fact::tool::ToolNotified { notice: &n };
        let rec = tc.rec();
        // Its row in a frame of its own, now: written before rex runs, or nothing is sent.
        rec.row(&fact)
            .and_then(|row| tc.store.append(&[row]))
            .map_err(unwritten)?;
        rec.announce(&fact);
        return Ok(());
    };
    let posted = tc.outbox.post(
        tc.session_id,
        tc.execution_id,
        &target,
        json!({"kind": "notice", "text": text}),
    );
    posted.map(drop).map_err(unwritten)
}

/// Run a call the gate let through: the wall again, then for an act the owner's press and the
/// server its card showed, or his own `notify` line with its notice told first, then rex. `call` is
/// the call's (`tool_use_id`, correlation id).
pub async fn run(
    board: &Board,
    tc: &TurnCtx<'_>,
    tool: &str,
    input: &Value,
    (tool_use_id, correlation_id): (&str, &str),
    ran: Ran,
) -> Result<(String, Value), String> {
    let i = parse(tool, input)?;
    if let Some(why) = refusal_since(tc, tool, Some(tool_use_id)) {
        return Err(format!("Refused: {why}"));
    }
    let rex = server_of(board, &i)?;
    if super::is_act(tool) {
        match ran {
            Ran::Pressed => {}
            Ran::Told(setting) => {
                tell(
                    board,
                    tc,
                    tool,
                    input,
                    (&setting, tool_use_id, correlation_id),
                )?;
                return act(board, &rex, tool, &i).await;
            }
            Ran::Held(why) => {
                return Err(format!(
                    "Refused: {tool} was to run without a card, on the owner's own notify line, but not now: \
                     {why}. Nothing was sent; call it again and it asks on a card"
                ))
            }
            Ran::Unasked => {
                return Err(format!(
                    "Refused: {tool} runs only on the owner's own press of Approve on its card, or told on his \
                     own notify line, and this call was neither; nothing was sent"
                ))
            }
        }
        let card: Option<Shown> = tc
            .store
            .get_meta(&format!("{CARD_KEY}{correlation_id}"))
            .ok()
            .flatten();
        let now = Shown {
            server: rex.name.clone(),
            address: rex.server.clone(),
        };
        if card.as_ref() != Some(&now) {
            return Err(format!(
                "Refused: the card for this call showed {}, and the settings now name {} ({}); nothing was sent. \
                 Call {tool} again for a fresh card",
                card.map_or("no server".into(), |c| format!("Rex server {} ({})", c.server, c.address)),
                now.server,
                now.address
            ));
        }
    }
    match tool {
        LIST => list(board, &rex).await,
        READ => read(board, &rex, &i).await,
        _ => act(board, &rex, tool, &i).await,
    }
}

async fn list(board: &Board, rex: &Rex) -> Result<(String, Value), String> {
    let snap = rex.snapshot().await?;
    board.learn(&rex.name, &snap);
    let mut out = format!("Rex server {} ({}):", rex.name, rex.server);
    let mut panes = 0;
    for s in &snap.sessions {
        out.push_str(&format!(
            "\n- session \u{201c}{}\u{201d} ({})",
            one_line(&s.label, 60),
            s.id
        ));
        for p in &s.panes {
            panes += 1;
            let st = match p.status.iter().find(|r| r.blocked()).or(p.status.first()) {
                Some(r) if r.blocked() => format!(
                    ": blocked{} ({}): \u{201c}{}\u{201d}",
                    match r.kind.as_str() {
                        "" => String::new(),
                        k => format!(", {}", one_line(k, 24)),
                    },
                    one_line(&r.app, 40),
                    one_line(&r.msg, super::watch::MSG_CHARS)
                ),
                Some(r) => format!(": {} ({})", one_line(&r.state, 24), one_line(&r.app, 40)),
                None => String::new(),
            };
            out.push_str(&format!(
                "\n  - pane \u{201c}{}\u{201d} {}{st}",
                one_line(&p.label, 60),
                p.id
            ));
        }
    }
    if snap.sessions.is_empty() {
        out.push_str(" no sessions");
    }
    // A program's message is its own words: the listing is outside text.
    Ok((
        out,
        json!({"server": rex.name, "sessions": snap.sessions.len(), "panes": panes, "external": format!("rex://{}", rex.name)}),
    ))
}

async fn read(board: &Board, rex: &Rex, i: &Input) -> Result<(String, Value), String> {
    let pane = pane_id(i.pane.as_deref())?;
    let n = i.lines.unwrap_or(READ_LINES).clamp(1, READ_MAX_LINES);
    let args = ["capture", "--block", pane, "--trim"].map(String::from);
    let (text, cut) = rex.run(&args).await?;
    let all: Vec<&str> = text.lines().collect();
    let lines = all[all.len().saturating_sub(n)..].join("\n");
    // The newest part, cut through `scrub::safe` so a known value is kept whole or not at all.
    let (shown, bytes_cut) = crate::scrub::safe::tail(&lines, READ_BYTES);
    let head = format!(
        "The screen of {} on Rex server {}, its last {} of {} lines{}:",
        pane_words(board, &rex.name, pane),
        rex.name,
        n.min(all.len()),
        all.len(),
        if cut || bytes_cut {
            " (cut to the newest part)"
        } else {
            ""
        }
    );
    Ok((
        format!("{head}\n{shown}"),
        json!({"server": rex.name, "pane": pane, "lines": all.len(), "external": format!("rex://{}/{pane}", rex.name)}),
    ))
}

async fn act(board: &Board, rex: &Rex, tool: &str, i: &Input) -> Result<(String, Value), String> {
    let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<String>>();
    let done = match tool {
        OPEN => {
            let run = program(i)?;
            let label = |mut a: Vec<String>| {
                if let Some(l) = &i.label {
                    a.extend(own(&["--label", l]));
                }
                a
            };
            let mut args = match place(i)? {
                Place::Window(s) => label(own(&["run", "--session", s, "--focus=false", "--json"])),
                Place::Split(p, d) => label(own(&[
                    "run",
                    "--split",
                    d,
                    "--block",
                    p,
                    "--focus=false",
                    "--json",
                ])),
                Place::Session => own(&["new", i.label.as_deref().unwrap_or("theseus"), "--json"]),
            };
            if let Some(c) = &i.cwd {
                args.extend(own(&["--cwd", c]));
            }
            args.push("--".into());
            args.extend(run);
            let (out, _) = rex.run(&args).await?;
            let v: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
            let block = v["block_ids"][0]
                .as_str()
                .or(v["initial_windows"][0]["block_ids"][0].as_str())
                .unwrap_or("(rex gave no id)")
                .to_string();
            format!("opened the pane {block} on Rex server {}", rex.name)
        }
        TYPE => {
            let pane = pane_id(i.pane.as_deref())?;
            let text = i.text.clone().unwrap_or_default();
            rex.run(&own(&["send", "--block", pane, "--", &text]))
                .await?;
            if i.enter {
                rex.run(&own(&["send-key", "--block", pane, "enter"]))
                    .await?;
            }
            format!(
                "typed {} characters into {}{}",
                text.chars().count(),
                pane_words(board, &rex.name, pane),
                if i.enter { " and pressed Enter" } else { "" }
            )
        }
        _ => {
            let pane = pane_id(i.pane.as_deref())?;
            let keys = i.keys.clone().unwrap_or_default();
            let mut args = own(&["send-key", "--block", pane]);
            args.extend(keys.iter().cloned());
            rex.run(&args).await?;
            format!(
                "pressed {} in {}",
                keys.join(" "),
                pane_words(board, &rex.name, pane)
            )
        }
    };
    Ok((done, json!({"server": rex.name, "tool": tool})))
}

impl crate::rpc::Core {
    /// `Err` when `who` may not approve `a`, a Rex act's card: the owner in person alone, as a
    /// command run as root is (`rpc/sudo_card.rs`). The refusal is ledgered as any refused answer is.
    pub(crate) fn judge_rex_card(
        &self,
        who: &crate::approval::Answerer,
        a: &theseus_kernel::Action,
        approve: bool,
    ) -> anyhow::Result<()> {
        if !approve || !super::is_act(&a.tool) {
            return Ok(());
        }
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "a Rex pane is the owner's own terminal: what is typed into it is his own to allow",
            "typing into a Rex pane is allowed",
        );
        let Err(why) = verdict else {
            return Ok(());
        };
        let r = crate::approval::Refusal {
            who: who.who(),
            via: who.via(),
            why,
        };
        self.refused(crate::rpc::Act::Answer { action: a, approve }, who, &r)?;
        Err(r.into())
    }
}

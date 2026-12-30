//! `config.propose_file` and `config.read_file` (issue 23): the owner's own
//! turn reads a prompt file the settings name and proposes a change to it, or
//! puts what lies on disk to the owner for his accept (`accept.rs`).
//! Neither writes anything; the daemon does, after the owner's yes
//! (`write.rs`). The wall is issue 22's (`wall.rs`): the owner, in a
//! private place, on their own turn, in their own conversation. A job, a task, the self loop, a
//! session an MCP client opened and a shared place are each refused in words.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use super::put::{put_file, Ask};
use super::{named, own_path, resolve, text_of, Named, PROPOSE, READ};
use crate::config_change::{card, shown, wall};
use crate::rpc::Core;
use crate::toolrun::{ToolRuntime, TurnCtx};

/// The most exact replacements one proposal may carry.
pub const MAX_REPLACEMENTS: usize = 40;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Replace {
    old: String,
    new: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeInput {
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    replace: Option<Vec<Replace>>,
    /// Lines for the end of the file.
    #[serde(default)]
    add: Option<String>,
    /// What lies on disk, put to the owner for his accept (`accept.rs`).
    #[serde(default)]
    on_disk: bool,
    reason: String,
}

/// `current` with `lines` after its last line, each on a line of its own.
pub(super) fn added(current: &str, lines: &str) -> Result<String, String> {
    let lines = lines.trim_matches('\n');
    if lines.trim().is_empty() {
        return Err("`add` has no text to put at the end of the file".into());
    }
    let gap = match current.is_empty() || current.ends_with('\n') {
        true => "",
        false => "\n",
    };
    Ok(format!("{current}{gap}{lines}\n"))
}

/// The text the file would become: the whole text the model gave, the file
/// with lines added at its end, or the file as it is with each replacement made where its old text is found exactly
/// once. The replacements are all found in the text as it is now, and none may
/// touch another.
fn new_text(current: &str, i: &ProposeInput) -> Result<String, String> {
    let replace = match (&i.text, &i.replace, &i.add) {
        (Some(t), None, None) => return Ok(t.clone()),
        (None, None, Some(l)) => return added(current, l),
        (None, Some(r), None) if !r.is_empty() && r.len() <= MAX_REPLACEMENTS => r,
        (None, Some(_), None) => {
            return Err(format!(
                "give between 1 and {MAX_REPLACEMENTS} replacements"
            ));
        }
        _ => return Err(
            "give either `text` (the whole new text), `replace` or `add` (lines for the end), and \
                 one of them alone"
                .into(),
        ),
    };
    let mut spans: Vec<(usize, usize, &str)> = Vec::new();
    for (n, r) in replace.iter().enumerate() {
        let n = n + 1;
        if r.old.is_empty() {
            return Err(format!("replacement {n} has no old text to find"));
        }
        let at = current.find(&r.old).ok_or_else(|| {
            format!("the old text of replacement {n} is not in the file as it is now")
        })?;
        // Found once, counting an occurrence that overlaps another.
        let next = at + r.old.chars().next().map_or(1, char::len_utf8);
        if current[next..].contains(&r.old) {
            return Err(format!(
                "the old text of replacement {n} is in the file more than once: give more of the \
                 text around it, so that it is found exactly once"
            ));
        }
        spans.push((at, at + r.old.len(), &r.new));
    }
    spans.sort_by_key(|s| s.0);
    if spans.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err("two replacements touch the same text: make them one".into());
    }
    let mut out = String::with_capacity(current.len());
    let mut from = 0;
    for (start, end, new) in spans {
        out.push_str(&current[from..start]);
        out.push_str(new);
        from = end;
    }
    out.push_str(&current[from..]);
    Ok(out)
}

fn core_of(rt: &ToolRuntime) -> Result<Arc<Core>, String> {
    rt.config_change
        .core()
        .ok_or_else(|| "Theseus is not ready to change a prompt file: try again in a moment".into())
}

/// The file named, resolved and read.
fn target(core: &Core, given: &str) -> Result<(Named, String), String> {
    let named = resolve(core, given)?;
    let text = text_of(&named).map_err(|e| format!("{given}: {e}"))?;
    Ok((named, text))
}

/// Run `config.propose_file` for the call `correlation_id` of the turn `tc`.
pub fn propose(
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    input: &Value,
    correlation_id: &str,
) -> Result<(String, Value), String> {
    if let Some(why) = wall::refusal_for(tc, PROPOSE) {
        return Err(why);
    }
    // Run again after a restart, it answers with what the first run asked.
    if let Ok(done) = crate::config_change::proposed_by_call(tc, correlation_id) {
        return Ok(done);
    }
    let i: ProposeInput = parse(input)?;
    let reason = card::reason_line(&i.reason);
    if reason.is_empty() {
        return Err("give a reason in the owner's words, one line".into());
    }
    let core = core_of(rt)?;
    if i.on_disk {
        if i.text.is_some() || i.replace.is_some() || i.add.is_some() {
            return Err(
                "`on_disk` accepts the file as it is on disk: give no `text`, \
                        `replace` or `add` with it"
                    .into(),
            );
        }
        return super::accept::put(rt, tc, &core, correlation_id, i.file.as_deref(), &reason);
    }
    let file = match i.file.as_deref().map(str::trim) {
        Some(f) if !f.is_empty() => f.to_string(),
        _ => own_path(&core.cfg).display().to_string(),
    };
    let (named, before) = target(&core, &file)?;
    let after = new_text(&before, &i)?;
    let ask = Ask {
        named: &named,
        before: &before,
        after: &after,
        reason: &reason,
        undoes: None,
        preface: None,
    };
    put_file(tc, &core, correlation_id, ask)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    #[serde(default)]
    file: Option<String>,
}

/// Run `config.read_file`: the files that can be changed, or one of them whole.
pub fn read(rt: &ToolRuntime, tc: &TurnCtx<'_>, input: &Value) -> Result<(String, Value), String> {
    if let Some(why) = wall::refusal_for(tc, READ) {
        return Err(why);
    }
    let i: ReadInput = parse(input)?;
    let core = core_of(rt)?;
    let Some(file) = i.file else {
        return Ok(list(&core));
    };
    let (named, text) = target(&core, &file)?;
    let f = shown::facts(&text);
    let said = format!(
        "{} ({}): {}. The text follows exactly, between the two lines of dashes.\n-----\n{text}\n-----",
        named.path.display(),
        named.words(),
        f.words()
    );
    Ok((
        said,
        json!({"bytes": f.bytes, "fingerprint": f.fingerprint}),
    ))
}

/// The files the settings name as prompt text that a change can reach.
fn list(core: &Core) -> (String, Value) {
    let mut out = String::from(
        "The files carried as prompt text, each of which `config.propose_file` can change:\n",
    );
    let mut n = 0;
    for f in named(core) {
        let Ok(shown) = resolve(core, &f.path.display().to_string()) else {
            continue;
        };
        let Ok(text) = text_of(&shown) else {
            continue;
        };
        n += 1;
        let size = match shown.is_own() && text.is_empty() {
            true => "nothing in it yet; a change makes it".to_string(),
            false => shown::facts(&text).words(),
        };
        out.push_str(&format!(
            "- {} ({}): {size}\n",
            shown.path.display(),
            shown.words(),
        ));
    }
    if n == 0 {
        out = "The settings name no prompt file that can be changed here.".into();
    }
    (out, json!({"files": n}))
}

/// `config.propose_file`.
pub struct Propose;

impl Tool for Propose {
    fn name(&self) -> &str {
        PROPOSE
    }

    fn description(&self) -> &str {
        "Propose a change to one of the files Theseus carries as its own prompt text (the owner's own \
         instruction file, a context file, a persona's file), on the owner's word. The owner's own \
         instruction file is the AGENTS.md in Theseus's state directory: it holds his rules for every \
         place, and goes into every conversation, task and persona. When he gives a rule about \
         himself, or one that is to hold everywhere from now on (\"always do X\", \"never write in my \
         name\"), propose it there: leave out `file` and give the new line, in his words and short, as \
         `add`. A rule about one repository belongs in that repository's own AGENTS.md, an ordinary \
         edit and commit, never here; what he asks for this once is no rule. Any other file is named \
         by its path as `config.read_file` lists it. Give ONE of: `add`, lines put at the end; \
         `replace`, a list of exact replacements, each an `old` text that is found exactly once in the \
         file as it is now and the `new` text for it (prefer it to change or drop a rule, and for a \
         long file: never retype a long file); `text`, the whole new text; or `on_disk`: the owner, or \
         somebody at his machine, changed an instruction file by hand, and Theseus carries the version \
         he last accepted until he accepts the new one. When he says, in any words, that his new \
         AGENTS.md (or a context file) is accepted, or asks to see or accept it, call this with \
         `on_disk` true (without `file` for his own): a card shows him the text on disk. Give a \
         one-line reason in the owner's words. Theseus builds the difference itself and shows the owner \
         one card with the changed lines and a way to read the whole text; only their yes on the card \
         changes or accepts anything, on his phone too, and the daemon writes the file itself. It never \
         makes a file but the owner's own, and never names a new path. Offered only to the owner, in a \
         private place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": {"type": "string", "description": "The file's absolute path, as `config.read_file` lists it. Leave it out for the owner's own AGENTS.md."},
                "on_disk": {"type": "boolean", "description": "Put the file as it is on disk now to the owner, for him to accept."},
                "add": {"type": "string", "description": "Lines to put at the end of the file: a new rule, in the owner's words."},
                "text": {"type": "string", "description": "The whole new text of the file."},
                "replace": {
                    "type": "array",
                    "description": "Exact replacements, at most 40, each found once in the file as it is now.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "old": {"type": "string", "description": "Text found exactly once in the file."},
                            "new": {"type": "string", "description": "What it becomes; may be empty to remove the old text."}
                        },
                        "required": ["old", "new"],
                        "additionalProperties": false
                    }
                },
                "reason": {"type": "string", "description": "One line, in the owner's words: why they want it."}
            },
            "required": ["reason"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Run
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        // Run again after a restart, it answers with what it asked.
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i: ProposeInput = parse(input)?;
        let file = i.file.as_deref().map(|f| shown::escape_line(f).0);
        let summary = match (i.on_disk, file) {
            (true, Some(f)) => format!("ask the owner to accept {f} as it is on disk"),
            (true, None) => "ask the owner to accept his own AGENTS.md as it is on disk".into(),
            (false, Some(f)) => format!("propose changing the prompt file {f}"),
            (false, None) => "propose changing the owner's own AGENTS.md".into(),
        };
        Ok(Plan {
            summary,
            ..Default::default()
        })
    }
}

/// `config.read_file`.
pub struct Read;

impl Tool for Read {
    fn name(&self) -> &str {
        READ
    }

    fn description(&self) -> &str {
        "Read one of the files Theseus carries as its own prompt text (the owner's own AGENTS.md, a \
         context file, a persona's file), whole and exactly, \
         so a change to it can be proposed with exact replacements; with no `file`, list the \
         files that can be changed. Changes nothing. Offered only to the owner, in a private \
         place."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file": {"type": "string", "description": "The file's absolute path; leave out to list the files."}
            },
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Read
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i: ReadInput = parse(input)?;
        Ok(Plan {
            summary: match i.file {
                Some(f) => format!("read the prompt file {}", shown::escape_line(&f).0),
                None => "list the prompt files that can be changed".into(),
            },
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(old: &str, new: &str) -> ProposeInput {
        ProposeInput {
            file: Some("/x".into()),
            text: None,
            replace: Some(vec![Replace {
                old: old.into(),
                new: new.into(),
            }]),
            add: None,
            on_disk: false,
            reason: "r".into(),
        }
    }

    /// An occurrence that overlaps another is a second occurrence: "aa" is not
    /// found once in "aaa", so the daemon does not guess which one is meant.
    #[test]
    fn an_overlapping_occurrence_counts_as_a_second_one() {
        assert!(new_text("aaa", &input("aa", "b"))
            .unwrap_err()
            .contains("more than once"));
        assert_eq!(new_text("xaay", &input("aa", "b")).unwrap(), "xby");
        assert_eq!(new_text("é-é", &input("-é", "+")).unwrap(), "é+");
    }
}

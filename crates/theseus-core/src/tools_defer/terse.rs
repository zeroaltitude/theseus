//! Tools listed in brief (issue 135): the groups `[tools] terse` names.
//!
//! A terse group's tools are always offered and never deferred, in the request's normal tool field
//! with their schemas' structure whole (types, `required`, enums, nesting), each described in ten
//! words or fewer, and with no parameter's prose. The full text of any tool comes from
//! `tools_describe` (`describe.rs`). It is one mechanism for every model: no model needs a holdout
//! list of its own.
//!
//! The cut is made once, where a place's catalog is built (`toolrun/catalogs.rs`), so every path
//! that offers tools offers the same bytes, and the catalog is sorted and kept, so the prompt cache
//! holds. The place rule, the place's ceiling, policy and a profile's allowlist decide what is
//! offered at all, before and after the cut, exactly as they did. A terse group is outside the
//! deferral: the board never weighs it, the place's tool-loading budget never pays for it (it rides
//! past it by exactly its own size), and nothing else about what loads moves.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use super::family;

/// The most words a terse tool's description has.
pub const MAX_WORDS: usize = 10;

/// The family listed in brief in a coding place (build 263): the language servers' tools.
pub const CODING: &str = "code";

/// Hand-written lines, by tool name, for tools whose first clause is longer than ten words (a cut
/// mid-sentence reads badly). `[tools] shorts` wins over these; these win over the automatic cut.
pub const SHORTS: &[(&str, &str)] = &[
    (
        "aws.call",
        "Call any AWS API operation on Theseus's own AWS account.",
    ),
    (
        "aws.cost",
        "What Theseus's AWS account has spent, by service.",
    ),
    (
        "aws.describe",
        "Look up AWS's API in the local catalog, no network.",
    ),
    (
        "aws.logs.query",
        "Run a CloudWatch Logs Insights query on Theseus's AWS account.",
    ),
    (
        "aws.logs.tail",
        "Recent lines of a CloudWatch Logs group on Theseus's AWS.",
    ),
    (
        "aws.stack.delete",
        "Delete a CloudFormation stack on Theseus's AWS account.",
    ),
    (
        "aws.stack.plan",
        "Plan a change to a CloudFormation stack on Theseus's AWS.",
    ),
    (
        "aws.tag.clear",
        "Remove tags from resources of Theseus's AWS account by ARN.",
    ),
    (
        "aws.tag.list",
        "List the resources of Theseus's AWS account with their tags.",
    ),
    (
        "aws.tag.set",
        "Set tags on resources of Theseus's AWS account by ARN.",
    ),
    (
        "aws.whoami",
        "Who Theseus is on its AWS account, asked of AWS.",
    ),
    (
        "card.observed",
        "What you have kept about the owner from their words.",
    ),
    (
        "config.propose_file",
        "Propose a change to one of Theseus's own prompt-text files.",
    ),
    (
        "config.read_file",
        "Read one of Theseus's own prompt-text files, whole and exactly.",
    ),
    (
        "drive.share",
        "Share a Drive file, remove that access, or trash it.",
    ),
    (
        "gmail.send",
        "Send an existing Gmail draft; the owner approves every send.",
    ),
    (
        "judge.backfill",
        "Judge the owner's recorded history with a classification; nothing acts on it.",
    ),
    (
        "lsp.references",
        "Every true use of a symbol: exact, unlike fs_grep.",
    ),
    (
        "owner_ask",
        "Ask the owner to choose when a decision is theirs.",
    ),
    (
        "plan.present",
        "Put a plan to the person for approval, as steps.",
    ),
    (
        "proc.sudo",
        "Run one command as root with sudo, outside the sandbox.",
    ),
    (
        "project.item_add",
        "Add an item to this conversation's project, when asked.",
    ),
    (
        "project.item_close",
        "Close an item of this conversation's project when done.",
    ),
    (
        "project.item_list",
        "List the items of this conversation's project.",
    ),
    (
        "routine.create",
        "Recurring or deferred work: watch, remind, check on a schedule.",
    ),
    (
        "task.fan_out",
        "Split work by area into helpers that run at once.",
    ),
    (
        "task.message",
        "Send a running task feedback, as outside text.",
    ),
    (
        "task.panel",
        "Named roles as tasks in rounds, with a blinded reviewer.",
    ),
    (
        "task.wait",
        "Wait in this turn for tasks you started; get reports.",
    ),
    (
        "watch",
        "Check something on a timer until a condition holds.",
    ),
];

/// The terse groups of a runtime, and the lines its config wrote by hand.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Terse {
    families: BTreeSet<String>,
    /// `[tools] shorts`, by the name the config gives (a tool's name or its wire name).
    shorts: BTreeMap<String, String>,
    /// Whether the deferral is on, so the place has the names menu (issue 137): then a coding place loads the
    /// [`CODING`] family in full, tool by tool (issue 142, `turn::defer_step`), instead of listing it in brief.
    menu: bool,
}

impl Terse {
    pub fn of(cfg: &crate::config::ToolsConfig) -> Self {
        Self {
            families: cfg.terse.iter().cloned().collect(),
            shorts: cfg.shorts.clone(),
            menu: cfg.defer.enabled,
        }
    }

    pub fn families(&self) -> &BTreeSet<String> {
        &self.families
    }

    /// The groups listed in brief for a place: these, and in a coding place (build 263,
    /// `lsp::coding`) with the deferral off the [`CODING`] family too, as if `[tools] terse` named
    /// it. The place's catalog, its deferral and its note all read this, so the family is offered
    /// through the one path a terse group takes, never a second list. With the deferral on (the
    /// names menu, issue 137) a coding place's catalog and menu are a plain place's, byte for byte,
    /// and the `code` tools load in full instead (issue 142, `turn::defer_step::coding_loads`).
    pub fn at(&self, coding: bool) -> std::borrow::Cow<'_, Terse> {
        if !coding || self.menu || self.families.contains(CODING) {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut t = self.clone();
        t.families.insert(CODING.to_string());
        std::borrow::Cow::Owned(t)
    }

    /// Whether the tool of this wire name is in a terse group.
    pub fn has(&self, wire: &str) -> bool {
        !self.families.is_empty() && self.families.contains(&family::of_wire(wire))
    }

    /// `tools` without the terse groups' tools: what the deferral weighs and may hide.
    pub fn deferrable<'a>(&self, tools: &'a [Value]) -> std::borrow::Cow<'a, [Value]> {
        if self.families.is_empty() {
            return std::borrow::Cow::Borrowed(tools);
        }
        let keep = |d: &&Value| d["name"].as_str().is_none_or(|n| !self.has(n));
        tools.iter().filter(keep).cloned().collect()
    }

    /// Whether any of `defs` is in a terse group.
    pub fn any(&self, defs: &[Value]) -> bool {
        defs.iter()
            .any(|d| d["name"].as_str().is_some_and(|n| self.has(n)))
    }

    /// `defs` (a place's catalog) with each terse tool cut: its line, `[tools] shorts`' or
    /// [`SHORTS`]' or the automatic cut, and its schema without prose. `name_of` gives a wire
    /// name's tool name (`aws.s3.list`, `mcp:<server>/<tool>`), for the hand-written lines.
    pub fn apply(&self, defs: &mut [Value], name_of: impl Fn(&str) -> Option<String>) {
        if self.families.is_empty() {
            return;
        }
        for d in defs.iter_mut() {
            let Some(wire) = d["name"].as_str().map(str::to_string) else {
                continue;
            };
            if !self.has(&wire) {
                continue;
            }
            let name = name_of(&wire);
            let line = self
                .short(&wire, name.as_deref())
                .unwrap_or_else(|| cut_line(d["description"].as_str().unwrap_or_default()));
            d["description"] = Value::String(line);
            if let Some(s) = d.get("input_schema") {
                d["input_schema"] = bare(s);
            }
        }
    }

    fn short(&self, wire: &str, name: Option<&str>) -> Option<String> {
        let by = |k: &str| self.shorts.get(k).cloned();
        by(wire).or_else(|| name.and_then(by)).or_else(|| {
            let name = name?;
            SHORTS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, s)| (*s).to_string())
        })
    }

    /// Whether `sent` is `whole` as listed in brief (`name`: the tool's name, for its hand-written line): what a
    /// request sent for a tool of a terse group.
    pub fn sent_as(&self, sent: &Value, whole: &Value, name: Option<&str>) -> bool {
        let mut cut = [whole.clone()];
        self.apply(&mut cut, |_| name.map(str::to_string));
        cut[0] == *sent
    }

    /// The tools note's sentence, when the place's catalog lists a tool in brief.
    pub fn note(&self, defs: &[Value]) -> &'static str {
        match self.any(defs) {
            true => "\n- Some tools are listed in brief (ten words, no notes on their parameters): call tools_describe with a tool's or a group's name before you use one you are unsure of.",
            false => "",
        }
    }
}

/// A description cut to [`MAX_WORDS`]: its first clause (to the first full stop, colon, semicolon
/// or opening parenthesis), and of that the first ten words, ended with "…" when it was cut.
pub fn cut_line(desc: &str) -> String {
    let desc = desc.trim();
    let end = [". ", ": ", "; ", " (", " — "]
        .iter()
        .filter_map(|p| desc.find(p))
        .min()
        .unwrap_or(desc.len());
    let clause = desc[..end].trim_end_matches('.');
    let words: Vec<&str> = clause.split_whitespace().collect();
    if words.len() <= MAX_WORDS {
        return format!("{}.", words.join(" "));
    }
    let head = words[..MAX_WORDS]
        .join(" ")
        .trim_end_matches([',', ';', ':'])
        .to_string();
    format!("{head}…")
}

/// The words of a line, as [`MAX_WORDS`] counts them.
pub fn words(line: &str) -> usize {
    line.split_whitespace().count()
}

/// The keys of a schema that are prose for a reader, not structure.
const PROSE: &[&str] = &["description", "title", "examples", "$comment"];

/// A schema without its prose: every `description`, `title`, `examples` and `$comment` of a
/// schema is dropped, at any depth; a property's NAME is never dropped, whatever it is.
pub fn bare(schema: &Value) -> Value {
    let Value::Object(m) = schema else {
        return schema.clone();
    };
    let mut out = Map::new();
    for (k, v) in m {
        if PROSE.contains(&k.as_str()) {
            continue;
        }
        let v = match (k.as_str(), v) {
            // A map of names to schemas: the names stay, each schema is bared.
            (
                "properties" | "patternProperties" | "$defs" | "definitions" | "dependentSchemas",
                Value::Object(p),
            ) => Value::Object(p.iter().map(|(n, s)| (n.clone(), bare(s))).collect()),
            (
                "items"
                | "additionalProperties"
                | "not"
                | "contains"
                | "if"
                | "then"
                | "else"
                | "propertyNames"
                | "additionalItems"
                | "unevaluatedItems"
                | "unevaluatedProperties",
                s @ Value::Object(_),
            ) => bare(s),
            ("items" | "anyOf" | "oneOf" | "allOf" | "prefixItems", Value::Array(a)) => {
                Value::Array(a.iter().map(bare).collect())
            }
            _ => v.clone(),
        };
        out.insert(k.clone(), v);
    }
    Value::Object(out)
}

/// What is wrong with `[tools] terse` and `[tools] shorts`, if anything.
pub fn check(cfg: &crate::config::ToolsConfig) -> Result<(), String> {
    if let Some(f) = cfg
        .terse
        .iter()
        .find(|f| !family::hideable(f) || family::summary(f).is_none())
    {
        let names: Vec<&str> = family::FAMILIES.iter().map(|(n, _)| *n).collect();
        return Err(format!(
            "[tools] terse names {f:?}, which is no tool group that can be listed in brief (the groups: {}, or mcp:<server>)",
            names.join(", ")
        ));
    }
    if let Some((name, line)) = cfg
        .shorts
        .iter()
        .find(|(_, l)| words(l) == 0 || words(l) > MAX_WORDS)
    {
        return Err(format!(
            "[tools] shorts gives {name:?} a line of {} words: a short line has 1 to {MAX_WORDS} words",
            words(line)
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests_terse.rs"]
mod tests;

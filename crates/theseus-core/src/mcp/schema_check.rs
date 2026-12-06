//! A tool's schema against the rules the providers hold (issue 71, line 3), read when the tool is listed.
//!
//! A tool whose schema a provider cannot take makes it refuse the whole request, so one such tool stopped every
//! turn that offered it. [`check`] says, for the schema a tool would be offered with ([`super::schema_fit::fit`]'s),
//! whether the providers take it; `McpBoard::rebuild` leaves a tool it says no to out of the catalog, and `theseus
//! mcp` says which tool and why (`aside.rs`). It is a bound, not a validator: a provider may refuse what it does
//! not know to, and a turn that meets that 400 sets the tool aside then (the same file, line 2).
//!
//! **Every rule here is one the provider was seen to enforce, and none is a guess.** They were read off Anthropic's
//! token-count endpoint, which costs nothing, on 2026-12-06: 753 invented schemas, one defect each, sent as the
//! middle one of three tools, each with the provider's answer. `tests/fixtures/mcp_provider_schemas.json` holds them
//! and `tests_schema_check.rs` runs [`check`] over every one: it must take everything the provider took, and
//! refuse everything it refused but for the cases that test names, which are the rules of another dialect.
//!
//! The rules, which the provider's own words give where they are the provider's:
//!
//! - **The root** is an object with `type` exactly `"object"` and no `oneOf`, `anyOf` or `allOf`; its `properties`
//!   are an object (or `null`, which it reads as none) whose names are 1 to 64 of `A-Z a-z 0-9 _ . -`; its
//!   `required` is a list of names. A `null` at the root is read as absent, whatever the key.
//! - **The schema nests at most 64 levels** of objects and arrays, the root the first.
//! - **`$schema`** names a dialect the provider knows: draft 4, 6, 7, 2019-09 or 2020-12, at `json-schema.org`, over
//!   `http` or `https`, with or without a closing `#`.
//! - **Everything below the root is read as JSON Schema 2020-12, the dialect a schema without `$schema` is read
//!   as**: each keyword holds the kind of value the metaschema says (a schema, a list of schemas, a type name, a
//!   whole number 0 or more, a string, and so on), in every place a schema can sit. A schema that names another
//!   dialect is read by that dialect's metaschema, whose rules differ keyword by keyword, so only the root's rules
//!   above are read of it.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

use super::schema_fit::ROOT_COMBINATORS;

/// The most levels of objects and arrays a schema may nest, the root being the first.
pub const MAX_DEPTH: usize = 64;

/// The longest a root property's name may be.
const NAME_MAX: usize = 64;

/// The most characters of a name or a value a reason quotes.
const QUOTE_MAX: usize = 40;

/// The most characters of a whole reason: a path of long names and a quoted value, cut.
const REASON_MAX: usize = 300;

/// The JSON Schema types.
const TYPES: [&str; 7] = [
    "array", "boolean", "integer", "null", "number", "object", "string",
];

/// Whether the providers take `schema` as a tool's input schema: `Err` says why not, in words that name the
/// part of the schema (`properties.mode.type must be ...`), never quoting more than [`QUOTE_MAX`] characters of
/// any name or value in it.
pub fn check(schema: &Value) -> Result<(), String> {
    verdict(schema).map_err(|why| crate::scrub::safe::head_marked(&why, REASON_MAX))
}

fn verdict(schema: &Value) -> Result<(), String> {
    let Some(root) = schema.as_object() else {
        return Err("its schema is not an object".into());
    };
    if levels(schema, 1) > MAX_DEPTH {
        return Err(format!(
            "it nests more than {MAX_DEPTH} levels of objects and arrays"
        ));
    }
    match root.get("type") {
        Some(Value::String(t)) if t == "object" => {}
        other => {
            return Err(format!(
                "its root type is {}, and the providers take \"object\"",
                other.map_or_else(|| "missing".to_string(), quote)
            ))
        }
    }
    if let Some(k) = ROOT_COMBINATORS.iter().find(|k| root.contains_key(**k)) {
        return Err(format!(
            "it has {k} at its root, which the providers refuse"
        ));
    }
    root_properties(root)?;
    if !matches!(root.get("required"), None | Some(Value::Null)) {
        names(&[Part::Key("required")], &root["required"])?;
    }
    match root.get("$schema") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => match dialect(s) {
            None => {
                return Err(format!(
                    "its $schema names a dialect the providers do not take: {}",
                    cut(s)
                ))
            }
            // Another dialect has other rules below the root.
            Some(false) => return Ok(()),
            Some(true) => {}
        },
        Some(other) => {
            return Err(format!(
                "its $schema is {}, and it must be a string",
                quote(other)
            ))
        }
    }
    walk(root, &mut Vec::new(), true)
}

/// Whether `uri` names a dialect the providers take, and if so whether it is the default, 2020-12.
fn dialect(uri: &str) -> Option<bool> {
    let rest = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))?;
    match rest.strip_suffix('#').unwrap_or(rest) {
        "json-schema.org/draft/2020-12/schema" => Some(true),
        "json-schema.org/draft/2019-09/schema"
        | "json-schema.org/draft-07/schema"
        | "json-schema.org/draft-06/schema"
        | "json-schema.org/draft-04/schema" => Some(false),
        _ => None,
    }
}

/// The root's `properties`: an object (or `null`), with names the providers take.
fn root_properties(root: &Map<String, Value>) -> Result<(), String> {
    let props = match root.get("properties") {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::Object(p)) => p,
        Some(_) => return Err("its properties are not an object".into()),
    };
    match props.keys().find(|k| !name_ok(k)) {
        Some(bad) => Err(format!(
            "the property name {} is not 1 to {NAME_MAX} of letters, digits, _, . and -",
            cut(bad)
        )),
        None => Ok(()),
    }
}

/// A root property's name: 1 to [`NAME_MAX`] of `A-Z a-z 0-9 _ . -`.
fn name_ok(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// The deepest level of an object or an array in `v`, which sits at level `at` if it is one. A scalar is no level.
/// It looks no deeper than [`MAX_DEPTH`] levels, so a server's schema of any depth costs no more than that.
fn levels(v: &Value, at: usize) -> usize {
    let kids: Box<dyn Iterator<Item = &Value> + '_> = match v {
        Value::Object(m) => Box::new(m.values()),
        Value::Array(a) => Box::new(a.iter()),
        _ => return at - 1,
    };
    match at > MAX_DEPTH {
        true => at,
        false => kids.map(|k| levels(k, at + 1)).fold(at, usize::max),
    }
}

/// What a keyword's value must be.
#[derive(Clone, Copy)]
enum Kind {
    Schema,
    Schemas,
    SchemaMap,
    Type,
    Names,
    NamesMap,
    List,
    Count,
    Number,
    OverZero,
    Text,
    Flag,
    Id,
    Anchor,
    /// A keyword the metaschema does not know, or one whose value is data (a `default`, a `const`).
    Free,
}

/// The kind of value `key` holds, in JSON Schema 2020-12.
fn kind(key: &str) -> Kind {
    match key {
        "additionalProperties"
        | "items"
        | "contains"
        | "propertyNames"
        | "if"
        | "then"
        | "else"
        | "not"
        | "unevaluatedProperties"
        | "unevaluatedItems"
        | "contentSchema" => Kind::Schema,
        "allOf" | "anyOf" | "oneOf" | "prefixItems" => Kind::Schemas,
        "properties" | "patternProperties" | "dependentSchemas" | "$defs" | "definitions" => {
            Kind::SchemaMap
        }
        "type" => Kind::Type,
        "required" => Kind::Names,
        "dependentRequired" => Kind::NamesMap,
        "enum" | "examples" => Kind::List,
        "minLength" | "maxLength" | "minItems" | "maxItems" | "minProperties" | "maxProperties"
        | "minContains" | "maxContains" => Kind::Count,
        "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" => Kind::Number,
        "multipleOf" => Kind::OverZero,
        "pattern" | "format" | "title" | "description" | "$comment" | "contentEncoding"
        | "contentMediaType" | "$ref" | "$dynamicRef" | "$schema" => Kind::Text,
        "uniqueItems" | "deprecated" | "readOnly" | "writeOnly" => Kind::Flag,
        "$id" => Kind::Id,
        "$anchor" => Kind::Anchor,
        _ => Kind::Free,
    }
}

/// Where in a schema a keyword is: the keys and the positions above it. A reason says it, and only a reason builds
/// the words, so a schema that passes costs no string.
#[derive(Clone, Copy)]
enum Part<'s> {
    Key(&'s str),
    Item(usize),
}

/// The way from the root to the keyword being read.
type Path<'s> = Vec<Part<'s>>;

/// `path` in words: `properties.a.anyOf[1].minLength`, each key one line and at most [`QUOTE_MAX`] characters.
fn at(path: &[Part<'_>]) -> String {
    let mut out = String::new();
    for part in path {
        match part {
            Part::Key(k) if out.is_empty() => out.push_str(&line(k)),
            Part::Key(k) => {
                out.push('.');
                out.push_str(&line(k));
            }
            Part::Item(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

/// The keywords of one schema (an object) at `path`, each read as the kind of value it holds. At the root, a
/// `null` is read as absent.
fn walk<'s>(schema: &'s Map<String, Value>, path: &mut Path<'s>, root: bool) -> Result<(), String> {
    for (key, value) in schema {
        if !(root && value.is_null()) {
            path.push(Part::Key(key));
            let done = read(kind(key), value, path);
            path.pop();
            done?;
        }
    }
    Ok(())
}

/// `value`, at `path` (which ends in its keyword), as a keyword of `kind` holds it.
fn read<'s>(kind: Kind, value: &'s Value, path: &mut Path<'s>) -> Result<(), String> {
    let is_names = |v: &Value| v.as_object().is_some_and(|m| m.values().all(unique_names));
    match kind {
        Kind::Schema => one(value, path),
        Kind::Schemas => many(value, path),
        Kind::SchemaMap => map(value, path),
        Kind::Type => type_names(value, path),
        Kind::Names => names(path, value),
        Kind::NamesMap => must(is_names(value), path, "map names to lists of names"),
        Kind::List => must(value.is_array(), path, "be a list"),
        Kind::Count => must(is_count(value), path, "be a whole number, 0 or more"),
        Kind::Number => must(value.is_number(), path, "be a number"),
        Kind::OverZero => must(
            value.as_f64().is_some_and(|n| n > 0.0),
            path,
            "be a number over 0",
        ),
        Kind::Text => must(value.is_string(), path, "be a string"),
        Kind::Flag => must(value.is_boolean(), path, "be true or false"),
        Kind::Id => must(
            value.as_str().is_some_and(no_fragment),
            path,
            "be a string with no fragment",
        ),
        Kind::Anchor => must(
            value.as_str().is_some_and(anchor_ok),
            path,
            "be a name of letters, digits, _, . and -",
        ),
        Kind::Free => Ok(()),
    }
}

/// The keyword at `path` held what it must (`ok`), or the reason says it must `be`.
fn must(ok: bool, path: &[Part<'_>], be: &str) -> Result<(), String> {
    match ok {
        true => Ok(()),
        false => Err(format!("{} must {be}", at(path))),
    }
}

/// A schema: an object read by [`walk`], or true or false.
fn one<'s>(v: &'s Value, path: &mut Path<'s>) -> Result<(), String> {
    match v {
        Value::Bool(_) => Ok(()),
        Value::Object(m) => walk(m, path, false),
        _ => Err(format!(
            "{} must be a schema (an object, or true or false)",
            at(path)
        )),
    }
}

/// A list of one or more schemas.
fn many<'s>(v: &'s Value, path: &mut Path<'s>) -> Result<(), String> {
    let list = v.as_array().filter(|a| !a.is_empty());
    let Some(list) = list else {
        return Err(format!(
            "{} must be a list of one or more schemas",
            at(path)
        ));
    };
    for (i, s) in list.iter().enumerate() {
        path.push(Part::Item(i));
        let done = one(s, path);
        path.pop();
        done?;
    }
    Ok(())
}

/// An object whose values are schemas.
fn map<'s>(v: &'s Value, path: &mut Path<'s>) -> Result<(), String> {
    let Some(m) = v.as_object() else {
        return Err(format!(
            "{} must be an object whose values are schemas",
            at(path)
        ));
    };
    for (k, s) in m {
        path.push(Part::Key(k));
        let done = one(s, path);
        path.pop();
        done?;
    }
    Ok(())
}

/// A type name, or a list of one or more, none twice.
fn type_names(v: &Value, path: &[Part<'_>]) -> Result<(), String> {
    let one_name = |t: &Value| t.as_str().is_some_and(|t| TYPES.contains(&t));
    let ok = match v {
        Value::String(_) => one_name(v),
        Value::Array(a) => {
            let seen: BTreeSet<&str> = a.iter().filter_map(Value::as_str).collect();
            !a.is_empty() && a.iter().all(one_name) && seen.len() == a.len()
        }
        _ => false,
    };
    must(
        ok,
        path,
        "be one of array, boolean, integer, null, number, object, string, or a list of them",
    )
}

/// A list of names, none twice (`required`).
fn names(path: &[Part<'_>], v: &Value) -> Result<(), String> {
    must(unique_names(v), path, "be a list of names, none twice")
}

fn unique_names(v: &Value) -> bool {
    let Some(a) = v.as_array() else {
        return false;
    };
    let seen: BTreeSet<&str> = a.iter().filter_map(Value::as_str).collect();
    a.iter().all(Value::is_string) && seen.len() == a.len()
}

/// A whole number, 0 or more: `3`, and `3.0`, which JSON Schema reads as the integer it is.
fn is_count(v: &Value) -> bool {
    match v {
        Value::Number(n) => {
            n.as_u64().is_some() || n.as_f64().is_some_and(|f| f >= 0.0 && f.fract() == 0.0)
        }
        _ => false,
    }
}

/// An `$id` has no fragment but an empty one.
fn no_fragment(id: &str) -> bool {
    match id.matches('#').count() {
        0 => true,
        1 => id.ends_with('#'),
        _ => false,
    }
}

/// An `$anchor` starts with a letter or `_`, and goes on with letters, digits, `_`, `.` and `-`.
fn anchor_ok(a: &str) -> bool {
    let mut chars = a.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// `s` as one line, cut to [`QUOTE_MAX`] characters, saying so.
fn line(s: &str) -> String {
    let one_line: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    crate::scrub::safe::head_marked(&one_line, QUOTE_MAX)
}

/// `s` quoted: one line, cut to [`QUOTE_MAX`] characters.
fn cut(s: &str) -> String {
    format!("\"{}\"", line(s))
}

/// A value as a reason quotes it: a string quoted, anything else as its JSON, both cut.
fn quote(v: &Value) -> String {
    match v {
        Value::String(s) => cut(s),
        other => crate::scrub::safe::head_marked(&other.to_string(), QUOTE_MAX),
    }
}

#[cfg(test)]
#[path = "tests_schema_check.rs"]
mod tests;

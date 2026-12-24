//! Every setting this build knows, read from the settings' own types (issue 170).
//!
//! There is no list. The types say what a table holds when they are asked to read one: serde hands the reader the names
//! of a struct's fields. [`at`] walks [`Config`]'s types down one path and reports what stands there; [`all`] walks them
//! whole. A setting added to a type is known here the moment it compiles, whether or not a file sets it.
//!
//! What a setting does is the template's to say (`config/theseus.example.toml`, which holds every setting once, with its
//! comment): [`says`] reads it there.

use serde::de::value::Error as Stop;
use serde::de::{DeserializeSeed, Deserializer, Error as _, IntoDeserializer, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::fit::distance;

use super::{retired_keys, work_hosts::WorkHost, Config};

/// What stands at a path.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A table of settings: their names.
    Table(Vec<&'static str>),
    /// A table whose names the owner chooses (`profiles`, `mcp.servers`).
    Names,
    /// A setting. `empty` is what it is when it is written nowhere and left out of what the loader prints: an empty
    /// list, an empty text, a switch that is off.
    Setting { empty: Option<Value> },
    /// A setting of an earlier build: read and ignored.
    Retired,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub kind: Kind,
    /// It may be unset, and then has no value.
    pub optional: bool,
}

/// What this build has at `path`, or `None` where no setting has that name.
pub fn at(path: &[String]) -> Option<Known> {
    // `work_hosts` holds its hosts beside `order`, so its type reads whatever name it is given: the hosts' own type is
    // asked of what is in one.
    if let [table, _host, rest @ ..] = path {
        if table == "work_hosts" && !rest.is_empty() {
            return probe::<WorkHost>(rest);
        }
    }
    let mut known = probe::<Config>(path)?;
    if path == ["work_hosts"] {
        known.kind = Kind::Table(vec!["order"]);
    }
    Some(known)
}

/// Whether `path` is a section: a table of settings that is there whether or not a file names it. One with a name the
/// owner chose (`profiles.mine`) is there because he named it.
pub fn section(path: &[String]) -> bool {
    let table = |p: &[String]| matches!(at(p).map(|k| k.kind), Some(Kind::Table(_)));
    table(path) && path.split_last().is_some_and(|(_, over)| table(over))
}

/// Every setting, by its path: a table whose names the owner chooses is one, and what is under a name is not walked.
pub fn all() -> Vec<Vec<String>> {
    under(&[])
}

/// Every setting in the table at `path`.
pub fn under(path: &[String]) -> Vec<Vec<String>> {
    match at(path).map(|k| k.kind) {
        Some(Kind::Table(names)) => names
            .iter()
            .flat_map(|n| under(&[path, &[n.to_string()]].concat()))
            .collect(),
        Some(Kind::Names | Kind::Setting { .. }) => vec![path.to_vec()],
        Some(Kind::Retired) | None => Vec::new(),
    }
}

/// Why a setting of an earlier build does nothing, where the list of those says it.
pub fn retired(path: &[String]) -> Option<&'static str> {
    let (key, section) = path.split_last()?;
    retired_keys::RETIRED
        .iter()
        .find(|r| {
            let want: Vec<&str> = r.section.split('.').filter(|s| !s.is_empty()).collect();
            r.key == key
                && want.len() == section.len()
                && want.iter().zip(section).all(|(w, s)| *w == "*" || w == s)
        })
        .map(|r| r.why)
}

/// The settings whose names are nearest to `path`, the nearest first: a slip of the keys, or the right key in another
/// table.
pub fn nearest(path: &[String]) -> Vec<String> {
    const MOST: usize = 4;
    let asked = path.join(".").to_lowercase();
    let last = path.last().map(|k| k.to_lowercase()).unwrap_or_default();
    // A name of the owner's stands in the way of its own table's settings: those are asked for too.
    let beside = path.split_last().map(|(_, t)| under(t)).unwrap_or_default();
    let mut found: Vec<(usize, usize, String)> = all()
        .into_iter()
        .chain(beside)
        .filter_map(|p| {
            let (name, key) = (p.join("."), p.last()?.clone());
            let whole = distance(&asked, &name);
            let by_key = distance(&last, &key) + 1;
            let near = whole <= 1 + name.len() / 4 || by_key <= 1 + key.len() / 4;
            near.then_some((whole.min(by_key), whole, name))
        })
        .collect();
    found.sort();
    found.dedup();
    found.truncate(MOST);
    found.into_iter().map(|(_, _, n)| n).collect()
}

/// What the template says of the setting at `path`: the words beside it, else the lines above it, else those above its table's
/// name. A name of the owner's
/// (`profiles.mine.effort`) is read at the template's own example of one.
pub fn says(path: &[String]) -> Option<String> {
    let lines: Vec<&str> = Config::EXAMPLE_TOML.lines().collect();
    let (mut table, mut top): (Vec<String>, usize) = (Vec::new(), 0);
    let mut found: Option<(usize, usize, String)> = None;
    for (i, line) in lines.iter().enumerate() {
        let set = line.strip_prefix("# ").unwrap_or(line);
        if let Some(name) = header(set) {
            (table, top) = (name, i);
            // A list of tables (`[[discord.thread]]`) is a setting itself.
            if table == path {
                found = Some((i, i, String::new()));
                break;
            }
            continue;
        }
        let Some((key, rest)) = set.split_once('=') else {
            continue;
        };
        let here = [
            table.as_slice(),
            &[key.trim().trim_matches('"').to_string()],
        ]
        .concat();
        let exact = here == path;
        if exact || (found.is_none() && alike(&here, path)) {
            found = Some((top, i, rest.to_string()));
        }
        if exact {
            break;
        }
    }
    let Some((top, i, rest)) = found else {
        // One line may hold a small table (`credentials = { … }`): what it says is said of what is in it.
        let (_, whole) = path.split_last()?;
        return (!whole.is_empty()).then(|| says(whole)).flatten();
    };
    // The value first: a `#` inside its quotes begins no comment.
    let mut quoted = false;
    let beside = rest
        .char_indices()
        .find(|(_, c)| {
            quoted ^= *c == '"';
            *c == '#' && !quoted
        })
        .map(|(at, _)| rest[at + 1..].trim().to_string())
        .filter(|s| !s.is_empty());
    let above = |i: usize| {
        let above: Vec<&str> = lines[..i]
            .iter()
            .rev()
            .map_while(|l| l.strip_prefix("# "))
            .take_while(|l| header(l).is_none() && !l.starts_with("---") && !is_set(l))
            .collect();
        let said = above.into_iter().rev().collect::<Vec<_>>().join(" ");
        (!said.is_empty()).then_some(said)
    };
    let said = beside.or_else(|| above(i)).or_else(|| above(top))?;
    let (kept, more) = crate::scrub::safe::head(&said, MOST_SAID);
    Some(format!("{kept}{}", if more { "…" } else { "" }))
}

/// The most of a setting's words that are said, in characters.
const MOST_SAID: usize = 600;

/// A line of the template that sets something: `key = value`.
fn is_set(line: &str) -> bool {
    line.split_once(" = ").is_some_and(|(k, _)| {
        !k.is_empty()
            && k.chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-.\"/".contains(c))
    })
}

/// `[a.b]` or `[[a.b]]`, as its path.
fn header(line: &str) -> Option<Vec<String>> {
    let inner = line.trim_end().strip_prefix('[')?;
    let inner = inner.strip_prefix('[').unwrap_or(inner);
    let (name, _) = inner.split_once(']')?;
    crate::config_change::edit::parse_path(name).ok()
}

/// Whether two paths are one setting but for the names the owner chooses.
fn alike(a: &[String], b: &[String]) -> bool {
    a.len() == b.len()
        && (0..a.len()).all(|i| a[i] == b[i] || at(&b[..i]).is_some_and(|k| k.kind == Kind::Names))
}

fn probe<'de, T: Deserialize<'de>>(path: &[String]) -> Option<Known> {
    let mut found = None;
    // It never reads a value, so it always ends in a stop.
    let _ = T::deserialize(Probe {
        path,
        optional: false,
        found: &mut found,
    });
    found
}

/// A reader that follows one path through the types that ask it, and stops where the path ends.
struct Probe<'a> {
    path: &'a [String],
    optional: bool,
    found: &'a mut Option<Known>,
}

impl Probe<'_> {
    /// The path ends here, or there is nothing further down it.
    fn stop<T>(self, kind: Kind) -> Result<T, Stop> {
        if self.path.is_empty() {
            *self.found = Some(Known {
                kind,
                optional: self.optional,
            });
        }
        Err(Stop::custom("asked"))
    }

    fn setting<T>(self, empty: Option<Value>) -> Result<T, Stop> {
        self.stop(Kind::Setting { empty })
    }

    /// Into the table: its reader is given the path's next name alone.
    fn into<'de, V: Visitor<'de>>(self, v: V) -> Result<V::Value, Stop> {
        v.visit_map(Step(Some(self)))
    }
}

macro_rules! plain {
    ($($name:ident)*) => {$(
        fn $name<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
            self.setting(None)
        }
    )*};
}

impl<'de> Deserializer<'de> for Probe<'_> {
    type Error = Stop;

    plain! {
        deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_u8 deserialize_u16 deserialize_u32
        deserialize_u64 deserialize_f32 deserialize_f64 deserialize_char deserialize_bytes deserialize_byte_buf
        deserialize_unit deserialize_identifier deserialize_ignored_any
    }

    /// A value of any shape. One that may also be unset is how a retired setting is kept readable.
    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
        match self.optional {
            true => self.stop(Kind::Retired),
            false => self.setting(None),
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
        self.setting(Some(json!(false)))
    }

    fn deserialize_str<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
        self.setting(Some(json!("")))
    }

    fn deserialize_string<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
        self.setting(Some(json!("")))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
        self.setting(Some(json!([])))
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _: usize, _: V) -> Result<V::Value, Stop> {
        self.setting(None)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: usize,
        _: V,
    ) -> Result<V::Value, Stop> {
        self.setting(None)
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: V,
    ) -> Result<V::Value, Stop> {
        self.setting(None)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Stop> {
        self.setting(None)
    }

    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Stop> {
        v.visit_some(Probe {
            optional: true,
            ..self
        })
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        v: V,
    ) -> Result<V::Value, Stop> {
        v.visit_newtype_struct(self)
    }

    fn deserialize_map<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Stop> {
        match self.path.is_empty() {
            // A table of any shape that may be unset is a retired one, as a value of any shape is.
            true if self.optional => self.stop(Kind::Retired),
            true => self.stop(Kind::Names),
            false => self.into(v),
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, Stop> {
        match self.path.first() {
            None => self.stop(Kind::Table(fields.to_vec())),
            Some(k) if fields.contains(&k.as_str()) => self.into(v),
            Some(_) => Err(Stop::custom("no such setting")),
        }
    }
}

/// One name of a table: the path's next.
struct Step<'a>(Option<Probe<'a>>);

impl<'de> MapAccess<'de> for Step<'_> {
    type Error = Stop;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Stop> {
        let key = self.0.as_ref().and_then(|p| p.path.first());
        key.map(|k| seed.deserialize(k.as_str().into_deserializer()))
            .transpose()
    }

    fn next_value_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<S::Value, Stop> {
        let p = self.0.take().ok_or_else(|| Stop::custom("asked"))?;
        seed.deserialize(Probe {
            path: &p.path[1..],
            optional: false,
            found: p.found,
        })
    }
}

#[cfg(test)]
#[path = "tests_known.rs"]
mod tests;

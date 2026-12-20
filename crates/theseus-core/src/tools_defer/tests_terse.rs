//! Tools listed in brief (issue 135): the cut, the schema without prose, the hand-written lines,
//! the config's check, and that a terse group is never hidden.

use serde_json::{json, Value};

use super::*;
use crate::config::ToolsConfig;
use crate::tools_defer::{resolve, Deferral, Mechanism};

fn tools_cfg(groups: &[&str]) -> ToolsConfig {
    let mut c = ToolsConfig::default();
    c.terse = groups.iter().map(|s| s.to_string()).collect();
    c
}

fn terse(groups: &[&str]) -> Terse {
    Terse::of(&tools_cfg(groups))
}

fn def(name: &str, desc: &str) -> Value {
    json!({
        "name": name,
        "description": desc,
        "input_schema": {
            "type": "object",
            "properties": {
                "to": {"type": "string", "description": "Who it goes to."},
                "description": {"type": "string", "title": "A property named description"},
                "kind": {"type": "string", "enum": ["a", "b"], "description": "Which kind."},
                "opts": {
                    "type": "object",
                    "description": "More.",
                    "properties": {"n": {"type": "integer", "description": "How many."}},
                    "required": ["n"]
                },
                "list": {"type": "array", "items": {"type": "string", "description": "One."}}
            },
            "required": ["to"],
            "additionalProperties": false
        }
    })
}

#[test]
fn a_line_is_its_first_clause_cut_to_ten_words() {
    assert_eq!(
        cut_line("Create or replace a Gmail draft (plain text). More words here."),
        "Create or replace a Gmail draft."
    );
    assert_eq!(
        cut_line("Run a command as one or more hands in AWS: each hand runs argv"),
        "Run a command as one or more hands in AWS."
    );
    let long = cut_line(
        "Split work that divides by area into helpers that run at once, each with a fresh context",
    );
    assert_eq!(
        long,
        "Split work that divides by area into helpers that run…"
    );
    assert!(words(&long) <= MAX_WORDS);
    assert_eq!(cut_line("Short."), "Short.");
}

#[test]
fn a_schema_keeps_its_structure_and_loses_its_prose() {
    let d = def("gmail_send", "x");
    let bared = bare(&d["input_schema"]);
    let text = bared.to_string();
    assert!(
        !text.contains("Who it goes to") && !text.contains("How many") && !text.contains("title"),
        "{text}"
    );
    // Structure whole: types, required, enums, nesting, items, additionalProperties.
    assert_eq!(bared["required"], json!(["to"]));
    assert_eq!(bared["properties"]["kind"]["enum"], json!(["a", "b"]));
    assert_eq!(bared["properties"]["opts"]["required"], json!(["n"]));
    assert_eq!(
        bared["properties"]["opts"]["properties"]["n"]["type"],
        "integer"
    );
    assert_eq!(bared["properties"]["list"]["items"]["type"], "string");
    assert_eq!(bared["additionalProperties"], false);
    // A property's name is never prose, whatever it is.
    assert_eq!(bared["properties"]["description"]["type"], "string");
}

#[test]
fn only_a_terse_groups_tools_are_cut_and_a_hand_written_line_wins() {
    let long = "Send an existing Gmail draft, only the one the owner is shown: it asks every time.";
    let mut defs = vec![
        def("gmail_send", long),
        def("gmail_read", long),
        def("fs_read", long),
    ];
    let before = defs.clone();
    terse(&[]).apply(&mut defs, |_| None);
    assert_eq!(defs, before, "no terse group: nothing moves");
    let name_of = |w: &str| Some(w.replacen('_', ".", 1));
    terse(&["mail"]).apply(&mut defs, name_of);
    // gmail.send has a line in SHORTS; gmail.read takes the automatic cut; fs.read is untouched.
    assert_eq!(
        defs[0]["description"],
        "Send an existing Gmail draft; the owner approves every send."
    );
    assert_eq!(
        defs[1]["description"],
        "Send an existing Gmail draft, only the one the owner…"
    );
    assert_eq!(defs[2], before[2]);
    assert!(!defs[0]["input_schema"]
        .to_string()
        .contains("Who it goes to"));
    // The config's line wins over SHORTS, by tool name or by wire name.
    let mut cfg = tools_cfg(&["mail"]);
    cfg.shorts
        .insert("gmail.send".into(), "Send a draft.".into());
    let mut again = before;
    Terse::of(&cfg).apply(&mut again, name_of);
    assert_eq!(again[0]["description"], "Send a draft.");
}

#[test]
fn the_cut_is_the_same_bytes_every_time() {
    let make = || {
        let mut d = vec![def(
            "term_open",
            "Start a program on a new terminal (a pty) and more.",
        )];
        terse(&["terminals"]).apply(&mut d, |_| None);
        serde_json::to_string(&d).unwrap()
    };
    assert_eq!(make(), make());
}

#[test]
fn every_hand_written_line_is_ten_words_or_fewer_and_names_a_group() {
    for (name, line) in SHORTS {
        assert!((1..=MAX_WORDS).contains(&words(line)), "{name}: {line:?}");
        let fam = family::of_wire(&theseus_tools::wire_name(name));
        assert!(family::hideable(&fam), "{name} is in {fam}");
    }
    let mut names: Vec<&str> = SHORTS.iter().map(|(n, _)| *n).collect();
    let sorted = {
        let mut s = names.clone();
        s.sort_unstable();
        s
    };
    assert_eq!(names, sorted, "kept sorted");
    names.dedup();
    assert_eq!(names.len(), SHORTS.len(), "each once");
}

#[test]
fn the_config_names_groups_and_short_lines() {
    let ok = |terse: &[&str]| check(&tools_cfg(terse));
    assert!(ok(&[]).is_ok());
    assert!(ok(&["aws", "aws-s3", "mail", "mcp:docs"]).is_ok());
    let e = ok(&["mails"]).unwrap_err();
    assert!(e.contains("\"mails\"") && e.contains("mail,"), "{e}");
    // `tools` and `other` are never hidden, so never listed in brief either.
    assert!(ok(&["tools"]).is_err() && ok(&["other"]).is_err());
    let mut cfg = ToolsConfig::default();
    cfg.shorts.insert(
        "gmail.send".into(),
        "one two three four five six seven eight nine ten eleven".into(),
    );
    assert!(check(&cfg).unwrap_err().contains("11 words"));
    cfg.shorts.insert("gmail.send".into(), "  ".into());
    assert!(check(&cfg).is_err());
}

#[test]
fn the_config_reads_terse_and_shorts() {
    let (c, _) = crate::Config::parse(
        "[secrets]\nanthropic_api_key = \"env:THESEUS_TEST_KEY\"\n[tools]\nterse = [\"mail\", \"calendar\"]\n\
         [tools.shorts]\n\"gmail.send\" = \"Send a draft.\"\n",
    )
    .unwrap();
    assert_eq!(c.tools.terse, ["mail", "calendar"]);
    assert_eq!(c.tools.shorts["gmail.send"], "Send a draft.");
    let e = crate::Config::parse(
        "[secrets]\nanthropic_api_key = \"env:THESEUS_TEST_KEY\"\n[tools]\nterse = [\"mailz\"]\n",
    )
    .unwrap_err();
    assert!(format!("{e:#}").contains("terse names \"mailz\""), "{e:#}");
    assert!(
        ToolsConfig::default().terse.is_empty(),
        "off unless the config names groups"
    );
    assert!(
        crate::Config::example().tools.terse.is_empty(),
        "the template's line is commented"
    );
}

/// A terse group is never hidden, by either mechanism, whatever the board loaded; a group that is
/// not terse is hidden as before.
#[test]
fn a_terse_group_is_never_hidden() {
    let tools = vec![
        def("fs_read", "Read."),
        def("gmail_send", "Send."),
        def("term_open", "Open."),
    ];
    let d = |mechanism, terse: &[&str]| Deferral {
        mechanism,
        loaded: ["files".to_string()].into(),
        resolved: false,
        added: Default::default(),
        dropped: Default::default(),
        raised: None,
        terse: terse.iter().map(|s| s.to_string()).collect(),
        loads: Default::default(),
    };
    let names = |v: &[Value]| -> Vec<String> {
        v.iter()
            .filter(|t| t.get("defer_loading").is_none())
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect()
    };
    let find = resolve(&tools, &d(Mechanism::Find, &["mail"]));
    assert_eq!(names(&find), ["fs_read", "gmail_send", "tools_find"]);
    let search = resolve(&tools, &d(Mechanism::Search, &["mail"]));
    assert!(names(&search).contains(&"gmail_send".to_string()));
    assert!(
        !names(&search).contains(&"term_open".to_string()),
        "terminals stay deferred"
    );
    let before = resolve(&tools, &d(Mechanism::Find, &[]));
    assert_eq!(names(&before), ["fs_read", "tools_find"]);
}

/// Every place a schema can hold a schema is bared: conditionals, dependent schemas, property names.
#[test]
fn the_schema_walk_reaches_conditionals_and_dependent_schemas() {
    let s = json!({
        "type": "object",
        "if": {"properties": {"a": {"const": 1, "description": "p1"}}},
        "then": {"required": ["b"], "description": "p2"},
        "else": {"description": "p3"},
        "dependentSchemas": {"a": {"description": "p4", "properties": {"c": {"type": "string"}}}},
        "propertyNames": {"pattern": "^x", "description": "p5"},
        "properties": {"b": {"type": "string"}}
    });
    let bared = bare(&s).to_string();
    for p in ["p1", "p2", "p3", "p4", "p5"] {
        assert!(!bared.contains(p), "{p} in {bared}");
    }
    assert!(
        bared.contains("\"pattern\":\"^x\"") && bared.contains("\"required\":[\"b\"]"),
        "{bared}"
    );
}

/// A coding place (build 263) with the deferral off lists the `code` family in brief as if `[tools]
/// terse` named it, over the configured groups; elsewhere the groups are the config's alone, and a
/// config that names `code` already is the same either way. (With the deferral on, the names menu's
/// world, the family loads in full instead: the test below.)
#[test]
fn a_coding_place_adds_the_code_family_to_the_groups_in_brief() {
    let off = |groups: &[&str]| {
        let mut c = tools_cfg(groups);
        c.defer.enabled = false;
        Terse::of(&c)
    };
    let terse = off;
    let t = terse(&["mail"]);
    assert_eq!(*t.at(false), t);
    let names = |t: &Terse| t.families().iter().cloned().collect::<Vec<_>>();
    assert_eq!(names(&t.at(true)), ["code", "mail"]);
    assert!(t.at(true).has("lsp_references") && t.at(true).has("code_read"));
    assert!(!t.has("lsp_references"));
    assert_eq!(names(&terse(&[]).at(true)), ["code"]);
    let named = terse(&["code"]);
    assert_eq!(*named.at(true), named);
    assert_eq!(*named.at(false), named);
}

/// With the deferral on (issue 137's names menu), a coding place's groups in brief are a plain place's: the `code`
/// family loads in full, tool by tool, instead (issue 142), so the catalog, the menu and the cached front are
/// byte-identical to a place that has not touched code.
#[test]
fn with_the_menu_a_coding_place_lists_nothing_more_in_brief() {
    let t = terse(&["mail"]);
    assert!(
        tools_cfg(&[]).defer.enabled,
        "the deferral is on by default"
    );
    assert_eq!(*t.at(true), t);
    assert!(!t.at(true).has("lsp_references") && !t.at(true).has("code_read"));
    assert_eq!(*terse(&[]).at(true), terse(&[]));
}

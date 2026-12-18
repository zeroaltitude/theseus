//! The narrowed set's own rules (issue 132): each source narrows the one before, the definitions it keeps are the
//! named tools' in their order, and a refusal says what was offered and why.

use serde_json::json;

use super::*;

fn defs() -> Tools {
    Tools::from(vec![
        json!({"name": "fs_grep", "description": "searches"}),
        json!({"name": "fs_list", "description": "lists"}),
        json!({"name": "fs_read", "description": "reads"}),
        json!({"name": "fs_write", "description": "writes"}),
        json!({"name": "proc_run", "description": "runs"}),
    ])
}

fn canonical(wire: &str) -> Option<String> {
    (wire != "unknown").then(|| wire.replacen('_', ".", 1))
}

#[test]
fn each_source_narrows_the_one_before() {
    let a = Allowed::within(
        None,
        &["fs.read", "fs.list", "proc.run"],
        By::Profile("gpt_oss".into()),
    );
    let a = Allowed::within(a, READS, By::Reads).unwrap();
    assert_eq!(a.listed(), "fs.list, fs.read");
    assert_eq!(a.by, [By::Profile("gpt_oss".into()), By::Reads]);
    let none = Allowed::within(Some(a), &["proc.run"], By::Task).unwrap();
    assert_eq!(none.listed(), "no tool");
}

#[test]
fn the_narrowed_definitions_are_the_named_tools_sorted() {
    let a = Allowed::within(None, &["proc.run", "fs.read", "fs.grep"], By::Task).unwrap();
    let kept = a.narrow(&defs(), canonical);
    let names: Vec<&str> = kept.iter().filter_map(|d| d["name"].as_str()).collect();
    assert_eq!(names, ["fs_grep", "fs_read", "proc_run"]);
    // Sorted whatever order the catalog gave (an MCP tool after the built-ins until a chat act sorts the list).
    let mut backwards: Vec<serde_json::Value> = defs().iter().cloned().collect();
    backwards.reverse();
    let again = a.narrow(&Tools::from(backwards), canonical);
    assert_eq!(
        again.digest(),
        kept.digest(),
        "the same bytes, whatever the order given"
    );
    assert_eq!(
        a.narrow(&defs(), canonical).digest(),
        kept.digest(),
        "the same bytes every turn"
    );
    let empty = Allowed::within(None, &[] as &[&str], By::Task).unwrap();
    assert!(empty.narrow(&defs(), canonical).is_empty());
}

#[test]
fn a_refusal_names_the_set_and_why() {
    let a = Allowed::within(None, &["fs.read"], By::Profile("gpt_oss".into())).unwrap();
    assert_eq!(
        a.refusal("proc.run"),
        "proc.run is not offered in this turn: it was offered fs.read only (the profile gpt_oss's `tools`)"
    );
    let r = Allowed::within(None, READS, By::Reads).unwrap();
    assert_eq!(
        r.refusal("fs.write"),
        "fs.write is not offered in this turn: it was offered fs.grep, fs.list, fs.read only (Jev's judgment that \
         the reply only reads); if the work needs more than reading, say so in the reply, and the next turn is judged \
         afresh"
    );
}

#[test]
fn the_read_set_is_the_owners_default_and_holds_no_shell() {
    assert_eq!(READS, ["fs.grep", "fs.list", "fs.read"]);
    let reg = theseus_tools::default_registry();
    for n in READS {
        let t = reg.get(n).unwrap_or_else(|| panic!("{n} is a tool"));
        assert_eq!(t.class(), theseus_tools::ToolClass::Read, "{n} only reads");
    }
}

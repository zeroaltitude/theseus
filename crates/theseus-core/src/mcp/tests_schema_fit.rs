//! An MCP tool's schema as offered (issue 71): no `oneOf`, `anyOf` or
//! `allOf` at its root, and what they said in words. The schemas are
//! invented, in the shapes servers write.

use serde_json::{json, Value};

use super::{fit, note_with, Fit, NOTE_LEAD, NOTE_MAX, ROOT_COMBINATORS};
use crate::scrub::Cuts;

/// The note `fit` says for `listed`, cut where no value is known.
fn said(listed: &Value) -> String {
    let f = fit(listed);
    note_with(&Cuts::none(), &f.removed, &f.schema)
}

fn no_root_combinator(schema: &Value) {
    for k in ROOT_COMBINATORS {
        assert!(schema.get(k).is_none(), "{k} at the root: {schema}");
    }
}

/// A job tool's fields, each also written in its forms, as servers do.
fn job_fields() -> Value {
    json!({
        "step": {"type": "string", "enum": ["draft", "build", "check", "wait"],
            "description": "What to do."},
        "source": {"type": "object", "additionalProperties": false, "required": ["name"],
            "properties": {"name": {"type": "string"}, "format": {"type": "string"}}},
        "plan": {"type": "object", "properties": {"goal": {"type": "string"}},
            "oneOf": [{"required": ["goal"]}, {"properties": {"auto": {"const": true}}}],
            "allOf": [{"if": {"required": ["goal"]},
                "then": {"properties": {"goal": {"minLength": 1}}}}]},
        "request_key": {"type": "string", "minLength": 8},
        "job_id": {"type": "string"},
        "wait_seconds": {"type": "integer", "minimum": 0, "maximum": 60}
    })
}

/// A root `oneOf` of three forms beside the root's own fields: the second
/// form needs three fields and has a rule of its own, the third fixes
/// either of two values.
fn job_schema() -> Value {
    let f = job_fields();
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": f,
        "required": ["step"],
        "oneOf": [
            {"type": "object", "additionalProperties": false,
                "properties": {"step": {"const": "draft"}}, "required": ["step"]},
            {"type": "object", "additionalProperties": false,
                "properties": {"step": {"const": "build"}, "source": f["source"],
                    "plan": f["plan"], "request_key": f["request_key"]},
                "required": ["step", "source", "plan", "request_key"],
                "allOf": [{"if": {"properties": {"plan": {"required": ["goal"]}},
                    "required": ["plan"]},
                    "then": {"properties": {"source": {"properties":
                        {"format": {"const": "csv"}}}}}}]},
            {"type": "object", "additionalProperties": false,
                "properties": {"step": {"enum": ["check", "wait"]}, "job_id": f["job_id"],
                    "wait_seconds": f["wait_seconds"]},
                "required": ["step", "job_id"]}
        ]
    })
}

#[test]
fn a_root_one_of_beside_the_roots_fields_is_taken_out_and_said_as_its_forms() {
    let listed = job_schema();
    let f = fit(&listed);
    no_root_combinator(&f.schema);
    let mut want = listed.clone();
    let one_of = want.as_object_mut().unwrap().remove("oneOf").unwrap();
    assert_eq!(f.schema, want, "all the rest is kept as it was");
    assert_eq!(f.removed, vec![("oneOf", one_of)]);
    assert_eq!(f.keys(), ["oneOf"]);
    assert_eq!(
        said(&listed),
        format!(
            "{NOTE_LEAD} exactly one of these forms: (1) step=draft; (2) step=build, needs: \
             source, plan, request_key (more rules); (3) step=check|wait, needs: job_id."
        )
    );
}

/// A root `allOf` beside the root's fields: one if/then rule.
#[test]
fn a_root_all_of_beside_the_roots_fields_is_taken_out_and_said_as_its_json() {
    let listed = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "job_id": {"type": "string"},
            "run_name": {"type": "string", "maxLength": 80},
            "tier": {"type": "string", "enum": ["standard", "fast"]},
            "options": {"type": "object", "additionalProperties": false,
                "properties": {"depth": {"type": "integer"}}}
        },
        "required": ["job_id", "run_name", "tier"],
        "allOf": [{"if": {"properties": {"options": true}, "required": ["options"]},
            "then": {"properties": {"tier": {"const": "standard"}}}}]
    });
    let f = fit(&listed);
    no_root_combinator(&f.schema);
    let mut want = listed.clone();
    let all_of = want.as_object_mut().unwrap().remove("allOf").unwrap();
    assert_eq!(f.schema, want);
    assert_eq!(f.keys(), ["allOf"]);
    let note = said(&listed);
    assert_eq!(note, format!("{NOTE_LEAD} allOf: {all_of}"));
    assert!(
        note.ends_with(r#""then":{"properties":{"tier":{"const":"standard"}}}}]"#),
        "minified: {note}"
    );
}

/// Two forms with no root fields: fields merged, a name whose schemas differ
/// becomes an `anyOf` of them, and only what both forms need is required.
fn two_forms() -> Value {
    json!([
        {"properties": {"mode": {"const": "fast"}, "size": {"type": "integer"}},
            "required": ["mode", "size"]},
        {"properties": {"mode": {"const": "slow"}, "size": {"type": "string"},
            "label": {"type": "string"}},
            "required": ["mode", "label"]}
    ])
}

#[test]
fn a_root_any_of_with_no_root_fields_merges_its_branches_and_requires_their_intersection() {
    for (key, lead) in [
        ("anyOf", "at least one of these forms"),
        ("oneOf", "exactly one of these forms"),
    ] {
        let listed = json!({"type": "object", "additionalProperties": false, key: two_forms()});
        let f = fit(&listed);
        no_root_combinator(&f.schema);
        assert_eq!(
            f.schema,
            json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "mode": {"anyOf": [{"const": "fast"}, {"const": "slow"}]},
                    "size": {"anyOf": [{"type": "integer"}, {"type": "string"}]},
                    "label": {"type": "string"}
                },
                "required": ["mode"]
            }),
            "{key}"
        );
        assert_eq!(
            said(&listed),
            format!(
                "{NOTE_LEAD} {lead}: (1) mode=fast, needs: size (more rules); (2) mode=slow, \
                 needs: label (more rules)."
            )
        );
    }
}

#[test]
fn a_root_all_of_with_no_root_fields_merges_its_branches_and_requires_their_union() {
    let listed = json!({"allOf": [
        {"properties": {"a": {"type": "string"}}, "required": ["a"]},
        {"properties": {"b": {"type": "number"}, "a": {"type": "string"}}, "required": ["b"]}
    ]});
    let f = fit(&listed);
    assert_eq!(
        f.schema,
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}, "b": {"type": "number"}},
            "required": ["a", "b"]
        }),
        "no additionalProperties is invented"
    );
    assert_eq!(f.keys(), ["allOf"]);
}

/// A root whose `properties` is not an object declares no fields: it takes
/// the branches', and keeps its own `required` first.
#[test]
fn a_merge_keeps_the_roots_own_required_and_replaces_properties_that_are_not_an_object() {
    let listed = json!({
        "type": "object",
        "properties": null,
        "required": ["id"],
        "oneOf": [
            {"properties": {"id": {"type": "string"}, "a": {"type": "integer"}},
                "required": ["a"]},
            {"properties": {"id": {"type": "string"}, "b": {"type": "integer"}},
                "required": ["b", "a"]}
        ]
    });
    assert_eq!(
        fit(&listed).schema,
        json!({
            "type": "object",
            "properties": {"id": {"type": "string"}, "a": {"type": "integer"},
                "b": {"type": "integer"}},
            "required": ["id", "a"]
        })
    );
}

/// Both at once: a `oneOf`'s shared need and an `allOf`'s, said in that order.
#[test]
fn two_root_combinators_are_each_taken_out_and_said() {
    let listed = json!({
        "type": "object",
        "allOf": [{"required": ["id"]}],
        "oneOf": [
            {"properties": {"id": {"type": "string"}, "x": {"type": "integer"}},
                "required": ["x", "id"]},
            {"properties": {"id": {"type": "string"}, "y": {"type": "integer"}},
                "required": ["y", "id"]}
        ]
    });
    let f = fit(&listed);
    no_root_combinator(&f.schema);
    assert_eq!(f.keys(), ["oneOf", "allOf"]);
    assert_eq!(f.schema["required"], json!(["id"]));
    assert_eq!(
        f.schema["properties"],
        json!({"id": {"type": "string"}, "x": {"type": "integer"}, "y": {"type": "integer"}})
    );
    assert_eq!(
        said(&listed),
        format!(
            "{NOTE_LEAD} exactly one of these forms: (1) needs: x, id; (2) needs: y, id. allOf: \
             [{{\"required\":[\"id\"]}}]"
        )
    );
}

#[test]
fn a_schema_with_no_root_combinator_is_offered_as_it_was() {
    for (listed, want) in [
        (
            json!({"type": "object", "properties": {"text": {"type": "string"}},
                "required": ["text"]}),
            None,
        ),
        (
            json!({"properties": {"x": {"type": "string"}}}),
            Some(json!({"type": "object", "properties": {"x": {"type": "string"}}})),
        ),
        (json!({}), Some(json!({"type": "object"}))),
    ] {
        let f = fit(&listed);
        let want = want.unwrap_or_else(|| listed.clone());
        assert_eq!(f.schema.to_string(), want.to_string(), "byte for byte");
        assert!(f.removed.is_empty());
    }
}

#[test]
fn a_root_that_is_not_an_object_is_offered_as_an_empty_object() {
    for listed in [
        Value::Null,
        json!("object"),
        json!([{"oneOf": []}]),
        json!(true),
        json!(3),
    ] {
        assert_eq!(
            fit(&listed),
            Fit {
                schema: json!({"type": "object"}),
                removed: vec![]
            },
            "{listed}"
        );
    }
}

/// Below the root the server's schema stays its own, combinators and
/// conditions included, whether or not its root lost one.
#[test]
fn combinators_below_the_root_are_kept() {
    let deep = json!({
        "v": {"oneOf": [{"type": "string"}, {"type": "integer"}]},
        "w": {"allOf": [{"minimum": 1}, {"maximum": 9}]},
        "z": {"type": "object", "anyOf": [{"required": ["p"]}, {"required": ["q"]}],
            "not": {"required": ["r"]}}
    });
    let listed = json!({"type": "object", "properties": deep,
        "if": {"required": ["v"]}, "then": {"required": ["w"]}});
    assert_eq!(fit(&listed).schema.to_string(), listed.to_string());
    let mut rooted = listed.clone();
    rooted["anyOf"] = json!([{"required": ["v"]}, {"required": ["w"]}]);
    let f = fit(&rooted);
    assert_eq!(f.schema, listed, "only the root's anyOf went");
    assert_eq!(f.schema["properties"], deep);
}

/// A form is a branch that fixes or needs a field: a branch that is not an
/// object, or one that says neither, sends the whole key to its JSON.
#[test]
fn a_combinator_a_form_cannot_say_is_said_as_its_json() {
    for one_of in [
        json!([{"$ref": "#/$defs/a"}, {"required": ["k"]}]),
        json!([true, {"required": ["k"]}]),
        json!([]),
        json!("not a list"),
    ] {
        let listed = json!({"type": "object", "properties": {"k": {"type": "string"}},
            "oneOf": one_of});
        let f = fit(&listed);
        no_root_combinator(&f.schema);
        assert_eq!(said(&listed), format!("{NOTE_LEAD} oneOf: {one_of}"));
    }
}

#[test]
fn the_note_is_cut_at_its_cap() {
    let forms: Vec<Value> = (0..200)
        .map(|i| {
            json!({"properties": {"name": {"const": format!("a-rather-long-fixed-name-{i:04}")}},
                "required": ["name", "other"]})
        })
        .collect();
    let listed = json!({"type": "object", "properties": {"name": {"type": "string"},
        "other": {"type": "string"}}, "oneOf": forms});
    let note = said(&listed);
    assert_eq!(note.chars().count(), NOTE_MAX + 1, "{note}");
    assert!(note.starts_with(NOTE_LEAD), "{note}");
    assert!(note.ends_with('…'), "{note}");
    let short = said(&job_schema());
    assert!(short.chars().count() < NOTE_MAX && !short.ends_with('…'));
}

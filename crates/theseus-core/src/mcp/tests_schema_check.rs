//! The listing check (issue 71, line 3) against what the provider does. The oracle is the provider itself: 753
//! invented schemas, one defect each, sent to Anthropic's token-count endpoint on 2026-12-06 (the call costs
//! nothing) as the middle one of three tools, each with the answer (`tests/fixtures/mcp_provider_schemas.json`;
//! each case's `accepted` is whether it took it, and `says` what it said when it named the part). A rule is
//! here because the provider was seen to enforce it, and the first test holds that both ways: the check takes
//! every schema the provider took, and refuses every one it refused but those of the other dialects.
//!
//! To read the provider again, send each `schema` as a tool's `input_schema` to `POST /v1/messages/count_tokens`
//! and write what it answers (200, or the 400 and its words) beside the case; run the first test, and a rule that
//! changed shows as a case it takes or refuses wrongly.

use serde_json::{json, Value};

use super::{check, MAX_DEPTH};
use crate::mcp::schema_fit::fit;

const PROBES: &str = include_str!("../../tests/fixtures/mcp_provider_schemas.json");

/// The schemas the provider refuses that the check takes, and why: each declares another dialect (`$schema`
/// draft 4, 6, 7 or 2019-09), whose metaschema differs from 2020-12's keyword by keyword, so below the root only
/// the default dialect is read. A 400 the check does not foresee is the turn's to meet (`aside.rs`).
const OTHER_DIALECTS: [&str; 18] = [
    "r2/dialect/07-exclusiveMinimum-true",
    "r2/dialect/07-required-true-in-field",
    "r2/dialect/07-type-foo",
    "r2/dialect/04-exclusiveMinimum-number",
    "r2/dialect/04-required-empty-array",
    "r2/dialect/04-type-foo",
    "r2/dialect/2019-type-foo",
    "r3/dialect/07-dependencies-bad",
    "r3/dialect/07-additionalItems-bad",
    "r3/dialect/07-items-tuple-bad-member",
    "r3/dialect/07-items-empty-array",
    "r3/dialect/07-required-dup",
    "r3/dialect/06-exclusiveMinimum-true",
    "r3/dialect/04-type-array-dup",
    "r3/dialect/2019-$defs-bad-member",
    "r3/dialect/2019-unevaluatedItems-number",
    "r3/dialect/2019-items-array-empty",
    "r3/dialect/2019-items-tuple-bad-member",
];

fn probes() -> Vec<Value> {
    serde_json::from_str(PROBES).expect("the fixture is a list of cases")
}

/// The brief's test, both ways, over every case the provider was asked.
#[test]
fn the_check_takes_what_the_provider_took_and_refuses_what_it_refused() {
    let cases = probes();
    assert!(cases.len() >= 750, "{} cases", cases.len());
    let took = cases.iter().filter(|c| c["accepted"] == true).count();
    assert!(
        took > 300 && took < cases.len() - 300,
        "{took} of {} taken",
        cases.len()
    );
    let (mut refuses_wrongly, mut misses) = (vec![], vec![]);
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        match (c["accepted"].as_bool().unwrap(), check(&c["schema"])) {
            (true, Err(why)) => refuses_wrongly.push(format!("{name}: {why}")),
            (false, Ok(())) => misses.push(name.to_string()),
            _ => {}
        }
    }
    assert!(
        refuses_wrongly.is_empty(),
        "the check refuses what the provider took:\n{}",
        refuses_wrongly.join("\n")
    );
    // Every case the check takes that the provider refused declares another dialect, and is named above.
    let mut expected: Vec<String> = OTHER_DIALECTS.iter().map(|n| n.to_string()).collect();
    expected.sort();
    misses.sort();
    assert_eq!(
        misses, expected,
        "a case the provider refuses that the check takes, or the other way about"
    );
    for name in &misses {
        let case = cases.iter().find(|c| c["name"] == name.as_str()).unwrap();
        let declared = case["schema"]["$schema"].as_str().unwrap_or("");
        assert!(
            !declared.is_empty() && !declared.contains("2020-12"),
            "{name} is refused in the default dialect: {case}"
        );
    }
}

/// What `fit` makes of a schema the providers refuse for its root is a schema they take: the three root keys a
/// provider refuses are taken out, and a root with no `type` has one.
#[test]
fn what_fit_adapts_is_taken() {
    for c in probes() {
        let name = c["name"].as_str().unwrap();
        let adapted = [
            "r1/root-oneOf",
            "r1/root-anyOf",
            "r1/root-allOf",
            "r1/root-type-missing",
            "r1/root-type-empty-object",
            "r3/rootnull/allOf",
        ];
        if adapted.contains(&name) {
            assert!(
                check(&c["schema"]).is_err(),
                "{name}: the provider's own refusal"
            );
            assert_eq!(check(&fit(&c["schema"]).schema), Ok(()), "{name}");
        }
    }
}

fn root(extra: Value) -> Value {
    let mut r = json!({"type": "object", "properties": {"a": {"type": "string"}}});
    for (k, v) in extra.as_object().unwrap() {
        r[k] = v.clone();
    }
    r
}

fn field(schema: Value) -> Value {
    json!({"type": "object", "properties": {"a": schema}})
}

fn why(schema: &Value) -> String {
    check(schema).expect_err("refused")
}

/// A name for each part of a schema a reason points to, so the owner is told which tool's which part.
#[test]
fn a_reason_names_the_part_of_the_schema_and_what_it_must_be() {
    let cases = [
        (
            field(json!({"type": "object", "properties": {"mode": {"type": "foo"}}})),
            "properties.a.properties.mode.type must be one of array, boolean, integer, null, number, object, string, or a list of them",
        ),
        (
            field(json!({"anyOf": [{"type": "string"}, {"minLength": -1}]})),
            "properties.a.anyOf[1].minLength must be a whole number, 0 or more",
        ),
        (
            field(json!({"type": "string", "required": true})),
            "properties.a.required must be a list of names, none twice",
        ),
        (
            root(json!({"$defs": {"x": {"items": [{"type": "string"}]}}})),
            "$defs.x.items must be a schema (an object, or true or false)",
        ),
        (
            field(json!({"type": "number", "exclusiveMinimum": true})),
            "properties.a.exclusiveMinimum must be a number",
        ),
        (
            field(json!({"oneOf": []})),
            "properties.a.oneOf must be a list of one or more schemas",
        ),
        (
            field(json!({"$id": "https://example.test/x#frag"})),
            "properties.a.$id must be a string with no fragment",
        ),
    ];
    for (schema, want) in cases {
        assert_eq!(why(&schema), want);
    }
    // The root's own words.
    assert_eq!(
        why(&json!({"type": "string"})),
        "its root type is \"string\", and the providers take \"object\""
    );
    assert_eq!(
        why(&json!({"properties": {}})),
        "its root type is missing, and the providers take \"object\""
    );
    assert_eq!(
        why(&root(
            json!({"properties": {"user name": {"type": "string"}}})
        )),
        "the property name \"user name\" is not 1 to 64 of letters, digits, _, . and -"
    );
    assert_eq!(
        why(&root(json!({"oneOf": [{}]}))),
        "it has oneOf at its root, which the providers refuse"
    );
    assert_eq!(why(&json!([1])), "its schema is not an object");
}

/// What a reason quotes of the server's own words is one line and bounded, whatever the server chose.
#[test]
fn a_reason_quotes_at_most_a_line_of_what_the_server_wrote() {
    let long = "k".repeat(500);
    let said = why(&root(json!({"properties": {long: {"type": "string"}}})));
    assert!(said.len() < 200, "{said}");
    assert!(said.contains('…'), "{said}");
    let said = why(&root(json!({"properties": {"a\nb": {"type": "string"}}})));
    assert!(!said.contains('\n'), "{said}");
    let said = why(&json!({"type": "x".repeat(500)}));
    assert!(said.len() < 200 && !said.contains('\n'), "{said}");
    // A name below the root, in the path of a reason, is bounded too, and so is the whole of it (issue 71, review
    // round 1): a megabyte of key is a line.
    let huge = "k\n".repeat(500_000);
    for schema in [
        root(json!({"$defs": {huge.clone(): {"type": "foo"}}})),
        field(json!({"properties": {huge.clone(): {"type": "foo"}}})),
        field(json!({"anyOf": [{"properties": {huge.clone(): {"minLength": -1}}}]})),
    ] {
        let said = why(&schema);
        assert!(said.chars().count() <= 301, "{} characters", said.len());
        assert!(!said.contains('\n'), "{said}");
        assert!(
            said.contains("must "),
            "the reason is still a reason: {said}"
        );
    }
    // A path of deep long names is cut as a whole.
    let mut deep = json!({"type": "foo"});
    for _ in 0..30 {
        deep = json!({"properties": {"n".repeat(60): deep}});
    }
    let said = why(&field(deep));
    assert!(said.chars().count() <= 301, "{} characters", said.len());
}

#[test]
fn the_root_is_an_object_the_providers_take() {
    let takes = |s: Value| assert_eq!(check(&s), Ok(()), "{s}");
    takes(json!({"type": "object"}));
    takes(root(
        json!({"required": ["a"], "additionalProperties": false}),
    ));
    // `null` at the root is read as nothing, as the provider reads it.
    takes(root(
        json!({"properties": null, "required": null, "title": null, "default": null}),
    ));
    takes(json!({"type": "object", "properties": null}));
    // A field named like a keyword is a field.
    takes(
        json!({"type": "object", "properties": {"type": {"type": "string"},
        "required": {"type": "string"}, "enum": {"type": "string"}, "items": {"type": "string"},
        "oneOf": {"type": "string"}, "minimum": {"type": "string"}}, "required": ["type"]}),
    );
    // Names of 1 to 64 of the letters, digits and `_ . -`.
    let longest = "k".repeat(64);
    for name in [
        "a",
        "A9",
        "a.b",
        "a-b",
        "a_b",
        ".",
        "-",
        "123",
        longest.as_str(),
    ] {
        takes(json!({"type": "object", "properties": {name: {}}}));
    }
    let refuses = |s: Value| assert!(check(&s).is_err(), "{s}");
    for type_ in [
        json!("string"),
        json!("Object"),
        json!(["object"]),
        json!(null),
        json!(5),
    ] {
        refuses(json!({"type": type_, "properties": {}}));
    }
    refuses(json!({"properties": {}}));
    for key in ["oneOf", "anyOf", "allOf"] {
        refuses(root(json!({ key: [{}] })));
        refuses(root(json!({ key: null })));
    }
    refuses(root(json!({"properties": []})));
    refuses(root(json!({"properties": "a"})));
    let too_long = "k".repeat(65);
    for name in [
        "",
        "user name",
        "$filter",
        "@odata",
        "a:b",
        "a/b",
        "caf\u{e9}",
        "a\n",
        too_long.as_str(),
    ] {
        refuses(json!({"type": "object", "properties": {name: {}}}));
    }
    // The name's rule is the root's own: nested, a name is any string.
    takes(field(
        json!({"type": "object", "properties": {"user name": {}, "$x": {}}}),
    ));
    takes(root(json!({"$defs": {"user name": {"type": "string"}}})));
    refuses(root(json!({"required": "a"})));
    refuses(root(json!({"required": [1]})));
    refuses(root(json!({"required": ["a", "a"]})));
}

#[test]
fn a_schema_nests_no_more_than_the_providers_take() {
    // `levels` objects deep, the root the first, the innermost holding a scalar, which is no level.
    let nest = |levels: usize| {
        let mut inner = json!({"y": 1});
        for _ in 2..levels {
            inner = json!({ "x": inner });
        }
        json!({"type": "object", "x": inner})
    };
    assert_eq!(check(&nest(MAX_DEPTH)), Ok(()));
    assert_eq!(
        why(&nest(MAX_DEPTH + 1)),
        "it nests more than 64 levels of objects and arrays"
    );
    // Arrays count as levels too.
    let mut list = json!(["a"]);
    for _ in 0..MAX_DEPTH - 2 {
        list = json!([list]);
    }
    assert_eq!(
        check(&json!({"type": "object", "default": list.clone()})),
        Ok(())
    );
    assert!(check(&json!({"type": "object", "default": [list]})).is_err());
    // A hostile depth is refused at the bound, not walked.
    let mut deep = json!(1);
    for _ in 0..2_000 {
        deep = json!({ "x": deep });
    }
    assert!(check(&json!({"type": "object", "x": deep})).is_err());
}

#[test]
fn the_dialect_a_schema_names_is_one_the_providers_know() {
    let schema = |uri: Value| root(json!({ "$schema": uri }));
    for dialect in ["draft-04", "draft-06", "draft-07"] {
        for scheme in ["http", "https"] {
            for end in ["#", ""] {
                let uri = format!("{scheme}://json-schema.org/{dialect}/schema{end}");
                assert_eq!(check(&schema(json!(uri))), Ok(()), "{uri}");
            }
        }
    }
    for dialect in ["2019-09", "2020-12"] {
        for scheme in ["http", "https"] {
            for end in ["#", ""] {
                let uri = format!("{scheme}://json-schema.org/draft/{dialect}/schema{end}");
                assert_eq!(check(&schema(json!(uri))), Ok(()), "{uri}");
            }
        }
    }
    assert_eq!(check(&schema(json!(null))), Ok(()));
    for uri in [
        "http://json-schema.org/draft-03/schema#",
        "http://json-schema.org/schema#",
        "https://json-schema.org/draft/2018-01/schema",
        "https://json-schema.org/draft/2020-12/hyper-schema",
        "HTTPS://json-schema.org/draft/2020-12/schema",
        "https://json-schema.org/draft/2020-12/schema ",
        "https://example.test/dialect",
        "",
    ] {
        let said = why(&schema(json!(uri)));
        assert!(
            said.starts_with("its $schema names a dialect the providers do not take"),
            "{uri}: {said}"
        );
    }
    for not_a_string in [json!(5), json!(true), json!([])] {
        assert!(why(&schema(not_a_string)).starts_with("its $schema is "));
    }
    // A schema of another dialect is read for its root alone: `exclusiveMinimum: true` is draft 4's.
    let old = json!({"$schema": "http://json-schema.org/draft-04/schema#", "type": "object",
        "properties": {"a": {"type": "number", "minimum": 0, "exclusiveMinimum": true}}});
    assert_eq!(check(&old), Ok(()));
    let mut default = old.clone();
    default["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    assert!(why(&default).contains("exclusiveMinimum"), "{default}");
    default.as_object_mut().unwrap().remove("$schema");
    assert!(why(&default).contains("exclusiveMinimum"));
    // Its root is read all the same.
    let mut bad_root = old;
    bad_root["properties"] = json!({"user name": {}});
    assert!(check(&bad_root).is_err());
}

/// Every keyword below the root is read in every place a schema can sit, and only there: a defect in a value
/// that is data (a default, a constant, an enum, an example, a vendor's own key) is not one.
#[test]
fn a_defect_is_read_wherever_a_schema_sits_and_nowhere_else() {
    let bad = json!({"type": "foo"});
    let places = [
        field(bad.clone()),
        root(json!({"$defs": {"x": bad.clone()}})),
        root(json!({"definitions": {"x": bad.clone()}})),
        field(json!({"type": "array", "items": bad.clone()})),
        root(json!({"additionalProperties": bad.clone()})),
        field(json!({"anyOf": [bad.clone()]})),
        field(json!({"oneOf": [{}, bad.clone()]})),
        field(json!({"allOf": [bad.clone()]})),
        field(json!({"not": bad.clone()})),
        field(json!({"if": bad.clone()})),
        field(json!({"then": bad.clone()})),
        field(json!({"else": bad.clone()})),
        field(json!({"type": "array", "contains": bad.clone()})),
        field(json!({"type": "object", "propertyNames": bad.clone()})),
        field(json!({"type": "object", "patternProperties": {"^x": bad.clone()}})),
        field(json!({"type": "object", "dependentSchemas": {"x": bad.clone()}})),
        field(json!({"type": "array", "prefixItems": [bad.clone()]})),
        field(json!({"type": "object", "unevaluatedProperties": bad.clone()})),
        field(json!({"type": "array", "unevaluatedItems": bad.clone()})),
        field(json!({"type": "string", "contentSchema": bad.clone()})),
        field(
            json!({"type": "object", "properties": {"b": {"type": "object", "properties": {"c": bad.clone()}}}}),
        ),
        root(json!({"not": bad.clone()})),
    ];
    for place in places {
        assert!(check(&place).is_err(), "{place}");
    }
    let data = [
        field(json!({"type": "string", "default": bad.clone()})),
        field(json!({"const": bad.clone()})),
        field(json!({"enum": [bad.clone()]})),
        field(json!({"type": "string", "examples": [bad.clone()]})),
        field(json!({"type": "string", "x-vendor": bad.clone()})),
        root(json!({"x-vendor": bad.clone()})),
    ];
    for place in data {
        assert_eq!(check(&place), Ok(()), "{place}");
    }
}

/// Each kind of keyword, with a value it takes and ones it does not, as the provider took them.
#[test]
fn a_keyword_holds_the_kind_of_value_the_metaschema_says() {
    let kinds: [(&[&str], &[Value], &[Value]); 8] = [
        (
            &[
                "minLength",
                "maxLength",
                "minItems",
                "maxItems",
                "minProperties",
                "maxProperties",
                "minContains",
                "maxContains",
            ],
            &[json!(0), json!(3), json!(3.0)],
            &[json!(-1), json!("1"), json!(1.5), json!(null), json!(true)],
        ),
        (
            &["minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum"],
            &[json!(0), json!(-1.5), json!(1e300)],
            &[json!("0"), json!(true), json!(null)],
        ),
        (
            &["multipleOf"],
            &[json!(0.5), json!(2)],
            &[json!(0), json!(-1), json!("2"), json!(true)],
        ),
        (
            &[
                "pattern",
                "format",
                "title",
                "description",
                "$comment",
                "contentEncoding",
                "contentMediaType",
                "$ref",
                "$dynamicRef",
            ],
            &[json!(""), json!("text"), json!("[")],
            &[json!(5), json!(null), json!([]), json!({}), json!(true)],
        ),
        (
            &["uniqueItems", "deprecated", "readOnly", "writeOnly"],
            &[json!(true), json!(false)],
            &[json!("true"), json!(1), json!(null)],
        ),
        (
            &["enum"],
            &[json!([]), json!([1, "a", null, {}]), json!(["x", "x"])],
            &[json!("x"), json!(null), json!({}), json!(5)],
        ),
        (
            &["examples"],
            &[json!([]), json!(["a", 1])],
            &[json!("x"), json!(5), json!(null), json!({})],
        ),
        (
            &["dependentRequired"],
            &[json!({}), json!({"a": ["b"]})],
            &[
                json!({"a": "b"}),
                json!({"a": ["b", "b"]}),
                json!({"a": [1]}),
                json!([]),
            ],
        ),
    ];
    for (keywords, takes, refuses) in kinds {
        for k in keywords {
            for v in takes {
                let s = field(json!({ *k: v }));
                assert_eq!(check(&s), Ok(()), "{s}");
            }
            for v in refuses {
                let s = field(json!({ *k: v }));
                assert!(check(&s).is_err(), "{s}");
            }
        }
    }
    // `type`, `required`, a subschema, a list of them, a map of them, an id and an anchor.
    for v in [
        json!("string"),
        json!(["string", "null"]),
        json!(["array", "boolean", "integer", "null", "number", "object", "string"]),
    ] {
        assert_eq!(check(&field(json!({ "type": v }))), Ok(()));
    }
    for v in [
        json!("any"),
        json!("int"),
        json!("String"),
        json!([]),
        json!(["string", "string"]),
        json!(["string", 1]),
        json!(null),
        json!({}),
    ] {
        assert!(check(&field(json!({ "type": v }))).is_err(), "{v}");
    }
    for v in [json!([]), json!(["x", "y"])] {
        assert_eq!(
            check(&field(json!({"type": "object", "required": v}))),
            Ok(())
        );
    }
    for v in [
        json!(true),
        json!("a"),
        json!(["a", "a"]),
        json!([1]),
        json!(null),
        json!({}),
    ] {
        assert!(
            check(&field(json!({"type": "object", "required": v}))).is_err(),
            "{v}"
        );
    }
    for k in [
        "additionalProperties",
        "items",
        "contains",
        "propertyNames",
        "if",
        "then",
        "else",
        "not",
        "unevaluatedProperties",
        "unevaluatedItems",
        "contentSchema",
    ] {
        for v in [json!(true), json!(false), json!({})] {
            assert_eq!(check(&field(json!({ k: v }))), Ok(()), "{k}");
        }
        for v in [json!("x"), json!(5), json!(null), json!([])] {
            assert!(check(&field(json!({ k: v }))).is_err(), "{k}");
        }
    }
    for k in ["allOf", "anyOf", "oneOf", "prefixItems"] {
        for v in [
            json!([{}]),
            json!([true, false]),
            json!([{"type": "string"}, {"type": "number"}]),
        ] {
            assert_eq!(check(&field(json!({ k: v }))), Ok(()), "{k}");
        }
        for v in [
            json!([]),
            json!({}),
            json!("x"),
            json!(null),
            json!([5]),
            json!([null]),
            json!(["x"]),
        ] {
            assert!(check(&field(json!({ k: v }))).is_err(), "{k}");
        }
    }
    for k in ["properties", "patternProperties", "dependentSchemas"] {
        for v in [
            json!({}),
            json!({"x": true}),
            json!({"x": {"type": "string"}}),
        ] {
            assert_eq!(check(&field(json!({ k: v }))), Ok(()), "{k}");
        }
        for v in [
            json!([]),
            json!("x"),
            json!(null),
            json!({"x": 5}),
            json!({"x": null}),
            json!({"x": "string"}),
        ] {
            assert!(check(&field(json!({ k: v }))).is_err(), "{k}");
        }
    }
    for (id, ok) in [
        ("https://example.test/x", true),
        ("x", true),
        ("https://example.test/x#", true),
        ("https://example.test/x#frag", false),
        ("a#b#", false),
    ] {
        assert_eq!(check(&field(json!({"$id": id}))).is_ok(), ok, "{id}");
    }
    assert!(check(&field(json!({"$id": 5}))).is_err());
    for (anchor, ok) in [
        ("a1", true),
        ("_a", true),
        ("a-b.c_d", true),
        ("1a", false),
        ("a b", false),
        ("", false),
    ] {
        assert_eq!(
            check(&field(json!({"$anchor": anchor}))).is_ok(),
            ok,
            "{anchor}"
        );
    }
    assert!(check(&field(json!({"$anchor": 5}))).is_err());
    // A keyword the metaschema does not know is no one's business, and a pattern is never compiled.
    assert_eq!(
        check(&field(
            json!({"x-vendor": 5, "madeUp": [1], "pattern": "(", "format": "nonesuch"})
        )),
        Ok(())
    );
}

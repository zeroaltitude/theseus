//! The places a provider's 400 names a tool (issue 71, line 2), and what is said of them. The messages are invented
//! in the shapes Anthropic's API writes (`tools.<n>.custom.input_schema...`, read off its token-count endpoint on
//! 2026-12-06).

use super::{named, Named, Said, WORDS_MAX};

fn indexes(error: &str) -> Vec<usize> {
    named(error).iter().map(|n| n.index).collect()
}

#[test]
fn a_400_that_names_a_tools_own_definition_names_the_tool() {
    let combinator = "invalid_request_error: tools.17.custom.input_schema: input_schema does not \
                      support oneOf, allOf, or anyOf at the top level";
    assert_eq!(
        named(combinator),
        vec![Named {
            index: 17,
            words: "input_schema: input_schema does not support oneOf, allOf, or anyOf at the top \
                    level"
                .into()
        }]
    );
    // Deeper in the schema, and each way the provider writes the path.
    for (error, index, words) in [
        (
            "invalid_request_error: tools.1.custom.input_schema.type: Input should be 'object'",
            1,
            "input_schema.type: Input should be 'object'",
        ),
        (
            "invalid_request_error: tools.0.custom.input_schema: JSON schema is invalid.",
            0,
            "input_schema: JSON schema is invalid.",
        ),
        (
            "invalid_request_error: tools.3.input_schema.required: Input should be a valid list",
            3,
            "input_schema.required: Input should be a valid list",
        ),
        (
            "invalid_request_error: tools.2.custom.name: String should match pattern",
            2,
            "name: String should match pattern",
        ),
        (
            "invalid_request_error: tools.5.description: Field required",
            5,
            "description: Field required",
        ),
        // No prefix at all, as an API that gives only the path says it.
        ("tools.9.custom.input_schema: nope", 9, "input_schema: nope"),
    ] {
        assert_eq!(
            named(error),
            vec![Named {
                index,
                words: words.into()
            }],
            "{error}"
        );
    }
}

#[test]
fn every_tool_a_400_names_is_named_once() {
    let two = "tools.1.custom.input_schema.type: Input should be 'object'; \
               tools.4.custom.input_schema: JSON schema is invalid; \
               tools.1.custom.input_schema.type: again";
    assert_eq!(indexes(two), [1, 4]);
    // The words of a tool run from its own place to the end.
    assert_eq!(
        named(two)[1].words,
        "input_schema: JSON schema is invalid; tools.1.custom.input_schema.type: again"
    );
}

/// What is not a tool's own definition is not read: the lane is a tool's schema, and anything else in a request
/// that has the words `tools.<n>` is the provider's complaint about the request.
#[test]
fn a_400_about_anything_else_names_no_tool() {
    for error in [
        // A part of the tool that is not its own definition.
        "invalid_request_error: tools.2.cache_control: Extra inputs are not permitted",
        "invalid_request_error: tools.2.custom.cache_control.ttl: Input should be '5m'",
        "invalid_request_error: tools.0.type: Field required",
        // Not a path of the request's tools.
        "invalid_request_error: messages.0.content.tools.2.custom.input_schema: x",
        "invalid_request_error: mytools.3.custom.input_schema: x",
        "invalid_request_error: my_tools.3.custom.input_schema: x",
        "invalid_request_error: tools.x.custom.input_schema: x",
        "invalid_request_error: tools..custom.input_schema: x",
        "invalid_request_error: tools.3 custom.input_schema: x",
        "invalid_request_error: tools.3",
        "invalid_request_error: tools.3.",
        // A word that only starts like a part of the definition.
        "invalid_request_error: tools.3.custom.input_schemas: x",
        "invalid_request_error: tools.3.names: x",
        "invalid_request_error: tools.3.description_long: x",
        // Other refusals.
        "invalid_request_error: messages.0.content.1.image.source.base64.data: Could not process image",
        "invalid_request_error: prompt is too long: 213402 tokens > 200000 maximum",
        "invalid_request_error: messages: roles must alternate",
        "tools are fine",
        "",
    ] {
        assert!(named(error).is_empty(), "{error}: {:?}", named(error));
    }
}

#[test]
fn the_words_are_one_line_and_bounded() {
    let long = format!(
        "invalid_request_error: tools.1.custom.input_schema: {}\n\tline two\u{7}",
        "x".repeat(1_000)
    );
    let n = &named(&long)[0];
    assert!(!n.words.contains(['\n', '\t', '\u{7}']), "{:?}", n.words);
    assert!(n.words.ends_with('…'), "cut, and said so");
    assert_eq!(n.words.chars().count(), WORDS_MAX + 1);
    // An index too big for a number names nothing, and never panics.
    assert!(named("tools.99999999999999999999999999.custom.input_schema: x").is_empty());
}

/// A server that lists a tool with a new reason every time costs a few bytes each and never more than 4,096
/// of them (issue 71, review round 1); one reason is said once.
#[test]
fn the_tools_said_already_are_remembered_in_a_bounded_few_bytes() {
    let said = Said::default();
    assert!(said.first("mcp__a__t", "its reason"));
    assert!(!said.first("mcp__a__t", "its reason"), "said once");
    assert!(
        said.first("mcp__a__t", "another reason"),
        "a new reason is new"
    );
    assert!(said.first("mcp__a__u", "its reason"), "so is another tool");
    for i in 0..10_000 {
        said.first(
            "mcp__a__t",
            &format!("a reason of {i}, {}", "x".repeat(2_000)),
        );
    }
    assert!(said.len() <= 4_096, "{} remembered", said.len());
    assert!(!said.is_empty());
}

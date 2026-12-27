//! What Theseus relies on in packages it did not write, so that a bump of one shows here and not in a conversation.
//! It is a test of `theseusd`, the crate at the top, because a package can behave otherwise with a feature that only
//! another dependency asks for, and here every one of them is on.

use serde_json::Value;
use std::collections::HashMap;

/// The key `serde_json` gives a meaning of its own, with its `raw_value` feature: its text is read as JSON in its place.
const TOKEN: &str = "$serde_json::private::RawValue";

/// `inner` as the text under [`TOKEN`], in an object.
fn wrapped(inner: &str) -> String {
    let mut o = serde_json::Map::new();
    o.insert(TOKEN.into(), inner.into());
    serde_json::to_string(&o).unwrap()
}

/// JSON whose text holds JSON whose text holds JSON, `layers` deep, each layer with 120 arrays of its own: under the
/// reader's limit of 128 levels one by one, and over any stack together.
fn layered(layers: usize) -> String {
    let mut nested = "1".to_string();
    for _ in 0..layers {
        nested = format!("{}{nested}{}", "[".repeat(120), "]".repeat(120))
            .replace('\\', "\\u005c")
            .replace('"', "\\u0022");
        nested = format!("{{\"{TOKEN}\":\"{nested}\"}}");
    }
    nested
}

/// Read on a small stack.
#[test]
fn json_inside_json_many_layers_deep_is_an_error() {
    let text = layered(400);
    let read = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || serde_json::from_str::<Value>(&text).map(|_| ()))
        .unwrap()
        .join()
        .unwrap();
    assert!(read.is_err(), "it is refused, not read");
}

/// One layer of it reads as it always did, and what is no JSON is refused.
#[test]
fn one_layer_reads_as_before_and_what_is_not_json_is_refused() {
    let v: Value = serde_json::from_str(&wrapped("[1, 2]")).unwrap();
    assert_eq!(v, serde_json::json!([1, 2]));
    for bad in ["1,2", "", "{"] {
        assert!(
            serde_json::from_str::<Value>(&wrapped(bad)).is_err(),
            "{bad}"
        );
    }
}

/// Numbers and text are written as they were read: what is stored decodes and encodes again byte for byte.
#[test]
fn a_value_is_written_as_it_was_read() {
    for text in [
        "-0.0",
        "0.1",
        "1e-7",
        "18446744073709551615",
        "-9223372036854775808",
        "1.7976931348623157e+308",
        r#"{"a":[1,2.5,null,true],"tide":"räk\n\u0001 \"high\" 🌊"}"#,
    ] {
        let v: Value = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&v).unwrap(), text);
        assert_eq!(v.to_string(), text);
    }
    // Longer than any buffer a writer may put between.
    let long = serde_json::json!({"a": "é🌊".repeat(500), "b": vec!["x"; 200]});
    assert_eq!(long.to_string(), serde_json::to_string(&long).unwrap());
    assert_eq!(
        format!("{long:#}"),
        serde_json::to_string_pretty(&long).unwrap()
    );
}

/// The reader's own words about a bad key are text.
#[test]
fn a_bad_key_is_said_in_text() {
    let e = serde_json::from_str::<HashMap<bool, i32>>("{\"éx\":1}").unwrap_err();
    let said = e.to_string();
    assert!(std::str::from_utf8(said.as_bytes()).is_ok(), "{said:?}");
}

//! `fs_read` called with `name`, the field `file_read` takes, is read as the
//! path it holds; a call with more than one reading is left for the tool to
//! refuse.

use serde_json::json;

use crate::{default_registry, ToolCtx};

#[test]
fn a_read_by_name_reads_the_path_it_holds_and_says_so() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("sails.txt"), "jib\nmain\n").unwrap();
    let r = default_registry();
    let f = r
        .fit(
            "fs_read",
            &json!({"name": "sails.txt", "offset": 2, "limit": 1}),
        )
        .expect("a read by name is fitted");
    assert_eq!(f.wire, "fs_read");
    assert_eq!(
        f.input,
        json!({"path": "sails.txt", "offset": 2, "limit": 1})
    );
    assert_eq!(
        f.note.as_deref(),
        Some("[ran as fs_read {path}: it has no name field]"),
        "no file_read in this registry, so none is named"
    );
    let tool = r.by_wire(&f.wire).unwrap();
    let out = tool
        .run(&f.input, &ToolCtx::for_tests(d.path()))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(out.text.contains("main"), "{}", out.text);
}

#[test]
fn a_read_with_two_readings_is_left_as_it_came() {
    let r = default_registry();
    for input in [
        json!({"path": "a.txt"}),
        json!({"name": "a.txt", "path": "b.txt"}),
        json!({"name": "a.txt", "file": "b.txt"}),
        json!({"name": "a.zip", "member": "b.txt"}),
        json!({"name": " "}),
        json!({"name": 3}),
    ] {
        assert_eq!(r.fit("fs_read", &input), None, "{input}");
    }
    // Another tool's `name` is its own affair.
    assert_eq!(r.fit("fs_list", &json!({"name": "a"})), None);
}

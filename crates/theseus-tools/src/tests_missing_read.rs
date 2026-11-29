//! A read of a path that names nothing is the call's own mistake, marked a
//! refusal on its ledger row (so the nightly read files no cause for it); a
//! read that fails for any other reason is still the tool's failure.

use std::io::{Error, ErrorKind};
use std::path::Path;

use serde_json::json;

use crate::fs::{read_failed, Read, Unread};
use crate::{Tool, ToolCtx, ToolFailure};

fn refusal(f: &ToolFailure) -> bool {
    f.meta["refusal"] == json!(true)
}

#[test]
fn a_read_of_a_missing_file_is_a_marked_refusal() {
    let d = tempfile::tempdir().unwrap();
    let ctx = ToolCtx::for_tests(d.path());
    let f = Read
        .run(&json!({"path": "nope/consent.rs"}), &ctx)
        .unwrap_err();
    assert!(refusal(&f), "{f:?}");
    assert!(f.message.contains("No such file"), "{}", f.message);
}

#[test]
fn a_read_of_a_directory_or_through_a_file_is_a_marked_refusal() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.txt"), "x").unwrap();
    let ctx = ToolCtx::for_tests(d.path());
    let dir = Read.run(&json!({"path": "."}), &ctx).unwrap_err();
    assert!(refusal(&dir), "{dir:?}");
    let under = Read.run(&json!({"path": "a.txt/b"}), &ctx).unwrap_err();
    assert!(refusal(&under), "{under:?}");
}

#[test]
fn other_io_errors_stay_failures_of_the_tool() {
    let p = Path::new("/x/y");
    let denied = Error::from(ErrorKind::PermissionDenied);
    assert!(!refusal(&read_failed(p, &denied)));
    assert!(!refusal(&Unread::Io(denied).failure(p, "fs_read")));
    assert!(!refusal(&Unread::Over(9).failure(p, "fs_read")));
    let missing = Error::from(ErrorKind::NotFound);
    assert!(refusal(&read_failed(p, &missing)));
    assert!(refusal(&Unread::Io(missing).failure(p, "fs_read")));
}

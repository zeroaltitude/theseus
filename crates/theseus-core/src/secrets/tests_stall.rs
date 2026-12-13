//! An `op inject` that stalls (a slow vault, 2026-12: twenty references lost
//! to one ten-second silence). The batch's silence says nothing about any one
//! entry, so each is read on its own, and the ones that answer resolve. The
//! fake `op` here never answers an injection and answers a read by the item
//! in its reference; the reader's timeout is one second, so no test waits ten.
//! Every value is a made-up literal.

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use super::*;

const STALLING_OP: &str = r#"#!/bin/sh
case "$1" in
  inject) exec sleep 30 ;;
  read)
    item="$(echo "$3" | cut -d/ -f4)"
    case "$item" in
      gone) echo "[ERROR] 2026/12/10 17:17:00 \"gone\" isn't an item in the \"V\" vault" >&2; exit 1 ;;
      *) printf 'made-up-%s\n' "$item" ;;
    esac ;;
  *) exit 1 ;;
esac
"#;

fn stalling_reader(dir: &std::path::Path) -> OpReader {
    let op_bin = dir.join("op");
    std::fs::write(&op_bin, STALLING_OP).unwrap();
    std::fs::set_permissions(&op_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    OpReader::with_bin("test-not-a-token", op_bin).with_timeout(Duration::from_secs(1))
}

/// The injection of three stalls: the two that exist are read on their own
/// and resolve, the one that does not is named with its own words, and the
/// method says how they came.
#[tokio::test]
async fn a_stalled_injection_is_followed_by_a_read_of_each_reference() {
    let dir = tempfile::tempdir().unwrap();
    let reader = stalling_reader(dir.path());
    let refs: Vec<String> = ["alpha", "gone", "beta"]
        .iter()
        .map(|i| format!("op://V/{i}/notesPlain"))
        .collect();
    let fetched = reader.fetch(&refs).await;
    assert_eq!(fetched.method, "inject, then read");
    assert!(fetched.refused.is_none());
    assert_eq!(fetched.values.len(), 3);
    assert_eq!(
        fetched.values[0].as_ref().unwrap().as_str(),
        "made-up-alpha"
    );
    assert_eq!(fetched.values[2].as_ref().unwrap().as_str(), "made-up-beta");
    let gone = fetched.values[1].as_ref().unwrap_err();
    assert!(gone.contains("isn't an item"), "{gone}");
}

/// When every read stalls too, the failure is the read's own timeout, said
/// once per reference, not a silence about the batch.
#[tokio::test]
async fn when_the_reads_stall_too_each_reference_names_its_own_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let op_bin = dir.path().join("op");
    std::fs::write(&op_bin, "#!/bin/sh\nexec sleep 30\n").unwrap();
    std::fs::set_permissions(&op_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let reader =
        OpReader::with_bin("test-not-a-token", op_bin).with_timeout(Duration::from_secs(1));
    let refs: Vec<String> = ["alpha", "beta"]
        .iter()
        .map(|i| format!("op://V/{i}/notesPlain"))
        .collect();
    let fetched = reader.fetch(&refs).await;
    assert_eq!(fetched.method, "inject, then read");
    for v in &fetched.values {
        assert_eq!(
            v.as_ref().unwrap_err(),
            "op read did not answer within 1 s",
            "{v:?}"
        );
    }
}

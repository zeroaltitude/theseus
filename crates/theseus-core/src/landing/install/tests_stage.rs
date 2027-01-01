//! The staging directory (issue 20, the owner's machine: the four programs of an install that rolled back were still
//! there an hour later). The daemon replaces what is there whole at the next `stage`, and empties it once the helper
//! has copied or refused it.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::machine::{stage_into, unstage_from};
use super::*;

/// A build tree's `release/` with the four programs, each saying which build it is.
fn release(dir: &Path, build: &str) -> std::path::PathBuf {
    let out = dir.join("release");
    std::fs::create_dir_all(&out).unwrap();
    for b in BINARIES {
        std::fs::write(out.join(b), format!("{build} {b}")).unwrap();
    }
    out
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// What an earlier commit left (four programs, and a half-made copy of a crashed stage) never gets in the way of the
/// next: `stage` replaces the directory's content whole, and `unstage` empties it. A directory in it is refused.
#[test]
fn a_leftover_of_an_earlier_commit_is_replaced_whole_and_unstage_empties() {
    let d = tempfile::tempdir().unwrap();
    let stage = d.path().join("stage");
    std::fs::create_dir(&stage).unwrap();
    let first = release(&d.path().join("first"), "first");
    stage_into(&stage, &first).unwrap();
    std::fs::write(stage.join(".theseusd.new"), "half").unwrap();
    // The second build replaces all of it.
    let second = release(&d.path().join("second"), "second");
    stage_into(&stage, &second).unwrap();
    let mut want: Vec<String> = BINARIES.iter().map(|b| (*b).to_string()).collect();
    want.sort();
    assert_eq!(listing(&stage), want, "exactly the four, no leftover");
    for b in BINARIES {
        assert_eq!(
            std::fs::read_to_string(stage.join(b)).unwrap(),
            format!("second {b}")
        );
        assert_eq!(
            std::fs::metadata(stage.join(b))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }
    unstage_from(&stage).unwrap();
    assert!(listing(&stage).is_empty());
    // Emptying an empty directory is fine; a directory inside is refused, not removed.
    unstage_from(&stage).unwrap();
    std::fs::create_dir(stage.join("sub")).unwrap();
    assert!(format!("{:#}", stage_into(&stage, &second).unwrap_err()).contains("is a directory"));
    assert!(unstage_from(&stage).is_err() && stage.join("sub").is_dir());
    // A missing directory says whose step makes it.
    let e = unstage_from(&d.path().join("none")).unwrap_err();
    assert!(format!("{e:#}").contains("administrator"), "{e:#}");
}

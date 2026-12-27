//! The home the routine test runner (`scripts/routine-test.sh`) gives the programs under test. The
//! `self_build` tests look for cargo at `HOME/.cargo/bin`, so that home must lead to a cargo even when
//! the run's own `CARGO_HOME` holds packages and no programs, or they fail with "cargo: not found".

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Stands in for cargo: says where the test home's `.cargo` leads, and what `CARGO_HOME` it was given.
const CARGO: &str = "#!/bin/sh\n\
                     echo \"linked=$(cd \"$HOME/.cargo\" 2>/dev/null && pwd -P)\"\n\
                     echo \"cargo_home=$CARGO_HOME\"\n";

/// Run the runner for a developer whose home is `home` and whose `CARGO_HOME` is `cargo_home`; what
/// the stand-in cargo saw.
fn run(home: &Path, cargo_home: &Path) -> String {
    let cargo = home.join("cargo");
    std::fs::write(&cargo, CARGO).unwrap();
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let runner = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/routine-test.sh");
    let out = Command::new("bash")
        .arg(runner)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", home.display()))
        .env("HOME", home)
        .env("TMPDIR", home)
        .env("CARGO_HOME", cargo_home)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_cargo_home_with_no_programs_leaves_the_test_home_its_cargo() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let (own, packages) = (home.join(".cargo"), home.join("packages"));
    std::fs::create_dir_all(own.join("bin")).unwrap();
    std::fs::create_dir_all(&packages).unwrap();
    let saw = run(&home, &packages);
    assert!(
        saw.contains(&format!("linked={}\n", own.display())),
        "the test home's .cargo is not where cargo is: {saw}"
    );
    assert!(
        saw.contains(&format!("cargo_home={}\n", packages.display())),
        "the suite's own cargo lost the packages it was given: {saw}"
    );
}

#[test]
fn a_cargo_home_with_programs_of_its_own_is_the_one_linked() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let other = home.join("tools");
    std::fs::create_dir_all(home.join(".cargo/bin")).unwrap();
    std::fs::create_dir_all(other.join("bin")).unwrap();
    let saw = run(&home, &other);
    assert!(
        saw.contains(&format!("linked={}\n", other.display())),
        "{saw}"
    );
}

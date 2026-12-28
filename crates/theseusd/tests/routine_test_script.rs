//! The home `scripts/routine-test.sh` gives the programs under test, which this crate's own tests
//! start daemons in. The cases are Python's (`scripts/tests/test_routine_test.py`: a stand-in cargo
//! says what it was given); run from here too, a change of the script is judged by the Rust suite
//! as well as by the gate's script tests.

use std::path::Path;
use std::process::Command;

/// Every case of the script's own tests holds, among them that a CARGO_HOME of packages alone
/// leaves the test home's `.cargo` the one with the toolchain.
#[test]
fn the_test_homes_own_cases_hold() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new("python3")
        .args(["-B", "-m", "unittest", "-v"])
        .arg("scripts/tests/test_routine_test.py")
        .current_dir(root)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    let case = "test_a_cargo_home_of_packages_alone_leaves_the_test_home_the_toolchain";
    assert!(said.contains(case), "the case was not run: {said}");
}

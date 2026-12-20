//! A planted revert's run whose compiler was killed (a stop, the machine out of memory) ends
//! with cargo's 101, the code of a build the branch's code broke. It is told apart by its words:
//! a compiler that "didn't exit successfully" with a signal, and no compile error, is a run cut
//! short that answers nothing, never a broken build that rejects or proves a branch.

use std::os::unix::fs::PermissionsExt;

use super::planted::{Cargo, Ran, Tests};
use crate::rsi::tests_tree::fixture;

/// What cargo prints when a compiler it started is stopped by a signal.
const KILLED: &str = "error: could not compile `theseus-core` (lib test)\n\nCaused by:\n  process \
didn't exit successfully: `rustc --crate-name theseus_core --test` (signal: 15, SIGTERM: \
termination signal)\nwarning: build failed, waiting for other jobs to finish...\nerror: command \
`cargo test --no-run --workspace` exited with code 101";

/// What cargo prints when the code does not compile.
const BROKEN: &str = "error[E0425]: cannot find value `x` in this scope\n --> src/lib.rs:1:1\n\
error: could not compile `theseus-core` (lib test) due to 1 previous error\nerror: command \
`cargo test --no-run --workspace` exited with code 101";

/// The run of a stand-in `cargo` that prints `stderr` and exits 101, through the real `Cargo`.
fn ran_with(stderr: &str) -> (Ran, String) {
    let mut f = fixture();
    let bin = f.place.state.join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("said.txt"), stderr).unwrap();
    let cargo = bin.join("cargo");
    std::fs::write(
        &cargo,
        format!(
            "#!/bin/sh\ncat '{}' >&2\nexit 101\n",
            bin.join("said.txt").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    f.place
        .env
        .push(("PATH".into(), format!("{}:{path}", bin.display()).into()));
    let t = crate::rsi::tree::open(&f.place, "killed-build", 1_792_000_000_000).unwrap();
    Cargo
        .run(
            &f.place,
            &t,
            &["rust:crates/x/src/tests_x.rs::a_test".to_string()],
        )
        .unwrap()
}

#[test]
fn a_compiler_killed_by_a_signal_is_a_run_cut_short_not_a_broken_build() {
    let (ran, tail) = ran_with(KILLED);
    assert!(tail.contains("SIGTERM"), "{tail}");
    assert_eq!(ran, Ran::Other(None), "{tail}");
}

#[test]
fn a_compile_error_is_still_a_broken_build() {
    let (ran, tail) = ran_with(BROKEN);
    assert_eq!(ran, Ran::BuildFailed, "{tail}");
    // A compile error beside a killed compiler is the code's fault: the build broke.
    let (ran, tail) = ran_with(&format!("{BROKEN}\n{KILLED}"));
    assert_eq!(ran, Ran::BuildFailed, "{tail}");
}

//! A stand-in `theseus` for the jobs of a test core (2026-12-02: a suite run outside the gate reached the owner's own
//! daemon).
//!
//! A job's `PATH` and `HOME` are the test process's (`[tools] proc_env`). A test that shells the CLI by name, as the
//! settings rig's do (`theseus profile use glm`, `theseus ask hello`, `theseus ontology topic add Reefs`), runs the
//! installed `theseus` on the developer's own `~/.theseus/theseus.sock` unless the run is inside `scripts/gate.sh`'s
//! scratch `HOME`. That is what happened on 2026-12-02: an ad-hoc `cargo nextest run` switched the live daemon's
//! profile and ran a turn on it, and an earlier run had left a string of `profile.changed` rows.
//!
//! `Parts::for_tests` puts a directory holding this stand-in first on every test core's job `PATH` (`[tools]
//! path_prepend`, the operator's own way to put a directory first), so a bare `theseus` in a test's `proc_run` is
//! the stand-in however the suite is run. It records what it was asked, one line per run, prints the line back, and
//! exits 0. [`runs`] reads the record: a test that says a command ran asserts it, and that is also the proof that
//! the stand-in and not the installed CLI ran it.
//!
//! What it does not cover: a command that names the program by a path (`./theseus`, as `tests_native_hint` does
//! with a script of its own), and the programs a terminal or a language server starts, whose environments are built
//! apart (`Terms::env`, `lsp`) and do not read `path_prepend`. No test runs `theseus` in either; one that did would
//! need the same directory on its own environment's `PATH`.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use crate::{Config, Core};

/// The record, beside the stand-in: one line per run.
const RECORD: &str = "runs";

/// Makes the stand-in in a directory of its own and puts that directory first on `cfg`'s job `PATH`.
pub(crate) fn first_on_path(cfg: &mut Config) {
    let dir = crate::scratch::dir("stub-cli");
    std::fs::create_dir_all(&dir).unwrap();
    let record = dir.join(RECORD).to_string_lossy().into_owned();
    // The record's path sits in single quotes in the script: a test directory's name has none.
    assert!(!record.contains('\''), "{record}");
    let script = dir.join("theseus");
    std::fs::write(
        &script,
        format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{record}'\necho \"stand-in theseus: $*\"\n"),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    cfg.tools
        .path_prepend
        .insert(0, dir.to_string_lossy().into_owned());
}

/// What the stand-in of `core`'s jobs was run with, in order: one entry per run, its arguments joined by single
/// spaces (`theseus profile use glm` is `profile use glm`). Empty when nothing ran it.
pub(crate) fn runs(core: &Core) -> Vec<String> {
    let dir = core
        .cfg
        .tools
        .path_prepend
        .first()
        .expect("a test core has the stand-in `theseus` first on its jobs' PATH");
    std::fs::read_to_string(PathBuf::from(dir).join(RECORD))
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each call makes a directory of its own and puts it first, ahead of what the config had, so no two cores
    /// share a stand-in or a record; and the stand-in is an executable script that writes into its own
    /// directory's record. (That a job finds it first and runs it is for the rig tests, which assert what it was
    /// asked: this file starts no child of its own.)
    #[test]
    fn each_call_makes_a_stand_in_of_its_own_and_puts_it_first() {
        let mut cfg = Config::example();
        cfg.tools.path_prepend = vec!["/opt/example/mine".to_string()];
        first_on_path(&mut cfg);
        first_on_path(&mut cfg);
        let path = &cfg.tools.path_prepend;
        assert_eq!(path.len(), 3, "{path:?}");
        assert_ne!(path[0], path[1], "each call makes a directory of its own");
        assert_eq!(path[2], "/opt/example/mine", "what the config had follows");
        for dir in &path[..2] {
            let script = PathBuf::from(dir).join("theseus");
            let mode = std::fs::metadata(&script).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "{dir}: the stand-in is executable");
            let text = std::fs::read_to_string(&script).unwrap();
            assert!(text.starts_with("#!/bin/sh\n"), "{text}");
            assert!(text.contains(&format!(">> '{dir}/{RECORD}'")), "{text}");
        }
    }
}

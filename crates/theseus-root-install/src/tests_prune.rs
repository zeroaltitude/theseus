//! Issue 114: at the limit, the helper removes its own oldest builds to make room, and never the running build, its
//! rollback or the one being installed; it removes only directories it could have made, follows no link, and refuses
//! (naming no way around itself) when nothing is safe to remove.

use std::os::unix::fs::symlink;
use std::path::PathBuf;

use crate::tests::{mode, Rig, COMMIT};
use crate::{MAX_BUILDS, PROGRAMS};

/// The name of the `i`th old build: eight hex digits that sort as they were made.
fn name(i: usize) -> String {
    format!("{:08x}", 0xb000_0000_usize + i)
}

impl Rig {
    /// A build as the helper makes it: a 0755 directory holding the four programs and nothing else. A short pause
    /// after each, so the change times order the builds as they were made.
    fn build(&self, n: &str) -> PathBuf {
        let d = self.cfg.lib_dir.join(n);
        std::fs::create_dir(&d).unwrap();
        for p in PROGRAMS {
            std::fs::write(d.join(p), b"\x7fELF an old build").unwrap();
            mode(&d.join(p), 0o755);
        }
        mode(&d, 0o755);
        std::thread::sleep(std::time::Duration::from_millis(15));
        d
    }

    /// `count` old builds, oldest first.
    fn builds(&self, count: usize) -> Vec<String> {
        (0..count)
            .map(|i| {
                let n = name(i);
                self.build(&n);
                n
            })
            .collect()
    }

    /// A process that runs `program` of build `n`: `<proc>/<pid>/exe` links to it.
    fn runs(&self, pid: u32, n: &str) {
        let d = self.cfg.proc_dir.join(pid.to_string());
        std::fs::create_dir(&d).unwrap();
        symlink(self.cfg.lib_dir.join(n).join("theseusd"), d.join("exe")).unwrap();
    }

    fn has(&self, n: &str) -> bool {
        self.lib_entries().iter().any(|e| e == n)
    }
}

#[test]
fn at_the_limit_the_oldest_build_goes_and_the_new_one_goes_in() {
    let rig = Rig::new();
    let old = rig.builds(MAX_BUILDS);
    rig.runs(4242, &old[MAX_BUILDS - 1]);
    let (code, lines) = rig.run(COMMIT);
    assert_eq!(code, 0, "{lines:?}");
    assert!(rig.has("01234567"), "the new build is in");
    assert!(!rig.has(&old[0]), "the oldest is removed");
    assert!(rig.has(&old[1]), "only as many as make room");
    assert_eq!(
        rig.lib_entries().len(),
        MAX_BUILDS,
        "at the limit, never past it"
    );
    assert!(
        lines[0].contains("removing the oldest builds to make room") && lines[0].contains(&old[0]),
        "the one line says what went: {lines:?}"
    );
}

#[test]
fn the_running_build_and_its_rollback_are_kept_even_when_oldest() {
    let rig = Rig::new();
    let old = rig.builds(MAX_BUILDS);
    // The service runs the second oldest, so the oldest is its rollback: the third oldest is the first to go.
    rig.runs(100, &old[1]);
    rig.install();
    assert!(rig.has(&old[1]), "the running build is kept");
    assert!(rig.has(&old[0]), "its rollback is kept");
    assert!(!rig.has(&old[2]), "the oldest of the rest goes");
    assert!(rig.has("01234567"));
}

#[test]
fn every_running_build_is_kept_a_job_wrappers_too() {
    let rig = Rig::new();
    let old = rig.builds(MAX_BUILDS);
    rig.runs(100, &old[MAX_BUILDS - 1]);
    rig.runs(200, &old[0]);
    rig.install();
    assert!(
        rig.has(&old[0]),
        "a program still running from the oldest build keeps it"
    );
    assert!(!rig.has(&old[1]), "the next oldest goes instead");
}

#[test]
fn another_running_build_never_moves_the_services_rollback_out_of_the_kept() {
    // The service runs the second oldest, whose rollback is the oldest; a program started from the newest build
    // (the first review's case) adds the newest and its rollback to what is kept, and takes nothing away.
    let rig = Rig::new();
    let old = rig.builds(MAX_BUILDS);
    rig.runs(100, &old[1]);
    rig.runs(200, &old[MAX_BUILDS - 1]);
    rig.install();
    assert!(
        rig.has(&old[1]) && rig.has(&old[0]),
        "the service's build and its rollback"
    );
    assert!(rig.has(&old[MAX_BUILDS - 1]) && rig.has(&old[MAX_BUILDS - 2]));
    assert!(!rig.has(&old[2]), "the oldest of the rest goes");
}

#[test]
fn with_no_build_running_the_two_newest_stand_in_for_the_service_and_its_rollback() {
    let rig = Rig::new();
    let old = rig.builds(MAX_BUILDS);
    rig.install();
    assert!(rig.has(&old[MAX_BUILDS - 1]) && rig.has(&old[MAX_BUILDS - 2]));
    assert!(!rig.has(&old[0]));
}

#[test]
fn a_deleted_program_still_names_its_build() {
    let rig = Rig::new();
    let old = rig.builds(MAX_BUILDS);
    // A running program whose file was replaced: the kernel's link ends in " (deleted)".
    let d = rig.cfg.proc_dir.join("77");
    std::fs::create_dir(&d).unwrap();
    let gone = format!(
        "{}/theseusd (deleted)",
        rig.cfg.lib_dir.join(&old[0]).display()
    );
    symlink(gone, d.join("exe")).unwrap();
    rig.install();
    assert!(
        rig.has(&old[0]),
        "the build a running program came from is kept"
    );
}

#[test]
fn only_a_directory_the_helper_could_have_made_is_removed() {
    let rig = Rig::new();
    let mut old = rig.builds(MAX_BUILDS - 5);
    // Five that look like builds and are not the helper's: an extra file, a missing program, another mode, a program
    // that is a link, and a link to a real build.
    let extra = rig.build(&name(100));
    std::fs::write(extra.join("notes"), "kept").unwrap();
    let missing = rig.build(&name(101));
    std::fs::remove_file(missing.join("theseus-tui")).unwrap();
    let wide = rig.build(&name(102));
    mode(&wide, 0o775);
    let linked = rig.build(&name(103));
    std::fs::remove_file(linked.join("theseus")).unwrap();
    symlink("/bin/true", linked.join("theseus")).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let real = elsewhere.path().join("real");
    std::fs::create_dir(&real).unwrap();
    for p in PROGRAMS {
        std::fs::write(real.join(p), "outside").unwrap();
    }
    symlink(&real, rig.cfg.lib_dir.join(name(104))).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(15));
    old.push(name(105));
    rig.build(&name(105));
    // Twenty-one entries: the oldest of the helper's own goes, the five strangers stay as they were.
    rig.install();
    for n in [100, 101, 102, 103, 104] {
        assert!(rig.has(&name(n)), "{} is left alone", name(n));
    }
    assert!(real.join("theseusd").exists(), "a link is never followed");
    assert!(extra.join("notes").exists());
    assert!(!rig.has(&old[0]), "the helper's own oldest goes");
}

#[test]
fn with_nothing_safe_to_remove_it_refuses_and_offers_no_way_around_itself() {
    let rig = Rig::new();
    // Twenty directories, none the helper's (each holds a note beside the programs).
    for i in 0..MAX_BUILDS {
        let d = rig.build(&name(i));
        std::fs::write(d.join("notes"), "kept").unwrap();
    }
    let said = rig.refused(COMMIT);
    assert!(
        said.contains("none of the rest is safe to remove"),
        "{said}"
    );
    assert!(
        !said.contains("by hand") && !said.contains("sudo"),
        "no way around the helper is offered: {said}"
    );
    assert_eq!(
        rig.lib_entries().len(),
        MAX_BUILDS,
        "nothing removed, nothing added"
    );
}

#[test]
fn a_process_list_that_cannot_be_read_is_a_refusal_at_the_limit_only() {
    let rig = Rig::new();
    std::fs::remove_dir(&rig.cfg.proc_dir).unwrap();
    // Under the limit the list is never read.
    rig.install();
    let rig = Rig::new();
    std::fs::remove_dir(&rig.cfg.proc_dir).unwrap();
    let old = rig.builds(MAX_BUILDS);
    let said = rig.refused(COMMIT);
    assert!(said.contains("reading"), "{said}");
    assert!(
        rig.has(&old[0]),
        "nothing removed when the running build is unknown"
    );
}

#[test]
fn a_bad_copy_removes_nothing() {
    let rig = Rig::new();
    let old = rig.builds(MAX_BUILDS);
    // The stamp names another commit: the copy is refused before any room is made.
    let other = "fedcba9876543210fedcba9876543210fedcba98";
    let said = rig.refused(other);
    assert!(said.contains("is not"), "{said}");
    assert!(rig.has(&old[0]), "the oldest is still there");
}

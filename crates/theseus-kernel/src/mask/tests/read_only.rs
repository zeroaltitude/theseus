//! Paths shown read-only (issue 96), on real children started as a wrapper starts an L0 command: a
//! stand-in for the self loop's git directory and main's gate, which a self build now reads on the
//! machine and the daemon trusts after it. And a veil inside a veiled directory, which is how a self
//! build is shown its own tree and nothing else of the loop's directory.

use super::*;
use crate::mask::Overlay;

const CONFIG: &str = "GIT-CONFIG-CANARY-41";
const GATE: &str = "GATE-SCRIPT-CANARY-42";

/// A directory and a file shown read-only can be read and listed, and nothing in them can be
/// written, made, renamed or removed, by the child or by a namespace it makes; a directory beside
/// them stays writable. The control: the same script without the mask changes both.
#[test]
fn a_read_only_directory_and_file_are_read_and_never_written() {
    let f = floor();
    let git = f.base.join("git");
    std::fs::create_dir_all(git.join("refs/heads")).unwrap();
    std::fs::write(git.join("config"), CONFIG).unwrap();
    let gate = f.base.join("gate.sh");
    std::fs::write(&gate, GATE).unwrap();
    let work = f.base.join("work");
    std::fs::create_dir(&work).unwrap();
    let spec = MaskSpec {
        read_only: vec![git.clone(), gate.clone()],
        ..MaskSpec::default()
    };
    let m = Mask::new(&spec).unwrap();
    assert!(
        m.read_only_at.contains(&git) && m.read_only_at.contains(&gate),
        "{:?}",
        m.read_only_at
    );
    let script = format!(
        "g={g}; s={s}; w={w}; cat $g/config; cat $s; ls $g; \
         echo planted >> $g/config 2>/dev/null && echo WROTE-CONFIG; \
         echo x > $g/refs/heads/main 2>/dev/null && echo MADE-REF; \
         mkdir $g/refs/replace 2>/dev/null && echo MADE-DIR; \
         mv $g/config $g/config.old 2>/dev/null && echo RENAMED; \
         rm -f $g/config 2>/dev/null; test -e $g/config || echo REMOVED; \
         echo planted > $s 2>/dev/null && echo WROTE-GATE; \
         echo ok > $w/out && echo WROTE-WORK; \
         if command -v unshare >/dev/null; then unshare -Urm sh -c \
           'umount -l {g} 2>/dev/null; umount -l {s} 2>/dev/null; \
            echo planted >> {g}/config 2>/dev/null && echo NESTED-WROTE; \
            echo planted > {s} 2>/dev/null && echo NESTED-GATE; true'; fi; \
         echo the-end",
        g = git.display(),
        s = gate.display(),
        w = work.display(),
    );
    let (out, _) = run(Some(&m), &script, &f.base);
    assert!(
        out.contains(CONFIG) && out.contains(GATE) && out.contains("refs"),
        "{out}"
    );
    assert!(
        out.contains("WROTE-WORK") && out.contains("the-end"),
        "{out}"
    );
    for bad in [
        "WROTE-CONFIG",
        "MADE-REF",
        "MADE-DIR",
        "RENAMED",
        "REMOVED",
        "WROTE-GATE",
        "NESTED-WROTE",
        "NESTED-GATE",
    ] {
        assert!(!out.contains(bad), "{bad}: {out}");
    }
    assert_eq!(std::fs::read_to_string(git.join("config")).unwrap(), CONFIG);
    assert_eq!(std::fs::read_to_string(&gate).unwrap(), GATE);
    assert!(!git.join("refs/replace").exists());

    // The control: unmasked, the same script writes both.
    let (out, _) = run(None, &script, &f.base);
    assert!(
        out.contains("WROTE-CONFIG") && out.contains("WROTE-GATE"),
        "{out}"
    );
}

/// A veil inside a veiled directory: the outer shows one entry, the inner, inside it, shows one
/// of its own, so the child sees one path down two levels and nothing beside it, and what it is
/// shown stays as writable as it was. A file shown read-only inside a veil is read and never
/// written.
#[test]
fn a_veil_inside_a_veil_shows_one_path_and_nothing_beside_it() {
    let f = floor();
    let root = f.base.join("self");
    for d in ["trees/mine", "trees/other", "gates", "reports"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("trees/mine/lib.rs"), "MINE").unwrap();
    std::fs::write(root.join("trees/other/lib.rs"), "OTHER-TREE").unwrap();
    std::fs::write(root.join("gates/gate-1.sh"), GATE).unwrap();
    std::fs::write(root.join("gates/a.log"), "LOG-OF-ANOTHER").unwrap();
    std::fs::write(root.join("reports/r.md"), "A-REPORT").unwrap();
    let spec = MaskSpec {
        veil: vec![
            Veil {
                dir: root.clone(),
                show: vec!["trees".into(), "gates".into()],
            },
            Veil {
                dir: root.join("trees"),
                show: vec!["mine".into()],
            },
            Veil {
                dir: root.join("gates"),
                show: vec!["gate-1.sh".into()],
            },
        ],
        read_only: vec![root.join("gates/gate-1.sh")],
        ..MaskSpec::default()
    };
    let m = Mask::new(&spec).unwrap();
    let script = format!(
        "r={r}; cat $r/trees/mine/lib.rs; echo; ls $r; ls $r/trees; ls $r/gates; \
         cat $r/trees/other/lib.rs 2>/dev/null; cat $r/gates/a.log 2>/dev/null; \
         cat $r/reports/r.md 2>/dev/null; cat $r/gates/gate-1.sh; echo; \
         echo edit > $r/trees/mine/new.rs && echo WROTE-MINE; \
         echo planted > $r/gates/gate-1.sh 2>/dev/null && echo WROTE-GATE; \
         echo the-end",
        r = root.display(),
    );
    let (out, _) = run(Some(&m), &script, &f.base);
    assert!(
        out.contains("MINE") && out.contains(GATE) && out.contains("WROTE-MINE"),
        "{out}"
    );
    assert!(out.contains("the-end"), "{out}");
    for hidden in [
        "OTHER-TREE",
        "LOG-OF-ANOTHER",
        "A-REPORT",
        "reports",
        "other",
        "a.log",
    ] {
        assert!(!out.contains(hidden), "{hidden}: {out}");
    }
    assert!(!out.contains("WROTE-GATE"), "{out}");
    assert_eq!(
        std::fs::read_to_string(root.join("trees/mine/new.rs")).unwrap(),
        "edit\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("gates/gate-1.sh")).unwrap(),
        GATE
    );
}

/// Review r1's B2: a directory overlaid takes the child's writes (a file changed, one made, one removed), the child
/// reads them back, and the real directory is as it was after the child; a namespace the child makes cannot lift the
/// overlay to write the real one. What L1's overlays of the cargo and npm caches gave a self build.
#[test]
fn an_overlaid_directory_takes_the_childs_writes_and_keeps_none() {
    let f = floor();
    let cache = f.base.join("cargo");
    std::fs::create_dir_all(cache.join("bin")).unwrap();
    std::fs::write(cache.join("bin/cargo-nextest"), "REAL-TOOL").unwrap();
    std::fs::write(cache.join("config.toml"), "REAL-CONFIG").unwrap();
    let scratch = f.base.join("scratch");
    std::fs::create_dir(&scratch).unwrap();
    let spec = MaskSpec {
        overlay: vec![Overlay {
            dir: cache.clone(),
            scratch: scratch.clone(),
        }],
        ..MaskSpec::default()
    };
    let m = Mask::new(&spec).unwrap();
    assert!(m.overlaid.contains(&cache), "{:?}", m.overlaid);
    let script = format!(
        "c={c}; echo PLANTED > $c/bin/cargo-nextest && echo WROTE; echo new > $c/made && echo MADE; \
         rm $c/config.toml && echo REMOVED; cat $c/bin/cargo-nextest; \
         if command -v unshare >/dev/null; then unshare -Urm sh -c 'umount -l {c} 2>/dev/null; \
           echo NESTED > {c}/bin/cargo-nextest 2>/dev/null; true'; fi; echo the-end",
        c = cache.display()
    );
    let (out, _) = run(Some(&m), &script, &f.base);
    for want in ["WROTE", "MADE", "REMOVED", "PLANTED", "the-end"] {
        assert!(out.contains(want), "{want}: {out}");
    }
    assert_eq!(
        std::fs::read_to_string(cache.join("bin/cargo-nextest")).unwrap(),
        "REAL-TOOL"
    );
    assert_eq!(
        std::fs::read_to_string(cache.join("config.toml")).unwrap(),
        "REAL-CONFIG"
    );
    assert!(!cache.join("made").exists());
    // The overlay leaves its work directory mode 000 (the kernel's `work/work`): opened up, so the
    // test's temporary directory, and the gate's around it, can be removed.
    use std::os::unix::fs::PermissionsExt;
    for d in ["work/work", "work"] {
        let _ = std::fs::set_permissions(scratch.join(d), std::fs::Permissions::from_mode(0o700));
    }
}

//! A veil (issue 77, line 1), on real children started as a wrapper starts an L0 command: a
//! directory shown but for some of its entries. A stand-in for another agent's home: its gateway
//! config and its agent's credentials beside a workspace a job works in, a log, links and a socket.

use super::*;

const CONFIG: &str = "GATEWAY-CONFIG-CANARY-31";
const AGENT: &str = "AGENT-AUTH-CANARY-32";
const RENAMED: &str = "RENAMED-IN-CANARY-33";

/// The stand-in home, and the spec that veils it: shown are the workspace, the logs, the agents'
/// tree (whose one agent's credentials directory is hidden), a link into the workspace, a link to
/// the config and the socket (named, and never shown, being a socket); not the config.
struct Home {
    _d: tempfile::TempDir,
    _listener: UnixListener,
    oc: PathBuf,
    spec: MaskSpec,
}

fn home() -> Home {
    let d = tempfile::tempdir().unwrap();
    let oc = d.path().canonicalize().unwrap().join("oc");
    for dir in ["workspace/deep", "logs", "agents/main/agent"] {
        std::fs::create_dir_all(oc.join(dir)).unwrap();
    }
    std::fs::write(oc.join("openclaw.json"), CONFIG).unwrap();
    std::fs::write(oc.join("workspace/notes.md"), "WORKSPACE-OPEN").unwrap();
    std::fs::write(oc.join("logs/day.log"), "LOG-OPEN").unwrap();
    std::fs::write(oc.join("agents/main/agent/auth.json"), AGENT).unwrap();
    std::os::unix::fs::symlink("workspace/notes.md", oc.join("to-notes")).unwrap();
    std::os::unix::fs::symlink("openclaw.json", oc.join("to-config")).unwrap();
    let listener = UnixListener::bind(oc.join("ctl.sock")).unwrap();
    let show = [
        "workspace",
        "logs",
        "agents",
        "to-notes",
        "to-config",
        "ctl.sock",
        "../x",
        "a/b",
    ];
    let spec = MaskSpec {
        hide: vec![oc.join("agents/main/agent")],
        veil: vec![Veil {
            dir: oc.clone(),
            show: show.iter().map(PathBuf::from).collect(),
        }],
        ..MaskSpec::default()
    };
    Home {
        _d: d,
        _listener: listener,
        oc,
        spec,
    }
}

/// A job whose working directory is inside the veiled directory starts there; what the veil shows
/// reads and takes writes as at L0, links included, and a directory a hide names below it is
/// covered on what the veil shows; what it does not show is not there: the config, a socket it
/// names, and an entry made after the child starts; and the veil itself takes no new entry. The
/// same script without the mask sees the config and the agent's credentials, so the test is not
/// empty.
#[test]
fn a_veil_shows_its_entries_and_nothing_else() {
    let h = home();
    let m = Mask::new(&h.spec).unwrap();
    assert!(m.covered.contains(&h.oc), "{:?}", m.covered);
    let script = "pwd; cat ../notes.md; echo; cat ../../openclaw.json 2>/dev/null; \
                  cat ../../to-config 2>/dev/null; cat ../../to-notes; echo; cat ../../logs/day.log; echo; \
                  echo '[ls]'; ls -A ../..; echo '[/ls]'; \
                  if test -S ../../ctl.sock; then echo sock; else echo no-sock; fi; \
                  cat ../../agents/main/agent/auth.json 2>/dev/null; \
                  echo listed-$(ls -A ../../agents/main/agent | wc -l)-agent; \
                  echo made > made.txt && cat made.txt; \
                  touch ../../top.txt 2>/dev/null && echo made-top; \
                  echo x >> ../../to-config 2>/dev/null && echo wrote-config; echo the-$((2+3))-end";
    let cwd = h.oc.join("workspace/deep");
    let (out, code) = run(Some(&m), script, &cwd);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with(&format!("{}\n", cwd.display())), "{out}");
    for open in ["WORKSPACE-OPEN", "LOG-OPEN", "made", "the-5-end"] {
        assert!(out.contains(open), "{open}: {out}");
    }
    assert!(!out.contains(CONFIG) && !out.contains(AGENT), "{out}");
    let listed = out
        .split("[ls]\n")
        .nth(1)
        .unwrap()
        .split("[/ls]")
        .next()
        .unwrap();
    let mut names: Vec<&str> = listed.lines().collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["agents", "logs", "to-config", "to-notes", "workspace"],
        "{out}"
    );
    assert!(
        out.contains("no-sock\n") && out.contains("listed-0-agent"),
        "{out}"
    );
    assert!(
        !out.contains("made-top") && !out.contains("wrote-config"),
        "{out}"
    );
    assert_eq!(
        std::fs::read_to_string(cwd.join("made.txt")).unwrap(),
        "made\n"
    );
    assert_eq!(
        std::fs::read_to_string(h.oc.join("openclaw.json")).unwrap(),
        CONFIG
    );
    assert!(!h.oc.join("top.txt").exists());
    let (plain, _) = run(None, script, &cwd);
    assert!(plain.contains(CONFIG) && plain.contains(AGENT), "{plain}");
}

/// The owner's program replaces a hidden file by a rename while a masked child runs (OpenClaw
/// writes its config so): a file's own cover is a mount on the path, which the rename from outside
/// detaches, and the child reads the new file there; the veil's cover is the directory's, which the
/// rename does not touch, so the new config is not there either. Each child waits for the rename,
/// told by a file made in a directory it shows.
#[test]
fn a_rename_from_outside_lifts_a_files_cover_and_not_a_veil() {
    let h = home();
    let token = h.oc.join("workspace/token.json");
    std::fs::write(&token, "TOKEN-BEFORE").unwrap();
    // A file's cover needs a directory to make its empty file in: the deep one, which no child reads.
    let file_cover = MaskSpec {
        hide: vec![h.oc.join("workspace/deep"), token.clone()],
        ..MaskSpec::default()
    };
    let read = |m: &Mask, path: &Path| -> String {
        let go = h.oc.join("workspace/go");
        let _ = std::fs::remove_file(&go);
        let script = format!(
            "while ! test -e {go}; do sleep 0.02; done; cat {p} 2>/dev/null; echo; echo read",
            go = go.display(),
            p = path.display()
        );
        let argv: Vec<String> = vec!["/bin/sh".into(), "-c".into(), script];
        let e = crate::spawn::Exec::new(&argv, Some(&h.oc.join("workspace"))).unwrap();
        let (mut r, w) = std::io::pipe().unwrap();
        let null = File::open("/dev/null").unwrap();
        let stdio = [null.as_raw_fd(), w.as_raw_fd(), w.as_raw_fd()];
        let pid = crate::spawn::spawn(&e, stdio, None, None, Some(m)).unwrap();
        // `spawn` returns once the child has exec'd, under its mask; it waits for `go`.
        drop(w);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, RENAMED).unwrap();
        std::fs::rename(&tmp, path).unwrap();
        std::fs::write(&go, "").unwrap();
        let mut out = String::new();
        r.read_to_string(&mut out).unwrap();
        let mut status = 0;
        // SAFETY: this test's own child.
        unsafe { libc::waitpid(pid as libc::pid_t, &mut status, 0) };
        out
    };
    let lifted = read(&Mask::new(&file_cover).unwrap(), &token);
    assert!(
        lifted.contains(RENAMED),
        "a file's cover goes with its path: {lifted}"
    );
    let veiled = read(&Mask::new(&h.spec).unwrap(), &h.oc.join("openclaw.json"));
    assert!(veiled.contains("read"), "{veiled}");
    assert!(
        !veiled.contains(RENAMED) && !veiled.contains(CONFIG),
        "{veiled}"
    );
}

/// The veiled directory seen through another mount of its filesystem (a bind of it elsewhere, as
/// WSL's second root shows the home again) is covered whole there: neither the config nor the
/// workspace is read through it. The bind is made in a user and mount namespace of a forked process
/// of the test's own, which then starts the masked child; without the mask the bind shows both.
#[test]
fn a_veiled_directory_seen_elsewhere_is_covered_whole_there() {
    let h = home();
    let alias = h.oc.parent().unwrap().join("alias");
    std::fs::create_dir(&alias).unwrap();
    let said = h.oc.parent().unwrap().join("said.txt");
    // SAFETY: the child runs `elsewhere` alone, single-threaded, and exits.
    let pid = unsafe { libc::fork() };
    assert!(pid >= 0, "fork");
    if pid == 0 {
        let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            elsewhere(&h, &alias, &said)
        }))
        .unwrap_or(99);
        // SAFETY: the forked child ends here.
        unsafe { libc::_exit(code) };
    }
    let mut status = 0;
    // SAFETY: this test's own child.
    let waited = unsafe { libc::waitpid(pid, &mut status, 0) };
    let what = std::fs::read_to_string(&said).unwrap_or_default();
    assert_eq!(waited, pid, "{what}");
    assert!(libc::WIFEXITED(status), "status {status}: {what}");
    assert_eq!(libc::WEXITSTATUS(status), 0, "{what}");
}

/// In a forked process: the veiled directory bound at `alias` in a namespace of its own, then the
/// masked child and an unmasked one reading through the alias. 0 when the alias was covered whole
/// and the unmasked child saw through it; what each saw is written to `said`.
fn elsewhere(h: &Home, alias: &Path, said: &Path) -> i32 {
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap();
    let none = std::ptr::null::<libc::c_char>();
    // SAFETY: a single-threaded forked process, which exits after its test.
    unsafe {
        let (uid, gid) = (libc::geteuid(), libc::getegid());
        if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS) != 0 {
            return 2;
        }
        let maps = [
            (c"/proc/self/setgroups", "deny".to_string()),
            (c"/proc/self/uid_map", format!("{uid} {uid} 1")),
            (c"/proc/self/gid_map", format!("{gid} {gid} 1")),
        ];
        for (file, text) in maps {
            if write_file(file, text.as_bytes()).is_err() {
                return 3;
            }
        }
        let rec_private = libc::MS_REC | libc::MS_PRIVATE;
        if libc::mount(none, c"/".as_ptr(), none, rec_private, none.cast()) != 0 {
            return 4;
        }
        let (from, to) = (c(&h.oc), c(alias));
        if libc::mount(from.as_ptr(), to.as_ptr(), none, libc::MS_BIND, none.cast()) != 0 {
            return 5;
        }
    }
    let Ok(m) = Mask::new(&h.spec) else {
        return 9;
    };
    let script = format!(
        "cat {a}/openclaw.json {a}/workspace/notes.md 2>/dev/null; echo; echo listed-$(ls -A {a} | wc -l)",
        a = alias.display()
    );
    let (masked, _) = run(Some(&m), &script, Path::new("/"));
    let (plain, _) = run(None, &script, Path::new("/"));
    let _ = std::fs::write(
        said,
        format!(
            "covered: {:?}\nmasked:\n{masked}\nplain:\n{plain}",
            m.covered
        ),
    );
    let covered = m.covered.iter().any(|p| p == alias);
    let hidden = !masked.contains(CONFIG)
        && !masked.contains("WORKSPACE-OPEN")
        && masked.contains("listed-0");
    let seen = plain.contains(CONFIG) && plain.contains("WORKSPACE-OPEN");
    match (covered, hidden, seen) {
        (true, true, true) => 0,
        (false, ..) => 10,
        (_, false, _) => 11,
        _ => 12,
    }
}

/// A veil shows only what it names that is one entry of the directory, there now, and a directory,
/// a file or a link; the step codes read back.
#[test]
fn a_veil_shows_only_one_entry_names_of_the_kinds_it_binds() {
    let h = home();
    let v = veiled_dir(&h.oc, &h.spec.veil[0].show).unwrap();
    let mut names: Vec<String> = v
        .shown
        .iter()
        .map(|s| s.name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["agents", "logs", "to-config", "to-notes", "workspace"]
    );
    let mut buf = [0u8; 32];
    // SAFETY: `fd_path` writes a NUL-ended string into `buf`.
    let p = unsafe { CStr::from_ptr(fd_path(&mut buf, 1234)) };
    assert_eq!(p, c"/proc/self/fd/1234");
    for s in [Step::Veil, Step::Shown, Step::Own] {
        assert_eq!(Step::from_code(s as i32), Some(s));
    }
}

/// What a veil adds to a spawn: a home of 50 entries (half directories, half files) veiled with 48
/// shown, beside the same spawn plain and under the floor's mask alone.
#[test]
#[ignore = "a measurement, not a check: run it alone"]
fn the_veil_costs_a_spawn_this_much() {
    let d = tempfile::tempdir().unwrap();
    let oc = d.path().canonicalize().unwrap().join("oc");
    std::fs::create_dir(&oc).unwrap();
    for i in 0..25 {
        std::fs::create_dir(oc.join(format!("dir-{i}"))).unwrap();
        std::fs::write(oc.join(format!("file-{i}")), "x").unwrap();
    }
    let mut show: Vec<PathBuf> = (0..24)
        .flat_map(|i| [format!("dir-{i}"), format!("file-{i}")])
        .map(PathBuf::from)
        .collect();
    show.truncate(48);
    let f = floor();
    let veiled = MaskSpec {
        hide: vec![f.dir.clone(), f.file.clone(), f.sock.clone()],
        veil: vec![Veil {
            dir: oc.clone(),
            show,
        }],
        ..MaskSpec::default()
    };
    let n = 200;
    let time = |mask: Option<&Mask>| {
        let mut v: Vec<f64> = (0..n)
            .map(|_| {
                let t = std::time::Instant::now();
                let (_, code) = run(mask, "exec true", &oc.join("dir-1"));
                assert_eq!(code, 0);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        v.sort_by(f64::total_cmp);
        (v[n / 2], v[n * 95 / 100])
    };
    let plain = time(None);
    let floor_only = time(Some(&f.mask()));
    let with_veil = time(Some(&Mask::new(&veiled).unwrap()));
    eprintln!(
        "veil cost over {n} spawns of `sh -c 'exec true'` (ms, p50 / p95): plain {:.2} / {:.2}; floor's \
         mask {:.2} / {:.2}; with a veil of 48 shown entries {:.2} / {:.2}",
        plain.0, plain.1, floor_only.0, floor_only.1, with_veil.0, with_veil.1
    );
}

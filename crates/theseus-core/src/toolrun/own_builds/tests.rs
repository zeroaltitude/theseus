//! A build root and a machine's `/proc`, both made here: what is recognised, and each thing that is not, with its
//! reason. `toolrun/tests_undo/own_builds.rs` has the same through a whole core.

use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

use super::*;

pub(crate) struct Machine {
    _dir: tempfile::TempDir,
    pub base: PathBuf,
    pub root: PathBuf,
    host: Host,
}

fn write(p: PathBuf, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A cargo build folder as cargo leaves one.
pub(crate) fn build(dir: &Path) {
    let tag = "Signature: 8a477f597d28d172789f06886806bc55\n# made by cargo\n";
    write(dir.join("CACHEDIR.TAG"), tag);
    write(dir.join(".rustc_info.json"), "{\"rustc_fingerprint\":1}");
    let d = dir.join("debug");
    write(d.join(".cargo-lock"), "");
    write(d.join(".fingerprint/heron-0123456789abcdef/dep-lib"), "x");
    write(d.join("build/heron-0123456789abcdef/output"), "x");
    write(d.join("deps/heron-0123456789abcdef"), "program");
    write(d.join("deps/libheron-0123456789abcdef.rlib"), "library");
    std::fs::hard_link(d.join("deps/heron-0123456789abcdef"), d.join("heron")).unwrap();
    write(
        d.join("heron.d"),
        &format!("{}: src/main.rs\n", d.join("heron").display()),
    );
    std::fs::create_dir_all(d.join("incremental/heron-1abc")).unwrap();
    std::fs::create_dir_all(dir.join("tmp")).unwrap();
}

/// One process, as `/proc` shows it to the daemon.
struct P {
    pid: u32,
    comm: &'static str,
    cgroup: &'static str,
    cmdline: String,
    environ: String,
    cwd: PathBuf,
    fds: Vec<PathBuf>,
    maps: String,
    /// Whether the daemon may look into it.
    open: bool,
}

impl Machine {
    /// A machine with `init`, one program of the user's that has nothing to do with it, and one build folder.
    pub fn new() -> Self {
        let dir = crate::scratch::tempdir();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("targets");
        build(&root.join("heron"));
        let host = Host {
            proc: base.join("proc"),
            // SAFETY: geteuid has no preconditions and cannot fail.
            me: unsafe { libc::geteuid() },
        };
        let m = Self {
            _dir: dir,
            base,
            root,
            host,
        };
        write(m.host.proc.join("self/mountinfo"), &m.mounts());
        m.runs(P {
            comm: "systemd",
            cgroup: "/init.scope",
            open: false,
            ..Machine::p(1)
        });
        m.runs(Machine::p(2));
        m
    }

    pub fn known(&self) {
        HOSTS
            .lock()
            .unwrap()
            .push((self.root.clone(), self.host.clone()));
    }

    fn mounts(&self) -> String {
        let dev = self.root.metadata().unwrap().dev();
        let (a, b) = (libc::major(dev), libc::minor(dev));
        format!("1 0 {a}:{b} / / rw - ext4 /dev/root rw\n")
    }

    fn p(pid: u32) -> P {
        P {
            pid,
            comm: "kestrel",
            cgroup: "/user.slice/user-1.slice/session-1.scope",
            cmdline: "kestrel\0--watch\0".into(),
            environ: "HOME=/\0".into(),
            cwd: "/".into(),
            fds: vec!["/dev/null".into()],
            maps: "00400000-00500000 r-xp 00000000 00:01 7 /bin/kestrel\n".into(),
            open: true,
        }
    }

    fn runs(&self, p: P) {
        let d = self.host.proc.join(p.pid.to_string());
        write(d.join("comm"), &format!("{}\n", p.comm));
        write(d.join("cgroup"), &format!("0::{}\n", p.cgroup));
        write(d.join("cmdline"), &p.cmdline);
        write(d.join("mountinfo"), &self.mounts());
        if !p.open {
            return;
        }
        write(d.join("environ"), &p.environ);
        write(d.join("maps"), &p.maps);
        symlink(&p.cwd, d.join("cwd")).unwrap();
        symlink("/", d.join("root")).unwrap();
        symlink("/dev/null", d.join("exe")).unwrap();
        std::fs::create_dir_all(d.join("fd")).unwrap();
        for (i, f) in p.fds.iter().enumerate() {
            symlink(f, d.join("fd").join(i.to_string())).unwrap();
        }
    }

    pub fn heron(&self) -> PathBuf {
        self.root.join("heron")
    }

    /// A program whose working directory is `dir`.
    pub fn works_in(&self, dir: PathBuf) {
        self.runs(P {
            cwd: dir,
            ..Self::p(77)
        });
    }

    fn look(&self, paths: &[PathBuf]) -> Look {
        look(&self.root, paths, &self.host)
    }

    /// Why the removal of `heron` stays held.
    fn kept(&self) -> String {
        self.kept_of(&[self.heron()])
    }

    fn kept_of(&self, paths: &[PathBuf]) -> String {
        match self.look(paths) {
            Look::Kept(why) => why,
            other => panic!("{other:?}"),
        }
    }

    fn unused(&self) -> String {
        match self.look(&[self.heron()]) {
            Look::Unused(why) => why,
            other => panic!("{other:?}"),
        }
    }
}

fn has(why: &str, what: &str) {
    assert!(why.contains(what), "{what:?} is not in {why:?}");
}

/// KEY: cargo's output, directly under the root, that no program uses; and the count of who was passed over.
#[test]
fn an_unused_build_folder_is_recognised() {
    let m = Machine::new();
    has(&m.unused(), "1 it cannot look into were passed over");
    build(&m.root.join("egret"));
    let two = m.look(&[m.heron(), m.root.join("egret")]);
    assert!(matches!(two, Look::Unused(_)), "{two:?}");
}

#[test]
fn a_folder_that_is_not_cargos_output_is_not_recognised() {
    type Change = fn(&Path);
    let cases: [(&str, Change, &str); 9] = [
        (
            "no record",
            |h| std::fs::remove_file(h.join(".rustc_info.json")).unwrap(),
            "no record of a cargo build",
        ),
        (
            "a false tag",
            |h| write(h.join("CACHEDIR.TAG"), "mine"),
            "CACHEDIR.TAG is not something cargo",
        ),
        (
            "no profile",
            |h| std::fs::remove_dir_all(h.join("debug")).unwrap(),
            "no cargo profile",
        ),
        (
            "a file at the top",
            |h| write(h.join("notes.txt"), "x"),
            "notes.txt is not something cargo",
        ),
        (
            "a source tree",
            |h| write(h.join("src/main.rs"), "x"),
            "src is not something cargo",
        ),
        (
            "a used tmp",
            |h| write(h.join("tmp/notes.txt"), "x"),
            "tmp is not something cargo",
        ),
        (
            "a file in a profile",
            |h| write(h.join("debug/notes.txt"), "x"),
            "debug/notes.txt is not",
        ),
        (
            "a file in deps",
            |h| write(h.join("debug/deps/notes.txt"), "x"),
            "deps/notes.txt is not",
        ),
        (
            "a repository deep in it",
            |h| {
                write(
                    h.join("debug/build/heron-0123456789abcdef/out/.git/HEAD"),
                    "x",
                )
            },
            "is a repository",
        ),
    ];
    for (what, change, why) in cases {
        let m = Machine::new();
        change(&m.heron());
        let said = m.kept();
        assert!(said.contains(why), "{what}: {said}");
    }
    let m = Machine::new();
    std::fs::create_dir(m.root.join("empty")).unwrap();
    has(
        &m.kept_of(&[m.root.join("empty")]),
        "no record of a cargo build",
    );
}

#[test]
fn a_link_for_the_folder_or_one_out_of_the_root_is_not_recognised() {
    let m = Machine::new();
    symlink(m.heron(), m.root.join("link")).unwrap();
    has(&m.kept_of(&[m.root.join("link")]), "not a real directory");

    std::fs::create_dir(m.base.join("work")).unwrap();
    let out = m.heron().join("debug/build/heron-0123456789abcdef/work");
    symlink(m.base.join("work"), &out).unwrap();
    has(&m.kept(), "a link out of the build root");
    std::fs::remove_file(&out).unwrap();
    symlink("nowhere", &out).unwrap();
    has(&m.kept(), "a link out of the build root");
    std::fs::remove_file(&out).unwrap();
    symlink(m.heron().join("debug"), &out).unwrap();
    m.unused();

    // The root itself behind a link.
    let alias = m.base.join("alias");
    symlink(&m.root, &alias).unwrap();
    let got = look(&alias, &[alias.join("heron")], &m.host);
    assert!(
        matches!(&got, Look::Kept(w) if w.contains("reached through a link")),
        "{got:?}"
    );
}

#[test]
fn a_directory_that_cannot_be_read_is_not_recognised() {
    let m = Machine::new();
    let shut = m.heron().join("debug/incremental/heron-1abc");
    std::fs::set_permissions(&shut, PermissionsExt::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&shut).is_err() {
        has(&m.kept(), "could not be read");
    }
    std::fs::set_permissions(&shut, PermissionsExt::from_mode(0o755)).unwrap();
}

/// The root, what is deeper than one level, a path through `..`, and a folder beside something else.
#[test]
fn only_direct_children_and_nothing_beside_them_are_recognised() {
    let m = Machine::new();
    has(
        &m.kept_of(&[m.heron().join("debug")]),
        "not directly under it",
    );
    has(
        &m.kept_of(&[m.heron(), m.base.join("work/notes.txt")]),
        "not directly under it",
    );
    has(
        &m.kept_of(&[m.heron(), m.root.clone()]),
        "not directly under it",
    );
    for other in [m.base.join("proc"), m.base.join("nowhere/x")] {
        assert_eq!(m.look(&[other]), Look::Other);
    }
}

/// A named pipe is nothing cargo makes.
#[test]
fn a_special_file_in_the_tree_is_not_recognised() {
    let m = Machine::new();
    let pipe = m.heron().join("debug/incremental/heron-1abc/pipe");
    let path = std::ffi::CString::new(pipe.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    has(&m.kept(), "pipe is not something cargo");
}

/// KEY: a program that uses the folder holds it, in each way it can.
#[test]
fn a_program_that_uses_the_folder_holds_it() {
    let m = Machine::new();
    let (h, inside) = (
        m.heron(),
        m.heron().join("debug/deps/heron-0123456789abcdef"),
    );
    // The same file by a path outside the folder, as another view of the disk would show it.
    std::fs::hard_link(&inside, m.base.join("elsewhere")).unwrap();
    symlink(&h, m.base.join("target")).unwrap();
    let ino = inside.metadata().unwrap();
    let (a, b) = (libc::major(ino.dev()), libc::minor(ino.dev()));
    let by_inode = format!(
        "00400000-00500000 r-xp 00000000 {a:02x}:{b:02x} {} /elsewhere\n",
        ino.ino()
    );
    let cases = [
        (
            "works in",
            P {
                cwd: h.join("debug"),
                ..Machine::p(9)
            },
            "it works in it",
        ),
        (
            "a file open",
            P {
                fds: vec!["/dev/null".into(), inside.clone()],
                ..Machine::p(9)
            },
            "a file of it open",
        ),
        (
            "the file by another path",
            P {
                fds: vec![m.base.join("elsewhere")],
                ..Machine::p(9)
            },
            "a file of it open",
        ),
        (
            "mapped",
            P {
                maps: format!("0-1 r-xp 0 00:01 7 {}\n", inside.display()),
                ..Machine::p(9)
            },
            "mapped",
        ),
        (
            "mapped by another path",
            P {
                maps: by_inode,
                ..Machine::p(9)
            },
            "mapped",
        ),
        (
            "its variable",
            P {
                environ: format!("A=b\0CARGO_TARGET_DIR={}\0", h.display()),
                ..Machine::p(9)
            },
            "environment names it",
        ),
        (
            "its variable, through a link",
            P {
                environ: format!("CARGO_TARGET_DIR={}\0", m.base.join("target").display()),
                ..Machine::p(9)
            },
            "as its build folder",
        ),
        (
            "its variable, relative",
            P {
                environ: "CARGO_TARGET_DIR=targets/heron\0".into(),
                cwd: m.base.clone(),
                ..Machine::p(9)
            },
            "as its build folder",
        ),
        (
            "its arguments",
            P {
                cmdline: format!("cargo\0--target-dir={}\0", h.display()),
                ..Machine::p(9)
            },
            "command line names it",
        ),
    ];
    for (what, p, why) in cases {
        m.runs(p);
        let said = m.kept();
        assert!(
            said.contains(why) && said.contains("`kestrel` (process 9)"),
            "{what}: {said}"
        );
        std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    }
}

/// Its own file is in the folder; and a folder whose name only starts alike is another's.
#[test]
fn a_program_run_from_the_folder_holds_it_and_one_of_a_like_name_does_not() {
    let m = Machine::new();
    m.runs(Machine::p(9));
    let exe = m.host.proc.join("9/exe");
    std::fs::remove_file(&exe).unwrap();
    symlink(m.heron().join("debug/heron"), &exe).unwrap();
    has(&m.kept(), "it runs from it");
    std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    m.runs(P {
        environ: format!("CARGO_TARGET_DIR={}-two\0", m.heron().display()),
        ..Machine::p(9)
    });
    m.unused();
}

/// A mount of the folder, at another path, by a program that cannot be looked into or one that can.
#[test]
fn a_mount_of_the_folder_holds_it() {
    let m = Machine::new();
    m.runs(Machine::p(9));
    let whole = m.mounts();
    let bound = whole.replace(" / / rw", &format!(" {} /view rw", m.heron().display()));
    write(m.host.proc.join("9/mountinfo"), &format!("{whole}{bound}"));
    has(&m.kept(), "it has it mounted");
    std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    let on = whole.replace(
        " / / rw",
        &format!(" / {} rw", m.heron().join("tmp").display()),
    );
    write(m.host.proc.join("self/mountinfo"), &format!("{whole}{on}"));
    has(&m.kept(), "something is mounted in");
}

/// KEY: a program that cannot be looked into (a root shell, another user's) is passed over and counted, unless its
/// command line names the folder.
#[test]
fn a_program_that_cannot_be_looked_into_holds_it_only_by_its_command_line() {
    let m = Machine::new();
    let hidden = |cmdline: String| P {
        comm: "bash",
        open: false,
        cmdline,
        ..Machine::p(9)
    };
    m.runs(hidden("-bash\0".into()));
    has(&m.unused(), "2 it cannot look into were passed over");
    std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    m.runs(hidden(format!(
        "ls\0{}\0",
        m.heron().join("debug").display()
    )));
    has(
        &m.kept(),
        "`bash` (process 9) is using it (its command line names it)",
    );
}

/// A `/proc` that is not the machine's, and one that cannot be read.
#[test]
fn a_machine_whose_programs_cannot_be_listed_recognises_nothing() {
    let m = Machine::new();
    write(
        m.host.proc.join("1/cgroup"),
        "0::/system.slice/docker-1.scope\n",
    );
    has(&m.kept(), "cannot be listed from here");
    std::fs::remove_dir_all(m.host.proc.join("1")).unwrap();
    has(&m.kept(), "could not be read");
}

/// The count is in the decision and its notice where the call runs, and not in the words of one that asks.
#[test]
fn the_decision_and_its_notice_say_what_was_passed_over() {
    let look = Look::Unused("3 passed over".into());
    let open = Decision::new(Posture::Open, "open".into());
    let notify = (open.clone()).at_least(Posture::Notify, "told", "s", "proc.run", "rm");
    let d = told(notify, &look);
    assert!(d.reason.ends_with("; 3 passed over"), "{}", d.reason);
    assert!(d.notify.unwrap().rule.ends_with("; 3 passed over"));
    let asks = open.at_least(Posture::Approve, "asks", "s", "proc.run", "rm");
    assert_eq!(told(asks.clone(), &look).reason, asks.reason);
}

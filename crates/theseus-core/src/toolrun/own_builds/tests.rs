//! A build root and a machine's `/proc`, both made here: what is recognised, and each thing that is not, with its
//! reason. `toolrun/tests_undo/own_builds.rs` has the same through a whole core.

use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

use super::*;

/// A user that is not the one the tests run as, nor root.
const ANOTHER: u32 = 54_321;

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
    uid: u32,
    gid: u32,
    caps: &'static str,
    cgroup: &'static str,
    cmdline: String,
    environ: String,
    cwd: PathBuf,
    fds: Vec<PathBuf>,
    maps: String,
    /// Whether the daemon may look into it.
    open: bool,
    uid_map: &'static str,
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
            passwd: base.join("passwd"),
            // SAFETY: geteuid has no preconditions and cannot fail.
            me: unsafe { libc::geteuid() },
        };
        write(
            host.passwd.clone(),
            "root:x:0:0::/root:/bin/sh\n_chrony:x:110:110::/:/bin/false\n",
        );
        let m = Self {
            _dir: dir,
            base,
            root,
            host,
        };
        write(m.host.proc.join("self/mountinfo"), &m.mounts());
        m.runs(P {
            comm: "systemd",
            uid: 0,
            cgroup: "/init.scope",
            caps: "000001ffffffffff",
            open: false,
            ..m.p(1)
        });
        m.runs(m.p(2));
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

    fn p(&self, pid: u32) -> P {
        P {
            pid,
            comm: "kestrel",
            uid: self.host.me,
            gid: self.host.me,
            caps: "0000000000000000",
            cgroup: "/user.slice/user-1.slice/session-1.scope",
            cmdline: "kestrel\0--watch\0".into(),
            environ: "HOME=/\0".into(),
            cwd: "/".into(),
            fds: vec!["/dev/null".into()],
            maps: "00400000-00500000 r-xp 00000000 00:01 7 /bin/kestrel\n".into(),
            open: true,
            uid_map: "0 0 4294967295\n",
        }
    }

    fn runs(&self, p: P) {
        let d = self.host.proc.join(p.pid.to_string());
        let (u, g, c) = (p.uid, p.gid, p.caps);
        write(d.join("status"), &format!(
            "Name:\t{}\nState:\tS (sleeping)\nUid:\t{u}\t{u}\t{u}\t{u}\nGid:\t{g}\t{g}\t{g}\t{g}\nGroups:\t{g} \nThreads:\t1\n\
             Kthread:\t0\nCapInh:\t0000000000000000\nCapPrm:\t{c}\nCapEff:\t{c}\nCapAmb:\t0000000000000000\n", p.comm));
        write(d.join("comm"), &format!("{}\n", p.comm));
        write(d.join("cgroup"), &format!("0::{}\n", p.cgroup));
        write(d.join("cmdline"), &p.cmdline);
        write(d.join("uid_map"), p.uid_map);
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
    has(&m.unused(), "1 listed programs");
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
                ..m.p(9)
            },
            "it works in it",
        ),
        (
            "a file open",
            P {
                fds: vec!["/dev/null".into(), inside.clone()],
                ..m.p(9)
            },
            "a file of it open",
        ),
        (
            "the file by another path",
            P {
                fds: vec![m.base.join("elsewhere")],
                ..m.p(9)
            },
            "a file of it open",
        ),
        (
            "mapped",
            P {
                maps: format!("0-1 r-xp 0 00:01 7 {}\n", inside.display()),
                ..m.p(9)
            },
            "mapped",
        ),
        (
            "mapped by another path",
            P {
                maps: by_inode,
                ..m.p(9)
            },
            "mapped",
        ),
        (
            "its variable",
            P {
                environ: format!("A=b\0CARGO_TARGET_DIR={}\0", h.display()),
                ..m.p(9)
            },
            "environment names it",
        ),
        (
            "its variable, through a link",
            P {
                environ: format!("CARGO_TARGET_DIR={}\0", m.base.join("target").display()),
                ..m.p(9)
            },
            "as its build folder",
        ),
        (
            "its variable, relative",
            P {
                environ: "CARGO_TARGET_DIR=targets/heron\0".into(),
                cwd: m.base.clone(),
                ..m.p(9)
            },
            "as its build folder",
        ),
        (
            "its arguments",
            P {
                cmdline: format!("cargo\0--target-dir={}\0", h.display()),
                ..m.p(9)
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
    m.runs(m.p(9));
    let exe = m.host.proc.join("9/exe");
    std::fs::remove_file(&exe).unwrap();
    symlink(m.heron().join("debug/heron"), &exe).unwrap();
    has(&m.kept(), "it runs from it");
    std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    m.runs(P {
        environ: format!("CARGO_TARGET_DIR={}-two\0", m.heron().display()),
        ..m.p(9)
    });
    m.unused();
}

/// A mount of the folder, at another path, by a program that cannot be looked into or one that can.
#[test]
fn a_mount_of_the_folder_holds_it() {
    let m = Machine::new();
    m.runs(m.p(9));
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

/// KEY: what cannot be looked into holds the folder and is named, unless it is listed: by name, user and unit.
#[test]
fn a_program_that_cannot_be_looked_into_holds_it_unless_listed() {
    let cron = "/system.slice/cron.service";
    let m = Machine::new();
    let hidden = |p: P| P { open: false, ..p };
    for (what, p) in [
        (
            "not listed",
            P {
                comm: "osprey",
                uid: 0,
                cgroup: cron,
                ..m.p(9)
            },
        ),
        (
            "a listed name, another user",
            P {
                comm: "cron",
                cgroup: cron,
                ..m.p(9)
            },
        ),
        (
            "a listed name, in a container",
            P {
                comm: "cron",
                uid: 0,
                cgroup: "/system.slice/docker-1.scope",
                ..m.p(9)
            },
        ),
        (
            "a listed name, its own users",
            P {
                comm: "cron",
                uid: 0,
                cgroup: cron,
                uid_map: "0 1000 1\n",
                ..m.p(9)
            },
        ),
        (
            "a job of cron's",
            P {
                comm: "cargo",
                uid: 0,
                cgroup: cron,
                ..m.p(9)
            },
        ),
        (
            "the user's own, not listed",
            P {
                comm: "osprey",
                ..m.p(9)
            },
        ),
        (
            "with sudo",
            P {
                comm: "osprey",
                uid: 0,
                ..m.p(9)
            },
        ),
    ] {
        let comm = p.comm;
        m.runs(hidden(p));
        let said = m.kept();
        assert!(
            said.contains(&format!("`{comm}` (process 9) cannot be looked into")),
            "{what}: {said}"
        );
        std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    }
    m.runs(hidden(P {
        comm: "cron",
        uid: 0,
        cgroup: cron,
        ..m.p(9)
    }));
    m.runs(hidden(P {
        comm: "op",
        ..m.p(10)
    }));
    m.runs(hidden(P {
        comm: "chronyd",
        uid: 110,
        cgroup: "/system.slice/chrony.service",
        ..m.p(11)
    }));
    has(&m.unused(), "4 listed programs");
}

/// The daemon user's units: its manager's, and one of a job of Theseus's own.
fn my_units(m: &Machine) -> (&'static str, &'static str) {
    let home = format!("/user.slice/user-{0}.slice/user@{0}.service", m.host.me);
    (
        format!("{home}/init.scope").leak(),
        format!("{home}/app.slice/theseusd.service/jobs/act_1").leak(),
    )
}

/// The daemon user's own `systemd --user`, which holds a capability the daemon has not.
fn manager(m: &Machine) -> P {
    P {
        open: false,
        comm: "systemd",
        caps: "0000000800000000",
        cgroup: my_units(m).0,
        ..m.p(9)
    }
}

/// A key agent inside a job of Theseus's own, whose user namespace maps its one user to itself.
fn agent(m: &Machine) -> P {
    P {
        open: false,
        comm: "gpg-agent",
        cgroup: my_units(m).1,
        uid_map: format!("{0} {0} 1\n", m.host.me).leak(),
        ..m.p(9)
    }
}

/// The daemon user's own programs that cannot be read: its service manager, and a listed name inside a job.
#[test]
fn the_daemon_users_own_manager_and_its_jobs_agents_are_passed_over() {
    let m = Machine::new();
    for p in [manager(&m), agent(&m)] {
        m.runs(p);
        has(&m.unused(), "2 listed programs");
        std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    }
}

/// Only those two shapes pass: each other unit, capability, namespace, name and command line holds.
#[test]
fn what_only_looks_like_the_daemon_users_own_program_holds() {
    let m = Machine::new();
    let me = m.host.me;
    let (_, job) = my_units(&m);
    let own = agent(&m).uid_map;
    for (what, p) in [
        (
            "a manager's name in a job",
            P {
                cgroup: job,
                ..manager(&m)
            },
        ),
        (
            "a manager's name in a session's scope",
            P {
                cgroup: format!("/user.slice/user-{me}.slice/session-4.scope").leak(),
                ..manager(&m)
            },
        ),
        (
            "the login helper's name in a job",
            P {
                comm: "(sd-pam)",
                ..agent(&m)
            },
        ),
        (
            "a manager with another capability",
            P {
                caps: "0000000800000002",
                ..manager(&m)
            },
        ),
        (
            "a manager in a namespace",
            P {
                uid_map: own,
                ..manager(&m)
            },
        ),
        (
            "a manager whose command line names the root",
            P {
                cmdline: format!("systemd\0{}\0", m.root.display()),
                ..manager(&m)
            },
        ),
        (
            "an agent that is root in its namespace",
            P {
                uid_map: format!("0 {me} 1\n").leak(),
                ..agent(&m)
            },
        ),
        (
            "a system service's name in a job",
            P {
                comm: "cron",
                uid: 0,
                cgroup: "/system.slice/cron.service",
                ..agent(&m)
            },
        ),
        (
            "a name not listed in a job",
            P {
                comm: "osprey",
                ..agent(&m)
            },
        ),
    ] {
        m.runs(p);
        let said = m.kept();
        assert!(
            said.contains("(process 9) cannot be looked into"),
            "{what}: {said}"
        );
        std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    }
}

/// A listed program whose command line names the folder, something in it, or a directory it is in.
#[test]
fn a_listed_program_whose_command_line_names_it_holds_it() {
    let m = Machine::new();
    for path in [
        m.heron(),
        m.heron().join("debug"),
        m.root.clone(),
        m.base.clone(),
    ] {
        let cmdline = format!("op\0run\0--dir={}\0", path.display());
        m.runs(P {
            comm: "op",
            cmdline,
            open: false,
            ..m.p(9)
        });
        has(&m.kept(), "its command line names it");
        std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    }
    let beside = format!("op\0{}\0/\0", m.root.join("egret").display());
    m.runs(P {
        comm: "op",
        cmdline: beside,
        open: false,
        ..m.p(9)
    });
    m.unused();
}

/// KEY: a login that cannot open the folder is passed over; with a privilege, in a container, or once the
/// permissions let it in, it holds the folder.
#[test]
fn a_program_whose_user_cannot_open_the_folder_is_passed_over() {
    let unit = "/user.slice/user-54321.slice/session-3.scope";
    let m = Machine::new();
    let theirs = |m: &Machine| P {
        comm: "osprey",
        uid: ANOTHER,
        gid: ANOTHER,
        cgroup: unit,
        open: false,
        ..m.p(9)
    };
    let mode = |n: u32| std::fs::set_permissions(&m.root, PermissionsExt::from_mode(n)).unwrap();
    // The test's own directory is closed to others, so it is opened first.
    std::fs::set_permissions(&m.base, PermissionsExt::from_mode(0o755)).unwrap();
    m.runs(theirs(&m));
    if m.base
        .ancestors()
        .all(|d| d.metadata().unwrap().mode() & 0o001 != 0)
    {
        mode(0o755);
        has(&m.kept(), "`osprey` (process 9) cannot be looked into");
    }
    mode(0o750);
    has(&m.unused(), "and 1 whose user cannot open the folder");
    // In the folder's group, the group's bit counts.
    let gid = m.root.metadata().unwrap().gid();
    for p in [
        P { gid, ..theirs(&m) },
        P {
            caps: "0000000000000002",
            ..theirs(&m)
        },
        P {
            cgroup: "/system.slice/docker-1.scope",
            ..theirs(&m)
        },
        P {
            uid_map: "0 1000 65536\n",
            ..theirs(&m)
        },
        P {
            cmdline: format!("ls\0{}\0", m.root.display()),
            ..theirs(&m)
        },
    ] {
        std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
        let open_to_group = p.gid == gid
            && m.base
                .ancestors()
                .any(|d| d.metadata().unwrap().mode() & 0o011 == 0);
        m.runs(p);
        if !open_to_group {
            has(&m.kept(), "`osprey` (process 9) cannot be looked into");
        }
    }
    // The capability a login's manager has opens nothing.
    std::fs::remove_dir_all(m.host.proc.join("9")).unwrap();
    m.runs(P {
        caps: "0000000800000000",
        ..theirs(&m)
    });
    m.unused();
    // Another view of the disk may reach it another way.
    let more = format!(
        "{}{}",
        m.mounts(),
        m.mounts().replace(" / / rw", " /srv /view rw")
    );
    write(m.host.proc.join("9/mountinfo"), &more);
    has(&m.kept(), "cannot be looked into");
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
    let m = Machine::new();
    write(m.host.proc.join("9/status"), "nothing known\n");
    has(&m.kept(), "cannot be looked into");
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

/// What ended has nothing open, and the kernel's own threads are no programs.
#[test]
fn an_ended_program_and_a_kernel_thread_are_no_programs() {
    let m = Machine::new();
    let status = |state: &str, kernel: u8, threads: u8| {
        format!("State:\t{state}\nUid:\t0\t0\t0\t0\nThreads:\t{threads}\nKthread:\t{kernel}\n")
    };
    write(m.host.proc.join("9/status"), &status("Z (zombie)", 0, 1));
    write(m.host.proc.join("10/status"), &status("I (idle)", 1, 1));
    m.unused();
    write(m.host.proc.join("9/status"), &status("Z (zombie)", 0, 4));
    has(&m.kept(), "(process 9) cannot be looked into");
}

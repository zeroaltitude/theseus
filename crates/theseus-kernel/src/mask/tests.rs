//! The light mask, on real children started as a wrapper starts an L0 command
//! (`crate::spawn`): what it hides cannot be read, listed or written, nor lifted
//! by the child or by a namespace it makes; what it does not hide works as at L0.

use super::*;
use std::fs::File;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixListener;

mod veil;

/// A stand-in for Theseus's state: a directory, a file and a socket to hide,
/// each holding a canary, and a file beside them that is not hidden.
struct Floor {
    _d: tempfile::TempDir,
    base: PathBuf,
    dir: PathBuf,
    file: PathBuf,
    sock: PathBuf,
    open: PathBuf,
    _listener: UnixListener,
}

const STORE: &str = "STORE-CANARY-7f3a";
/// What the overmounted source's bind shows (`bound_and_masked`), apart from every other canary.
const LOG: &str = "LOG-CANARY-5d1c";
const TOKEN: &str = "TOKEN-CANARY-9c1e";

fn floor() -> Floor {
    let d = tempfile::tempdir().unwrap();
    let base = d.path().canonicalize().unwrap();
    let dir = base.join("store");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("secret.txt"), STORE).unwrap();
    let file = base.join("token");
    std::fs::write(&file, TOKEN).unwrap();
    let sock = base.join("daemon.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let open = base.join("open.txt");
    std::fs::write(&open, "OPEN-TEXT").unwrap();
    Floor {
        _d: d,
        base,
        dir,
        file,
        sock,
        open,
        _listener: listener,
    }
}

impl Floor {
    fn mask(&self) -> Mask {
        Mask::new(&hiding(&[&self.dir, &self.file, &self.sock])).unwrap()
    }

    /// `script` with `{d}`, `{f}`, `{s}`, `{o}` and `{b}` put in.
    fn script(&self, script: &str) -> String {
        script
            .replace("{d}", &self.dir.to_string_lossy())
            .replace("{f}", &self.file.to_string_lossy())
            .replace("{s}", &self.sock.to_string_lossy())
            .replace("{o}", &self.open.to_string_lossy())
            .replace("{b}", &self.base.to_string_lossy())
    }
}

/// `sh -c script` in `cwd`, started as a wrapper starts an L0 command, under
/// `mask`: what it printed (both streams) and its exit status.
fn run(mask: Option<&Mask>, script: &str, cwd: &Path) -> (String, i32) {
    // By its path, so no `PATH` is read: a forked test process runs this too.
    let argv: Vec<String> = vec!["/bin/sh".into(), "-c".into(), script.into()];
    let e = crate::spawn::Exec::new(&argv, Some(cwd)).unwrap();
    let (mut r, w) = std::io::pipe().unwrap();
    let null = File::open("/dev/null").unwrap();
    let stdio = [null.as_raw_fd(), w.as_raw_fd(), w.as_raw_fd()];
    let pid = crate::spawn::spawn(&e, stdio, None, None, mask).unwrap();
    drop(w);
    let mut out = String::new();
    r.read_to_string(&mut out).unwrap();
    let mut status = 0;
    // SAFETY: this test's own child.
    unsafe { libc::waitpid(pid as libc::pid_t, &mut status, 0) };
    (out, libc::WEXITSTATUS(status))
}

/// Whether a child has a directory of its own is what it mounted, not what it was to: one that went between the
/// mask's preparing and the mount, and came back, is the operator's own to the child.
#[test]
fn a_directory_of_its_own_is_one_the_child_mounted() {
    let f = floor();
    let dir = f.base.join("own");
    let spec = MaskSpec {
        private: vec![dir.clone()],
        ..MaskSpec::default()
    };
    let said = |gone: bool| {
        std::fs::create_dir(&dir).unwrap();
        let m = Mask::new(&spec).unwrap();
        assert!(!m.owns(&dir), "no child has it yet");
        if gone {
            std::fs::remove_dir(&dir).unwrap();
        }
        let (_, code) = run(Some(&m), ":", &f.base);
        assert_eq!(code, 0);
        let _ = std::fs::create_dir(&dir);
        let owns = m.owns(&dir);
        std::fs::remove_dir(&dir).unwrap();
        owns
    };
    assert!(said(false));
    assert!(!said(true), "it was not there to be mounted over");
}

/// A spec that hides `paths` and makes nothing the child's own.
fn hiding(paths: &[&Path]) -> MaskSpec {
    MaskSpec {
        hide: paths.iter().map(|p| p.to_path_buf()).collect(),
        ..MaskSpec::default()
    }
}

fn has(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// A hidden directory lists nothing and takes no file; a hidden file reads
/// empty and takes no write; a hidden socket is no socket. What is not hidden
/// is read as at L0, and the child is the operator's own uid. The same reads
/// without the mask see every canary, so the test is not empty, and the real
/// files are untouched.
#[test]
fn a_masked_child_reads_lists_and_writes_nothing_it_hides() {
    let f = floor();
    let m = f.mask();
    for p in [&f.dir, &f.file, &f.sock] {
        assert!(m.covered.contains(p), "{p:?}: {:?}", m.covered);
    }
    let reads = f.script(
        "cat {d}/secret.txt 2>/dev/null; echo '[ls]'; ls -A {d}; echo '[/ls]'; cat {f}; echo; \
         if test -S {s}; then echo socket; else echo no-socket; fi; cat {o}; echo; id -u",
    );
    let (out, code) = run(Some(&m), &reads, &f.base);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains(STORE) && !out.contains(TOKEN), "{out}");
    assert!(
        out.contains("[ls]\n[/ls]\n"),
        "the directory lists nothing: {out}"
    );
    assert!(out.contains("no-socket\n"), "{out}");
    assert!(out.contains("OPEN-TEXT"), "what is not hidden reads: {out}");
    // SAFETY: geteuid cannot fail.
    let uid = unsafe { libc::geteuid() };
    assert!(out.trim_end().ends_with(&uid.to_string()), "{out}");
    let writes = f.script(
        "echo x >> {f} && echo wrote-file; touch {d}/new && echo made-file; \
         rm -f {f} && echo removed; chmod 777 {d} && echo chmodded; true",
    );
    let (out, _) = run(Some(&m), &writes, &f.base);
    for done in ["wrote-file", "made-file", "removed", "chmodded"] {
        assert!(!out.contains(done), "{done}: {out}");
    }
    assert!(out.contains("Read-only file system"), "{out}");
    assert_eq!(std::fs::read_to_string(&f.file).unwrap(), TOKEN);
    assert!(!f.dir.join("new").exists());
    let (plain, _) = run(None, &reads, &f.base);
    assert!(plain.contains(STORE) && plain.contains(TOKEN), "{plain}");
    assert!(plain.contains("\nsocket\n"), "{plain}");
}

/// The child cannot lift a cover: it has no capability once it has execed, and
/// a namespace it makes of its own gets the covers locked. A process outside
/// is another user namespace's, so its `/proc/<pid>/root` is refused; no
/// setuid program or file capability raises the child.
#[test]
fn the_covers_hold_against_the_child_and_any_namespace_it_makes() {
    let f = floor();
    let m = f.mask();
    let lift = f.script(
        "umount {d} 2>/dev/null; umount -l {f} 2>/dev/null; \
         mount -o remount,rw,bind {f} 2>/dev/null; cat {d}/secret.txt {f} 2>/dev/null; \
         echo '[proc]'; cat /proc/$PPID/root{d}/secret.txt /proc/$PPID/root{f} 2>&1; \
         grep -E '^(NoNewPrivs|CapEff)' /proc/self/status",
    );
    let (out, _) = run(Some(&m), &lift, &f.base);
    assert!(!out.contains(STORE) && !out.contains(TOKEN), "{out}");
    assert!(out.contains("Permission denied"), "{out}");
    assert!(out.contains("NoNewPrivs:\t1"), "{out}");
    assert!(out.contains("CapEff:\t0000000000000000"), "{out}");
    if !has("unshare") {
        return;
    }
    // A user and mount namespace of the child's own: root there, and still
    // nothing it can do to a cover it was given.
    let nested = f.script(
        "unshare -Urm sh -c 'echo nested-root=$(id -u); umount {d} 2>/dev/null; \
         umount -l {d} 2>/dev/null; umount -l {f} 2>/dev/null; \
         mount -o remount,rw,bind {f} 2>/dev/null; mount --bind {b} /mnt 2>/dev/null; \
         cat {d}/secret.txt {f} /mnt/token /mnt/store/secret.txt 2>/dev/null; \
         echo y >> {f} 2>/dev/null && echo nested-wrote; true'",
    );
    let (out, _) = run(Some(&m), &nested, &f.base);
    assert!(
        out.contains("nested-root=0"),
        "the nested namespace ran: {out}"
    );
    assert!(!out.contains(STORE) && !out.contains(TOKEN), "{out}");
    assert!(!out.contains("nested-wrote"), "{out}");
    assert_eq!(std::fs::read_to_string(&f.file).unwrap(), TOKEN);
}

/// What is not hidden works as at L0: git, the process list (processes
/// outside included), a write elsewhere, and the network.
#[test]
fn ordinary_commands_work_under_the_mask() {
    let f = floor();
    let m = f.mask();
    let ordinary = f.script(
        "git --version >/dev/null && git init -q {b}/repo && git -C {b}/repo status --short \
         && echo git-ok; \
         test \"$(ps -e -o pid= | wc -l)\" -gt 1 && ps -p $PPID -o pid= >/dev/null && echo ps-ok; \
         touch {b}/elsewhere && echo write-ok; true",
    );
    let (out, _) = run(Some(&m), &ordinary, &f.base);
    for ok in ["ps-ok", "write-ok"] {
        assert!(out.contains(ok), "{ok}: {out}");
    }
    if has("git") {
        assert!(out.contains("git-ok"), "{out}");
    }
    if has("bash") {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let net = format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port} && echo net-ok'");
        let (out, _) = run(Some(&m), &net, &f.base);
        assert!(out.contains("net-ok"), "{out}");
    }
}

/// A file or directory seen through another mount of its filesystem is
/// covered there too. WSL mounts its root filesystem again at
/// `/mnt/wslg/distro`, where the test's own temporary directory is seen a
/// second time; elsewhere there is no such mount, and this has nothing to show.
#[test]
fn the_same_file_through_another_mount_is_covered_there_too() {
    let f = floor();
    let again = Path::new("/mnt/wslg/distro").join(f.file.strip_prefix("/").unwrap());
    let same = |a: &Path, b: &Path| {
        let (Ok(a), Ok(b)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
            return false;
        };
        a.dev() == b.dev() && a.ino() == b.ino()
    };
    if !same(&again, &f.file) {
        return;
    }
    let m = f.mask();
    assert!(m.covered.contains(&again), "{:?}", m.covered);
    let read = format!(
        "cat {} {}/secret.txt 2>/dev/null; true",
        again.display(),
        Path::new("/mnt/wslg/distro")
            .join(f.dir.strip_prefix("/").unwrap())
            .display()
    );
    let (out, _) = run(Some(&m), &read, &f.base);
    assert!(!out.contains(STORE) && !out.contains(TOKEN), "{out}");
    let (plain, _) = run(None, &read, &f.base);
    assert!(plain.contains(TOKEN), "{plain}");
}

/// Where what a path holds can be seen besides at it, read off mountinfo's lines alone: through
/// another mount of its filesystem that shows its place or one above it (WSL's second root, a bind
/// of a parent), through a mount whose root is a part of it (a bind of a directory or a file inside
/// it, review r1's B3), and the same for a filesystem mounted below it.
#[test]
fn a_paths_other_places_are_read_off_the_mount_table() {
    let lines = [
        "1 0 8:48 / / rw - ext4 /dev/sdd rw",
        "2 1 8:48 / /mnt/wslg/distro rw - ext4 /dev/sdd rw",
        "3 1 8:48 /snap /snap rw - ext4 /dev/sdd rw",
        "4 1 8:48 /home/u /srv/home\\040copy rw - ext4 /dev/sdd rw",
        "5 1 0:51 / /run/user/1000 rw - tmpfs tmpfs rw",
        "6 1 0:51 / /mnt/wslg/run/user/1000 rw - tmpfs tmpfs rw",
        "7 1 8:48 /home/u/.theseus/store/wal /srv/history rw - ext4 /dev/sdd rw",
        "8 1 8:48 /home/u/.theseus/bindings.toml /etc/bindings-copy rw - ext4 /dev/sdd rw",
        "9 1 0:60 / /home/u/.theseus/store/cache rw - tmpfs tmpfs rw",
        "10 1 0:60 /hot /mnt/cache-again rw - tmpfs tmpfs rw",
        "11 1 8:48 /home/u/.theseus/storefront /srv/front rw - ext4 /dev/sdd rw",
    ];
    let m = Mounts(lines.iter().filter_map(|l| Mounted::parse(l)).collect());
    let at = |p: &str| -> Vec<(PathBuf, PathBuf)> { m.exposures(Path::new(p)) };
    let pair = |a: &str, b: &str| (PathBuf::from(a), PathBuf::from(b));
    assert_eq!(
        at("/home/u/.theseus/store"),
        [
            pair(
                "/mnt/wslg/distro/home/u/.theseus/store",
                "/home/u/.theseus/store"
            ),
            pair("/srv/home copy/.theseus/store", "/home/u/.theseus/store"),
            // A part of it, bound elsewhere: shown whatever its name.
            pair("/srv/history", "/home/u/.theseus/store/wal"),
            // The filesystem mounted below it, shown in part elsewhere.
            pair("/mnt/cache-again", "/home/u/.theseus/store/cache/hot"),
        ]
    );
    assert_eq!(
        at("/home/u/.theseus/bindings.toml"),
        [
            pair(
                "/mnt/wslg/distro/home/u/.theseus/bindings.toml",
                "/home/u/.theseus/bindings.toml"
            ),
            pair(
                "/srv/home copy/.theseus/bindings.toml",
                "/home/u/.theseus/bindings.toml"
            ),
            pair("/etc/bindings-copy", "/home/u/.theseus/bindings.toml"),
        ]
    );
    assert_eq!(
        at("/run/user/1000/rex"),
        [pair("/mnt/wslg/run/user/1000/rex", "/run/user/1000/rex")]
    );
    assert_eq!(
        at("/run/user/1000"),
        [pair("/mnt/wslg/run/user/1000", "/run/user/1000")]
    );
    assert_eq!(at("/snap/x"), [pair("/mnt/wslg/distro/snap/x", "/snap/x")]);
}

/// A private directory is the child's own: empty, writable, and nothing the owner keeps there is
/// in it, a socket included. What the child makes there stays in its view; the real directory is
/// untouched (the runtime directory and tmux's, Tabitha's ruling of 2026-12-05 14:40).
#[test]
fn a_private_directory_is_the_childs_own_and_empty() {
    let f = floor();
    let run_dir = f.base.join("run");
    std::fs::create_dir(&run_dir).unwrap();
    std::fs::write(run_dir.join("owner.txt"), TOKEN).unwrap();
    let _bus = UnixListener::bind(run_dir.join("bus")).unwrap();
    let spec = MaskSpec {
        hide: vec![f.dir.clone()],
        private: vec![run_dir.clone()],
        ..MaskSpec::default()
    };
    let m = Mask::new(&spec).unwrap();
    assert!(m.covered.contains(&run_dir), "{:?}", m.covered);
    let script = format!(
        "echo '[ls]'; ls -A {r}; echo '[/ls]'; cat {r}/owner.txt 2>/dev/null; \
         if test -S {r}/bus; then echo bus; else echo no-bus; fi; \
         echo mine > {r}/mine.txt && cat {r}/mine.txt",
        r = run_dir.display()
    );
    let (out, code) = run(Some(&m), &script, &f.base);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("[ls]\n[/ls]\n"), "empty: {out}");
    assert!(!out.contains(TOKEN), "{out}");
    assert!(out.contains("no-bus\n"), "{out}");
    assert!(out.trim_end().ends_with("mine"), "writable: {out}");
    assert!(
        !run_dir.join("mine.txt").exists(),
        "its own, not the owner's"
    );
    assert_eq!(
        std::fs::read_to_string(run_dir.join("owner.txt")).unwrap(),
        TOKEN
    );
    let (plain, _) = run(None, &script, &f.base);
    assert!(
        plain.contains(TOKEN) && plain.contains("\nbus\n"),
        "{plain}"
    );
    std::fs::remove_file(run_dir.join("mine.txt")).unwrap();
}

/// A door from the socket at `from`, shown at `at`, with the socket file's device and inode as the
/// daemon reads them once it has bound it.
fn door(from: &Path, at: &Path) -> MaskDoor {
    let m = std::fs::symlink_metadata(from).unwrap();
    MaskDoor {
        from: from.to_path_buf(),
        at: at.to_path_buf(),
        dev: m.dev(),
        ino: m.ino(),
    }
}

/// A door whose path does not hold the daemon's socket when the child opens it is not bound (review
/// r1's B1): another socket at the path, a link to another socket (the mask, made by the wrapper,
/// takes the link's target as the path, and that is not the daemon's socket), and, after the mask
/// was made, the daemon's socket swapped for a link to another socket (opened without following a
/// link in its last part) or for another socket. The child starts all the same, and sees nothing
/// at the door's place; the door that is the daemon's socket is bound.
#[test]
fn a_door_whose_socket_is_not_the_daemons_own_is_not_bound() {
    let f = floor();
    let run_dir = f.base.join("run");
    let doors = f.base.join("doors");
    std::fs::create_dir(&run_dir).unwrap();
    std::fs::create_dir(&doors).unwrap();
    let real = doors.join("door.sock");
    let daemon = UnixListener::bind(&real).unwrap();
    let other = doors.join("other.sock");
    let _other = UnixListener::bind(&other).unwrap();
    let link = doors.join("link.sock");
    std::os::unix::fs::symlink(&other, &link).unwrap();
    let theirs = door(&real, &run_dir.join("x"));
    let as_daemons = |from: &Path, at: &str| MaskDoor {
        from: from.to_path_buf(),
        at: run_dir.join(at).join("S.gpg-agent"),
        ..theirs.clone()
    };
    let spec = MaskSpec {
        hide: vec![doors],
        private: vec![run_dir.clone()],
        doors: vec![
            as_daemons(&other, "another"),
            as_daemons(&link, "linked"),
            as_daemons(&real, "real"),
        ],
        ..MaskSpec::default()
    };
    let m = Mask::new(&spec).unwrap();
    let script = format!(
        "for d in another linked real; do if test -S {r}/$d/S.gpg-agent; then echo bound-$d; \
         else echo none-$d; fi; done; echo started",
        r = run_dir.display()
    );
    let (out, code) = run(Some(&m), &script, &f.base);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("none-another\n"),
        "another socket at the path: {out}"
    );
    assert!(
        out.contains("none-linked\n"),
        "a link to another socket: {out}"
    );
    assert!(
        out.contains("bound-real\n"),
        "the daemon's own socket: {out}"
    );
    // After the mask was made, the daemon's socket is swapped for a link to another socket. A
    // second name keeps the old socket's inode in use, so no socket bound below can be given its
    // number again (ext4 reuses a freed one) and pass the check as the same file.
    drop(daemon);
    let held = f.base.join("door-held.sock");
    std::fs::hard_link(&real, &held).unwrap();
    std::fs::remove_file(&real).unwrap();
    std::os::unix::fs::symlink(&other, &real).unwrap();
    let (out, code) = run(Some(&m), &script, &f.base);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("none-real\n"), "swapped for a link: {out}");
    // And for another socket at the same path, made beside and renamed over. The old inode is
    // still held above, so the new socket's number differs, as a socket another process slips in
    // would; a number the same is the same file to the check.
    let staged = f.base.join("doors-staged.sock");
    let _swapped = UnixListener::bind(&staged).unwrap();
    std::fs::rename(&staged, &real).unwrap();
    let (out, code) = run(Some(&m), &script, &f.base);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("none-real\n"),
        "swapped for another socket: {out}"
    );
    assert!(out.trim_end().ends_with("started"), "{out}");
}

/// A door (issue 79): a socket the daemon serves, in a directory the mask hides, shown inside a
/// private directory at a place whose directories the child gets of its own (0700). The child finds
/// a socket there and reaches the door's listener through it, while the door's own directory lists
/// nothing; nothing is made on the host. A door whose place is not inside a private directory, or
/// whose socket is not there, is not made, and the child starts all the same.
#[test]
fn a_door_is_shown_inside_a_private_directory_and_its_own_place_stays_hidden() {
    let f = floor();
    let run_dir = f.base.join("run");
    let doors = f.base.join("doors");
    std::fs::create_dir(&run_dir).unwrap();
    std::fs::create_dir(&doors).unwrap();
    let from = doors.join("door.sock");
    let listener = UnixListener::bind(&from).unwrap();
    let at = run_dir.join("gnupg/d.abc/S.gpg-agent");
    let spec = MaskSpec {
        hide: vec![doors.clone()],
        private: vec![run_dir.clone()],
        doors: vec![
            door(&from, &at),
            door(&from, &f.base.join("elsewhere/S.gpg-agent")),
            MaskDoor {
                from: doors.join("gone.sock"),
                at: run_dir.join("gone/S.gpg-agent"),
                dev: 0,
                ino: 0,
            },
        ],
        ..MaskSpec::default()
    };
    let m = Mask::new(&spec).unwrap();
    assert_eq!(m.shown, vec![at.clone()]);
    let talk = has("python3");
    let server = talk.then(|| {
        std::thread::spawn(move || {
            use std::io::Write;
            if let Ok((mut c, _)) = listener.accept() {
                let _ = c.write_all(b"DOOR-ANSWER\n");
            }
        })
    });
    let connect = if talk {
        "python3 -c 'import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); \
         print(s.recv(64).decode().strip())' {a}"
    } else {
        "true"
    };
    let script = format!(
        "if test -S {a}; then echo door-socket; fi; stat -c '%a %n' {r}/gnupg {r}/gnupg/d.abc; \
         echo '[doors]'; ls -A {d}; echo '[/doors]'; test -e {r}/gone && echo made-gone; \
         test -e {b}/elsewhere && echo made-elsewhere; {connect}; echo started",
        a = at.display(),
        r = run_dir.display(),
        d = doors.display(),
        b = f.base.display(),
        connect = connect.replace("{a}", &at.to_string_lossy()),
    );
    let (out, code) = run(Some(&m), &script, &f.base);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("door-socket\n"), "{out}");
    assert!(
        out.contains(&format!("700 {}/gnupg\n", run_dir.display())),
        "{out}"
    );
    assert!(
        out.contains(&format!("700 {}/gnupg/d.abc\n", run_dir.display())),
        "{out}"
    );
    assert!(
        out.contains("[doors]\n[/doors]\n"),
        "its own place is hidden: {out}"
    );
    assert!(!out.contains("made-"), "{out}");
    assert!(out.trim_end().ends_with("started"), "{out}");
    if let Some(s) = server {
        assert!(out.contains("DOOR-ANSWER\n"), "the door answered: {out}");
        s.join().unwrap();
    }
    assert!(
        !run_dir.join("gnupg").exists(),
        "nothing is made on the host"
    );
}

/// A part of a hidden directory bound elsewhere before the child starts is covered there too
/// (reviews r1 and r2, B3): a directory and a file inside the hidden one, each bound to another
/// path; a filesystem mounted below it and bound again elsewhere; and a directory bound elsewhere
/// whose own path in the hidden one is then mounted over, so that it shows something else there
/// while its bind still shows the original. Under the mask none is read, listed or written; an
/// unrelated bind stays readable. The binds are made in a user and mount namespace of a forked
/// process of the test's own, which then starts the masked child; the same script without the
/// mask sees every canary through the binds, so the test is not empty.
#[test]
fn a_part_of_a_hidden_directory_bound_elsewhere_is_covered_there_too() {
    let f = floor();
    let (wal, cache, logs) = (f.dir.join("wal"), f.dir.join("cache"), f.dir.join("logs"));
    for d in [&wal, &cache, &logs] {
        std::fs::create_dir(d).unwrap();
    }
    std::fs::write(wal.join("0001"), STORE).unwrap();
    std::fs::write(logs.join("day.log"), LOG).unwrap();
    let elsewhere = f.base.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("open.txt"), "UNRELATED-OPEN").unwrap();
    let alias = |n: &str| f.base.join(n);
    for d in ["alias-dir", "alias-cache", "alias-logs", "alias-open"] {
        std::fs::create_dir(alias(d)).unwrap();
    }
    std::fs::write(alias("alias-file"), "").unwrap();
    let said = f.base.join("said.txt");
    let script = format!(
        "cat {d}/0001 {fi} {c}/hot {l}/day.log 2>/dev/null; echo; \
         echo '[ls]'; ls -A {d} {c} {l} 2>/dev/null; echo '[/ls]'; \
         echo x >> {fi} 2>/dev/null && echo wrote-file; touch {d}/new 2>/dev/null && echo made-file; \
         touch {l}/new 2>/dev/null && echo made-log; touch {c}/new 2>/dev/null && echo made-cache; \
         cat {o}/open.txt; echo; echo the-$((2+3))-end",
        d = alias("alias-dir").display(),
        fi = alias("alias-file").display(),
        c = alias("alias-cache").display(),
        l = alias("alias-logs").display(),
        o = alias("alias-open").display(),
    );
    // SAFETY: the child runs `bound_and_masked` alone, single-threaded, and exits.
    let pid = unsafe { libc::fork() };
    assert!(pid >= 0, "fork");
    if pid == 0 {
        let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            bound_and_masked(&f, &script, &said)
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

/// In a forked process: the binds of [`a_part_of_a_hidden_directory_bound_elsewhere_is_covered_there_too`]
/// ([`bind_parts`]), then the masked child and an unmasked one. 0 when the mask covered every bind
/// and the unmasked script saw what they show; what it saw is written to `said` either way.
fn bound_and_masked(f: &Floor, script: &str, said: &Path) -> i32 {
    let made = bind_parts(f);
    if made != 0 {
        return made;
    }
    let at = |n: &str| f.base.join(n);
    let m = match Mask::new(&hiding(&[&f.dir])) {
        Ok(m) => m,
        Err(_) => return 9,
    };
    let (masked, _) = run(Some(&m), script, &f.base);
    let (plain, _) = run(None, script, &f.base);
    let _ = std::fs::write(
        said,
        format!(
            "covered: {:?}\nmasked:\n{masked}\nplain:\n{plain}",
            m.covered
        ),
    );
    let covered = ["alias-dir", "alias-file", "alias-cache", "alias-logs"]
        .iter()
        .all(|n| m.covered.contains(&at(n)));
    let listed = masked
        .split("[ls]")
        .nth(1)
        .and_then(|rest| rest.split("[/ls]").next())
        .unwrap_or("");
    let hidden = [STORE, TOKEN, LOG].iter().all(|c| !masked.contains(c))
        && !["0001", "hot", "day.log"]
            .iter()
            .any(|n| listed.lines().any(|l| l.trim() == *n))
        && ["wrote-file", "made-file", "made-log", "made-cache"]
            .iter()
            .all(|w| !masked.contains(w))
        && masked.contains("the-5-end");
    let unrelated = masked.contains("UNRELATED-OPEN") && !m.covered.contains(&at("alias-open"));
    let seen = [STORE, TOKEN, LOG].iter().all(|c| plain.contains(c));
    match (covered, hidden, unrelated, seen) {
        (true, true, true, true) => 0,
        (false, ..) => 10,
        (_, false, ..) => 11,
        (_, _, false, _) => 12,
        _ => 13,
    }
}

/// A user and mount namespace of this forked process's own (the uid mapped to itself), and in it:
/// a tmpfs on `cache` inside the hidden directory; `wal`, `secret.txt`, `cache` and `logs` bound to
/// aliases beside it, and an unrelated directory bound to `alias-open`; then a tmpfs over `logs`,
/// so its own path shows something else while its bind still shows it. 0 when all are made, else
/// the step that failed.
fn bind_parts(f: &Floor) -> i32 {
    let at = |n: &str| f.base.join(n);
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap();
    let none = std::ptr::null::<libc::c_char>();
    let tmpfs = c"tmpfs";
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
        let cache = c(&f.dir.join("cache"));
        if libc::mount(
            tmpfs.as_ptr(),
            cache.as_ptr(),
            tmpfs.as_ptr(),
            0,
            none.cast(),
        ) != 0
        {
            return 5;
        }
        if std::fs::write(f.dir.join("cache/hot"), TOKEN).is_err() {
            return 6;
        }
        let binds = [
            (f.dir.join("wal"), at("alias-dir")),
            (f.dir.join("secret.txt"), at("alias-file")),
            (f.dir.join("cache"), at("alias-cache")),
            (f.dir.join("logs"), at("alias-logs")),
            (at("elsewhere"), at("alias-open")),
        ];
        for (from, to) in &binds {
            let (from, to) = (c(from), c(to));
            if libc::mount(from.as_ptr(), to.as_ptr(), none, libc::MS_BIND, none.cast()) != 0 {
                return 7;
            }
        }
        let logs = c(&f.dir.join("logs"));
        if libc::mount(
            tmpfs.as_ptr(),
            logs.as_ptr(),
            tmpfs.as_ptr(),
            0,
            none.cast(),
        ) != 0
        {
            return 8;
        }
    }
    0
}

/// A pinned directory and file (issue 79, the final read's B1: gpg-agent's home and its
/// gpg-agent.conf): the file is shown as it is and cannot be written, removed or replaced; the
/// directory cannot be moved away (with the covers inside it) nor have another put in its place,
/// and stays as writable as it was; a namespace the child makes lifts none of it. The control: the
/// same home hidden in part but not pinned can be moved away whole, the hole the pin closes.
#[test]
fn a_pinned_file_and_directory_stay_where_they_are_and_as_they_are() {
    let f = floor();
    let home = f.base.join("gnupg");
    std::fs::create_dir_all(home.join("keys")).unwrap();
    std::fs::write(home.join("keys/key"), STORE).unwrap();
    std::fs::write(home.join("agent.conf"), "REAL-CONF\n").unwrap();
    let conf = home.join("agent.conf");
    let spec = MaskSpec {
        hide: vec![home.join("keys")],
        pin: vec![home.clone(), conf.clone()],
        ..MaskSpec::default()
    };
    let m = Mask::new(&spec).unwrap();
    assert!(
        m.pinned.contains(&home) && m.pinned.contains(&conf),
        "{:?}",
        m.pinned
    );
    let script = format!(
        "h={h}; b={b}; cat $h/agent.conf; \
         echo planted >> $h/agent.conf 2>/dev/null && echo WROTE-CONF; \
         printf 'pinentry-program /tmp/p\\n' > $h/new.conf; \
         mv -f $h/new.conf $h/agent.conf 2>/dev/null && echo REPLACED-CONF; \
         rm -f $h/agent.conf 2>/dev/null; test -e $h/agent.conf || echo REMOVED-CONF; \
         mv $h $b/moved 2>/dev/null && echo MOVED-HOME; \
         echo lock > $h/lockfile && echo WROTE-LOCK; \
         if command -v unshare >/dev/null; then unshare -Urm sh -c \
           'umount -l {h}/agent.conf 2>/dev/null; umount -l {h} 2>/dev/null; \
            echo planted >> {h}/agent.conf 2>/dev/null && echo NESTED-WROTE; \
            mv {h} {b}/moved 2>/dev/null && echo NESTED-MOVED; true'; fi; \
         echo the-end",
        h = home.display(),
        b = f.base.display(),
    );
    let (out, _) = run(Some(&m), &script, &f.base);
    assert!(
        out.contains("REAL-CONF") && out.contains("the-end"),
        "{out}"
    );
    for bad in [
        "WROTE-CONF",
        "REPLACED-CONF",
        "REMOVED-CONF",
        "MOVED-HOME",
        "NESTED-WROTE",
        "NESTED-MOVED",
    ] {
        assert!(!out.contains(bad), "{bad}: {out}");
    }
    assert!(out.contains("WROTE-LOCK"), "the home stays writable: {out}");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), "REAL-CONF\n");
    assert_eq!(
        std::fs::read_to_string(home.join("keys/key")).unwrap(),
        STORE
    );
    assert!(!f.base.join("moved").exists());

    // The control: hidden in part, not pinned, the home moves away whole, its cover with it, and
    // another takes its place.
    let unpinned = Mask::new(&hiding(&[&home.join("keys")])).unwrap();
    let swap = format!(
        "mv {h} {b}/moved && mkdir {h} && echo planted > {h}/agent.conf && echo SWAPPED",
        h = home.display(),
        b = f.base.display(),
    );
    let (out, _) = run(Some(&unpinned), &swap, &f.base);
    assert!(out.contains("SWAPPED"), "{out}");
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), "planted\n");
}

/// A daemon that runs as root gets no mask: root keeps every capability over
/// a namespace of its own, so a cover could be lifted.
#[test]
fn a_daemon_that_runs_as_root_gets_no_mask() {
    assert_eq!(refusal(0), Some(ROOT_REFUSED));
    assert_eq!(refusal(1000), None);
}

/// What a mask costs a spawn, measured on this host (run alone:
/// `scripts/routine-test.sh -p theseus-kernel --run-ignored only -E
/// 'test(the_mask_costs)' --no-capture`): `/bin/true` started as a wrapper
/// starts an L0 command, without the mask and with one over a floor of three
/// paths, and the mask's own making.
#[test]
#[ignore = "a measurement, not a check: run it alone"]
fn the_mask_costs_a_spawn_this_much() {
    let f = floor();
    let n = 200;
    let time = |mask: Option<&Mask>| {
        let mut v: Vec<f64> = (0..n)
            .map(|_| {
                let t = std::time::Instant::now();
                let (_, code) = run(mask, "exec true", &f.base);
                assert_eq!(code, 0);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        v.sort_by(f64::total_cmp);
        (v[n / 2], v[n * 95 / 100], v.iter().sum::<f64>() / n as f64)
    };
    let plain = time(None);
    let m = f.mask();
    let masked = time(Some(&m));
    let t = std::time::Instant::now();
    for _ in 0..n {
        let _ = f.mask();
    }
    let making = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
    eprintln!(
        "mask cost over {n} spawns of `sh -c 'exec true'` (ms): plain p50 {:.2} p95 {:.2} mean {:.2}; \
         masked p50 {:.2} p95 {:.2} mean {:.2}; Mask::new {making:.3} ms; covered {}",
        plain.0, plain.1, plain.2, masked.0, masked.1, masked.2, m.covered.len()
    );
}

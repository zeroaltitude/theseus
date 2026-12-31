//! Whether a running program is using a build folder: its working directory, program, root, open files, mapped files,
//! mounts, command line and environment, for every process of the machine.
//!
//! Some programs cannot be looked into. Two kinds are passed over, both by the owner's word (2026-12-30), and
//! everything else that cannot be read is a no, named in the hold:
//!
//! - **[`LISTED`]**: the machine's own services, `sshd`, the login helper, and `gpg-agent`, `ssh-agent` and `op`; each
//!   by its name, the user that runs it AND the unit it runs in, so another program cannot pass under a listed name;
//! - **one whose user cannot open the folder**: a login's program with no privilege, in no container, where a
//!   directory on the way refuses its user. The permissions are read at each look.
//!
//! Beside the list, the daemon user's own `systemd --user` passes by its exact unit, and `gpg-agent`, `ssh-agent` and
//! `op` pass inside a job of Theseus's own too. None of any kind is passed over when its command line names the folder,
//! something in it, or a directory it is in; nor is the second kind when the folder is mounted for it.

use std::io::{Error, ErrorKind};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::shape::Folder;
use super::Host;

/// Who runs a listed program.
enum By {
    Root,
    /// A service's own account, by its name.
    User(&'static str),
    /// The daemon's user.
    Me,
}

/// **THE CLOSED LIST**: a program's name as the kernel keeps it (15 characters), who runs it, and how its control group
/// starts, which only root and the user's own manager set. A container's is another, so a `cron` in one is not this one.
/// One more is in [`Scan::listed`]: the service manager of the daemon's own user, by its exact unit.
const LISTED: &[(&str, By, &str)] = &[
    ("systemd", By::Root, "/init.scope"),
    (
        "systemd-journal",
        By::Root,
        "/system.slice/systemd-journald.service",
    ),
    (
        "systemd-udevd",
        By::Root,
        "/system.slice/systemd-udevd.service",
    ),
    (
        "(udev-worker)",
        By::Root,
        "/system.slice/systemd-udevd.service",
    ),
    (
        "systemd-logind",
        By::Root,
        "/system.slice/systemd-logind.service",
    ),
    (
        "systemd-resolve",
        By::User("systemd-resolve"),
        "/system.slice/systemd-resolved.service",
    ),
    (
        "systemd-network",
        By::User("systemd-network"),
        "/system.slice/systemd-networkd.service",
    ),
    ("acpid", By::Root, "/system.slice/acpid.service"),
    ("agetty", By::Root, "/system.slice/system-"),
    (
        "amazon-ssm-agen",
        By::Root,
        "/system.slice/snap.amazon-ssm-agent.",
    ),
    (
        "ssm-agent-worke",
        By::Root,
        "/system.slice/snap.amazon-ssm-agent.",
    ),
    (
        "ssm-session-wor",
        By::Root,
        "/system.slice/snap.amazon-ssm-agent.",
    ),
    (
        "chronyd",
        By::User("_chrony"),
        "/system.slice/chrony.service",
    ),
    ("containerd", By::Root, "/system.slice/containerd.service"),
    ("cron", By::Root, "/system.slice/cron.service"),
    (
        "dbus-daemon",
        By::User("messagebus"),
        "/system.slice/dbus.service",
    ),
    ("dockerd", By::Root, "/system.slice/docker.service"),
    ("irqbalance", By::Root, "/system.slice/irqbalance.service"),
    (
        "polkitd",
        By::User("polkitd"),
        "/system.slice/polkit.service",
    ),
    (
        "rsyslogd",
        By::User("syslog"),
        "/system.slice/rsyslog.service",
    ),
    ("snapd", By::Root, "/system.slice/snapd.service"),
    (
        "unattended-upgr",
        By::Root,
        "/system.slice/unattended-upgrades.service",
    ),
    ("sshd", By::Root, "/system.slice/ssh.service"),
    ("sshd", By::Root, "/user.slice/"),
    ("(sd-pam)", By::Me, "/user.slice/"),
    ("gpg-agent", By::Me, "/user.slice/"),
    ("ssh-agent", By::Me, "/user.slice/"),
    ("op", By::Me, "/user.slice/"),
];

/// The one capability a login's manager has that opens no file: CAP_WAKE_ALARM.
const HARMLESS: u64 = 1 << 35;

/// The variables cargo reads its build folder from, which may be relative or go through a link.
const TARGET_VARS: [&str; 3] = [
    "CARGO_TARGET_DIR",
    "CARGO_BUILD_TARGET_DIR",
    "CARGO_BUILD_BUILD_DIR",
];

/// One line of a `mountinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mount {
    dev: (u64, u64),
    /// The directory of the filesystem that is mounted.
    root: PathBuf,
    point: PathBuf,
}

struct Scan<'a> {
    host: &'a Host,
    folders: &'a [Folder],
    mine: Vec<Mount>,
    passwd: String,
    listed: usize,
    shut_out: usize,
}

/// Whether no running program uses any of `folders`: how many were passed over, or why not.
pub(super) fn unused(host: &Host, folders: &[Folder], until: Instant) -> Result<String, String> {
    let read = |p: PathBuf| {
        std::fs::read_to_string(&p).map_err(|e| format!("{} could not be read ({e})", p.display()))
    };
    // A `/proc` that hides other users' programs, or shows a container's alone, says nothing about the machine.
    let first = read(host.proc.join("1/cgroup"))?;
    if group(&first) != Some("/init.scope") {
        return Err("the machine's programs cannot be listed from here".into());
    }
    let mine = mounts(&read(host.proc.join("self/mountinfo"))?);
    for f in folders {
        if mine.iter().any(|m| m.point.starts_with(&f.path)) {
            return Err(format!("something is mounted in {}", f.path.display()));
        }
    }
    let mut s = Scan {
        host,
        folders,
        mine,
        passwd: read(host.passwd.clone())?,
        listed: 0,
        shut_out: 0,
    };
    // Twice: the second time only what started meanwhile. What starts after that is the gap the design note names.
    let mut seen = std::collections::HashSet::new();
    for _ in 0..2 {
        for pid in pids(&host.proc)? {
            if !seen.insert(pid) {
                continue;
            }
            if Instant::now() > until {
                return Err("looking at the running programs took too long".into());
            }
            s.one(pid)?;
        }
    }
    Ok(format!(
        "{} listed programs it cannot look into were passed over, and {} whose user cannot open the folder",
        s.listed, s.shut_out
    ))
}

fn pids(proc: &Path) -> Result<Vec<u32>, String> {
    let bad = |e: Error| format!("{} could not be read ({e})", proc.display());
    let mut out = Vec::new();
    for e in std::fs::read_dir(proc).map_err(bad)? {
        let name = e.map_err(bad)?.file_name();
        out.extend(name.to_str().and_then(|n| n.parse::<u32>().ok()));
    }
    out.sort_unstable();
    Ok(out)
}

/// What `/proc/<pid>/status` says of who a program is.
#[derive(Debug, Default)]
struct Who {
    uids: Vec<u32>,
    gids: Vec<u32>,
    caps: Option<u64>,
    kernel: bool,
    /// Ended, with nothing left open.
    ended: bool,
}

impl Who {
    fn of(status: &str) -> Option<Self> {
        let mut w = Who::default();
        let (mut caps, mut state, mut threads) = (Vec::new(), "", 0);
        for l in status.lines() {
            let Some((k, v)) = l.split_once(':') else {
                continue;
            };
            let v = v.trim();
            let ids = || {
                (v.split_whitespace()
                    .map(str::parse)
                    .collect::<Result<Vec<u32>, _>>())
                .ok()
            };
            match k {
                "Uid" => w.uids = ids()?,
                "Gid" | "Groups" => w.gids.extend(ids()?),
                "CapPrm" | "CapEff" | "CapAmb" | "CapInh" => {
                    caps.push(u64::from_str_radix(v, 16).ok()?)
                }
                "Kthread" => w.kernel = v == "1",
                "State" => state = v.split_whitespace().next()?,
                "Threads" => threads = v.parse().ok()?,
                _ => {}
            }
        }
        w.caps = (caps.len() == 4).then(|| caps.iter().fold(0, |a, c| a | c));
        // A leader that ended while its threads run on is no ended program.
        w.ended = state == "X" || (state == "Z" && threads <= 1);
        (w.uids.len() == 4).then_some(w)
    }

    /// The one user it is in every way, or none.
    fn user(&self) -> Option<u32> {
        let u = *self.uids.first()?;
        self.uids.iter().all(|x| *x == u).then_some(u)
    }
}

impl Scan<'_> {
    fn at(&self, pid: u32, what: &str) -> PathBuf {
        self.host.proc.join(pid.to_string()).join(what)
    }

    fn text(&self, pid: u32, what: &str) -> Option<String> {
        let b = std::fs::read(self.at(pid, what)).ok()?;
        Some(String::from_utf8_lossy(&b).into_owned())
    }

    /// One program: not using the folders, or passed over, or the reason to hold.
    fn one(&mut self, pid: u32) -> Result<(), String> {
        let Some(status) = self.text(pid, "status") else {
            // It ended, unless its directory is still there and closed.
            return match self.at(pid, "").exists() {
                true => Err(format!("process {pid} cannot be looked into")),
                false => Ok(()),
            };
        };
        let name = self.text(pid, "comm").unwrap_or_default();
        let name = format!("`{}` (process {pid})", name.trim_end().escape_default());
        let cannot = || format!("{name} cannot be looked into, so it may be using it");
        let who = Who::of(&status).ok_or_else(cannot)?;
        if who.kernel || who.ended {
            return Ok(());
        }
        match self.uses(pid) {
            Ok(None) => return Ok(()),
            Ok(Some(how)) => return Err(format!("{name} is using it ({how})")),
            // It ended meanwhile.
            Err(_) if self.text(pid, "status").is_none() => return Ok(()),
            Err(_) => {}
        }
        // It cannot be read. Its command line and its mounts can, whoever runs it.
        let line = std::fs::read(self.at(pid, "cmdline")).map_err(|_| cannot())?;
        let theirs = mounts(&self.text(pid, "mountinfo").ok_or_else(cannot)?);
        if self.folders.iter().any(|f| near(&line, &f.path)) {
            return Err(format!(
                "{name} cannot be looked into and its command line names it"
            ));
        }
        let map = self.text(pid, "uid_map").ok_or_else(cannot)?;
        let map = map.split_whitespace().collect::<Vec<_>>();
        let whole = map == ["0", "0", "4294967295"];
        let me = self.host.me.to_string();
        // Another map is a user namespace's: a container's, or a job's of Theseus's own, which has this one user.
        let job = map == [me.as_str(), me.as_str(), "1"];
        let cgroup = self.text(pid, "cgroup").ok_or_else(cannot)?;
        let unit = group(&cgroup).ok_or_else(cannot)?;
        if (whole || job) && self.listed(pid, &who, unit, job) {
            self.listed += 1;
            return Ok(());
        }
        if whole && self.shut_out(&who, unit, &theirs) {
            self.shut_out += 1;
            return Ok(());
        }
        Err(cannot())
    }

    /// How the program uses a folder, or none; an error where any of it cannot be read.
    fn uses(&self, pid: u32) -> Result<Option<String>, Error> {
        let line = std::fs::read(self.at(pid, "cmdline"))?;
        if self.folders.iter().any(|f| names(&line, &f.path)) {
            return Ok(Some("its command line names it".into()));
        }
        for what in ["cwd", "root", "exe"] {
            if self.leads_in(&self.at(pid, what))? {
                return Ok(Some(match what {
                    "cwd" => "it works in it".into(),
                    "root" => "its root is in it".into(),
                    _ => "it runs from it".into(),
                }));
            }
        }
        for fd in std::fs::read_dir(self.at(pid, "fd"))? {
            match self.leads_in(&fd?.path()) {
                Ok(true) => return Ok(Some("it has a file of it open".into())),
                Ok(false) => {}
                // Closed since the list was read.
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        for l in std::fs::read(self.at(pid, "maps"))?.split(|b| *b == b'\n') {
            if self.maps(l) {
                return Ok(Some("it has a file of it mapped".into()));
            }
        }
        for m in mounts(&String::from_utf8_lossy(&std::fs::read(
            self.at(pid, "mountinfo"),
        )?)) {
            if self.folders.iter().any(|f| self.mounted(&m, f)) {
                return Ok(Some("it has it mounted".into()));
            }
        }
        for var in std::fs::read(self.at(pid, "environ"))?.split(|b| *b == 0) {
            if self.folders.iter().any(|f| names(var, &f.path)) {
                return Ok(Some("its environment names it".into()));
            }
            let target = TARGET_VARS.iter().find_map(|k| {
                let v = var.strip_prefix(k.as_bytes())?.strip_prefix(b"=")?;
                Some(PathBuf::from(std::ffi::OsString::from_vec(v.to_vec())))
            });
            let Some(target) = target.filter(|t| !t.as_os_str().is_empty()) else {
                continue;
            };
            // Read against the directory it works in now, through any link.
            let cwd = std::fs::read_link(self.at(pid, "cwd"))?;
            match cwd.join(target).canonicalize() {
                Ok(p) if self.folders.iter().any(|f| p.starts_with(&f.path)) => {
                    return Ok(Some("its environment names it as its build folder".into()))
                }
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// Whether a `/proc` link leads into a folder: by the path it shows, or by the file itself.
    fn leads_in(&self, link: &Path) -> Result<bool, Error> {
        let to = std::fs::read_link(link)?;
        if self.folders.iter().any(|f| to.starts_with(&f.path)) {
            return Ok(true);
        }
        // A pipe or a socket is no path.
        if !to.is_absolute() {
            return Ok(false);
        }
        let m = match std::fs::metadata(link) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        };
        Ok((self.folders.iter()).any(|f| f.dev == m.dev() && f.inodes.contains(&m.ino())))
    }

    /// Whether one line of `maps` is a file in a folder: `range perms offset major:minor inode path`.
    fn maps(&self, line: &[u8]) -> bool {
        if self.folders.iter().any(|f| names(line, &f.path)) {
            return true;
        }
        let line = String::from_utf8_lossy(line);
        let mut w = line.split_whitespace().skip(3);
        let dev = w.next().and_then(|d| {
            let (a, b) = d.split_once(':')?;
            Some((
                u64::from_str_radix(a, 16).ok()?,
                u64::from_str_radix(b, 16).ok()?,
            ))
        });
        let ino = w.next().and_then(|i| i.parse::<u64>().ok());
        let (Some(dev), Some(ino)) = (dev, ino) else {
            return false;
        };
        ino != 0 && (self.folders.iter()).any(|f| split(f.dev) == dev && f.inodes.contains(&ino))
    }

    /// The mount of this machine `path` is on, and its place in that filesystem.
    fn place(&self, path: &Path, dev: u64) -> Option<PathBuf> {
        let m = (self.mine.iter().rev())
            .filter(|m| m.dev == split(dev) && path.starts_with(&m.point))
            .max_by_key(|m| m.point.as_os_str().len())?;
        Some(m.root.join(path.strip_prefix(&m.point).ok()?))
    }

    /// Whether `m` mounts the folder itself, or something in it.
    fn mounted(&self, m: &Mount, f: &Folder) -> bool {
        m.point.starts_with(&f.path)
            || (m.dev == split(f.dev)
                && (self.place(&f.path, f.dev)).is_none_or(|p| m.root.starts_with(p)))
    }

    /// Whether the program is on the list; in a `job`'s namespace only the daemon user's own names are.
    fn listed(&self, pid: u32, who: &Who, unit: &str, job: bool) -> bool {
        let Some(comm) = self.text(pid, "comm") else {
            return false;
        };
        let comm = comm.trim_end_matches('\n');
        let me = self.host.me;
        // The daemon user's own service manager, whose one capability closes it to the daemon.
        let manager = format!("/user.slice/user-{me}.slice/user@{me}.service/init.scope");
        if comm == "systemd" && !job && who.user() == Some(me) && unit == manager {
            return who.caps.is_some_and(|c| c & !HARMLESS == 0);
        }
        LISTED.iter().any(|(name, by, starts)| {
            let uid = match by {
                By::Root => Some(0),
                By::Me => Some(me),
                By::User(u) => self.passwd.lines().find_map(|l| {
                    let mut f = l.split(':');
                    (f.next()? == *u).then(|| f.nth(1)?.parse().ok())?
                }),
            };
            *name == comm
                && (!job || (matches!(by, By::Me) && *name != "(sd-pam)"))
                && uid.is_some()
                && who.user() == uid
                && unit.starts_with(starts)
        })
    }

    /// Whether every folder is closed to the program: a login's own, with no privilege, that sees the filesystem as
    /// the daemon does, and stopped by a directory on the way.
    fn shut_out(&self, who: &Who, unit: &str, theirs: &[Mount]) -> bool {
        let Some(u) = who.user().filter(|u| *u != 0 && *u != self.host.me) else {
            return false;
        };
        if !unit.starts_with(&format!("/user.slice/user-{u}.slice/"))
            || who.caps.is_none_or(|c| c & !HARMLESS != 0)
        {
            return false;
        }
        self.folders.iter().all(|f| {
            let same = (theirs.iter())
                .filter(|m| m.dev == split(f.dev))
                .all(|m| self.mine.contains(m));
            same && f.path.ancestors().any(|d| closed(d, u, &who.gids))
        })
    }
}

/// Whether `dir` lets the user `u` with `groups` no further, for certain: an access list on it is not read.
fn closed(dir: &Path, u: u32, groups: &[u32]) -> bool {
    let Ok(m) = dir.symlink_metadata() else {
        return false;
    };
    let bit = match () {
        _ if m.uid() == u => 0o100,
        _ if groups.contains(&m.gid()) => 0o010,
        _ => 0o001,
    };
    m.is_dir() && m.mode() & bit == 0 && no_access_list(dir)
}

#[cfg(target_os = "linux")]
fn no_access_list(dir: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: both names end in a NUL and outlive the call; a null buffer of size 0 asks for the length alone.
    let n = unsafe {
        libc::lgetxattr(
            path.as_ptr(),
            c"system.posix_acl_access".as_ptr(),
            std::ptr::null_mut(),
            0,
        )
    };
    let none = [libc::ENODATA, libc::EOPNOTSUPP];
    n < 0
        && Error::last_os_error()
            .raw_os_error()
            .is_some_and(|e| none.contains(&e))
}

#[cfg(not(target_os = "linux"))]
fn no_access_list(_: &Path) -> bool {
    false
}

/// Linux's major and minor of a device number, as `/proc` writes them.
fn split(dev: u64) -> (u64, u64) {
    (
        ((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff),
        (dev & 0xff) | ((dev >> 12) & !0xff),
    )
}

/// The control group of the one hierarchy: `0::<path>`. More than one hierarchy is not read.
fn group(cgroup: &str) -> Option<&str> {
    let mut lines = cgroup.lines();
    let one = lines.next()?.strip_prefix("0::")?;
    lines.next().is_none().then_some(one)
}

fn mounts(info: &str) -> Vec<Mount> {
    (info.lines())
        .filter_map(|l| {
            let mut w = l.split(' ').skip(2);
            let (a, b) = w.next()?.split_once(':')?;
            Some(Mount {
                dev: (a.parse().ok()?, b.parse().ok()?),
                root: unescape(w.next()?),
                point: unescape(w.next()?),
            })
        })
        .collect()
}

/// A path as `mountinfo` writes it, its space, tab, newline and backslash as `\ooo`.
fn unescape(s: &str) -> PathBuf {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let code = (b[i] == b'\\').then(|| s.get(i + 1..i + 4)).flatten();
        match code.and_then(|c| u8::from_str_radix(c, 8).ok()) {
            Some(c) => {
                out.push(c);
                i += 4;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    std::ffi::OsString::from_vec(out).into()
}

/// Whether `text` writes `path`, or something in it: the path, and then no more of a name.
fn names(text: &[u8], path: &Path) -> bool {
    let p = path.as_os_str().as_bytes();
    let part = |c: &u8| c.is_ascii_alphanumeric() || b"._-+@".contains(c) || !c.is_ascii();
    (text.windows(p.len()).enumerate())
        .any(|(i, w)| w == p && !text.get(i + p.len()).is_some_and(part))
}

/// [`names`], or a directory `path` is in, as a word of its own; `/` alone says nothing.
fn near(line: &[u8], path: &Path) -> bool {
    let word = |c: &u8| b"\0 \t\n\"'=:,;".contains(c);
    names(line, path)
        || line.split(word).any(|w| {
            let w = Path::new(std::ffi::OsStr::from_bytes(w));
            w.is_absolute() && w.parent().is_some() && path.starts_with(w)
        })
}

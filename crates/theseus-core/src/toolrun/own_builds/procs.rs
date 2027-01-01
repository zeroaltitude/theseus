//! Whether a running program is using a build folder: its working directory, program, root, open files, mapped files,
//! mounts, command line and environment, for every process of the machine.
//!
//! One that cannot be looked into (root's, another user's) holds the folder where its command line names it, which
//! anybody may read. Otherwise it is passed over and counted: what it may lose is rebuilt. Until 2026-12-31 a closed
//! list said who was passed over and every other held, so one root shell kept a full disk full (the owner, that day:
//! what can be built again needs nobody's yes).

use std::io::{Error, ErrorKind};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::shape::Folder;
use super::Host;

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
    closed: usize,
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
        closed: 0,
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
    Ok(format!("{} it cannot look into were passed over", s.closed))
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
        let named = |how: &str| {
            let name = self.text(pid, "comm").unwrap_or_default();
            let name = name.trim_end().escape_default();
            Err(format!("`{name}` (process {pid}) is using it ({how})"))
        };
        match self.uses(pid) {
            Ok(None) => Ok(()),
            Ok(Some(how)) => named(&how),
            Err(_) => {
                let line = std::fs::read(self.at(pid, "cmdline")).unwrap_or_default();
                if self.folders.iter().any(|f| names(&line, &f.path)) {
                    return named("its command line names it");
                }
                self.closed += usize::from(!line.is_empty());
                Ok(())
            }
        }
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

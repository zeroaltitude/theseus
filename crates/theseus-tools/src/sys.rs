//! What the machine says of itself, for the tools that report it: `fs.stat`'s free space and times, how sizes,
//! counts and moments are worded, the processes `proc.list` lists, and the host `host.info` reads. Small and total: a field the machine will
//! not give is an error the caller words, never a panic and never a guess.
//!
//! **Nothing here reads a process's environment.** A process is read through `stat` and `cmdline` and no other
//! file of it (`processes_in`), and `tests::no_reader_opens_a_processs_environment` holds this file's source to that.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// The free and total space of the filesystem that holds a path, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    /// The filesystem's size.
    pub total: u64,
    /// What a program that is not root can still use (`f_bavail`), which is what `df` calls "avail".
    pub free: u64,
}

/// The space of the filesystem `path` is on, through `statvfs`: nothing of the path is opened or read.
pub fn space(path: &Path) -> std::io::Result<Space> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "the path holds a NUL")
    })?;
    // SAFETY: `statvfs` only writes the struct it is given, which is zeroed, and reads the NUL-terminated path.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a NUL-terminated path and `s` is a writable `statvfs`, both alive for the call.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let unit: u64 = s.f_frsize.max(1);
    let (blocks, avail): (u64, u64) = (s.f_blocks, s.f_bavail);
    Ok(Space {
        total: blocks.saturating_mul(unit),
        free: avail.saturating_mul(unit),
    })
}

/// `812 B`, `8.4 KB`, `1.2 MB`, `217.0 GB`, `1.5 TB`: binary units, one decimal from a kilobyte up.
pub fn size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut u) = (n as f64, 0);
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    match u {
        0 => format!("{n} B"),
        _ => format!("{v:.1} {}", UNITS[u]),
    }
}

/// `1,204`: a count with its thousands grouped.
pub fn grouped(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::with_capacity(d.len() + d.len() / 3);
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1 file`, `12 files`.
pub fn count(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", grouped(n), if n == 1 { one } else { many })
}

/// A moment in UTC to the second, `2026-12-05 16:12:01Z`.
pub fn utc(secs: i64) -> String {
    let (y, mo, d) = theseus_protocol::time::civil_from_days(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{mo:02}-{d:02} {:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// How long ago `then` was, as `now` sees it: `just now`, `42 s ago`, `3 min ago`, `5 h ago`, `12 days ago`, and
/// `in the future` for a moment ahead of the clock.
pub fn ago(now: i64, then: i64) -> String {
    let d = now - then;
    match d {
        i64::MIN..=-2 => "in the future".to_string(),
        -1..=1 => "just now".to_string(),
        2..=59 => format!("{d} s ago"),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        _ => format!("{} days ago", d / 86_400),
    }
}

/// Text from the machine, as one line the model can read: each control character (a line break, an escape) is a
/// space, so a name or a path cannot add a line, move the cursor or colour what follows. Not cut: the caller cuts,
/// through the call's `Cutter`.
pub fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

// ---------------------------------------------------------------- processes

/// One process as `/proc/<pid>` gives it. **Only `stat` and `cmdline` of a process are ever read** (never `environ`,
/// `maps`, `fd`, `cwd`, `exe` or `status`): a process's environment is where its secrets are, and no tool shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    /// The kernel's name for it, at most 15 characters.
    pub comm: String,
    /// `R` running, `S` sleeping, `D` waiting on a disk, `Z` a zombie, `T` stopped, `I` an idle kernel thread.
    pub state: char,
    /// When it started, in clock ticks after the machine booted.
    pub start_ticks: u64,
    /// Its resident pages.
    pub rss_pages: u64,
    /// Its arguments, as the process was started with them; none for a kernel thread or a zombie.
    pub args: Vec<String>,
}

impl Proc {
    /// The base name of the program: its first argument's, else the kernel's name for it.
    pub fn program(&self) -> &str {
        let first = self.args.first().map_or("", String::as_str);
        let base = first.rsplit('/').next().unwrap_or(first);
        match base.is_empty() {
            true => &self.comm,
            false => base,
        }
    }
}

/// What a listing read.
#[derive(Debug, Default)]
pub struct Procs {
    /// Every process whose `stat` could be read, by pid.
    pub rows: Vec<Proc>,
    /// Whether the scan stopped at `max` processes, so there may be more.
    pub capped: bool,
}

/// A process's `stat` line: its name, state, parent, start and resident pages. Total over any text: the name may
/// hold spaces and parentheses, so the fields are counted from its last `)`.
pub fn parse_stat(text: &str) -> Option<(u32, String, char, u32, u64, u64)> {
    let (open, close) = (text.find('(')?, text.rfind(')')?);
    let pid = text[..open].trim().parse().ok()?;
    let comm = text.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = text.get(close + 1..)?.split_ascii_whitespace().collect();
    // proc(5): state is field 3, ppid 4, starttime 22 and rss 24; `rest` starts at field 3.
    let state = rest.first()?.chars().next()?;
    let ppid = rest.get(1)?.parse().ok()?;
    let start = rest.get(19)?.parse().ok()?;
    let rss = rest.get(21)?.parse::<i64>().ok()?.max(0) as u64;
    Some((pid, comm, state, ppid, start, rss))
}

/// A `cmdline`'s arguments: NUL-separated, a trailing NUL ends the last. Text that is not UTF-8 is read lossily.
pub fn parse_cmdline(bytes: &[u8]) -> Vec<String> {
    let body = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    if body.is_empty() {
        return Vec::new();
    }
    body.split(|b| *b == 0)
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect()
}

/// The most of a `cmdline` read: past it the arguments are cut, and nothing else of the process is read.
const CMDLINE_MAX: u64 = 32 * 1024;

/// Every process under `root` (`/proc`, or a test's copy of one), by pid, at most `max` of them.
pub fn processes_in(root: &Path, max: usize) -> Procs {
    use std::io::Read as _;
    let mut pids: Vec<u32> = match std::fs::read_dir(root) {
        Ok(rd) => rd
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect(),
        Err(_) => return Procs::default(),
    };
    pids.sort_unstable();
    let capped = pids.len() > max;
    let mut rows = Vec::new();
    for pid in pids.into_iter().take(max) {
        let dir = root.join(pid.to_string());
        let Ok(stat) = std::fs::read_to_string(dir.join("stat")) else {
            continue;
        };
        let Some((_, comm, state, ppid, start_ticks, rss_pages)) = parse_stat(&stat) else {
            continue;
        };
        let mut raw = Vec::new();
        if let Ok(f) = std::fs::File::open(dir.join("cmdline")) {
            let _ = f.take(CMDLINE_MAX).read_to_end(&mut raw);
        }
        rows.push(Proc {
            pid,
            ppid,
            comm,
            state,
            start_ticks,
            rss_pages,
            args: parse_cmdline(&raw),
        });
    }
    Procs { rows, capped }
}

/// Every process on this machine.
pub fn processes(max: usize) -> Procs {
    processes_in(Path::new("/proc"), max)
}

/// Clock ticks in a second, and bytes in a page: what a process's start and resident size are counted in.
pub fn clock_ticks() -> u64 {
    // SAFETY: `sysconf` takes a constant and reads no memory of ours.
    let n = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    u64::try_from(n).ok().filter(|n| *n > 0).unwrap_or(100)
}

pub fn page_size() -> u64 {
    // SAFETY: as above.
    let n = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(n).ok().filter(|n| *n > 0).unwrap_or(4096)
}

/// This process's resident memory now, in bytes, from its own `stat` (`/proc/self/stat`: no other file of it is
/// read). `None` when the kernel will not say.
pub fn own_rss() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/stat").ok()?;
    let (.., pages) = parse_stat(&text)?;
    Some(pages.saturating_mul(page_size()))
}

/// The most resident memory this process has held, in bytes, as the kernel counts it for it (`getrusage`). `None`
/// when the kernel will not say.
pub fn own_peak_rss() -> Option<u64> {
    // SAFETY: `getrusage` only writes the zeroed struct it is given.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `usage` is a writable `rusage` that outlives the call.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        return None;
    }
    // `ru_maxrss` is in kibibytes on Linux.
    u64::try_from(usage.ru_maxrss)
        .ok()
        .filter(|k| *k > 0)
        .map(|k| k.saturating_mul(1024))
}

/// How long the machine has been up, in seconds (`/proc/uptime`).
pub fn uptime_secs() -> Option<f64> {
    uptime_of(&std::fs::read_to_string("/proc/uptime").ok()?)
}

pub fn uptime_of(text: &str) -> Option<f64> {
    text.split_ascii_whitespace().next()?.parse().ok()
}

/// `45 s`, `12 min`, `3 h 5 min`, `2 d 4 h`: how long, in the two largest units that matter.
pub fn elapsed(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs} s"),
        60..=3599 => format!("{} min {} s", secs / 60, secs % 60),
        3600..=86_399 => format!("{} h {} min", secs / 3600, secs % 3600 / 60),
        _ => format!("{} d {} h", secs / 86_400, secs % 86_400 / 3600),
    }
}

// ---------------------------------------------------------------- the host

/// Memory and swap, in bytes (`/proc/meminfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mem {
    pub total: u64,
    /// What a program can still use without swapping (`MemAvailable`).
    pub available: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

/// `/proc/meminfo`'s text as [`Mem`]: each line is `Name:   1234 kB`. `None` when it holds no total.
pub fn parse_meminfo(text: &str) -> Option<Mem> {
    let mut m = Mem::default();
    let mut seen_total = false;
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let kb: u64 = rest
            .split_ascii_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let bytes = kb.saturating_mul(1024);
        match name {
            "MemTotal" => {
                m.total = bytes;
                seen_total = true;
            }
            "MemAvailable" => m.available = bytes,
            "SwapTotal" => m.swap_total = bytes,
            "SwapFree" => m.swap_free = bytes,
            _ => {}
        }
    }
    seen_total.then_some(m)
}

/// `/proc/loadavg`'s three averages, for 1, 5 and 15 minutes.
pub fn parse_loadavg(text: &str) -> Option<[f64; 3]> {
    let mut it = text.split_ascii_whitespace().map(str::parse::<f64>);
    Some([it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?])
}

/// The machine's name for itself, from `/etc/os-release`: `PRETTY_NAME`, else `NAME` and `VERSION`.
pub fn parse_os_release(text: &str) -> Option<String> {
    let get = |key: &str| {
        text.lines().find_map(|l| {
            let v = l.strip_prefix(key)?.strip_prefix('=')?;
            Some(v.trim().trim_matches('"').trim_matches('\'').to_string())
        })
    };
    get("PRETTY_NAME")
        .filter(|s| !s.is_empty())
        .or_else(|| match (get("NAME"), get("VERSION")) {
            (Some(n), Some(v)) => Some(format!("{n} {v}")),
            (Some(n), None) => Some(n),
            _ => None,
        })
}

/// One mounted filesystem, as `/proc/self/mounts` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub device: String,
    pub point: String,
    pub fstype: String,
}

/// A mounts file's field, with the octal escapes the kernel writes in it (`\040` is a space).
fn unescape(field: &str) -> String {
    let mut out = String::new();
    let b = field.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 4 <= b.len()
            && b[i + 1..i + 4].iter().all(|d| (b'0'..=b'7').contains(d))
        {
            let n = u32::from(b[i + 1] - b'0') * 64
                + u32::from(b[i + 2] - b'0') * 8
                + u32::from(b[i + 3] - b'0');
            out.push(char::from_u32(n).unwrap_or('?'));
            i += 4;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

/// `/proc/self/mounts`'s text as mounts, in the order given.
pub fn parse_mounts(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split_ascii_whitespace();
            let (device, point, fstype) = (f.next()?, f.next()?, f.next()?);
            Some(Mount {
                device: unescape(device),
                point: unescape(point),
                fstype: fstype.to_string(),
            })
        })
        .collect()
}

/// The filesystems that are disks, or stand for one: what `df` lists besides memory-backed and kernel ones. A
/// WSL machine's `/mnt/c` is a `9p` mount and is one.
pub fn is_disk(fstype: &str) -> bool {
    matches!(
        fstype,
        "ext2"
            | "ext3"
            | "ext4"
            | "xfs"
            | "btrfs"
            | "zfs"
            | "f2fs"
            | "jfs"
            | "reiserfs"
            | "vfat"
            | "exfat"
            | "ntfs"
            | "ntfs3"
            | "fuseblk"
            | "nfs"
            | "nfs4"
            | "cifs"
            | "smb3"
            | "9p"
            | "virtiofs"
            | "overlay"
    )
}

/// A disk and its space, or why its space is not known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    pub mount: Mount,
    pub space: Result<Space, String>,
}

/// What a read of the disks found: the ones it asked, and how many there were.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Disks {
    /// One a device (its shortest mount point), at most the limit given.
    pub shown: Vec<Disk>,
    /// How many distinct disks the mounts held, before that limit.
    pub found: usize,
}

/// Why a probe of a filesystem's space gave none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoSpace {
    /// The kernel said so: the path is not there, or it is not allowed.
    Failed(String),
    /// It did not answer in the time given: a stale network mount blocks `statvfs` for good.
    Slow,
    /// Too many earlier probes are still waiting on such a mount: none was started.
    Backlog,
}

impl std::fmt::Display for NoSpace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoSpace::Failed(e) => f.write_str(e),
            NoSpace::Slow => f.write_str("it did not answer in time"),
            NoSpace::Backlog => {
                f.write_str("earlier reads of disks that did not answer are still waiting")
            }
        }
    }
}

/// The probes alive: each is a thread, and a stale mount holds it for good. A probe's place is reserved before its thread
/// is started and given back only when the thread has returned, whether or not anyone still waits for it, so past
/// [`LIVE_MAX`] none starts, at once, whoever asks and however many ask together. A hung mount costs this many threads
/// and no more, and no tool worker is ever held by one.
static LIVE: AtomicUsize = AtomicUsize::new(0);
/// Room for two `host.info` calls at once, each with its 30 disks, and a few more.
pub const LIVE_MAX: usize = 64;

/// How many probes are alive: asked, and their threads not yet returned.
pub fn live_probes() -> usize {
    LIVE.load(Ordering::SeqCst)
}

/// A probe's place, given back when its thread drops it (also if the question panics).
struct Place;

impl Drop for Place {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One question put to the kernel on a thread of its own, answered or given up on.
pub struct Probe<T> {
    rx: std::sync::mpsc::Receiver<std::io::Result<T>>,
}

impl<T: Send + 'static> Probe<T> {
    /// Start `ask` on its own thread, unless [`LIVE_MAX`] probes are alive: the place is taken first, atomically.
    pub fn start(
        ask: impl FnOnce() -> std::io::Result<T> + Send + 'static,
    ) -> Result<Self, NoSpace> {
        LIVE.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
            (n < LIVE_MAX).then_some(n + 1)
        })
        .map_err(|_| NoSpace::Backlog)?;
        let place = Place;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("probe".into())
            .spawn(move || {
                let _place = place;
                let _ = tx.send(ask());
            })
            // The closure, and the place in it, is dropped when the thread could not be started.
            .map_err(|e| NoSpace::Failed(clean(&e.to_string())))?;
        Ok(Self { rx })
    }

    /// Its answer, waiting at most `wait` for it. A probe not answered in time is given up on: its thread keeps its
    /// place until it returns.
    pub fn finish(self, wait: Duration) -> Result<T, NoSpace> {
        match self.rx.recv_timeout(wait) {
            Ok(r) => r.map_err(|e| NoSpace::Failed(clean(&e.to_string()))),
            Err(_) => Err(NoSpace::Slow),
        }
    }
}

/// How long a disk's space is waited for.
pub const SPACE_WAIT: Duration = Duration::from_secs(2);

/// [`space`] of `path` asked on a probe of its own, given `wait` to answer.
pub fn space_within(path: &Path, wait: Duration) -> Result<Space, NoSpace> {
    let point = path.to_path_buf();
    Probe::start(move || space(&point))?.finish(wait)
}

/// The space of each disk among `mounts`, one device once (its shortest mount point), at most `limit` of them, each
/// asked on a probe of its own (all at once) and given `wait` to answer in all: a stale network mount blocks
/// `statvfs` for good, and the call must not. How many disks there were is said too, so a cut is never silent.
pub fn disks(mounts: &[Mount], limit: usize, wait: Duration) -> Disks {
    let mut chosen: Vec<&Mount> = Vec::new();
    for m in mounts.iter().filter(|m| is_disk(&m.fstype)) {
        match chosen
            .iter()
            .position(|c| c.device == m.device && c.fstype == m.fstype)
        {
            Some(i) if chosen[i].point.len() > m.point.len() => chosen[i] = m,
            Some(_) => {}
            None => chosen.push(m),
        }
    }
    let found = chosen.len();
    chosen.truncate(limit);
    let asked: Vec<_> = chosen
        .iter()
        .map(|m| {
            let point = std::path::PathBuf::from(&m.point);
            (m, Probe::start(move || space(&point)))
        })
        .collect();
    let deadline = std::time::Instant::now() + wait;
    let shown = asked
        .into_iter()
        .map(|(m, probe)| {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            Disk {
                mount: (*m).clone(),
                space: probe
                    .and_then(|p| p.finish(left))
                    .map_err(|e| e.to_string()),
            }
        })
        .collect();
    Disks { shown, found }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Wait until every probe thread has returned and given its place back.
    fn settle() {
        for _ in 0..300 {
            if live_probes() == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn sizes_and_counts_read_the_way_a_person_says_them() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(812), "812 B");
        assert_eq!(size(1024), "1.0 KB");
        assert_eq!(size(1536), "1.5 KB");
        assert_eq!(size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(size(217 * 1024 * 1024 * 1024), "217.0 GB");
        assert_eq!(size(3 * 1024 * 1024 * 1024 * 1024), "3.0 TB");
        assert_eq!(
            size(u64::MAX).split(' ').nth(1),
            Some("TB"),
            "no unit past TB"
        );
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_204), "1,204");
        assert_eq!(grouped(12_345_678), "12,345,678");
        assert_eq!(count(1, "file", "files"), "1 file");
        assert_eq!(count(1_000, "file", "files"), "1,000 files");
    }

    #[test]
    fn a_moment_is_said_in_utc_and_by_its_age() {
        assert_eq!(utc(0), "1970-01-01 00:00:00Z");
        assert_eq!(utc(1_796_487_121), "2026-12-05 16:12:01Z");
        assert_eq!(utc(-1), "1969-12-31 23:59:59Z");
        let now = 1_796_487_121;
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(now, now - 42), "42 s ago");
        assert_eq!(ago(now, now - 180), "3 min ago");
        assert_eq!(ago(now, now - 5 * 3600 - 7), "5 h ago");
        assert_eq!(ago(now, now - 12 * 86_400), "12 days ago");
        assert_eq!(ago(now, now + 600), "in the future");
    }

    #[test]
    fn a_control_character_never_reaches_a_line() {
        assert_eq!(clean("a\nb\u{1b}[31mc\td"), "a b [31mc d");
        assert_eq!(clean("plain, with ünïcode"), "plain, with ünïcode");
    }

    #[test]
    fn the_space_of_a_path_is_read_and_a_missing_one_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let s = space(d.path()).unwrap();
        assert!(s.total > 0 && s.free <= s.total, "{s:?}");
        assert!(space(&d.path().join("absent")).is_err());
    }

    /// A real `stat` line's fields, counted as proc(5) numbers them, and a name with spaces and parentheses.
    #[test]
    fn a_stat_line_is_read_from_its_last_parenthesis() {
        let line = "1234 (cargo) S 1 1234 1234 0 -1 4194560 100 0 0 0 5 3 0 0 20 0 4 0 987654 123456789 4321 18446744073709551615 1 1 0";
        assert_eq!(
            parse_stat(line),
            Some((1234, "cargo".to_string(), 'S', 1, 987_654, 4321))
        );
        let odd = "77 (my (odd) name) R 5 77 77 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 55 1000 9 0";
        let (pid, comm, state, ppid, start, rss) = parse_stat(odd).unwrap();
        assert_eq!(
            (pid, comm.as_str(), state, ppid, start, rss),
            (77, "my (odd) name", 'R', 5, 55, 9)
        );
        for bad in ["", "garbage", "12 (x)", "12 (x) S", "x (y) S 1 2 3"] {
            assert_eq!(parse_stat(bad), None, "{bad:?}");
        }
        // A negative resident count (a kernel thread) is none.
        let kt = "2 (kthreadd) S 0 0 0 0 -1 2129984 0 0 0 0 0 0 0 0 20 0 1 0 3 0 -1 0";
        assert_eq!(parse_stat(kt).map(|r| r.5), Some(0));
    }

    #[test]
    fn a_command_line_is_nul_separated_and_read_lossily() {
        assert_eq!(
            parse_cmdline(b"cargo\0test\0--workspace\0"),
            ["cargo", "test", "--workspace"]
        );
        assert!(parse_cmdline(b"").is_empty() && parse_cmdline(b"\0").is_empty());
        assert_eq!(parse_cmdline(b"a\0\0b\0"), ["a", "", "b"]);
        assert_eq!(parse_cmdline(b"x\xff\0"), ["x\u{fffd}"]);
        assert_eq!(parse_cmdline(b"no-trailing-nul"), ["no-trailing-nul"]);
    }

    /// A copy of `/proc` with two processes, a decoy that is not one, and an `environ` in each: a readable file
    /// with a canary in one, a FIFO in the other (a reader that opened it would wait for a writer). Nothing of
    /// either is read, and the listing comes back at once.
    #[test]
    fn the_processes_are_read_from_stat_and_cmdline_alone() {
        use std::os::unix::ffi::OsStrExt;
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let line = |pid: u32, comm: &str| {
            format!(
                "{pid} ({comm}) S 1 {pid} {pid} 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {} 1000 {} 0",
                pid * 10,
                pid + 5
            )
        };
        for (pid, comm, args) in [
            (102u32, "worker", "worker\0--token\0abc\0"),
            (101, "init", "/sbin/init\0"),
        ] {
            let p = root.join(pid.to_string());
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("stat"), line(pid, comm)).unwrap();
            std::fs::write(p.join("cmdline"), args).unwrap();
        }
        std::fs::write(
            root.join("101/environ"),
            "SECRET_TOKEN=ENVIRON-CANARY-0001\0",
        )
        .unwrap();
        let fifo = root.join("102/environ");
        let c = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        std::fs::create_dir_all(root.join("self")).unwrap();
        std::fs::write(root.join("uptime"), "1.0 1.0\n").unwrap();
        let base = root.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(processes_in(&base, 100));
        });
        let got = match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(g) => g,
            Err(_) => {
                drop(std::fs::OpenOptions::new().write(true).open(&fifo));
                panic!("the listing waited on a FIFO");
            }
        };
        assert!(!got.capped);
        let pids: Vec<u32> = got.rows.iter().map(|p| p.pid).collect();
        assert_eq!(
            pids,
            [101, 102],
            "by pid, and `self` and `uptime` are no process"
        );
        assert_eq!(got.rows[1].args, ["worker", "--token", "abc"]);
        assert_eq!(got.rows[0].program(), "init");
        assert_eq!(
            (got.rows[0].rss_pages, got.rows[0].start_ticks),
            (106, 1010)
        );
        assert!(!format!("{got:?}").contains("ENVIRON-CANARY"));
    }

    /// The scan stops at `max`, and says so.
    #[test]
    fn a_scan_stops_at_its_limit_and_says_so() {
        let d = tempfile::tempdir().unwrap();
        for pid in 1..=5u32 {
            let p = d.path().join(pid.to_string());
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(
                p.join("stat"),
                format!("{pid} (p) S 0 0 0 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 1 1 1 0"),
            )
            .unwrap();
        }
        let got = processes_in(d.path(), 3);
        assert_eq!((got.rows.len(), got.capped), (3, true));
        assert_eq!(got.rows[2].pid, 3);
        let got = processes_in(d.path(), 5);
        assert_eq!((got.rows.len(), got.capped), (5, false));
        // A kernel thread has no command line: its program is its name.
        assert_eq!(got.rows[0].program(), "p");
    }

    /// This test's own process is in the real listing, with its name and arguments.
    #[test]
    fn the_real_listing_holds_this_process() {
        let me = std::process::id();
        let all = processes(100_000);
        let mine = all
            .rows
            .iter()
            .find(|p| p.pid == me)
            .expect("this process is listed");
        assert!(
            !mine.comm.is_empty() && !mine.args.is_empty() && mine.rss_pages > 0,
            "{mine:?}"
        );
        assert!(clock_ticks() >= 1 && page_size() >= 4096);
        assert!(uptime_secs().is_some_and(|u| u > 0.0));
    }

    #[test]
    fn a_duration_is_said_in_its_two_largest_units() {
        assert_eq!(elapsed(0), "0 s");
        assert_eq!(elapsed(45), "45 s");
        assert_eq!(elapsed(125), "2 min 5 s");
        assert_eq!(elapsed(3 * 3600 + 5 * 60 + 9), "3 h 5 min");
        assert_eq!(elapsed(2 * 86_400 + 4 * 3600 + 59), "2 d 4 h");
        assert_eq!(uptime_of("12345.67 54321.00\n"), Some(12345.67));
        assert_eq!(uptime_of(""), None);
    }

    /// This process's own memory is read from its own `stat` and its resource usage: both are something, and the
    /// most it has held is not less than a fraction of what it holds.
    #[test]
    fn this_process_reports_its_own_memory() {
        let held = vec![7u8; 8 << 20];
        let now = own_rss().expect("this process's stat");
        let peak = own_peak_rss().expect("this process's usage");
        assert!(now >= 8 << 20, "{now}");
        assert!(peak >= now / 2, "{peak} of {now}");
        assert_eq!(held[0], 7);
    }

    /// A probe that never returns is given up on after its time and keeps its place until its thread returns; at most
    /// `LIVE_MAX` are alive at once, however they are asked (a batch started before any is finished, as `host.info`
    /// does, as much as one at a time), so a hung mount costs a bounded number of threads and no worker, a call past
    /// the bound answers at once, and when the threads return the places are free and probes start again.
    #[test]
    fn a_probe_that_never_returns_is_bounded() {
        use std::sync::atomic::AtomicBool;
        let release = Arc::new(AtomicBool::new(false));
        let stuck = || {
            let r = release.clone();
            Probe::start(move || {
                while !r.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(Space { total: 1, free: 1 })
            })
        };
        assert_eq!(live_probes(), 0);
        // A batch, started before any is finished: it fills the places and no more.
        let (mut started, mut refused) = (Vec::new(), 0);
        for _ in 0..LIVE_MAX + 20 {
            match stuck() {
                Ok(p) => started.push(p),
                Err(NoSpace::Backlog) => refused += 1,
                Err(e) => panic!("{e}"),
            }
        }
        assert_eq!((started.len(), refused), (LIVE_MAX, 20));
        assert_eq!(live_probes(), LIVE_MAX);
        // Given up on, they keep their places: the count does not fall until their threads return.
        let t0 = std::time::Instant::now();
        for p in started {
            assert_eq!(p.finish(Duration::from_millis(1)), Err(NoSpace::Slow));
        }
        assert_eq!(live_probes(), LIVE_MAX);
        // Past the bound nothing starts, and a call is at once, with the words that say why.
        assert_eq!(
            space_within(Path::new("/"), Duration::from_secs(30)),
            Err(NoSpace::Backlog)
        );
        let many: Vec<Mount> = (0..3)
            .map(|i| Mount {
                device: format!("/dev/b{i}"),
                point: "/".into(),
                fstype: "ext4".into(),
            })
            .collect();
        let got = disks(&many, 30, Duration::from_secs(30));
        assert!(
            got.shown.iter().all(|d| d.space
                == Err("earlier reads of disks that did not answer are still waiting".to_string())),
            "{got:?}"
        );
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
        assert_eq!(live_probes(), LIVE_MAX, "refused probes add no thread");
        // They return: every place is free, and a probe starts and answers.
        release.store(true, Ordering::SeqCst);
        settle();
        assert_eq!(live_probes(), 0);
        assert!(space_within(Path::new("/"), Duration::from_secs(10)).is_ok());
    }

    /// Callers that ask together share the bound too: threads of several callers started at once never pass it.
    #[test]
    fn callers_asking_together_share_the_bound() {
        use std::sync::atomic::AtomicBool;
        let release = Arc::new(AtomicBool::new(false));
        let callers: Vec<_> = (0..8)
            .map(|_| {
                let release = release.clone();
                std::thread::spawn(move || {
                    let mut got = Vec::new();
                    for _ in 0..16 {
                        let r = release.clone();
                        if let Ok(p) = Probe::start(move || {
                            while !r.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(Space { total: 1, free: 1 })
                        }) {
                            got.push(p);
                        }
                    }
                    got.len()
                })
            })
            .collect();
        let started: usize = callers.into_iter().map(|c| c.join().unwrap()).sum();
        assert_eq!(started, LIVE_MAX, "128 asked, and only the bound started");
        assert_eq!(live_probes(), LIVE_MAX);
        release.store(true, Ordering::SeqCst);
        settle();
        assert_eq!(live_probes(), 0);
    }

    /// A probe that answers in time is counted as nothing, and a refusal by the kernel is its words, cleaned.
    #[test]
    fn a_probe_that_answers_is_not_stuck_and_its_failure_is_one_line() {
        let p = Probe::start(|| Ok(7u32)).unwrap();
        assert_eq!(p.finish(Duration::from_secs(5)), Ok(7));
        let p =
            Probe::<u32>::start(|| Err(std::io::Error::other("no such\nmount\u{1b}[31m"))).unwrap();
        let Err(NoSpace::Failed(why)) = p.finish(Duration::from_secs(5)) else {
            panic!("a failure");
        };
        assert!(!why.chars().any(char::is_control), "{why:?}");
        settle();
        assert_eq!(live_probes(), 0);
        assert_eq!(
            space_within(Path::new("/definitely/not/here"), Duration::from_secs(5))
                .map_err(|e| matches!(e, NoSpace::Failed(_))),
            Err(true)
        );
    }

    /// No code in this file opens a process's environment: no reader names it, and the only files joined onto a
    /// process's directory are `stat` and `cmdline`. (Comments may say what is never read.)
    #[test]
    fn no_reader_opens_a_processs_environment() {
        let src = include_str!("sys.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        let live: String = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !live.contains("environ"),
            "a reader names a process's environment"
        );
        assert!(
            !live.contains("env::vars"),
            "a reader reads this process's environment"
        );
        let joined: Vec<&str> = live
            .match_indices(".join(\"")
            .map(|(i, _)| {
                let rest = &live[i + 7..];
                &rest[..rest.find('"').unwrap()]
            })
            .collect();
        for j in &joined {
            assert!(
                ["stat", "cmdline"].contains(j),
                "a file joined onto a process's directory: {j}"
            );
        }
        assert!(joined.contains(&"stat") && joined.contains(&"cmdline"));
    }

    #[test]
    fn memory_and_load_are_read_from_their_files() {
        let meminfo = "MemTotal:       16384000 kB\nMemFree:         1000000 kB\nMemAvailable:    8192000 kB\nSwapTotal:       4096000 kB\nSwapFree:        2048000 kB\n";
        let m = parse_meminfo(meminfo).unwrap();
        assert_eq!(
            (m.total, m.available, m.swap_total, m.swap_free),
            (
                16_384_000 * 1024,
                8_192_000 * 1024,
                4_096_000 * 1024,
                2_048_000 * 1024
            )
        );
        assert_eq!(
            parse_meminfo("MemFree: 1 kB\n"),
            None,
            "no total, no answer"
        );
        assert_eq!(
            parse_loadavg("0.52 0.58 0.59 1/602 12345\n"),
            Some([0.52, 0.58, 0.59])
        );
        assert_eq!(parse_loadavg("x y z"), None);
        assert_eq!(parse_loadavg(""), None);
        assert!(parse_meminfo(&std::fs::read_to_string("/proc/meminfo").unwrap()).is_some());
    }

    #[test]
    fn the_os_is_named_by_its_release_file() {
        assert_eq!(
            parse_os_release("NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.3 LTS\"\nID=ubuntu\n")
                .as_deref(),
            Some("Ubuntu 24.04.3 LTS")
        );
        assert_eq!(
            parse_os_release("NAME='Alpine Linux'\nVERSION=3.20\n").as_deref(),
            Some("Alpine Linux 3.20")
        );
        assert_eq!(parse_os_release("NAME=Arch\n").as_deref(), Some("Arch"));
        assert_eq!(parse_os_release("ID=x\n"), None);
        assert_eq!(parse_os_release(""), None);
    }

    /// The kernel writes a space, a tab, a newline and a backslash in a mounts file as octal escapes.
    #[test]
    fn mounts_are_read_with_their_escapes_and_only_disks_are_disks() {
        let text = "/dev/sdd / ext4 rw,relatime 0 0\nC:\\134 /mnt/c 9p rw 0 0\n/dev/sda1 /mnt/my\\040disk vfat rw 0 0\nproc /proc proc rw 0 0\ntmpfs /run tmpfs rw 0 0\nbad\n";
        let m = parse_mounts(text);
        assert_eq!(m.len(), 5, "a line with too few fields is no mount");
        assert_eq!(
            (
                m[0].device.as_str(),
                m[0].point.as_str(),
                m[0].fstype.as_str()
            ),
            ("/dev/sdd", "/", "ext4")
        );
        assert_eq!(
            (m[1].device.as_str(), m[1].point.as_str()),
            ("C:\\", "/mnt/c")
        );
        assert_eq!(m[2].point, "/mnt/my disk");
        let disks: Vec<&str> = m
            .iter()
            .filter(|m| is_disk(&m.fstype))
            .map(|m| m.point.as_str())
            .collect();
        assert_eq!(disks, ["/", "/mnt/c", "/mnt/my disk"]);
        for pseudo in [
            "proc",
            "sysfs",
            "tmpfs",
            "devtmpfs",
            "cgroup2",
            "devpts",
            "securityfs",
            "autofs",
            "fuse.portal",
        ] {
            assert!(!is_disk(pseudo), "{pseudo}");
        }
        for real in [
            "ext4", "xfs", "btrfs", "9p", "overlay", "vfat", "nfs4", "ntfs3",
        ] {
            assert!(is_disk(real), "{real}");
        }
        assert_eq!(unescape("a\\012b\\"), "a\nb\\", "a lone backslash stays");
    }

    /// One disk a device (its shortest mount point), at most `limit`, each with its space or why not.
    #[test]
    fn disks_are_one_a_device_with_their_space_or_why_not() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("a/b"));
        std::fs::create_dir_all(&b).unwrap();
        let mount = |dev: &str, p: &std::path::Path, t: &str| Mount {
            device: dev.into(),
            point: p.to_string_lossy().into_owned(),
            fstype: t.into(),
        };
        let mounts = [
            mount("/dev/one", &b, "ext4"),
            mount("/dev/one", &a, "ext4"),
            mount("tmpfs", d.path(), "tmpfs"),
            mount("/dev/two", &d.path().join("not-there"), "xfs"),
        ];
        let got = disks(&mounts, 10, std::time::Duration::from_secs(5));
        assert_eq!((got.found, got.shown.len()), (2, 2), "{got:?}");
        let got = got.shown;
        assert_eq!(
            got[0].mount.point,
            a.to_string_lossy(),
            "the shortest mount point of a device"
        );
        let s = got[0].space.as_ref().unwrap();
        assert!(s.total > 0 && s.free <= s.total);
        assert!(
            got[1].space.is_err(),
            "a mount point that is not there has no space to read"
        );
        // A cut is said: one shown of the two there are.
        let one = disks(&mounts, 1, std::time::Duration::from_secs(5));
        assert_eq!((one.shown.len(), one.found), (1, 2));
        // And the cap's own case: 31 distinct devices, 30 shown, 31 found.
        let many: Vec<Mount> = (0..31)
            .map(|i| mount(&format!("/dev/n{i}"), d.path(), "ext4"))
            .collect();
        let cut = disks(&many, 30, std::time::Duration::from_secs(5));
        assert_eq!((cut.shown.len(), cut.found), (30, 31));
        // The machine's own mounts: at least one disk answers.
        let real = parse_mounts(&std::fs::read_to_string("/proc/self/mounts").unwrap());
        assert!(disks(&real, 30, std::time::Duration::from_secs(5))
            .shown
            .iter()
            .any(|d| d.space.is_ok()));
    }
}

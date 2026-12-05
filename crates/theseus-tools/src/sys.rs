//! What the machine says of itself, for the tools that report it: `fs.stat`'s free space and times, how sizes,
//! counts and moments are worded, and the processes `proc.list` lists. Small and total: a field the machine will
//! not give is an error the caller words, never a panic and never a guess.
//!
//! **Nothing here reads a process's environment.** A process is read through `stat` and `cmdline` and no other
//! file of it (`processes_in`), and `tests::no_reader_opens_a_processs_environment` holds this file's source to that.

use std::path::Path;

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

#[cfg(test)]
mod tests {
    use super::*;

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
}

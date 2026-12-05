//! What the machine says of itself, for the tools that report it: `fs.stat`'s free space and times, and how
//! sizes, counts and moments are worded. Small and total: a field the machine will not give is an error the caller
//! words, never a panic and never a guess.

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
}

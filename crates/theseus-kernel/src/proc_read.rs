//! One file of a process's `/proc` directory, read so that what could not be told is kept apart from what is
//! gone: a reader that takes a refused or failed read for an exit forgets a job that still runs.

use std::io::{self, ErrorKind};
use std::os::unix::fs::MetadataExt;

/// What a read of `/proc/<pid>/<file>` told.
#[derive(Debug)]
pub enum Read {
    Bytes(Vec<u8>),
    /// No process has the pid.
    Gone,
    /// The read is refused, and the process is another user's.
    Others,
    /// It could not be told.
    Failed(io::Error),
}

/// Read `/proc/<pid>/<file>`.
pub fn read(pid: u32, file: &str) -> Read {
    told(std::fs::read(format!("/proc/{pid}/{file}")), || {
        Ok(std::fs::metadata(format!("/proc/{pid}"))?.uid())
    })
}

/// [`read`]'s rule, over what the read gave and whose the process is.
fn told(read: io::Result<Vec<u8>>, owner: impl FnOnce() -> io::Result<u32>) -> Read {
    let gone = |e: &io::Error| matches!(e.raw_os_error(), Some(libc::ENOENT | libc::ESRCH));
    match read {
        Ok(b) => Read::Bytes(b),
        Err(e) if gone(&e) => Read::Gone,
        Err(e) if e.kind() == ErrorKind::PermissionDenied => match owner() {
            // SAFETY: geteuid cannot fail.
            Ok(uid) if uid != unsafe { libc::geteuid() } => Read::Others,
            Err(o) if gone(&o) => Read::Gone,
            _ => Read::Failed(e),
        },
        Err(e) => Read::Failed(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a process that is not there reads as gone: a refusal is another user's when its owner says so, and
    /// a refusal whose owner could not be read, like any other error, could not be told.
    #[test]
    fn a_read_that_fails_is_never_an_exit() {
        let err = io::Error::from_raw_os_error;
        // SAFETY: geteuid cannot fail.
        let me = unsafe { libc::geteuid() };
        let of = |code, owner: io::Result<u32>| told(Err(err(code)), || owner);
        assert!(matches!(of(libc::ENOENT, Ok(me)), Read::Gone));
        assert!(matches!(of(libc::ESRCH, Ok(me)), Read::Gone));
        assert!(matches!(of(libc::EACCES, Ok(me + 1)), Read::Others));
        assert!(matches!(
            of(libc::EACCES, Err(err(libc::ENOENT))),
            Read::Gone
        ));
        for owner in [Ok(me), Err(err(libc::EACCES)), Err(err(libc::EIO))] {
            assert!(matches!(of(libc::EACCES, owner), Read::Failed(_)));
        }
        assert!(matches!(of(libc::EIO, Ok(me)), Read::Failed(_)));
        assert!(matches!(of(libc::EMFILE, Ok(me)), Read::Failed(_)));
    }
}

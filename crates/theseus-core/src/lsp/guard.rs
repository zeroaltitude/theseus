//! The machine's floor for every server (issue 142, line 2). rust-analyzer on this repository holds
//! 7 to 9 GB, and its own `cargo check` took its processes to 16-19 GB (build 266's measurement,
//! `docs/design/code-intelligence.md`); beside a self build's ~9 GB compile on the owner's 23 GB
//! machine that is swap. So, with no setting needed:
//!
//! - **A watch while any server is up.** Every [`LOOK`], `MemAvailable` from `/proc/meminfo`.
//!   Under `[lsp] min_available_mb` (4096 by default; 0 turns the guard off) the largest server,
//!   by the resident memory of its process and every process below it, is stopped (`lsp.stopped`,
//!   why `memory`), one per look, with one plain line: "rust-analyzer on <root> was stopped: the
//!   machine had N MB available, under [lsp] min_available_mb = M". The next result of an edit or
//!   a code tool on that root says the same line, once.
//! - **No heavy start under the floor.** A heavy server's start (rust-analyzer, the operator's
//!   own) is refused while the machine is under it, with the same numbers: "... was not started:
//!   ...". A light one (tens of MB) still starts.
//! - **Its own cap, said.** A server that ends unasked with Rust's "memory allocation of N bytes
//!   failed" at the tail of its log reached `[lsp] memory_mb` (RLIMIT_DATA): its `lsp.failed` and
//!   the next result on that root say "<server> on <root> was stopped: it reached its memory cap,
//!   [lsp] memory_mb = N", not a bare crash.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

use super::{lock, Board, Key, Live};

/// How often the watch reads the machine's available memory.
pub const LOOK: Duration = Duration::from_secs(3);

/// What the machine has available, in MiB; none when it cannot be read.
pub type Reader = Arc<dyn Fn() -> Option<u64> + Send + Sync>;

/// `MemAvailable` from the text of `/proc/meminfo`, in MiB.
pub fn available_mb(meminfo: &str) -> Option<u64> {
    meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))
        .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        .map(|kib| kib / 1024)
}

/// The host's reading. A unit test's board reads none unless the test sets one
/// ([`Board::set_meminfo`]), so a busy test machine stops no test's server.
pub(super) fn host() -> Reader {
    if cfg!(test) {
        return Arc::new(|| None);
    }
    Arc::new(|| available_mb(&std::fs::read_to_string("/proc/meminfo").ok()?))
}

fn vm_rss_kib(pid: u32) -> Option<u64> {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
}

/// The resident memory of `pid` and every live process below it, in KiB: a server's cargo,
/// rustc and proc-macro server, and in L1 the init and the server under the role.
pub fn tree_rss_kib(pid: u32) -> u64 {
    std::iter::once(pid)
        .chain(
            theseus_kernel::tree::descendants(pid)
                .into_iter()
                .map(|p| p.pid),
        )
        .filter_map(vm_rss_kib)
        .sum()
}

/// The last 8 KiB of a server's log.
fn log_tail(log: &Path) -> String {
    let Ok(mut f) = std::fs::File::open(log) else {
        return String::new();
    };
    let len = f.metadata().map_or(0, |m| m.len());
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(8 * 1024)));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Whether a log's tail is Rust's allocation failure, which RLIMIT_DATA causes.
pub fn reached_cap(tail: &str) -> bool {
    tail.lines()
        .any(|l| l.contains("memory allocation of") && l.contains("failed"))
}

impl Board {
    /// A test's reading of the machine, and how often the watch looks.
    pub fn set_meminfo(&self, read: Reader, every: Duration) {
        *lock(&self.meminfo) = (read, every);
    }

    /// The machine's available MiB when it is under `[lsp] min_available_mb`.
    fn short(&self) -> Option<u64> {
        if self.min_available_mb == 0 {
            return None;
        }
        let read = lock(&self.meminfo).0.clone();
        read().filter(|mb| *mb < self.min_available_mb)
    }

    /// Why a start of `server` on `root` is refused: a heavy server while the machine is under
    /// its floor.
    pub(super) fn floor_refuses(&self, server: &str, root: &Path) -> Option<String> {
        if !self.heavy(server) {
            return None;
        }
        self.short().map(|mb| {
            format!(
                "{server} on {} was not started: the machine had {mb} MB available, under [lsp] \
                 min_available_mb = {}",
                root.display(),
                self.min_available_mb
            )
        })
    }

    /// The watch, once a server is up, if it is not running and the guard is on.
    pub(super) fn watch_memory(self: &Arc<Self>) {
        if self.min_available_mb == 0 || self.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        tokio::spawn(watch(Arc::downgrade(self)));
    }

    /// The largest server stopped, the machine having `mb` MiB available.
    pub(super) async fn stop_largest(&self, mb: u64) {
        let pick = self
            .up()
            .into_iter()
            .max_by_key(|l| (l.pid.map_or(0, tree_rss_kib), self.heavy(l.server())));
        let Some(l) = pick else { return };
        let line = format!(
            "{} on {} was stopped: the machine had {mb} MB available, under [lsp] \
             min_available_mb = {}",
            l.server(),
            l.root().display(),
            self.min_available_mb
        );
        self.note(&l.key, &line);
        self.stop_said(&l, "memory", Some(&line)).await;
    }

    /// A plain line for the next result on `key`'s root.
    pub(super) fn note(&self, key: &Key, line: &str) {
        lock(&self.notes).insert(key.clone(), line.to_string());
    }

    /// The plain lines kept for the roots of `paths`' servers, each taken once.
    pub(super) fn notes_for(&self, paths: &[PathBuf]) -> Vec<String> {
        let mut out = Vec::new();
        for p in paths {
            let Ok((spec, root)) = self.server_for(p) else {
                continue;
            };
            if let Some(n) = lock(&self.notes).remove(&(spec.name, root)) {
                out.push(n);
            }
        }
        out
    }

    /// The plain line of a server that ended at its own memory cap, read from its log.
    pub(super) fn cap_line(&self, l: &Live) -> Option<String> {
        reached_cap(&log_tail(&l.log)).then(|| {
            format!(
                "{} on {} was stopped: it reached its memory cap, [lsp] memory_mb = {}",
                l.server(),
                l.root().display(),
                self.memory_bytes >> 20
            )
        })
    }
}

/// While any server is up: a look every [`LOOK`] (or a test's), and the largest server stopped
/// under the floor. It ends when none is up, or the daemon stops.
async fn watch(board: Weak<Board>) {
    loop {
        let every = match board.upgrade() {
            Some(b) => lock(&b.meminfo).1,
            None => return,
        };
        tokio::time::sleep(every).await;
        let Some(b) = board.upgrade() else { return };
        if b.stopping.load(Ordering::SeqCst) {
            return;
        }
        if b.up().is_empty() {
            b.watching.store(false, Ordering::SeqCst);
            // A server put up since the look above runs the watch again, here or at its start.
            if b.up().is_empty() || b.watching.swap(true, Ordering::SeqCst) {
                return;
            }
            continue;
        }
        if let Some(mb) = b.short() {
            b.stop_largest(mb).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_available_memory_and_the_caps_line_are_read() {
        let info =
            "MemTotal:       23000000 kB\nMemFree:          100 kB\nMemAvailable:    3145728 kB\n";
        assert_eq!(available_mb(info), Some(3072));
        assert_eq!(available_mb("MemTotal: 1 kB\n"), None);
        assert!(reached_cap(
            "boot\nmemory allocation of 1048576 bytes failed\nAborted\n"
        ));
        assert!(!reached_cap("a panic: index out of bounds\n"));
        // This process and its own resident memory, at least.
        assert!(tree_rss_kib(std::process::id()) > 0);
    }
}

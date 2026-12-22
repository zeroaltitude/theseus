//! The root's files, watched for a server that does not watch them itself (`watch` in the config: the extensions). A
//! service serves a checkout that a timer moves to a new commit while no client is attached; without this the server
//! would go on answering from the old text.
//!
//! inotify only says that something moved; what changed is read from the files. After a change, and [`SETTLE`] of
//! quiet, the root is walked (as git sees it: what `.gitignore` names is left out) and compared with the last walk by
//! modification time and size, and the differences are sent. So an overflow, a missed directory or a rename needs no
//! rule of its own. Where inotify cannot be had, the walk runs every [`POLL`].
//!
//! **Folders are said too**, made and removed: ty looks for a module in no folder it was not told of, so a new package
//! was "cannot resolve" until a restart (issue 154, measured). The folders seen are shared ([`Folders`]), so a client's
//! word of a new file, which comes before the walk, says its new folders with it.
//!
//! A server behind a view (`view`) has every file of its checkout watched, since the view is kept by it; what the server
//! is told is still the extensions the file names.

use std::collections::{BTreeMap, HashSet};
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde_json::{json, Value};
use tokio::io::unix::AsyncFd;
use tokio::io::Interest;
use tokio::sync::mpsc;

use crate::config::Config;
use crate::Heard;

/// How long the files must be still before they are walked.
const SETTLE: Duration = Duration::from_millis(300);

/// The longest a run of changes puts the walk off.
const AT_MOST: Duration = Duration::from_secs(5);

/// The walk's period with no inotify.
const POLL: Duration = Duration::from_secs(15);

const MASK: u32 = libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_CLOSE_WRITE
    | libc::IN_ONLYDIR;

/// Every watched file: its modification time and size; and every folder, with neither.
type Seen = BTreeMap<PathBuf, (SystemTime, u64)>;

/// The folders the last walk saw; empty before the first.
pub type Folders = Arc<Mutex<HashSet<PathBuf>>>;

/// Watch `cfg`'s root, when it names extensions, or the whole checkout `top` of a view, until the returned guard drops.
pub(crate) fn start(
    cfg: &Config,
    top: Option<&Path>,
    folders: Folders,
    tx: mpsc::Sender<Heard>,
) -> Option<Watching> {
    if cfg.watch.is_empty() {
        return None;
    }
    let (root, exts) = match top {
        Some(t) => (t.to_path_buf(), None),
        None => (cfg.root.clone(), Some(cfg.watch.clone())),
    };
    Some(Watching(tokio::spawn(watch(root, exts, folders, tx))))
}

/// The watch, ended with this.
pub(crate) struct Watching(tokio::task::JoinHandle<()>);

impl Drop for Watching {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn watch(
    root: PathBuf,
    exts: Option<Vec<String>>,
    folders: Folders,
    tx: mpsc::Sender<Heard>,
) {
    let mut inotify = match Inotify::new() {
        Ok(i) => Some(i),
        Err(e) => {
            eprintln!("theseus-lspd: no inotify ({e}): the root is walked every 15 s");
            None
        }
    };
    let mut seen: Option<Seen> = None;
    loop {
        // The directories first, so a change between the two is seen by one or the other.
        let (r, x) = (root.clone(), exts.clone());
        let Ok((now, dirs)) = tokio::task::spawn_blocking(move || walk(&r, x.as_deref())).await
        else {
            return;
        };
        let new_dirs = match inotify.as_mut().map(|i| i.add(&dirs)) {
            Some(Ok(new)) => new && seen.is_some(),
            Some(Err(e)) => {
                eprintln!(
                    "theseus-lspd: watching the root: {e} (fs.inotify.max_user_watches?): it is walked every 15 s"
                );
                inotify = None;
                false
            }
            None => false,
        };
        *folders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = dirs.iter().cloned().collect();
        if let Some(before) = &seen {
            let changes = changes(before, &now);
            if !changes.is_empty() && tx.send(Heard::Files(changes)).await.is_err() {
                return;
            }
        }
        seen = Some(now);
        // A directory watched only now may have been filled before it was: look once more.
        if new_dirs {
            tokio::time::sleep(SETTLE).await;
            continue;
        }
        match &inotify {
            Some(i) => {
                if i.wait().await.is_err() {
                    inotify = None;
                }
            }
            None => tokio::time::sleep(POLL).await,
        }
    }
}

/// The files with one of `exts` under `root` (all of them for none, hidden ones too), and every directory, as git sees the
/// tree.
fn walk(root: &Path, exts: Option<&[String]>) -> (Seen, Vec<PathBuf>) {
    let mut w = ignore::WalkBuilder::new(root);
    w.hidden(exts.is_some())
        .git_global(false)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git");
    let (mut files, mut dirs) = (Seen::new(), Vec::new());
    for e in w.build().flatten() {
        let Some(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            files.insert(e.path().to_path_buf(), (SystemTime::UNIX_EPOCH, 0));
            dirs.push(e.into_path());
            continue;
        }
        let ext = e.path().extension().and_then(|x| x.to_str());
        let wanted = exts.is_none_or(|all| ext.is_some_and(|x| all.iter().any(|w| w == x)));
        if !(kind.is_file() || exts.is_none() && kind.is_symlink()) || !wanted {
            continue;
        }
        if let Ok(m) = e.metadata() {
            let at = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.insert(e.into_path(), (at, m.len()));
        }
    }
    (files, dirs)
}

/// The changes from `before` to `now`, as LSP numbers them: 1 created, 2 changed, 3 deleted; a folder before what is made
/// in it, and after what goes with it.
fn changes(before: &Seen, now: &Seen) -> Vec<(PathBuf, u8)> {
    let made = now.iter().filter_map(|(p, s)| match before.get(p) {
        None => Some((p.clone(), 1)),
        Some(b) if b != s => Some((p.clone(), 2)),
        Some(_) => None,
    });
    let gone = before.keys().rev().filter(|p| !now.contains_key(*p));
    made.chain(gone.map(|p| (p.clone(), 3))).collect()
}

/// `changes` as `workspace/didChangeWatchedFiles` writes them.
pub(crate) fn written<'a>(changes: impl IntoIterator<Item = &'a (PathBuf, u8)>) -> Vec<Value> {
    changes
        .into_iter()
        .filter_map(|(p, kind)| {
            theseus_lsp::uri::from_path(p).map(|uri| json!({ "uri": uri, "type": kind }))
        })
        .collect()
}

struct Inotify {
    fd: AsyncFd<OwnedFd>,
    watched: HashSet<PathBuf>,
}

impl Inotify {
    fn new() -> std::io::Result<Self> {
        // SAFETY: inotify_init1(2) takes no pointer and returns a new descriptor or -1.
        let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `raw` was just opened, and nothing else owns it.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        // SAFETY: the descriptor is this `AsyncFd`'s alone: it owns it, and nothing closes or replaces it meanwhile.
        let fd = unsafe { AsyncFd::register_with_interest(fd, Interest::READABLE) }
            .map_err(std::io::Error::from)?;
        Ok(Self {
            fd,
            watched: HashSet::new(),
        })
    }

    /// Watch every one of `dirs` that is not watched yet; whether any was new. One that has gone meanwhile is left out:
    /// its parent's change wakes the next walk.
    fn add(&mut self, dirs: &[PathBuf]) -> std::io::Result<bool> {
        // A directory that went and came back under its name has a new watch to be given: the kernel gives the same one
        // for a directory it already watches, so every directory is asked for each time.
        let before = std::mem::take(&mut self.watched);
        let mut new = false;
        for d in dirs {
            let Ok(c) = CString::new(d.as_os_str().as_bytes()) else {
                continue;
            };
            // SAFETY: a live descriptor and a NUL-terminated path that outlives the call.
            let w =
                unsafe { libc::inotify_add_watch(self.fd.get_ref().as_raw_fd(), c.as_ptr(), MASK) };
            if w < 0 {
                let e = std::io::Error::last_os_error();
                match e.raw_os_error() {
                    Some(libc::ENOENT | libc::ENOTDIR | libc::EACCES) => continue,
                    _ => return Err(e),
                }
            }
            new |= !before.contains(d);
            self.watched.insert(d.clone());
        }
        Ok(new)
    }

    /// Something changed, and then nothing for [`SETTLE`] (or changes kept coming for [`AT_MOST`]).
    async fn wait(&self) -> std::io::Result<()> {
        self.drained().await?;
        let deadline = tokio::time::Instant::now() + AT_MOST;
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(SETTLE, self.drained()).await {
                Ok(r) => r?,
                Err(_) => break,
            }
        }
        Ok(())
    }

    /// Wait for events, and read them all: what they say is not needed.
    async fn drained(&self) -> std::io::Result<()> {
        let mut ready = self.fd.readable().await?;
        let mut buf = [0u8; 4096];
        loop {
            // SAFETY: a live descriptor, and a buffer of the length given.
            let n = unsafe {
                libc::read(
                    self.fd.get_ref().as_raw_fd(),
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                )
            };
            if n <= 0 {
                break;
            }
        }
        ready.clear_ready();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_leaves_out_what_git_ignores_and_two_walks_give_the_changes() {
        let d = tempfile::tempdir().unwrap();
        let at = |p: &str| d.path().join(p);
        std::fs::create_dir_all(at("src")).unwrap();
        std::fs::create_dir_all(at("node_modules/x")).unwrap();
        std::fs::write(at(".gitignore"), "node_modules\n").unwrap();
        for f in ["src/a.py", "src/b.py", "src/c.txt", "node_modules/x/d.py"] {
            std::fs::write(at(f), "x\n").unwrap();
        }
        let exts = ["py".to_string()];
        let (before, dirs) = walk(d.path(), Some(&exts));
        assert_eq!(
            before.keys().cloned().collect::<Vec<_>>(),
            [
                d.path().to_path_buf(),
                at("src"),
                at("src/a.py"),
                at("src/b.py")
            ]
        );
        assert!(!dirs.iter().any(|d| d.ends_with("x")), "{dirs:?}");
        std::fs::write(at("src/a.py"), "longer now\n").unwrap();
        std::fs::remove_file(at("src/b.py")).unwrap();
        std::fs::write(at("src/e.py"), "").unwrap();
        std::fs::create_dir(at("new")).unwrap();
        std::fs::write(at("new/f.py"), "").unwrap();
        let (now, _) = walk(d.path(), Some(&exts));
        assert_eq!(
            changes(&before, &now),
            [
                (at("new"), 1),
                (at("new/f.py"), 1),
                (at("src/a.py"), 2),
                (at("src/e.py"), 1),
                (at("src/b.py"), 3)
            ],
            "a new folder is said before its file"
        );
        let back = changes(&now, &before);
        assert_eq!(
            back[2..],
            [(at("src/e.py"), 3), (at("new/f.py"), 3), (at("new"), 3)]
        );
        // For a view: every file, the hidden ones too.
        let (all, _) = walk(d.path(), None);
        assert!(all.contains_key(&at("src/c.txt")) && all.contains_key(&at(".gitignore")));
        assert!(changes(&now, &now).is_empty());
    }
}

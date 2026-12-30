//! The completion spool (§3.16, §6): a directory on the same disk as the WAL
//! where job wrappers write results before any delivery attempt. Startup
//! drains it before accepting events; the reconciler reads it every heartbeat.
//!
//! Layout under the spool dir:
//! - `<correlation_id>.json`        a `Completion`, written tmp+rename
//! - `<correlation_id>.json.tmp`    in flight, locked by its writer until the rename; read at a
//!   start when whole and its writer gone, which finishes the rename (theseus-yxiv)
//! - `pids/<correlation_id>`        the wrapper's pid while it runs
//! - `lingering/<correlation_id>`   the wrapper's pid while it waits, its command done,
//!   for descendants that outlived the command (theseus-6qy)
//! - `results/<correlation_id>.out` captured output the completion's `result_ref` points at
//! - `results/<correlation_id>.detail` what a stopped job's wrapper knew when it ended it (its egress, its sandbox
//!   report), written before the verdict, since a cancelled job writes no completion to carry it
//! - `stops/<correlation_id>`       a cancel's verdict, from the wrapper that stopped the job
//!   (M4 18a): a cancelled job writes it, and no completion
//! - `malformed/`                   files that did not parse, moved aside and surfaced
//!
//! **One sync per completion** (theseus-yxiv). The wrapper syncs the tmp file,
//! renames it, and syncs no directory: on a journalling filesystem (ext4,
//! xfs) a new file's fsync commits the transaction that made its name, so
//! after it the `.tmp` is durable under its own name, and a machine crash can
//! lose only the rename. A start finishes that rename
//! ([`Spool::drain_recovering`]): a `.tmp` whose writer has gone (its lock is
//! free) and that parses as a whole completion is moved into place and
//! drained. One that does not parse was never written whole, so its action
//! stays as it was, unknown at the reconcile, as before. The recovery syncs
//! nothing either: a rename it makes and a crash loses is made again at the
//! next start, and the start takes a completion whose action is settled
//! already as a no-op (`Kernel::startup`).

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::job::WrapperIdentity;
use crate::types::{Completion, CorrelationId, Verdict};

#[derive(Debug, Clone)]
pub struct Spool {
    dir: PathBuf,
}

#[derive(Debug, Default)]
pub struct Drained {
    pub completions: Vec<(PathBuf, Completion)>,
    pub malformed: u64,
    /// Renames a crash cut short, finished by a start's drain (theseus-yxiv).
    pub recovered: u64,
}

/// A completion written and synced under its tmp name, locked until it is
/// renamed into place ([`Synced::publish`]).
pub(crate) struct Synced {
    /// Its lock goes with it.
    _file: File,
    tmp: PathBuf,
    path: PathBuf,
}

impl Synced {
    /// The rename into place.
    pub(crate) fn publish(self) -> Result<PathBuf> {
        fs::rename(&self.tmp, &self.path)?;
        Ok(self.path)
    }
}

/// `fsync`, counted in this crate's tests: a completion's write has a budget
/// of one (theseus-yxiv).
fn sync(f: &File) -> std::io::Result<()> {
    #[cfg(test)]
    SYNCS.with(|n| n.set(n.get() + 1));
    f.sync_all()
}

#[cfg(test)]
thread_local! {
    pub(crate) static SYNCS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl Spool {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        fs::create_dir_all(dir.join("pids"))?;
        fs::create_dir_all(dir.join("argv"))?;
        fs::create_dir_all(dir.join("lingering"))?;
        fs::create_dir_all(dir.join("results"))?;
        fs::create_dir_all(dir.join("stops"))?;
        fs::create_dir_all(dir.join("malformed"))?;
        Ok(Self {
            dir: dir.to_path_buf(),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn completion_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }
    pub fn pid_path(&self, id: &str) -> PathBuf {
        self.dir.join("pids").join(id)
    }
    /// Where a job's argv is kept while it runs: the wrapper reads it from
    /// here, so the job's command is on no command line Theseus owns.
    pub fn argv_path(&self, id: &str) -> PathBuf {
        self.dir.join("argv").join(id)
    }
    /// Job `id`'s argv in the spool at `dir`, which a wrapper reads without opening the spool.
    pub fn read_argv_in(dir: &Path, id: &str) -> Result<Vec<String>> {
        Ok(serde_json::from_slice(&fs::read(
            dir.join("argv").join(id),
        )?)?)
    }
    pub fn result_path(&self, id: &str) -> PathBuf {
        self.dir.join("results").join(format!("{id}.out"))
    }

    /// Where a stopped job's report is: its completion's `detail`, as far as the wrapper knew it.
    fn detail_path(&self, id: &str) -> PathBuf {
        self.dir.join("results").join(format!("{id}.detail"))
    }

    /// What a wrapper that stopped its job knew of it (the completion's `detail`): a stop writes no
    /// completion, and this is how the egress it carried reaches the daemon (theseus-zupk). Tmp and rename,
    /// and written before the verdict, so whoever reads the verdict finds it.
    pub fn write_detail(&self, id: &str, detail: &serde_json::Value) -> Result<()> {
        let tmp = self.dir.join("results").join(format!("{id}.detail.tmp"));
        fs::write(&tmp, serde_json::to_vec(detail)?)?;
        fs::rename(&tmp, self.detail_path(id))?;
        Ok(())
    }

    /// The report a wrapper left for the job it stopped, if it left one.
    pub fn read_detail(&self, id: &str) -> Option<serde_json::Value> {
        serde_json::from_slice(&fs::read(self.detail_path(id)).ok()?).ok()
    }

    /// Remove job `id`'s stopped report once its result is written, or with its raw output.
    pub fn remove_detail(&self, id: &str) {
        let _ = fs::remove_file(self.detail_path(id));
    }

    /// Durably write a completion, with one sync: the tmp file written and
    /// synced, then renamed into place, and no directory synced (the module's
    /// note; theseus-yxiv).
    pub fn write(&self, c: &Completion) -> Result<PathBuf> {
        self.write_synced(c)?.publish()
    }

    /// `write`'s first half: the tmp file written and synced, its lock held
    /// until [`Synced::publish`], so a start's recovery leaves it alone.
    pub(crate) fn write_synced(&self, c: &Completion) -> Result<Synced> {
        let path = self.completion_path(&c.correlation_id);
        let tmp = self.dir.join(format!("{}.json.tmp", c.correlation_id));
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)?;
        // Never fatal: where the filesystem has no locks, the recovery can't
        // take one either, and so takes no tmp.
        let _ = file.lock();
        file.write_all(&serde_json::to_vec(c)?)?;
        sync(&file)?;
        Ok(Synced {
            _file: file,
            tmp,
            path,
        })
    }

    /// Every completion currently spooled, oldest first by file mtime.
    /// Unparseable files move to `malformed/` and are counted.
    pub fn drain(&self) -> Result<Drained> {
        self.drain_with(false, |p| fs::read(p))
    }

    /// `drain` at a start: each rename a crash cut short is finished first
    /// (theseus-yxiv), so its completion drains with the rest.
    pub fn drain_recovering(&self) -> Result<Drained> {
        self.drain_with(true, |p| fs::read(p))
    }

    /// `drain`, its reads through `read`: the seam a test uses to take a
    /// file between the listing and the read, as a turn's `job_settled` can.
    fn drain_with(
        &self,
        recover: bool,
        mut read: impl FnMut(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Drained> {
        let mut out = Drained::default();
        let mut entries: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
        let listed: Vec<fs::DirEntry> = fs::read_dir(&self.dir)?.collect::<Result<_, _>>()?;
        let modified = |p: &Path| {
            fs::metadata(p)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH)
        };
        for e in listed {
            let p = e.path();
            if recover && e.file_name().to_string_lossy().ends_with(".json.tmp") {
                if let Some(done) = self.finish_rename(&p) {
                    out.recovered += 1;
                    entries.push((modified(&done), done));
                }
            } else if p.extension().is_some_and(|x| x == "json") && p.is_file() {
                entries.push((modified(&p), p));
            }
        }
        entries.sort();
        // A finished rename's file is listed twice when a `.json` of the
        // same job stood there already.
        entries.dedup();
        for (_, p) in entries {
            let parsed = match read(&p) {
                // The other consumer, a turn's `job_settled`, accepted and
                // removed it since the listing: it is taken, not malformed
                // (theseus-46ya).
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => Err(anyhow::Error::from(e).context("read spool file")),
                Ok(b) => serde_json::from_slice::<Completion>(&b).context("parse"),
            };
            match parsed {
                Ok(c) => out.completions.push((p, c)),
                Err(_) => {
                    let name = p.file_name().unwrap().to_owned();
                    let _ = fs::rename(&p, self.dir.join("malformed").join(name));
                    out.malformed += 1;
                }
            }
        }
        Ok(out)
    }

    /// Finish a rename a crash cut short (theseus-yxiv): `tmp` moved into its
    /// place, and that place, when its writer has gone and it holds the whole
    /// completion of the job it names. `None` for a tmp still being written
    /// (its writer holds the lock), one never written whole, and one gone
    /// since the listing (its writer renamed it). The lock is the writer's
    /// alone, and dies with it, so a live wrapper's file is never taken.
    fn finish_rename(&self, tmp: &Path) -> Option<PathBuf> {
        let mut f = File::open(tmp).ok()?;
        f.try_lock().ok()?;
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).ok()?;
        let c: Completion = serde_json::from_slice(&bytes).ok()?;
        let id = tmp.file_name()?.to_str()?.strip_suffix(".json.tmp")?;
        if c.correlation_id != id {
            return None;
        }
        let path = self.completion_path(id);
        fs::rename(tmp, &path).ok()?;
        Some(path)
    }

    /// Remove a settled completion file (after its frame committed).
    pub fn remove(&self, path: &Path) -> Result<()> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Remove a job's raw output once its result is absorbed (theseus-wz2).
    /// Only a file in this spool's `results/` is touched, and one already
    /// gone is fine. Whether a file went.
    pub fn remove_result(&self, path: &Path) -> Result<bool> {
        if path.parent() != Some(self.dir.join("results").as_path()) {
            return Ok(false);
        }
        match fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub fn has_completion(&self, id: &str) -> bool {
        self.completion_path(id).exists()
    }

    /// A job's spooled completion, or `None` when there is none. Two
    /// consumers take completions, the daemon's drain and a turn's
    /// `job_settled`, each accepting one before it removes the file, so a
    /// file gone at the read was taken, its completion already accepted: it
    /// reads as `None`, never as an error (theseus-46ya). There is no
    /// `exists()` first, which would leave the window between the check and
    /// the read in which the other consumer removes it.
    pub fn read_completion(&self, id: &str) -> Result<Option<Completion>> {
        self.read_completion_with(id, |p| fs::read(p))
    }

    /// `read_completion`, its read through `read`: the seam a test uses to
    /// take the file just before the read.
    fn read_completion_with(
        &self,
        id: &str,
        read: impl FnOnce(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Option<Completion>> {
        match read(&self.completion_path(id)) {
            Ok(b) => Ok(Some(serde_json::from_slice(&b)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn write_pid(&self, id: &str, pid: u32) -> Result<()> {
        fs::write(self.pid_path(id), pid.to_string())?;
        Ok(())
    }
    pub fn read_pid(&self, id: &str) -> Option<u32> {
        fs::read_to_string(self.pid_path(id))
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }

    /// The jobs with a pid file, as (job, wrapper pid): the wrappers whose
    /// command still runs, since the file is removed at the wrapper's report
    /// (theseus-ht82). One directory read, so the heartbeat can ask it every
    /// beat; no process is looked at, and a file a killed wrapper left is
    /// listed until its job settles.
    pub fn running(&self) -> Vec<(String, u32)> {
        let Ok(dir) = fs::read_dir(self.dir.join("pids")) else {
            return vec![];
        };
        let mut out: Vec<(String, u32)> = dir
            .flatten()
            .filter_map(|e| {
                let pid = fs::read_to_string(e.path()).ok()?.trim().parse().ok()?;
                Some((e.file_name().to_string_lossy().into_owned(), pid))
            })
            .collect();
        out.sort();
        out
    }

    /// Every wrapper a record of the spool names, by its pid file or its lingering marker, as (job, pid): for a
    /// reader that must miss none, so a directory or a record that cannot be read is an error. A record that
    /// holds no pid is passed over: it is being written, or its writer was cut short, and names nobody.
    pub fn named(&self) -> std::io::Result<Vec<(String, u32)>> {
        let there = |r: std::io::Result<String>| match r {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            r => r.map(Some),
        };
        let mut out = Vec::new();
        for kind in ["pids", "lingering"] {
            for e in fs::read_dir(self.dir.join(kind))? {
                let e = e?;
                let Some(text) = there(fs::read_to_string(e.path()))? else {
                    continue;
                };
                if let Ok(pid) = text.trim().parse() {
                    out.push((e.file_name().to_string_lossy().into_owned(), pid));
                }
            }
        }
        Ok(out)
    }

    /// `remove_pid`, only while the file names `pid`: a later step of the same call may have written its own.
    pub fn remove_pid_of(&self, id: &CorrelationId, pid: u32) {
        if self.read_pid(id) == Some(pid) {
            self.remove_pid(id);
        }
    }

    pub fn remove_pid(&self, id: &CorrelationId) {
        let _ = fs::remove_file(self.pid_path(id));
        self.remove_argv(id);
    }

    /// Take job `id`'s argv file away, if there is one (best effort, as `remove_pid` is).
    pub fn remove_argv(&self, id: &str) {
        let _ = fs::remove_file(self.argv_path(id));
    }

    /// Keep job `id`'s argv (a JSON array of strings, mode 0600) for its wrapper.
    pub fn write_argv(&self, id: &str, argv: &[String]) -> Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(self.argv_path(id))?;
        f.write_all(&serde_json::to_vec(argv)?)?;
        Ok(())
    }

    fn stop_path(&self, id: &str) -> PathBuf {
        self.dir.join("stops").join(id)
    }

    /// A cancel's verdict, from the wrapper that stopped job `id` (M4 18a):
    /// tmp+rename, so a reader sees all of it or nothing.
    pub fn write_stop(&self, id: &str, v: &Verdict) -> Result<()> {
        fs::create_dir_all(self.dir.join("stops"))?;
        let tmp = self.dir.join("stops").join(format!("{id}.tmp"));
        fs::write(&tmp, serde_json::to_vec(v)?)?;
        fs::rename(&tmp, self.stop_path(id))?;
        Ok(())
    }

    /// The verdict a wrapper wrote for job `id`, if it wrote one.
    pub fn read_stop(&self, id: &str) -> Option<Verdict> {
        serde_json::from_slice(&fs::read(self.stop_path(id)).ok()?).ok()
    }

    /// The ids of the verdicts the spool holds (a file a writer's `.tmp` is not one). A few at most:
    /// a verdict is taken by the cancel that asked for it.
    pub fn stops_listed(&self) -> Vec<String> {
        fs::read_dir(self.dir.join("stops"))
            .map(|d| {
                d.filter_map(Result::ok)
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|n| !n.ends_with(".tmp"))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Remove job `id`'s verdict once its cancel has read it.
    pub fn remove_stop(&self, id: &str) {
        let _ = fs::remove_file(self.stop_path(id));
    }

    fn lingering_path(&self, id: &str) -> PathBuf {
        self.dir.join("lingering").join(id)
    }

    /// A wrapper whose command has exited waits for its descendants
    /// (theseus-6qy). It writes this before its report, while its pid file
    /// still names it (theseus-v18k). The marker is made, then its pid
    /// written in it, so a reader between the two finds it empty, or inside
    /// the write a part of the pid (`lingering`, theseus-sdgl).
    pub fn write_lingering(&self, id: &str, pid: u32) -> Result<()> {
        fs::create_dir_all(self.dir.join("lingering"))?;
        let path = self.lingering_path(id);
        // One made and not written (a full disk) names nobody, and nobody would take it away.
        fs::write(&path, pid.to_string()).inspect_err(|_| {
            let _ = fs::remove_file(&path);
        })?;
        Ok(())
    }

    /// Remove job `id`'s marker if it is `pid`'s: the steps of one call share an id, and a later step's wrapper
    /// may have written its own.
    pub fn remove_lingering_of(&self, id: &str, pid: u32) {
        if self.read_lingering(id) == Some(pid) {
            let _ = fs::remove_file(self.lingering_path(id));
        }
    }

    /// The pid a job's `lingering` marker names, if it has one.
    pub fn read_lingering(&self, id: &str) -> Option<u32> {
        fs::read_to_string(self.lingering_path(id))
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }

    /// Whether job `id`'s wrapper still lives (theseus-5wgd): the pid file's
    /// while its command runs, or the lingering marker's once the command has
    /// exited and a process it started holds the output open. The wrapper
    /// removes its pid file at its report, so a reader that stops there reads
    /// a lingering wrapper as gone, and takes the file it is still writing.
    /// A wrapper that will linger writes its marker before its report, so
    /// from the report on the marker names it (theseus-v18k).
    /// Nothing is removed: a marker a killed wrapper left is `lingering()`'s.
    pub fn wrapper_lives(&self, id: &str) -> bool {
        [self.read_pid(id), self.read_lingering(id)]
            .into_iter()
            .flatten()
            .any(|pid| crate::job::wrapper_alive(pid, id))
    }

    /// The wrappers lingering now, as (job, wrapper pid): each marker whose
    /// pid is still that job's wrapper. A marker ends one of four ways, by
    /// what its pid's command line reads as (`marker_holder`):
    /// - that job's wrapper: listed;
    /// - another job's wrapper, a wrapper of no job, or no wrapper at all,
    ///   and the marker is `MARKER_SETTLE` old: a killed wrapper's leftover,
    ///   removed;
    /// - the same, and the marker younger: left, unlisted. A read inside the
    ///   pid's write can find a prefix of its digits, which names no wrapper,
    ///   so a marker this young is never taken for a dead one's, whoever
    ///   wrote it (theseus-v18k);
    /// - cut short (`WrapperIdentity::Unreadable`): left, unlisted, at any
    ///   age. A cut read says nothing of whose pid it is, and a removal is
    ///   for good.
    ///
    /// A marker that holds no number, empty or otherwise, is left too, and
    /// its pid is not looked up: its wrapper is writing it, and a read
    /// between the file and its pid finds it empty. Taken for a dead
    /// wrapper's, it was gone for good, and the wrapper lingered on unmarked
    /// (theseus-sdgl).
    pub fn lingering(&self) -> Vec<(String, u32)> {
        self.lingering_by(crate::job::wrapper_job)
    }

    /// `lingering` over `who`, which says what a marker's pid reads as: a
    /// real `/proc` read cannot be made to come back cut short on demand.
    fn lingering_by(&self, who: impl Fn(u32) -> WrapperIdentity) -> Vec<(String, u32)> {
        let Ok(dir) = fs::read_dir(self.dir.join("lingering")) else {
            return vec![];
        };
        let mut out = Vec::new();
        for e in dir.flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            let pid = fs::read_to_string(e.path())
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());
            let Some(pid) = pid else { continue };
            match marker_holder(&id, &who(pid)) {
                Marker::Wrapper => out.push((id, pid)),
                Marker::Unknown => {}
                Marker::Stale if young(&e) => {}
                Marker::Stale => {
                    let _ = fs::remove_file(e.path());
                }
            }
        }
        out.sort();
        out
    }
}

/// What a lingering marker's pid reads as, for the marker's job.
#[derive(Debug, PartialEq, Eq)]
enum Marker {
    /// Still the job's wrapper.
    Wrapper,
    /// Read cut short (`WrapperIdentity::Unreadable`): it says nothing of
    /// whose pid it is, and removing a marker is for good. Left, unlisted,
    /// for the next look.
    Unknown,
    /// Another process's, or none: the wrapper is gone.
    Stale,
}

fn marker_holder(id: &str, identity: &WrapperIdentity) -> Marker {
    match identity {
        WrapperIdentity::Job(job) if job == id => Marker::Wrapper,
        WrapperIdentity::Unreadable => Marker::Unknown,
        WrapperIdentity::Job(_) | WrapperIdentity::Unnamed | WrapperIdentity::NotWrapper => {
            Marker::Stale
        }
    }
}

/// How old a lingering marker whose pid names no wrapper must be before
/// `lingering` takes it for a dead wrapper's (theseus-v18k): its wrapper
/// writes the pid within microseconds of making the file (28.8 ms at most
/// under load, theseus-sdgl's probe), so a second is far past any write.
const MARKER_SETTLE: std::time::Duration = std::time::Duration::from_secs(1);

/// Whether a marker is younger than `MARKER_SETTLE`, by its mtime. One whose
/// age cannot be read, or whose mtime is ahead of the clock, is young.
fn young(e: &fs::DirEntry) -> bool {
    e.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_none_or(|age| age < MARKER_SETTLE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Outcome;

    #[test]
    fn write_drain_remove_and_malformed() {
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(d.path()).unwrap();
        let c = Completion {
            correlation_id: "act_1".into(),
            outcome: Outcome::Succeeded,
            result_ref: None,
            external_op_id: None,
            started_at_ms: 1,
            finished_at_ms: 2,
            producer: "test".into(),
            signature: None,
            cost_micros: None,
            detail: None,
        };
        sp.write(&c).unwrap();
        fs::write(d.path().join("junk.json"), b"{not json").unwrap();
        fs::write(d.path().join("act_2.json.tmp"), b"half").unwrap();
        let dr = sp.drain().unwrap();
        assert_eq!(dr.completions.len(), 1);
        assert_eq!(dr.malformed, 1);
        assert!(d.path().join("malformed/junk.json").exists());
        sp.remove(&dr.completions[0].0).unwrap();
        assert!(sp.drain().unwrap().completions.is_empty());
        sp.remove(Path::new("/nonexistent/x.json")).unwrap();
    }

    fn completion(id: &str) -> Completion {
        Completion {
            correlation_id: id.into(),
            outcome: Outcome::Succeeded,
            result_ref: None,
            external_op_id: None,
            started_at_ms: 1,
            finished_at_ms: 2,
            producer: "test".into(),
            signature: None,
            cost_micros: None,
            detail: None,
        }
    }

    /// A completion that is not there, or no longer, reads as `None`.
    #[test]
    fn a_completion_that_is_gone_reads_as_none() {
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(d.path()).unwrap();
        assert!(sp.read_completion("act_never").unwrap().is_none());
        let p = sp.write(&completion("act_gone")).unwrap();
        assert!(sp.read_completion("act_gone").unwrap().is_some());
        sp.remove(&p).unwrap();
        assert!(sp.read_completion("act_gone").unwrap().is_none());
    }

    /// The race (theseus-46ya): the drain accepts and removes a completion
    /// between a turn's look and its read. The seam removes the file at the
    /// read itself, after any look, as the drain did: it reads as `None`,
    /// the other consumer having taken it, never as `No such file`.
    #[test]
    fn a_completion_the_drain_takes_at_the_read_reads_as_none() {
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(d.path()).unwrap();
        let p = sp.write(&completion("act_taken")).unwrap();
        let got = sp
            .read_completion_with("act_taken", |path| {
                sp.remove(&p).unwrap();
                fs::read(path)
            })
            .unwrap();
        assert!(got.is_none());
        // Another error still is one.
        let err = sp.read_completion_with("act_taken", |_| {
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        });
        assert!(err.is_err());
    }

    /// The mirror race: a turn takes a completion between the drain's
    /// listing and its read. It is skipped, not counted malformed, and
    /// nothing moves to `malformed/`; the others drain as before.
    #[test]
    fn a_completion_a_turn_takes_during_the_drain_is_skipped() {
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(d.path()).unwrap();
        let taken = sp.write(&completion("act_taken")).unwrap();
        sp.write(&completion("act_kept")).unwrap();
        let dr = sp
            .drain_with(false, |path| {
                if path == taken {
                    sp.remove(&taken).unwrap();
                }
                fs::read(path)
            })
            .unwrap();
        assert_eq!(dr.malformed, 0);
        let ids: Vec<_> = dr
            .completions
            .iter()
            .map(|(_, c)| c.correlation_id.as_str())
            .collect();
        assert_eq!(ids, ["act_kept"]);
        assert_eq!(fs::read_dir(d.path().join("malformed")).unwrap().count(), 0);
    }

    /// A completion's write syncs once: its file, and no directory
    /// (theseus-yxiv). It was two before.
    #[test]
    fn a_completions_write_syncs_once() {
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(d.path()).unwrap();
        SYNCS.with(|n| n.set(0));
        let p = sp.write(&completion("act_once")).unwrap();
        assert_eq!(SYNCS.with(std::cell::Cell::get), 1);
        assert_eq!(p, sp.completion_path("act_once"));
        assert!(!d.path().join("act_once.json.tmp").exists());
    }

    fn ids(dr: &Drained) -> Vec<&str> {
        dr.completions
            .iter()
            .map(|(_, c)| c.correlation_id.as_str())
            .collect()
    }

    /// A start finishes a rename only for a whole tmp whose writer has gone:
    /// a live writer's (its lock held), a torn one, and one naming another job
    /// stay as they are, and the heartbeat's drain never reads a tmp.
    #[test]
    fn a_start_finishes_only_the_renames_whose_writers_have_gone() {
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(d.path()).unwrap();
        // Written and synced, the writer gone before its rename.
        drop(sp.write_synced(&completion("act_cut")).unwrap());
        // Written and synced, the writer still alive, before its rename.
        let live = sp.write_synced(&completion("act_live")).unwrap();
        fs::write(
            d.path().join("act_torn.json.tmp"),
            br#"{"correlation_id":"act_to"#,
        )
        .unwrap();
        let other = serde_json::to_vec(&completion("act_other")).unwrap();
        fs::write(d.path().join("act_named.json.tmp"), other).unwrap();

        let dr = sp.drain().unwrap();
        assert_eq!(
            (ids(&dr).len(), dr.recovered),
            (0, 0),
            "the heartbeat's drain"
        );

        let dr = sp.drain_recovering().unwrap();
        assert_eq!(ids(&dr), ["act_cut"]);
        assert_eq!((dr.recovered, dr.malformed), (1, 0));
        assert!(sp.has_completion("act_cut"));
        assert!(!d.path().join("act_cut.json.tmp").exists());
        for left in ["act_live", "act_torn", "act_named"] {
            assert!(d.path().join(format!("{left}.json.tmp")).exists(), "{left}");
            assert!(!sp.has_completion(left), "{left}");
        }

        // The live writer renames as it always did, and its completion drains.
        assert_eq!(live.publish().unwrap(), sp.completion_path("act_live"));
        sp.remove(&sp.completion_path("act_cut")).unwrap();
        let dr = sp.drain_recovering().unwrap();
        assert_eq!(ids(&dr), ["act_live"]);
        assert_eq!(dr.recovered, 0);
    }

    /// theseus-sdgl: a wrapper makes its lingering marker, then writes its pid
    /// in it, so a reader between the two finds the marker empty. That is a
    /// wrapper about to linger, not a dead one's leftover: `lingering` leaves
    /// the marker, and lists it once its pid is in it. It removed it before,
    /// for good, and the job_wrapper test, whose poll took it so under load,
    /// waited 20 s for a mark that never came. A marker whose pid is no
    /// longer its job's wrapper is a dead one's, and goes. The wrapper is a
    /// stand-in whose command line names the job: `flock`, its lock file
    /// named `job-wrapper`.
    #[test]
    fn a_lingering_marker_with_no_pid_yet_is_left_for_its_wrapper() {
        use std::os::unix::process::CommandExt;
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(&d.path().join("spool")).unwrap();
        let mut wrapper = std::process::Command::new("flock")
            .current_dir(d.path())
            .args([
                crate::job::WRAPPER_MODE,
                "sh",
                "-c",
                "sleep 60",
                "--correlation-id",
                "act_1",
            ])
            .process_group(0)
            .spawn()
            .expect("flock, from util-linux, runs the stand-in wrapper");
        let pid = wrapper.id();
        let t0 = std::time::Instant::now();
        while crate::job::wrapper_job(pid) != crate::job::WrapperIdentity::Job("act_1".into()) {
            assert!(t0.elapsed().as_secs() < 10, "the stand-in never started");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let marker = sp.lingering_path("act_1");
        // `write_lingering` between its two steps: the file, with no pid yet.
        File::create(&marker).unwrap();
        assert_eq!(sp.lingering(), vec![]);
        assert!(marker.exists(), "the marker its wrapper writes was removed");
        sp.write_lingering("act_1", pid).unwrap();
        assert_eq!(sp.lingering(), vec![("act_1".to_string(), pid)]);
        // SAFETY: a signal to the stand-in's own process group.
        unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
        let _ = wrapper.wait();
        assert_eq!(sp.lingering(), vec![]);
        // Once it is past the second a marker is left for its writer
        // (theseus-v18k).
        settled(&marker);
        assert_eq!(sp.lingering(), vec![]);
        assert!(!marker.exists(), "a dead wrapper's marker stays");
    }

    /// A marker's mtime set past `MARKER_SETTLE`, as if written long ago.
    fn settled(marker: &Path) {
        let then = std::time::SystemTime::now() - 2 * MARKER_SETTLE;
        File::options()
            .write(true)
            .open(marker)
            .unwrap()
            .set_modified(then)
            .unwrap();
    }

    /// theseus-v18k (its notes): a wrapper writes its pid into its marker in
    /// one small write, so a read inside the write can find a part of it, a
    /// prefix of its digits. That parses, and names no wrapper. It was taken
    /// for a dead wrapper's leftover and removed, and the wrapper lingered on
    /// unmarked. A marker younger than a second is left, whoever wrote it;
    /// one older whose pid names no wrapper still goes. The prefix of this
    /// process's pid, which is no wrapper, stands in for the part read.
    #[test]
    fn a_marker_younger_than_a_second_is_left_though_its_pid_names_no_wrapper() {
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(&d.path().join("spool")).unwrap();
        let marker = sp.lingering_path("act_young");
        let pid = std::process::id().to_string();
        fs::write(&marker, &pid[..1]).unwrap();
        assert_eq!(sp.lingering(), vec![]);
        assert!(
            marker.exists(),
            "a marker read inside its write was removed"
        );
        settled(&marker);
        assert_eq!(sp.lingering(), vec![]);
        assert!(
            !marker.exists(),
            "an old marker that names no wrapper stays"
        );
    }

    /// theseus-3i6d1 (h): a marker whose pid read cut short is neither listed
    /// nor removed. Only a whole read that names another job, no job, or no
    /// wrapper is a dead one's; the old `"?"` made the torn read one of those.
    #[test]
    fn a_marker_read_cut_short_is_left_not_removed() {
        use WrapperIdentity::*;
        assert_eq!(
            marker_holder("act_1", &Job("act_1".into())),
            Marker::Wrapper
        );
        assert_eq!(marker_holder("act_1", &Unreadable), Marker::Unknown);
        for gone in [Job("act_2".into()), Unnamed, NotWrapper] {
            assert_eq!(marker_holder("act_1", &gone), Marker::Stale, "{gone:?}");
        }
    }

    /// theseus-3i6d1 (h), the other half of the one above: `marker_holder`'s
    /// table says a cut read is `Unknown`, and this says what `lingering`
    /// does with each answer, which the table does not. A real `/proc` read
    /// cannot be made to come back cut short on demand, so `lingering_by` is
    /// handed the answer. Every marker here is `settled`, past the second
    /// that spares a young one whatever it names, so the cut read is the only
    /// reason `Unreadable`'s marker is still there.
    #[test]
    fn lingering_leaves_a_marker_whose_read_was_cut_short_at_any_age() {
        use WrapperIdentity::*;
        let d = tempfile::tempdir().unwrap();
        let sp = Spool::open(&d.path().join("spool")).unwrap();
        let marker = sp.lingering_path("act_1");
        let pid = 4_194_000;
        let listed = vec![("act_1".to_string(), pid)];
        for (read, want, kept) in [
            (Job("act_1".into()), listed, true),
            (Unreadable, vec![], true),
            (Job("act_2".into()), vec![], false),
            (Unnamed, vec![], false),
            (NotWrapper, vec![], false),
        ] {
            sp.write_lingering("act_1", pid).unwrap();
            settled(&marker);
            let got = sp.lingering_by(|p| {
                assert_eq!(p, pid, "looked up a pid its marker does not name");
                read.clone()
            });
            assert_eq!(got, want, "listed, for {read:?}");
            assert_eq!(marker.exists(), kept, "kept, for {read:?}");
        }
    }
}

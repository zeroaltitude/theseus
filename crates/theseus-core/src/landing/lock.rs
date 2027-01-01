//! The lock on main: a directory, which only one can make. Whoever lands by hand takes the same one (`[landing] lock`), so its form is
//! theirs too: an `owner` file with the holder on its first line, its `pid:`, and a last line `done:` once it is let go.
//!
//! A lock whose Theseus is gone is free at once: what it was cut off in is in the book. Another's stands until its `done:`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};

/// A lock with no owner named for this long was left by one who died as he took it.
const NOBODYS: Duration = Duration::from_secs(60);

/// The lock, held until it is dropped.
#[derive(Debug)]
pub struct Held(PathBuf);

fn owner(dir: &Path) -> PathBuf {
    dir.join("owner")
}

/// Whether the lock at `dir` is nobody's any more.
fn free(dir: &Path) -> bool {
    let text = std::fs::read_to_string(owner(dir)).unwrap_or_default();
    let Some(last) = text.lines().rev().find(|l| !l.trim().is_empty()) else {
        let made = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
        return made
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > NOBODYS);
    };
    let pid = text
        .lines()
        .find_map(|l| l.strip_prefix("pid: ")?.trim().parse::<u32>().ok());
    // This very process lands one at a time, and does not hold what it is about to take: it is from before a restart in place.
    let gone = |pid: u32| {
        pid == std::process::id()
            || !std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .is_ok_and(|c| c.starts_with("theseusd"))
    };
    last.starts_with("done:") || text.starts_with("theseusd ") && pid.is_some_and(gone)
}

/// Take the lock at `dir` for `what`, or say who has it.
pub fn take(dir: &Path, what: &str) -> Result<Result<Held, String>> {
    std::fs::create_dir_all(dir.parent().context("the lock has no place")?)?;
    for _ in 0..2 {
        match std::fs::create_dir(dir) {
            Ok(()) => {
                let now = crate::arrangement::utc(theseus_protocol::now_unix_ms());
                let text = format!(
                    "theseusd lands {what}\npid: {}\nstarted: {now}\n",
                    std::process::id()
                );
                std::fs::write(owner(dir), text)?;
                return Ok(Ok(Held(dir.into())));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if !free(dir) {
                    break;
                }
                let _ = std::fs::remove_file(owner(dir));
                let _ = std::fs::remove_dir(dir);
            }
            Err(e) => return Err(e).with_context(|| format!("the lock {}", dir.display())),
        }
    }
    let text = std::fs::read_to_string(owner(dir)).unwrap_or_default();
    Ok(Err(text
        .lines()
        .next()
        .unwrap_or("somebody who has not written his name yet")
        .to_string()))
}

impl Drop for Held {
    fn drop(&mut self) {
        // The file first: a lock with no owner is nobody's, soon.
        let _ = std::fs::remove_file(owner(&self.0));
        let _ = std::fs::remove_dir(&self.0);
    }
}

/// Where the lock is.
pub fn dir(cfg: &crate::Config) -> PathBuf {
    let own = || cfg.state_dir().join("self").join("join.lock");
    (cfg.landing.lock.as_deref()).map_or_else(own, crate::config::expand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holds_it_and_what_is_left_of_the_dead_is_taken_over() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("locks/main");
        let held = take(&at, "sails").unwrap().unwrap();
        assert!(std::fs::read_to_string(owner(&at))
            .unwrap()
            .starts_with("theseusd lands sails\npid: "));
        drop(held);
        assert!(!at.exists());
        let left = |text: &str| {
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(owner(&at), text).unwrap();
            take(&at, "sails").unwrap().map(drop)
        };
        // Somebody lands by hand.
        assert_eq!(
            left("builder: train 7\nstarted: now\n").unwrap_err(),
            "builder: train 7"
        );
        assert!(left("builder: train 7\ndone: joined\n").is_ok());
        // A Theseus that is gone, and this one from before a restart in place.
        assert!(left("theseusd lands oars\npid: 4194399\n").is_ok());
        assert!(left(&format!(
            "theseusd self-join x\npid: {}\n",
            std::process::id()
        ))
        .is_ok());
        // Just made, and no name in it yet.
        std::fs::create_dir_all(&at).unwrap();
        assert!(take(&at, "sails").unwrap().is_err());
    }
}

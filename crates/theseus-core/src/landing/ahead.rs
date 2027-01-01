//! The release build of a merge, begun beside its gate: on 12-31 it began only once the gate was green, and was 13 to 24 minutes of
//! the hour from his yes to the running program. It is of the very commit that the gate judges. Nothing of it is used before that
//! gate is green and main holds the commit, and it is thrown away when that does not come.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result};
use tokio::task::JoinHandle;

use super::{gate, Place};
use crate::rpc::Core;

/// The one that goes on, or is done and waits to be used.
#[derive(Debug, Default)]
pub(super) struct Slot(Mutex<Option<Release>>);

#[derive(Debug)]
struct Release {
    merge: String,
    /// It goes on while this file is there.
    go: PathBuf,
    built: JoinHandle<Result<PathBuf>>,
}

impl Slot {
    fn swap(&self, new: Option<Release>) -> Option<Release> {
        std::mem::replace(
            &mut *self.0.lock().unwrap_or_else(PoisonError::into_inner),
            new,
        )
    }
}

fn begun(p: &Place, merge: &str) -> Result<Release> {
    let (p, go, of) = (
        p.clone(),
        p.gates().join("landing-release.go"),
        merge.to_string(),
    );
    std::fs::create_dir_all(p.gates())?;
    std::fs::write(&go, merge)?;
    Ok(Release {
        merge: merge.into(),
        go: go.clone(),
        built: tokio::task::spawn_blocking(move || gate::release(&p, &of, Path::new(&go))),
    })
}

impl Core {
    /// Begin the release build of `merge`, where it would be installed. Its gate does not wait for it, nor fail by it.
    pub(super) async fn release_begins(&self, p: &Place, merge: &str) {
        self.release_ends().await;
        if !self.cfg.landing.install || self.installable(merge).await.is_err() {
            return;
        }
        match begun(p, merge) {
            Ok(r) => drop(self.landing.ahead.swap(Some(r))),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "the release build did not begin; it is made after the gate")
            }
        }
    }

    /// Throw away what was built ahead, and wait until nothing of it runs.
    pub(super) async fn release_ends(&self) {
        if let Some(r) = self.landing.ahead.swap(None) {
            let _ = std::fs::remove_file(&r.go);
            let _ = r.built.await;
        }
    }

    /// Where the programs of `merge` are: built ahead, or now. One that failed beside the gate is tried once more, on what it left.
    pub(super) async fn release_of(&self, p: &Place, merge: &str) -> Result<PathBuf> {
        let ahead = self.landing.ahead.swap(None);
        if let Some(r) = ahead {
            let ours = r.merge == merge;
            if !ours {
                let _ = std::fs::remove_file(&r.go);
            }
            match r.built.await.context("the release build")? {
                Ok(at) if ours => return Ok(at),
                Err(e) if ours => {
                    tracing::warn!(error = %format!("{e:#}"), "the release build beside the gate failed; once more")
                }
                _ => {}
            }
        }
        begun(p, merge)?.built.await.context("the release build")?
    }
}

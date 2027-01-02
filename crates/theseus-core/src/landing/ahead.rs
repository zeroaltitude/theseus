//! The release build of a merge, begun beside its gate: on 12-31 it began only once the gate was green, and was 13 to 24 minutes of
//! the hour from his yes to the running program. It is of the very commit that the gate judges. Nothing of it is used before that
//! gate is green and main holds the commit, and it is thrown away when that does not come.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result};
use tokio::task::JoinHandle;

use super::book::{self, Landing, Step};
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
    /// The merge that it is of.
    fn of(&self) -> Option<String> {
        let one = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        one.as_ref().map(|r| r.merge.clone())
    }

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

    /// The same, but for the build of what main holds by now: an earlier landing of this pass, which waits for its install.
    pub(super) async fn release_ends_unless_on_main(&self) {
        let all = book::read(&self.store).unwrap_or_default();
        let kept = self.landing.ahead.of().is_some_and(|m| {
            let on_main = |l: &Landing| l.step == Step::Merged && l.merge.as_deref() == Some(&m);
            all.iter().any(on_main)
        });
        if !kept {
            self.release_ends().await;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Two landings in one pass: what was built for the first, which main holds, outlives the second one's conflict.
    #[tokio::test]
    async fn the_build_of_what_main_holds_is_kept() {
        let y = crate::landing::tests::yard(|_| {});
        let dir = crate::scratch::tempdir();
        let l = Landing {
            call: "act_first".into(),
            step: Step::Merged,
            merge: Some("m".into()),
            ..Landing::default()
        };
        book::add(&y.core.store, l).unwrap();
        y.core.landing.ahead.swap(Some(Release {
            merge: "m".into(),
            go: dir.path().join("go"),
            built: tokio::task::spawn_blocking(|| Ok(PathBuf::new())),
        }));
        y.core.release_ends_unless_on_main().await;
        assert_eq!(y.core.landing.ahead.of().as_deref(), Some("m"));
        book::of(&y.core.store, "act_first", |l| l.step = Step::Live).unwrap();
        y.core.release_ends_unless_on_main().await;
        assert_eq!(y.core.landing.ahead.of(), None);
    }
}

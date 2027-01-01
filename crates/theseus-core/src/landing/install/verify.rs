//! At the next start: the daemon that is the build an install named gives its word once it is healthy; the daemon that is not was put
//! back. The landing tells the owner either way.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::{rooted, short, signal, Commands, Pending, Stage, HEALTHY_WITHIN_SECS};
use crate::config_change::restart::watch_health;
use crate::landing::{remove_all, Place};
use crate::rpc::Core;

/// The META key of the install that is under way, or the last one.
const KEY: &str = "self.install.pending";
/// The room on the disk of the builds below which a landing's build is not kept: a whole one again, and the gate's own floor.
const ROOM: u64 = 150 << 30;
/// How often health is looked at while waiting.
const LOOK_EVERY: Duration = Duration::from_secs(2);

impl Core {
    /// The install under way, or the last one.
    pub(crate) fn root_pending(&self) -> Option<Pending> {
        self.store.get_meta::<Pending>(KEY).ok().flatten()
    }

    /// Nothing was heard of the restart onto it: the next install does not wait for it.
    pub(crate) fn install_unheard(&self, mut p: Pending, why: &str) {
        (p.stage, p.why) = (Stage::RolledBack, Some(why.into()));
        self.root_kept(&p);
    }

    pub(super) fn root_save(&self, p: &Pending) -> anyhow::Result<()> {
        self.store.put_meta(KEY, p)
    }

    /// The commands in the person's terminal lead to the build that `program` is of: what moved and what stayed.
    fn root_commands(&self, program: &str) -> Commands {
        let at = Path::new(program);
        let dir = rooted(at).and(at.parent()).and_then(Path::file_name);
        dir.and_then(std::ffi::OsStr::to_str)
            .map(|build| self.landing.machine.get().units.commands(build))
            .unwrap_or_default()
    }

    /// Once serving: what became of an install that this start ends, and then the landings that waited for it.
    pub fn landings_after_serving(self: &Arc<Self>, socket: PathBuf) {
        self.install_ended_as(crate::build().commit.as_deref(), socket);
        self.landings_go_on();
    }

    /// The same, for a daemon that is the build `running` names.
    pub(crate) fn install_ended_as(self: &Arc<Self>, running: Option<&str>, socket: PathBuf) {
        let Some(mut p) = self.installing() else {
            return;
        };
        if running == Some(p.merge.as_str()) {
            p.stage = Stage::Started;
            self.root_kept(&p);
            tokio::spawn(self.clone().confirm_install(p, socket));
            return;
        }
        let why = match p.stage {
            Stage::Started => "the new program started and did not answer healthy, and the one before serves again",
            _ => "the restart did not bring the new program up, and the one before serves again",
        };
        (p.stage, p.why) = (Stage::RolledBack, Some(why.into()));
        self.root_kept(&p);
        // The commands too, where an install that was cut off had moved them: to what runs, which may be a third build.
        let me = std::env::current_exe().unwrap_or_default();
        let runs = rooted(&me).map_or(p.old_program.clone(), |_| me.display().to_string());
        let moved = self.root_commands(&runs).moved;
        let numbers = json!({"old_program": p.old_program, "new_program": p.new_program, "file": p.unit, "commands": moved});
        self.root_row(
            "rolled_back",
            &p.merge,
            "the install did not take: the service runs the build before",
            why,
            numbers,
        );
    }

    fn root_kept(&self, p: &Pending) {
        if let Err(e) = self.root_save(p) {
            tracing::warn!(error = %format!("{e:#}"), "how far an install is was not written");
        }
    }

    /// The new daemon, serving: wait until it is healthy, then give the word that the restart waits for. Not healthy in time: none is
    /// given, and the restart goes back.
    pub(crate) async fn confirm_install(self: Arc<Self>, mut p: Pending, socket: PathBuf) {
        let probe = || async { self.root_healthy(&socket).await };
        match watch_health(probe, Duration::from_secs(HEALTHY_WITHIN_SECS), LOOK_EVERY).await {
            Ok(took) => {
                if let Err(e) =
                    crate::config_change::write::atomic(&signal(&self.cfg), &p.merge, None)
                {
                    tracing::warn!(error = %e, "the new build's word could not be written");
                    return;
                }
                p.stage = Stage::Confirmed;
                self.root_kept(&p);
                // Now that it is the build that stays, and not before.
                let c = self.root_commands(&p.new_program);
                let (what, why) = (
                    format!("the running build is {}", short(&p.merge)),
                    format!(
                        "it answered healthy {} s after it started",
                        took.as_secs().max(1)
                    ),
                );
                let numbers = json!({"took_ms": took.as_millis() as u64, "commands": c.moved, "commands_left": c.left});
                self.root_row("verified", &p.merge, &what, &why, numbers);
                let ended = || {
                    self.landing_place()
                        .and_then(|p| left_by_the_build(&p, ROOM))
                };
                if let Err(e) = theseus_store::blocking(ended) {
                    tracing::warn!(error = %format!("{e:#}"), "what the install's build left was not cleared");
                }
            }
            Err(why) => {
                let numbers = json!({"within_secs": HEALTHY_WITHIN_SECS});
                self.root_row(
                    "unhealthy",
                    &p.merge,
                    "the new build did not answer healthy in time",
                    &why,
                    numbers,
                );
            }
        }
    }

    /// Healthy as an install judges it: it serves its socket, and the index tender is off or not `down` or `stalled`.
    async fn root_healthy(&self, socket: &Path) -> Result<(), String> {
        tokio::net::UnixStream::connect(socket)
            .await
            .map_err(|e| format!("it does not serve its socket yet: {e}"))?;
        let h = self.health_now().await;
        match h.index.as_ref().map(|i| i.state.as_str()) {
            Some(s @ ("down" | "stalled")) => Err(format!("the index tender is {s}")),
            _ => Ok(()),
        }
    }
}

/// The language servers' program of this build goes to `~/.local/bin`, where `theseus lsp` finds it: the helper brings only the four it
/// knows. One that is a link or somebody else's stays. Then the build goes where the disk has less than `room` left: the next
/// landing begins on what this one built, which saves it every package that is not ours.
fn left_by_the_build(p: &Place, room: u64) -> anyhow::Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    const BROKER: &str = "theseus-lspd";
    let (built, at) = (
        p.target().join("release").join(BROKER),
        crate::config::expand_home("~/.local/bin").join(BROKER),
    );
    // SAFETY: geteuid reads this process's own id and cannot fail.
    let mine = |m: std::fs::Metadata| m.is_file() && m.uid() == unsafe { libc::geteuid() };
    if built.is_file()
        && std::fs::symlink_metadata(&at).map_or(at.parent().is_some_and(Path::is_dir), mine)
    {
        let new = at.with_extension("new");
        std::fs::copy(&built, &new)?;
        std::fs::rename(&new, &at)?;
    }
    if theseus_tools::sys::space(&p.target())?.free < room {
        remove_all(&p.target())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The build stays for the next landing, and goes where the disk is short.
    #[tokio::test]
    async fn the_build_is_kept_while_the_disk_has_room() {
        let y = crate::landing::tests::yard(|_| {});
        let at = y.place.target().join("debug");
        std::fs::create_dir_all(&at).unwrap();
        left_by_the_build(&y.place, 0).unwrap();
        assert!(at.exists());
        left_by_the_build(&y.place, u64::MAX).unwrap();
        assert!(!y.place.target().exists());
    }
}

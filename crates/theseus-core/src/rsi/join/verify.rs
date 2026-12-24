//! What the install says of itself (issue 20): the marker the unit leaves, the new daemon's check
//! of its own build against it, and the owner's notices for an install that did not happen.
//!
//! An install that restarts the service leaves a marker naming the merge it was for. The new
//! daemon, once serving, reads it: its own commit is the merge (`self.install.verified`, with the
//! notice "installed and running"), or it is not (`self.install.mismatch`, and the owner is told).
//! An install that cannot write where the service runs copies nothing and restarts nothing
//! (`self.install.not_installed`); the owner is told once, with the one step that installs it.
//! Neither path ever says a build is installed that is not what runs.

use anyhow::Result;
use serde_json::json;

use super::install::NotInstalled;
use crate::fact::rsi_install::{SelfInstallMismatch, SelfInstallNotInstalled, Way};
use crate::owner_note::{self, Kind};
use crate::rpc::Core;
use crate::rsi::tree::Place;

/// The marker's name in the self pipeline's own directory.
const MARKER: &str = "install-pending";

/// Where the unit leaves the marker for the install of a merge.
pub(super) fn marker_of(p: &Place) -> std::path::PathBuf {
    p.root().join(MARKER)
}

/// A commit as a marker holds it: hexadecimal, nothing else.
fn commit_of(text: &str) -> Option<String> {
    let c = text.trim();
    (c.len() >= 7 && c.bytes().all(|b| b.is_ascii_hexdigit())).then(|| c.to_string())
}

fn short(c: &str) -> &str {
    &c[..c.len().min(12)]
}

impl Core {
    /// The place the self pipeline works in, when there is a repository.
    fn install_place(&self) -> Option<Place> {
        let repo = self.cfg.self_improve.repo.clone()?;
        Some(self.tools.self_pr.place(&repo))
    }

    /// The merge the unit's marker names, if there is a marker.
    fn self_install_marker(&self) -> Option<String> {
        let text = std::fs::read_to_string(marker_of(&self.install_place()?)).ok()?;
        commit_of(&text)
    }

    /// Whether the marker names `commit`.
    pub(super) fn self_install_marked(&self, commit: &str) -> bool {
        self.self_install_marker().as_deref() == Some(commit)
    }

    /// The marker has been read and answered: it goes, so nothing is told twice.
    pub(super) fn self_install_spent(&self) {
        if let Some(p) = self.install_place() {
            let _ = std::fs::remove_file(marker_of(&p));
        }
    }

    /// A marker that names a merge this build is not: the install restarted the service, and it
    /// came back on another build (or on one that names no commit, which cannot be checked). The
    /// row and the owner's notice in one frame, then the marker is spent. The merge told of.
    pub(super) fn self_install_mismatch(&self, running: Option<&str>) -> Result<Option<String>> {
        if self.cfg.self_improve.mode != theseus_protocol::rsi::SelfMode::Act {
            return Ok(None);
        }
        let Some(merge) = self.self_install_marker() else {
            return Ok(None);
        };
        if running == Some(merge.as_str()) {
            return Ok(None);
        }
        let Some(rows) = super::rows_of(&self.store, &super::BUILT)? else {
            anyhow::bail!("the ledger's index is still being built");
        };
        let row = rows
            .iter()
            .rev()
            .find(|r| r.data["merge"] == merge.as_str());
        let branch = (row.and_then(|r| r.data["branch"].as_str()))
            .unwrap_or("")
            .to_string();
        let way = row.map_or(Way::Main, |r| Way::of(&r.data));
        let fact = SelfInstallMismatch {
            merge: merge.clone(),
            branch: branch.clone(),
            running: running.map(str::to_string),
        };
        let text = mismatch_notice(&branch, way, &merge, running);
        let (post, mut frame) = self
            .outbox
            .stage_to_operator(None, json!({"kind": "self_join", "text": text}))?;
        let rec = self.rec(None);
        frame.push(rec.row(&fact)?);
        self.store.append(&frame)?;
        self.outbox.posted(&post);
        rec.announce(&fact);
        self.self_install_spent();
        Ok(Some(merge))
    }

    /// What the build `merge` is, by the row that says it was made.
    pub(in crate::rsi::join) fn built_way(&self, merge: &str) -> Result<Way> {
        let rows = super::rows_of(&self.store, &super::BUILT)?.unwrap_or_default();
        let row = rows.iter().rev().find(|r| r.data["merge"] == merge);
        Ok(row.map_or(Way::Main, |r| Way::of(&r.data)))
    }

    /// A joined build that was not installed: the row and the owner's notice in one frame, once
    /// for each merge. Whether it was written (false: this merge was told of before).
    pub(crate) fn self_install_not_installed(
        &self,
        branch: &str,
        item: &str,
        merge: &str,
        n: &NotInstalled,
    ) -> Result<bool> {
        let told = super::rows_of(&self.store, &["self.install.not_installed"])?
            .is_some_and(|rows| rows.iter().any(|r| r.data["merge"] == merge));
        if told {
            return Ok(false);
        }
        let way = self.built_way(merge)?;
        let fact = SelfInstallNotInstalled {
            merge: merge.into(),
            branch: branch.into(),
            way,
            why: n.why.clone(),
            target: n.target.display().to_string(),
            step: n.step.clone(),
        };
        let text = not_installed_notice((branch, item, way), merge, n);
        let (post, mut frame) = self
            .outbox
            .stage_to_operator(None, json!({"kind": "self_join", "text": text}))?;
        let rec = self.rec(None);
        frame.push(rec.row(&fact)?);
        self.store.append(&frame)?;
        self.outbox.posted(&post);
        rec.announce(&fact);
        Ok(true)
    }
}

/// What was built, as the owner's notices say it: a branch (and its item) that joined main, or is in this Theseus's own
/// line or out of it, or a revert (which has neither), which reached main.
fn change(branch: &str, item: &str, way: Way) -> String {
    let did = way.did();
    match (branch.is_empty(), item.is_empty()) {
        (true, _) => "A revert reached main as".to_string(),
        (false, true) => format!("The change from self branch {branch} {did}"),
        (false, false) => format!("The change from self branch {branch} ({item}) {did}"),
    }
}

/// The change by its name, as a title's first words.
fn called(branch: &str, way: Way) -> String {
    match (branch.is_empty(), way) {
        (true, _) => "Taking a change back".to_string(),
        (_, Way::Without) => format!(
            "Taking out your own copy of {}",
            owner_note::change_called(branch)
        ),
        _ => format!("Theseus's change {}", owner_note::change_called(branch)),
    }
}

/// How to take a join back out of main: a join's own `self revert`. A revert has no such word (it
/// would revert the revert), so it has none.
fn undo(branch: &str, way: Way, merge: &str) -> String {
    if branch.is_empty() || way == Way::Without {
        String::new()
    } else {
        format!("to take it back instead: `theseus self revert {merge}`")
    }
}

/// The owner's notice for a build on main that was not installed: an action, because it needs
/// him. What happened, why, and the one step.
pub(crate) fn not_installed_notice(
    (branch, item, way): (&str, &str, Way),
    merge: &str,
    n: &NotInstalled,
) -> String {
    let note = owner_note::note(
        Kind::Action,
        &format!("{} is done, but not installed", called(branch, way)),
        &format!("{}. Theseus still runs the build from before it, nothing was copied and nothing restarted.", owner_note::sentence(&n.why)),
        "It is built and waits for one step that needs the administrator's rights; the command is below. Theseus says so when it \
         runs.",
    );
    owner_note::detailed(
        &note,
        &[
            &format!("`{}`", n.step),
            &format!("built in {}/release", n.target.display()),
            &format!("{} {}", change(branch, item, way), short(merge)),
            &undo(branch, way, merge),
        ],
    )
}

/// The owner's notice for an install whose service came back on another build.
pub(crate) fn mismatch_notice(
    branch: &str,
    way: Way,
    merge: &str,
    running: Option<&str>,
) -> String {
    // A build that names no commit may be the new one: neither is claimed.
    let (title, now) = match running {
        Some(r) => (
            "Theseus came back without it",
            format!("After the restart Theseus runs build {}, not the new build. Nothing else was changed.", short(r)),
        ),
        None => (
            "Theseus cannot tell whether it runs",
            "After the restart Theseus's build does not say which it is. Nothing else was changed.".to_string(),
        ),
    };
    let note = owner_note::note(
        Kind::Alert,
        &format!("{} was installed, and {title}", called(branch, way)),
        &now,
        "Something else may decide which build the service starts: look there, or ask Theseus to.",
    );
    owner_note::detailed(
        &note,
        &[
            &format!("{} {}", change(branch, "", way), short(merge)),
            "`systemctl --user cat theseusd.service`, its ExecStart line",
            &undo(branch, way, merge),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_holds_a_commit_and_nothing_else() {
        assert_eq!(commit_of("abc1234\n").as_deref(), Some("abc1234"));
        assert_eq!(
            commit_of("ABCDEF0123456789"),
            Some("ABCDEF0123456789".into())
        );
        for bad in ["", "abc12", "abc1234; rm -rf /", "../x/y/zzzzzzz"] {
            assert_eq!(commit_of(bad), None, "{bad:?}");
        }
    }
    /// A revert's notices carry no `self revert` of the revert's own commit (that would bring the
    /// reverted change back); a join's do.
    #[test]
    fn only_a_joins_notices_offer_the_revert() {
        let merge = "0123456789abcdef0123456789abcdef01234567";
        let n = NotInstalled {
            why: "w".into(),
            target: "/t".into(),
            step: "s".into(),
        };
        let revert = not_installed_notice(("", "", Way::Main), merge, &n);
        assert!(
            revert.contains("A revert reached main as 0123456789ab"),
            "{revert}"
        );
        assert!(!revert.contains("self revert"), "{revert}");
        assert!(!mismatch_notice("", Way::Main, merge, None).contains("self revert"));
        let join = not_installed_notice(("b", "i", Way::Main), merge, &n);
        assert!(
            join.contains(&format!("`theseus self revert {merge}`")),
            "{join}"
        );
        assert!(mismatch_notice("b", Way::Main, merge, None).contains("theseus self revert"));
        // A line of this Theseus's own joined no main, and says so; one with a fix taken out offers no way back to it.
        for (way, says, back) in [
            (Way::Here, "is built for this Theseus alone, as", true),
            (Way::Without, "has no copy of its own in the build", false),
        ] {
            for said in [
                not_installed_notice(("b", "i", way), merge, &n),
                mismatch_notice("b", way, merge, None),
            ] {
                assert!(said.contains(says) && !said.contains("main"), "{said}");
                assert_eq!(said.contains("self revert"), back, "{said}");
            }
        }
    }
}

//! Who may sign for the project (issue 180), which is another question than who owns this install.
//!
//! The list is `scripts/keel-signers` on the project's main, and nothing else says it. The keel guard reads it for the
//! commits that acknowledge a finding. Here it answers one question, [`signs`]: is the key this install's clone signs
//! its merges with on it? Two things hang on that:
//!
//! - **the press on a card stands for the guard's acknowledgement** (issue 111) only on an install whose key is listed. Whoever
//!   runs a Theseus says yes to everything on their own machine by their press; that does not make them a signer of
//!   whatever project their clone pushes to;
//! - **other people's pull requests and reports are put before** the owner of such an install alone (`join::takes`).
//!
//! Either class counts: a routine key acks nothing by itself, and a Theseus that signs with it is one of the project's own.
//! Whoever keeps a project of their own from this code puts their key in their list, on their main; no code asks for more.
//! A main with no list has no guard's question to answer, and holds nobody back from a change of their own; and it names nobody who
//! would speak for the project, so nothing of other people's is put before anybody there.

use anyhow::Result;

use super::tree::Place;

/// The list.
pub const LIST: &str = "scripts/keel-signers";
/// The fewest digits of a gpg key's fingerprint that name it.
const DIGITS: usize = 16;

/// What a change to a guarded part is told on an install whose key is not on the list.
pub const NOT_LISTED: &str =
    "it touches what is guarded, and the key this clone signs with is not on this project's list of signers \
     (scripts/keel-signers on main), so a press here cannot stand for a signer's yes. If the project is your own, put your \
     key there, in one commit on your main";

/// Whether the clone at `p` signs with a key that the list on `main` names; none where `main` has no list.
pub fn signs(p: &Place, main: &str) -> Result<Option<bool>> {
    let at = p.git_ok(&p.repo, &["ls-tree", main, "--", LIST])?;
    let Some(blob) = at.split_whitespace().nth(2) else {
        return Ok(None);
    };
    let list = p.git_ok(&p.repo, &["cat-file", "blob", blob])?;
    Ok(Some(p.signing_key().is_some_and(|key| names(&list, &key))))
}

/// Whether `list` names `key`, which is what git's `user.signingkey` holds: a fingerprint or its end, an ssh key itself, or the file
/// one is in.
fn names(list: &str, key: &str) -> bool {
    let key = key.trim();
    let file = || {
        let at = crate::config::expand(key);
        [at.with_extension("pub"), at]
            .iter()
            .find_map(|f| std::fs::read_to_string(f).ok())
    };
    let ssh = |k: &str| {
        let mut words = k.strip_prefix("key::").unwrap_or(k).split_whitespace();
        Some((words.next()?.to_string(), words.next()?.to_string()))
    };
    let own = ssh(key).or_else(|| ssh(&file()?));
    let hex = key
        .trim_start_matches("0x")
        .trim_end_matches('!')
        .to_uppercase();
    let is_hex = hex.len() >= DIGITS && hex.bytes().all(|b| b.is_ascii_hexdigit());
    list.lines()
        .map(|l| l.split('#').next().unwrap_or_default())
        .any(|l| match *l.split_whitespace().collect::<Vec<_>>() {
            // The list's oldest form is a fingerprint alone.
            [fpr] | [_, "gpg", fpr] => is_hex && fpr.to_uppercase().ends_with(&hex),
            [_, "ssh", kind, k, ..] => own
                .as_ref()
                .is_some_and(|(a, b)| (a.as_str(), b.as_str()) == (kind, k)),
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: &str = "# who signs\nroutine gpg 0123456789ABCDEF0123456789ABCDEF01234567\n\
                          signer ssh ssh-ed25519 AAAAC3NzaPLANTED  # held on a device\nsigner none\n";

    #[test]
    fn a_key_is_known_by_every_way_git_names_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("k.pub"),
            "ssh-ed25519 AAAAC3NzaPLANTED a@b\n",
        )
        .unwrap();
        let file = dir.path().join("k").to_string_lossy().into_owned();
        for k in [
            "0123456789ABCDEF0123456789ABCDEF01234567",
            "0x89abcdef01234567",
            "89ABCDEF01234567!",
            "ssh-ed25519 AAAAC3NzaPLANTED me",
            "key::ssh-ed25519 AAAAC3NzaPLANTED",
            &file,
        ] {
            assert!(names(LISTED, k), "{k}");
        }
        for k in [
            "",
            "none",
            "01234567",
            "76543210FEDCBA98",
            "ssh-ed25519 AAAAC3NzaOTHER",
            "/nowhere/k",
            "me@example.com",
        ] {
            assert!(!names(LISTED, k), "{k}");
        }
        assert!(names(
            "0123456789ABCDEF0123456789ABCDEF01234567\n",
            "89ABCDEF01234567"
        ));
    }
}

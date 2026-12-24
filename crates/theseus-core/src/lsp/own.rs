//! What `theseus lsp setup` leaves for Theseus (issue 161), and what is guarded of it.
//!
//! - **`<state>/lsp/lsp.toml`** has the `[lsp]` lines a person would put in Theseus's settings. It is read when the settings say
//!   nothing of `[lsp]` at all ([`read`]); any `[lsp]` there goes before it, one that says `enabled = false` too. It belongs to
//!   one state folder, so a daemon with another one never finds it.
//! - **Three folders are on the floor** ([`floor`]), whether language servers are used or not: that one, the services' settings
//!   (`~/.config/theseus-lsp`: the commands in them run outside a job's walls) and their program (`~/.local/lib/theseus-lsp`).
//! - **Health says once that there is something to set up** ([`offer`]): where nobody has said anything of language servers and
//!   a project of a kind they know is right under the projects folder.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::config::{expand, LspConfig};

/// The folder in the state folder.
pub const DIR: &str = "lsp";
/// The settings in it, and the setup's list of what it wrote.
pub const FILE: &str = "lsp.toml";
pub const SUMS: &str = "setup.sums";

/// The most entries of the projects folder that are looked at for [`offer`].
const LOOKED_AT: usize = 500;

/// What marks a project whose language a server is known for.
const MARKS: [&str; 5] = [
    "Cargo.toml",
    "pyproject.toml",
    "package.json",
    "tsconfig.json",
    "setup.py",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    lsp: LspConfig,
}

/// The setup's folder in the state folder `state`.
pub fn dir(state: &Path) -> PathBuf {
    state.join(DIR)
}

/// What no shell command of a job's sees, and no file tool writes unasked, of the language servers' own files.
pub fn floor(state: &Path) -> Vec<PathBuf> {
    [
        dir(state),
        expand("~/.config/theseus-lsp"),
        expand("~/.local/lib/theseus-lsp"),
    ]
    .into_iter()
    .filter(|p| p.is_absolute())
    .map(|p| theseus_tools::paths::canonical_best_effort(&p))
    .collect()
}

/// The `[lsp]` the setup left in `state`, checked as the settings' own is; none when there is none.
pub fn read(state: &Path) -> Result<Option<LspConfig>> {
    use std::os::unix::fs::MetadataExt;
    let at = dir(state).join(FILE);
    if std::fs::symlink_metadata(dir(state)).is_ok_and(|m| !m.is_dir()) {
        bail!(
            "{} is a link or a file, and has to be a folder",
            dir(state).display()
        );
    }
    let m = match std::fs::symlink_metadata(&at) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        m => m.with_context(|| at.display().to_string())?,
    };
    // SAFETY: getuid(2) takes nothing and cannot fail.
    let me = unsafe { libc::getuid() };
    if !m.is_file() || m.uid() != me || m.mode() & 0o022 != 0 {
        bail!(
            "{} is not a plain file that this user alone may write",
            at.display()
        );
    }
    let text = std::fs::read_to_string(&at).with_context(|| at.display().to_string())?;
    // By its line, never by what stands there: it may be a key.
    let f: File = toml::from_str(&text).map_err(|e| {
        let upto = e.span().map_or(0, |s| s.start.min(text.len()));
        let line = text.as_bytes()[..upto]
            .iter()
            .filter(|b| **b == b'\n')
            .count()
            + 1;
        anyhow::anyhow!("{}: line {line} is not one of [lsp]'s", at.display())
    })?;
    f.lsp.validate().with_context(|| at.display().to_string())?;
    Ok(Some(f.lsp))
}

/// Whether the settings' text says anything of `[lsp]`.
pub fn said(settings: &str) -> bool {
    settings
        .parse::<toml::Table>()
        .is_ok_and(|t| t.contains_key("lsp"))
}

/// The one line that says there is something to set up, for the projects folder `projects`; none when no project there is of
/// a kind a server is known for. One folder deep.
pub(crate) fn offer(projects: Option<&str>) -> Option<String> {
    let dir = expand(projects?);
    let has = std::fs::read_dir(&dir)
        .ok()?
        .take(LOOKED_AT)
        .flatten()
        .any(|e| MARKS.iter().any(|m| e.path().join(m).is_file()));
    has.then(|| {
        format!(
            "off. Code questions about {} would be better with language servers: theseus lsp setup",
            projects.unwrap_or_default().trim_end_matches('/')
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setups_lines_are_read_and_checked_as_the_settings_are() {
        let d = tempfile::tempdir().unwrap();
        assert!(read(d.path()).unwrap().is_none());
        std::fs::create_dir(dir(d.path())).unwrap();
        let at = dir(d.path()).join(FILE);
        let put = |text: &str| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&at, text).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o600)).unwrap();
        };
        put("[lsp]\nenabled = true\nhub = \"/run/user/1000/theseus-lsp/hub.sock\"\n");
        let l = read(d.path()).unwrap().unwrap();
        assert!(l.enabled && l.hub.is_some());
        for bad in [
            "[lsp]\nenabled = true\nhub = \"/tmp/hub.sock\"\n",
            "[lsp]\nenabled = true\n[policy]\n",
            "nothing",
            "[lsp]\nenabled = true\nkey = sk-made-up\n",
        ] {
            put(bad);
            let said = format!("{:#}", read(d.path()).unwrap_err());
            assert!(!said.contains("made-up"), "{said}");
        }
        put("[lsp]\nenabled = true\n");
        std::fs::rename(&at, d.path().join("other")).unwrap();
        std::os::unix::fs::symlink(d.path().join("other"), &at).unwrap();
        assert!(read(d.path()).is_err(), "a link is nobody's word");
    }

    #[test]
    fn the_settings_own_word_is_seen_even_when_it_is_the_default() {
        assert!(!said("[tools]\nenabled = true\n"));
        assert!(said("[lsp]\nenabled = false\n"));
        assert!(said("[lsp.servers.mine]\n"));
    }

    #[test]
    fn it_is_offered_where_there_is_a_project_a_server_is_known_for() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().display().to_string();
        std::fs::create_dir(d.path().join("notes")).unwrap();
        assert_eq!((offer(None), offer(Some(&p))), (None, None));
        std::fs::create_dir(d.path().join("game")).unwrap();
        std::fs::write(d.path().join("game/Cargo.toml"), "").unwrap();
        let said = offer(Some(&p)).unwrap();
        assert!(
            said.contains(&p) && said.ends_with("theseus lsp setup"),
            "{said}"
        );
        assert_eq!(said.lines().count(), 1);
    }
}

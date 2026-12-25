//! Health's line where the command in this terminal and the service are not of one build (issue 175), with what mends it. The
//! commands are often links into the directory of one build, and an install by hand can move the service alone.

use std::path::{Path, PathBuf};

use theseus_protocol::HealthResult;

/// The programs a build has, as they are named among a person's commands.
const PROGRAMS: [&str; 4] = ["theseus", "theseusd", "theseus-tui", "theseus-index"];

/// The commit this program is built from (`build.rs`): only the program has it.
const COMMIT: &str = include_str!(concat!(env!("OUT_DIR"), "/commit"));

/// This command: its build's commit, its program, and the links in `~/.local/bin` that lead beside that program.
pub(crate) struct Mine {
    commit: String,
    program: PathBuf,
    links: Vec<PathBuf>,
}

impl Mine {
    pub(crate) fn here() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(Self::at(COMMIT, program, &home.join(".local/bin")))
    }

    fn at(commit: &str, program: PathBuf, bin: &Path) -> Self {
        let beside = |link: &PathBuf| {
            link.is_symlink()
                && std::fs::canonicalize(link)
                    .is_ok_and(|to| to.parent() == program.parent() && to.is_file())
        };
        let links = PROGRAMS.map(|p| bin.join(p)).into_iter().filter(beside);
        Self {
            links: links.collect(),
            commit: commit.into(),
            program,
        }
    }
}

/// `command: ...`, or nothing where both are of one build, or one of them does not say.
pub(crate) fn command_line(mine: &Mine, h: &HealthResult) -> Option<String> {
    let service = h.build.commit.as_deref().filter(|c| !c.is_empty())?;
    if mine.commit.is_empty() || mine.commit == service || h.binary.path.is_empty() {
        return None;
    }
    let c8 = |c: &str| c.get(..8).unwrap_or(c).to_string();
    let dir = Path::new(&h.binary.path).parent()?;
    let mend = if mine.program.parent() == Some(dir) {
        "What runs has not started again since its programs changed: `systemctl --user restart theseusd`, where it is the service"
            .to_string()
    } else if mine.links.iter().all(|l| l.parent() == Some(dir)) {
        format!("The service's own is {}", dir.join("theseus").display())
    } else {
        let to = |link: &PathBuf| dir.join(link.file_name().unwrap_or_default());
        let one = |link: &PathBuf| format!("ln -sfn {} {}", quoted(&to(link)), quoted(link));
        let all: Vec<String> = mine.links.iter().map(one).collect();
        format!("To have the service's: `{}`", all.join(" && "))
    };
    Some(format!(
        "command: this `theseus` is of build {}, and the service runs {}. {mend}",
        c8(&mine.commit),
        c8(service)
    ))
}

/// A path as a shell takes it back.
fn quoted(p: &Path) -> String {
    let p = p.display().to_string();
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    match p.chars().all(plain) {
        true => p,
        false => format!("'{}'", p.replace('\'', "'\\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health(commit: Option<&str>, program: &str) -> HealthResult {
        let mut h: HealthResult = serde_json::from_value(serde_json::json!({
            "name": "theseusd", "version": "0.0.1", "protocol": "0.1", "uptime_secs": 42, "sessions": 3, "turns": 9,
            "model": "glm-x", "secrets_resolved": [], "provider_errors": 0, "ledger_rows": 1,
            "usage_total": {"input_tokens": 0, "output_tokens": 0,
                            "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0}
        }))
        .unwrap();
        h.build.commit = commit.map(str::to_string);
        h.binary.path = program.into();
        h
    }

    #[test]
    fn a_command_of_another_build_than_the_services_is_named_with_what_mends_it() {
        let dir = tempfile::tempdir().unwrap();
        let top = std::fs::canonicalize(dir.path()).unwrap();
        let (bin, old) = (top.join("bin"), top.join("lib/0a1b2c3d"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&old).unwrap();
        for p in ["theseus", "theseus-tui"] {
            std::fs::write(old.join(p), "").unwrap();
            std::os::unix::fs::symlink(old.join(p), bin.join(p)).unwrap();
        }
        // A file of the person's own is never in the command that is offered.
        std::fs::write(bin.join("theseusd"), "").unwrap();
        let (a, b) = ("0a1b2c3d".repeat(5), "4e5f6a7b".repeat(5));
        let mine = Mine::at(&a, old.join("theseus"), &bin);
        let service = "/usr/local/lib/theseus/4e5f6a7b/theseusd";
        let line = command_line(&mine, &health(Some(&b), service)).unwrap();
        assert_eq!(
            line,
            format!(
                "command: this `theseus` is of build 0a1b2c3d, and the service runs 4e5f6a7b. To have the service's: \
                 `ln -sfn /usr/local/lib/theseus/4e5f6a7b/theseus {0}/theseus && \
                 ln -sfn /usr/local/lib/theseus/4e5f6a7b/theseus-tui {0}/theseus-tui`",
                bin.display()
            )
        );
        // One build, or a daemon that does not say its own: nothing.
        assert_eq!(command_line(&mine, &health(Some(&a), service)), None);
        assert_eq!(command_line(&mine, &health(None, service)), None);
        // The service was not started again; and a command that is no link.
        let beside = old.join("theseusd").display().to_string();
        let line = command_line(&mine, &health(Some(&b), &beside)).unwrap();
        assert!(
            line.contains("`systemctl --user restart theseusd`"),
            "{line}"
        );
        let own = Mine::at(&a, top.join("target/theseus"), &bin);
        let line = command_line(&own, &health(Some(&b), service)).unwrap();
        assert!(
            line.ends_with("The service's own is /usr/local/lib/theseus/4e5f6a7b/theseus"),
            "{line}"
        );
    }
}

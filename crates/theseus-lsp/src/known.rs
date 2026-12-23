//! The languages a server may be found for, by a file's extension, and how the project a file is in is found (issues 144,
//! 161). One table for the three known by name ([`KNOWN`]); any other is a person's own entry in the hub's file, which the
//! hub writes beside its socket ([`Language`], [`file_beside`]) for a client that meets an extension the table has not.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A language as a hub serves it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Language {
    /// Its name in the hub's file, and in an ask.
    pub name: String,
    /// The extensions of its files, without the dot.
    pub extensions: Vec<String>,
    /// The files that mark a project's root: of the first that is found going up from a file, the nearest.
    pub root_files: Vec<String>,
}

/// One the table has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

/// The languages known by name. How their projects are found is each build tool's own rule (theseus-core's `lsp::hub`).
pub const KNOWN: [Known; 3] = [
    Known {
        name: "rust",
        extensions: &["rs"],
    },
    Known {
        name: "python",
        extensions: &["py", "pyi"],
    },
    Known {
        name: "typescript",
        extensions: &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"],
    },
];

/// The known language `name`.
pub fn known(name: &str) -> Option<Known> {
    KNOWN.into_iter().find(|k| k.name == name)
}

impl Known {
    /// It, as a hub's file would name it.
    pub fn language(self) -> Language {
        Language {
            name: self.name.into(),
            extensions: self.extensions.iter().map(|e| e.to_string()).collect(),
            root_files: Vec::new(),
        }
    }
}

/// Where the hub at `socket` says which languages it has.
pub fn file_beside(socket: &Path) -> PathBuf {
    socket.with_file_name("hub-languages.json")
}

/// The language of the file `path`: a known one, else one the hub at `socket` says it has. A hub that is not there, or is
/// older than this, has none beside the known.
pub fn language_of(path: &Path, socket: &Path) -> Option<Language> {
    let ext = path.extension()?.to_str()?;
    if let Some(k) = KNOWN.into_iter().find(|k| k.extensions.contains(&ext)) {
        return Some(k.language());
    }
    let text = std::fs::read(file_beside(socket)).ok()?;
    let all: Vec<Language> = serde_json::from_slice(&text).ok()?;
    all.into_iter()
        .find(|l| l.extensions.iter().any(|e| e == ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_language_is_a_known_one_or_the_hubs_own() {
        let d = tempfile::tempdir().unwrap();
        let hub = d.path().join("hub.sock");
        let of = |f: &str| language_of(Path::new(f), &hub).map(|l| l.name);
        assert_eq!(of("/p/a.rs").as_deref(), Some("rust"));
        assert_eq!(of("/p/a.mjs").as_deref(), Some("typescript"));
        assert_eq!(of("/p/a.go"), None, "no hub says it has it");
        std::fs::write(
            file_beside(&hub),
            r#"[{"name":"go","extensions":["go"],"root_files":["go.mod"],"later":1},{"name":"mine","extensions":["rs"]}]"#,
        )
        .unwrap();
        assert_eq!(of("/p/a.go").as_deref(), Some("go"));
        assert_eq!(of("/p/a.rs").as_deref(), Some("rust"), "a known one stays");
        assert_eq!(of("/p/Makefile"), None);
        std::fs::write(file_beside(&hub), "not json").unwrap();
        assert_eq!(of("/p/a.go"), None);
    }
}

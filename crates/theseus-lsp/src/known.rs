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

/// The most of a hub's word on its languages that is read.
const LARGEST: u64 = 256 * 1024;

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
    let file = file_beside(socket);
    let m = std::fs::metadata(&file).ok()?;
    let text = (m.is_file() && m.len() <= LARGEST).then(|| std::fs::read(&file).ok())??;
    let all: Vec<Language> = serde_json::from_slice(&text).ok()?;
    all.into_iter()
        .find(|l| l.extensions.iter().any(|e| e == ext))
}

/// The most folders above a file that are looked at for a workspace's marker.
const MOST_UP: usize = 40;

/// Whether the file `manifest` has the line `table`: it opens that TOML table.
fn opens(manifest: &Path, table: &str) -> bool {
    std::fs::read_to_string(manifest).is_ok_and(|t| t.lines().any(|l| l.trim() == table))
}

/// Whether the folder `d` is the root of a workspace of JavaScript packages.
fn of_packages(d: &Path) -> bool {
    d.join("pnpm-workspace.yaml").is_file()
        || std::fs::read_to_string(d.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .is_some_and(|v| v.get("workspaces").is_some())
}

/// The workspace root of the file `at` (resolved) in `language`, as its build tool finds it (each rule: theseus-core's `lsp::hub`), or by its
/// root files where a person added it; never above `home`.
pub fn workspace_of(at: &Path, language: &Language, home: Option<&Path>) -> Option<PathBuf> {
    let dir = at.parent()?;
    // Bounded by the home folder only for a file under it.
    let home = home.filter(|h| at.starts_with(h));
    let ups: Vec<&Path> = dir
        .ancestors()
        .take(MOST_UP)
        .take_while(|d| home.is_none_or(|h| d.starts_with(h) && *d != h))
        .collect();
    let has = |d: &Path, names: &[&str]| names.iter().any(|n| d.join(n).is_file());
    // The outermost folder that `is` one, else the nearest with a file of `names`.
    let found = |is: &dyn Fn(&Path) -> bool, names: &[&str]| {
        let outer = ups.iter().rev().find(|d| is(d));
        outer
            .or_else(|| ups.iter().find(|d| has(d, names)))
            .map(|d| d.to_path_buf())
    };
    // A project with no file that says it is one: its checkout, so that its folders import each other.
    let bare = || {
        let top = (ups.iter()).find(|d| std::fs::symlink_metadata(d.join(".git")).is_ok());
        Some(top.copied().unwrap_or(dir).to_path_buf())
    };
    match language.name.as_str() {
        "rust" => found(
            &|d| opens(&d.join("Cargo.toml"), "[workspace]"),
            &["Cargo.toml"],
        ),
        "python" => found(
            &|d| opens(&d.join("pyproject.toml"), "[tool.uv.workspace]"),
            &["pyproject.toml", "ty.toml", "setup.py", "setup.cfg"],
        )
        .or_else(bare),
        "typescript" => found(&of_packages, &["tsconfig.json", "package.json"]).or_else(bare),
        // One a person added: the nearest folder with its first root file, else with its second, ...
        _ => (language.root_files.iter())
            .find_map(|f| ups.iter().find(|d| d.join(f).is_file()))
            .map(|d| d.to_path_buf())
            .or_else(bare),
    }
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

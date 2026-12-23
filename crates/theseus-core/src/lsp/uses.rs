//! What a Python or TypeScript server is asked besides the question itself, so that its answer is right (issue 154).
//!
//! - **TypeScript's server knows the uses in the projects it has open, and no others** (measured, TypeScript 7.1): a
//!   function's references leave out a package beside it, and every file that is in no `tsconfig.json` (most tests), until
//!   one of its files is open, and it does not say so. So before a question about uses, the checkout's files that hold the
//!   name as a word are opened ([`Board::uses_opened`]): one of each project first, then the rest, within [`MOST`].
//! - **An error for want of a package** is taken out of a file's list and said in one line ([`Board::parted`], `lang`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_lsp::FileDiagnostics;

use super::lang::{
    apart, declared, in_roots, mapped, mappings, missing, of_a_package, own_roots, places_of,
    wants_a_project, Lang, Sees,
};
use super::mirror::View;
use super::readable::Readable;
use super::{Asked, Board, Live};

/// The most files opened for one question: under the client's own bound of open documents, so none is closed for another.
const MOST: usize = 48;

/// Whether an error says that a file an `include!` names could not be loaded, and the file is there: rust-analyzer does not
/// follow a path with a `..` in it, and said so of every edit of the file, as if the edit had made it (issue 162). It names the
/// path as the `include!` does, from the file's own folder, `dir`, or whole.
fn loads_after_all(message: &str, dir: &Path) -> bool {
    let Some(rest) = message.strip_prefix("failed to load file `") else {
        return false;
    };
    let path = rest.split('`').next().unwrap_or_default();
    !path.is_empty() && dir.join(path).is_file()
}

impl Board {
    /// Have `at`'s server open the files of its checkout that may use `name`, when it answers only for what is open.
    /// Best effort: a file that does not open is left to the answer's text mentions.
    pub(super) async fn uses_opened(&self, at: &Asked, reader: &Readable, name: &str) {
        if Lang::of(&at.live.entry) != Lang::TypeScript {
            return;
        }
        let (root, exts, r, n) = (
            at.view.root(&at.live).to_path_buf(),
            at.live.entry.extensions.clone(),
            reader.clone(),
            name.to_string(),
        );
        let found = tokio::task::spawn_blocking(move || {
            let mut files: Vec<PathBuf> = super::refs_group::lexical(&root, &exts, &r, &n)
                .0
                .into_iter()
                .map(|(p, ..)| p)
                .collect();
            files.dedup();
            by_project(&root, files)
        })
        .await
        .unwrap_or_default();
        for p in found.into_iter().take(MOST) {
            if let Some(p) = at.view.theirs(&p).await {
                let _ = at.live.client.open(&p).await;
            }
        }
    }

    /// `d`, the diagnostics of `ask` (as `live` knows the file), as they are told: its words in `view`'s paths, and what
    /// it says only for want of a package or a project taken out and said in a line ([`FileDiagnostics::aside`]).
    pub(super) async fn parted(
        &self,
        live: &Arc<Live>,
        view: &View,
        ask: &Path,
        d: &mut FileDiagnostics,
    ) {
        for i in &mut d.items {
            i.message = view.said(std::mem::take(&mut i.message));
        }
        let lang = Lang::of(&live.entry);
        if lang == Lang::Rust {
            let dir = ask.parent().unwrap_or(ask);
            d.items.retain(|i| !loads_after_all(&i.message, dir));
        }
        if !matches!(lang, Lang::Python | Lang::TypeScript) || d.items.is_empty() {
            return;
        }
        let packages = live.client.broker().and_then(|b| b.packages);
        let mut sees = Sees::of(packages.as_ref(), view.mirrored());
        if lang == Lang::TypeScript && wants_a_project(&d.items) && no_project(live, ask).await {
            sees = Sees::Loose;
        }
        if sees == Sees::All {
            return;
        }
        let modules: BTreeSet<String> = d
            .items
            .iter()
            .filter_map(|i| missing(lang, i))
            .map(String::from)
            .collect();
        let (root, here) = (live.root().to_path_buf(), view.root(live).to_path_buf());
        let file = ask.strip_prefix(&root).map(|rel| here.join(rel));
        let (python, sees2) = (lang == Lang::Python, sees.clone());
        let own: Vec<String> = tokio::task::spawn_blocking(move || match python {
            true => own_python(modules, packages.as_ref(), &root, &here),
            false => own_typescript(modules, &sees2, &file.unwrap_or(here)),
        })
        .await
        .unwrap_or_default();
        let is_own = |m: &str| own.iter().any(|o| o == m);
        let a = apart(lang, std::mem::take(&mut d.items), &sees, &is_own);
        d.aside = a.line(&sees).map(|l| view.said(l));
        d.items = a.kept;
    }
}

/// Those of `modules` that are the Python project's own: one its folders hold, in the checkout `here` or in the served one
/// (`root`), or that the checkout's last commit held: a module just deleted is the project's still, and its importers'
/// errors are real (review r4, B2).
fn own_python(
    modules: BTreeSet<String>,
    p: Option<&theseus_lsp::broker::Packages>,
    root: &Path,
    here: &Path,
) -> Vec<String> {
    let (mine, served) = (own_roots(p, root, here), own_roots(p, root, root));
    let top = theseus_tools::worktree::checkout_of(here);
    modules
        .into_iter()
        .filter(|m| {
            in_roots(&mine, m)
                || in_roots(&served, m)
                || top.as_ref().is_some_and(|t| {
                    let rels: Vec<PathBuf> = places_of(&mine, m)
                        .iter()
                        .filter_map(|p| p.strip_prefix(t).ok().map(Path::to_path_buf))
                        .collect();
                    theseus_tools::worktree::committed(t, &rels)
                })
        })
        .collect()
}

/// Those of `modules` that are the TypeScript project's own, for a question about `file`: what no `package.json` above it
/// names, and what a `tsconfig.json` maps to a folder of the project's. None for a file in no project, whose own names for
/// its folders are unknown.
fn own_typescript(modules: BTreeSet<String>, sees: &Sees, file: &Path) -> Vec<String> {
    if *sees == Sees::Loose || modules.is_empty() {
        return Vec::new();
    }
    let top = theseus_tools::worktree::checkout_of(file);
    let up = || {
        file.ancestors()
            .skip(1)
            .take_while(|d| top.as_ref().is_none_or(|t| d.starts_with(t)))
    };
    let named = declared(up(), matches!(sees, Sees::None(_)));
    let mappings = mappings(up());
    modules
        .into_iter()
        .filter(|m| !of_a_package(m, &named) || mapped(&mappings, m))
        .collect()
}

/// Whether TypeScript's server has `ask` in no `tsconfig.json`'s project, as it says itself.
async fn no_project(live: &Arc<Live>, ask: &Path) -> bool {
    let Ok(uri) = live.client.uri(ask) else {
        return false;
    };
    let params = json!({ "textDocument": { "uri": uri } });
    let within = std::time::Duration::from_secs(2);
    let got = live
        .client
        .request_within("custom/projectInfo", params, within)
        .await;
    got.is_ok_and(|v| v.get("configFilePath").and_then(Value::as_str) == Some(""))
}

/// `files` (of the checkout at `root`), one of each project first: each named by the nearest folder above the file with a
/// `tsconfig.json`.
fn by_project(root: &Path, files: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut known: BTreeMap<PathBuf, bool> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for f in files {
        let project = f
            .ancestors()
            .skip(1)
            .take_while(|d| d.starts_with(root))
            .find(|d| {
                *known
                    .entry(d.to_path_buf())
                    .or_insert_with(|| d.join("tsconfig.json").is_file())
            })
            .map(Path::to_path_buf);
        match seen.insert(project) {
            true => first.push(f),
            false => rest.push(f),
        }
    }
    first.append(&mut rest);
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file that an `include!` names and that is there is no error, however the path is written; one that is not there is.
    #[test]
    fn a_file_that_is_there_was_loaded_after_all() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("one/src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(d.path().join("shared.rs"), "").unwrap();
        let is = |path: &str| loads_after_all(&format!("failed to load file `{path}`"), &src);
        assert!(is("../../shared.rs"));
        assert!(is(&d.path().join("shared.rs").display().to_string()));
        assert!(!is("../../gone.rs") && !is(""));
        assert!(!loads_after_all("no such value in this scope", &src));
    }

    /// A module of the project's own that was deleted is its own still: by the served checkout, and by the last commit.
    #[test]
    fn a_deleted_module_is_the_projects_still() {
        if !crate::tests_lsp_overlay::have_git() {
            return;
        }
        let t = tempfile::tempdir().unwrap();
        let w = t.path().canonicalize().unwrap();
        let (served, lane) = (w.join("served"), w.join("lane"));
        for d in [&served, &lane] {
            std::fs::create_dir_all(d.join("src")).unwrap();
        }
        std::fs::write(served.join("util.py"), "").unwrap();
        for f in ["src/tool.py", "keep.py"] {
            std::fs::write(lane.join(f), "").unwrap();
        }
        let git = |a: &[&str]| crate::tests_lsp_overlay::git(&lane, a);
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "first"]);
        std::fs::remove_file(lane.join("src/tool.py")).unwrap();
        let all = ["util.value", "tool", "keep", "numpy"].map(String::from);
        assert_eq!(
            own_python(all.into(), None, &served, &lane),
            ["keep", "tool", "util.value"]
        );
    }

    #[test]
    fn one_file_of_each_project_comes_first() {
        let t = tempfile::tempdir().unwrap();
        let w = t.path();
        for p in ["a", "b"] {
            std::fs::create_dir_all(w.join(p).join("src")).unwrap();
            std::fs::write(w.join(p).join("tsconfig.json"), "{}").unwrap();
        }
        let files = ["a/src/1.ts", "a/src/2.ts", "b/src/3.ts", "x/4.ts", "x/5.ts"];
        let got = by_project(w, files.iter().map(|f| w.join(f)).collect());
        let got: Vec<String> = got
            .iter()
            .map(|p| p.strip_prefix(w).unwrap().display().to_string())
            .collect();
        assert_eq!(
            got,
            ["a/src/1.ts", "b/src/3.ts", "x/4.ts", "a/src/2.ts", "x/5.ts"]
        );
    }
}

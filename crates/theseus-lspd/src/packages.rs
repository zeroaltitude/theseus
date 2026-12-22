//! Where a Python or TypeScript project's installed packages are (issue 154), found once, at the broker's start.
//!
//! A server that cannot find them says "cannot resolve import" of every package, and an edit would be told errors it did
//! not make. A fresh git worktree has none: its `.venv` and `node_modules` are in the main checkout. So:
//!
//! - **the project's own** first: the environment ty's configuration names, when it is there; a `.venv` (or `venv`) or
//!   `node_modules` in the root or a folder above it, up to its checkout's top;
//! - else, in a git worktree, **the main checkout's**, at the same place ([`Found::Borrowed`]);
//! - else none, which the broker says ([`Packages::say`]), and no answer calls such an import an error.
//!
//! For ty they are settings of its own (`configuration.environment.python`). A main checkout's environment installs the
//! workspace's own packages from the main checkout's folders, so the worktree's are named before them
//! (`configuration.environment.root`): the members of a uv workspace, and each folder its `.pth` files name. A project
//! whose own `[tool.ty.src] include` leaves files out of its checks has ty see them all: it would find no use in them and
//! call them free of errors unread. Its rules stay its own.
//!
//! TypeScript's server has no setting for a `node_modules` elsewhere: the broker links it into the view (`view`).
//! Nothing of a project is run.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use theseus_lsp::broker::{Found, Packages};

/// The most folders a workspace's member patterns may name.
const MEMBERS: usize = 400;

/// The most bytes read of a manifest or a `.pth` file.
const MOST: u64 = 4 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Python,
    TypeScript,
}

/// The kind of project a server of these LSP language ids reads; none for any other.
pub fn kind_of(languages: &[String]) -> Option<Kind> {
    let has = |n: &str| languages.iter().any(|l| l == n);
    match () {
        () if has("python") => Some(Kind::Python),
        () if has("typescript") || has("javascript") => Some(Kind::TypeScript),
        () => None,
    }
}

/// What was found, and what the server is told for it.
#[derive(Debug, Clone, Default)]
pub struct Installed {
    pub said: Packages,
    /// The server's settings, under those of the service's file.
    pub settings: Value,
    /// The main checkout whose `node_modules` the root lacks.
    pub modules_from: Option<PathBuf>,
}

/// The git working tree that holds `at`: the nearest folder at or above it with a `.git`, else `at` itself.
pub fn top_of(at: &Path) -> PathBuf {
    at.ancestors()
        .find(|d| std::fs::symlink_metadata(d.join(".git")).is_ok())
        .unwrap_or(at)
        .to_path_buf()
}

/// The main checkout of the git worktree at `top`; none for a checkout with a store of its own. Read from git's own
/// files, and believed only when the store names this worktree back.
pub fn main_of(top: &Path) -> Option<PathBuf> {
    let dot = top.join(".git");
    let said = text_of(&dot)?;
    let dir = top.join(said.strip_prefix("gitdir:")?.trim());
    let back = PathBuf::from(text_of(&dir.join("gitdir"))?.trim());
    if dir.join(back).canonicalize().ok()? != dot.canonicalize().ok()? {
        return None;
    }
    let common = dir
        .join(text_of(&dir.join("commondir"))?.trim())
        .canonicalize()
        .ok()?;
    let main = common.parent()?;
    (common.file_name()? == ".git" && main != top).then(|| main.to_path_buf())
}

fn text_of(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_file() || m.len() > MOST {
        return None;
    }
    std::fs::read_to_string(p).ok()
}

fn toml_of(p: &Path) -> Option<toml::Table> {
    text_of(p)?.parse().ok()
}

/// The first of `names` that `ok` accepts, in `root` or a folder above it, up to `top`.
fn above(root: &Path, top: &Path, names: &[&str], ok: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    root.ancestors()
        .take_while(|d| d.starts_with(top))
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| ok(p))
}

/// What the project at `root` has installed, and where. `view`: its server reads a view of the root, which an
/// environment's own references to the project's folders lead out of.
pub fn find(kind: Kind, root: &Path, view: bool) -> Installed {
    let top = top_of(root);
    let main = main_of(&top);
    let there = main
        .as_ref()
        .and_then(|m| Some(m.join(root.strip_prefix(&top).ok()?)));
    match kind {
        Kind::Python => python(root, &top, main.as_deref(), there.as_deref(), view),
        Kind::TypeScript => typescript(root, &top, main.as_deref(), there.as_deref()),
    }
}

fn say(found: Found, what: &str, at: Option<&Path>, root: &Path, main: Option<&Path>) -> String {
    match (found, at, main) {
        (Found::Own, ..) => String::new(),
        (Found::Borrowed, Some(at), _) => format!(
            "this worktree has no {what} of its own: the main checkout's is used, {}",
            at.display()
        ),
        (_, _, Some(main)) => format!(
            "no {what} was found in {} or its main checkout {}",
            root.display(),
            main.display()
        ),
        _ => format!("no {what} was found in {}", root.display()),
    }
}

fn python(
    root: &Path,
    top: &Path,
    main: Option<&Path>,
    there: Option<&Path>,
    view: bool,
) -> Installed {
    let names = [".venv", "venv"];
    let is = |p: &Path| p.join("pyvenv.cfg").is_file();
    let ty = ty_config(root);
    let set = |t: &str, k: &str| ty.get(t).and_then(|v| v.get(k)).is_some();
    // The environment the project names itself, wherever it is: the first word on what it is checked with.
    let named = ty
        .get("environment")
        .and_then(|e| e.get("python"))
        .and_then(toml::Value::as_str);
    let named_in = |d: &Path| named.map(|n| d.join(n)).filter(|p| p.exists());
    let theirs = named_in(root);
    let own = theirs.clone().or_else(|| above(root, top, &names, is));
    let (found, at) = match (&own, main.zip(there)) {
        (Some(p), _) => (Found::Own, Some(p.clone())),
        (None, Some((m, t))) => match named_in(t).or_else(|| above(t, m, &names, is)) {
            Some(p) => (Found::Borrowed, Some(p)),
            None => (Found::None, None),
        },
        (None, None) => (Found::None, None),
    };
    let mut env = serde_json::Map::new();
    // One the project's configuration names, or ty finds by itself, is left to them.
    let left = theirs.is_some() || at == Some(root.join(".venv"));
    if let Some(p) = at.as_ref().filter(|_| !left) {
        env.insert("python".into(), json!(p));
    }
    let mut roots = Vec::new();
    if (found != Found::Own || view) && !set("environment", "root") {
        let from = match found {
            Found::Own => Some(top),
            _ => main,
        };
        roots = own_folders(root, top, from, at.as_deref());
        if !roots.is_empty() {
            env.insert("root".into(), json!(roots));
        }
    }
    let mut configuration = serde_json::Map::new();
    if !env.is_empty() {
        configuration.insert("environment".into(), Value::Object(env));
    }
    if set("src", "include") {
        configuration.insert("src".into(), json!({ "include": ["**"] }));
    }
    let what = "Python environment (.venv)";
    Installed {
        said: Packages {
            found,
            say: say(found, what, at.as_deref(), root, main),
            at,
            roots,
        },
        settings: match configuration.is_empty() {
            true => Value::Null,
            false => json!({ "ty": { "configuration": configuration } }),
        },
        modules_from: None,
    }
}

/// ty's configuration as the project at `root` writes it: `ty.toml`, else `pyproject.toml`'s `[tool.ty]`.
fn ty_config(root: &Path) -> toml::Table {
    if let Some(t) = toml_of(&root.join("ty.toml")) {
        return t;
    }
    toml_of(&root.join("pyproject.toml"))
        .and_then(|t| t.get("tool")?.get("ty")?.as_table().cloned())
        .unwrap_or_default()
}

/// The project's own import roots, as ty would find them by itself and then the folders its packages are installed from:
/// a uv workspace's members, and each folder of the checkout `main` that `venv`'s `.pth` files name, as `root`'s own. Empty
/// when there are none of the last two: ty's own rule is then enough.
fn own_folders(root: &Path, top: &Path, main: Option<&Path>, venv: Option<&Path>) -> Vec<PathBuf> {
    let mut own = Vec::new();
    for m in members(root) {
        let src = m.join("src");
        own.push(if src.is_dir() { src } else { m });
    }
    if let (Some(main), Some(venv)) = (main, venv) {
        for line in pth_lines(venv) {
            let Ok(rel) = Path::new(&line).strip_prefix(main) else {
                continue;
            };
            let here = top.join(rel);
            if here.is_dir() {
                own.push(here);
            }
        }
    }
    if own.is_empty() {
        return own;
    }
    let mut out = vec![root.to_path_buf()];
    for d in ["src", "python", "tests"] {
        let d = root.join(d);
        if d.is_dir() && !d.join("__init__.py").is_file() {
            out.push(d);
        }
    }
    for d in own {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// The folders of the uv workspace whose root is `root`: `members`, less `exclude`. A pattern's last name may hold `*`.
fn members(root: &Path) -> Vec<PathBuf> {
    let Some(t) = toml_of(&root.join("pyproject.toml")) else {
        return Vec::new();
    };
    let ws = t
        .get("tool")
        .and_then(|t| t.get("uv"))
        .and_then(|t| t.get("workspace"));
    let list = |k: &str| -> Vec<PathBuf> {
        ws.and_then(|w| w.get(k))
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .flat_map(|p| matching(root, p))
            .take(MEMBERS)
            .collect()
    };
    let out = list("exclude");
    let mut all = list("members");
    all.retain(|m| !out.contains(m));
    all
}

/// The folders under `root` that `pattern` names: plain names, and `*` for any whole name.
fn matching(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut at = vec![root.to_path_buf()];
    for part in pattern.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." || at.len() > MEMBERS {
            return Vec::new();
        }
        at = match part {
            "*" | "**" => at
                .iter()
                .filter_map(|d| std::fs::read_dir(d).ok())
                .flat_map(|d| d.flatten().map(|e| e.path()))
                .collect(),
            name => at.iter().map(|d| d.join(name)).collect(),
        };
        at.retain(|d| d.is_dir());
        at.sort();
    }
    at
}

/// Each absolute path that a `.pth` file of `venv`'s site-packages names.
fn pth_lines(venv: &Path) -> Vec<String> {
    let dirs = std::fs::read_dir(venv.join("lib"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("site-packages"));
    let files = dirs
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "pth"));
    let mut out: Vec<String> = files
        .filter_map(|p| text_of(&p))
        .flat_map(|t| t.lines().map(String::from).collect::<Vec<_>>())
        .filter(|l| l.starts_with('/'))
        .collect();
    out.sort();
    out.dedup();
    out
}

fn typescript(root: &Path, top: &Path, main: Option<&Path>, there: Option<&Path>) -> Installed {
    let names = ["node_modules"];
    let own = above(root, top, &names, Path::is_dir);
    let (found, at) = match (own, main.zip(there)) {
        (Some(p), _) => (Found::Own, Some(p)),
        (None, Some((m, t))) => match above(t, m, &names, Path::is_dir) {
            Some(p) => (Found::Borrowed, Some(p)),
            None => (Found::None, None),
        },
        (None, None) => (Found::None, None),
    };
    // Its server would otherwise run `npm install @types/...` by itself for a package without types, and tell npm's
    // registry which packages the project uses (measured: TypeScript 7.1).
    let quiet =
        json!({ "js/ts": { "tsserver": { "automaticTypeAcquisition": { "enabled": false } } } });
    Installed {
        said: Packages {
            found,
            say: say(found, "node_modules", at.as_deref(), root, main),
            at,
            roots: Vec::new(),
        },
        settings: quiet,
        modules_from: main
            .filter(|_| found == Found::Borrowed)
            .map(Path::to_path_buf),
    }
}

/// `under` with `over` laid on it: a table's keys one by one, anything else `over`'s.
pub fn laid(under: Value, over: Value) -> Value {
    match (under, over) {
        (Value::Object(mut a), Value::Object(b)) => {
            for (k, v) in b {
                let was = a.remove(&k).unwrap_or(Value::Null);
                a.insert(k, laid(was, v));
            }
            Value::Object(a)
        }
        (a, Value::Null) => a,
        (_, b) => b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(at: &Path, files: &[(&str, &str)]) {
        for (f, t) in files {
            let p = at.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
    }

    /// A main checkout and a git worktree of it, as git writes the two.
    fn pair(d: &Path) -> (PathBuf, PathBuf) {
        let d = d.canonicalize().unwrap();
        let (main, wt) = (d.join("main"), d.join("lane"));
        let back = format!("{}/.git\n", wt.display());
        write(
            &main,
            &[
                (".git/worktrees/lane/commondir", "../..\n"),
                (".git/worktrees/lane/gitdir", &back),
            ],
        );
        let to = format!("gitdir: {}/.git/worktrees/lane\n", main.display());
        write(&wt, &[(".git", &to)]);
        (main, wt)
    }

    #[test]
    fn a_worktrees_main_checkout_is_believed_only_when_it_names_the_worktree_back() {
        let d = tempfile::tempdir().unwrap();
        let (main, wt) = pair(d.path());
        assert_eq!(main_of(&wt), Some(main.clone()));
        assert_eq!(main_of(&main), None);
        write(
            &main,
            &[(".git/worktrees/lane/gitdir", "/nowhere/else/.git\n")],
        );
        assert_eq!(main_of(&wt), None, "another worktree's entry");
    }

    /// A worktree with no environment has the main checkout's, and its own workspace members before that one's.
    #[test]
    fn a_worktree_takes_the_main_checkouts_environment_and_its_own_packages() {
        let d = tempfile::tempdir().unwrap();
        let (main, wt) = pair(d.path());
        let project = "[tool.uv.workspace]\nmembers = [\"packages/*\", \"extra\"]\nexclude = [\"packages/old\"]\n\
                       [tool.ty.src]\ninclude = [\"packages/one\"]\n";
        for at in [&main, &wt] {
            write(
                at,
                &[
                    ("pyproject.toml", project),
                    ("packages/one/src/one/__init__.py", ""),
                    ("packages/old/old.py", ""),
                    ("extra/extra.py", ""),
                    ("tools/lib/t.py", ""),
                ],
            );
        }
        let none = find(Kind::Python, &wt, false);
        assert_eq!(none.said.found, Found::None);
        assert!(
            none.said
                .say
                .starts_with("no Python environment (.venv) was found in ")
                && none.said.say.contains("or its main checkout"),
            "{}",
            none.said.say
        );
        assert!(none.said.roots.contains(&wt.join("packages/one/src")));

        let site = ".venv/lib/python3.12/site-packages";
        let pth = format!("{0}/tools/lib\n/nowhere/x\nimport os\n", main.display());
        write(
            &main,
            &[
                (".venv/pyvenv.cfg", ""),
                (&format!("{site}/_tools.pth"), &pth),
            ],
        );
        let got = find(Kind::Python, &wt, false);
        assert_eq!(got.said.found, Found::Borrowed);
        assert_eq!(got.said.at, Some(main.join(".venv")));
        let c = &got.settings["ty"]["configuration"];
        assert_eq!(c["environment"]["python"], json!(main.join(".venv")));
        assert_eq!(
            c["environment"]["root"],
            json!([
                wt,
                wt.join("packages/one/src"),
                wt.join("extra"),
                wt.join("tools/lib")
            ])
        );
        assert_eq!(c["src"]["include"], json!(["**"]));

        // The main checkout's own is ty's to find, and only the include is said.
        let own = find(Kind::Python, &main, false);
        assert_eq!((own.said.found, own.said.say.as_str()), (Found::Own, ""));
        assert_eq!(
            own.settings,
            json!({ "ty": { "configuration": { "src": { "include": ["**"] } } } })
        );
    }

    /// The environment a project names is its own wherever it is, and the main checkout's never takes its place; one it
    /// names that this worktree does not have is looked for in the main checkout under that name.
    #[test]
    fn the_environment_a_project_names_is_used() {
        let d = tempfile::tempdir().unwrap();
        let (main, wt) = pair(d.path());
        let away = d.path().canonicalize().unwrap().join("envs/lane");
        write(&main, &[(".venv/pyvenv.cfg", ""), ("env/pyvenv.cfg", "")]);
        std::fs::create_dir_all(&away).unwrap();
        let toml = format!("[environment]\npython = {:?}\n", away.display().to_string());
        write(&wt, &[("ty.toml", &toml)]);
        let got = find(Kind::Python, &wt, false);
        assert_eq!((got.said.found, got.said.at), (Found::Own, Some(away)));
        assert_eq!(got.settings, Value::Null);
        write(&wt, &[("ty.toml", "[environment]\npython = \"env\"\n")]);
        let got = find(Kind::Python, &wt, false);
        assert_eq!(
            (got.said.found, got.said.at),
            (Found::Borrowed, Some(main.join("env")))
        );
        assert_eq!(
            got.settings["ty"]["configuration"]["environment"]["python"],
            json!(main.join("env"))
        );
    }

    #[test]
    fn an_environment_above_the_root_is_named_and_a_projects_own_roots_are_left() {
        let d = tempfile::tempdir().unwrap();
        let top = d.path().canonicalize().unwrap();
        std::fs::create_dir(top.join(".git")).unwrap();
        write(
            &top,
            &[
                ("venv/pyvenv.cfg", ""),
                (
                    "app/pyproject.toml",
                    "[tool.ty.environment]\nroot = [\"lib\"]\n",
                ),
            ],
        );
        let got = find(Kind::Python, &top.join("app"), false);
        assert_eq!(got.said.found, Found::Own);
        assert_eq!(
            got.settings,
            json!({ "ty": { "configuration": { "environment": { "python": top.join("venv") } } } })
        );
    }

    #[test]
    fn a_worktrees_node_modules_are_the_main_checkouts_and_nothing_is_fetched() {
        let d = tempfile::tempdir().unwrap();
        let (main, wt) = pair(d.path());
        write(&wt, &[("web/package.json", "{}")]);
        let none = find(Kind::TypeScript, &wt.join("web"), false);
        assert_eq!(none.said.found, Found::None);
        write(&main, &[("web/node_modules/zod/package.json", "{}")]);
        let got = find(Kind::TypeScript, &wt.join("web"), false);
        assert_eq!(got.said.found, Found::Borrowed);
        assert_eq!(got.modules_from, Some(main.clone()));
        assert!(got.said.say.contains("the main checkout's is used"));
        let off = &got.settings["js/ts"]["tsserver"]["automaticTypeAcquisition"]["enabled"];
        assert_eq!(*off, json!(false));
        let own = find(Kind::TypeScript, &main.join("web"), false);
        assert_eq!((own.said.found, own.modules_from), (Found::Own, None));
    }

    #[test]
    fn the_files_settings_are_laid_over_what_was_found() {
        let found = json!({ "ty": { "configuration": { "environment": { "python": "/a", "root": ["x"] } } } });
        let file =
            json!({ "ty": { "configuration": { "environment": { "python": "/b" } }, "x": 1 } });
        assert_eq!(
            laid(found, file),
            json!({ "ty": { "configuration": { "environment": { "python": "/b", "root": ["x"] } }, "x": 1 } })
        );
        assert_eq!(laid(json!({ "a": 1 }), Value::Null), json!({ "a": 1 }));
    }
}

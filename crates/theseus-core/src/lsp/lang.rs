//! What differs between the languages the servers answer for (issue 154): which files a checkout's question lays over,
//! which it never does, and which errors a server gives only because it cannot see a project's packages.
//!
//! **An edit is never blamed for a package that is not installed.** A fresh worktree has no environment of its own: its
//! broker finds the main checkout's ([`Packages`]), and where there is none, or a package is not in it, "cannot resolve"
//! is a word about the machine. Such errors are taken out of a file's list and said in one line, by name, so that a
//! mistyped import is still seen ([`apart`]). Kept as errors: an import of the project's own module, and everything in a
//! project whose own packages are there.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use theseus_lsp::broker::{Found, Packages};
use theseus_lsp::types::Diagnostic;

use super::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lang {
    Rust,
    Python,
    TypeScript,
    Other,
}

impl Lang {
    pub(super) fn of(e: &Entry) -> Self {
        let has = |x: &str| e.extensions.iter().any(|e| e == x);
        match () {
            () if has("rs") => Self::Rust,
            () if has("py") => Self::Python,
            () if has("ts") || has("js") => Self::TypeScript,
            () => Self::Other,
        }
    }

    /// Whether another checkout's files can be laid over its server only through a view (`theseus_lsp::broker::GONE`):
    /// for any but rust-analyzer, which takes an open document for a file (measured).
    pub(super) fn needs_view(self) -> bool {
        self != Self::Rust
    }

    /// Whether `rel`, a file of none of the server's extensions, still changes what the server says: its project's
    /// settings, a lock file, a JSON module.
    pub(super) fn also_reads(self, rel: &str) -> bool {
        let name = name_of(rel);
        self.never(rel).is_some()
            || match self {
                Self::Python => matches!(name, "pyproject.toml" | "ty.toml"),
                Self::TypeScript => name.ends_with(".json"),
                _ => false,
            }
    }

    /// Why the changed file `rel` is never laid over, by its name; none for one that may be.
    pub(super) fn never(self, rel: &str) -> Option<&'static str> {
        let name = name_of(rel);
        match self {
            // Its change makes rust-analyzer load the workspace again, or changes its settings.
            Self::Rust => (matches!(
                name,
                "Cargo.toml"
                    | "Cargo.lock"
                    | "rust-toolchain"
                    | "rust-toolchain.toml"
                    | "rust-analyzer.toml"
                    | ".rust-analyzer.toml"
            ) || rel.contains(".cargo/config"))
            .then_some("a manifest"),
            // What is installed is the served checkout's, whatever a lock file asks for.
            Self::Python => matches!(
                name,
                "uv.lock" | "poetry.lock" | "pdm.lock" | "Pipfile.lock"
            )
            .then_some("a lock file"),
            Self::TypeScript => matches!(
                name,
                "package-lock.json"
                    | "npm-shrinkwrap.json"
                    | "pnpm-lock.yaml"
                    | "yarn.lock"
                    | "bun.lock"
            )
            .then_some("a lock file"),
            Self::Other => None,
        }
    }
}

fn name_of(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

/// How far a server's word on a file's imports can be trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sees {
    /// The project's packages are there: every error is one.
    All,
    /// Packages are there, and not this checkout's own: one it alone names is not among them.
    Most(String),
    /// None are.
    None(String),
    /// A TypeScript file in no `tsconfig.json`'s project: checked with no globals and no options of its project's.
    Loose,
}

impl Sees {
    /// From what the broker said of its packages, for a file of the served root, or of `mirrored`, another checkout.
    pub(super) fn of(p: Option<&Packages>, mirrored: bool) -> Self {
        match p {
            None => Self::All,
            Some(p) if p.found == Found::None => Self::None(p.say.clone()),
            Some(p) if p.found == Found::Borrowed => Self::Most(p.say.clone()),
            Some(p) if mirrored => Self::Most(match &p.at {
                Some(at) => format!("the packages are the served checkout's, {}", at.display()),
                None => "the packages are the served checkout's".into(),
            }),
            Some(_) => Self::All,
        }
    }
}

/// TypeScript's errors about a module or a type package it cannot find.
const TS_MODULE: [&str; 5] = ["2307", "2792", "2882", "7016", "2688"];

/// What follows from a module it could not find: a parameter with no type of its own, JSX with no element types.
const TS_AFTER: [&str; 6] = ["7006", "7031", "7026", "2875", "2503", "7053"];

/// What a file outside every `tsconfig.json` is told for want of the options, globals and paths of its project.
const TS_LOOSE: [&str; 24] = [
    "2304", "2580", "2581", "2582", "2583", "2584", "2591", "2592", "2593", "2503", "2686", "2875",
    "7005", "7006", "7019", "7026", "7031", "7034", "7053", "5097", "6142", "17004", "2835",
    "2802",
];

/// What is still an error of the file's own where no package is there: a relative module, a name of the project's own
/// module, a duplicate, a misspelt name TypeScript knows the right one for. With them, every syntax error (1000 to 1999).
const TS_STILL: [&str; 9] = [
    "2305", "2306", "2614", "2724", "2552", "2300", "2451", "2554", "2307",
];

/// A file's items with those apart that say only what is not installed, or not known, here; the modules they name, and
/// how many they were.
#[derive(Debug, Default)]
pub(super) struct Apart {
    pub(super) kept: Vec<Diagnostic>,
    pub(super) names: BTreeSet<String>,
    pub(super) count: usize,
}

/// The module an error says cannot be found, when it is one about that: its name as the message quotes it.
pub(super) fn missing(lang: Lang, d: &Diagnostic) -> Option<&str> {
    let (code, quote) = (
        d.code_text()?,
        if lang == Lang::Python { '`' } else { '\'' },
    );
    let about = match lang {
        Lang::Python => matches!(code.as_str(), "unresolved-import" | "import-not-found"),
        Lang::TypeScript => TS_MODULE.contains(&code.as_str()),
        _ => false,
    };
    about
        .then(|| d.message.split(quote).nth(1))
        .flatten()
        .filter(|m| !m.is_empty())
}

/// Whether `module` is a path of the project's own by how it is written; not a stylesheet's or a picture's, which a
/// package (the bundler's) says how to read.
fn relative(module: &str) -> bool {
    const ASSETS: [&str; 14] = [
        "css", "scss", "sass", "less", "svg", "png", "jpg", "jpeg", "gif", "webp", "woff", "woff2",
        "md", "mdx",
    ];
    let ext = module.rsplit('.').next().unwrap_or("");
    (module.starts_with('.') || module.starts_with('/')) && !ASSETS.contains(&ext)
}

/// Whether a TypeScript file's errors may be there only because it is in no project: worth asking its server.
pub(super) fn wants_a_project(items: &[Diagnostic]) -> bool {
    items.iter().any(|d| {
        d.code_text()
            .is_some_and(|c| TS_LOOSE.contains(&c.as_str()) || TS_MODULE.contains(&c.as_str()))
    })
}

/// `items` parted ([`Apart`]) by how much of its packages the server `sees`; `own`, whether a module by its name is the
/// project's own.
pub(super) fn apart(
    lang: Lang,
    items: Vec<Diagnostic>,
    sees: &Sees,
    own: &dyn Fn(&str) -> bool,
) -> Apart {
    let mut out = Apart::default();
    if *sees == Sees::All {
        out.kept = items;
        return out;
    }
    let outside = |d: &Diagnostic| {
        missing(lang, d)
            .filter(|m| !relative(m) && !own(m))
            .map(String::from)
    };
    let any = items.iter().any(|d| outside(d).is_some());
    for d in items {
        let code = d.code_text().unwrap_or_default();
        let module = outside(&d);
        let aside = module.is_some()
            || lang == Lang::TypeScript
                && d.is_error()
                && match sees {
                    Sees::All => false,
                    Sees::Most(_) => any && TS_AFTER.contains(&code.as_str()),
                    Sees::Loose => TS_LOOSE.contains(&code.as_str()),
                    Sees::None(_) => {
                        let syntax = code.len() == 4 && code.starts_with('1');
                        !syntax && !TS_STILL.contains(&code.as_str())
                    }
                };
        match aside {
            true => {
                out.count += 1;
                out.names.extend(module);
            }
            false => out.kept.push(d),
        }
    }
    out
}

/// The most modules a line names.
const NAMED: usize = 8;

impl Apart {
    /// The one line that says what was left out, or none.
    pub(super) fn line(&self, sees: &Sees) -> Option<String> {
        if self.count == 0 {
            return None;
        }
        let n = crate::narrative::count(self.count as u64, "more", "more");
        let mut names: Vec<&str> = self.names.iter().take(NAMED).map(String::as_str).collect();
        let more = self.names.len().saturating_sub(NAMED);
        let rest = format!("{more} others");
        if more > 0 {
            names.push(&rest);
        }
        let found = match names.is_empty() {
            true => String::new(),
            false => format!(" (not found: {})", names.join(", ")),
        };
        let why = match sees {
            Sees::All => return None,
            Sees::Most(say) | Sees::None(say) => format!("for want of a package here{found}; {say}"),
            Sees::Loose => format!(
                "since this file is in no tsconfig.json's project, whose names and options they need{found}"
            ),
        };
        Some(format!("[{n} not counted as errors, {why}]"))
    }
}

/// The folders a project's own modules are looked for in, as `here` (the checkout asked about) has them: its root, its
/// `src`, and each root the broker named, which are the served `root`'s.
pub(super) fn own_roots(p: Option<&Packages>, root: &Path, here: &Path) -> Vec<PathBuf> {
    let mut out = vec![here.to_path_buf(), here.join("src")];
    for r in p.into_iter().flat_map(|p| &p.roots) {
        out.push(match r.strip_prefix(root) {
            Ok(rel) => here.join(rel),
            Err(_) => r.clone(),
        });
    }
    out
}

/// Whether one of `roots` holds the Python module `module`'s first name.
pub(super) fn in_roots(roots: &[PathBuf], module: &str) -> bool {
    let first = module.split('.').next().unwrap_or(module);
    !first.is_empty()
        && roots.iter().any(|r| {
            r.join(first).is_dir()
                || ["py", "pyi"]
                    .iter()
                    .any(|e| r.join(format!("{first}.{e}")).is_file())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn d(code: Value, message: &str) -> Diagnostic {
        serde_json::from_value(json!({
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
            "severity": 1, "code": code, "message": message,
        }))
        .unwrap()
    }

    fn kept(a: &Apart) -> Vec<String> {
        a.kept.iter().filter_map(Diagnostic::code_text).collect()
    }

    /// The project's own import that does not resolve is an error everywhere; a package's is one only where the project's
    /// packages are its own.
    #[test]
    fn a_package_that_is_not_installed_is_told_apart_and_a_module_of_the_projects_own_is_not() {
        let items = || {
            vec![
                d(
                    json!("import-not-found"),
                    "Cannot resolve imported module `numpy.linalg`",
                ),
                d(
                    json!("unresolved-import"),
                    "Cannot resolve imported module `mine.gone`",
                ),
                d(
                    json!("import-not-found"),
                    "Cannot resolve imported module `.sibling`",
                ),
                d(
                    json!("invalid-argument-type"),
                    "Expected `int`, found `str`",
                ),
            ]
        };
        let own = |m: &str| m.starts_with("mine");
        let sees = Sees::Most("the main checkout's is used".into());
        let a = apart(Lang::Python, items(), &sees, &own);
        assert_eq!(
            kept(&a),
            [
                "unresolved-import",
                "import-not-found",
                "invalid-argument-type"
            ]
        );
        assert_eq!(
            a.line(&sees).unwrap(),
            "[1 more not counted as errors, for want of a package here (not found: numpy.linalg); the main checkout's is \
             used]"
        );
        let all = apart(Lang::Python, items(), &Sees::All, &own);
        assert_eq!((all.kept.len(), all.line(&Sees::All)), (4, None));
    }

    #[test]
    fn typescripts_errors_for_want_of_packages_are_told_apart_by_how_much_it_sees() {
        let items = || {
            vec![
                d(
                    json!(2307),
                    "Cannot find module 'react' or its corresponding type declarations.",
                ),
                d(
                    json!(2307),
                    "Cannot find module './look.css' or its corresponding type declarations.",
                ),
                d(
                    json!(2307),
                    "Cannot find module './gone' or its corresponding type declarations.",
                ),
                d(json!(7006), "Parameter 'x' implicitly has an 'any' type."),
                d(json!(2304), "Cannot find name 'cy'."),
                d(json!(1005), "';' expected."),
                d(json!(2345), "Argument of type 'number' is not assignable"),
            ]
        };
        let no = |_: &str| false;
        let codes =
            |s: Sees, items: Vec<Diagnostic>| kept(&apart(Lang::TypeScript, items, &s, &no));
        let most = || Sees::Most(String::new());
        assert_eq!(codes(most(), items()), ["2307", "2304", "1005", "2345"]);
        // With every module found, a missing type is the file's own.
        assert_eq!(
            codes(most(), items().split_off(2)),
            ["2307", "7006", "2304", "1005", "2345"]
        );
        assert_eq!(codes(Sees::None(String::new()), items()), ["2307", "1005"]);
        assert_eq!(codes(Sees::Loose, items()), ["2307", "1005", "2345"]);
        let a = apart(Lang::TypeScript, items(), &Sees::Loose, &no);
        assert_eq!(
            a.line(&Sees::Loose).unwrap(),
            "[4 more not counted as errors, since this file is in no tsconfig.json's project, whose names and options \
             they need (not found: ./look.css, react)]"
        );
    }

    #[test]
    fn a_projects_own_modules_are_looked_for_in_its_roots() {
        let t = tempfile::tempdir().unwrap();
        let (root, here) = (t.path().join("served"), t.path().join("lane"));
        std::fs::create_dir_all(here.join("packages/one/src/one")).unwrap();
        std::fs::create_dir_all(here.join("src")).unwrap();
        std::fs::write(here.join("src/tool.py"), "").unwrap();
        let p = Packages {
            roots: vec![root.join("packages/one/src")],
            ..Default::default()
        };
        let roots = own_roots(Some(&p), &root, &here);
        for (m, own) in [("one.x", true), ("tool", true), ("two", false), ("", false)] {
            assert_eq!(in_roots(&roots, m), own, "{m}");
        }
    }

    #[test]
    fn each_language_names_the_files_it_is_never_given() {
        for (l, rel, never, reads) in [
            (Lang::Rust, "crates/x/Cargo.toml", true, true),
            (Lang::Rust, "web/package.json", false, false),
            (Lang::Python, "pyproject.toml", false, true),
            (Lang::Python, "uv.lock", true, true),
            (Lang::TypeScript, "web/tsconfig.app.json", false, true),
            (Lang::TypeScript, "web/package-lock.json", true, true),
            (Lang::TypeScript, "Cargo.toml", false, false),
        ] {
            assert_eq!(l.never(rel).is_some(), never, "{rel}");
            assert_eq!(l.also_reads(rel), reads, "{rel}");
        }
    }
}

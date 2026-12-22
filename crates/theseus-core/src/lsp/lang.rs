//! What differs between the languages the servers answer for (issue 154): which files a checkout's question lays over,
//! which it never does, and which errors a server gives only because it cannot see a project's packages.
//!
//! **An edit is never blamed for a package that is not installed.** A fresh worktree has no environment of its own: its
//! broker finds the main checkout's ([`Packages`]), and where there is none, or a package is not in it, "cannot resolve"
//! is a word about the machine. Such errors are taken out of a file's list and said in one line, each by the name it could
//! not find, or by its line where only a missing package can have made it, so that a mistyped import or name is still seen
//! ([`apart`]). Kept as errors, always: an import of the project's own module, a type that does not fit, and everything in a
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

/// Its errors about a name nothing it sees declares: a global of a package of types (`describe`, `process`), where no
/// package is there or no project says which are.
const TS_NAME: [&str; 11] = [
    "2304", "2503", "2580", "2581", "2582", "2583", "2584", "2591", "2592", "2593", "2686",
];

/// What a value it knows no type of may make, in a file with a module it could not find: a parameter with no type of its
/// own. As often the file's own mistake, so it stays an error, and the line says that it may be neither.
const TS_UNTYPED: [&str; 6] = ["7006", "7019", "7031", "7034", "7005", "7053"];

/// What JSX with no element types may make, in a file that says it has none ([`JSX`]): a component's children and
/// properties missing. An error still, as [`TS_UNTYPED`]'s are.
const TS_JSX: [&str; 4] = ["2739", "2740", "2741", "2786"];

/// JSX has no element types, or its package is not there.
const JSX: [&str; 2] = ["7026", "2875"];

/// What a file outside every `tsconfig.json` is told for want of its project's options.
const TS_OPTIONS: [&str; 5] = ["5097", "6142", "17004", "2835", "2802"];

/// A file's items with those apart that say only what is not installed, or not known, here: the modules and names they
/// could not find, and the lines (1-based) and codes of the rest (JSX with no types, an option no project sets). What only
/// may follow from them is kept, and counted.
#[derive(Debug, Default)]
pub(super) struct Apart {
    pub(super) kept: Vec<Diagnostic>,
    pub(super) names: BTreeSet<String>,
    pub(super) lines: BTreeSet<(u32, String)>,
    pub(super) count: usize,
    /// How many of `kept` may be there for the same want.
    pub(super) maybe: usize,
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

/// Whether `module` names a stylesheet, a picture or a page, which a package (the bundler's) says how to read.
fn asset(module: &str) -> bool {
    const ASSETS: [&str; 14] = [
        "css", "scss", "sass", "less", "svg", "png", "jpg", "jpeg", "gif", "webp", "woff", "woff2",
        "md", "mdx",
    ];
    ASSETS.contains(&module.rsplit('.').next().unwrap_or(""))
}

/// Whether `module` is a path of the project's own by how it is written; not an [`asset`]'s.
fn relative(module: &str) -> bool {
    (module.starts_with('.') || module.starts_with('/')) && !asset(module)
}

/// Whether the TypeScript module `module` is a package's, one of `declared` (what the project's `package.json`s name), Node's
/// own, or an [`asset`]. Any other is the project's: an alias of its own folders (`@/util`), a module of a name it made up,
/// or a package it never asked for, and what cannot be found of those is an error (review r3, B2).
pub(super) fn of_a_package(module: &str, declared: &BTreeSet<String>) -> bool {
    const NODE: [&str; 27] = [
        "assert",
        "buffer",
        "child_process",
        "cluster",
        "crypto",
        "dgram",
        "dns",
        "events",
        "fs",
        "http",
        "http2",
        "https",
        "module",
        "net",
        "os",
        "path",
        "perf_hooks",
        "process",
        "querystring",
        "readline",
        "stream",
        "timers",
        "tls",
        "url",
        "util",
        "worker_threads",
        "zlib",
    ];
    let mut parts = module.split('/');
    let first = parts.next().unwrap_or("");
    let name = match (first.starts_with('@'), parts.next()) {
        (true, Some(second)) => format!("{first}/{second}"),
        _ => first.to_string(),
    };
    let types = format!("@types/{}", name.trim_start_matches('@').replace('/', "__"));
    asset(module)
        || module.starts_with("node:")
        || NODE.contains(&first)
        || declared.contains(&name)
        || declared.contains(&types)
}

/// The packages the `package.json`s of `folders` name, those of the checkout itself (`workspace:`, `file:`, `link:`) only
/// with `own`: where the server has packages, its broker links those that are there, so one it cannot find is gone.
pub(super) fn declared<'a>(folders: impl Iterator<Item = &'a Path>, own: bool) -> BTreeSet<String> {
    const LOCAL: [&str; 4] = ["workspace:", "file:", "link:", "portal:"];
    let mut out = BTreeSet::new();
    for d in folders {
        let Some(v) = text_of(&d.join("package.json"))
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            continue;
        };
        for k in [
            "dependencies",
            "devDependencies",
            "peerDependencies",
            "optionalDependencies",
        ] {
            let all = v.get(k).and_then(|d| d.as_object());
            for (name, from) in all.into_iter().flatten() {
                let from = from.as_str().unwrap_or("");
                if own || !LOCAL.iter().any(|l| from.starts_with(l)) {
                    out.insert(name.clone());
                }
            }
        }
    }
    out
}

/// The most bytes read of a manifest or a `tsconfig.json`.
const MOST: u64 = 1 << 20;

/// The most `tsconfig*.json`s read for one file.
const CONFIGS: usize = 64;

/// The text of `p`, a regular file of at most [`MOST`] bytes.
fn text_of(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    (m.is_file() && m.len() <= MOST)
        .then(|| std::fs::read_to_string(p).ok())
        .flatten()
}

/// The names that a `tsconfig*.json` of `folders` gives to places of the project's own (`paths`), each as it is written
/// there, with its one `*`: not one it maps into `node_modules`. Read from the text of each `paths` object, since the
/// file may hold comments.
pub(super) fn mappings<'a>(folders: impl Iterator<Item = &'a Path>) -> Vec<String> {
    let mut out = Vec::new();
    let files = folders
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten())
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n.starts_with("tsconfig") && n.ends_with(".json")
        });
    for text in files.take(CONFIGS).filter_map(|e| text_of(&e.path())) {
        for (i, key) in text.match_indices("\"paths\"") {
            let object = text[i + key.len()..].split('}').next().unwrap_or("");
            // Each `"name": [ ... ]`: the last quoted word before a `[`, and what follows it up to its `]`.
            let mut parts = object.split('[');
            let mut before = parts.next().unwrap_or("");
            for part in parts {
                let (to, after) = part.split_once(']').unwrap_or((part, ""));
                let name = before.rsplit('"').nth(1).unwrap_or("");
                if !name.is_empty() && !to.contains("node_modules") {
                    out.push(name.to_string());
                }
                before = after;
            }
        }
    }
    out
}

/// Whether the module `module` is one of the names `mappings` gives: the name itself, or what its `*` stands for.
pub(super) fn mapped(mappings: &[String], module: &str) -> bool {
    mappings.iter().any(|m| match m.split_once('*') {
        None => m == module,
        Some((head, tail)) => {
            module.len() >= head.len() + tail.len()
                && module.starts_with(head)
                && module.ends_with(tail)
        }
    })
}

/// Whether a TypeScript file's errors may be there only because it is in no project: worth asking its server.
pub(super) fn wants_a_project(items: &[Diagnostic]) -> bool {
    let told = |c: &str| {
        [&TS_MODULE[..], &TS_NAME, &TS_UNTYPED, &TS_OPTIONS]
            .iter()
            .any(|all| all.contains(&c))
    };
    items
        .iter()
        .any(|d| d.code_text().is_some_and(|c| told(&c)))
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
    let of = |d: &Diagnostic, all: &[&str]| {
        lang == Lang::TypeScript && d.code_text().is_some_and(|c| all.contains(&c.as_str()))
    };
    let (untyped, jsx) = (
        items.iter().any(|d| outside(d).is_some()),
        items.iter().any(|d| of(d, &JSX)),
    );
    let loose = *sees == Sees::Loose;
    let nameless = loose || matches!(sees, Sees::None(_));
    for d in items {
        let name = outside(&d).or_else(|| {
            let quoted = d.message.split('\'').nth(1).filter(|n| !n.is_empty());
            quoted
                .filter(|_| nameless && of(&d, &TS_NAME))
                .map(String::from)
        });
        let follows = of(&d, &JSX) || loose && of(&d, &TS_OPTIONS);
        let may = (untyped || loose) && of(&d, &TS_UNTYPED) || jsx && of(&d, &TS_JSX);
        match name {
            Some(n) => drop(out.names.insert(n)),
            None if follows => {
                let code = d.code_text().unwrap_or_default();
                out.lines.insert((d.range.start.line + 1, code));
            }
            None => {
                out.maybe += usize::from(may);
                out.kept.push(d);
                continue;
            }
        }
        out.count += 1;
    }
    out
}

/// Lines (1-based, in order) as a person writes them: `4, 9-12`.
fn ranges(lines: &[u32]) -> String {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for l in lines {
        match out.last_mut() {
            Some((_, end)) if *l <= *end + 1 => *end = *l,
            _ => out.push((*l, *l)),
        }
    }
    let each = out.iter().map(|(a, b)| match a == b {
        true => a.to_string(),
        false => format!("{a}-{b}"),
    });
    each.collect::<Vec<_>>().join(", ")
}

impl Apart {
    /// The one line that says what was left out, or none.
    pub(super) fn line(&self, sees: &Sees) -> Option<String> {
        if self.count + self.maybe == 0 {
            return None;
        }
        let n = crate::narrative::count(self.count as u64, "more", "more");
        // Each one, however many: what is taken out of the list is always said (review r5, B1).
        let mut found = Vec::new();
        if !self.names.is_empty() {
            let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
            found.push(format!("not found: {}", names.join(", ")));
        }
        let mut by: std::collections::BTreeMap<&str, Vec<u32>> = Default::default();
        for (l, code) in &self.lines {
            by.entry(code).or_default().push(*l);
        }
        for (code, lines) in by {
            let word = if lines.len() == 1 { "line" } else { "lines" };
            found.push(format!("{word} {} [{code}]", ranges(&lines)));
        }
        let found = match found.is_empty() {
            true => String::new(),
            false => format!(" ({})", found.join("; ")),
        };
        let mut said = Vec::new();
        if self.count > 0 {
            said.push(format!("{n} not counted as errors{found}"));
        }
        if self.maybe > 0 {
            let of = crate::narrative::count(self.maybe as u64, "error", "errors");
            said.push(format!(
                "{of} of this file may be there for the same reason"
            ));
        }
        let why = match sees {
            Sees::All => return None,
            Sees::Most(say) | Sees::None(say) => format!("packages missing here: {say}"),
            Sees::Loose => {
                "this file is in no tsconfig.json's project, whose names and options they need"
                    .into()
            }
        };
        Some(format!("[{}; {why}]", said.join("; ")))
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

/// What the Python module `module`'s first name may be, under each of `roots`: a folder, a file, a stub.
pub(super) fn places_of(roots: &[PathBuf], module: &str) -> Vec<PathBuf> {
    let first = module.split('.').next().unwrap_or(module);
    if first.is_empty() {
        return Vec::new();
    }
    let names = [
        first.to_string(),
        format!("{first}.py"),
        format!("{first}.pyi"),
    ];
    roots
        .iter()
        .flat_map(|r| names.iter().map(|n| r.join(n)))
        .collect()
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
            "[1 more not counted as errors (not found: numpy.linalg); packages missing here: the main checkout's is \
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
        let none = || Sees::None(String::new());
        // An import and a name are told apart; what may only follow from them is kept, and the line says so.
        assert_eq!(
            codes(most(), items()),
            ["2307", "7006", "2304", "1005", "2345"]
        );
        assert_eq!(codes(none(), items()), ["2307", "7006", "1005", "2345"]);
        assert_eq!(
            codes(Sees::Loose, items()),
            ["2307", "7006", "1005", "2345"]
        );
        let a = apart(Lang::TypeScript, items(), &Sees::Loose, &no);
        assert_eq!(
            a.line(&Sees::Loose).unwrap(),
            "[3 more not counted as errors (not found: ./look.css, cy, react); 1 error of this file may be there for the \
             same reason; this file is in no tsconfig.json's project, whose names and options they need]"
        );
        // A type that does not fit is an error with no package in sight, and nothing is said of it.
        let own = || {
            vec![
                d(
                    json!(2322),
                    "Type 'string' is not assignable to type 'number'.",
                ),
                d(json!(2345), "Argument of type 'number' is not assignable"),
                d(json!(2741), "Property 'a' is missing in type '{}'"),
                d(json!(7006), "Parameter 'x' implicitly has an 'any' type."),
            ]
        };
        let a = apart(Lang::TypeScript, own(), &none(), &no);
        assert_eq!((kept(&a).len(), a.line(&none())), (4, None));
        // Beside JSX with no element types each is an error still.
        let mut jsx = own();
        jsx.push(d(json!(7026), "JSX element implicitly has type 'any'"));
        let a = apart(Lang::TypeScript, jsx, &none(), &no);
        assert_eq!(kept(&a), ["2322", "2345", "2741", "7006"]);
        assert_eq!((a.count, a.maybe), (1, 1));
    }

    /// Whatever is taken out of the list is said, however many there are (review r5, B1): a ninth name, and each line.
    #[test]
    fn every_name_and_every_line_left_out_is_said() {
        let sees = Sees::None("none here".into());
        let mut items: Vec<Diagnostic> = (0..9)
            .map(|i| {
                let m = format!("Cannot resolve imported module `dep_{i}`");
                d(json!("import-not-found"), &m)
            })
            .collect();
        items.push(d(
            json!("import-not-found"),
            "Cannot resolve imported module `z_typo`",
        ));
        let line = apart(Lang::Python, items, &sees, &|_| false)
            .line(&sees)
            .unwrap();
        for want in ["10 more", "dep_0, ", "dep_8, z_typo)"] {
            assert!(line.contains(want), "{want}: {line}");
        }
        let jsx = [3u32, 4, 5, 9, 11, 12].map(|l| {
            let mut x = d(json!(7026), "JSX element implicitly has type 'any'");
            x.range.start.line = l - 1;
            x
        });
        let line = apart(Lang::TypeScript, jsx.to_vec(), &sees, &|_| false).line(&sees);
        assert!(line.unwrap().contains("(lines 3-5, 9, 11-12 [7026])"));
    }

    #[test]
    fn a_module_is_a_packages_only_when_the_project_names_it() {
        let t = tempfile::tempdir().unwrap();
        let app = t.path().join("packages/app");
        std::fs::create_dir_all(&app).unwrap();
        let json = |at: &Path, v: Value| std::fs::write(at.join("package.json"), v.to_string());
        json(
            t.path(),
            json!({"devDependencies": {"vitest": "1", "@types/left__pad": "1"}}),
        )
        .unwrap();
        let deps = json!({"react": "19", "@x/y": "1", "@demo/shared": "workspace:*"});
        json(&app, json!({"dependencies": deps})).unwrap();
        let up = || app.ancestors().take(3);
        // A package of the checkout's own is one that may not be installed only where none is.
        assert!(declared(up(), true).contains("@demo/shared"));
        let named = declared(up(), false);
        assert!(!of_a_package("@demo/shared", &named));
        // One a `tsconfig.json` maps to a folder is the project's, installed or not.
        std::fs::write(
            app.join("tsconfig.app.json"),
            "{ // paths\n\"paths\": {\"@demo/*\": [\"../*/src/index.ts\"], \"~/*\": [\"./src/*\", \"./gen/*\"],\n\
             \"exact\": [\"./src/exact.ts\"], \"react\": [\"./node_modules/preact/compat\"]}, \"vitest\": [\"x\"]}",
        )
        .unwrap();
        let all = mappings(up());
        assert_eq!(all, ["@demo/*", "~/*", "exact"]);
        for (m, is) in [
            ("@demo/shared", true),
            ("~/util", true),
            ("exact", true),
            ("exact/deep", false),
            ("react", false),
            ("vitest", false),
        ] {
            assert_eq!(mapped(&all, m), is, "{m}");
        }
        for (m, of) in [
            ("react/jsx-runtime", true),
            ("@x/y/deep", true),
            ("vitest", true),
            ("@left/pad", true),
            ("node:test", true),
            ("fs/promises", true),
            ("./look.css", true),
            ("@/util", false),
            ("@x/z", false),
            ("raect", false),
        ] {
            assert_eq!(of_a_package(m, &named), of, "{m}");
        }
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

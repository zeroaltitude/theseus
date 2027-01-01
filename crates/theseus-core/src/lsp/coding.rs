//! "Is this a coding place" (build 263, item 1): the predicate the `code`
//! family's offer is to read, so the `lsp.*` tools are offered where code
//! is written, not deferred everywhere (the ledger: deferred in every place
//! since theseus-ykc7o, loaded in 20 turns, used in none).
//!
//! A session's place is a coding place when the session has edited a code
//! file (`fs.write`, `fs.edit`, `fs.patch`, `code.replace` of a file whose
//! language a server serves or LSP names) or run a build or test command
//! (`proc.run` of cargo, a test runner, a compiler, `make`, a gate script).
//! It reads only the session's own tool calls (name and input), as the
//! deferral's board sees each one (`tools_defer::board::Board::coded`): no
//! store scan, no model, no clock.
//!
//! Wired through build 262's mechanism (issue 135), not a second one: a
//! private place's session that is a coding place has the `code` family
//! listed in brief, as a `[tools] terse` group is (`tools_defer::terse::
//! Terse::at`), so it is offered and never deferred.

use std::path::Path;

use serde_json::Value;

/// Whether `path` is a code file: one whose language LSP names, other than
/// prose and data (Markdown, plain text, JSON, YAML, TOML, XML, INI).
pub fn code_file(path: &Path) -> bool {
    !matches!(
        theseus_lsp::language_id(path),
        "plaintext"
            | "markdown"
            | "json"
            | "jsonc"
            | "yaml"
            | "toml"
            | "xml"
            | "ini"
            | "diff"
            | "bibtex"
            | "latex"
    )
}

/// The programs whose run is a build or a test, alone or with the
/// subcommand that makes it one.
const BUILDS: &[(&str, &[&str])] = &[
    (
        "cargo",
        &[
            "build", "check", "test", "clippy", "nextest", "run", "bench", "fmt",
        ],
    ),
    ("go", &["build", "test", "vet", "run"]),
    ("npm", &["test", "run", "build", "ci"]),
    ("pnpm", &["test", "run", "build"]),
    ("yarn", &["test", "run", "build"]),
    ("bun", &["test", "run", "build"]),
    ("dotnet", &["build", "test"]),
    ("mvn", &[]),
    ("gradle", &[]),
    ("./gradlew", &[]),
    ("pytest", &[]),
    ("tox", &[]),
    ("nox", &[]),
    ("tsc", &[]),
    ("vitest", &[]),
    ("jest", &[]),
    ("make", &[]),
    ("cmake", &[]),
    ("ninja", &[]),
    ("rustc", &[]),
    ("gcc", &[]),
    ("g++", &[]),
    ("clang", &[]),
    ("javac", &[]),
    ("mypy", &[]),
    ("ruff", &[]),
    ("ty", &["check"]),
    ("pyright", &[]),
    ("basedpyright", &[]),
    ("eslint", &[]),
    ("biome", &[]),
    ("oxlint", &[]),
    ("playwright", &["test"]),
    ("vite", &["build"]),
    ("deno", &["test", "check", "lint", "run"]),
];

/// The programs that run another in a project's environment, with the words before it.
const RUNNERS: &[(&str, &[&str])] = &[
    ("uv", &["run"]),
    ("uvx", &[]),
    ("poetry", &["run"]),
    ("pdm", &["run"]),
    ("hatch", &["run"]),
    ("pipenv", &["run"]),
    ("npx", &[]),
    ("bunx", &[]),
    ("npm", &["exec"]),
    ("pnpm", &["exec", "dlx"]),
    ("yarn", &["exec", "dlx"]),
];

/// The modules `python -m` runs that test, check or build.
const MODULES: [&str; 8] = [
    "pytest",
    "unittest",
    "mypy",
    "ruff",
    "build",
    "tox",
    "nox",
    "compileall",
];

/// What `argv` runs through a runner of [`RUNNERS`] (`uv run --extra x pytest -q` runs `pytest -q`); none for any other.
/// The first word that is a program of [`BUILDS`], or Python: an option's value is not one.
fn ran<'a>(program: &str, argv: &'a [String]) -> Option<&'a [String]> {
    let (_, words) = RUNNERS.iter().find(|(p, _)| *p == program)?;
    let mut at = 1;
    if !words.is_empty() {
        let word = argv.iter().skip(1).position(|a| !a.starts_with('-'))? + 1;
        if !words.contains(&argv[word].as_str()) {
            return None;
        }
        at = word + 1;
    }
    let known = |a: &String| a.starts_with("python") || BUILDS.iter().any(|(p, _)| p == a);
    let from = argv.get(at..)?.iter().position(known)? + at;
    Some(&argv[from..])
}

/// Whether `argv` builds or tests: a program of [`BUILDS`] (by its file
/// name, with its subcommand where it needs one, after `+toolchain` and
/// flags), one through a project's runner ([`RUNNERS`]), `python -m` of a test runner or a checker, or a script named like a
/// gate, test or build.
pub fn build_command(argv: &[String]) -> bool {
    let Some(first) = argv.first() else {
        return false;
    };
    let program = Path::new(first)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(first);
    if let Some(inner) = ran(program, argv) {
        return build_command(inner);
    }
    let rest: Vec<&str> = argv[1..]
        .iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with('+') && !a.starts_with('-'))
        .collect();
    if program.starts_with("python") {
        return argv
            .windows(2)
            .any(|w| w[0] == "-m" && MODULES.contains(&w[1].as_str()));
    }
    if [".sh", ".py"].iter().any(|e| program.ends_with(e)) {
        return ["gate", "test", "build", "check"]
            .iter()
            .any(|w| program.contains(w));
    }
    BUILDS
        .iter()
        .find(|(p, _)| {
            *p == program || Path::new(p).file_name().and_then(|n| n.to_str()) == Some(program)
        })
        .is_some_and(|(_, subs)| subs.is_empty() || rest.first().is_some_and(|s| subs.contains(s)))
}

/// Whether a `proc.run` command line (`command`, run by bash) builds or
/// tests: any of its `&&`, `;` and `|` parts does.
fn build_line(line: &str) -> bool {
    line.split(['&', ';', '|', '\n'])
        .map(|part| {
            part.split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>()
        })
        .any(|argv| {
            let start = argv
                .iter()
                .position(|w| !w.contains('=') || w.starts_with('-'))
                .unwrap_or(0);
            build_command(&argv[start..])
        })
}

/// The files an `fs.patch` input names (its `---`/`+++` and `*** … File:`
/// lines).
fn patch_files(patch: &str) -> impl Iterator<Item = &str> {
    patch.lines().filter_map(|l| {
        let l = l.trim_end();
        ["+++ ", "--- ", "*** Update File: ", "*** Add File: "]
            .iter()
            .find_map(|p| l.strip_prefix(p))
            .map(|p| p.trim_start_matches("a/").trim_start_matches("b/"))
            .filter(|p| *p != "/dev/null")
    })
}

/// Whether one call, a tool's wire or dotted name and its input, is coding
/// work: a code file edited, or a build or test run.
pub fn coding_call(tool: &str, input: &Value) -> bool {
    let tool = tool.replace('_', ".");
    let path = || input.get("path").and_then(Value::as_str).map(Path::new);
    match tool.as_str() {
        "fs.write" | "fs.edit" | "code.replace" => path().is_some_and(code_file),
        "draft.files" => (input
            .get("files")
            .and_then(Value::as_array)
            .into_iter()
            .flatten())
        .filter_map(|f| f.get("path").and_then(Value::as_str))
        .any(|p| code_file(Path::new(p))),
        "fs.patch" => input
            .get("patch")
            .and_then(Value::as_str)
            .is_some_and(|p| patch_files(p).any(|f| code_file(Path::new(f)))),
        "proc.run" => {
            let argv = |v: &Value| -> Vec<String> {
                v.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            };
            let steps = input.get("steps").and_then(Value::as_array);
            input.get("argv").is_some_and(|a| build_command(&argv(a)))
                || input
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(build_line)
                || steps
                    .into_iter()
                    .flatten()
                    .any(|s| s.get("argv").is_some_and(|a| build_command(&argv(a))))
        }
        _ => false,
    }
}

/// Whether one call, a tool's wire or dotted name and its input, reads code: a code file read, searched or looked at in
/// git. It makes no coding place (nothing was written or built), but the work is about code, so the code tools that only
/// read are offered from then on (`tools_defer::board::Board::reading`). A search of a folder that names no kind of
/// file says nothing.
pub fn reading_call(tool: &str, input: &Value) -> bool {
    let code = |key: &str| {
        (input.get(key).and_then(Value::as_str)).is_some_and(|p| code_file(Path::new(p)))
    };
    match tool.replace('_', ".").as_str() {
        "fs.read" => code("path"),
        "fs.grep" => code("path") || code("glob"),
        "fs.glob" => code("pattern"),
        "git.log" | "git.show" => code("file"),
        "git.diff" => (input.get("paths").and_then(Value::as_array))
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|p| code_file(Path::new(p))),
        _ => false,
    }
}

/// Whether a session whose calls are `calls` (each its tool's name and
/// input) works in a coding place.
pub fn is_coding_place<'a>(calls: impl IntoIterator<Item = (&'a str, &'a Value)>) -> bool {
    calls
        .into_iter()
        .any(|(tool, input)| coding_call(tool, input))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn argv(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn a_code_file_is_one_a_language_is_named_for_but_prose_and_data() {
        for f in [
            "a.rs", "b.py", "c.ts", "d.go", "e.c", "f.cpp", "Makefile", "g.sh",
        ] {
            assert!(code_file(Path::new(f)), "{f}");
        }
        for f in [
            "notes.md",
            "a.txt",
            "Cargo.toml",
            "x.json",
            "c.yaml",
            "README",
        ] {
            assert!(!code_file(Path::new(f)), "{f}");
        }
    }

    #[test]
    fn builds_and_tests_are_told_from_other_commands() {
        for c in [
            "cargo test -p core",
            "cargo +1.98.1 clippy --all-targets",
            "/usr/bin/cargo build",
            "cargo nextest run",
            "python3 -m pytest -q",
            "pytest tests",
            "npm test",
            "pnpm run build",
            "go test ./...",
            "make",
            "scripts/gate.sh",
            "bash scripts/routine-test.sh",
            "tsc --noEmit",
            "uv run pytest -q",
            "uv run --extra dev python -m pytest",
            "uvx ruff check",
            "poetry run mypy src",
            "npx tsc -b",
            "npx --yes vitest run",
            "pnpm exec eslint .",
            "python3 -m unittest",
            "ty check",
        ] {
            let a = argv(c);
            let ok = build_command(&a) || build_command(&a[1..]);
            assert!(ok, "{c}");
        }
        for c in [
            "git status",
            "ls -la",
            "cargo --version",
            "python3 x.py",
            "npm view x",
            "uv sync",
            "uv run app.py",
            "npx cowsay hi",
            "ty server",
            "cat a.rs",
        ] {
            assert!(!build_command(&argv(c)), "{c}");
        }
    }

    #[test]
    fn a_call_that_reads_code_is_told_from_one_that_reads_prose() {
        for (tool, input) in [
            ("fs_read", json!({"path": "src/a.rs"})),
            ("fs_grep", json!({"pattern": "x", "glob": "*.rs"})),
            ("fs.grep", json!({"pattern": "x", "path": "a.py"})),
            ("fs_glob", json!({"pattern": "src/**/*.ts"})),
            ("git_show", json!({"rev": "HEAD", "file": "a.go"})),
            ("git_diff", json!({"paths": ["notes.md", "a.rs"]})),
        ] {
            assert!(reading_call(tool, &input), "{tool} {input}");
            assert!(!coding_call(tool, &input), "{tool} {input}");
        }
        for (tool, input) in [
            ("fs_read", json!({"path": "notes.md"})),
            ("fs_grep", json!({"pattern": "a.rs", "path": "docs"})),
            ("fs_glob", json!({"pattern": "**/*.md"})),
            ("git_diff", json!({})),
            ("fs_write", json!({"path": "a.rs"})),
        ] {
            assert!(!reading_call(tool, &input), "{tool} {input}");
        }
    }

    #[test]
    fn a_coding_place_is_one_whose_session_edited_code_or_built() {
        let read = json!({"path": "src/a.rs"});
        let note = json!({"path": "notes.md", "old_string": "a", "new_string": "b"});
        let quiet = [("fs_read", &read), ("fs_edit", &note)];
        assert!(!is_coding_place(quiet));
        let edit = json!({"path": "src/a.rs", "old_string": "a", "new_string": "b"});
        assert!(is_coding_place([("fs_read", &read), ("fs_edit", &edit)]));
        assert!(is_coding_place([(
            "fs.write",
            &json!({"path": "x.py", "content": ""})
        )]));
        let replace = json!({"path": "src/lib.rs", "symbol": "f", "new_text": "fn f() {}"});
        assert!(is_coding_place([("code_replace", &replace)]));
        let prose = json!({"path": "README.md", "symbol": "Usage", "new_text": ""});
        assert!(!is_coding_place([("code_replace", &prose)]));
        let patch = json!({"patch": "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-a\n+b\n"});
        assert!(is_coding_place([("fs_patch", &patch)]));
        let doc = json!({"patch": "*** Update File: docs/a.md\n"});
        assert!(!is_coding_place([("fs_patch", &doc)]));
        let run = json!({"argv": ["cargo", "test"]});
        assert!(is_coding_place([("proc_run", &run)]));
        let line = json!({"command": "cd crates/x && RUST_LOG=1 cargo check 2>&1 | tail"});
        assert!(is_coding_place([("proc_run", &line)]));
        let steps = json!({"steps": [{"argv": ["git", "pull"]}, {"argv": ["make", "all"]}]});
        assert!(is_coding_place([("proc.run", &steps)]));
        let other = json!({"command": "git log -3 | cat"});
        assert!(!is_coding_place([("proc_run", &other)]));
    }
}

//! The fixer's `tests` bound with a base red's test in scope (issue 80): that one test's own lines may change, and
//! nothing else of the bound is looser.

use super::bounds::{self, Change};
use crate::rsi::tests_tree::{fixture, git, Fixture};

const FILE: &str = "crates/a/src/config/tests_cwd.rs";
const TEST: &str = "config::tests_cwd::the_scoped";

const BEFORE: &str = "fn helper() {}\n\n#[test]\nfn the_scoped() {\n    let root = \"/a/path/of/a/developer\";\n    let dir = root;\n    assert!(std::path::Path::new(\"/\").has_root());\n    assert_eq!(dir.len(), 22);\n}\n\n#[test]\nfn the_other() {\n    let dir = \"/another\";\n    assert_eq!(dir.len(), 8);\n}\n";

/// A tree with `FILE` on main, and a commit on top that makes `after` of it; the bound's answer for `scope`.
fn judged(after: &str, scope: &[(String, String)]) -> Option<(String, String)> {
    judged_on(BEFORE, after, scope)
}

/// [`judged`], with `before` as the file on main.
fn judged_on(before: &str, after: &str, scope: &[(String, String)]) -> Option<(String, String)> {
    let f: Fixture = fixture();
    let root = f.place.state.parent().unwrap().to_path_buf();
    let other = root.join("seeder");
    git(
        &root,
        &[
            "clone",
            "-q",
            f.upstream.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    let at = other.join(FILE);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, before).unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "a test file"]);
    git(&other, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    git(&f.place.repo, &["fetch", "-q", "origin"]);
    let dir = root.join("fix-tree");
    git(
        &f.place.repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            dir.to_str().unwrap(),
            "origin/main",
        ],
    );
    let before = git(&dir, &["rev-parse", "HEAD"]).trim().to_string();
    std::fs::write(dir.join(FILE), after).unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "a fix"]);
    let head = git(&dir, &["rev-parse", "HEAD"]).trim().to_string();
    let c = Change::of(&f.place, &dir, &before, &head).unwrap();
    bounds::tests(&f.place, &dir, &before, &before, &c, scope).map(|r| (r.bound.to_string(), r.why))
}

fn scope() -> Vec<(String, String)> {
    vec![("a".to_string(), TEST.to_string())]
}

/// KEY: without the scope, the fix of a line of an old test is refused (the file, as before); with it, one that changes
/// only the named test's own line is not.
#[test]
fn the_named_test_s_own_line_may_change_and_nothing_else_may() {
    let fixed = BEFORE.replace("/a/path/of/a/developer", "/tmp");
    let (bound, why) = judged(&fixed, &[]).expect("refused without the scope");
    assert_eq!(bound, "tests", "{why}");
    assert!(why.contains(FILE), "{why}");
    assert_eq!(
        judged(&fixed, &scope()),
        None,
        "the named test's own line is in scope"
    );
}

/// KEY: a file opened for the scoped test is open for that test alone: a helper, an import or a constant of the file,
/// outside every test, is refused, and a hunk that closes the test early to start other code is refused.
#[test]
fn the_rest_of_the_opened_file_stays_closed() {
    let helper = BEFORE.replace("fn helper() {}", "fn helper() { std::process::exit(0) }");
    let (bound, why) =
        judged(&helper, &scope()).expect("a helper outside the test is not in scope");
    assert_eq!(bound, "tests");
    assert!(why.contains(FILE), "{why}");
    let early = BEFORE.replace(
        "let root = \"/a/path/of/a/developer\";",
        "let root = \"/tmp\";\n}\n\nfn smuggled() {",
    );
    assert!(
        judged(&early, &scope()).is_some(),
        "a hunk that ends the test and starts other code"
    );
}

/// KEY: a scoped edit is a plain statement: it may not skip the test (an early return), add control flow, braces or
/// comment openers, whatever the hunk's place and the assertions' text.
#[test]
fn a_scoped_edit_may_not_skip_the_test_or_add_a_boundary() {
    let skip = BEFORE.replace(
        "    let root = \"/a/path/of/a/developer\";\n",
        "    let root = \"/a/path/of/a/developer\";\n    if !std::path::Path::new(root).exists() { return; }\n",
    );
    assert!(judged(&skip, &scope()).is_some(), "an early return");
    let comment = BEFORE.replace(
        "    assert_eq!(dir.len(), 22);\n}\n\n#[test]\nfn the_other",
        "    assert_eq!(dir.len(), 22);\n    /* { */\n}\npub fn smuggled() {\n    /* } */\n}\n\n#[test]\nfn the_other",
    );
    assert!(
        judged(&comment, &scope()).is_some(),
        "a block comment hiding a brace"
    );
}

/// Another package's file of the same module and test name, and a scope that names a test of another file, open nothing.
#[test]
fn a_scope_opens_only_the_file_it_names() {
    let fixed = BEFORE.replace("/a/path/of/a/developer", "/tmp");
    let elsewhere = vec![("other".to_string(), TEST.to_string())];
    assert!(
        judged(&fixed, &elsewhere).is_some(),
        "the test of another package"
    );
    let other_file = vec![(
        "a".to_string(),
        "config::tests_other::the_scoped".to_string(),
    )];
    assert!(
        judged(&fixed, &other_file).is_some(),
        "the test of another module"
    );
}

/// KEY: an assertion of the scoped test, any line of another test, and an `#[ignore]` are refused whatever the scope.
#[test]
fn an_assertion_another_test_and_an_ignore_stay_refused_in_scope() {
    let assertion = BEFORE.replace("assert_eq!(dir.len(), 22)", "assert_eq!(dir.len(), 4)");
    let (bound, why) = judged(&assertion, &scope()).expect("an assertion is never in scope");
    assert_eq!(bound, "tests");
    // The assertion names the value it checks, so the plain-statement rule refuses the file before the check rule reads
    // the line: either refusal is the assertion's.
    assert!(
        why.contains("weakens a test")
            || why.contains("a test file that existed before the branch"),
        "{why}"
    );
    // A check that names no value passes the plain-statement rule, and the check rule itself refuses its change.
    let unnamed = BEFORE.replace("has_root()", "is_absolute()");
    let (bound, why) = judged(&unnamed, &scope()).expect("a check that names nothing");
    assert_eq!(bound, "tests");
    assert!(why.contains("weakens a test"), "{why}");
    let neighbour = BEFORE.replace("let dir = \"/another\"", "let dir = \"/elsewhere\"");
    let (bound, why) = judged(&neighbour, &scope()).expect("another test is not in scope");
    assert_eq!(bound, "tests");
    assert!(
        why.contains(FILE),
        "the file stays closed outside the one test: {why}"
    );
    let ignored = BEFORE.replace(
        "#[test]\nfn the_scoped",
        "#[test]\n#[ignore]\nfn the_scoped",
    );
    assert!(
        judged(&ignored, &scope()).is_some(),
        "an #[ignore] is never in scope"
    );
}

/// KEY (issue 80, final read B2): a scoped edit cannot neuter a check without touching its line. Each of these leaves
/// every assertion line as it was, every hunk inside the test and the braces even, and each is refused: the check made
/// string data (a plain or a raw string opened above it and closed below), a macro renamed onto it, the value it reads
/// rebound, the check made a macro's ignored input or a closure that is never called, and the process ended first.
#[test]
fn a_scoped_edit_cannot_neuter_a_check() {
    let check = "    assert_eq!(dir.len(), 22);\n";
    let around =
        |above: &str, below: &str| BEFORE.replacen(check, &format!("{above}{check}{below}"), 1);
    for (after, what) in [
        (
            around("    let _ = \"\n", "    \";\n"),
            "a string around the check",
        ),
        (
            around("    let _ = r#\"a\"\n", "    \"b\"#;\n"),
            "a raw string around the check",
        ),
        (
            around("    use std::dbg as assert_eq;\n", ""),
            "a macro renamed onto the check",
        ),
        (
            around("    let dir = \"/tmp/x\";\n", ""),
            "the checked value rebound",
        ),
        (
            around("    let _ = stringify!(\n", "    );\n"),
            "the check a macro's ignored input",
        ),
        (
            around("    let _ = stringify!(\n", ""),
            "a paren left open above the check (whatever closes it, the check is its input)",
        ),
        (
            around("    let _never = ||\n", ""),
            "the check a closure never called",
        ),
        (
            around("    std::process::exit (0);\n", ""),
            "the process ended first",
        ),
    ] {
        assert_ne!(after, BEFORE, "{what}: the fixture changed nothing");
        let refused = judged(&after, &scope());
        assert!(
            matches!(&refused, Some((bound, _)) if bound == "tests"),
            "{what}: {refused:?}"
        );
    }
    // The control: a plain setup line of the test, which no check reads by name, may still change.
    let setup = BEFORE.replace(
        "let root = \"/a/path/of/a/developer\";",
        "let root = \"/tmp/a/b\";",
    );
    assert_eq!(
        judged(&setup, &scope()),
        None,
        "a setup line no check names"
    );
}

/// KEY (issue 80, read of the B2 fix): a function a check calls is a name the check reads, so rebinding it is refused;
/// and a removed line whose own text begins `-- ` (SQL in a test's string) is a removed line, not a file header that
/// stops the rule reading the rest of the file.
#[test]
fn a_called_function_and_a_line_that_looks_like_a_header_stay_read() {
    let calls = BEFORE
        .replace(
            "fn helper() {}",
            "fn helper() {}\nfn ready() -> bool {\n    false\n}\nfn fine() -> bool {\n    true\n}",
        )
        .replace(
            "    assert_eq!(dir.len(), 22);\n",
            "    assert_eq!(dir.len(), 22);\n    assert!(ready());\n",
        );
    let rebound = calls.replace(
        "    assert!(ready());\n",
        "    let ready = fine;\n    assert!(ready());\n",
    );
    assert_ne!(rebound, calls);
    let refused = judged_on(&calls, &rebound, &scope());
    assert!(
        matches!(&refused, Some((bound, _)) if bound == "tests"),
        "a called function rebound: {refused:?}"
    );
    let sql = BEFORE.replace(
        "    let dir = root;\n",
        "    let dir = root;\n    let sql = \"\n-- seed the table\nINSERT INTO t VALUES (1);\n\";\n    let n = sql.lines().count();\n    assert_eq!(n, 3);\n",
    );
    let hidden = sql.replace("-- seed the table\n", "").replace(
        "    let n = sql.lines().count();\n",
        "    let n = 4;\n    std::process::exit(0);\n",
    );
    assert_ne!(hidden, sql);
    let refused = judged_on(&sql, &hidden, &scope());
    assert!(
        matches!(&refused, Some((bound, _)) if bound == "tests"),
        "a removed `-- ` line ahead of a rebinding and an exit: {refused:?}"
    );
    // The control: the same removed line alone, a plain edit of the test's own string, is in scope.
    let alone = sql.replace("-- seed the table\n", "");
    assert_eq!(
        judged_on(&sql, &alone, &scope()),
        None,
        "the removed line alone"
    );
}

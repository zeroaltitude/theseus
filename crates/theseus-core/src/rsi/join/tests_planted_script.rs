//! The public checks take a fix out of a pull request with a script (`scripts/ci/planted.py`, issue 180), because a stranger's change is
//! never run here; the join does it in code (`planted`). Both are asked about one change here: they name the same tests and leave the
//! same tree.

use super::tests::git;
use super::{git as join_git, planted};
use crate::rsi::tests_tree::fixture;
use crate::rsi::tree;

const FILES: &[(&str, &str, &str)] = &[
    // The fix, in a file that also declares its tests: the declaration stays, the fix and another module go.
    (
        "src/lib.rs",
        "pub fn sail() -> u32 {\n    1\n}\n\n#[cfg(test)]\nmod tests_old;\n",
        "mod rope;\npub fn sail() -> u32 {\n    2\n}\n\n#[cfg(test)]\nmod tests_old;\n#[cfg(test)]\nmod tests_new;\n",
    ),
    ("src/rope.rs", "", "pub fn rope() {}\n"),
    ("src/tests_new.rs", "", "#[test]\nfn it_sails() {\n    assert_eq!(super::sail(), 2);\n}\n\n#[tokio::test]\nasync fn it_waits() {}\n"),
    // Of an old tests file, only what was touched.
    (
        "src/tests_old.rs",
        "#[test]\nfn stays() {}\n\n#[test]\nfn moves() {\n    assert!(true);\n}\n",
        "#[test]\nfn stays() {}\n\n#[test]\nfn moves() {\n    assert!(1 == 1);\n}\n",
    ),
    ("docs/sails.md", "one\n", "two\n"),
    ("gone.txt", "x\n", ""),
    ("scripts/test_sails.py", "", "import unittest\n"),
];

#[test]
fn the_script_takes_out_what_the_join_takes_out() {
    let f = fixture();
    let repo = &f.place.repo;
    let put = |at: usize| {
        for file in FILES {
            let (path, text) = (repo.join(file.0), [file.1, file.2][at]);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            match text {
                "" => drop(std::fs::remove_file(&path)),
                text => std::fs::write(&path, text).unwrap(),
            }
        }
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-q", "-m", &format!("version {at}")]);
        git(repo, &["rev-parse", "HEAD"])
    };
    let base = put(0);
    let head = put(1);
    // The merge the public checks stand on: main first, the change second.
    git(repo, &["checkout", "-q", "--detach", &base]);
    git(repo, &["merge", "-q", "--no-ff", "-m", "merge", &head]);

    let t = join_git::detached(&f.place, "planted", "it", &head).unwrap();
    let paths = join_git::paths(&f.place, &base, &head).unwrap();
    let names = planted::tests_of(&f.place, &t.dir, &base, &head, &paths).unwrap();
    planted::undo_fix(&f.place, &t, &base, &paths).unwrap();

    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/ci/planted.py");
    let o = std::process::Command::new("python3")
        .args(["-I", script, "--only-undo"])
        .current_dir(repo)
        .envs(crate::rsi::tests_tree::hermetic())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let said = String::from_utf8_lossy(&o.stdout);
    let last = |n: &String| n.rsplit("::").next().unwrap().to_string();
    let want: Vec<String> = names.iter().map(last).collect();
    let mut told: Vec<&str> = said
        .trim()
        .strip_prefix("its tests: ")
        .unwrap()
        .split(", ")
        .collect();
    told.sort_unstable();
    let mut want: Vec<&str> = want.iter().map(String::as_str).collect();
    want.sort_unstable();
    assert_eq!(told, want);
    assert_eq!(
        want,
        ["it_sails", "it_waits", "moves", "scripts/test_sails.py"]
    );
    for (path, ..) in FILES {
        let read = |at: &std::path::Path| std::fs::read_to_string(at.join(path)).ok();
        assert_eq!(read(repo), read(&t.dir), "{path}");
    }
    let lib = std::fs::read_to_string(repo.join("src/lib.rs")).unwrap();
    assert!(
        lib.contains("    1\n")
            && lib.ends_with("#[cfg(test)]\nmod tests_new;\n")
            && !lib.contains("mod rope"),
        "{lib}"
    );
    tree::close(&f.place, &t).unwrap();
}

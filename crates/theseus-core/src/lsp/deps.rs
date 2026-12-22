//! A dependency's source: a crate cargo downloaded, a git dependency's checkout, or the toolchain's standard library.
//! Such a file is no project of its own, and the hub serves no such folder, but the server of a project that depends on
//! it has read it already (its own `lsp.definition` leads there): that server is asked. A project depends on a crate or
//! a git revision when its `Cargo.lock` lists it, and every Rust project on the standard library. Of several, one
//! connected to comes first, then a configured one before the hub's.

use std::path::{Component, Path};
use std::sync::Arc;

use theseus_tools::paths::canonical_best_effort;

use super::{conn, Board, Serves};

/// What a dependency's file is part of.
#[derive(Debug, PartialEq, Eq)]
enum Dep<'a> {
    /// `registry/src/<index>/<name>-<version>/…`: the name and the version.
    Crate(&'a str, &'a str),
    /// `git/checkouts/<repository>-<hash>/<revision>/…`: the revision's first characters.
    Git(&'a str),
    /// `lib/rustlib/src/rust/library/…`
    Std,
}

/// Whether `v` begins as a version does: three numbers with dots between.
fn is_version(v: &str) -> bool {
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let mut parts = v.splitn(3, '.');
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(a), Some(b), Some(c))
            if digits(a) && digits(b) && c.starts_with(|c: char| c.is_ascii_digit())
    )
}

/// The dependency the resolved Rust file `at` is part of, when it is one.
fn dependency(at: &Path) -> Option<Dep<'_>> {
    if at.extension()? != "rs" {
        return None;
    }
    let names: Vec<&str> = at
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => n.to_str(),
            _ => None,
        })
        .collect();
    let after = |head: &[&str]| {
        let found = names.windows(head.len()).rposition(|w| w == head);
        found.map(|i| &names[i + head.len()..])
    };
    if after(&["lib", "rustlib", "src", "rust", "library"]).is_some() {
        return Some(Dep::Std);
    }
    if let Some([index, dir, _, ..]) = after(&["registry", "src"]) {
        // The first `-` a version follows: a name may hold one itself (`md-5-0.10.6`).
        let split = dir
            .match_indices('-')
            .map(|(i, _)| (&dir[..i], &dir[i + 1..]))
            .find(|(_, version)| is_version(version));
        if let Some((name, version)) = split.filter(|_| index.contains('-')) {
            return Some(Dep::Crate(name, version));
        }
    }
    match after(&["git", "checkouts"]) {
        Some([_, rev, _, ..]) if rev.len() >= 7 && rev.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Some(Dep::Git(rev))
        }
        _ => None,
    }
}

/// Whether the project whose `Cargo.lock` is `lock` depends on `dep`.
fn lists(lock: &str, dep: &Dep) -> bool {
    match dep {
        Dep::Std => true,
        Dep::Crate(name, version) => {
            let name = format!("name = \"{name}\"");
            let version = format!("version = \"{version}\"");
            let mut pairs = lock.lines().zip(lock.lines().skip(1));
            pairs.any(|(a, b)| a == name && b == version)
        }
        Dep::Git(rev) => {
            let rev = format!("#{rev}");
            lock.lines()
                .any(|l| l.starts_with("source = \"git+") && l.contains(&rev))
        }
    }
}

impl Board {
    /// What serves the resolved file `at` when it is a dependency's source; none when it is not one. `Err` is the line
    /// for one no known server's project depends on: its folder is never asked of the hub.
    pub(super) fn by_dependency(&self, at: &Path) -> Option<Result<Serves, String>> {
        let dep = dependency(at)?;
        let on: Vec<Arc<conn::Server>> = self
            .servers
            .iter()
            .cloned()
            .chain(self.hubbed())
            .filter(|s| {
                s.entry.serves(at)
                    && std::fs::read_to_string(s.entry.root.join("Cargo.lock"))
                        .is_ok_and(|lock| lists(&lock, &dep))
            })
            .collect();
        let one = on.iter().find(|s| s.up().is_some()).or_else(|| on.first());
        Some(
            one.map(|s| Serves {
                entry: s.entry.clone(),
                root: canonical_best_effort(&s.entry.root),
                mirror: None,
                wt: None,
            })
            .ok_or_else(|| {
                format!(
                    "{} is a dependency's source, and no language server here is on a project that depends on it: \
                     ask about a use of it in your project first, or use fs_read and fs_grep",
                    at.display()
                )
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dependencys_file_is_known_by_where_it_lies() {
        let of = |p: &'static str| dependency(Path::new(p));
        let reg = "/h/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f";
        assert_eq!(
            of("/h/.cargo/registry/src/index.crates.io-1949/itoa-1.0.11/src/lib.rs"),
            Some(Dep::Crate("itoa", "1.0.11")),
            "{reg}"
        );
        assert_eq!(
            of("/c/registry/src/i-1/md-5-0.10.6/src/lib.rs"),
            Some(Dep::Crate("md-5", "0.10.6"))
        );
        assert_eq!(
            of("/c/registry/src/i-1/wasi-0.11.0+wasi-snapshot-preview1/src/lib.rs"),
            Some(Dep::Crate("wasi", "0.11.0+wasi-snapshot-preview1"))
        );
        assert_eq!(
            of("/c/git/checkouts/repo-0a1b/3f9c2ab/src/lib.rs"),
            Some(Dep::Git("3f9c2ab"))
        );
        assert_eq!(
            of("/r/toolchains/stable/lib/rustlib/src/rust/library/core/src/lib.rs"),
            Some(Dep::Std)
        );
        // A project's own folders of these names, and a file of another language.
        assert_eq!(of("/p/registry/src/api/handlers/mod.rs"), None);
        assert_eq!(of("/p/git/checkouts/notes/drafts/a.rs"), None);
        assert_eq!(of("/c/registry/src/i-1/itoa-1.0.11/README.md"), None);
    }

    #[test]
    fn a_lock_lists_a_crate_by_name_and_version_and_a_git_one_by_revision() {
        let lock =
            "[[package]]\nname = \"itoa\"\nversion = \"1.0.11\"\n\n[[package]]\nname = \"g\"\n\
                    version = \"0.1.0\"\nsource = \"git+https://x/g#3f9c2ab99\"\n";
        assert!(lists(lock, &Dep::Crate("itoa", "1.0.11")));
        assert!(!lists(lock, &Dep::Crate("itoa", "1.0.1")));
        assert!(!lists(lock, &Dep::Crate("toa", "1.0.11")));
        assert!(lists(lock, &Dep::Git("3f9c2ab")));
        assert!(!lists(lock, &Dep::Git("abcdef0")));
        assert!(lists(lock, &Dep::Std));
    }
}

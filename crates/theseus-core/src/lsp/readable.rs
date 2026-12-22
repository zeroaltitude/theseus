//! What a code tool may read of a file a language server named, or the build's own walk found
//! (review r1, finding 3). The gate judges the file a call names; the files in a server's answer
//! (a definition's, a reference's, an implementation's, a call site's, a rename's) and the text
//! mentions' walk are read in the daemon, and the server that named them runs outside it, under no
//! mask of Theseus's (issue 143). So each is put
//! through the rule a file tool's read in that session goes through, before a byte of it is read
//! or a document of it opened in a server:
//!
//! - inside the workspace roots, or inside a configured server's own `root` (issue 144: the served
//!   checkout, which the services keep at main and nobody edits, is what the servers answer about,
//!   so its results are shown), or inside a working tree the board has recognised as a checkout of a
//!   served repository (issue 145: a lane in `~/lanes-local`, a worktree anywhere, known by its
//!   object store holding the served history's first commit, `overlay`), by its resolved path (a
//!   link out of them is judged where it lands, as `ToolCtx::resolve` judges a file tool's path).
//!   **Read-only:** this rule only names and reads a server's results; a file tool's roots
//!   (`[tools].roots`, the policy's "outside" notice, every write) are not this rule's and do not
//!   grow with it;
//! - not on the floor (`ToolCtx::floor`), and not covered by the light mask a job is born under (its
//!   hidden and private paths, its veiled directories but for what they show);
//! - an `fs.read` of it would run without asking: the gate's policy (`ToolPolicy::decide_with`,
//!   its floor and `fs.read`'s posture, a tightening included), when the board runs in a runtime;
//! - a regular file of at most [`MAX_FILE_BYTES`], read from its resolved path, the last
//!   component not followed.
//!
//! The code and `lsp.*` tools are private places' alone (`places::offered`), so a shared place's
//! narrower read rule never applies to them. A path that fails is left out of the answer, never
//! read, and the answer says how many were ([`left_out`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use theseus_kernel::mask::Veil;
use theseus_tools::{paths, Access, Plan, Resource, ToolCtx};

use super::Board;
use crate::policy::Posture;
use crate::toolrun::ToolRuntime;

/// The most of one such file that is read.
pub(super) const MAX_FILE_BYTES: u64 = 4 << 20;

/// One call's rule ([`Board::readable`]).
#[derive(Clone)]
pub(crate) struct Readable {
    roots: Vec<PathBuf>,
    /// The configured servers' own roots: readable for a server's results, never a file tool's root.
    served: Vec<PathBuf>,
    /// The working trees the board knows, and whether each is a checkout of a served repository: one that is is
    /// readable for a server's results as `served` is (issue 145). Read when a path is judged, so a checkout the
    /// call's own question recognised counts.
    checkouts: Option<Arc<std::sync::Mutex<super::Checkouts>>>,
    floor: Vec<PathBuf>,
    hidden: Vec<PathBuf>,
    veiled: Vec<Veil>,
    rt: Option<Arc<ToolRuntime>>,
}

impl Board {
    /// The rule for a call with `ctx`: its roots and floor, the mask a job is born under now,
    /// and the runtime's policy.
    pub(crate) fn readable(&self, ctx: &ToolCtx) -> Readable {
        let canon = |p: &PathBuf| paths::canonical_best_effort(p);
        let mask = self.sandbox.get().map(|s| s.mask_for(&self.env));
        let (hidden, veiled) = match mask {
            Some(m) => (
                m.hide.iter().chain(m.private.iter()).map(canon).collect(),
                m.veil
                    .into_iter()
                    .map(|v| Veil {
                        dir: canon(&v.dir),
                        show: v.show,
                    })
                    .collect(),
            ),
            None => (Vec::new(), Vec::new()),
        };
        Readable {
            roots: ctx.roots.iter().map(canon).collect(),
            served: self.servers.iter().map(|s| canon(&s.entry.root)).collect(),
            checkouts: Some(self.checkouts.clone()),
            floor: ctx.floor.iter().map(canon).collect(),
            hidden,
            veiled,
            rt: self.runtime(),
        }
    }
}

impl Readable {
    /// `path` resolved, when this session may read it (the module's rule); else none.
    pub(crate) fn may(&self, path: &Path) -> Option<PathBuf> {
        let p = std::fs::canonicalize(path).ok()?;
        if !self.open_to(&p) || !self.policy_reads(&p) {
            return None;
        }
        let m = std::fs::metadata(&p).ok()?;
        (m.is_file() && m.len() <= MAX_FILE_BYTES).then_some(p)
    }

    /// Whether an answer may name `path`, which may not be there: inside the workspace roots, off the floor, not
    /// covered by the mask, and one an `fs.read` would not ask for. Of its text it says nothing.
    pub(crate) fn may_name(&self, path: &Path) -> bool {
        let p = paths::canonical_best_effort(path);
        self.open_to(&p) && self.policy_reads(&p)
    }

    /// The rule's part that is about places alone, for a resolved path.
    fn open_to(&self, p: &Path) -> bool {
        let within = |dirs: &[PathBuf]| dirs.iter().any(|d| paths::within(p, d));
        let veiled = self.veiled.iter().any(|v| {
            paths::within(p, &v.dir) && !v.show.iter().any(|s| paths::within(p, &v.dir.join(s)))
        });
        (within(&self.roots) || within(&self.served) || self.recognised(p))
            && !within(&self.floor)
            && !within(&self.hidden)
            && !veiled
    }

    /// Whether the resolved `p` is in a working tree the board has recognised as a checkout of a served repository.
    fn recognised(&self, p: &Path) -> bool {
        let Some(all) = &self.checkouts else {
            return false;
        };
        let Some(wt) = theseus_tools::worktree::checkout_of(p) else {
            return false;
        };
        super::lock(all)
            .iter()
            .any(|((tree, _), same)| *same && *tree == wt)
    }

    /// Whether the gate's policy lets an `fs.read` of `p` run without asking: not the floor's,
    /// not Theseus's own text (told, issue 146), and not held at `approve`. With no runtime (a bare board), the rest of the rule alone.
    fn policy_reads(&self, p: &Path) -> bool {
        let Some(rt) = &self.rt else {
            return true;
        };
        let Some(read) = rt.registry.get("fs.read") else {
            return true;
        };
        let plan = Plan {
            resources: vec![Resource {
                path: p.to_path_buf(),
                access: Access::Read,
            }],
            summary: format!("read {}", p.display()),
            ..Default::default()
        };
        let t = rt.tightened.get("fs.read");
        let d = rt.policy.decide_with(
            read.as_ref(),
            &plan,
            t.as_ref().map(crate::tighten::as_tightened),
        );
        // A read of Theseus's own text runs told (issue 146); a server's result would show it with
        // no notice, so it stays out, as when the floor asked for it.
        !d.floor && d.own_text.is_none() && d.posture != Posture::Approve
    }

    /// `path`'s text, when this session may read it: at most [`MAX_FILE_BYTES`], from its
    /// resolved path. Blocking.
    pub(crate) fn text(&self, path: &Path) -> Option<String> {
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;
        let p = self.may(path)?;
        let f = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(p)
            .ok()?;
        if !f.metadata().ok()?.is_file() {
            return None;
        }
        let mut buf = Vec::new();
        f.take(MAX_FILE_BYTES).read_to_end(&mut buf).ok()?;
        Some(String::from_utf8_lossy(&buf).into_owned())
    }

    /// `path`'s lines, when this session may read it ([`Readable::text`]).
    pub(crate) async fn lines(&self, path: &Path) -> Option<Vec<String>> {
        let (me, path) = (self.clone(), path.to_path_buf());
        tokio::task::spawn_blocking(move || me.text(&path))
            .await
            .ok()
            .flatten()
            .map(|t| t.lines().map(String::from).collect())
    }
}

/// What an answer says of the `n` results it left out, or nothing for none.
pub(crate) fn left_out(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "1 result in a place this session may not read is left out.".into(),
        n => format!("{n} results in places this session may not read are left out."),
    }
}

/// What an answer says when its server found `n` results (`of`: what they are of, in words) and every one is in a place this session
/// may not read (issue 144): found, and withheld, never "finds no".
pub(crate) fn all_left_out(server: &str, n: usize, (one, many): (&str, &str), of: &str) -> String {
    match n {
        1 => format!(
            "{server} finds 1 {one} {of}, in a place this session may not read, so it is not shown."
        ),
        n => format!(
            "{server} finds {n} {many} {of}, all in places this session may not read, so none is shown."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file inside the roots is read; one outside them, one a link inside them leads outside,
    /// one on the floor, a directory, and one past the bound are not.
    #[test]
    fn only_a_regular_bounded_file_inside_the_roots_and_off_the_floor_is_read() {
        let d = tempfile::tempdir().unwrap();
        let (root, out, floor) = (
            d.path().join("w"),
            d.path().join("out"),
            d.path().join("w/f"),
        );
        for p in [&root, &out, &floor] {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(out.join("s.rs"), "secret\n").unwrap();
        std::fs::write(floor.join("k.rs"), "key\n").unwrap();
        std::os::unix::fs::symlink(out.join("s.rs"), root.join("link.rs")).unwrap();
        let big = std::fs::File::create(root.join("big.rs")).unwrap();
        big.set_len(MAX_FILE_BYTES + 1).unwrap();
        let mut ctx = ToolCtx::for_tests(&root);
        ctx.floor = vec![floor.clone()];
        let board = Board::new(&crate::Config::example().lsp, vec![]);
        let r = board.readable(&ctx);
        assert_eq!(r.text(&root.join("a.rs")).as_deref(), Some("fn a() {}\n"));
        for p in [
            out.join("s.rs"),
            root.join("link.rs"),
            floor.join("k.rs"),
            root.clone(),
            root.join("big.rs"),
            root.join("none.rs"),
        ] {
            assert_eq!(r.text(&p), None, "{}", p.display());
        }
        assert_eq!(left_out(0), "");
        assert_eq!(
            all_left_out("rust-x", 7, ("implementation", "implementations"), "of `Timeline`"),
            "rust-x finds 7 implementations of `Timeline`, all in places this session may not read, so none is shown."
        );
        assert!(all_left_out("rust-x", 1, ("call", "calls"), "into `f`")
            .contains("finds 1 call into `f`, in a place"));
        assert_eq!(
            left_out(2),
            "2 results in places this session may not read are left out."
        );
    }

    /// A configured server's root is readable for its results (issue 144), as far as the rest of the rule lets it
    /// (the floor still holds); the session's file-tool roots are not grown by it.
    #[test]
    fn a_served_root_is_readable_for_results_and_no_file_tool_root() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (work, served, other) = (base.join("w"), base.join("served"), base.join("other"));
        for p in [&work, &served.join("keys"), &other] {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(served.join("a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(served.join("keys/k.rs"), "key\n").unwrap();
        std::fs::write(other.join("b.rs"), "fn b() {}\n").unwrap();
        let mut cfg = crate::Config::example().lsp;
        cfg.servers.insert(
            "rust-x".into(),
            crate::config::LspServerConfig {
                extensions: vec!["rs".into()],
                root: Some(served.display().to_string()),
                connect: Some(base.join("run/x.sock").display().to_string()),
                ..Default::default()
            },
        );
        let mut ctx = ToolCtx::for_tests(&work);
        ctx.floor = vec![served.join("keys")];
        let r = Board::new(&cfg, vec![]).readable(&ctx);
        assert_eq!(r.text(&served.join("a.rs")).as_deref(), Some("fn a() {}\n"));
        assert!(r.may_name(&served.join("a.rs")));
        assert_eq!(r.text(&served.join("keys/k.rs")), None, "the floor holds");
        assert_eq!(r.text(&other.join("b.rs")), None, "no other folder");
        // The call's own roots, which every file tool and the policy read, are as they were.
        assert_eq!(ctx.roots, vec![work]);
        let without = Board::new(&crate::Config::example().lsp, vec![]).readable(&ctx);
        assert_eq!(without.text(&served.join("a.rs")), None);
    }
}

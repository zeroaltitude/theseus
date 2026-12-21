//! What a code tool may read of a file a language server named, or the build's own walk found
//! (review r1, finding 3). The gate judges the file a call names; the files in a server's answer
//! (a definition's, a reference's, an implementation's, a call site's, a rename's) and the text
//! mentions' walk are read in the daemon, and the server that named them runs outside it, under no
//! mask of Theseus's (issue 143). So each is put
//! through the rule a file tool's read in that session goes through, before a byte of it is read
//! or a document of it opened in a server:
//!
//! - inside the workspace roots, by its resolved path (a link out of them is judged where it
//!   lands, as `ToolCtx::resolve` judges a file tool's path);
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
        within(&self.roots) && !within(&self.floor) && !within(&self.hidden) && !veiled
    }

    /// Whether the gate's policy lets an `fs.read` of `p` run without asking: not the floor's,
    /// and not held at `approve`. With no runtime (a bare board), the rest of the rule alone.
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
        !d.floor && d.posture != Posture::Approve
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
            left_out(2),
            "2 results in places this session may not read are left out."
        );
    }
}

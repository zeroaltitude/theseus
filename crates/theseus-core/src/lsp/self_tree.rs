//! The own-tree rule for the `code.*` tools (review r1, finding 1). A self task's edits in its
//! own tree start no server under the board's confinement (`edits::in_tree`, theseus-kq4z4): the
//! tree's builds may run in L1, and the board's confinement (`confine`) is L0. `code.read` and
//! `code.replace` started one there all the same, at their first call, before the edit hook ever
//! looked: so in a self session's own tree they use a server already up for the file's root, or
//! start one inside the builder's own confinement (`self_build`, issue 142), as an edit does;
//! where none can start there, the call is refused with the reason and what to use instead.
//!
//! The `lsp.*` tools take the same path (issue 142): their first start for a root is judged at
//! `proc.run`'s posture at the gate (`lsp::gate`), and in the calling self session's own tree the
//! server then starts only inside the builder's confinement, never under the board's L0 one.
//! Any other session's start for a root inside the self loop's directory is refused (review r2,
//! finding 3), and a server up there that was not started in the tree's builder's confinement
//! does not serve the self session: it is stopped and the confined one started.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use theseus_tools::ToolCtx;

use super::{Board, Live, Spec};
use crate::toolrun::ToolRuntime;

impl Board {
    /// The runtime the board's tools run in, for what a call's session may do (its own tree,
    /// its reads): set once the core is built.
    pub fn attach_runtime(&self, rt: Weak<ToolRuntime>) {
        let _ = self.rt.set(rt);
    }

    pub(super) fn runtime(&self) -> Option<Arc<ToolRuntime>> {
        self.rt.get().and_then(Weak::upgrade)
    }

    /// The own tree of the self task whose session makes this call (`rsi::own_tree`), named by
    /// the call's reads binding; none for any other session, or a call bound to none.
    pub(super) fn own_tree(&self, ctx: &ToolCtx) -> Option<PathBuf> {
        let session = ctx.reads.as_ref()?.session()?.to_string();
        let rt = self.runtime()?;
        crate::rsi::own_tree::of(&rt, &session)
    }

    /// The server for `spec` on `root`, for a `code.*` or `lsp.*` call on `path`: [`Board::live`],
    /// but in the calling self session's own tree a server already up, or one started inside the
    /// builder's own confinement (`self_build`), never one under the board's.
    pub(super) async fn live_for_code(
        self: &Arc<Self>,
        ctx: &ToolCtx,
        spec: &Spec,
        root: &Path,
        path: &Path,
    ) -> Result<Arc<Live>, String> {
        let own = self.own_tree(ctx);
        if !super::edits::in_tree(own.as_deref(), path) {
            return self.live(spec, root).await;
        }
        let session = ctx
            .reads
            .as_ref()
            .and_then(|r| r.session())
            .unwrap_or_default()
            .to_string();
        self.live_self(&session, spec, root).await.map_err(|why| {
            format!(
                "{} is in this self task's own tree, where no language server is started \
                 outside the builder's own confinement, and none could start in it ({why}), \
                 and no {} is up for {}: read it with fs_read or fs_grep, and change it with \
                 fs_edit. Nothing was read or written.",
                path.display(),
                spec.name,
                root.display()
            )
        })
    }
}

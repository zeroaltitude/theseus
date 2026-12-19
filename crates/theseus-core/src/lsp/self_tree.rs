//! The own-tree rule for the `code.*` tools (review r1, finding 1). A self task's edits in its
//! own tree start no language server (`edits::in_tree`, theseus-kq4z4): the tree's builds run in
//! L1, and a server, confined as it is (`confine`), is L0. `code.read` and `code.replace` started
//! one there all the same, at their first call, before the edit hook ever looked: so in a self
//! session's own tree they use a server already up for the file's root, as an edit does, and
//! start none cold; the call is refused with a sentence that says what to use instead.
//!
//! The `lsp.*` tools are unchanged: their start in a self tree is judged at `proc.run`'s posture
//! (`lsp::gate`), the exception the build kept.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use theseus_tools::ToolCtx;

use super::{Board, Key, Live, Spec};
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

    /// The server for `spec` on `root`, for a `code.*` call on `path`: [`Board::live`], but in
    /// the calling self session's own tree only a server already up, never one started cold.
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
        let key: Key = (spec.name.clone(), root.to_path_buf());
        let Some(live) = self.up_for(&key) else {
            return Err(format!(
                "{} is in this self task's own tree, where no language server is started (the \
                 tree's builds run in L1; a server would run in L0), and no {} is up for {}: \
                 read it with fs_read or fs_grep, and change it with fs_edit. Nothing was read \
                 or written.",
                path.display(),
                spec.name,
                root.display()
            ));
        };
        live.touch();
        let _ = live.client.wait_ready(self.timeout).await;
        Ok(live)
    }
}

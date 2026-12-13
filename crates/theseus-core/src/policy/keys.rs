//! A key Theseus was given tells the owner and never asks him (issue 116; the owner, 2026-12-13:
//! "notify only -- 'hey i used a key, you should know'").
//!
//! The keys are what the owner made available: the 1Password token file the daemon was pointed at
//! (`ToolPolicy::keys`), and each secret the broker grants (`broker::Broker::posture_of`, which
//! reads a granted secret's `approve` as notify). A call given one runs at no looser a posture than
//! notify, and its reason and notice name the key, never its value. The floor keeps Theseus's own
//! state and the 1Password CLI's own sign-in, which is no key Theseus was given; its words say
//! which of the two a hold is about ([`floor_words`]).
//!
//! What stays as it was: the light mask still hides the token file from every shell child, and an
//! L1 view still shows none of it; a key's use is told, and nothing of the sandbox changes.

use std::path::{Component, Path};

/// The setting a key's notice names when it raised an `open` line.
pub const SETTING: &str = "a key Theseus was given";

/// The key's words in a reason and its notice: the key, by name, and that it is told.
pub const LABEL: &str =
    "used a key: the 1Password service-account token, told and not asked; its value is never shown";

/// The keys Theseus was given as files, from `cfg` (canonical): the 1Password token file the daemon
/// was pointed at, by flag or by environment. The daemon names it, never the TOML, so a config cannot
/// make a path a key.
pub(crate) fn given(cfg: &crate::Config) -> Vec<std::path::PathBuf> {
    cfg.op_token_file
        .iter()
        .map(|f| theseus_tools::paths::canonical_best_effort(f))
        .collect()
}

/// What a floor path holds, in the floor's words: the 1Password CLI's own sign-in (`~/.config/op`),
/// or Theseus's own state.
pub(crate) fn floor_words(p: &Path) -> &'static str {
    if is_op_sign_in(p) {
        "the 1Password CLI's own sign-in, not a key Theseus was given"
    } else {
        super::FLOOR_STATE
    }
}

/// Whether `p` is in a `.config/op` directory: the 1Password CLI's own sign-in.
fn is_op_sign_in(p: &Path) -> bool {
    let parts: Vec<Component<'_>> = p.components().collect();
    parts
        .windows(2)
        .any(|w| w[0].as_os_str() == ".config" && w[1].as_os_str() == "op")
}

#[cfg(test)]
mod tests;

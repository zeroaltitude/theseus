//! What Theseus's two terminal multiplexer adapters share (issue 83): herdr's (`herdr*.rs`,
//! `contrib/herdr/`) and Rex's (`rex_setup.rs`; the daemon's side is theseus-core's `rex`). Where the
//! two have the same shape it is written once, here, so adding a multiplexer does not copy another:
//!
//! - **The keys** ([`KEYS`]): what each key does, the command a multiplexer with no plugin of its
//!   own runs for it, and its key in each one's syntax (herdr's `prefix+a`; Rex, which has no prefix
//!   key, `ctrl+alt+a`). herdr's snippet and plugin bind all eight; Rex's binds the three that need
//!   nothing of a pane (answer, the terminal UI, the main conversation).
//! - **The setup helper** ([`Setup`], [`run`]): `theseus <multiplexer> setup` prints what to paste,
//!   and with `--config FILE` says what that file lacks. It reads and prints; it never writes.
//!
//! Where they differ each keeps its own: herdr's plugin, socket API and sidebar tokens; Rex's Lua
//! (`init.lua`), its events and its Program Status Protocol, which Theseus's CLI and TUI already speak
//! (`program_status`).

use std::path::Path;

use anyhow::{Context, Result};

/// A key Theseus binds in a multiplexer.
pub struct Binding {
    /// The key, as herdr writes it (`prefix+a`); [`Binding::rex_key`] is Rex's.
    pub key: &'static str,
    /// The action, as herdr's plugin names it (`theseus.answer`).
    pub action: &'static str,
    pub description: &'static str,
    /// What a multiplexer with no plugin runs for it, after `theseus`: none where the action needs
    /// the focused pane's own tokens, which only herdr's plugin has.
    pub runs: Option<&'static [&'static str]>,
}

impl Binding {
    /// The action's own word: `answer` of `theseus.answer`.
    pub fn id(&self) -> &'static str {
        self.action.strip_prefix("theseus.").unwrap_or(self.action)
    }

    /// The key in Rex's syntax: Rex has no prefix key, so `prefix+` is `ctrl+alt+`.
    pub fn rex_key(&self) -> String {
        match self.key.strip_prefix("prefix+") {
            Some(rest) => format!("ctrl+alt+{rest}"),
            None => self.key.to_string(),
        }
    }

    /// The action's name in Rex's `init.lua`, which may not hold a dot.
    pub fn rex_action(&self) -> String {
        format!("theseus_{}", self.id())
    }
}

/// The owner's keys (2026-10-08): answer, next, the TUI, stop, a new task, back to main, inspect a
/// task, pause or resume one.
pub const KEYS: [Binding; 8] = [
    Binding {
        key: "prefix+a",
        action: "theseus.answer",
        description: "answer the focused task's question",
        runs: Some(&["herdr", "answer", "--oldest"]),
    },
    Binding {
        key: "prefix+shift+a",
        action: "theseus.next",
        description: "jump to the task that has waited longest",
        runs: None,
    },
    Binding {
        key: "prefix+t",
        action: "theseus.tui",
        description: "the Theseus terminal UI",
        runs: Some(&["tui"]),
    },
    Binding {
        key: "prefix+shift+s",
        action: "theseus.stop",
        description: "stop the focused task or conversation",
        runs: None,
    },
    Binding {
        key: "prefix+n",
        action: "theseus.new",
        description: "start a task",
        runs: None,
    },
    Binding {
        key: "prefix+m",
        action: "theseus.main",
        description: "back to the main conversation",
        runs: Some(&["chat"]),
    },
    Binding {
        key: "prefix+i",
        action: "theseus.inspect",
        description: "read the focused task's transcript",
        runs: None,
    },
    Binding {
        key: "prefix+p",
        action: "theseus.pause",
        description: "pause the focused task, or resume it",
        runs: None,
    },
];

/// The key of `action` (`theseus.main`), as herdr writes it.
pub fn key_of(action: &str) -> &'static str {
    KEYS.iter()
        .find(|k| k.action == action)
        .map_or("", |k| k.key)
}

/// One multiplexer's setup helper.
pub trait Setup {
    /// Its command's name: `herdr`, `rex`.
    fn name(&self) -> &'static str;
    /// What to paste.
    fn snippet(&self) -> String;
    /// What a config lacks, one line each; empty when it has everything.
    fn lacks(&self, text: &str) -> Result<Vec<String>>;
}

/// `theseus <multiplexer> setup [--config FILE]`: the snippet, or what FILE lacks.
pub fn run(setup: &dyn Setup, config: Option<&Path>) -> Result<()> {
    let Some(path) = config else {
        print!("{}", setup.snippet());
        return Ok(());
    };
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading {} (read only)", path.display()))?;
    let missing = setup.lacks(&text)?;
    if missing.is_empty() {
        println!("{} has everything the snippet has", path.display());
    } else {
        println!("{} lacks:", path.display());
        for m in &missing {
            println!("  {m}");
        }
        println!(
            "`theseus {} setup` prints the snippet to paste",
            setup.name()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_has_one_action_and_rex_keys_have_no_prefix() {
        let mut keys: Vec<&str> = KEYS.iter().map(|k| k.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), KEYS.len(), "a key bound twice");
        for k in &KEYS {
            assert!(k.action.starts_with("theseus."), "{}", k.action);
            assert!(!k.rex_key().contains("prefix"), "{}", k.rex_key());
            assert!(!k.rex_action().contains('.'), "{}", k.rex_action());
        }
        assert_eq!(KEYS[0].rex_key(), "ctrl+alt+a");
        assert_eq!(KEYS[1].rex_key(), "ctrl+alt+shift+a");
        assert_eq!(key_of("theseus.main"), "prefix+m");
        assert_eq!(key_of("theseus.nothing"), "");
    }
}

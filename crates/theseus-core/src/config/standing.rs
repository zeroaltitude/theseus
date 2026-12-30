//! `[standing]`: one setting, `yes_fact`. (`capture` is retired with the standing records, build 315:
//! `retired_keys.rs`.)
//!
//! - `yes_fact`: a turn in which `chat.answer_question` answered a waiting
//!   question carries a harness fact naming what was answered and what was NOT
//!   (`yes_fact.rs`, theseus-2yowd), in the request's tail, for that turn only.
//!   **False**: the tool's own result is all that is said. It is a way for the
//!   harness to be told into a turn, so it stays off until the golden system
//!   blocks have been re-walked with it on.
//!
//!   Its producer changed with chat-acts-are-tools (S43-1): it used to be
//!   `rpc/answer_in_words.rs`, which matched a yes in the owner's words. There
//!   is no such matcher now, and the key gates the same block from the tool
//!   that replaced it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandingConfig {
    #[serde(default)]
    pub yes_fact: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The template's `[standing]` is the default.
    #[test]
    fn the_templates_standing_section_is_the_default() {
        let cfg = crate::Config::from_toml(crate::Config::EXAMPLE_TOML).unwrap();
        assert_eq!(cfg.standing, StandingConfig::default());
        // The turn fact is off until the golden system blocks are re-walked
        // with it on (theseus-2yowd).
        assert!(!cfg.standing.yes_fact);
        assert!(crate::Config::EXAMPLE_TOML.contains("# [standing]\n# yes_fact = false"));
        let on = crate::Config::from_toml("[standing]\nyes_fact = true\n").unwrap();
        assert!(on.standing.yes_fact);
        assert!(crate::Config::from_toml("[standing]\nbogus = 1\n").is_err());
    }
}

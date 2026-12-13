//! A self-improvement session never makes a card about Theseus's own state (issue 116).
//!
//! An unattended self review searched Theseus's own store for an action's id, and each look asked
//! the owner: a card for every `fs.list` and `fs.grep`, at night, about something no answer of his
//! makes part of a self build. A self session's call that the floor would hold on Theseus's own state
//! (its store, spool and index, the bindings file, the settings file, the crash files, the prompt
//! files, the sealed sets) is refused instead, in words that name the tool to use. The 1Password
//! CLI's own sign-in is held the same way. A key Theseus was given is not the floor's (it is told,
//! `policy::keys`), and nothing else a self session does changes: what fails open still fails open
//! (`own_tree::failing_open`), and its own tree is no floor path. No other session changes: theirs
//! still ask.
//!
//! The words: to see how an action went, `self.evidence` with kind `action` and its id; for a cause's
//! rows, kind `cause`; for a setting, `config.show`.

use theseus_tools::Plan;

use crate::toolrun::ToolRuntime;

/// The refusal's lead, which a test and the nightly read can find.
/// The gate puts "Not run: " before it, as before every refusal.
pub(crate) const LEAD: &str = "a self session does not look into Theseus's own state";

/// Why a self session's call is refused, or none: the floor holds a path it is given as Theseus's
/// own state ([`crate::policy::ToolPolicy::state_of`]), and the session is the self loop's.
pub(crate) fn refusal(rt: &ToolRuntime, session: Option<&str>, plan: &Plan) -> Option<String> {
    let what = rt.policy.state_of(plan)?;
    if !super::own_tree::is_self(rt, session?) {
        return None;
    }
    Some(words(&what))
}

/// The refusal's words for the floor's sentence `what`.
pub(crate) fn words(what: &str) -> String {
    format!(
        "{LEAD} ({what}), and asks no one about it. To see how an action went, call \
         `self.evidence` with kind \"action\" and its id (its tool, when it ran, how it ended); for \
         a cause's ledger rows, kind \"cause\"; for a setting, `config.show`."
    )
}

// Its tests run a self session through the whole core:
// `rsi/tests_pr/own_tree/own_state_refused.rs`.

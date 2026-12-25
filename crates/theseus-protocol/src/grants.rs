//! A question's other yes, beside a plain one: a plan's (theseus-lyxy),
//! "approve the plan, and move this conversation to edits mode"; and a held
//! look's (issue 54), "approve, and clear the hold". The question carries the offer
//! (`ConfirmRequest.grant_offer`), worded once here; an answer that takes it
//! echoes its pattern (`ActionConfirmParams.grant`), which the daemon checks
//! against what it offered, so a client can never widen it.
//!
//! Scoped grants ("yes, and don't ask again" for a command's prefix, or for
//! edits in the project) and earned autonomy used to share this file and
//! `earned.rs`; neither could fire under `enforcement = notify`, and both are
//! gone. `SessionGrant` stays only as what the edits mode's matching rule
//! reads (`policy::grants::covers`).

use serde::{Deserialize, Serialize};

/// The answer option that approves and takes the offer (`work.answer`).
pub const APPROVE_GRANT: &str = "approve_grant";

/// The scope of an offer: this conversation.
pub const SCOPE_SESSION: &str = "session";
/// The scope of a contributed change's offer: until the owner ends it.
pub const SCOPE_ALWAYS: &str = "always";
/// What edits mode covers: edits under the project directory.
pub const KIND_EDITS: &str = "edits";
/// A plan question's other yes: approve the plan and move the conversation
/// to edits mode. The plan's tool sets the mode.
pub const KIND_MODE: &str = "mode";
/// A look, the settings read or a profile call held after outside text or by
/// the `injection` flag: approve it and clear the hold. Its pattern says which.
pub const KIND_CLEAR: &str = "clear";
/// What a clear's press clears: outside text read since the owner spoke.
pub const CLEAR_OUTSIDE: &str = "outside";
/// What a clear's press clears: the session's `injection` flag.
pub const CLEAR_FLAG: &str = "flag";
/// A typed GitHub act's other yes (issue 92): approve it, and let this conversation's acts on one
/// repository's pull requests by one author run with a notice for some hours. Its pattern is
/// `<owner/name> by <author>`.
pub const KIND_GITHUB: &str = "github";
/// A group's other yes (issue 98): approve a call undo raised, and let this conversation's calls of the same kind
/// like it run with a notice for some hours. Its pattern is `<kind> like <call>`, the call by the digest of its tool
/// and input.
pub const KIND_GROUP: &str = "group";

/// A contributed change's other yes (issue 160): send this one, and every later one to the same places, with no card.
/// Its pattern is `<fork> to <root>`, or `<fork>` alone.
pub const KIND_CONTRIBUTE: &str = "contribute";

/// What a question offers besides a plain yes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct GrantOffer {
    /// `session`: the rest of this conversation.
    pub scope: String,
    /// `mode` (a plan's edits mode).
    pub kind: String,
    /// What it covers; an answer echoes it.
    pub pattern: String,
    /// The offer in words, as every surface shows it.
    pub words: String,
}

impl GrantOffer {
    /// A plan question's offer (theseus-lyxy): the plan, and then edits mode.
    pub fn mode_edits() -> Self {
        Self {
            scope: SCOPE_SESSION.into(),
            kind: KIND_MODE.into(),
            pattern: "edits".into(),
            words:
                "yes, and move this conversation to edits mode (file edits here run with a notice)"
                    .into(),
        }
    }

    /// A held look's offer (issue 54): approve the call and clear the hold
    /// that asked, the flag's when `flag`, else outside text's.
    pub fn clear(flag: bool) -> Self {
        let (pattern, words) = match flag {
            true => (
                CLEAR_FLAG,
                "yes, and clear the injection flag (what it flagged stays in this conversation)",
            ),
            false => (
                CLEAR_OUTSIDE,
                "yes, and stop asking until this conversation reads text from outside again",
            ),
        };
        Self {
            scope: SCOPE_SESSION.into(),
            kind: KIND_CLEAR.into(),
            pattern: pattern.into(),
            words: words.into(),
        }
    }

    /// A GitHub act's offer (issue 92): one repository, one pull-request author, `hours` long.
    pub fn github(repo: &str, author: &str, hours: u64) -> Self {
        Self {
            scope: SCOPE_SESSION.into(),
            kind: KIND_GITHUB.into(),
            pattern: format!("{repo} by {author}"),
            words: format!(
                "yes, and for {hours} hours let this conversation reply, resolve, unresolve and \
                 comment on {repo} pull requests by {author}, each with a notice (a deletion still \
                 asks)"
            ),
        }
    }

    /// A group's offer (issue 98): calls of `kind` (its id) like the call `digest` names, in this conversation,
    /// `hours` long. `words` names the kind as the owner reads it.
    pub fn group(kind: &str, kind_words: &str, digest: &str, hours: u64) -> Self {
        Self {
            scope: SCOPE_SESSION.into(),
            kind: KIND_GROUP.into(),
            pattern: format!("{kind} like {digest}"),
            words: format!(
                "yes, and for {hours} hours let this conversation run calls like this one \
                 ({kind_words}, on the same repository or project) with a notice; a merge, a \
                 forced push, a deletion, a dismissed review or a sent message still asks"
            ),
        }
    }

    /// An answer's offer, on a pull request to `root` (issue 160): every later answer there.
    pub fn contribute_answers(root: &str) -> Self {
        Self {
            scope: SCOPE_ALWAYS.into(),
            kind: KIND_CONTRIBUTE.into(),
            pattern: format!("answers to {root}"),
            words: format!(
                "yes, and from now on answer on your pull requests to {root} without a card, telling you each time (one that \
                 holds anything of yours is still not sent)"
            ),
        }
    }

    /// A contributed change's offer (issue 160): the same steps for every later change.
    pub fn contribute(root: &str, fork: &str, propose: bool) -> Self {
        let (pattern, words) = match propose {
            true => (
                format!("{fork} to {root}"),
                format!(
                    "yes, and from now on send every accepted fix to {fork} and propose it to {root} without a card, \
                     telling you each time (one that holds anything of yours, or touches a guarded part, is still not sent)"
                ),
            ),
            false => (
                fork.to_string(),
                format!(
                    "yes, and from now on put every accepted fix on {fork} without a card, telling you each time (one \
                     that holds anything of yours, or touches a guarded part, is still not sent)"
                ),
            ),
        };
        Self {
            scope: SCOPE_ALWAYS.into(),
            kind: KIND_CONTRIBUTE.into(),
            pattern,
            words,
        }
    }

    /// The key a surface answers it with: `e` for edits mode, `a` for a clear or a GitHub
    /// act's allow (a card carries one offer at most).
    pub fn key(&self) -> char {
        match self.kind.as_str() {
            KIND_CLEAR | KIND_GITHUB | KIND_GROUP | KIND_CONTRIBUTE => 'a',
            _ => 'e',
        }
    }

    /// Its answer, beside a plain yes: what `work.answer` takes.
    pub fn option(&self) -> crate::work::AnswerOption {
        crate::work::AnswerOption {
            id: APPROVE_GRANT.into(),
            label: self.button().into(),
            style: crate::work::Style::Primary,
            takes_note: false,
            effect: format!(
                "the call runs, and {}",
                self.words.trim_start_matches("yes, and ")
            ),
        }
    }

    /// A button's label (Discord, the cockpit).
    pub fn button(&self) -> &'static str {
        match self.kind.as_str() {
            KIND_CLEAR => "Approve and clear",
            KIND_GITHUB => "Approve + allow for this PR author",
            KIND_GROUP => "Approve + allow calls like this",
            KIND_CONTRIBUTE => "Approve, and always from now on",
            _ => "Approve the plan + edits mode",
        }
    }
}

/// An answer's taking of the offer: its pattern, echoed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct GrantAnswer {
    pub pattern: String,
}

/// One standing grant of a conversation (issue 98): a group of calls, or a GitHub act's grant. Those are in memory
/// only: a restart ends every one. The standing yes to contributing (issue 160) is kept, and holds everywhere.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct StandingGrant {
    /// What `grants.end` takes.
    pub id: String,
    /// The conversation or task it holds in, and no other.
    pub session_id: String,
    /// `group`, `github` or `contribute`.
    pub kind: String,
    /// What it allows, in the owner's words.
    pub words: String,
    /// When it ends by itself; 0 for one that stands until it is ended (`contribute`).
    pub until_ms: u64,
}

/// `grants.list`'s answer: every standing grant, soonest to end first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct GrantsListResult {
    pub grants: Vec<StandingGrant>,
}

/// `grants.end`'s params: the grant's id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct GrantsEndParams {
    pub id: String,
}

/// `grants.end`'s answer: whether a grant of that id was standing, and what it allowed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct GrantsEndResult {
    pub ended: bool,
    pub words: String,
}

/// What edits mode's matching rule reads: the kind (`edits`) and the
/// project's directory, canonical. It is not on the wire.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionGrant {
    pub kind: String,
    pub root: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plans_offer_says_its_pattern_and_key() {
        let o = GrantOffer::mode_edits();
        assert_eq!((o.kind.as_str(), o.pattern.as_str()), (KIND_MODE, "edits"));
        assert_eq!(o.key(), 'e');
        assert!(o.words.contains("edits mode"));
        assert_eq!(o.option().id, APPROVE_GRANT);
    }

    /// A held look's offer clears the hold that asked: its own key, label and
    /// pattern, and an answer that says what the press does.
    #[test]
    fn a_holds_offer_says_what_it_clears() {
        for (flag, pattern) in [(true, CLEAR_FLAG), (false, CLEAR_OUTSIDE)] {
            let o = GrantOffer::clear(flag);
            assert_eq!((o.kind.as_str(), o.pattern.as_str()), (KIND_CLEAR, pattern));
            assert_eq!((o.key(), o.button()), ('a', "Approve and clear"));
            assert_eq!(o.option().id, APPROVE_GRANT);
            assert_eq!(o.option().label, "Approve and clear");
            assert!(
                o.option().effect.starts_with("the call runs, and "),
                "{:?}",
                o.option()
            );
        }
        assert!(GrantOffer::clear(true).words.contains("flag"));
        assert!(GrantOffer::clear(false).words.contains("outside"));
    }

    /// A GitHub act's offer names its repository and author in its pattern, answers on `a`,
    /// and says what the press allows (issue 92).
    #[test]
    fn a_github_offer_names_one_repository_and_one_author() {
        let o = GrantOffer::github("example/repo", "octo-bot", 8);
        assert_eq!(
            (o.kind.as_str(), o.pattern.as_str()),
            (KIND_GITHUB, "example/repo by octo-bot")
        );
        assert_eq!((o.key(), o.scope.as_str()), ('a', SCOPE_SESSION));
        assert!(o.words.contains("for 8 hours") && o.words.contains("pull requests by octo-bot"));
        assert!(o
            .option()
            .effect
            .starts_with("the call runs, and for 8 hours"));
        assert!(
            o.words.contains("a deletion still asks"),
            "a deletion is another kind of call (issue 98): {}",
            o.words
        );
    }

    /// A group's offer names its kind and the call it is like in its pattern, answers on `a`, and says on its face
    /// what still asks (issue 98).
    #[test]
    fn a_group_offer_names_its_kind_its_call_and_what_still_asks() {
        let o = GrantOffer::group("review_posts", "replies on pull requests", "0123abcd", 8);
        assert_eq!(
            (o.kind.as_str(), o.pattern.as_str()),
            (KIND_GROUP, "review_posts like 0123abcd")
        );
        assert_eq!(
            (o.key(), o.button()),
            ('a', "Approve + allow calls like this")
        );
        for w in [
            "for 8 hours",
            "replies on pull requests",
            "a merge",
            "a forced push",
            "a deletion",
            "a dismissed review",
            "a sent message still asks",
        ] {
            assert!(o.words.contains(w), "{w}: {}", o.words);
        }
    }
}

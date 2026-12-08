//! The approve-button rule (issue 87, slice 2; decision D-A of the work-hosts design): any change
//! THESEUS authors to the host list (`[work_hosts]`, `[policy.hosts]`), to AWS (`[aws]`,
//! `[policy.aws]`) or to any budget line raises the owner's own press of Approve, as a
//! `proc.sudo` card does. The owner's words, 2026-12-08: "Any change THESEUS authors to the host
//! list, the AWS policy, or any budget raises the owner's APPROVE BUTTON (the proc.sudo pattern),
//! for ANY self-authored change, not an authenticator code."
//!
//! Three places hold it, each enough by itself:
//!
//! 1. **The card** (`config_change::put_using`): a change whose settings
//!    `config::sensitivity::needs_press` names is asked with [`ARG`] set in its question's
//!    arguments, which the daemon writes and no model does, and says so on the card ([`line`]).
//! 2. **The answer** (`rpc/press_card.rs`, in `confirm_action_with`, the one place an answer
//!    becomes a decision): a yes to such a card counts only from the owner in person
//!    (`places::owner_in_person_of`): never an agent's or a job's process, never a channel. A yes
//!    in words was already refused for every settings card (`judge_typed_settings`), so the chat's
//!    answer tool, a self session's only way to answer, can never press it.
//! 3. **The write** ([`at_yes`], in `answer.rs`): the daemon reads the settings that really change
//!    again at the yes, and writes nothing when they need the press and the question was not asked
//!    with it, so a card made by any other road is never written.
//!
//! One press binds one change: the yes writes the candidate whose digest the card was made with,
//! and only while the file is the one it was made on (`answer.rs`).
//!
//! **The owner's own edit of his file is untouched**: the rule is about what Theseus authors. A
//! file the owner edited loads at the next start as it always has, and a later card is judged by
//! the settings IT changes (`diff::between` of the file as it is and the candidate), never by what
//! the file already says.
//!
//! For the host list and AWS the press replaces the authenticator code, as the design says
//! plainly of `[aws]`, except where another of the owner's rules keeps the code for a reason that
//! is not money, hosts or AWS (`sensitivity::press_replaces_code`): a key that names where a
//! secret is read from, an address, a gate's table. Every other budget line takes the press on top
//! of what it asks today, its code included (`[self.budget]`, which is keel, keeps both: question
//! 14 of the design). Where both apply, the card asks for both.
//!
//! This file is on the keel list (`scripts/keel-guard.py`).

use serde_json::Value;
use theseus_kernel::Action;

use super::diff::Setting;

/// The question's argument that marks a card as the owner's press alone.
pub const ARG: &str = "press";

/// The words of a yes that reaches the write on a card the press was never asked of.
pub const NOT_ASKED: &str =
    "this change is to the host list, AWS or a budget line, which takes the owner's own press, \
     and the card was not asked for it, so nothing was written: ask for the change again";

/// Why an answer that is not the owner in person does not press it (`places::owner_in_person_of`).
pub const WHY: &str =
    "a change Theseus proposes to the host list, AWS or a budget line is the owner's own press";

/// What is given, in the refusal's words for an answer from a channel.
pub const GIVEN: &str = "a change to the host list, AWS or a budget line is approved";

/// Whether a change of `settings` takes the owner's own press.
pub fn needs(settings: &[Setting]) -> bool {
    settings
        .iter()
        .any(|s| crate::config::sensitivity::needs_press(&s.path))
}

/// The settings of a change that take the press, dotted.
pub fn paths(settings: &[Setting]) -> Vec<String> {
    settings
        .iter()
        .filter(|s| crate::config::sensitivity::needs_press(&s.path))
        .map(|s| super::edit::dotted(&s.path))
        .collect()
}

/// Whether a question's arguments mark it as the owner's press.
pub fn marked(args: &Value) -> bool {
    args[ARG].as_bool() == Some(true)
}

/// Whether `a` is a settings card that takes the owner's own press.
pub fn is_card(a: &Action) -> bool {
    a.tool == super::ACK && a.proposal.as_ref().is_some_and(|p| marked(&p.args))
}

/// The card's line for a change that takes the press, or `None`.
pub fn line(settings: &[Setting]) -> Option<String> {
    let named = paths(settings);
    (!named.is_empty()).then(|| {
        format!(
            "These take your own press of Approve, in person (a DM with you, your own terminal or \
             the web UI; never words, an agent's process or a channel): {}.\n",
            named.join(", ")
        )
    })
}

/// The write's wall: a change whose settings take the press is written only if its question was
/// asked with the mark.
pub fn at_yes(args: &Value, settings: &[Setting]) -> Result<(), String> {
    match needs(settings) && !marked(args) {
        true => Err(NOT_ASKED.into()),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_change::diff;
    use serde_json::json;

    fn between(before: &str, after: &str) -> Vec<diff::Setting> {
        diff::between(before, after).expect("both parse")
    }

    #[test]
    fn hosts_aws_and_every_budget_line_take_the_press() {
        for after in [
            "[work_hosts.buildbox]\ncpus = 10\n",
            "[work_hosts]\norder = [\"buildbox\"]\n",
            "[policy.hosts]\nrun = \"open\"\n",
            "[policy.aws]\nwrite = \"open\"\n",
            "[aws.accounts.111122223333]\nregion = \"us-west-2\"\n",
            "[kernel]\ndaily_spend_ceiling_usd = 40.0\n",
            "[memory]\nsynth_limit_usd_per_day = 9.0\n",
            "[self.budget]\nday_usd = 9.0\n",
            "[work_hosts.buildbox]\nrunaway_factor = 2.0\n",
        ] {
            assert!(needs(&between("", after)), "{after}");
        }
    }

    #[test]
    fn other_settings_do_not() {
        for after in [
            "[import.notes]\nenabled = false\n",
            "[policy.tools]\n\"proc.run\" = \"open\"\n",
            "[sandbox]\npids = 64\n",
            "[model]\nsystem = \"be brief\"\n",
        ] {
            assert!(!needs(&between("", after)), "{after}");
        }
    }

    #[test]
    fn the_write_refuses_a_press_change_asked_without_the_mark() {
        let s = between("", "[work_hosts.buildbox]\ncpus = 10\n");
        assert_eq!(at_yes(&json!({}), &s), Err(NOT_ASKED.into()));
        assert_eq!(at_yes(&json!({"press": false}), &s), Err(NOT_ASKED.into()));
        assert_eq!(at_yes(&json!({"press": true}), &s), Ok(()));
        let plain = between("", "[import.notes]\nenabled = false\n");
        assert_eq!(at_yes(&json!({}), &plain), Ok(()));
    }

    #[test]
    fn the_card_names_each_setting_that_takes_the_press() {
        let s = between(
            "",
            "[import.notes]\nenabled = false\n\n[work_hosts.buildbox]\ncpus = 10\n",
        );
        let l = line(&s).expect("a line");
        assert!(
            l.contains("work_hosts.buildbox.cpus") && !l.contains("import"),
            "{l}"
        );
        assert!(line(&between("", "[import.notes]\nenabled = false\n")).is_none());
    }
}

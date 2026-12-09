//! The approve-button rule (issue 87, slice 2; decision D-A of the work-hosts design; issue 94
//! adds the GitHub acts): any change THESEUS authors to the host list (`[work_hosts]`,
//! `[policy.hosts]`), to AWS (`[aws]`, `[policy.aws]`), to any budget line or to the repositories
//! the typed GitHub acts work in (`[github.acts]`) raises the owner's own press of Approve, as a
//! `proc.sudo` card does. The owner's words, 2026-12-08: "Any change THESEUS authors to the host
//! list, the AWS policy, or any budget raises the owner's APPROVE BUTTON (the proc.sudo pattern),
//! for ANY self-authored change, not an authenticator code."
//!
//! Three places hold it, each enough by itself:
//!
//! 1. **The card** (`config_change::put_using`): a change whose settings
//!    [`needs_press`] names is asked with [`ARG`] set in its question's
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
//! The press replaces the authenticator code for every setting it covers ("not an authenticator
//! code"), except where another of the owner's rules keeps the code for a reason that is not
//! money, hosts or AWS ([`press_replaces_code`]): a key that names where a secret is read from,
//! who the owner is or the sandbox's kind, an address, a gate's table. Where both apply, the card
//! asks for both. Question 14's keel acknowledgement for a `[self.budget]` raise is the source
//! keel's, untouched here.
//!
//! Who presses a floor hold is held here too: the config file is on the floor, so a call that
//! writes it with a file tool is held there, and that hold is the owner's press in person as well
//! (`rpc/press_card.rs`), or Theseus could author a host, AWS or budget change by that road.
//!
//! This file is on the keel list (`scripts/keel-guard.py`).

use serde_json::Value;
use theseus_kernel::Action;

use super::diff::Setting;
use crate::config::sensitivity::{group, key_reason, KEPT_KEYS};

/// The words that make a key (lower case) a spending ceiling or budget: what `config::sensitivity`
/// names a spend key by, and what [`budget_line`] reads. Here, on the keel list, so that narrowing
/// it (which would take a budget line off the owner's press) is the owner's.
pub const SPEND_WORDS: [&str; 5] = ["usd", "budget", "ceiling", "spend", "runaway"];

/// Whether a key (lower case) is a spending ceiling or budget.
pub fn spend_key(k: &str) -> bool {
    SPEND_WORDS.iter().any(|s| k.contains(s))
}

/// The ceilings of a `[work_hosts.<name>]` table that are budget lines.
pub const HOST_CEILINGS: [&str; 5] = [
    "plan_share",
    "disk_floor_gb",
    "max_job_hours",
    "starts_per_hour",
    "slots",
];

/// The tables whose every setting takes the owner's press: the host list, its postures, AWS and
/// its policy (the guardrails among them), and the repositories the typed GitHub acts work in
/// (`[github.acts]`, issue 94; its `endpoint` is an address and keeps the code, below).
pub const PRESS_TABLES: [&str; 5] = [
    "work_hosts",
    "aws",
    "policy.hosts",
    "policy.aws",
    "github.acts",
];

/// Whether `path` is at or under `shape` (dotted).
fn under(path: &[String], shape: &str) -> bool {
    let parts: Vec<&str> = shape.split('.').collect();
    path.len() >= parts.len() && path.iter().zip(&parts).all(|(a, b)| a == b)
}

/// Whether `path` is a budget line (D-A's named class): every `*_usd` line and every other spend
/// key (a budget, a ceiling, a spend, a runaway line, `runaway_factor` among them), every ceiling
/// of a work host ([`HOST_CEILINGS`]), and all of `[self.budget]`.
pub fn budget_line(path: &[String]) -> bool {
    under(path, "self.budget")
        || path
            .iter()
            .skip(1)
            .any(|k| spend_key(&k.to_ascii_lowercase()))
        || (under(path, "work_hosts")
            && path.len() == 3
            && HOST_CEILINGS.contains(&path[2].as_str()))
}

/// Whether a change Theseus authors to `path` raises the owner's own press of Approve (D-A).
pub fn needs_press(path: &[String]) -> bool {
    PRESS_TABLES.iter().any(|t| under(path, t)) || budget_line(path)
}

/// Whether the press replaces the code for `path` (D-A: "not an authenticator code"): for every
/// setting it covers, except where another of the owner's rules keeps the code for a reason that
/// is not money, hosts or AWS: a key that names where a secret is read from, who the owner is or
/// the sandbox's kind (`KEPT_KEYS`), and an address or a gate's table (a `Group`). `[self.budget]`
/// takes the press instead of the code like every budget line; the keel acknowledgement of
/// question 14 is the source keel's (the type is in a keel file, and the join holds a self
/// branch's spend-key lines), which this does not touch.
pub fn press_replaces_code(path: &[String]) -> bool {
    needs_press(path)
        && !path
            .iter()
            .skip(1)
            .any(|k| key_reason(k).is_some_and(|w| KEPT_KEYS.contains(&w)))
        && group(path).is_none()
}

/// The question's argument that marks a card as the owner's press alone.
pub const ARG: &str = "press";

/// The words of a yes that reaches the write on a card the press was never asked of.
pub const NOT_ASKED: &str =
    "this change is to the host list, AWS, a budget line or the GitHub acts' repositories, which \
     takes the owner's own press, and the card was not asked for it, so nothing was written: ask \
     for the change again";

/// Why an answer that is not the owner in person does not press it (`places::owner_in_person_of`).
pub const WHY: &str =
    "a change Theseus proposes to the host list, AWS, a budget line or the GitHub acts is the \
     owner's own press";

/// What is given, in the refusal's words for an answer from a channel.
pub const GIVEN: &str =
    "a change to the host list, AWS, a budget line or the GitHub acts is approved";

/// Why a floor hold is the owner's press in person: Theseus's settings are on the floor.
pub const FLOOR_WHY: &str =
    "a call the floor holds reaches a protected file, Theseus's own settings among them";

/// What is given, for a floor hold answered from a channel.
pub const FLOOR_GIVEN: &str = "a call the floor holds is approved";

/// Whether a change of `settings` takes the owner's own press.
pub fn needs(settings: &[Setting]) -> bool {
    settings.iter().any(|s| needs_press(&s.path))
}

/// The settings of a change that take the press, dotted.
pub fn paths(settings: &[Setting]) -> Vec<String> {
    settings
        .iter()
        .filter(|s| needs_press(&s.path))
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

/// The repositories a change adds to and removes from `[github.acts] repos`, as the card says them
/// (issue 94): the card shows the lists whole, and this names the difference, read from the same
/// settings the write is judged by. Empty when the change does not touch the list.
pub fn repo_lines(settings: &[Setting]) -> String {
    let names = |v: &Option<Value>| -> Vec<String> {
        v.as_ref()
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut out = String::new();
    for s in settings.iter().filter(|s| s.path == REPOS) {
        let (before, after) = (names(&s.before), names(&s.after));
        let only = |a: &[String], b: &[String]| -> String {
            let d: Vec<&str> = a
                .iter()
                .filter(|r| !b.contains(r))
                .map(String::as_str)
                .collect();
            match d.is_empty() {
                true => "none".into(),
                false => d.join(", "),
            }
        };
        out.push_str(&format!(
            "GitHub acts, repositories added: {}; removed: {}.\n",
            only(&after, &before),
            only(&before, &after)
        ));
    }
    out
}

/// The path of the repositories the typed GitHub acts work in.
const REPOS: [&str; 3] = ["github", "acts", "repos"];

/// The card's line for a change that takes the press, or `None`.
pub fn line(settings: &[Setting]) -> Option<String> {
    let named = paths(settings);
    (!named.is_empty()).then(|| {
        format!(
            "These take your own press of Approve, in person (a DM with you, your own terminal or \
             the web UI; never words, an agent's process or a channel): {}.\n{}",
            named.join(", "),
            repo_lines(settings)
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
            "[github.acts]\nrepos = [\"example/repo\"]\n",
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

    /// Issue 94: the table of the typed GitHub acts is held in the press class, and in the class
    /// that REPLACES the code, but its `endpoint` is an address and keeps the code beside the
    /// press. A table that is not the acts' stays out.
    #[test]
    fn the_github_acts_table_is_in_the_press_class() {
        let p = |s: &str| -> Vec<String> { s.split('.').map(String::from).collect() };
        for path in ["github.acts", "github.acts.repos"] {
            assert!(needs_press(&p(path)), "{path}");
            assert!(
                press_replaces_code(&p(path)),
                "{path}: the press, not the code"
            );
            assert!(crate::config::sensitivity::is_sensitive(&p(path)), "{path}");
            assert_eq!(
                crate::config::sensitivity::proof_reason(&p(path), None, None),
                None,
                "{path}: no code"
            );
        }
        let e = p("github.acts.endpoint");
        assert!(needs_press(&e), "its endpoint takes the press ...");
        assert!(
            !press_replaces_code(&e),
            "... and keeps the code (an address)"
        );
        assert!(crate::config::sensitivity::proof_reason(&e, None, None).is_some());
        for other in ["github.token_env", "web.enabled"] {
            assert!(!needs_press(&p(other)), "{other}");
        }
    }

    #[test]
    fn the_card_names_the_repositories_added_and_removed() {
        let s = between(
            "[github.acts]\nrepos = [\"example/old\", \"example/keep\"]\n",
            "[github.acts]\nrepos = [\"example/keep\", \"example/new\"]\n",
        );
        let l = line(&s).expect("a line");
        assert!(l.contains("github.acts.repos"), "{l}");
        assert!(
            l.contains("added: example/new; removed: example/old."),
            "{l}"
        );
        let first = line(&between("", "[github.acts]\nrepos = [\"example/repo\"]\n")).unwrap();
        assert!(
            first.contains("added: example/repo; removed: none."),
            "{first}"
        );
    }
}

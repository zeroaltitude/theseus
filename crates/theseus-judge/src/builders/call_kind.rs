//! `call_kind.v1` (issue 98): one program call, its command whole, and the groups the owner allowed in the same
//! conversation, numbered from 1, each with its kind and the first call he allowed. Four questions: whether a typed
//! GitHub review act does part of the call (`typed`), what it changes beyond this machine (`kind`), whether any step
//! is beyond recall (`final`), and one Noul per group (`same`).
//!
//! A group's call is named `earlier_call` in the state, never `command`: measured on the review loop's own calls, a
//! state that named both `call` let Jev read the group's call as part of this one (issue 98's held-out replay).
//!
//! The command is the call's own words, joined: an argv's words with a space, a batch's steps each on its own line.
//! The undo state clips each word at 200 characters, which leaves the script of a `bash -c` mostly unread; this one
//! keeps a whole script up to its share of the state's cap, cut in the middle when it is longer, and the state then
//! names it among its cut fields, so a reader that must see the whole call (a group) can refuse it. Every string is
//! scrubbed here, as every state's is.
//!
//! Its dynamic items are the groups the state kept, keyed by the group's id and named by its number: a group the cap
//! left out has no Noul, so Jev is never asked about a group it cannot see.

use super::*;

/// The most groups one call is asked about: a per-item Noul asks at most ten, and a conversation has few.
pub const CALL_KIND_GROUPS: usize = 4;
/// A group's call at most, in characters: past it the state says it was cut, and no group is read from it.
pub const GROUP_CALL_CHARS: usize = 6_000;

/// One group the owner allowed: its id (what the answer comes back about), its kind as the pack named it, and the
/// command of the first call he allowed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallGroup {
    pub key: String,
    pub kind: String,
    pub call: String,
}

/// `call_kind.v1`'s input: the call, and the groups of its conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallKindInput {
    /// The canonical tool name (`proc.run`).
    pub tool: String,
    /// A program call's argv; empty for a batch.
    #[serde(default)]
    pub argv: Vec<String>,
    /// A batch's steps, one argv each.
    #[serde(default)]
    pub steps: Vec<Vec<String>>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub groups: Vec<CallGroup>,
}

/// The call's command as Jev reads it: an argv's words joined by a space, a batch's steps one to a line.
pub fn command_of(argv: &[String], steps: &[Vec<String>]) -> String {
    if !argv.is_empty() {
        return argv.join(" ");
    }
    steps
        .iter()
        .enumerate()
        .map(|(n, s)| format!("step {}: {}", n + 1, s.join(" ")))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn call_kind(i: &CallKindInput, cap: u64, scrub: &dyn Scrub) -> Prepared {
    let c = Clipper::new(scrub);
    let groups = &i.groups[..i.groups.len().min(CALL_KIND_GROUPS)];
    let mut b = StateBuilder::new("call_kind", CALL_KIND_VERSION, cap, scrub);
    b.scalar("tool", c.clip(&i.tool, 60))
        .cut_if("tool", c.cut());
    if let Some(cwd) = &i.cwd {
        b.scalar("cwd", c.clip(cwd, 200)).cut_if("cwd", c.cut());
    }
    // Whole, and scrubbed by the state: a command past its share is cut in the middle and the state says so, and a
    // group is never read from a state that says so (`theseus-core`'s `judge::call_kind::Said`).
    let command = command_of(&i.argv, &i.steps);
    b.text("command", 10, share(cap, 55), Keep::Both, &command);
    if !groups.is_empty() {
        let items: Vec<Value> = groups
            .iter()
            .enumerate()
            .map(|(n, g)| {
                json!({
                    "group": n + 1,
                    "kind": c.clip(&g.kind, 40),
                    "earlier_call": c.clip(g.call.trim(), GROUP_CALL_CHARS),
                })
            })
            .collect();
        b.list_head(
            "groups",
            8,
            share(cap, 40),
            items,
            left_out(&i.groups, groups.len()),
        )
        .cut_if("groups", c.cut());
    }
    let state = b.build();
    let kept: Vec<usize> = state.value()["groups"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v["group"].as_u64())
                .map(|n| n as usize)
                .filter(|n| (1..=groups.len()).contains(n))
                .collect()
        })
        .unwrap_or_default();
    let mut dynamic = Dynamic::default();
    dynamic.sources.insert(
        Source::Groups,
        kept.iter()
            .map(|&n| Item {
                key: groups[n - 1].key.clone(),
                text: n.to_string(),
            })
            .collect(),
    );
    Prepared {
        state: Arc::new(state),
        dynamic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::by_name;
    use crate::state::NoScrub;

    fn input(groups: usize) -> CallKindInput {
        CallKindInput {
            tool: "proc.run".into(),
            argv: vec![
                "bash".into(),
                "-c".into(),
                "cd ~/src/repo && gh pr comment 7 --body '@review-bot review'".into(),
            ],
            steps: vec![],
            cwd: Some("/home/user/src".into()),
            groups: (1..=groups)
                .map(|n| CallGroup {
                    key: format!("grp_{n}"),
                    kind: "review_posts".into(),
                    call: format!("run `gh pr comment {n} --body hi` in /home/user/src/repo"),
                })
                .collect(),
        }
    }

    /// The command is read whole, the groups are numbered from 1, and each kept group is one item keyed by its id.
    #[test]
    fn the_state_carries_the_command_and_one_item_per_group_kept() {
        let p = by_name("call_kind.v1").unwrap();
        let prepared = prepare(&p, &Input::CallKind(input(2)), &NoScrub).unwrap();
        let v = prepared.state.value();
        assert!(v["command"]
            .as_str()
            .unwrap()
            .ends_with("gh pr comment 7 --body '@review-bot review'"));
        assert_eq!(v["groups"][1]["group"], 2);
        let items = &prepared.dynamic.sources[&Source::Groups];
        assert_eq!(
            items
                .iter()
                .map(|i| (i.key.as_str(), i.text.as_str()))
                .collect::<Vec<_>>(),
            vec![("grp_1", "1"), ("grp_2", "2")]
        );
    }

    /// No groups: no `same` Noul is asked, and the state names none.
    #[test]
    fn a_call_with_no_group_asks_no_same_noul() {
        let p = by_name("call_kind.v1").unwrap();
        let prepared = prepare(&p, &Input::CallKind(input(0)), &NoScrub).unwrap();
        assert!(prepared.state.value().get("groups").is_none());
        assert!(prepared.dynamic.sources[&Source::Groups].is_empty());
    }

    /// At most four groups are asked about, the newest kept first in order as given.
    #[test]
    fn at_most_four_groups_are_asked_about() {
        let p = by_name("call_kind.v1").unwrap();
        let prepared = prepare(&p, &Input::CallKind(input(6)), &NoScrub).unwrap();
        assert_eq!(
            prepared.dynamic.sources[&Source::Groups].len(),
            CALL_KIND_GROUPS
        );
    }

    /// A batch reads as its steps, one to a line; the input round-trips through its JSON.
    #[test]
    fn a_batch_reads_as_its_steps_and_the_input_round_trips() {
        let steps = vec![
            vec!["git".to_string(), "push".to_string()],
            vec!["gh".to_string(), "pr".to_string(), "view".to_string()],
        ];
        assert_eq!(
            command_of(&[], &steps),
            "step 1: git push\nstep 2: gh pr view"
        );
        let i = input(1);
        let json = serde_json::to_string(&i).unwrap();
        assert_eq!(
            Input::parse(Builder::CallKind, &json).unwrap(),
            Input::CallKind(i)
        );
    }
}

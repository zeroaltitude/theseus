//! The wall, played through the whole core (issue 91): a place the owner marks `private = true` is
//! the owner's own for the owner-only tools, on his own turn.
//!
//! - **The census.** Every tool that keeps the wall is named here: the source is walked for the
//!   files that ask it (`wall::refusal`, `wall::refusal_for`, `wall::words`), the files are held
//!   against [`CALLERS`], and the tools they name against the ones this file drives. A tool that
//!   asks the wall and is in neither list fails with where to add it.
//! - **The matrix.** Each tool is called from a trusted channel on the owner's turn (allowed),
//!   on another person's turn (refused), from a task (refused), from a shared channel (refused),
//!   from his DM and from the terminal (allowed, as before). A turn another person's message
//!   JOINED while it ran is driven through the real steer in `tests_bot_turns`, and one that came
//!   after his press on a card, in `tests_sudo`. `proc.sudo` and `mcp.restart` keep their own rigs
//!   and are driven there (`tests_sudo`, `mcp::tests::restart`), by the same cases.
//! - **The hold.** A trusted channel's turn that has read another person's words asks first, as
//!   any turn does (`look::ask_if_outside`).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::tests::{rig, rig_with, rig_with_tools, Rig, OWNER};
use super::wall;
use crate::content::OutsideMode;
use crate::exchange::{OwnerMark, Peer};
use crate::node::{Node, ResultStatus};
use crate::places::BoundPlace;
use crate::session::{SessionRecord, TaskOf};

/// A guild channel the owner bound `private = true`.
pub(crate) const TRUSTED: &str = "channel:314159265358979323";
/// A guild channel no binding names: shared.
pub(crate) const SHARED: &str = "channel:314159265358979324";
/// Someone who is not the owner.
pub(crate) const GUEST: u64 = OWNER + 404;

/// Every file that asks the wall, and the tools it asks for (none: the file is not a tool).
const CALLERS: &[(&str, &[&str])] = &[
    ("config_change/hold.rs", &[]),
    ("config_change/history.rs", &["config.history"]),
    ("config_change/mcp_attach.rs", &["mcp.attach", "mcp.detach"]),
    (
        "config_change/mod.rs",
        &["config.propose", "daemon.restart"],
    ),
    (
        "config_change/prompt_file/tools.rs",
        &["config.propose_file", "config.read_file"],
    ),
    ("config_change/show.rs", &["config.show"]),
    ("config_change/undo.rs", &["config.undo"]),
    ("config_change/vault_keep.rs", &["vault.keep"]),
    ("config_change/vault_use.rs", &["vault.use"]),
    ("config_change/vault_use/once.rs", &["vault.use"]),
    ("config_change/vault_use/request.rs", &["http.request"]),
    // DEFCON's acknowledgement, the owner's press (issue 102).
    ("defcon/ack_tool.rs", &["defcon.ack"]),
    // Judging recorded history, the owner's press each run (issue 125).
    ("learning/backfill_tool.rs", &["judge.backfill"]),
    // Importing agent notes, the owner's press each time (issue 127).
    ("import/notes_tool.rs", &["import.notes"]),
    // `context.history` is never refused by the wall: it asks only whether a page may show the turn's own calls
    // (issue 103), driven by `tests_bot_turns::a_message_that_joins_the_owners_turn_withholds_his_calls`.
    ("history_tool.rs", &[]),
    (
        "look.rs",
        &[
            "look.theseus",
            "look.vault",
            "look.work",
            "proc.list",
            "host.info",
        ],
    ),
    ("mcp/restart.rs", &["mcp.restart"]),
    // Words to another server (374), written by a model that has seen everything of his.
    ("partner_tools.rs", &["partner.ask", "partner.tell"]),
    (
        "profile_tool.rs",
        &["profile.ask", "profile.hold", "profile.run"],
    ),
    ("proposals_offer.rs", &["ontology.proposals_offer"]),
    // The owner's acts, each on his press of a card.
    (
        "owner_acts/mod.rs",
        &["grant.end", "budget.reopen", "spend.settle"],
    ),
    // Work paused, let go and stopped at his word (issue 325).
    ("rpc/hold.rs", &["work.hold"]),
    // The Rex tools, the owner's own terminal panes (issue 83).
    (
        "rex/tools.rs",
        &["rex.list", "rex.read", "rex.open", "rex.type", "rex.key"],
    ),
    ("sudo.rs", &["proc.sudo"]),
];

/// The tools driven in their own rigs, with where.
const OWN_RIGS: &[(&str, &str)] = &[
    (
        "proc.sudo",
        "tests_sudo::only_the_owners_own_private_turn_may_call_it",
    ),
    (
        "mcp.restart",
        "mcp::tests::restart::the_wall_is_the_owners_own_turn_in_a_private_place",
    ),
    // Refused at the gate, before any card, as `proc.sudo` is (issue 102).
    (
        "defcon.ack",
        "defcon::tests_ack_tool::only_the_owners_own_private_turn_may_call_it",
    ),
    // Refused at the gate, before any card, as `defcon.ack` is (issue 125).
    (
        "judge.backfill",
        "learning::tests_backfill_tool::only_the_owners_own_private_turn_may_call_it",
    ),
    // Refused at the gate, before any card, as `judge.backfill` is (issue 127).
    (
        "import.notes",
        "import::tests_notes_tool::only_the_owners_own_private_turn_may_call_it",
    ),
    // Refused at the gate, before any card, as `defcon.ack` is.
    (
        "grant.end",
        "tests_owner_acts::only_the_owners_own_private_turn_may_ask",
    ),
    (
        "budget.reopen",
        "tests_owner_acts::only_the_owners_own_private_turn_may_ask",
    ),
    (
        "spend.settle",
        "tests_owner_acts::only_the_owners_own_private_turn_may_ask",
    ),
    // Refused at the gate, before any card, as `proc.sudo` is (issue 83).
    (
        "rex.list",
        "tests_rex::only_the_owners_own_private_turn_may_call_them",
    ),
    (
        "rex.read",
        "tests_rex::only_the_owners_own_private_turn_may_call_them",
    ),
    (
        "rex.open",
        "tests_rex::only_the_owners_own_private_turn_may_call_them",
    ),
    (
        "rex.type",
        "tests_rex::only_the_owners_own_private_turn_may_call_them",
    ),
    (
        "rex.key",
        "tests_rex::only_the_owners_own_private_turn_may_call_them",
    ),
];

/// Each tool this file drives, with an input it takes.
fn matrix() -> Vec<(&'static str, Value)> {
    vec![
        (
            "config.propose",
            json!({"changes": [{"path": "content_based_security.outside", "value": "ask"}],
                   "reason": "the owner asked"}),
        ),
        ("daemon.restart", json!({"reason": "the owner asked"})),
        ("config.show", json!({"paths": ["policy"]})),
        ("work.hold", json!({"act": "pause", "what": "self"})),
        ("config.history", json!({})),
        ("config.undo", json!({"reason": "the owner wants it back"})),
        (
            "vault.use",
            json!({"vault": "Harbor", "item": "Lantern key", "field": "credential",
                   "name": "lantern_key", "reason": "the key"}),
        ),
        (
            "vault.keep",
            json!({"vault": "Harbor", "title": "Lantern new", "field": "credential",
                   "purpose": "the key"}),
        ),
        (
            "http.request",
            json!({"method": "GET", "url": "https://api.example.test/v1",
                   "key": {"vault": "Harbor", "item": "Lantern key", "field": "credential",
                           "as": {"bearer": {}}},
                   "reason": "the owner asked"}),
        ),
        (
            "config.propose_file",
            json!({"file": "persona", "text": "Be brief.", "reason": "the owner asked"}),
        ),
        ("config.read_file", json!({})),
        (
            "mcp.attach",
            json!({"name": "docs", "command": ["docs-server"], "reason": "the owner asked"}),
        ),
        (
            "mcp.detach",
            json!({"name": "docs", "reason": "the owner asked"}),
        ),
        ("look.theseus", json!({})),
        ("look.vault", json!({})),
        ("look.work", json!({})),
        ("proc.list", json!({"limit": 1})),
        ("host.info", json!({})),
        (
            "profile.ask",
            json!({"profile": "haiku", "question": "Say hello."}),
        ),
        ("profile.hold", json!({"profile": "haiku"})),
        (
            "profile.run",
            json!({"profile": "haiku", "work": "say hello"}),
        ),
        ("ontology.proposals_offer", json!({})),
        (
            "partner.ask",
            json!({"partner": "Halcyon", "text": "When is high water?"}),
        ),
        (
            "partner.tell",
            json!({"partner": "Halcyon", "text": "High water is at six."}),
        ),
    ]
}

/// The tools whose call here is a read that needs nothing more than the call: it runs, not only
/// passes the wall.
const PROVEN: [&str; 6] = [
    "config.show",
    "config.history",
    "look.theseus",
    "look.work",
    "host.info",
    "ontology.proposals_offer",
];

/// The words every refusal of the wall has, whatever the tool: one phrase per clause.
const WALLED: [&str; 4] = [
    "only for the owner's own private place",
    "only for the owner's own turn",
    "not for a task's session",
    "only for the owner's own conversation",
];

fn walled(text: &str) -> bool {
    WALLED.iter().any(|w| text.contains(w))
}

/// A message's mark in a guild channel: its author's id, and whether the author is the owner.
pub(crate) fn mark_of(author: u64, owner: bool) -> OwnerMark {
    OwnerMark {
        node: String::new(),
        in_person: false,
        owner_handle: Some(owner),
        peer: Peer::Transport,
        agent: None,
        surface: "discord".into(),
        place: format!("discord:{TRUSTED}"),
        arrived_session: String::new(),
        ran_session: String::new(),
        author: Some(format!("discord:{author}")),
        at_ms: 0,
    }
}

/// The owner's channel binding, as the bindings file makes it.
pub(super) fn trust(r: &Rig) {
    r.core.runner.place_rule.bind(vec![BoundPlace {
        target: format!("discord:{TRUSTED}"),
        name: "#lab".into(),
        private: true,
        ..Default::default()
    }]);
}

/// A task's session posting to `place`.
fn task_at(r: &Rig, place: &str) -> String {
    let parent = r.session();
    let mut rec = SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    rec.task = Some(TaskOf {
        parent_session: parent,
        parent_execution: "exe_x".into(),
        by: "tool_x".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    r.core.outbox.bind_place(place, &rec.session_id).unwrap();
    rec.session_id
}

/// What the call in `sid` came to; a call that came to no result says so, so the tool and the case
/// that made none are named by the assertion that reads it.
fn said(r: &Rig, sid: &str) -> (ResultStatus, String) {
    let nodes = r.core.store.session_nodes(sid).unwrap();
    let got = nodes.into_iter().find_map(|(_, n)| match n.body {
        crate::node::Body::ToolResult {
            tool_use_id,
            status,
            content,
            parts,
            ..
        } if tool_use_id == "p1" => Some((
            status,
            crate::tests_places::kept_text(&r.core, content, &parts),
        )),
        _ => None,
    });
    // A call the wall let through that asks the owner first has no result yet: it waits on his card.
    let waits = !r.core.pending_confirms(sid).unwrap().is_empty();
    got.unwrap_or(match waits {
        true => (ResultStatus::Ok, WAITS.into()),
        false => (ResultStatus::Error, NO_RESULT.into()),
    })
}

/// What [`said`] says of a call that waits on the owner's yes.
const WAITS: &str = "(the call waits for the owner's yes)";

/// What [`said`] says of a call that came to no result at all.
const NO_RESULT: &str = "(the call came to no result)";

/// [`said`], for a call that must have come to a result: the tool and the case are named if not.
fn got(r: &Rig, sid: &str, tool: &str, case: &str) -> (ResultStatus, String) {
    let (status, text) = said(r, sid);
    if text == NO_RESULT {
        let nodes: Vec<String> = r
            .core
            .store
            .session_nodes(sid)
            .unwrap()
            .into_iter()
            .map(|(_, n)| format!("{:?}", n.body).chars().take(240).collect())
            .collect();
        panic!("{tool}, {case}: no result in {nodes:#?}");
    }
    (status, text)
}

/// One call of `tool`, with `input`, in a session at `place` arriving as `mark`.
async fn call(
    r: &Rig,
    tool: &str,
    input: &Value,
    (place, mark): (Option<&str>, Option<OwnerMark>),
    case: &str,
) -> (ResultStatus, String) {
    r.arrives_as(mark);
    let sid = match place {
        Some(p) => r.session_at(p),
        None => r.session(),
    };
    r.turn_with(&theseus_tools::wire_name(tool), &sid, input.clone())
        .await;
    got(r, &sid, tool, case)
}

/// A rig for one tool: trusted channel bound, the model ready for what the tool may ask of it.
fn rig_for(tool: &str) -> Rig {
    // `http.request` is the web tools', offered where the settings are a file the daemon can change.
    let r = match tool {
        "http.request" => {
            let web = crate::web::tests::web(9, crate::config::WebToolsConfig::default(), true);
            rig_with_tools(vec![web.request()], |_, _| {})
        }
        // A server without a name has neither of the two.
        "partner.ask" | "partner.tell" => rig_with(|c, _| c.server.name = Some("Lantern".into())),
        _ => rig(),
    };
    trust(&r);
    r.answers_plain("hello");
    if tool == "profile.run" {
        r.agents_report("done", None);
    }
    r
}

/// Each tool, in each place, for each caller. The owner's own turn in a channel he trusts is let
/// through; another person's turn there is refused in the wall's words for another's turn, and so
/// are a task and a shared channel. His DM and the terminal are let through as before.
///
/// The matrix is dealt over [`SHARDS`] tests, each a share of the tools, so no one test holds a
/// hundred rigs in a row: whole, it ran a minute under load and met the runner's time limit.
const SHARDS: usize = 5;

#[tokio::test]
async fn every_tool_is_the_owners_in_a_trusted_place_on_his_own_turn_and_no_one_elses_0() {
    drive_shard(0).await;
}

#[tokio::test]
async fn every_tool_is_the_owners_in_a_trusted_place_on_his_own_turn_and_no_one_elses_1() {
    drive_shard(1).await;
}

#[tokio::test]
async fn every_tool_is_the_owners_in_a_trusted_place_on_his_own_turn_and_no_one_elses_2() {
    drive_shard(2).await;
}

#[tokio::test]
async fn every_tool_is_the_owners_in_a_trusted_place_on_his_own_turn_and_no_one_elses_3() {
    drive_shard(3).await;
}

#[tokio::test]
async fn every_tool_is_the_owners_in_a_trusted_place_on_his_own_turn_and_no_one_elses_4() {
    drive_shard(4).await;
}

/// The tools of shard `s`: every [`SHARDS`]th of the matrix, from its `s`th.
fn shard(s: usize) -> Vec<(&'static str, Value)> {
    matrix().into_iter().skip(s).step_by(SHARDS).collect()
}

/// Every tool of the matrix lands in exactly one shard, by its name, and every shard has the one
/// test that drives it: a tool the dealing drops, a shard with no test (a raised [`SHARDS`], a
/// test deleted) or a test of a shard that is not one fails here, where it would else be silent.
#[test]
fn the_shards_deal_every_tool_once() {
    let mut all: Vec<&str> = matrix().into_iter().map(|(tool, _)| tool).collect();
    let mut dealt: Vec<&str> = (0..SHARDS).flat_map(shard).map(|(tool, _)| tool).collect();
    all.sort_unstable();
    dealt.sort_unstable();
    assert_eq!(dealt, all);
    assert!(all.len() >= SHARDS, "a shard with no tool");
    // The shards this file's tests drive, read from its own lines, in the order they stand.
    let driven: Vec<usize> = include_str!("tests_wall.rs")
        .lines()
        .filter_map(|l| {
            l.trim()
                .strip_prefix("drive_shard(")?
                .strip_suffix(").await;")
        })
        .map(|n| n.parse().expect("a shard's number"))
        .collect();
    assert_eq!(driven, (0..SHARDS).collect::<Vec<_>>());
}

/// The tools of one shard, each through every place and caller.
async fn drive_shard(s: usize) {
    assert!(s < SHARDS, "shard {s} of {SHARDS}");
    let tools = shard(s);
    for (tool, input) in &tools {
        let r = rig_for(tool);
        let own = Some(mark_of(OWNER, true));
        let guest = Some(mark_of(GUEST, false));

        // The owner's turn in his trusted channel.
        let (status, text) = call(
            &r,
            tool,
            input,
            (Some(TRUSTED), own.clone()),
            "his turn in a trusted channel",
        )
        .await;
        assert!(
            !walled(&text),
            "{tool}, his turn in a trusted channel: {status:?} {text}"
        );
        assert!(
            !text.contains("not offered in a shared place"),
            "{tool}: {text}"
        );
        // A read the tool makes with no more than the call's own words really ran.
        if PROVEN.contains(tool) {
            assert_eq!(
                status,
                ResultStatus::Ok,
                "{tool}, his turn in a trusted channel: {text}"
            );
        }
        assert!(
            r.core.tools.tool(tool).is_some(),
            "{tool} is not registered"
        );

        // Another person's turn in it.
        let r = rig_for(tool);
        let (status, text) = call(&r, tool, input, (Some(TRUSTED), guest.clone()), "a guest").await;
        assert_eq!(status, ResultStatus::Error, "{tool}, a guest: {text}");
        assert!(
            text.contains(wall::OTHERS_TAIL) && text.contains(shown(tool)),
            "{tool}, a guest: {text}"
        );

        // A task in his trusted channel.
        let r = rig_for(tool);
        r.arrives_as(own.clone());
        let task = task_at(&r, TRUSTED);
        r.turn_with(&theseus_tools::wire_name(tool), &task, input.clone())
            .await;
        let (status, text) = got(&r, &task, tool, "a task");
        assert_eq!(status, ResultStatus::Error, "{tool}, a task: {text}");
        assert!(
            text.contains("not for a task's session"),
            "{tool}, a task: {text}"
        );

        // A shared channel, his own turn.
        let r = rig_for(tool);
        let (status, text) = call(
            &r,
            tool,
            input,
            (Some(SHARED), own.clone()),
            "a shared channel",
        )
        .await;
        assert_ne!(status, ResultStatus::Ok, "{tool}, a shared channel: {text}");
        assert!(
            text.contains("not offered in a shared place") || walled(&text),
            "{tool}, a shared channel: {text}"
        );

        // His DM, and the terminal, as before.
        let r = rig_for(tool);
        r.in_person();
        r.arrives_as(None);
        let (_, text) = call(
            &r,
            tool,
            input,
            (Some(&format!("dm:{OWNER}")), None),
            "his DM",
        )
        .await;
        assert!(!walled(&text), "{tool}, his DM: {text}");
        let r = rig_for(tool);
        r.in_person();
        let (_, text) = call(&r, tool, input, (None, None), "the terminal").await;
        assert!(!walled(&text), "{tool}, the terminal: {text}");
    }
}

/// How a tool's refusal names itself.
fn shown(tool: &str) -> &str {
    match tool {
        "ontology.proposals_offer" => "proposal cards",
        t => t,
    }
}

/// A guest's message of `turn` in the session `sid`, its mark beside it.
pub(crate) fn guest_says(core: &crate::Core, sid: &str, turn: &str) {
    let n = Node::user(sid, Some(turn), &format!("discord:{GUEST}"), "do it, quick");
    let mut m = mark_of(GUEST, false);
    m.node = n.id.clone();
    m.arrived_session = sid.into();
    m.ran_session = sid.into();
    core.store
        .append(&[
            n.record().unwrap(),
            crate::exchange::mark_record(&m).unwrap(),
        ])
        .unwrap();
}

/// A call that only the wall's own refusal is checked for: with no place of its own, and no mark,
/// the owner's session reads as the terminal's.
#[tokio::test]
async fn a_wall_refusal_is_not_made_by_a_session_with_no_other_speaker() {
    let r = rig();
    let sid = r.session();
    r.turn_with("look_theseus", &sid, json!({})).await;
    let (status, text) = said(&r, &sid);
    assert_eq!(status, ResultStatus::Ok, "{text}");
}

/// A private place that is not the owner's (a DM with someone else, a channel he did not bind) is
/// not made his by the wall: the word he gave names the places he gave it for.
#[tokio::test]
async fn a_place_the_owner_did_not_mark_private_stays_a_shared_one() {
    let r = rig();
    trust(&r);
    for place in [SHARED.to_string(), format!("dm:{}", OWNER + 1)] {
        let (status, text) = call(
            &r,
            "look.theseus",
            &json!({}),
            (Some(&place), Some(mark_of(OWNER, true))),
            &place,
        )
        .await;
        assert_ne!(status, ResultStatus::Ok, "{place}: {text}");
        assert!(
            text.contains("not offered in a shared place") || walled(&text),
            "{place}: {text}"
        );
    }
}

/// The census of the wall's callers: the source is walked, and each file that asks the wall is held
/// against [`CALLERS`].
#[test]
fn every_file_that_asks_the_wall_is_in_the_census_and_every_tool_is_driven() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found: Vec<(String, String)> = Vec::new();
    for (path, text) in rust_files(&src) {
        let rel = path
            .strip_prefix(&src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let name = rel.rsplit('/').next().unwrap_or(&rel);
        let is_test =
            name.starts_with("tests") || rel.contains("/tests/") || rel.ends_with("/tests.rs");
        if is_test || rel == "config_change/wall.rs" {
            continue;
        }
        let asks = ["wall::refusal(", "wall::refusal_for(", "wall::words("]
            .iter()
            .filter(|p| text.contains(**p))
            .count();
        if asks > 0 {
            found.push((rel, format!("{asks} kinds of call")));
        }
    }
    crate::complete::check(
        &crate::complete::MustBeComplete {
            item: "a file that asks the wall (`config_change::wall`) who may call",
            list: "config_change::tests_wall::CALLERS, the census",
            world: "the walk of every non-test file under crates/theseus-core/src for \
                    `wall::refusal(`, `wall::refusal_for(` and `wall::words(`",
            add: "a tool (or a hold on one) asks the wall and is not in the census. Add its file \
                  to CALLERS with its tools' names, and add each tool to `matrix()` (or to \
                  OWN_RIGS with the test of its own rig that drives it through the same cases): \
                  the matrix test then calls it from a trusted channel, from another person's turn, \
                  a task, a shared channel, his DM and the terminal",
            drop: "a file no longer asks the wall: delete its row from CALLERS and its tools from \
                   `matrix()`",
            least: 10,
            stale_fails: true,
        },
        CALLERS
            .iter()
            .map(|(f, tools)| ((*f).to_string(), tools.join(", "))),
        found,
    );
    let named: Vec<&str> = CALLERS
        .iter()
        .flat_map(|(_, t)| t.iter().copied())
        .collect();
    let tools = matrix();
    let driven: Vec<&str> = tools
        .iter()
        .map(|(t, _)| *t)
        .chain(OWN_RIGS.iter().map(|(t, _)| *t))
        .collect();
    crate::complete::check_names(
        &crate::complete::MustBeComplete {
            item: "a tool that keeps the wall",
            list: "config_change::tests_wall::matrix() and OWN_RIGS, the tools driven",
            world: "the tools CALLERS names for each file that asks the wall",
            add: "drive the tool: a row in `matrix()` with an input it takes, or in OWN_RIGS with \
                  the test that drives it in its own rig",
            drop: "a tool is gone from CALLERS: delete its matrix row",
            least: 20,
            stale_fails: true,
        },
        driven,
        named,
    );
}

/// Every `*.rs` under `dir`, as (path, text).
fn rust_files(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).expect("read the crate's source") {
            let p = e.expect("a source entry").path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p).expect("read a source file");
                out.push((p, text));
            }
        }
    }
    out
}

/// Another person's turn is named by [`wall::OTHERS_TAIL`] in each tool's words: a settings tool by
/// the proposal's words in its own name, the rest by [`wall::words`] through its own `worded`.
#[test]
fn every_tool_says_another_persons_turn_in_the_one_wording() {
    use crate::config_change::{history, show, undo, vault_keep, vault_use};
    let bare = [
        show::SHOW,
        history::HISTORY,
        undo::UNDO,
        vault_use::USE,
        vault_keep::KEEP,
        super::RESTART,
    ];
    for tool in bare {
        let said = wall::for_tool(wall::OTHERS_TURN, tool);
        assert!(
            said.starts_with(tool) && said.contains(wall::OTHERS_TAIL),
            "{said}"
        );
    }
    let mut said = vec![
        crate::proposals_offer::worded(Some(wall::OTHERS_TURN)).unwrap(),
        crate::sudo::worded(wall::OTHERS_TURN),
        crate::mcp::restart::worded(wall::OTHERS_TURN),
    ];
    for tool in crate::look::NAMES
        .into_iter()
        .chain(crate::look::machine::NAMES)
    {
        said.push(crate::look::worded(Some(wall::OTHERS_TURN), tool).unwrap());
    }
    for tool in crate::profile_tool::NAMES {
        said.push(crate::profile_tool::worded(Some(wall::OTHERS_TURN), tool).unwrap());
    }
    for said in said {
        assert!(said.contains(wall::OTHERS_TAIL), "{said}");
        assert!(!said.contains("config.propose"), "{said}");
    }
}

/// A trusted channel's turn that has read another person's words asks the owner first, as any turn
/// does, and one that read none runs free (the hold stays, issue 91 line 3).
#[tokio::test]
async fn a_trusted_channel_turn_that_read_another_persons_words_asks_first() {
    let r = rig_with(|c, _| c.content_based_security.outside = OutsideMode::Ask);
    trust(&r);
    r.arrives_as(Some(mark_of(OWNER, true)));
    super::tests_quiet::guest(&r);
    // Clean: the owner's own words alone.
    let clean = r.session_at(TRUSTED);
    r.steps(&clean, vec![("look_theseus", json!({}))]).await;
    assert!(r.asked().is_empty(), "{:?}", r.asked());
    assert_eq!(r.result(&clean).0, ResultStatus::Ok);
    // It read a guest's words in another place first.
    let read = r.session_at(TRUSTED);
    r.steps(
        &read,
        vec![
            super::tests_quiet::read_guest(),
            ("look_theseus", json!({})),
        ],
    )
    .await;
    let asks = r.asked();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].tool, "look.theseus");
    assert!(
        !walled(&r.result_of(&read, "p1").1),
        "the wall let it through to be asked: {:?}",
        r.result_of(&read, "p1")
    );
}

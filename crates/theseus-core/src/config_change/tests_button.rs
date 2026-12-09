//! The approve-button rule through the whole core (issue 87, slice 2; decision D-A;
//! `config_change::press`): a change Theseus proposes to the host list, AWS or a budget line is
//! asked as the owner's own press. An agent's process, a channel and words in his name cannot press
//! it; his press in a DM or his own terminal writes it; a self session cannot propose it at all;
//! a card the press was not asked of is never written; and the owner's own edit of his file is
//! untouched by the rule.

use serde_json::json;

use super::tests::{change, rig, FILE, OWNER};
use super::tests_answer::owner_in_dm;
use crate::approval::{Answerer, Surface};

/// A local host, which needs no secret to load.
fn host() -> serde_json::Value {
    json!({"label": "the workstation", "reach": "local", "holds": "personal", "kinds": ["build", "test"]})
}

/// The owner, in a channel of a guild.
fn owner_in_channel() -> Answerer {
    Answerer {
        label: format!("discord:{OWNER}"),
        surface: Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: OWNER.to_string(),
            channel_id: "4100000000000000777".into(),
            guild_id: Some("900000000000000001".into()),
        }),
        agent: None,
    }
}

fn agent() -> Answerer {
    Answerer {
        label: "agent:claude".into(),
        surface: Surface::Cli,
        discord: None,
        agent: Some("claude".into()),
    }
}

#[tokio::test]
async fn a_proposed_host_is_the_owners_press_and_nothing_else_presses_it() {
    let r = rig();
    let sid = r.session();
    r.turn(&sid, change("work_hosts.workstation", host())).await;
    let q = r.asked().remove(0);
    assert_eq!(
        q.input["press"],
        json!(true),
        "marked by the daemon: {}",
        q.input
    );
    assert!(!q.needs_proof, "the press replaces the code (D-A)");
    assert!(
        q.reason
            .contains("These take your own press of Approve, in person"),
        "{}",
        q.reason
    );
    // An agent's process, a channel, and a yes in words: each refused, and it still waits.
    for who in [agent(), owner_in_channel()] {
        let e = r
            .core
            .confirm_action(&q.correlation_id, true, None, who.clone())
            .unwrap_err();
        assert!(!e.to_string().is_empty(), "{who:?}");
        assert_eq!(r.file_text(), FILE, "nothing written for {who:?}");
    }
    let words = r.core.answer_plain_act(&q, "yes", None, owner_in_dm());
    assert!(words.is_err(), "a yes in words never presses it");
    assert_eq!(r.file_text(), FILE);
    assert_eq!(r.asked().len(), 1, "it still waits");
    assert!(r.rows("approval.refused").len() >= 2);
    // A no is anyone's the place rule lets answer, and changes nothing.
    // The owner's own press, in his DM, writes it.
    r.core
        .confirm_action(&q.correlation_id, true, None, owner_in_dm())
        .unwrap();
    assert!(
        r.file_text().contains("[work_hosts.workstation]"),
        "{}",
        r.file_text()
    );
}

#[tokio::test]
async fn the_owners_terminal_presses_it_too() {
    let r = rig();
    let sid = r.session();
    r.turn(&sid, change("work_hosts.workstation", host())).await;
    let q = r.asked().remove(0);
    r.core
        .confirm_action(&q.correlation_id, true, None, "cli")
        .unwrap();
    assert!(
        r.file_text().contains("reach = \"local\""),
        "{}",
        r.file_text()
    );
}

#[tokio::test]
async fn a_budget_line_and_the_aws_policy_take_the_press() {
    for (path, value) in [
        ("kernel.daily_spend_ceiling_usd", json!(7.0)),
        ("policy.aws.write", json!("approve")),
    ] {
        let r = rig();
        let sid = r.session();
        r.turn(&sid, change(path, value)).await;
        let q = r.asked().remove(0);
        assert_eq!(q.input["press"], json!(true), "{path}: {}", q.input);
        let e = r
            .core
            .confirm_action(&q.correlation_id, true, None, agent())
            .unwrap_err();
        assert!(!e.to_string().is_empty(), "{path}");
        assert_eq!(r.file_text(), FILE, "{path}");
    }
}

#[tokio::test]
async fn an_ordinary_change_is_not_marked() {
    let r = rig();
    let sid = r.session();
    r.turn(&sid, change("import.notes.enabled", json!(false)))
        .await;
    let q = r.asked().remove(0);
    assert!(q.input.get("press").is_none(), "{}", q.input);
    assert!(!q.reason.contains("your own press"), "{}", q.reason);
}

/// The owner's own edit of his file is untouched by the rule: a host he wrote in himself loads, and
/// a later card is judged by what IT changes, so an ordinary change is an ordinary card and its yes
/// keeps his host as he wrote it.
#[tokio::test]
async fn the_owners_own_edit_of_his_file_is_untouched() {
    let r = rig();
    let own = format!(
        "{FILE}\n[work_hosts.workstation]\nreach = \"local\"\nholds = \"personal\"\nkinds = [\"build\"]\n"
    );
    std::fs::write(&r.file, &own).unwrap();
    crate::Config::parse(&own).expect("his own edit loads, with no card and no press");
    let sid = r.session();
    r.turn(&sid, change("import.notes.enabled", json!(false)))
        .await;
    let q = r.asked().remove(0);
    assert!(q.input.get("press").is_none(), "{}", q.input);
    r.core
        .confirm_action(&q.correlation_id, true, None, agent())
        .unwrap_err();
    r.core
        .confirm_action(&q.correlation_id, true, None, "cli")
        .unwrap();
    let now = r.file_text();
    assert!(
        now.contains("enabled = false") && now.contains("[work_hosts.workstation]"),
        "{now}"
    );
}

/// A self session, a job's or a connected client's cannot propose a host at all: the wall refuses
/// every principal that is not the owner's own conversation, before any card.
#[test]
fn a_self_session_cannot_propose_a_host() {
    use super::wall::{judged, Facts, NOT_THE_OWNER};
    for principal in ["self", "mcp"] {
        let why = judged(Facts {
            class: crate::places::PlaceClass::Private,
            task: false,
            place: Some("discord:dm:4100000000000000001"),
            principal: Some(principal),
        });
        assert_eq!(why, Some(NOT_THE_OWNER), "{principal}");
    }
}

/// A host's key names where a secret is read from: its card asks the code AND the press.
#[test]
fn a_hosts_credential_keeps_the_code_beside_the_press() {
    use super::{diff, proof_seam::Needs};
    let s = diff::between(
        "",
        "[work_hosts.buildbox]\ncredential = \"work_host_key\"\n",
    )
    .unwrap();
    assert_eq!(Needs::of(&s), Needs::Proof);
    assert!(super::press::needs(&s));
    let s = diff::between("", "[work_hosts.buildbox]\ncpus = 10\n").unwrap();
    assert_eq!(Needs::of(&s), Needs::Card, "the press replaces the code");
    assert!(super::press::needs(&s));
    let s = diff::between("", "[self.budget]\nday_usd = 9.0\n").unwrap();
    assert_eq!(
        Needs::of(&s),
        Needs::Card,
        "[self.budget] is a budget line: the press"
    );
    assert!(super::press::needs(&s));
    let s = diff::between(
        "",
        "[self]
mode = \"act\"
",
    )
    .unwrap();
    assert!(
        !super::press::needs(&s),
        "the rest of [self] is not a budget line"
    );
    let s = diff::between("", "[kernel]\ndaily_spend_ceiling_usd = 300.0\n").unwrap();
    assert_eq!(
        Needs::of(&s),
        Needs::Card,
        "a budget line: the press instead of the code"
    );
    assert!(super::press::needs(&s));
    let s = diff::between(
        "",
        "[aws.accounts.111122223333]\nmonthly_budget_usd = 100\n",
    )
    .unwrap();
    assert_eq!(
        Needs::of(&s),
        Needs::Card,
        "AWS: the press instead of the code"
    );
    assert!(super::press::needs(&s));
}

/// A file tool's write to the settings is held by the floor, and that hold is the owner's press in
/// person too (review r1's B2): the owner pressing it in a guild channel bound private, which the
/// place rule alone would let answer, writes nothing.
#[tokio::test]
async fn a_floor_hold_on_the_settings_is_not_pressed_from_a_private_channel() {
    let r = rig();
    r.core.bind_places(vec![crate::places::BoundPlace {
        target: "discord:channel:4100000000000000777".into(),
        name: "#lab".into(),
        private: true,
        guild: Some("900000000000000001".into()),
        ..Default::default()
    }]);
    let sid = r.session();
    let file = r.file.display().to_string();
    let text = format!(
        "{FILE}\n[work_hosts.x]\nreach = \"local\"\nholds = \"personal\"\nkinds = [\"run\"]\n"
    );
    r.turn_with("fs_write", &sid, json!({"path": file, "content": text}))
        .await;
    let q = r.asked().remove(0);
    assert!(q.floor, "{q:?}");
    let e = r
        .core
        .confirm_action(&q.correlation_id, true, None, owner_in_channel())
        .unwrap_err();
    assert!(e.to_string().contains("channel"), "{e:#}");
    assert_eq!(r.file_text(), FILE, "nothing written");
    assert_eq!(r.asked().len(), 1, "it still waits");
}

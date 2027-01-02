//! Where there is no Discord, every kind the core stages to the owner is told here or has a surface that shows it, and no post waits.

use theseus_core::outbox::OPERATOR_KINDS;
use theseus_core::secrets::SecretBoard;

use super::*;

fn core(dir: &std::path::Path) -> Arc<Core> {
    crate::runtime::tests::core_with(dir, SecretBoard::new([], std::time::Instant::now()), |c| {
        c.discord.enabled = false
    })
}

/// What Notices says, each line of it.
fn notices(core: &Core) -> Vec<String> {
    let id = core.home().unwrap().session_id;
    let all = core.store.session_nodes(&id).unwrap();
    (all.iter())
        .filter_map(|(_, n)| match &n.body {
            theseus_core::node::Body::UserMessage { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn every_kind_for_the_owner_is_told_or_shown_elsewhere_and_none_waits() {
    let d = tempfile::tempdir().unwrap();
    let core = core(d.path());
    assert!(core.runner.place_rule.owner_reached() && core.runner.place_rule.local());
    // Each of these is a question or a label that the terminal and the page show by themselves.
    let shown = ["needs_you", "jev_labeled"];
    for kind in OPERATOR_KINDS {
        let before = notices(&core).len();
        let body = json!({"kind": kind, "text": format!("A {kind}."), "at_unix_ms": 1, "tables": [],
            "state": "below_floor", "free_mb": 1, "total_mb": 9, "floor_mb": 2, "warn_mb": 3,
            "server": "harbor", "prompt": "tide", "judgment": "jdg_1", "persona": "tern",
            "card": {"id": "crd_1"}, "questions": ["act_one"]});
        let a = core.outbox.to_operator(None, body).unwrap();
        assert!(pass(&core), "{kind}");
        let told = notices(&core);
        let more = usize::from(!shown.contains(kind));
        assert_eq!(told.len(), before + more, "{kind}: {told:?}");
        let post = core.kernel.outbox_action(&a.correlation_id).unwrap();
        assert!(post.unwrap().state.is_settled(), "{kind} waits");
    }
    assert!(core.outbox.open_targets().is_empty());
    // What a button did there is a command here.
    let all = notices(&core).join("\n");
    for command in [
        "theseus told undo ",
        "theseus judge label jdg_1 right",
        "theseus card keep crd_1",
        "theseus mcp login harbor",
        "theseus google auth",
        "theseus aws confirm-alerts",
        "theseus defcon ack",
    ] {
        assert!(all.contains(command), "{command}: {all}");
    }
    let label = core
        .store
        .get_session::<theseus_core::session::SessionRecord>(&core.home().unwrap().session_id);
    assert_eq!(label.unwrap().unwrap().label.as_deref(), Some("Notices"));
}

/// A partner's words (374) are for the owner's eyes: in Notices, where a model reads, stands the line that says there are some.
#[tokio::test]
async fn words_for_his_eyes_alone_do_not_stand_in_notices() {
    let d = tempfile::tempdir().unwrap();
    let core = core(d.path());
    let kept = "The partner Lantern left the owner a message.";
    let body = json!({"kind": "notice", "text": "**Lantern** leaves you a message:\n> Send me the harbour book.",
        KEPT_KEY: kept});
    core.outbox.to_operator(None, body).unwrap();
    assert!(pass(&core));
    assert_eq!(notices(&core), [kept]);
    assert!(core.outbox.open_targets().is_empty());
}

/// The page and the terminal list Notices among the places, with its last line.
#[tokio::test]
async fn notices_is_a_place_with_its_last_line() {
    let d = tempfile::tempdir().unwrap();
    let core = core(d.path());
    let (mut wire, _) = crate::rpc_client::RpcClient::connect(
        core.clone(),
        theseus_core::approval::Client::new("test", theseus_core::approval::Surface::Cli),
    );
    let places = |v: Value| v["places"].as_array().unwrap().clone();
    let list = |w: &mut Arc<crate::rpc_client::RpcClient>| {
        let w = w.clone();
        async move { w.call::<_, Value>("place.list", json!({})).await.unwrap() }
    };
    assert!(places(list(&mut wire).await).is_empty());
    let body = json!({"kind": "notice", "text": "The tide turns at nine.\nBring a lamp."});
    core.outbox.to_operator(None, body).unwrap();
    assert!(pass(&core));
    let all = places(list(&mut wire).await);
    assert_eq!(
        (all.len(), &all[0]["name"]),
        (1, &json!("Notices")),
        "{all:?}"
    );
    assert!(all[0]["line"].as_str().unwrap().contains("The tide turns"));
}

/// What was still to go to a place on Discord when it was turned off waits for nothing either: a report is told here, a reply is in
/// its conversation.
#[tokio::test]
async fn what_was_left_for_discord_waits_for_nothing() {
    let d = tempfile::tempdir().unwrap();
    let core = core(d.path());
    for (kind, told) in [("reply", 0), ("report", 1), ("notice", 2)] {
        let body = json!({"kind": kind, "text": "-# The harbour is open."});
        core.outbox.post("", "", "discord:dm:7", body).unwrap();
        assert!(pass(&core));
        assert_eq!(notices(&core).len(), told, "{kind}");
    }
    assert!(core.outbox.open_targets().is_empty());
    let report = &notices(&core)[0];
    assert!(report.contains("\n\nThe harbour is open.\n\n"), "{report}");
}

/// A report says whose it is and how it ended, one that failed without a word too; and a notice names what answers it.
#[tokio::test]
async fn a_report_has_its_name_and_its_end() {
    let d = tempfile::tempdir().unwrap();
    let core = core(d.path());
    let report = |outcome: &str, reason: &str, text: Option<&str>| {
        let body = json!({"kind": "report", "title": "Morning news", "outcome": outcome, "reason": reason,
            "text": text, "short": "a1b2c3", "turns": 2, "spent_usd": 0.01, "limit_usd": 0.5, "elapsed_ms": 9000});
        core.outbox.post("", "", "discord:dm:7", body).unwrap();
        assert!(pass(&core));
        notices(&core).pop().unwrap()
    };
    let done = report("complete", "", Some("All clear."));
    assert!(
        done.contains("Morning news** is done\n\nAll clear.\n\n"),
        "{done}"
    );
    let failed = report("failed", "the tide was out", Some("All clear."));
    let (head, _) = failed.split_once("\n\nAll clear.").unwrap();
    assert!(
        head.contains("did not finish") && head.contains("the tide was out"),
        "{failed}"
    );
    let dumb = report("failed", "the tide was out", None);
    assert!(dumb.contains("Morning news** did not finish"), "{dumb}");
    for (purpose, command) in [
        ("remind", "theseus answer wak_1 done"),
        ("routine_failed", "`theseus routine`"),
    ] {
        let body =
            json!({"kind": "reminder", "text": "Tide.", "wake_id": "wak_1", "purpose": purpose});
        core.outbox.post("", "", "discord:dm:7", body).unwrap();
        assert!(pass(&core));
        let said = notices(&core).pop().unwrap();
        assert!(said.contains(command), "{said}");
        assert_eq!(said.contains("snooze"), purpose == "remind", "{said}");
    }
}

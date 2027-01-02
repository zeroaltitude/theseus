//! The reset to normal (`reset.rs`) through the whole core: his press on the card closes exactly what it covered, hard
//! and soft, and DEFCON ends at 4 and stays there; a signal raised after the card stays open; Decline, an agent's
//! process, a channel, a yes in words, a shared place, a guest and a task change nothing; the closures survive a restart
//! and a lost cache; and `theseus defcon ack --reset` is the same reset under the same rule of who may press.

use std::sync::Arc;

use serde_json::{json, Value};
use theseus_protocol::{ConfirmPreview, ConfirmRequest, LedgerKind, SessionKind, TurnSubmitResult};

use super::tests_ack_tool::{
    call, now, owners_turn, refused_here, rig, rows, said, session, turn_as, two_hard, write, OWNER,
};
use crate::approval::{Answerer, Surface};
use crate::judge::defcon::DefconVerdict;
use crate::ledger::LedgerRow;
use crate::session::SessionRecord;
use crate::Core;

fn level(core: &Core) -> u8 {
    core.runner.defcon.snapshot().mark.level
}

fn verdict(level: u8) -> Option<DefconVerdict> {
    Some(DefconVerdict {
        level,
        concern: Some("exposure".into()),
        judgment: "jdg_test".into(),
    })
}

fn script(core: &Core, v: Option<DefconVerdict>) {
    core.runner.defcon.scripted.lock().unwrap().push_back(v);
}

/// A soft signal: an injection label on `ses`.
fn soft(core: &Core, ses: &str) {
    core.store
        .append_ledger(&LedgerRow::named(
            "content.labelled",
            Some(ses),
            None,
            json!({"flag": "injection"}),
        ))
        .unwrap();
}

/// A soft Guarded: three injection labels and an AWS brake, read by Jev as 2.
fn soft_guarded(core: &Core) {
    core.defcon_step(now());
    for ses in ["ses_a", "ses_b", "ses_c"] {
        soft(core, ses);
    }
    write(core, LedgerKind::AwsRunaway, json!({"line": "hour"}));
    core.defcon_step(now());
    core.defcon_apply(verdict(2), false, now());
    assert_eq!(level(core), 2);
    assert_eq!(core.runner.defcon.lock().counts(), (0, 4));
}

fn open_ids(core: &Core) -> Vec<String> {
    core.runner.defcon.lock().open_ids()
}

/// The reset called in the owner's DM: the card, and the turn waiting on it.
async fn card(core: &Arc<Core>) -> (String, TurnSubmitResult, ConfirmRequest) {
    let sid = session(core, &format!("dm:{OWNER}"));
    let res = owners_turn(core, &sid, "reset defcon back to nominal").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let q = core.pending_confirms(&sid).unwrap().remove(0);
    (sid, res, q)
}

async fn press(core: &Arc<Core>, res: TurnSubmitResult, q: &ConfirmRequest, yes: bool) {
    press_as(core, res, q, yes, crate::test_support::owner_cli()).await;
}

async fn press_as(
    core: &Arc<Core>,
    res: TurnSubmitResult,
    q: &ConfirmRequest,
    yes: bool,
    who: Answerer,
) {
    core.confirm_action(&q.correlation_id, yes, None, who)
        .unwrap();
    core.continue_execution(&res.execution_id.unwrap())
        .await
        .unwrap();
}

fn reset_call() -> Vec<crate::provider::Scripted> {
    call(json!({"reset": true}))
}

/// The card's words, whole: one hard signal, and fifty-eight soft ones in three lines.
#[test]
fn the_card_reads_whole() {
    use super::ack_tool::when;
    use super::reset::{card_text, Plan, SoftKind};
    let at = 1_798_300_000_000;
    let min = 60_000;
    let kind = |kind: &str, count, oldest: u64, newest: u64| SoftKind {
        kind: kind.into(),
        count,
        oldest_ms: at - oldest * min,
        newest_ms: at - newest * min,
    };
    let plan = Plan {
        level: 2,
        hard: vec![theseus_protocol::defcon::DefconSignalView {
            id: "signing_refused@1208469".into(),
            kind: "signing_refused".into(),
            hard: true,
            at_ms: at - 90 * min,
            row: "signing.refused".into(),
            ..Default::default()
        }],
        soft: vec![
            kind("act_label", 41, 4_000, 6),
            kind("act_labels_paired", 16, 2_000, 130),
            kind("injection", 1, 45, 45),
        ],
        through: 9,
    };
    let text = card_text(&plan, at);
    println!("{text}");
    let t = |m: u64| when(at - m * min);
    let want = [
        "Reset DEFCON from 2 (Guarded) to 4 (normal).".to_string(),
        "Acknowledges 1 hard signal:".into(),
        format!(
            "- signing_refused (signing_refused@1208469): something asked the signing door for the key; raised {} by a \
             `signing.refused` row",
            t(90)
        ),
        "Closes 58 soft signals:".into(),
        format!(
            "- 41 act_label: a conversation acted near secrets, Theseus itself, persistence or privilege without asking; \
             raised {} to {} (2 d to 6 min old)",
            t(4_000),
            t(6)
        ),
        format!(
            "- 16 act_labels_paired: one conversation drew several security labels within the hour; raised {} to {} (33 h \
             to 2 h old)",
            t(2_000),
            t(130)
        ),
        format!(
            "- 1 injection: text a conversation read may be steering it; raised {} (45 min old)",
            t(45)
        ),
        "Total: 1 hard, 58 soft. These counts and times are as of this card. Approve acknowledges the hard \
         signals named here, and closes every soft signal that comes from what DEFCON had read when this card was made, \
         even if a late result has regrouped them by then. A signal DEFCON had not read yet, though it was recorded \
         before this card, and one raised after it, stay open and may hold the level below 4. It unlocks nothing."
            .into(),
    ];
    assert_eq!(text, want.join("\n"));
}

/// The bounce of 2026-12-27: with no hard signal open, a plain acknowledgement of a soft Guarded goes 2 to 3, and the
/// reading it owes puts it back to 2, since every soft signal is still open. The reset ends at 4, and with no new
/// signal it stays there: nothing is owed, so nothing is read.
#[tokio::test]
async fn a_plain_ack_of_a_soft_guarded_bounces_and_the_reset_does_not() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    let acked = core
        .defcon_acknowledge(None, Some(now()), "the CLI", "cli", now())
        .unwrap();
    assert!(acked.is_empty());
    assert_eq!(level(&core), 3);
    script(&core, verdict(2));
    core.defcon_tick(now()).await;
    let read = rows(&core, "defcon.read").pop().unwrap();
    assert_eq!(
        (&read["from"], &read["to"], &read["after_ack"]),
        (&json!(3), &json!(2), &json!(true))
    );
    assert_eq!(level(&core), 2, "the bounce: the soft ones are read again");

    let (sid, res, q) = card(&core).await;
    press(&core, res, &q, true).await;
    assert_eq!(level(&core), 4, "{:?}", said(&core, &sid));
    let reads = rows(&core, "defcon.read").len();
    // Jev would say 2 again, if asked.
    script(&core, verdict(2));
    for m in 0..5 {
        core.defcon_tick(now() + m * super::JUDGE_EVERY_MS).await;
        assert_eq!(level(&core), 4, "minute {m}");
    }
    assert_eq!(rows(&core, "defcon.read").len(), reads, "nothing is owed");
    let st = core.defcon_status();
    assert!(st.open.is_empty(), "{:?}", st.open);
    assert_eq!(st.history[0].why, "reset to normal by the CLI");
}

/// The card says the level before and after, names each hard signal, and counts the soft ones by kind with their times;
/// nobody's press but the owner's acts; and his closes exactly what the card covered. A hard and a soft signal raised
/// after the card stay open, one the tender has not read at the press among them, across a restart and a lost cache.
#[tokio::test]
async fn the_press_closes_what_the_card_covered_and_nothing_raised_after_it() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    let hard = two_hard(&core);
    let covered = open_ids(&core);
    let (sid, res, q) = card(&core).await;
    let p = q.preview.clone().expect("the card");
    assert_eq!(p.kind, ConfirmPreview::POST, "no surface cuts it");
    let body = p.body;
    assert!(
        body.starts_with("Reset DEFCON from 2 (Guarded) to 4 (normal)."),
        "{body}"
    );
    for id in &hard {
        assert!(body.contains(id.as_str()), "{id}: {body}");
    }
    assert!(body.contains("Closes 4 soft signals:"), "{body}");
    assert!(body.contains("\n- 3 injection: "), "{body}");
    assert!(body.contains("\n- 1 aws_runaway: "), "{body}");
    assert!(body.contains("(0 min to 0 min old)"), "{body}");
    assert!(body.contains("Total: 2 hard, 4 soft."), "{body}");
    assert!(body.contains("It unlocks nothing."), "{body}");
    assert_eq!(q.plain.as_ref().unwrap().what, super::reset::SUMMARY);

    // After the card: a hard and a soft signal the tender reads, then a soft one it has not read at the press.
    write(
        &core,
        LedgerKind::SigningRefused,
        json!({"request": "EXPORT_KEY"}),
    );
    soft(&core, "ses_later");
    core.defcon_step(now());
    let later: Vec<String> = open_ids(&core)
        .into_iter()
        .filter(|id| !covered.contains(id))
        .collect();
    assert_eq!(later.len(), 2, "{later:?}");
    let again = core.pending_confirms(&sid).unwrap().remove(0);
    assert_eq!(again.preview.unwrap().body, body, "the card is frozen");

    // Not the owner's hand.
    for who in not_his_hand() {
        let refused = core.confirm_action_with(
            &q.correlation_id,
            true,
            None,
            who.clone(),
            Default::default(),
        );
        assert!(refused.is_err(), "{who:?}");
    }
    let typed = core
        .answer_plain_act(&q, "yes", None, crate::test_support::owner_cli())
        .unwrap_err();
    assert!(typed.contains("a yes in words does not count"), "{typed}");
    assert!(rows(&core, "defcon.acked").is_empty());

    soft(&core, "ses_unread");
    press(&core, res, &q, true).await;
    let acked = rows(&core, "defcon.acked");
    assert_eq!(acked.len(), 1, "{:?}", said(&core, &sid));
    let row = &acked[0];
    assert_eq!(row["reset"], true);
    assert_eq!(row["by"], "the CLI");
    assert_eq!(row["via"], "tool defcon_ack (cli)");
    let ids = |k: &str| -> Vec<String> { serde_json::from_value(row[k].clone()).unwrap() };
    let mut closed = [ids("signals"), ids("soft")].concat();
    closed.sort();
    assert_eq!(closed, covered, "exactly what the card covered");
    assert_eq!(ids("signals").len(), 2);
    assert_eq!(level(&core), 2, "the later hard signal holds the floor");
    // The press was refused to an agent's process and to a channel: neither is a signal, so three are open.
    core.defcon_step(now());
    let still = open_ids(&core);
    assert_eq!(still.len(), 3, "{still:?}");
    assert!(later.iter().all(|id| still.contains(id)), "{still:?}");

    // The daemon restarts, with its cache and then without it.
    drop(core);
    for lost in [false, true] {
        let core = rig(dir.path(), vec![]);
        if lost {
            core.store.delete_meta(super::CACHE_KEY).unwrap();
        }
        core.defcon_start(now());
        assert_eq!(open_ids(&core), still, "cache lost: {lost}");
        assert_eq!(level(&core), 2);
    }
}

/// A signal recorded before the card that DEFCON had not read when the card was made: the card does not count it and says
/// that such a one stays open, the press leaves it open, and the result says so.
#[tokio::test]
async fn a_signal_not_read_when_the_card_was_made_stays_open_as_the_card_says() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    let read = open_ids(&core);
    soft(&core, "ses_unread");
    let (sid, res, q) = card(&core).await;
    let body = q.preview.clone().unwrap().body;
    assert!(
        body.contains(&format!("Closes {} soft signals:", read.len())),
        "{body}"
    );
    assert!(body.contains("had not read yet"), "{body}");
    core.defcon_step(now());
    let unread: Vec<String> = open_ids(&core)
        .into_iter()
        .filter(|id| !read.contains(id))
        .collect();
    assert_eq!(unread.len(), 1);
    press(&core, res, &q, true).await;
    assert_eq!(open_ids(&core), unread);
    let result = said(&core, &sid).join("\n");
    assert!(result.contains("not read yet when it was made"), "{result}");
}

/// A reset beside the owner's marks (`marks.rs`): a notice of the card that he marks wrong before the press is gone already,
/// so the press closes the rest and names no signal that is not there; a mark not read at the press, and one made after it,
/// open nothing again; what came after the card stays open until its own mark. The ledger alone says the same at a restart.
#[tokio::test]
async fn a_reset_and_the_owners_marks_go_together() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    core.defcon_step(now());
    let notice = |core: &Core, j: &str, ses: &str| {
        let data = json!({"by": "judge", "for_labels": true, "labels": ["self 93%"], "judgment": j, "session_id": ses});
        write(core, LedgerKind::ToolNotified, data);
    };
    let mark = |core: &Core, j: &str| {
        let who = "discord:1001 (ana)";
        let data = json!({"judgment": j, "label": "wrong", "question": null, "source": "operator", "who": who});
        write(core, LedgerKind::JudgeLabel, data);
    };
    let kinds = |core: &Core| -> Vec<String> {
        core.defcon_step(now());
        let open = core.runner.defcon.status().open;
        open.into_iter().map(|s| s.kind).collect()
    };
    for (j, ses) in [("jdg_a", "s1"), ("jdg_b", "s1"), ("jdg_c", "s2")] {
        notice(&core, j, ses);
    }
    let hard = two_hard(&core);
    core.defcon_step(now());
    let listed = open_ids(&core);
    assert_eq!(
        listed.len(),
        6,
        "three notices, a pair and two hard: {listed:?}"
    );
    let (sid, res, q) = card(&core).await;
    let body = q.preview.clone().unwrap().body;
    assert!(body.contains("Total: 2 hard, 4 soft."), "{body}");

    // Between the card and the press: one marked and read, one raised, one marked and not read.
    mark(&core, "jdg_b");
    notice(&core, "jdg_d", "s3");
    core.defcon_step(now());
    let gone: Vec<String> = {
        let open = open_ids(&core);
        listed
            .iter()
            .filter(|id| !open.contains(id))
            .cloned()
            .collect()
    };
    assert_eq!(gone.len(), 2, "the marked notice and its pair: {gone:?}");
    mark(&core, "jdg_c");
    press(&core, res, &q, true).await;
    let row = rows(&core, "defcon.acked").pop().unwrap();
    let ids = |k: &str| -> Vec<String> { serde_json::from_value(row[k].clone()).unwrap() };
    assert_eq!(ids("signals").len(), hard.len());
    assert_eq!(ids("soft").len(), 2, "what was still there: {row}");
    assert!(ids("soft")
        .iter()
        .all(|id| listed.contains(id) && !gone.contains(id)));
    let result = said(&core, &sid).join("\n");
    assert!(
        result.contains("2 hard signals acknowledged, 2 soft closed"),
        "{result}"
    );
    assert_eq!(kinds(&core), ["act_label"], "the one raised after the card");
    mark(&core, "jdg_a");
    assert_eq!(kinds(&core), ["act_label"], "a mark opens nothing again");
    let left = open_ids(&core);

    drop(core);
    for lost in [false, true] {
        let core = rig(dir.path(), vec![]);
        if lost {
            core.store.delete_meta(super::CACHE_KEY).unwrap();
        }
        core.defcon_start(now());
        assert_eq!(open_ids(&core), left, "cache lost: {lost}");
        if lost {
            mark(&core, "jdg_d");
            assert!(kinds(&core).is_empty(), "closed by its own mark");
        }
    }
}

/// His marks took away all that a card listed, and the level is not normal yet: his press on it still resets the level.
#[tokio::test]
async fn a_card_whose_signals_his_marks_took_away_still_resets_the_level() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    core.defcon_step(now());
    write(
        &core,
        LedgerKind::ToolNotified,
        json!({"by": "judge", "for_labels": true, "labels": ["self 93%"], "judgment": "jdg_a", "session_id": "s1"}),
    );
    core.defcon_step(now());
    core.defcon_apply(verdict(2), false, now());
    let (_, res, q) = card(&core).await;
    write(
        &core,
        LedgerKind::JudgeLabel,
        json!({"judgment": "jdg_a", "label": "wrong", "question": null, "source": "operator", "who": "ana"}),
    );
    core.defcon_step(now());
    assert!(open_ids(&core).is_empty());
    assert!(level(&core) < 4, "his mark is no reset");
    press(&core, res, &q, true).await;
    assert_eq!(level(&core), 4);
}

/// An agent's process, a stranger in a channel, and the owner himself in a shared one.
fn not_his_hand() -> Vec<Answerer> {
    let agent = Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: Some("agent:claude".into()),
    };
    let shared = Answerer {
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: OWNER.to_string(),
            ..crate::test_support::stranger().discord.unwrap()
        }),
        ..crate::test_support::stranger()
    };
    vec![agent, crate::test_support::stranger(), shared]
}

/// A reset to 4 is still 4 after a restart, with the cache and without it, though the rows are all in the window: the
/// start finds nothing open and owes no reading.
#[tokio::test]
async fn a_reset_survives_a_restart_and_a_lost_cache() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    two_hard(&core);
    let (_, res, q) = card(&core).await;
    // From his DM, where the card is: the case the reset is for.
    let dm = Answerer {
        label: format!("discord:{OWNER}"),
        surface: Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: OWNER.to_string(),
            channel_id: "9002".into(),
            guild_id: None,
        }),
        agent: None,
    };
    press_as(&core, res, &q, true, dm).await;
    let via = rows(&core, "defcon.acked")[0]["via"].clone();
    assert!(
        via.as_str()
            .unwrap()
            .starts_with("tool defcon_ack (discord"),
        "{via}"
    );
    assert_eq!(level(&core), 4);
    drop(core);
    for lost in [false, true] {
        let core = rig(dir.path(), vec![]);
        if lost {
            core.store.delete_meta(super::CACHE_KEY).unwrap();
        }
        core.defcon_start(now());
        assert_eq!(level(&core), 4, "cache lost: {lost}");
        assert!(open_ids(&core).is_empty());
        let reads = rows(&core, "defcon.read").len();
        script(&core, verdict(2));
        core.defcon_tick(now()).await;
        assert_eq!(level(&core), 4);
        assert_eq!(rows(&core, "defcon.read").len(), reads);
    }
}

/// Between the card and the press a soft signal arrives that the tender has not read. The reset goes to 4 and, with
/// the cache lost, the start still finds that signal open: its row's time is before the press, and the press's time
/// closes nothing.
#[tokio::test]
async fn an_unread_signal_older_than_the_press_is_open_after_a_lost_cache() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    let (_, res, q) = card(&core).await;
    soft(&core, "ses_unread");
    std::thread::sleep(std::time::Duration::from_millis(5));
    press(&core, res, &q, true).await;
    core.defcon_step(now());
    let open = open_ids(&core);
    assert_eq!(open.len(), 1, "{open:?}");
    drop(core);
    let core = rig(dir.path(), vec![]);
    core.store.delete_meta(super::CACHE_KEY).unwrap();
    core.defcon_start(now());
    assert_eq!(open_ids(&core), open);
}

/// Decline changes nothing: no row, the level and every signal as they were.
#[tokio::test]
async fn a_declined_reset_changes_nothing() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    two_hard(&core);
    let (was, open) = (level(&core), open_ids(&core));
    let (_, res, q) = card(&core).await;
    press(&core, res, &q, false).await;
    assert!(rows(&core, "defcon.acked").is_empty());
    assert_eq!((level(&core), open_ids(&core)), (was, open));
}

/// No card: nothing to reset; the level cannot be computed; an input naming one signal beside the reset. And a level
/// that can no longer be computed at the press refuses the reset there.
#[tokio::test]
async fn a_reset_that_cannot_be_honest_is_refused() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    core.defcon_step(now());
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "reset it").await;
    refused_here(&core, &sid, &res, "nothing to reset", "at normal");

    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    core.runner.defcon.lock().problem = Some("a test's fault".into());
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "reset it").await;
    refused_here(&core, &sid, &res, "cannot be computed", "a problem");

    let dir = crate::scratch::tempdir();
    let core = rig(
        dir.path(),
        call(json!({"reset": true, "signal": "owner_lock@1"})),
    );
    two_hard(&core);
    let sid = session(&core, &format!("dm:{OWNER}"));
    let res = owners_turn(&core, &sid, "reset it").await;
    refused_here(&core, &sid, &res, "takes no `signal`", "both");

    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    let (sid, res, q) = card(&core).await;
    core.runner.defcon.lock().problem = Some("a test's fault".into());
    press(&core, res, &q, true).await;
    assert!(rows(&core, "defcon.acked").is_empty());
    assert!(
        said(&core, &sid)[0].contains("nothing was changed"),
        "{:?}",
        said(&core, &sid)
    );
    assert_eq!(core.runner.defcon.lock().counts(), (0, 4));
}

/// A card whose kept copy is gone closes nothing: what the owner saw is not known.
#[tokio::test]
async fn a_reset_with_no_kept_card_changes_nothing() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    soft_guarded(&core);
    let (_, res, q) = card(&core).await;
    let key = format!("{}{}", super::reset::CARD_KEY, q.correlation_id);
    core.store.delete_meta(&key).unwrap();
    press(&core, res, &q, true).await;
    assert!(rows(&core, "defcon.acked").is_empty());
    assert_eq!(level(&core), 2);
}

/// The wall is the acknowledgement's: another person's turn in a channel the owner trusts, a shared channel, a task's
/// session and an agent's input each get no card.
#[tokio::test]
async fn only_the_owners_own_private_turn_may_ask_for_it() {
    let trusted = "channel:900000000000000078";
    let fresh = || {
        let dir = crate::scratch::tempdir();
        let core = rig(dir.path(), reset_call());
        soft_guarded(&core);
        core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
        (core, dir)
    };
    let (core, _d) = fresh();
    let sid = session(&core, trusted);
    let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
    let res = turn_as(&core, &sid, "reset it", |s| s.with_arrival(Some(guest))).await;
    let others = crate::config_change::wall::OTHERS_TAIL;
    refused_here(&core, &sid, &res, others, "a guest");

    let (core, _d) = fresh();
    let sid = session(&core, "channel:900000000000000077");
    let res = owners_turn(&core, &sid, "reset it").await;
    refused_here(&core, &sid, &res, "not offered in a shared one", "shared");

    let (core, _d) = fresh();
    let mut rec = SessionRecord::new(SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: session(&core, "dm:1"),
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    core.store.put_session(&rec.session_id, &rec).unwrap();
    let res = owners_turn(&core, &rec.session_id, "reset it").await;
    let task = "not for a task's session";
    refused_here(&core, &rec.session_id, &res, task, "a task");

    let (core, _d) = fresh();
    let sid = session(&core, &format!("dm:{OWNER}"));
    let key = crate::rpc::agent_input_key(&sid);
    core.store.put_meta(&key, &"agent:claude").unwrap();
    let res = owners_turn(&core, &sid, "reset it").await;
    refused_here(&core, &sid, &res, "not his own hand", "an agent's input");
}

/// A reading in flight when the owner resets read the signals he closed: its answer moves nothing, and says so in its
/// row. The next reading, over a signal raised since, counts as any does.
#[tokio::test]
async fn a_reading_the_reset_overtook_moves_nothing() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), vec![]);
    soft_guarded(&core);
    let begun = core.runner.defcon.lock().closed_through;
    super::reset::press_now(&core, "the CLI", "cli").unwrap();
    soft(&core, "ses_new");
    core.defcon_step(now());
    assert_eq!(level(&core), 4);
    core.defcon_apply_bound(verdict(2), None, begun, now());
    assert_eq!(level(&core), 4);
    let last = rows(&core, "defcon.read").pop().unwrap();
    assert_eq!(last["outcome"], "the owner reset DEFCON during the reading");
    core.defcon_apply(verdict(3), false, now());
    assert_eq!(level(&core), 3);
}

/// A counted signal takes another row's id when an older row of its run is taken out (an unknown outcome settled
/// later): the closed run must not come back under the new id.
#[tokio::test]
async fn a_closed_run_of_surprises_does_not_come_back_under_another_id() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), vec![]);
    core.defcon_step(now());
    let unknown = |id: &str| {
        write(
            &core,
            LedgerKind::ActionOutcomeUnknown,
            json!({"correlation_id": id}),
        );
    };
    for id in ["c1", "c2", "c3", "c4"] {
        unknown(id);
    }
    core.defcon_step(now());
    let was = open_ids(&core);
    assert_eq!(was.len(), 1);
    super::reset::press_now(&core, "the CLI", "cli").unwrap();
    write(
        &core,
        LedgerKind::ActionResolved,
        json!({"correlation_id": "c1", "outcome": "succeeded"}),
    );
    core.defcon_step(now());
    let s = core.runner.defcon.lock();
    assert_eq!(s.signals.len(), 1);
    assert_ne!(s.signals[0].id, was[0], "the run ends at another row now");
    assert!(s.open().is_empty(), "{:?}", s.open());
}

/// The same regrouping between the card and the press: the card says its counts are its own moment's, and the press
/// closes the run under its new id, since every row of it was recorded before the card.
#[tokio::test]
async fn a_run_regrouped_between_the_card_and_the_press_is_closed() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), reset_call());
    core.defcon_step(now());
    for id in ["c1", "c2", "c3", "c4"] {
        let data = json!({"correlation_id": id});
        write(&core, LedgerKind::ActionOutcomeUnknown, data);
    }
    core.defcon_step(now());
    let was = open_ids(&core);
    assert_eq!(was.len(), 1);
    let (sid, res, q) = card(&core).await;
    let body = q.preview.clone().unwrap().body;
    assert!(body.contains("as of this card"), "{body}");
    assert!(body.contains("regrouped"), "{body}");
    write(
        &core,
        LedgerKind::ActionResolved,
        json!({"correlation_id": "c1", "outcome": "succeeded"}),
    );
    core.defcon_step(now());
    let regrouped = open_ids(&core);
    assert_eq!(regrouped.len(), 1);
    assert_ne!(regrouped, was);
    press(&core, res, &q, true).await;
    assert!(open_ids(&core).is_empty(), "{:?}", said(&core, &sid));
    assert_eq!(rows(&core, "defcon.acked")[0]["soft"], json!(regrouped));
}

/// `theseus defcon ack --reset`: the same reset, judged by the acknowledgement's rule; plain `ack` leaves the soft
/// ones open and says how many.
#[tokio::test]
async fn the_terminals_reset_is_judged_as_the_ack_is() {
    let dir = crate::scratch::tempdir();
    let core = rig(dir.path(), vec![]);
    soft_guarded(&core);
    let p = |v: Value| serde_json::from_value(v).unwrap();
    let reset = p(json!({"reset": true}));
    let owner = crate::test_support::owner_cli();
    for who in not_his_hand() {
        assert!(core.rpc_defcon_reset(&reset, &who).await.is_err());
    }
    let both = p(json!({"reset": true, "signal": "owner_lock@1"}));
    assert!(core.rpc_defcon_reset(&both, &owner).await.is_err());
    assert!(rows(&core, "defcon.acked").is_empty());
    assert_eq!(rows(&core, "approval.refused").len(), 3);

    let got = core.rpc_defcon_reset(&reset, &owner).await.unwrap();
    assert_eq!((got.level, got.soft_open), (4, 0));
    let r = got.reset.unwrap();
    assert_eq!((r.from, r.soft_closed), (2, 4));
    assert_eq!(rows(&core, "defcon.acked")[0]["via"], owner.via());
    // Nothing left: said, not done again.
    assert!(core.rpc_defcon_reset(&reset, &owner).await.is_err());
    assert_eq!(rows(&core, "defcon.acked").len(), 1);
}

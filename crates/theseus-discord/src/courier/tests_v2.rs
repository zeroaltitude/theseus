//! The live board on a lane (theseus-2j2ka): created once, pinned, silent, and
//! edited at most once in `BOARD_EVERY` however fast the tasks change; found
//! again after a restart; and an idle one written only where one is pinned.
//! The lane is driven directly against the stand-in, as `tests_bound` does.

use std::time::Duration;

use serde_json::Value;
use theseus_sim::fake_discord::{FakeDiscord, Msg, IS_COMPONENTS_V2};
use tokio::time::Instant;

use super::tests_bound::{lane, CHANNEL};
use super::*;
use crate::render::board_v2::{self, Parts};
use crate::render::v2::texts;

/// A board with `n` running tasks, as the place sends it.
fn board(n: usize) -> String {
    let w: Vec<theseus_protocol::work::WorkView> = (0..n).map(task).collect();
    let c = board_v2::render(&Parts {
        needs: &[],
        working: &w,
        done: &[],
        panels: &[],
        quiet_until_ms: None,
        future: None,
        now_ms: 0,
        links: board_v2::no_links(),
        places: board_v2::no_links(),
    });
    serde_json::to_string(&c).unwrap()
}

fn task(n: usize) -> theseus_protocol::work::WorkView {
    use theseus_protocol::work::{WorkKind, WorkState};
    use theseus_protocol::{Attention, Level};
    theseus_protocol::work::WorkView {
        moved_to: None,
        forum_url: None,
        id: format!("exe_01J0000000000000000000{n:04}"),
        kind: WorkKind::Task,
        position: 1,
        at_ms: 0,
        parent: None,
        root: "exe_chat".into(),
        session_id: None,
        title: format!("Task number {n}"),
        place: None,
        state: WorkState::Running,
        previous: None,
        attention: Attention {
            level: Level::Working,
            label: "turn 1".into(),
            since_ms: 0,
        },
        started_at_ms: 1_790_000_000_000,
        state_since_ms: 0,
        ended_at_ms: None,
        doing: None,
        progress: None,
        question: None,
        cost: None,
        eta: None,
        below: None,
        why: None,
        report: None,
        woke: None,
        expect: None,
        flagged: false,
        dismissed: false,
        read: false,
        retry_of: None,
        forecast: None,
        purpose: None,
        next_at_ms: None,
        series: None,
        paused: false,
        routine: None,
        watch: None,
        project: None,
        data: None,
        panel: None,
        started: None,
        shelf: None,
        card: None,
        cleared_at_ms: None,
    }
}

fn live(content: String) -> LaneMsg {
    LaneMsg::Live(Op::Upsert {
        key: render::BOARD_KEY.into(),
        content,
        buttons: Buttons::V2,
    })
}

/// The boards the bot holds in the channel: V2 messages with a Clear button.
fn boards(fake: &FakeDiscord) -> Vec<Msg> {
    fake.messages(CHANNEL)
        .into_iter()
        .filter(|m| {
            m.flags & IS_COMPONENTS_V2 != 0
                && m.buttons.iter().any(|b| b.custom_id == board_v2::CLEAR)
        })
        .collect()
}

#[tokio::test]
async fn the_board_is_made_once_pinned_and_silent_and_then_edited_never_posted_anew() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake);
    lane.take(live(board(1)));
    lane.apply_live().await;
    let b = boards(&fake);
    assert_eq!(b.len(), 1);
    assert!(b[0].silent(), "the board never pings: {:?}", b[0].flags);
    assert!(b[0].pinned, "pinned");
    assert!(b[0].content.contains("1 running"), "{}", b[0].content);
    assert_eq!(b[0].edits, 0);
    // A later state, after the interval, edits that message.
    tokio::time::sleep(v2::BOARD_EVERY + Duration::from_millis(100)).await;
    lane.take(live(board(2)));
    lane.apply_live().await;
    let b = boards(&fake);
    assert_eq!(b.len(), 1, "edited, not posted anew");
    assert_eq!(b[0].edits, 1);
    assert!(b[0].content.contains("2 running"), "{}", b[0].content);
    // The same state again writes nothing.
    tokio::time::sleep(v2::BOARD_EVERY + Duration::from_millis(100)).await;
    lane.take(live(board(2)));
    lane.apply_live().await;
    assert_eq!(boards(&fake)[0].edits, 1, "an unchanged board is not sent");
}

#[tokio::test]
async fn states_inside_the_interval_wait_and_the_latest_replaces_the_rest() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake);
    lane.take(live(board(1)));
    lane.apply_live().await;
    for n in 2..=5 {
        lane.take(live(board(n)));
        lane.apply_live().await;
    }
    assert_eq!(boards(&fake)[0].edits, 0, "none sent inside the interval");
    assert_eq!(lane.live.len(), 1, "the latest waits, one of them");
    let due = lane.v2.due().expect("the lane wakes for it");
    assert!(due > Instant::now());
    tokio::time::sleep_until(due).await;
    lane.apply_live().await;
    let b = boards(&fake);
    assert_eq!(
        (b[0].edits, b[0].content.contains("5 running")),
        (1, true),
        "{}",
        b[0].content
    );
    assert!(lane.v2.due().is_none());
}

/// A busy day: ten tasks and two hundred transitions inside four seconds make
/// at most four edits, one per `BOARD_EVERY`, and the last state is the one
/// shown. The worst minute is therefore 30 edits (60 s / 2 s) and one create
/// for a place, against Discord's 5 edits in 5 s a channel.
#[tokio::test]
async fn two_hundred_transitions_edit_the_board_at_most_once_in_two_seconds() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake);
    let t0 = std::time::Instant::now();
    let mut last = 0;
    for i in 0..200 {
        last = i % 11;
        lane.take(live(board(last)));
        lane.apply_live().await;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let ran = t0.elapsed();
    let edits = boards(&fake)[0].edits;
    let most = (ran.as_secs_f64() / v2::BOARD_EVERY.as_secs_f64()).ceil() as u32;
    assert!(edits <= most, "{edits} edits in {ran:?}; at most {most}");
    // What waits is written once its interval is over.
    if let Some(due) = lane.v2.due() {
        tokio::time::sleep_until(due).await;
        lane.apply_live().await;
    }
    let b = &boards(&fake)[0];
    assert!(
        b.content.contains(&format!("{last} running")) || last == 0,
        "{}",
        b.content
    );
    assert_eq!(fake.messages(CHANNEL).len(), 1, "never posted anew");
}

#[tokio::test]
async fn after_a_restart_the_pinned_board_is_found_and_edited() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut first = lane(d.path(), &fake);
    first.take(live(board(1)));
    first.apply_live().await;
    assert_eq!(boards(&fake).len(), 1);
    // A new process: a fresh lane, which knows no message.
    let d2 = tempfile::tempdir().unwrap();
    let mut second = lane(d2.path(), &fake);
    assert!(second.msgs.is_empty());
    second.take(live(board(3)));
    second.apply_live().await;
    let b = boards(&fake);
    assert_eq!(b.len(), 1, "no second board: {:#?}", fake.messages(CHANNEL));
    assert_eq!(b[0].edits, 1);
    assert!(b[0].content.contains("3 running"), "{}", b[0].content);
}

#[tokio::test]
async fn an_idle_board_is_written_only_where_one_is_pinned() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake);
    lane.take(LaneMsg::BoardIdle(board(0)));
    lane.apply_live().await;
    assert!(
        boards(&fake).is_empty(),
        "no board for nothing: {:#?}",
        fake.messages(CHANNEL)
    );
    // With tasks there is one; later nothing is left, and it says all clear.
    lane.take(live(board(1)));
    lane.apply_live().await;
    tokio::time::sleep(v2::BOARD_EVERY + Duration::from_millis(100)).await;
    lane.take(LaneMsg::BoardIdle(board(0)));
    lane.apply_live().await;
    let b = boards(&fake);
    assert_eq!(b.len(), 1);
    assert!(b[0].content.contains("all clear"), "{}", b[0].content);
}

#[tokio::test]
async fn a_bot_refused_components_v2_falls_back_and_says_so_once() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake);
    // 41 text displays: a board the stand-in refuses, as Discord refuses a
    // bot that may not send V2 or a message past its limits.
    let too_many: Vec<Value> = (0..41)
        .map(|i| crate::render::v2::text(format!("line {i}")))
        .collect();
    let content = serde_json::to_string(&too_many).unwrap();
    assert!(!lane.shared.tasks.v2_refused());
    lane.take(live(content));
    lane.apply_live().await;
    assert!(lane.shared.tasks.v2_refused(), "the process falls back");
    assert!(!lane.shared.v2_cards());
    assert!(boards(&fake).is_empty());
    assert!(
        lane.retry_at.is_some(),
        "the lane tries again as the fallback"
    );
    assert!(texts(&[]).is_empty());
}

#[test]
fn a_card_pings_unless_another_that_pinged_inside_the_window_still_waits() {
    let mut s = v2::State::default();
    let now = Instant::now();
    let open = |_: &str| true;
    let closed = |_: &str| false;
    // The first pings; two more inside the window, with the first waiting, are silent.
    assert!(s.card_may_ping("q1", now, open));
    s.card_pinged("q1", now);
    assert!(!s.card_may_ping("q2", now + Duration::from_secs(5), open));
    assert!(!s.card_may_ping("q3", now + Duration::from_secs(29), open));
    assert_eq!(s.due(), Some(now + v2::CARD_EVERY));
    // The first answered: the next one pings again, whatever the clock.
    assert!(s.card_may_ping("q4", now + Duration::from_secs(10), closed));
    // Past the window it pings.
    assert!(s.card_may_ping("q5", now + Duration::from_secs(31), open));
}

/// The board is a state: an outage that comes while it waits does not drop it,
/// and the state that comes during the outage replaces it, so the board is
/// brought up to date when Discord is back rather than at the next change.
#[tokio::test]
async fn the_latest_board_waits_out_an_outage_and_is_written_when_discord_is_back() {
    use theseus_sim::fake_discord::Mode;
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake);
    lane.take(live(board(1)));
    lane.apply_live().await;
    assert_eq!(boards(&fake).len(), 1);
    tokio::time::sleep(v2::BOARD_EVERY + Duration::from_millis(100)).await;
    fake.set_mode(Mode::Down);
    lane.take(live(board(2)));
    lane.apply_live().await;
    assert!(lane.retry_at.is_some(), "Discord is away");
    assert_eq!(lane.live.len(), 1, "the board waits");
    // A newer state during the outage replaces it.
    lane.take(live(board(3)));
    assert_eq!(lane.live.len(), 1);
    fake.set_mode(Mode::Up);
    tokio::time::sleep_until(lane.retry_at.unwrap()).await;
    lane.retry_at = None;
    lane.apply_live().await;
    let b = boards(&fake);
    assert_eq!(b.len(), 1);
    assert!(b[0].content.contains("3 running"), "{}", b[0].content);
}

/// The DM drew its board before the task home answered; once the home stands
/// the place tells its lane the board moved, and the DM's message is removed,
/// a state waiting for it dropped (theseus-ysp2k).
#[tokio::test]
async fn the_dm_board_drawn_before_the_home_answers_does_not_stay() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut lane = lane(d.path(), &fake);
    lane.take(live(board(1)));
    lane.apply_live().await;
    assert_eq!(boards(&fake).len(), 1, "drawn first");
    lane.take(live(board(2)));
    lane.take(LaneMsg::BoardMoved);
    lane.drop_stale_board().await;
    lane.apply_live().await;
    assert!(boards(&fake).is_empty(), "{:#?}", fake.messages(CHANNEL));
}

/// The DM's board was pinned by an earlier run of the daemon, so this lane
/// knows no message of it; once the home stands the pinned board is found and
/// removed, once, and a pinned message of the bot's that is no board stays
/// as it was.
#[tokio::test]
async fn an_earlier_runs_dm_board_goes_when_the_home_stands() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let mut first = lane(d.path(), &fake);
    first.take(live(board(1)));
    first.take(super::tests_bound::upsert("note", "a pinned note"));
    first.apply_live().await;
    let (c, note) = first.msgs["note"];
    first.pin(c, note).await;
    assert_eq!(boards(&fake).len(), 1, "drawn by the earlier run");
    let note_of = || -> Vec<Value> {
        fake.messages(CHANNEL)
            .iter()
            .filter(|m| m.id == note.to_string())
            .map(|m| serde_json::to_value(m).unwrap())
            .collect()
    };
    let before = note_of();
    // A new process: a fresh lane, which knows no message.
    let d2 = tempfile::tempdir().unwrap();
    let mut second = lane(d2.path(), &fake);
    second.take(LaneMsg::BoardMoved);
    second.drop_stale_board().await;
    assert!(boards(&fake).is_empty(), "{:#?}", fake.messages(CHANNEL));
    let after = note_of();
    assert_eq!(before.len(), 1);
    assert_eq!(before, after, "the pinned note is as it was");
    assert_eq!(after[0]["pinned"], true);
    // Once: a board drawn after that is no stale one.
    second.take(live(board(2)));
    second.apply_live().await;
    second.drop_stale_board().await;
    assert_eq!(boards(&fake).len(), 1, "{:#?}", fake.messages(CHANNEL));
}

/// What a restart leaves of a lane: its store, and no message id. The lane
/// looks for its board again at its next write.
fn restart(lane: &mut Lane) {
    lane.msgs.clear();
    lane.sent.clear();
    lane.board_sought = false;
    lane.v2.restarted();
}

fn creates(fake: &FakeDiscord) -> usize {
    fake.seen()
        .iter()
        .filter(|s| s.method == "POST" && s.path == format!("/channels/{CHANNEL}/messages"))
        .count()
}

/// Where the bot may not pin, the board is never pinned and the pins cannot
/// find it: a restart finds it by the id it recorded, however far up the
/// channel it has gone, and edits it (issue 30).
#[tokio::test]
async fn after_a_restart_an_unpinned_board_is_found_by_its_record() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    fake.refuse_pins(true);
    let mut lane = lane(d.path(), &fake);
    lane.take(live(board(1)));
    lane.apply_live().await;
    assert_eq!(boards(&fake).len(), 1);
    assert!(!boards(&fake)[0].pinned, "the pin was refused");
    // The channel moves on: the board is far up it.
    for i in 0..30 {
        lane.take(super::tests_bound::upsert(
            &format!("n{i}"),
            "a line of chat",
        ));
        lane.apply_live().await;
    }
    let made = creates(&fake);
    restart(&mut lane);
    fake.set_nonce_window_ms(0);
    lane.take(live(board(3)));
    lane.apply_live().await;
    let b = boards(&fake);
    assert_eq!(b.len(), 1, "no second board: {:#?}", fake.messages(CHANNEL));
    assert!(b[0].content.contains("3 running"), "{}", b[0].content);
    assert_eq!(creates(&fake), made, "found, not made again");
}

/// The text board, as the fallback draws it, is found the same way.
#[tokio::test]
async fn after_a_restart_an_unpinned_text_board_is_found_by_its_record() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    fake.refuse_pins(true);
    let mut lane = lane(d.path(), &fake);
    let text = |t: &str| {
        LaneMsg::Live(Op::Upsert {
            key: render::BOARD_KEY.into(),
            content: format!("{} · {t}", render::BOARD_HEAD),
            buttons: Buttons::Keep,
        })
    };
    let all = |fake: &FakeDiscord| {
        fake.messages(CHANNEL)
            .into_iter()
            .filter(|m| m.content.starts_with(render::BOARD_HEAD))
            .collect::<Vec<_>>()
    };
    lane.take(text("1 open"));
    lane.apply_live().await;
    assert_eq!(all(&fake).len(), 1);
    restart(&mut lane);
    fake.set_nonce_window_ms(0);
    lane.take(text("2 open"));
    lane.apply_live().await;
    let b = all(&fake);
    assert_eq!(b.len(), 1, "no second board: {:#?}", fake.messages(CHANNEL));
    assert!(b[0].content.ends_with("2 open"), "{}", b[0].content);
}

/// A board that was deleted is no board: one new one is made, recorded, and
/// found by the next restart.
#[tokio::test]
async fn a_deleted_board_is_made_once_anew_and_that_one_is_found_next() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    fake.refuse_pins(true);
    let mut lane = lane(d.path(), &fake);
    lane.take(live(board(1)));
    lane.apply_live().await;
    let (c, m) = lane.msgs[render::BOARD_KEY];
    lane.shared
        .http
        .delete_message(Id::new(c), Id::new(m))
        .await
        .unwrap();
    restart(&mut lane);
    fake.set_nonce_window_ms(0);
    lane.take(live(board(2)));
    lane.apply_live().await;
    let first = boards(&fake);
    assert_eq!(first.len(), 1, "{:#?}", fake.messages(CHANNEL));
    assert_ne!(first[0].id, m.to_string(), "a new one");
    restart(&mut lane);
    lane.take(live(board(3)));
    lane.apply_live().await;
    let b = boards(&fake);
    assert_eq!(
        (b.len(), b[0].id.as_str()),
        (1, first[0].id.as_str()),
        "found, not made again"
    );
}

/// A recorded V2 board is not a text board: the text board is its own
/// message, and the V2 one is left as it was.
#[tokio::test]
async fn a_recorded_v2_board_is_not_taken_for_the_text_board() {
    let d = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    fake.refuse_pins(true);
    let mut lane = lane(d.path(), &fake);
    lane.take(live(board(1)));
    lane.apply_live().await;
    let v2 = boards(&fake)[0].id.clone();
    restart(&mut lane);
    fake.set_nonce_window_ms(0);
    lane.take(LaneMsg::Live(Op::Upsert {
        key: render::BOARD_KEY.into(),
        content: format!("{} · 1 open", render::BOARD_HEAD),
        buttons: Buttons::Keep,
    }));
    lane.apply_live().await;
    assert_eq!(boards(&fake).len(), 1);
    assert_eq!(boards(&fake)[0].id, v2);
    assert!(
        boards(&fake)[0].content.contains("1 running"),
        "the V2 board untouched"
    );
    assert_eq!(
        fake.messages(CHANNEL).len(),
        2,
        "the text board is a message of its own"
    );
}

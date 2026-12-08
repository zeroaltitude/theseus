//! The slow retry of a failed MCP server (issue 81), on tokio's paused clock, which is the board's
//! fake clock: each wait is the real constant, advanced past in one sleep.
//!
//! - **the waits**: 10 minutes, then 18, then 27 (each plus under a tenth, by the server's name),
//!   never over 30; a retry is one attempt, so a retry that fails leaves the server `failed` at once
//!   and not for another round of three, and the next wait is longer;
//! - **the way back**: a retry that comes up is `ready`; one that comes up and falls over before it
//!   has stayed up is parked again at once; one that stayed up starts the waits again;
//! - **never**: a server that needs a sign-in, a disabled one, one a person restarted (the waits
//!   begin again), or after the daemon stops; and never two starts at once.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use theseus_mcp::fake::Mode;

use super::{board, server_cfg, settle, InProcess};
use crate::config::McpServerConfig;
use crate::fact::mcp::McpRetried;
use crate::mcp::retry::{retry_delay, RETRY_AFTER, RETRY_CAP};
use crate::mcp::{McpBoard, Server, State, CRASH_WINDOW};

async fn advance(d: Duration) {
    tokio::time::sleep(d).await;
    settle().await;
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn connects(c: &InProcess) -> u64 {
    c.connects.load(Ordering::SeqCst)
}

/// End a ready server's connection the way a crashing process does: its fake drops at its next call.
async fn crash(s: &Server) {
    let client = s
        .live()
        .client
        .clone()
        .expect("a ready server has its client");
    let _ = client.call_tool("echo", serde_json::json!({})).await;
    settle().await;
}

/// A server `fake` that crashed to `failed` (1 s, then 5 s, then the third crash), the door still down.
async fn parked() -> (Arc<InProcess>, Arc<McpBoard>, Arc<Server>) {
    parked_in(Mode::Ok).await
}

/// [`parked`], for a fake in `mode` once it is up (`CrashAfter(0)` ends it at its first call).
async fn parked_in(mode: Mode) -> (Arc<InProcess>, Arc<McpBoard>, Arc<Server>) {
    let connect = InProcess::with(&[("fake", mode)]);
    connect.set_down("fake", true);
    let (b, _) = board(&[("fake", server_cfg(&[]))], connect.clone(), |_| None);
    let s = b.server("fake").unwrap().clone();
    b.start();
    settle().await;
    advance(Duration::from_millis(1_010)).await;
    advance(Duration::from_millis(5_100)).await;
    assert_eq!(s.state(), State::Failed);
    assert_eq!(connects(&connect), 3);
    (connect, b, s)
}

/// A retry due `d` after the last failure, which was `already` ago: nothing is tried half a minute
/// before it, and one start is made half a minute after (`then` connections in all). Returns how long
/// ago the failure that retry made was.
async fn retried_at(connect: &InProcess, d: Duration, already: Duration, then: u64) -> Duration {
    advance(d - secs(30) - already).await;
    assert_eq!(connects(connect), then - 1, "too early, at {d:?}");
    advance(secs(60)).await;
    assert_eq!(connects(connect), then, "not tried at {d:?}");
    secs(30)
}

#[test]
fn the_waits_are_ten_to_thirty_minutes_spread_by_name_and_never_over_the_cap() {
    assert_eq!(
        RETRY_AFTER.map(|d| d.as_secs() / 60),
        [10, 18, 27],
        "10 minutes, then 18, then 27"
    );
    assert_eq!(RETRY_CAP, secs(30 * 60));
    for tries in 0..40 {
        let base = RETRY_AFTER[tries.min(RETRY_AFTER.len() - 1)];
        let d = retry_delay("docs", tries);
        assert!(d >= base && d < base + base / 10, "try {tries}: {d:?}");
        assert!(d <= RETRY_CAP, "the cap: {d:?}");
        assert!(d >= secs(10 * 60), "never under ten minutes: {d:?}");
        assert_eq!(d, retry_delay("docs", tries), "the same each time");
    }
    let spread: std::collections::BTreeSet<_> = ["a", "b", "c", "d", "e", "f"]
        .iter()
        .map(|n| retry_delay(n, 0))
        .collect();
    assert!(spread.len() > 1, "servers do not all wake together");
}

#[test]
fn the_back_line_says_which_retry_and_how_many_tools() {
    let said = |tries, tools| {
        McpRetried {
            server: "docs".into(),
            tries,
            tools,
        }
        .words()
    };
    assert_eq!(
        said(1, 5),
        "MCP server docs is back: it came up on its own, at its first retry, with 5 tools."
    );
    assert_eq!(
        said(3, 1),
        "MCP server docs is back: it came up on its own, at retry number 3, with 1 tool."
    );
}

/// The issue's line: a provider-side fix does not wait on anyone typing a command.
#[tokio::test(start_paused = true)]
async fn a_failed_server_is_retried_on_its_own_and_comes_back() {
    let (connect, b, s) = parked().await;
    connect.set_down("fake", false);
    let d = retry_delay("fake", 0);
    advance(d - secs(30)).await;
    assert_eq!(s.state(), State::Failed, "not before its wait");
    assert_eq!(connects(&connect), 3);
    advance(secs(60)).await;
    assert_eq!(connects(&connect), 4, "one start");
    assert_eq!(s.state(), State::Ready);
    assert!(s.status().tools > 0, "its tools are listed");
    assert!(s.status().last_error.is_none());
    // And it stays up: nothing else is tried.
    advance(secs(3_600)).await;
    assert_eq!(connects(&connect), 4);
    assert_eq!(s.state(), State::Ready);
    b.stop();
}

/// A retry is one attempt, never a new round of three (1 s, 5 s): a server still broken is `failed`
/// again at once, and waits longer each time, up to the cap; each wait is kept by the clock.
#[tokio::test(start_paused = true)]
async fn a_retry_that_fails_is_one_attempt_and_the_waits_grow_to_the_cap() {
    let (connect, b, s) = parked().await;
    let (mut then, mut already) = (3, Duration::ZERO);
    for tries in 0..6 {
        then += 1;
        already = retried_at(&connect, retry_delay("fake", tries), already, then).await;
        assert_eq!(
            s.state(),
            State::Failed,
            "failed again at once, try {tries}"
        );
        assert!(s.status().last_error.unwrap().contains("status 3"));
        if tries == 0 {
            // The 1 s and 5 s of a round of three would show here.
            advance(secs(30)).await;
            already += secs(30);
            assert_eq!(connects(&connect), then, "one attempt only");
        }
    }
    let waits: Vec<Duration> = (0..6).map(|i| retry_delay("fake", i)).collect();
    assert!(waits[0] < waits[1] && waits[1] < waits[2]);
    assert!(waits[2..]
        .iter()
        .all(|w| *w >= secs(27 * 60) && *w <= RETRY_CAP));
    b.stop();
}

/// A retry that came up and fell over before it stayed up is parked again at once (no round of
/// three, no connection every second), and the next wait is the longer one. One that stayed up
/// starts the waits again, and a crash then is an ordinary one.
#[tokio::test(start_paused = true)]
async fn a_retry_that_comes_up_is_on_probation_until_it_has_stayed_up() {
    let (connect, b, s) = parked_in(Mode::CrashAfter(0)).await;
    connect.set_down("fake", false);
    retried_at(&connect, retry_delay("fake", 0), Duration::ZERO, 4).await;
    assert_eq!(s.state(), State::Ready);
    // It falls over a minute later.
    connect.set_down("fake", true);
    advance(secs(60)).await;
    crash(&s).await;
    advance(secs(1)).await;
    assert_eq!(s.state(), State::Failed, "parked again at once");
    advance(secs(30)).await;
    assert_eq!(connects(&connect), 4, "no round of 1 s and 5 s");
    // Its next wait is the second one.
    connect.set_down("fake", false);
    let before = retry_delay("fake", 1);
    advance(before - secs(60)).await;
    assert_eq!(connects(&connect), 4);
    advance(secs(120)).await;
    assert_eq!(connects(&connect), 5);
    assert_eq!(s.state(), State::Ready);
    // This one stays up past the window, so a crash is an ordinary one: back in a second.
    advance(CRASH_WINDOW + secs(60)).await;
    crash(&s).await;
    advance(Duration::from_millis(100)).await;
    assert_eq!(s.state(), State::Restarting, "an ordinary crash");
    advance(secs(2)).await;
    assert_eq!(s.state(), State::Ready);
    assert_eq!(connects(&connect), 6);
    b.stop();
}

/// A restart from a person wins at any moment: the server starts at once and the waits begin again.
#[tokio::test(start_paused = true)]
async fn a_restart_from_a_person_starts_it_at_once_and_the_waits_begin_again() {
    let (connect, b, s) = parked().await;
    retried_at(&connect, retry_delay("fake", 0), Duration::ZERO, 4).await;
    assert_eq!(s.state(), State::Failed);
    // A person restarts it mid-wait (still broken): a round of three, then parked.
    assert_eq!(b.restart("fake"), Some(State::Failed));
    advance(Duration::from_millis(500)).await;
    assert_eq!(connects(&connect), 5, "at once");
    advance(secs(10)).await;
    assert_eq!(connects(&connect), 7);
    assert_eq!(s.state(), State::Failed);
    // The wait is the first again (10 to 11 minutes), not the second's (18 and over).
    connect.set_down("fake", false);
    advance(retry_delay("fake", 0) + secs(30)).await;
    assert_eq!(connects(&connect), 8, "the first wait again");
    assert_eq!(s.state(), State::Ready);
    b.stop();
}

/// Never two starts at once: a failed server's retry waits for the board's one permit.
#[tokio::test(start_paused = true)]
async fn two_failed_servers_are_never_retried_together() {
    let connect = InProcess::with(&[("a", Mode::Ok), ("b", Mode::Ok)]);
    connect.set_down("a", true);
    connect.set_down("b", true);
    let (board, _) = board(
        &[("a", server_cfg(&[])), ("b", server_cfg(&[]))],
        connect.clone(),
        |_| None,
    );
    board.start();
    settle().await;
    advance(Duration::from_millis(1_010)).await;
    advance(Duration::from_millis(5_100)).await;
    assert_eq!(connects(&connect), 6);
    // Someone's start is under way: no retry may open a connection beside it.
    let held = board.retry_gate.clone().try_acquire_owned().unwrap();
    advance(secs(40 * 60)).await;
    assert_eq!(connects(&connect), 6, "the permit is held");
    drop(held);
    settle().await;
    advance(Duration::from_millis(10)).await;
    // Both are due; each start gives its permit back as it ends, so both are made, one after the other.
    assert_eq!(connects(&connect), 8);
    assert_eq!(board.retry_gate.available_permits(), 1);
    board.stop();
}

/// A server that needs a sign-in is not retried: nothing helps until a sign-in, which makes a restart.
#[tokio::test(start_paused = true)]
async fn a_server_that_needs_a_sign_in_and_a_disabled_one_are_never_retried() {
    let connect = InProcess::with(&[("off", Mode::Ok)]);
    let signing = McpServerConfig {
        command: vec![],
        url: Some("https://docs.example.invalid/mcp".into()),
        oauth: Some(crate::config::mcp::McpOauth::default()),
        ..server_cfg(&[])
    };
    let off = McpServerConfig {
        enabled: false,
        ..server_cfg(&[])
    };
    let (b, _) = board(&[("docs", signing), ("off", off)], connect.clone(), |_| {
        None
    });
    b.start();
    settle().await;
    advance(secs(10)).await;
    let docs = b.server("docs").unwrap().clone();
    assert_eq!(docs.state(), State::NeedsSignIn);
    advance(secs(24 * 3_600)).await;
    assert_eq!(
        docs.state(),
        State::NeedsSignIn,
        "a day on, still waiting for the sign-in"
    );
    assert_eq!(b.server("off").unwrap().state(), State::Disabled);
    assert_eq!(connects(&connect), 0, "no connection was opened for either");
    b.stop();
}

/// A stopped daemon ends every wait.
#[tokio::test(start_paused = true)]
async fn a_stop_ends_the_wait() {
    let (connect, b, s) = parked().await;
    b.stop();
    connect.set_down("fake", false);
    advance(secs(2 * 3_600)).await;
    assert_eq!(connects(&connect), 3);
    assert_eq!(s.state(), State::Failed);
}

/// Review r1, B1: a server whose sign-in is lost while it is parked is not retried, and it must not
/// keep the board's one retry permit while it waits for a sign-in: another failed server is still
/// retried, with nobody signing in or restarting the first.
#[tokio::test]
async fn a_sign_in_lost_while_parked_does_not_hold_the_retry_permit() {
    use super::oauth::{login, rig_edit};
    use theseus_mcp::oauth::fake::{AuthConfig, FakeAuth};
    // The other server's wait is the longer one, so the signed one's retry comes first.
    let other = (0..50)
        .map(|i| format!("other{i}"))
        .find(|n| retry_delay(n, 0) > retry_delay("docs", 0) + secs(5))
        .unwrap();
    let name = other.clone();
    let r = rig_edit(
        FakeAuth::start(AuthConfig::default()).await,
        crate::config::mcp::McpOauth::default(),
        |_| {},
        move |cfg| {
            cfg.mcp.servers.insert(name, server_cfg(&[]));
        },
    )
    .await;
    let (done, _) = login(&r).await;
    assert!(done.get("error").is_none(), "{done}");
    let docs = r.core.mcp.server("docs").unwrap().clone();
    super::until("docs ready", || docs.state() == State::Ready).await;
    // From here on every connection is refused, by the stand-in; both servers crash to `failed` together.
    let connect = InProcess::with(&[("docs", Mode::Ok), (&other, Mode::Ok)]);
    connect.set_down("docs", true);
    connect.set_down(&other, true);
    r.core.mcp.set_connect(connect.clone());
    tokio::time::pause();
    let o = r.core.mcp.server(&other).unwrap().clone();
    r.core.mcp.restart("docs");
    r.core.mcp.restart(&other);
    for _ in 0..40 {
        advance(secs(1)).await;
        if docs.state() == State::Failed && o.state() == State::Failed {
            break;
        }
    }
    assert_eq!(docs.state(), State::Failed);
    assert_eq!(o.state(), State::Failed);
    // The sign-in is lost while parked (a logout does this before its own restart).
    let signed = r.core.mcp.signed(&docs).expect("a server that signs in");
    let _ = signed.forget().await;
    let before = connects(&connect);
    // docs is due first: nothing to start for it, and it waits for a sign-in.
    advance(retry_delay("docs", 0) + secs(5)).await;
    assert_eq!(docs.state(), State::NeedsSignIn);
    assert_eq!(
        connects(&connect),
        before,
        "no start for a server with no sign-in"
    );
    assert_eq!(
        r.core.mcp.retry_gate.available_permits(),
        1,
        "its permit went back"
    );
    // The other is still retried, on its own.
    advance(retry_delay(&other, 0)).await;
    assert_eq!(
        connects(&connect),
        before + 1,
        "the other server was retried"
    );
    assert_eq!(docs.state(), State::NeedsSignIn);
    r.core.mcp.stop();
}

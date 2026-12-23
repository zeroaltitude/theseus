//! A conversation's spend notices over its trailing window (issue 75;
//! `turn/budget_step.rs`, the kernel's `spend_window.rs`): one when the
//! window's spend passes the limit and one at twice it, none again while it
//! stays in the same band, and one again once that spend has aged out and the
//! window passes the limit anew; each says the window. The turn's result
//! carries the conversation's last 24 hours and window. With no window
//! (`spend_window_hours = 0`), the whole spend, as before.

use std::sync::Arc;

use theseus_kernel::VirtualClock;
use theseus_protocol::{SessionKind, TurnSubmitResult, Usage};

use crate::bus::EventSink;
use crate::provider::{FakeProvider, Scripted};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::turn::TurnRequest;
use crate::{Config, Core};

const PLACE: &str = "dm:6630";
/// Where its posts go.
const TARGET: &str = "discord:dm:6630";
const HOUR: u64 = 3_600_000;

/// A reply billed 2,000 tokens in and 30,000 out: about $0.304 on the
/// template's live profile.
fn billed(n: usize) -> Scripted {
    Scripted::Billed {
        usage: Usage {
            input_tokens: 2_000,
            output_tokens: 30_000,
            ..Usage::default()
        },
        then: Box::new(Scripted::text(&format!("Reply {n}."))),
    }
}

struct Rig {
    core: Arc<Core>,
    clock: Arc<VirtualClock>,
    sid: String,
    _dir: tempfile::TempDir,
}

/// A conversation under a $0.50 limit that notifies, counted over `hours`,
/// on a clock the test moves, with `turns` replies scripted.
fn rig(turns: usize, hours: u64) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Config::example();
    c.server.state_dir = dir.path().to_string_lossy().into_owned();
    c.tools.roots = vec![];
    c.kernel.spend_limit_usd = 0.50;
    c.kernel.spend_window_hours = hours;
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted((0..turns).map(billed).collect()));
    let clock = VirtualClock::new(1_800_000_000_000);
    let core = Core::build_with_clock(crate::rpc::Parts::for_tests(c, fake, store), clock.clone())
        .unwrap();
    let rec = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&rec.session_id, &rec).unwrap();
    core.outbox.bind_place(PLACE, &rec.session_id).unwrap();
    Rig {
        sid: rec.session_id,
        core,
        clock,
        _dir: dir,
    }
}

impl Rig {
    /// One turn of the conversation: one billed reply.
    async fn turn(&self) -> TurnSubmitResult {
        let session: SessionRecord = self.core.store.get_session(&self.sid).unwrap().unwrap();
        let (live, _) = self.core.live_profile();
        let target = self
            .core
            .runner
            .resolve_target(&live, None, None, None)
            .unwrap();
        self.core
            .runner
            .run(TurnRequest {
                prompt: None,
                surface: None,
                session,
                input: Some("once more".into()),
                target,
                sink: EventSink::new(self.core.bus.clone(), &self.sid, None),
                author: "test".into(),
                attachments: vec![],
                arrived: None,
                reply_to: None,
                answer_at: None,
            })
            .await
            .unwrap()
    }

    /// The notices posted to the place, in order.
    fn notices(&self) -> Vec<String> {
        self.core
            .outbox
            .open_for(TARGET)
            .iter()
            .filter(|a| crate::outbox::kind_of(a) == "notice")
            .map(|a| {
                crate::outbox::body_of(a)["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_string()
            })
            .collect()
    }

    fn reached(&self) -> Vec<serde_json::Value> {
        let rows: Vec<(u64, crate::ledger::LedgerRow)> = self.core.store.ledger_tail(5000).unwrap();
        rows.into_iter()
            .filter(|(_, r)| {
                r.kind == "budget.reached" && r.session_id.as_deref() == Some(self.sid.as_str())
            })
            .map(|(_, r)| r.data)
            .collect()
    }
}

/// Over a week: told at $0.50 and at $1.00, nothing in between; a week and a
/// minute later the spend has aged out, the next reply is under the limit and
/// says nothing, and the one after passes it again and is told again.
#[tokio::test]
async fn a_conversation_is_told_once_a_band_and_again_once_its_spend_has_aged_out() {
    let r = rig(8, 168);
    r.turn().await;
    assert!(r.notices().is_empty(), "under the limit");
    r.turn().await;
    assert_eq!(r.notices().len(), 1, "past the limit");
    r.turn().await;
    assert_eq!(r.notices().len(), 1, "the same band says nothing");
    let res = r.turn().await;
    let notices = r.notices();
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert!(
        notices[0].starts_with("💵 This conversation has spent $")
            && notices[0].contains(" in the last 7 days, past its $0.50 limit, and goes on"),
        "{}",
        notices[0]
    );
    assert!(
        notices[1].contains(" in the last 7 days, 2 times its $0.50 limit, and goes on")
            && notices[1].contains("`spend_window_hours`"),
        "{}",
        notices[1]
    );
    let recent = res.recent_spend.expect("a conversation's windows");
    assert_eq!(recent.window_hours, 168);
    assert!(recent.window_usd > 1.0, "{recent:?}");
    assert!(
        (recent.day_usd - recent.window_usd).abs() < 1e-9,
        "{recent:?}"
    );

    r.clock.advance(168 * HOUR + 60_000);
    let res = r.turn().await;
    assert_eq!(r.notices().len(), 2, "under the limit again: nothing");
    let recent = res.recent_spend.unwrap();
    assert!(
        recent.window_usd > 0.2 && recent.window_usd < 0.5,
        "{recent:?}"
    );
    r.turn().await;
    let notices = r.notices();
    assert_eq!(notices.len(), 3, "past it again: told again; {notices:?}");
    assert!(
        notices[2].contains(" in the last 7 days, past its $0.50 limit, and goes on"),
        "{}",
        notices[2]
    );
    let reached = r.reached();
    let multiples: Vec<u64> = reached
        .iter()
        .map(|x| x["multiple"].as_u64().unwrap())
        .collect();
    assert_eq!(multiples, [1, 2, 1], "{reached:?}");
    assert!(
        reached.iter().all(|x| x["window_hours"] == 168),
        "{reached:?}"
    );
}

/// With no window the limit counts the whole spend, as before: the notice's
/// words, a week changes nothing, and the result carries no windows (its
/// footer keeps the session's total).
#[tokio::test]
async fn with_no_window_a_session_is_told_on_its_whole_spend_as_before() {
    let r = rig(3, 0);
    r.turn().await;
    let res = r.turn().await;
    let notices = r.notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].starts_with("💵 This conversation has spent $")
            && notices[0].contains(", past its $0.50 limit, and goes on")
            && !notices[0].contains("in the last"),
        "{}",
        notices[0]
    );
    assert!(res.recent_spend.is_none());
    assert!(res.cost_words().unwrap().contains(" total ("));
    r.clock.advance(168 * HOUR + 60_000);
    r.turn().await;
    assert_eq!(r.notices().len(), 1, "nothing leaves a whole spend");
    assert_eq!(r.reached()[0]["window_hours"], 0);
}

/// Round 1's B3: the spend falls below the limit and rises back past it
/// between two checks (the old spend ages out, then speech is booked before
/// the next turn). The next check sees the least the window held between the
/// checks and tells the band again, once; a turn in the same band says
/// nothing, and the next multiple is told.
#[tokio::test]
async fn a_band_fallen_below_and_regained_between_two_checks_is_told_again() {
    let r = rig(8, 168);
    r.turn().await;
    r.clock.advance(100 * HOUR);
    let res = r.turn().await;
    assert_eq!(r.notices().len(), 1, "past the limit");
    let exec = res.execution_id.clone().unwrap();
    r.clock.advance(68 * HOUR + 60_000);
    r.core
        .kernel
        .book_spend(
            &exec,
            300_000,
            theseus_protocol::LedgerKind::SpeechTranscribed,
            serde_json::json!({}),
        )
        .unwrap();
    r.turn().await;
    assert_eq!(
        r.notices().len(),
        2,
        "the band is told again: {:?}",
        r.notices()
    );
    r.turn().await;
    let multiples: Vec<u64> = r
        .reached()
        .iter()
        .map(|x| x["multiple"].as_u64().unwrap())
        .collect();
    assert_eq!(multiples, [1, 1, 2]);
}

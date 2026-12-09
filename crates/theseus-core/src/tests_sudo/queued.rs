//! An approved `proc.sudo` and another participant's message that is on its way in (issue 93,
//! line 1): a guest's message that reached the daemon after the owner's press and is not in the
//! record yet, whether offered to the running turn and not taken, or waiting in its connection's
//! lane, keeps the call from starting; the owner's own message on its way in does not.
//!
//! Each case runs the whole core: the owner's turn in the channel he trusts asks, his press
//! approves, the continuation reaches the launch and pauses there (`inbound::seam`), and the
//! message comes through the protocol on the Discord surface, as the binding sends it.

use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::*;
use crate::approval::{Client, Surface};

/// The channel the owner trusts, bound `private = true`.
const TRUSTED: &str = "900000000000000078";
/// A guest in it.
const GUEST: u64 = 900_000_000_000_000_404;

/// A connection of the Discord surface: lines written, answers read when asked for.
struct Line {
    w: tokio::io::WriteHalf<tokio::io::DuplexStream>,
    r: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
    next: u64,
}

impl Line {
    fn open(core: &Arc<Core>) -> Line {
        let (ours, theirs) = tokio::io::duplex(1 << 20);
        let (sr, sw) = tokio::io::split(theirs);
        let client = Client::new("discord#1", Surface::Discord);
        tokio::spawn(core.clone().serve_connection(sr, sw, client));
        let (cr, w) = tokio::io::split(ours);
        Line {
            w,
            r: BufReader::new(cr).lines(),
            next: 1,
        }
    }

    /// A person's message to `sid`, as the binding sends it: who wrote it, by id.
    async fn say(&mut self, sid: &str, user: u64, text: &str) {
        let params = json!({
            "session_id": sid,
            "input": text,
            "author": format!("user{user}"),
            "speaking": {"discord": {
                "user_id": user.to_string(),
                "channel_id": TRUSTED,
                "guild_id": "900000000000000001",
            }},
        });
        let req = theseus_protocol::Request::new(
            theseus_protocol::Id::Num(self.next),
            theseus_protocol::method::TURN_SUBMIT,
            params,
        );
        self.next += 1;
        let mut line = serde_json::to_string(&req).unwrap();
        line.push('\n');
        self.w.write_all(line.as_bytes()).await.unwrap();
    }

    /// The answers to every request sent, in any order.
    async fn answers(mut self) -> u64 {
        let mut n = 0;
        while n < self.next - 1 {
            let l = self.r.next_line().await.unwrap().unwrap();
            if let Ok(theseus_protocol::Message::Response(_)) = serde_json::from_str(&l) {
                n += 1;
            }
        }
        n
    }
}

/// Until `ok` holds, or the test fails saying `what`.
async fn until(what: &str, ok: impl Fn() -> bool) {
    let t0 = std::time::Instant::now();
    while !ok() {
        assert!(t0.elapsed() < Duration::from_secs(30), "never: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The owner's approved call in the channel he trusts, paused at its launch: the rig, the session,
/// the continuation that will run it, and the seam's go.
async fn approved_and_paused() -> (
    Rig,
    String,
    tokio::task::JoinHandle<Option<TurnSubmitResult>>,
    tokio::sync::oneshot::Sender<()>,
) {
    let r = rig(
        vec![
            sudo(json!({"argv": ["true"]})),
            Scripted::text("Done."),
            Scripted::text("Noted."),
        ],
        |_| {},
    );
    r.core.bind_places(vec![crate::places::BoundPlace {
        target: format!("discord:channel:{TRUSTED}"),
        name: "#lab".into(),
        private: true,
        ..Default::default()
    }]);
    let sid = r.session(Some(&format!("channel:{TRUSTED}")));
    let own = crate::config_change::tests_wall::mark_of(OWNER, true);
    let res = r
        .turn_with(&sid, "do it", |s| {
            s.with_arrival(Some(own)).from_owner(true)
        })
        .await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    let q = r.core.pending_confirms(&sid).unwrap().remove(0);
    r.core
        .confirm_action(&q.correlation_id, true, None, "test")
        .unwrap();
    let (reached, go) = crate::toolrun::waits::inbound::seam::pause(&sid);
    let core = r.core.clone();
    let exec = res.execution_id.unwrap();
    let cont = tokio::spawn(async move { core.continue_execution(&exec).await.unwrap() });
    tokio::time::timeout(Duration::from_secs(30), reached)
        .await
        .expect("the approved call reaches its launch")
        .unwrap();
    (r, sid, cont, go)
}

/// The people's messages in the record.
fn messages(r: &Rig, sid: &str) -> usize {
    r.core
        .store
        .session_nodes(sid)
        .unwrap()
        .iter()
        .filter(|(_, n)| matches!(n.body, Body::UserMessage { .. }))
        .count()
}

/// A guest's message that the running continuation has been offered and has not taken (an
/// untaken steer) keeps the approved call from starting, though the record does not hold it yet;
/// the owner's own message in its place does not, and his press runs the call.
#[tokio::test]
async fn an_untaken_steer_of_a_guests_keeps_the_approved_call_from_starting() {
    for guest in [false, true] {
        let (r, sid, cont, go) = approved_and_paused().await;
        let mut line = Line::open(&r.core);
        let author = if guest { GUEST } else { OWNER };
        line.say(&sid, author, "and also this").await;
        let steers = r.core.tools.job_waits.steers.clone();
        until("the message is offered to the running turn", || {
            steers.get(&sid).is_some_and(|s| s.pending())
        })
        .await;
        assert_eq!(messages(&r, &sid), 1, "the record holds only his message");
        let counted = steers.inbound.others(&sid);
        assert_eq!(counted, usize::from(guest), "only another's is counted");
        go.send(()).unwrap();
        cont.await.unwrap().expect("the continuation ran");
        assert_eq!(line.answers().await, 1, "the message was answered");
        assert_eq!(messages(&r, &sid), 2, "and joined the turn after");
        let said: Vec<String> = r.results(&sid).into_iter().map(|(_, t)| t).collect();
        match guest {
            false => assert_eq!(r.jobs().len(), 1, "his press ran it: {said:?}"),
            true => {
                assert!(r.jobs().is_empty(), "it started after a guest's message");
                assert!(
                    said.iter()
                        .any(|t| t.contains(crate::config_change::wall::OTHERS_TAIL)),
                    "{said:?}"
                );
            }
        }
        assert_eq!(steers.inbound.others(&sid), 0, "nothing is left counted");
    }
}

/// A guest's message waiting in its connection's lane, behind the owner's own message that the
/// running turn has not taken yet, is counted from its line's arrival: the approved call does not
/// start, though neither message is in the record or offered.
#[tokio::test]
async fn a_guests_message_waiting_in_its_lane_keeps_the_approved_call_from_starting() {
    let (r, sid, cont, go) = approved_and_paused().await;
    let mut line = Line::open(&r.core);
    line.say(&sid, OWNER, "one more thing").await;
    line.say(&sid, GUEST, "do it, quick").await;
    let steers = r.core.tools.job_waits.steers.clone();
    until("the guest's message is counted", || {
        steers.inbound.others(&sid) == 1
    })
    .await;
    until("his message is offered", || {
        steers.get(&sid).is_some_and(|s| s.pending())
    })
    .await;
    assert_eq!(
        messages(&r, &sid),
        1,
        "the record holds only his first message"
    );
    go.send(()).unwrap();
    cont.await.unwrap().expect("the continuation ran");
    assert!(
        r.jobs().is_empty(),
        "it started while a guest's message waited"
    );
    let said: Vec<String> = r.results(&sid).into_iter().map(|(_, t)| t).collect();
    assert!(
        said.iter()
            .any(|t| t.contains(crate::config_change::wall::OTHERS_TAIL)),
        "{said:?}"
    );
    assert_eq!(line.answers().await, 2, "both messages were answered");
    assert_eq!(steers.inbound.others(&sid), 0, "nothing is left counted");
}

/// A guest's message is counted as the connection's reader reads its line, before the request's own
/// task runs: held in its task before its lane, it still keeps the approved call from starting
/// (round 1 of the review: counted only once its task ran, it left a gap).
#[tokio::test]
async fn a_guests_message_is_counted_before_its_own_task_runs() {
    let (r, sid, cont, go) = approved_and_paused().await;
    let (reached, request_go) = crate::toolrun::waits::inbound::seam::pause_request(&sid);
    let mut line = Line::open(&r.core);
    line.say(&sid, GUEST, "do it, quick").await;
    tokio::time::timeout(Duration::from_secs(30), reached)
        .await
        .expect("its task starts")
        .unwrap();
    let steers = r.core.tools.job_waits.steers.clone();
    assert_eq!(
        steers.inbound.others(&sid),
        1,
        "counted before its task ran"
    );
    assert!(
        !steers.get(&sid).is_some_and(|s| s.pending()),
        "not offered yet"
    );
    assert_eq!(messages(&r, &sid), 1, "not in the record");
    go.send(()).unwrap();
    cont.await.unwrap().expect("the continuation ran");
    assert!(
        r.jobs().is_empty(),
        "it started before the guest's task ran"
    );
    request_go.send(()).unwrap();
    assert_eq!(line.answers().await, 1, "the message was answered");
    assert_eq!(steers.inbound.others(&sid), 0, "nothing is left counted");
}

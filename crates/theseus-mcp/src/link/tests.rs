//! The line between two servers (374), over streams in memory: who is let in, what two owners see, and both ends asking on one
//! connection.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair, PqdsaKeyPair, ML_DSA_87_SIGNING};
use serde_json::json;

use super::*;

fn id_of(a: &[u8], b: &[u8]) -> [u8; 32] {
    Sha256::digest([a, b].concat()).into()
}

struct Keys(Arc<Ed25519KeyPair>, Arc<PqdsaKeyPair>);

impl Keys {
    fn new() -> Self {
        Self(
            Arc::new(Ed25519KeyPair::generate().unwrap()),
            Arc::new(PqdsaKeyPair::generate(&ML_DSA_87_SIGNING).unwrap()),
        )
    }

    fn me(&self, name: &str) -> Me {
        let (ed, pq) = (self.0.clone(), self.1.clone());
        let public = [ed.public_key().as_ref(), pq.public_key().as_ref()].map(<[u8]>::to_vec);
        let sign: [Sign; 2] = [
            Arc::new(move |b| Some(ed.sign(b).as_ref().to_vec())),
            Arc::new(move |b| {
                let mut s = vec![0; ML_DSA_87_SIGNING.signature_len()];
                pq.sign(b, &mut s).ok().map(|_| s)
            }),
        ];
        Me::new(name, [&public[0], &public[1]], sign, id_of).unwrap()
    }
}

fn me(name: &str) -> Me {
    Keys::new().me(name)
}

fn pipe() -> (Box<dyn Stream>, Box<dyn Stream>) {
    let (a, b) = tokio::io::duplex(1 << 16);
    (Box::new(a), Box::new(b))
}

/// `a` asks `b` to pair, as far as both owners' questions.
async fn asked(a: &Me, b: &Me) -> (Pairing, Pairing) {
    let (x, y) = pipe();
    let (at_a, at_b) = tokio::join!(a.ask_to_pair(x, |_| true), async {
        let (line, peer) = b.take(y).await?;
        b.hear(line, peer).await
    });
    (at_a.unwrap(), at_b.unwrap())
}

async fn paired(a: &Me, b: &Me) -> (Line, Line) {
    let (mut at_a, at_b) = asked(a, b).await;
    let (a, b) = tokio::join!(
        async {
            at_a.their_yes().await?;
            at_a.last_yes().await
        },
        at_b.first_yes()
    );
    (a.unwrap(), b.unwrap())
}

fn known(p: &Peer) -> ([u8; 32], [u8; 32]) {
    (p.id, p.key)
}

/// What the other end sends may be any JSON: one that has no result is an error here, and ends nothing.
#[tokio::test]
async fn an_answer_of_any_form_ends_nothing() {
    let (a, b) = (me("Lantern"), me("Halcyon"));
    let (x, y) = paired(&a, &b).await;
    let odd: Serve = Arc::new(|_, m: Value| {
        let all = [
            json!([1]),
            json!(7),
            json!("result"),
            json!(true),
            json!(null),
            json!({"id": 1}),
        ];
        let n = m["params"]["n"].as_u64().unwrap_or(0) as usize;
        Box::pin(async move { (200, all[n].clone()) })
    });
    let none = || Arc::new(AtomicUsize::new(0));
    let (x, y) = tokio::join!(Link::begin(x, serve("a", none())), Link::begin(y, odd));
    let (x, _y) = (x.unwrap(), y.unwrap());
    for n in 0..6 {
        let why = x.ask("m", &json!({"n": n})).await.unwrap_err().to_string();
        assert!(why.contains("does not read"), "{n}: {why}");
    }
    assert!(x.is_up());
}

/// Answers with its own name, what it was asked, and how often it was.
fn serve(name: &'static str, calls: Arc<AtomicUsize>) -> Serve {
    Arc::new(move |_, m: Value| {
        let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
        Box::pin(async move {
            if let Some(ms) = m["params"]["ms"].as_u64() {
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
            let said = json!({"by": name, "heard": m["params"]["text"], "n": n,
                "version": m["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"]});
            (
                200,
                json!({"jsonrpc": "2.0", "id": m["id"], "result": said}),
            )
        })
    })
}

async fn linked(a: Line, b: Line) -> (Link, Link) {
    let none = || Arc::new(AtomicUsize::new(0));
    let (a, b) = tokio::join!(
        Link::begin(a, serve("a", none())),
        Link::begin(b, serve("b", none()))
    );
    (a.unwrap(), b.unwrap())
}

#[tokio::test]
async fn both_owners_see_one_code_and_then_both_ends_ask() {
    let (a, b) = (me("Lantern"), me("Halcyon"));
    let (at_a, at_b) = asked(&a, &b).await;
    assert_eq!(at_a.code, at_b.code);
    assert_eq!(at_a.code.len(), 7, "{}", at_a.code);
    assert_eq!((at_a.peer.name.as_str(), at_a.peer.id), ("Halcyon", b.id()));
    assert_eq!((at_b.peer.name.as_str(), at_b.peer.id), ("Lantern", a.id()));
    assert_eq!(at_b.peer.kind, Kind::Asks);
    // Another time it is another code, though the keys are the same.
    assert_ne!(asked(&a, &b).await.0.code, at_a.code);

    let (x, y) = paired(&a, &b).await;
    let (x, y) = linked(x, y).await;
    assert!(x.opened && !y.opened);
    for (from, by) in [(&x, "b"), (&y, "a")] {
        let r = from
            .ask("tools/call", &json!({"name": "ask", "text": "hm"}))
            .await;
        let r = r.unwrap();
        assert_eq!((&r["by"], &r["heard"]), (&json!(by), &json!("hm")));
        assert_eq!(r["version"], "2026-07-28");
    }
    // Many at once, both ways.
    let p = json!({"ms": 30});
    let all = (0..12).flat_map(|_| [x.ask("m", &p), y.ask("m", &p)]);
    let all = futures_util::future::join_all(all).await;
    assert!(all.iter().all(Result::is_ok), "{all:?}");
    // One end closes: the other hears of it.
    x.close();
    tokio::time::timeout(Duration::from_secs(5), y.ended())
        .await
        .unwrap();
    assert!(!y.is_up() && y.ask("m", &json!({})).await.is_err());
}

/// Paired once, the two know each other again; a stranger, half an identity, and another server at the address do not pass.
#[tokio::test]
async fn only_whole_known_identities_pass() {
    let (keys, other) = (Keys::new(), Keys::new());
    let (a, b) = (me("Lantern"), keys.me("Halcyon"));
    let (at_a, at_b) = asked(&a, &b).await;
    let (theirs, ours) = (known(&at_a.peer), known(&at_b.peer));

    let open = |to: Me, expect: ([u8; 32], [u8; 32])| {
        let a = &a;
        async move {
            let (x, y) = pipe();
            tokio::join!(a.open(x, expect.0, expect.1), async {
                let (line, peer) = to.take(y).await?;
                assert_eq!((known(&peer), peer.kind), (ours, Kind::Known));
                to.let_in(line).await
            })
        }
    };
    let (x, y) = open(keys.me("Halcyon"), theirs).await;
    let (x, y) = linked(x.unwrap().0, y.unwrap()).await;
    assert_eq!(x.ask("m", &json!({"text": 1})).await.unwrap()["heard"], 1);
    drop(y);

    let (x, y) = open(other.me("Halcyon"), theirs).await;
    assert!(matches!(x, Err(End::OtherKey)) && y.is_err());
    // The right ML-DSA key with another Ed25519 one: TLS stands, and it is somebody else.
    let half = Keys(other.0.clone(), keys.1.clone());
    let (x, _) = open(half.me("Halcyon"), theirs).await;
    assert!(matches!(x, Err(End::OtherKey)), "{:?}", x.err());

    // One that is not known is told so, in one word.
    let (x, y) = pipe();
    let (x, ()) = tokio::join!(a.open(x, theirs.0, theirs.1), async {
        let (line, _) = b.take(y).await.unwrap();
        line.refuse(Said::Unknown).await;
    });
    assert!(matches!(x, Err(End::Refused(Said::Unknown))));
}

/// Somebody between the two has a line with each, with keys of its own. The codes differ, and passing on the seal does not help it.
#[tokio::test]
async fn somebody_in_between_shows_two_codes() {
    let (a, b, m) = (me("Lantern"), me("Halcyon"), Keys::new());
    for _ in 0..3 {
        let (at_a, _) = asked(&a, &m.me("Halcyon")).await;
        let (_, at_b) = asked(&m.me("Lantern"), &b).await;
        assert_ne!(at_a.code, at_b.code);
    }
}

/// The number that is shown must be the one that was sealed.
#[tokio::test]
async fn a_seal_that_does_not_fit_ends_it() {
    let (a, b) = (me("Lantern"), me("Halcyon"));
    let (x, y) = pipe();
    let (at_a, at_b) = tokio::join!(a.ask_to_pair(x, |_| true), async {
        let (mut line, _) = b.take(y).await?;
        line.say(Said::Asked).await?;
        line.send(&b, Kind::Asks, seal(&[1; 32], &b.id)).await?;
        line.io.read_exact(&mut [0; 32]).await?;
        // It has seen the other's number, and would like another one of its own now.
        line.io.write_all(&[2; 32]).await?;
        line.io.flush().await.map_err(End::from)
    });
    at_b.unwrap();
    assert!(at_a.is_err_and(|e| e.to_string().contains("seal")));
}

/// What one end signed on one connection is worth nothing on another, nor sent back to it.
#[tokio::test]
async fn a_frame_holds_on_its_own_connection_and_end_alone() {
    let (a, b) = (me("Lantern"), me("Halcyon"));
    let ((mut x1, mut y1), (mut x2, mut y2)) = tokio::join!(tls(&a, &b), tls(&a, &b));
    x1.send(&a, Kind::Known, [0; 32]).await.unwrap();
    let mut frame = [0; FRAME];
    y1.io.read_exact(&mut frame).await.unwrap();
    x2.io.write_all(&frame).await.unwrap();
    x2.io.flush().await.unwrap();
    assert!(y2.peer(&b).await.is_err());
    // Back to the one who made it.
    y1.io.write_all(&frame).await.unwrap();
    y1.io.flush().await.unwrap();
    assert!(x1.peer(&a).await.is_err());
}

async fn tls(a: &Me, b: &Me) -> (Line, Line) {
    let (x, y) = pipe();
    let (x, y) = tokio::join!(a.tls(x, true, None), b.tls(y, false, None));
    (x.unwrap(), y.unwrap())
}

/// A no of either owner, and an end that goes away at any moment, leave both without a line.
#[tokio::test]
async fn a_no_or_a_break_ends_it_for_both() {
    let (a, b) = (me("Lantern"), me("Halcyon"));
    let (mut at_a, at_b) = asked(&a, &b).await;
    at_b.no().await;
    assert!(matches!(
        at_a.their_yes().await,
        Err(End::Refused(Said::No))
    ));

    let (mut at_a, at_b) = asked(&a, &b).await;
    let (_, at_b) = tokio::join!(
        async {
            at_a.their_yes().await.unwrap();
            at_a.no().await;
        },
        at_b.first_yes()
    );
    assert!(matches!(at_b, Err(End::Refused(Said::No))));

    let (at_a, mut at_b) = asked(&a, &b).await;
    drop(at_a);
    assert!(matches!(at_b.gone().await, End::Broke(_)));

    let (mut at_a, at_b) = asked(&a, &b).await;
    drop(at_b);
    assert!(at_a.their_yes().await.is_err());
    assert!(at_a.last_yes().await.is_err());
}

/// What a stranger sends first is of one size, and noise is no frame.
#[tokio::test]
async fn noise_and_silence_get_nowhere() {
    let b = me("Halcyon");
    let (mut x, y) = pipe();
    let (_, r) = tokio::join!(
        async {
            let _ = x.write_all(&[7; 4096]).await;
            let mut heard = Vec::new();
            let _ = x.read_to_end(&mut heard).await;
        },
        b.take(y)
    );
    assert!(r.is_err());
    let (_still, y) = pipe();
    assert!(tokio::time::timeout(Duration::from_millis(200), b.take(y))
        .await
        .is_err());
}

/// What runs on a line that is used no more comes to its end; then the line closes. And a question has a size.
#[tokio::test]
async fn a_retired_line_ends_after_what_runs_on_it() {
    let (x, y) = paired(&me("Lantern"), &me("Halcyon")).await;
    let (x, y) = linked(x, y).await;
    let big = json!({"text": "a".repeat(ASK_MAX + (8 << 10))});
    assert!(x.ask("m", &big).await.is_err());
    assert!(x.is_up());
    let slow = json!({"ms": 400, "text": "slow"});
    let (r, ()) = tokio::join!(x.ask("m", &slow), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!((x.busy(), y.busy()), (1, 1));
        y.retire();
    });
    assert_eq!(r.unwrap()["heard"], "slow");
    tokio::time::timeout(Duration::from_secs(5), x.ended())
        .await
        .unwrap();
}

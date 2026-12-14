//! `theseus init`'s pairing (issue 121), through the stand-in for Discord's gateway and REST: only the person who sends
//! the code in a direct message pairs; a server channel's message with the code, a bot's, and a wrong code do not;
//! too many wrong codes stop it.

use std::time::Duration;

use theseus_sim::fake_discord::{FakeDiscord, Typed, APP_ID, BOT_ID};

use super::{folded, new_code, pair, Bot, Pairing, TRIES};

/// Invented people.
const ANA: u64 = 900_000_000_000_000_101;
const BEN: u64 = 900_000_000_000_000_202;
const LAB: u64 = 900_000_000_000_000_010;

fn dm<'a>(user: u64, name: &'a str, content: &'a str) -> Typed<'a> {
    Typed {
        user,
        name,
        channel: None,
        content,
        file: None,
    }
}

/// The pairing in a task of its own, and a signal once the bot is ready.
fn start(
    fake: &FakeDiscord,
    url: String,
    code: String,
) -> (
    tokio::task::JoinHandle<anyhow::Result<super::Paired>>,
    tokio::sync::oneshot::Receiver<Bot>,
) {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let rest = fake.addr.clone();
    let task = tokio::spawn(async move {
        let mut tx = Some(tx);
        let mut ready = move |b: &Bot| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(b.clone());
            }
        };
        pair(Pairing {
            token: "fake-bot-token",
            code: &code,
            wait: Duration::from_secs(20),
            gateway_proxy: Some(&url),
            rest_proxy: Some(&rest),
            ready: &mut ready,
        })
        .await
    });
    (task, rx)
}

#[test]
fn a_code_reads_aloud_and_compares_without_spaces_dashes_or_case() {
    let c = new_code().unwrap();
    assert_eq!(c.len(), 9);
    assert_eq!(&c[4..5], "-");
    assert!(
        c.chars()
            .all(|ch| ch == '-' || super::ALPHABET.contains(&(ch as u8))),
        "{c}"
    );
    assert_ne!(new_code().unwrap(), c, "two codes differ");
    assert_eq!(folded(" abcd-efgh "), "ABCDEFGH");
    assert_eq!(folded("ABCD EFGH"), "ABCDEFGH");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_person_who_sends_the_code_in_a_dm_pairs() {
    let fake = FakeDiscord::start();
    let url = fake.serve_gateway("127.0.0.1:0").unwrap();
    let code = "QRST-WXYZ".to_string();
    let (task, ready) = start(&fake, url, code.clone());
    let bot = tokio::time::timeout(Duration::from_secs(20), ready)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((bot.id, bot.application), (BOT_ID, APP_ID));
    assert!(bot.invite_url().contains(&format!("client_id={APP_ID}")));
    // The code said in a server channel is not a pairing, nor is a bot's DM.
    fake.say(&Typed {
        user: BEN,
        name: "ben",
        channel: Some(LAB),
        content: &code,
        file: None,
    })
    .unwrap();
    fake.say_bot(&dm(BEN, "ben", &code), None).unwrap();
    // A wrong code in a DM is answered, and binds nobody.
    fake.say(&dm(BEN, "ben", "AAAA-BBBB")).unwrap();
    // The person holding the code, typed loosely.
    fake.say(&dm(ANA, "ana", " qrst wxyz ")).unwrap();
    let paired = tokio::time::timeout(Duration::from_secs(20), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!((paired.user, paired.channel), (ANA, ANA + 1));
    assert_eq!(paired.name, "ana");
    let posted = |c: u64| {
        fake.messages(c)
            .into_iter()
            .map(|m| m.content)
            .collect::<Vec<_>>()
    };
    let to_ben = posted(BEN + 1);
    assert!(
        to_ben.iter().any(|m| m.starts_with("That is not the code")),
        "{to_ben:?}"
    );
    assert!(
        !to_ben.iter().any(|m| m.starts_with("Paired")),
        "{to_ben:?}"
    );
    let to_ana = posted(ANA + 1);
    assert!(
        to_ana.iter().any(|m| m.starts_with("Paired: you are")),
        "{to_ana:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn too_many_wrong_codes_stop_the_pairing() {
    let fake = FakeDiscord::start();
    let url = fake.serve_gateway("127.0.0.1:0").unwrap();
    let (task, ready) = start(&fake, url, "QRST-WXYZ".into());
    tokio::time::timeout(Duration::from_secs(20), ready)
        .await
        .unwrap()
        .unwrap();
    for i in 0..TRIES {
        fake.say(&dm(BEN, "ben", &format!("GUESS-{i}"))).unwrap();
    }
    let err = tokio::time::timeout(Duration::from_secs(20), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(format!("{err:#}").contains("were not the code"), "{err:#}");
}

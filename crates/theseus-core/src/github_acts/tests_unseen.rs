//! GitHub answers "Could not resolve to a node" both for an id that is wrong and for one the token
//! may not see. Passed on as it came, the two read alike, and a caller tried the same real thread
//! ids again and again on a repository its token could not reach. An act that meets the answer
//! asks for the repository and says which it was, and that calling again will not help.

use std::sync::Arc;
use std::time::Instant;

use serde_json::json;

use super::fake::Fake;
use super::tool::Kind;
use super::Acts;

const TOKEN: &str = "ghtok-unseen-3c1a-planted";
/// Listed in `[github.acts] repos`, and seen by the token: the fake holds its pull request 12.
const SEEN: &str = "example/repo";
/// Listed too, but the fake holds nothing of it: to the token it does not exist.
const UNSEEN: &str = "example/private";

async fn acts() -> (Fake, Arc<Acts>) {
    let gh = Fake::start().await;
    gh.pr(SEEN, 12, "octo-bot");
    gh.thread(SEEN, 12, "PRRT_a");
    let mut cfg = crate::Config::example();
    cfg.github.acts.repos = vec![SEEN.into(), UNSEEN.into()];
    cfg.github.acts.endpoint = Some(gh.url.clone());
    let name = cfg.github.token_secret.clone();
    let board = crate::secrets::SecretBoard::new([name.clone()], Instant::now());
    board.publish(
        [(name, Ok(crate::secrets::Secret::new(TOKEN.to_string())))]
            .into_iter()
            .collect(),
        "test",
    );
    let scrub = Arc::new(crate::scrub::Scrubber::from_board(board.clone()));
    let acts = super::build(&cfg, &board, &scrub, true).unwrap();
    (gh, acts)
}

fn reply(repo: &str, pr: u64, thread: &str) -> serde_json::Value {
    json!({"repo": repo, "pr": pr, "thread": thread, "body": "Fixed in the next push."})
}

/// A real thread on a repository the token cannot see: the failure names the token and the
/// repository, says calling again will not help, and nothing is posted.
#[tokio::test]
async fn a_repository_the_token_cannot_see_is_named_as_the_cause() {
    let (gh, acts) = acts().await;
    let err = acts
        .act(Kind::Reply, &reply(UNSEEN, 16, "PRRT_kwDODatjhM7CJMAm"))
        .await
        .unwrap_err();
    let m = &err.message;
    assert!(m.contains("cannot see example/private"), "{m}");
    assert!(m.contains("token"), "{m}");
    assert!(m.contains("calling again"), "{m}");
    assert!(m.contains("Nothing was sent"), "{m}");
    assert_eq!(err.meta["outcome_unknown"], json!(false));
    assert!(!m.contains(TOKEN), "{m}");
    let st = gh.st();
    assert!(
        !st.bodies
            .iter()
            .any(|b| b.contains("addPullRequestReviewThreadReply")),
        "no reply was sent"
    );
}

/// A wrong id on a repository the token sees: the failure says the id is wrong and to read the
/// pull request's threads again, and does not blame the token.
#[tokio::test]
async fn a_wrong_id_on_a_seen_repository_is_named_as_the_cause() {
    let (_gh, acts) = acts().await;
    let err = acts
        .act(Kind::Reply, &reply(SEEN, 12, "PRRT_gone"))
        .await
        .unwrap_err();
    let m = &err.message;
    assert!(m.contains("GitHub knows no node PRRT_gone"), "{m}");
    assert!(m.contains("the id is wrong"), "{m}");
    assert!(!m.contains("cannot see"), "{m}");
    // The thread it does know still takes a reply.
    let ok = acts.act(Kind::Reply, &reply(SEEN, 12, "PRRT_a")).await;
    assert!(ok.is_ok(), "{:?}", ok.err().map(|e| e.message));
}

/// Deleting a comment on a repository the token cannot see says the same.
#[tokio::test]
async fn a_delete_on_a_repository_the_token_cannot_see_names_the_token() {
    let (_gh, acts) = acts().await;
    let err = acts
        .act(
            Kind::Delete,
            &json!({"repo": UNSEEN, "pr": 16, "comment": "IC_kwDOx"}),
        )
        .await
        .unwrap_err();
    assert!(
        err.message.contains("cannot see example/private"),
        "{}",
        err.message
    );
}

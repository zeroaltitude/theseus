//! The 1Password service-account token is substituted on the way out (issue 116, line 3).
//!
//! Until this, the exits knew only the values of the `[secrets]` entries, and the token the
//! daemon was given is none of them: a turn that read the token file and put its text in a model
//! request, or a Discord message, sent it as written. Planted: `hold_token` made a no-op, the
//! request below carries the token and the first assertion reds.

use std::time::Instant;

use super::{hold_token, Secret, SecretBoard, OP_TOKEN_HANDLE};
use crate::exits::Exits;
use crate::provider::ProviderRequest;

const TOKEN: &str = "ops_invented-service-token-4c1d9e7a";

#[test]
fn the_service_token_is_substituted_in_what_leaves() {
    let board = SecretBoard::new([], Instant::now());
    hold_token(&board, &Secret::new(TOKEN.into()));
    let exits = Exits::new(board.clone(), true);
    let req = ProviderRequest::simple("claude-sonnet-5-5", 64, &format!("the file says {TOKEN}"));
    let (sent, found) = exits.request(&req);
    let sent = serde_json::to_string(&sent.expect("a substituted copy").messages).unwrap();
    assert!(!sent.contains(TOKEN), "{sent}");
    assert_eq!(found.names(), [OP_TOKEN_HANDLE]);
    let line = format!("token: {TOKEN}");
    let (text, found) = exits.text(&line);
    assert!(!text.contains(TOKEN), "{text}");
    assert_eq!(found.count(), 1);
    // An empty token (a reader with no vault) is not held.
    let none = SecretBoard::new([], Instant::now());
    hold_token(&none, &Secret::new(String::new()));
    assert!(none.ready_names().is_empty());
}

//! The 1Password service-account token is substituted on the way out (issue 116, line 3).
//!
//! Until this, the exits knew only the values of the `[secrets]` entries, and the token the
//! daemon was given is none of them: a turn that read the token file and put its text in a model
//! request, or a Discord message, sent it as written. Planted: `hold_token` made a no-op, the
//! request below carries the token and the first assertion reds.

use std::time::Instant;

use super::{
    hold_token, hold_token_file, Secret, SecretBoard, OP_TOKEN_FILE_HANDLE, OP_TOKEN_HANDLE,
};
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

/// The environment's token wins over the file's, and the file may hold another: a call may read
/// the file, so its value is held as well and substituted on the way out (review r1, B3). The same
/// value in both is held once.
#[test]
fn a_token_file_holding_another_token_is_substituted_too() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("op-token");
    std::fs::write(&file, "ops_the-files-own-token-8b2f0c\n").unwrap();
    // World-readable: the reader would refuse it as its token, and a call can still read it
    // (review r2), so it is held all the same.
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    let board = SecretBoard::new([], Instant::now());
    let env = Secret::new(TOKEN.into());
    hold_token(&board, &env);
    hold_token_file(&board, &file, &env);
    assert_eq!(board.ready_names(), [OP_TOKEN_HANDLE, OP_TOKEN_FILE_HANDLE]);
    let (text, _) = Exits::new(board, true).text("ops_the-files-own-token-8b2f0c");
    assert!(!text.contains("ops_the-files-own-token-8b2f0c"), "{text}");
    let same = SecretBoard::new([], Instant::now());
    let file_value = Secret::new("ops_the-files-own-token-8b2f0c".into());
    hold_token(&same, &file_value);
    hold_token_file(&same, &file, &file_value);
    assert_eq!(same.ready_names(), [OP_TOKEN_HANDLE]);
}

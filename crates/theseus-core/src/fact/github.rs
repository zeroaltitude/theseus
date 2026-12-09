//! The typed GitHub acts' facts (issue 92): `github.acted`, one row per act that went through,
//! with the inverse call that undoes it; and `github.granted`, the owner's press of a grant.
//! Never the token.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;

use super::Fact;

/// An act that went through (`github_acts::run`'s row, which rides in the result's meta and is
/// recorded with the result).
pub struct GithubActed<'a> {
    pub row: &'a Value,
}

impl Fact for GithubActed<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::GithubActed);

    fn row(&self) -> Value {
        self.row.clone()
    }
}

/// The `github.acted` row an act's result carries; nothing for any other tool's.
pub fn of_result(rec: &super::Rec<'_>, meta: &Value) {
    if let Some(row) = meta.get("github_acted") {
        rec.record(&GithubActed { row });
    }
}

/// The owner pressed a grant: the session it holds for, the repository, the pull requests'
/// author, until when, and who pressed.
pub struct GithubGranted<'a> {
    pub session: &'a str,
    pub repo: &'a str,
    pub author: &'a str,
    pub until_ms: u64,
    pub by: &'a str,
}

impl Fact for GithubGranted<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::GithubGranted);

    fn row(&self) -> Value {
        json!({
            "session": self.session,
            "repo": self.repo,
            "author": self.author,
            "until_ms": self.until_ms,
            "by": self.by,
        })
    }
}

//! `look.work`'s `digest` part: what finished, failed, was answered, was cancelled or woke on the work board since a
//! time, as `theseus digest` words it (`work.digest`, `Core::work_digest_for`: the daemon's one reader, which the
//! command, the terminal UI, the cockpit and Discord read too). It is named, not in the default set, because a
//! window older than the board's notice ring is read from the ledger.
//!
//! **A look and no more.** This part reads `since` (24 hours when it is not given) and never sets "where the owner
//! last looked": that is `work.look`, which `theseus digest` calls after it prints and this part does not.
//!
//! **Whose words.** A line carries a task's title, a report's first line, a question's words: another conversation's
//! words, so each line is given as `Reader::words` gives them (clipped, marked as data, its conversation's flags
//! taken on when that conversation is marked), and the read is made as a connection that reads no private text
//! (`Surface::Unnamed`), whose titles pass the secrets' scrubber. What waits for an answer is the `needs_you`
//! part's: the digest gives only the count on the board.

use std::fmt::Write;
use std::sync::Arc;

use theseus_protocol::{digest_more, digest_summary, WorkDigestParams};

use super::reader::Reader;
use super::tasks::OTHERS;
use super::{Ask, DIGEST_DEFAULT, DIGEST_MAX};
use crate::approval::Surface;
use crate::Core;

/// The line's time and date as people read them on the daemon's clock.
fn at(ms: u64) -> String {
    crate::wake::local(ms).full()
}

/// The digest since `ask.since` (a day when none), written as lines.
pub(super) async fn digest(core: &Arc<Core>, r: &Reader<'_>, ask: &Ask) -> String {
    let now = theseus_protocol::now_unix_ms();
    let since = ask.since.as_deref().unwrap_or(DIGEST_DEFAULT);
    let Ok(since_ms) = crate::look::since_ms(since, now) else {
        return "Digest: `since` could not be read.\n".into();
    };
    let params = WorkDigestParams {
        since_ms: Some(since_ms),
        ..Default::default()
    };
    // Never the owner's look: no `since_look`, no `work.look` after.
    let got = core.work_digest_sourced(params, Surface::Unnamed).await;
    let Ok((res, sources)) = got else {
        return "Digest: it could not be read just now.\n".into();
    };
    // A folded line keeps no member's identity, and a graph title may be another conversation's retitle: so every
    // conversation whose words any line may carry is given (its flags, when it is marked, are taken on).
    for s in &sources {
        r.give(s);
    }
    let header = digest_summary(&res.lines, since_ms, &at)
        .unwrap_or_else(|| format!("◆ nothing since {}", at(since_ms)));
    let mut out = format!("Digest since {}. {OTHERS}:\n{header}\n", at(since_ms));
    let skip = res.lines.len().saturating_sub(DIGEST_MAX);
    if skip > 0 {
        let _ = writeln!(
            out,
            "… and {skip} earlier lines not listed here: ask for a later `since`"
        );
    }
    for l in res.lines.iter().skip(skip) {
        // The words of the conversation the line happened under, or the task's own.
        let session = l.work.session_id.as_deref().unwrap_or(&l.work.id);
        let _ = writeln!(out, "- {} {}", at(l.at_ms), r.words(session, &l.words, 400));
    }
    if let Some(m) = digest_more(&res, &at) {
        let _ = writeln!(out, "{}", super::clip(&m, 300, r.cuts));
    }
    out.extend(
        res.promises
            .and_then(|p| p.line())
            .map(|l| format!("{l}\n")),
    );
    out.extend(
        res.flagged
            .as_ref()
            .and_then(theseus_protocol::DigestFlagged::line)
            .map(|l| format!("{l}\n")),
    );
    let n = &res.now;
    let _ = writeln!(
        out,
        "On the board now: {} of {} need the owner, {} working, {} failed",
        n.needs_you, n.total, n.working, n.failed
    );
    if res.from_ledger {
        out.push_str("(read from the ledger: the live record does not reach back that far)\n");
    }
    out
}

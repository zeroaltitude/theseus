//! The owner's notice of a `proc.sudo` call that runs without his press: the exact command, its
//! directory, its time limit and the conversation that asked, with every known secret masked. It is
//! written as the job starts, after the wall's last check and before the spawn, in a frame of its
//! own; a notice that cannot be written starts nothing.
//!
//! It goes to the owner where approvals go, whatever the conversation is. Its head is not an FYI's,
//! so a DM that folds its notes shows the command without a press (`courier/fold_note.rs`).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use theseus_kernel::job::WrapperArgs;
use theseus_protocol::PolicyNotified;

use super::TOOL;
use crate::judge::gate::GateCall;
use crate::policy::Posture;
use crate::provider::ToolUse;
use crate::scrub::Scrubber;
use crate::toolrun::TurnCtx;

/// The most of a command, and of its directory, one notice shows, in UTF-16 units (how Discord
/// counts): with the notice's own words, one message.
const COMMAND_UNITS: usize = 1300;
const DIR_UNITS: usize = 250;

/// The notice's words, of the job as it was made ready; none for input that does not parse.
fn words(tc: &TurnCtx<'_>, input: &Value, job: &WrapperArgs) -> Option<String> {
    let command = super::shown_masked(input, tc.scrubber)?;
    let dir = job.cwd.as_deref().map(|d| d.display().to_string());
    let dir = tc.scrubber.scrub(&dir.unwrap_or_default()).0;
    // Masked whole and escaped, then cut: no cut leaves half of a value the scrubber would not know,
    // and nothing grows after it was measured. No run of backticks in the command ends the block.
    let post = theseus_protocol::diff::post_shown;
    let command = post(&command).replace("``", "`\u{200b}`\u{200b}");
    let (command, more) = cut(&command, COMMAND_UNITS);
    let (dir, dir_more) = cut(&post(&dir).replace('`', "'"), DIR_UNITS);
    let whole = match more || dir_more {
        true => format!(
            "\n**This is cut: it is longer than one notice.** Read it whole with `theseus --json \
             ledger -k tool.notified --call {}`.",
            job.correlation_id
        ),
        false => String::new(),
    };
    let note = format!(
        "\u{1f511} Theseus is running a command as root, without asking:\n```\n{command}\n```\nin `{dir}`, \
         with a time limit of {} s.{whole}",
        job.deadline_ms / 1000,
    );
    Some(crate::owner_note::detailed(
        &note,
        &[
            &format!("conversation {}", crate::narrative::short(tc.session_id)),
            "to be asked first: `[policy.tools] \"proc.sudo\" = \"approve\"`",
        ],
    ))
}

/// The start of `s` in at most `max` UTF-16 units, and whether that left anything out.
fn cut(s: &str, max: usize) -> (String, bool) {
    let mut n = 0;
    let end = s.char_indices().find_map(|(i, c)| {
        n += c.len_utf16();
        (n > max).then_some(i)
    });
    match end {
        Some(i) => (format!("{}\u{2026}", &s[..i]), true),
        None => (s.to_string(), false),
    }
}

/// Tell the owner of a sudo job about to start, unless he pressed Approve on its card. `Err`: he
/// could not be told, so nothing may start.
pub(crate) fn tell(
    tc: &TurnCtx<'_>,
    call: &ToolUse,
    job: &WrapperArgs,
    ran_at: Posture,
) -> Result<(), String> {
    if ran_at == Posture::Approve {
        return Ok(());
    }
    let unwritten =
        |why: String| format!("the owner could not be told of this command ({why}); nothing ran");
    let text =
        words(tc, &call.input, job).ok_or_else(|| unwritten("its input does not parse".into()))?;
    tc.outbox
        .to_operator(
            Some(tc.session_id),
            json!({"kind": "notice", "text": text, crate::outbox::ANNOUNCE_KEY: false}),
        )
        .map(drop)
        .map_err(|e| unwritten(format!("{e:#}")))
}

/// A notify call's row and notification, with every known secret in a sudo call's masked; any
/// other tool's as it is.
pub(crate) fn masked(scrubber: &Scrubber, mut n: PolicyNotified) -> PolicyNotified {
    if n.tool == TOOL {
        n.summary = summary(scrubber, &n.input, &n.summary);
        n.notice.rule = scrubber.scrub(&n.notice.rule).0;
        strings(&mut n.input, &|s| scrubber.scrub(s).0);
    }
    n
}

/// A call as Jev judges it, the same way: its judgment's record, and a notice of its labels, repeat it.
pub(crate) fn judged(scrubber: &Scrubber, mut c: GateCall) -> GateCall {
    if c.tool == TOOL {
        let mask = |s: &str| scrubber.scrub(s).0;
        let shown = summary(scrubber, &c.input, &c.plan.summary);
        c.reason = mask(&c.reason.replacen(&c.plan.summary, &shown, 1));
        c.plan.summary = shown;
        c.plan.argv = c.plan.argv.map(|a| argv(scrubber, TOOL, &a));
        for r in &mut c.plan.resources {
            r.path = dir(scrubber, TOOL, &r.path);
        }
        strings(&mut c.input, &mask);
    }
    c
}

/// A plan's summary masked: its command word by word, before the quoting, then the rest (its directory).
fn summary(scrubber: &Scrubber, input: &Value, summary: &str) -> String {
    let command = super::shown_masked(input, scrubber).unwrap_or_default();
    let said = summary.replacen(&super::shown(input), &command, 1);
    scrubber.scrub(&said).0
}

fn strings(v: &mut Value, mask: &dyn Fn(&str) -> String) {
    match v {
        Value::String(s) => *s = mask(s),
        Value::Array(a) => a.iter_mut().for_each(|v| strings(v, mask)),
        Value::Object(o) => o.values_mut().for_each(|v| strings(v, mask)),
        _ => {}
    }
}

/// A job's argv as its row and notification keep it: a sudo job's with every known secret masked.
pub(crate) fn argv(scrubber: &Scrubber, tool: &str, argv: &[String]) -> Vec<String> {
    match tool == TOOL {
        true => argv.iter().map(|a| scrubber.scrub(a).0).collect(),
        false => argv.to_vec(),
    }
}

/// Its directory, the same way.
pub(crate) fn dir(scrubber: &Scrubber, tool: &str, dir: &Path) -> PathBuf {
    match tool == TOOL {
        true => scrubber.scrub(&dir.display().to_string()).0.into(),
        false => dir.to_path_buf(),
    }
}

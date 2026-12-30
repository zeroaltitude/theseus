//! The owner's notice of a `proc.sudo` call that runs without his press: the exact command, its
//! directory, its time limit and the conversation that asked, with every known secret masked. It is
//! written as the job starts, after the wall's last check and before the spawn, in a frame of its
//! own; a notice that cannot be written starts nothing.
//!
//! It goes to the owner where approvals go, whatever the conversation is. Its head is not an FYI's,
//! so a DM that folds its notes shows the command without a press (`courier/fold_note.rs`).

use serde_json::{json, Value};
use theseus_protocol::PolicyNotified;

use super::TOOL;
use crate::policy::Posture;
use crate::provider::ToolUse;
use crate::scrub::Scrubber;
use crate::toolrun::{ToolRuntime, TurnCtx};

/// The most of a command, and of its directory, one notice shows, in UTF-16 units (how Discord
/// counts): with the notice's own words, one message.
const COMMAND_UNITS: usize = 1300;
const DIR_UNITS: usize = 250;

/// The notice's words; none for input that does not parse.
fn words(tc: &TurnCtx<'_>, input: &Value, ctx: &theseus_tools::ToolCtx) -> Option<String> {
    let (command, dir, secs) = super::parts(input, ctx)?;
    // Masked whole, then cut, so no cut leaves half of a value the scrubber would not know.
    let shown = |s: &str, max| {
        let masked = tc.scrubber.scrub(s).0;
        cut(&theseus_protocol::diff::post_shown(&masked), max)
    };
    let ((command, more), (dir, dir_more)) =
        (shown(&command, COMMAND_UNITS), shown(&dir, DIR_UNITS));
    let whole = match more || dir_more {
        true => format!(
            "\n**This is cut: it is longer than one notice.** Read it whole with `theseus --json \
             ledger -k tool.notified -s {}`.",
            tc.session_id
        ),
        false => String::new(),
    };
    let note = format!(
        "\u{1f511} Theseus is running a command as root, without asking:\n```\n{}\n```\nin `{}`, with \
         a time limit of {secs} s.{whole}",
        // No run of backticks in the command ends the block.
        command.replace("``", "`\u{200b}`\u{200b}"),
        dir.replace('`', "'"),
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
    rt: &ToolRuntime,
    tc: &TurnCtx<'_>,
    call: &ToolUse,
    ran_at: Posture,
) -> Result<(), String> {
    if ran_at == Posture::Approve {
        return Ok(());
    }
    let unwritten =
        |why: String| format!("the owner could not be told of this command ({why}); nothing ran");
    let text = words(tc, &call.input, &rt.ctx_in(tc))
        .ok_or_else(|| unwritten("its input does not parse".into()))?;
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
        n.summary = scrubber.scrub(&n.summary).0;
        strings(&mut n.input, &|s| scrubber.scrub(s).0);
    }
    n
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

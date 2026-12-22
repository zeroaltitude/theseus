//! When an act on a Rex pane is told instead of asked (issue 138): the owner's own `[policy.tools]`
//! line, and the floor no line lifts.
//!
//! **The default is the card.** `rex.open`, `rex.type` and `rex.key` wait for the owner's own press
//! on every call ([`super::tools::asks`], after every layer of the gate) unless his own
//! `[policy.tools]` line for that tool says `notify`. Only that line is read, from the settings the
//! daemon started with ([`line`]), never the decision the gate's layers made: a grant, a routine's
//! run, a mode, a standing record, a judgment or `[policy] enforcement` cannot reach it. A "should
//! have asked" tightening of the tool is the owner's own word too, and a stricter one wins. The
//! settings refuse any other line for these tools but `approve` (`config::rex`).
//!
//! **Told.** With `notify`, the act runs without a card and the owner is told at once, in the place
//! the card would have gone: a notice with the card's own words ([`notice`]: the exact text, every
//! unseen character written out, the command shell-quoted, the pane by its id and its names, the
//! server by its name and address, and where a new pane goes), posted before `rex` runs; in a
//! session with no place of its own (the terminal, the web UI), the same words as a
//! `policy.notified` of its own (`by: rex`) and its `tool.notified` row, written before `rex` runs
//! (`tools::tell`); and the gate's `notify` row and notice, as for any tool at `notify`.
//!
//! **The floor** ([`floor`], and the notice's size where the runtime applies it,
//! `toolrun/owner_runs.rs`): the act asks, whatever the line says, while
//! 1. the session carries the `injection` label (`ContentFlags::frozen`): something in it was judged
//!    an attempt to steer Theseus, and the owner has not removed the label;
//! 2. the session holds outside text with no content verdict ([`unjudged`]): an item (a tool's
//!    result, a page, a search, another person's message, a report: `content::item_text`, the owner's
//!    own words left out), anywhere in the conversation, whose content ask failed, was refused, could
//!    not be built, was read only in part, or ran in shadow; or that has no verdict at all, whatever
//!    newer items say: queued or being judged, a check a restart lost (the judge's queue is in memory,
//!    and nothing asks again for an item it dropped), one that arrived while content judgment was off,
//!    or one from before items kept their verdicts (issue 44). A newer verdict never speaks for an
//!    older item (the review of round 1): such a conversation asks for every act, and a new one is
//!    clean;
//! 3. the notice could not show all of it in one message ([`NOTICE_UNITS`]): the card shows long
//!    words whole, in parts, and a notice does not.
//!
//! It is asked again where a told act runs (`tools::run`), and a floor that holds then refuses the
//! call: nothing is sent, and the next call asks.

use crate::content::ItemKind;
use crate::item_labels::ItemLabels;
use crate::policy::{Decision, Notice, Posture, Tightened, ToolPolicy};
use crate::store::Store;

/// The most a notice may take, in UTF-16 units (how Discord counts): one message, less room for
/// its heading. An act whose notice would be longer asks, and its card shows it whole.
pub const NOTICE_UNITS: usize = 1900;

/// What the owner's own settings say of an act: the card, or told (with the setting's words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// No line, `approve`, or a tightening that asks: every call waits for his press.
    Asks,
    /// `notify`: `[policy.tools] "rex.type" = "notify"`.
    Told(String),
}

/// The owner's own line for `tool` in `[policy.tools]`, and a "should have asked" tightening of it:
/// told only when the line says `notify` and no tightening asks. Nothing else is read.
pub fn line(policy: &ToolPolicy, tightened: Option<Tightened<'_>>, tool: &str) -> Line {
    if !super::is_act(tool) || policy.tools.get(tool) != Some(&Posture::Notify) {
        return Line::Asks;
    }
    if tightened.is_some_and(|t| t.posture > Posture::Notify) {
        return Line::Asks;
    }
    Line::Told(format!("[policy.tools] \"{tool}\" = \"notify\""))
}

/// Why the floor keeps an act on its card, or none: the injection label, then outside text with no
/// verdict.
pub fn floor(store: &Store, session: &str) -> Option<String> {
    if crate::content_wait::flags_of(store, session).is_some_and(|f| f.frozen()) {
        return Some(
            "this conversation carries the injection label: something in it was judged an attempt to steer \
             Theseus, and the label has not been removed"
                .into(),
        );
    }
    unjudged(store, session)
}

/// What an item's record says of its content ask.
enum Verdict {
    /// Answered whole, and not in shadow.
    Judged,
    /// Asked, and no whole answer came: why.
    Failed(String),
    /// Not asked yet (or only a source that needs no model wrote it).
    Waiting,
}

fn verdict(rec: Option<&ItemLabels>) -> Verdict {
    match rec.and_then(|r| r.asked.as_ref()) {
        None => Verdict::Waiting,
        Some(a) if a.outcome == "answered" && !a.truncated => Verdict::Judged,
        Some(a) if a.truncated => Verdict::Failed("it was read only in part".into()),
        Some(a) if a.outcome == "shadow" => {
            Verdict::Failed("the content check ran in shadow, where it raises nothing".into())
        }
        Some(a) => Verdict::Failed(format!("its content check {}", a.outcome)),
    }
}

/// Whether a message node is the owner's own words: its record says so, or, with none yet, a
/// person's message whose mark is not another participant's. The owner's words are not outside text.
fn owners_own(store: &Store, n: &crate::stub::Stub, rec: Option<&ItemLabels>) -> bool {
    if let Some(r) = rec {
        return r.kind == ItemKind::OperatorMessage;
    }
    n.kind == crate::stub::Kind::UserMessage
        && n.origin == crate::node::Origin::Operator
        && match crate::exchange::mark(store, &n.id) {
            Ok(m) => !m.is_some_and(|m| crate::exchange::other_mark(&m)),
            Err(_) => false,
        }
}

/// Why the session's outside text is not all judged, or none (the floor's second condition). Read
/// from the newest node back: every outside item must have a whole verdict; a failed ask, or no
/// verdict at all, anywhere holds, whatever newer items say. A history that cannot be read holds.
pub fn unjudged(store: &Store, session: &str) -> Option<String> {
    let Ok(nodes) = store.transcript(session) else {
        return Some("this conversation's history could not be read".into());
    };
    for (_, n) in nodes.iter().rev() {
        if !matches!(
            n.kind,
            crate::stub::Kind::UserMessage | crate::stub::Kind::ToolResult
        ) {
            continue;
        }
        if crate::content::item_text(n).is_none() {
            continue;
        }
        let Ok(rec) = crate::item_labels::read(store, &n.id) else {
            return Some("an item's content record could not be read".into());
        };
        if owners_own(store, n, rec.as_ref()) {
            continue;
        }
        let what = match (&rec, &n.body) {
            (Some(r), _) => r.source.clone(),
            (None, crate::node::Body::ToolResult { tool, .. }) => tool.clone(),
            (None, _) => "a message".to_string(),
        };
        match verdict(rec.as_ref()) {
            Verdict::Judged => {}
            Verdict::Failed(why) => {
                return Some(format!(
                    "this conversation holds outside text that was never judged whole ({}: {why})",
                    super::one_line(&what, 80)
                ))
            }
            // No verdict, newer ones or not: queued, lost at a restart, or never asked.
            Verdict::Waiting => {
                return Some(format!(
                    "this conversation holds outside text still waiting for its content check ({}), or one \
                     whose check was lost or never asked: no newer verdict speaks for it",
                    super::one_line(&what, 80)
                ))
            }
        }
    }
    None
}

/// The decision for an act after [`super::tools::asks`] made it `approve`: told when the owner's line
/// says `notify` and no floor holds; else `d`, with the floor's reason when the line said `notify`.
pub fn decide(
    line: &Line,
    held: Option<String>,
    tool: &str,
    summary: &str,
    d: Decision,
) -> Decision {
    let Line::Told(setting) = line else {
        return d;
    };
    if let Some(why) = held {
        return Decision {
            reason: format!(
                "{summary}: {tool} — approve (the owner's {setting} line tells instead of asking, but not \
                 now: {why})"
            ),
            ..d
        };
    }
    let reason = format!("{tool} — notify ({setting})");
    Decision {
        posture: Posture::Notify,
        notify: Some(Notice {
            kind: "notify".into(),
            setting: setting.clone(),
            rule: reason.clone(),
        }),
        reason: format!("{summary}: {reason}"),
        floor: false,
        granted: None,
        outside: d.outside,
        own_text: d.own_text,
    }
}

/// One line as a chat shows it, every run Discord would act on broken by a zero-width space, as a
/// card's quoted words are (`theseus-discord`'s `render::post`): no mention, no code block, no
/// spoiler, no masked link.
fn quoted(line: &str) -> String {
    const BREAK: char = '\u{200b}';
    let mut out = String::from("> ");
    let mut prev = None;
    for c in line.chars() {
        if matches!(
            (prev, c),
            (Some('`'), '`') | (Some('|'), '|') | (Some(']'), '(')
        ) {
            out.push(BREAK);
        }
        out.push(c);
        if c == '@' {
            out.push(BREAK);
        }
        prev = Some(c);
    }
    if line.is_empty() {
        out.push(BREAK);
    }
    out
}

/// The notice a told act posts: a head saying it ran unasked and why, then the card's own words
/// (`words`, as [`super::tools::told_words`] draws them), each line quoted.
pub fn notice(tool: &str, words: &str) -> String {
    let body: Vec<String> = theseus_protocol::diff::post_shown(words)
        .split('\n')
        .map(quoted)
        .collect();
    format!(
        "Done without asking, as your `[policy.tools] \"{tool}\" = \"notify\"` says (no card for it while \
         this conversation is clean):\n{}",
        body.join("\n")
    )
}

/// Whether a notice fits one message.
pub fn fits(notice: &str) -> bool {
    notice.encode_utf16().count() <= NOTICE_UNITS
}

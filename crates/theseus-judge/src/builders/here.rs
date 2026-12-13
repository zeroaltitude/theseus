//! HERE and EVERYWHERE in the judges' inbound state (issue 101, part 2; the owner, 2026-12-11 10:29: "we want
//! the jev to see the current focus as weighted higher"). The model's own context has had this shape since
//! 2026-11-24 (`docs/design/context-point-of-view.md`, "The shape of a turn's context"): HERE is this place's
//! own conversation, EVERYWHERE is every other place's newest, each labelled with its place. The judges read a
//! session's old transcript instead, unlabelled, so a reply 39 days old in one place, or the opener of the
//! very turn being judged, could stand as "the last reply" (`docs/design/judge-focus.md`).
//!
//! - **here**: the place's newest exchanges before the message, oldest first, at most [`HERE_EXCHANGES`],
//!   each with its age in minutes, who opened it (`operator` or `another person`: a shared place's person is
//!   never named, as `author` is not) and both sides, each side clipped short. The newest of them is also
//!   `previous_human_message` and `last_reply`, in full: those fields come from HERE alone now, so a place's
//!   first message has none, and the state says so (`here = "none: …"`) rather than borrowing another
//!   place's. A place whose exchanges could not be read says that instead (`here = "unread: …"`).
//! - **everywhere**: the newest exchanges of OTHER places, at most [`EVERYWHERE_LINES`], oldest first, each
//!   with its place, its age and who opened it, the words clipped and the place's one-line `did` summary when
//!   there is one. Background only; the route pack's words say so. It rides the route slice ALONE: the
//!   shared inbound state is also `onto`'s, which files the session by what the message is about, and
//!   `split`'s, and neither should read another place's subject as this message's; `classify` and
//!   `directive` judge the message against this conversation, which is `here`.
//!
//! **The trim order** (the state's cap holds whatever the inputs): `everywhere` has the lowest priority, so it
//! shrinks first (its oldest line first) and then goes; `here` comes next (its oldest exchange first); only
//! then the message's own fields. Both are left out of a state built without them ([`HereInput`] absent and
//! `everywhere` empty), so a stored state from before is byte for byte what it was.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{share, Clipper, InboundInput};
use crate::state::StateBuilder;

/// The most exchanges of the place the state shows.
pub const HERE_EXCHANGES: usize = 6;
/// The most lines from other places the state shows.
pub const EVERYWHERE_LINES: usize = 3;
/// One side of a HERE exchange in the state: about 60 tokens.
pub const HERE_SIDE_CHARS: usize = 240;
/// A line's words from another place: about 50 tokens.
pub const ELSEWHERE_CHARS: usize = 200;
/// Another place's one-line summary: about 30 tokens.
pub const DID_CHARS: usize = 120;
/// HERE's share of the state's cap, in percent.
pub const HERE_SHARE: u64 = 30;
/// EVERYWHERE's share of the state's cap, in percent.
pub const EVERYWHERE_SHARE: u64 = 10;
/// HERE's priority: below every field of the message's own (the lowest of those is 5), above EVERYWHERE.
pub const HERE_PRIORITY: u8 = 3;
/// EVERYWHERE's priority: the lowest in the state, so it is trimmed first.
pub const EVERYWHERE_PRIORITY: u8 = 2;

/// What the state says when the place has no earlier exchange.
pub const HERE_NONE: &str = "none: this is the first message in this place";
/// What the state says when the place's exchanges could not be read.
pub const HERE_UNREAD: &str = "unread: this place's earlier exchanges could not be read";

/// The place's own conversation before the message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HereInput {
    /// Oldest first; the core passes at most [`HERE_EXCHANGES`].
    #[serde(default)]
    pub lines: Vec<HereLine>,
    /// The place's exchanges could not be read: `lines` is empty for that reason, not because there are none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
}

/// One exchange of the place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HereLine {
    pub minutes_ago: u64,
    /// `operator`, or `another person`.
    pub who: String,
    #[serde(default)]
    pub said: String,
    /// Theseus's reply; absent while unanswered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

/// One exchange of another place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElsewhereLine {
    /// The place's key, as the model's own EVERYWHERE block heads it (`discord:channel:…`, `local:/srv/app`).
    pub place: String,
    pub minutes_ago: u64,
    pub who: String,
    #[serde(default)]
    pub said: String,
    /// The exchange's one-line summary, when the ladder wrote one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub did: Option<String>,
}

/// Each shown line's focus mark (issue 115), when the route slice carries marks: `marks` is aligned with all of the
/// input's lines, and `shown_from` is the first line shown.
fn mark(v: &mut Value, marks: Option<&[bool]>, at: usize) {
    if let Some(m) = marks.and_then(|m| m.get(at)) {
        v["focus"] = json!(if *m {
            super::IN_FOCUS
        } else {
            super::BACKGROUND
        });
    }
}

/// `here`'s field: a list of the place's exchanges, or a sentence saying why there are none. `marks` (the route
/// slice's, issue 115) marks each shown exchange in focus or background.
pub(super) fn here(
    b: &mut StateBuilder,
    c: &Clipper,
    cap: u64,
    i: &InboundInput,
    marks: Option<&[bool]>,
) {
    let Some(h) = &i.here else {
        return;
    };
    if h.lines.is_empty() {
        b.scalar("here", if h.unread { HERE_UNREAD } else { HERE_NONE });
        return;
    }
    let from = h.lines.len().saturating_sub(HERE_EXCHANGES);
    let lines = &h.lines[from..];
    let items: Vec<Value> = lines
        .iter()
        .enumerate()
        .map(|(n, l)| {
            let mut v = json!({
                "minutes_ago": l.minutes_ago,
                "who": c.clip(&l.who, 40),
                "said": c.clip(&l.said, HERE_SIDE_CHARS),
            });
            if let Some(r) = &l.reply {
                v["reply"] = json!(c.clip(r, HERE_SIDE_CHARS));
            }
            mark(&mut v, marks, from + n);
            v
        })
        .collect();
    b.list_after(
        "here",
        HERE_PRIORITY,
        share(cap, HERE_SHARE),
        items,
        h.lines.len() - lines.len(),
    )
    .cut_if("here", c.cut());
}

/// `everywhere`'s field: the other places' newest lines, oldest first; nothing when there are none. `marks` as
/// [`here`]'s.
pub(super) fn everywhere(
    b: &mut StateBuilder,
    c: &Clipper,
    cap: u64,
    i: &InboundInput,
    marks: Option<&[bool]>,
) {
    if i.everywhere.is_empty() {
        return;
    }
    let from = i.everywhere.len().saturating_sub(EVERYWHERE_LINES);
    let lines = &i.everywhere[from..];
    let items: Vec<Value> = lines
        .iter()
        .enumerate()
        .map(|(n, l)| {
            let mut v = json!({
                "place": c.clip(&l.place, 80),
                "minutes_ago": l.minutes_ago,
                "who": c.clip(&l.who, 40),
                "said": c.clip(&l.said, ELSEWHERE_CHARS),
            });
            if let Some(d) = &l.did {
                v["did"] = json!(c.clip(d, DID_CHARS));
            }
            mark(&mut v, marks, from + n);
            v
        })
        .collect();
    b.list_after(
        "everywhere",
        EVERYWHERE_PRIORITY,
        share(cap, EVERYWHERE_SHARE),
        items,
        i.everywhere.len() - lines.len(),
    )
    .cut_if("everywhere", c.cut());
}

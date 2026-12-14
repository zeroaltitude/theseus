//! The hint (issue 123): a self-made tool's one line where its steps are done
//! by hand. Written before it was measured; `tests_hint.rs` holds the invented
//! cases it was measured on.
//!
//! **The rule.**
//! 1. Off unless `[self.mint] hint` is on. With it off, or with no minted tool
//!    live, nothing is read and nothing is computed for a call.
//! 2. **The candidates** are the live minted tools (a flow or an extension the
//!    `"self"` principal loaded) whose mint record still holds the motif they
//!    were made from, with a seed of at least [`LEAD`] calls. A tool not
//!    offered in the turn's place (the place rule and its ceiling, and for a
//!    flow its repositories and kinds of place) is no candidate there.
//! 3. **The trail** is the shapes (`rsi::mine::shape`, the miner's own
//!    normalizer, so a call is read exactly as the motif was) of the session's
//!    calls that ran, in order, the last [`TRAIL`]. A shape the miner never
//!    mines (an authored call, one that faces outward or spends) cuts it, as it
//!    cuts a miner's stretch; so does a call of a minted tool itself.
//! 4. **A match** is the trail ending in the seed's first [`LEAD`] shapes, by
//!    their text exactly: the steps the tool does in one call, begun by hand.
//! 5. **Where it goes.** On the result of the call that completes the match,
//!    after the output and past its cap, in the meta key the typed acts' line
//!    rides under (`call_groups::hint::META`), so the content pack never reads
//!    it as outside text.
//! 6. **At most once per tool per session**, across restarts: the first match
//!    writes a META key for the session and the tool ([`once_key`]); a later
//!    match in that session gets nothing.
//! 7. **The words** are fixed, Theseus's own ([`line`]). The only parts that
//!    vary are the tool's wire name, a name the mint validated, and the seed's
//!    count of steps. Nothing comes from a result, a page or any other outside
//!    text, and nothing from the motif but that count.

use std::collections::VecDeque;

/// How many of the seed's first shapes a trail must end in.
pub const LEAD: usize = 2;
/// How many shapes a session's trail keeps.
pub const TRAIL: usize = 16;

/// A candidate: a live minted tool and the shapes its motif was seeded by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    /// What the model calls: `flow__<name>`, or an extension's tool.
    pub wire: String,
    /// The canonical name the place rule and the once-key read.
    pub canonical: String,
    /// The seed's shape texts, in order.
    pub seed: Vec<String>,
}

/// One session's trail of shape texts.
#[derive(Debug, Default, Clone)]
pub struct Trail(VecDeque<String>);

impl Trail {
    /// A call's shapes, in order: `None` for a shape that cuts the trail.
    pub fn push(&mut self, shapes: impl IntoIterator<Item = Option<String>>) {
        for s in shapes {
            match s {
                Some(s) => {
                    if self.0.len() == TRAIL {
                        self.0.pop_front();
                    }
                    self.0.push_back(s);
                }
                None => self.0.clear(),
            }
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Whether the trail ends in `lead`.
    fn ends_in(&self, lead: &[String]) -> bool {
        lead.len() <= self.0.len()
            && self
                .0
                .iter()
                .rev()
                .zip(lead.iter().rev())
                .all(|(a, b)| a == b)
    }
}

/// The first candidate whose seed's first [`LEAD`] shapes the trail ends in,
/// of those `offered` says are offered here (asked only of a match).
pub fn matched<'a>(
    live: &'a [Live],
    trail: &Trail,
    offered: impl Fn(&Live) -> bool,
) -> Option<&'a Live> {
    live.iter()
        .filter(|l| l.seed.len() >= LEAD && trail.ends_in(&l.seed[..LEAD]))
        .find(|l| offered(l))
}

/// Whether the session has had no hint for the tool, marking it had: true
/// once per session and tool, whatever restarts between ([`once_key`]). A
/// store that cannot be read or written says false: no line rather than two.
pub fn first_time(store: &crate::store::Store, session: &str, canonical: &str) -> bool {
    let key = once_key(session, canonical);
    match store.get_meta::<bool>(&key) {
        Ok(None) => store.put_meta(&key, &true).is_ok(),
        _ => false,
    }
}

/// A call's shapes as the trail reads them, by the miner's own normalizer:
/// `None` for one the miner never mines, which cuts the trail.
pub fn shapes_of(
    tool: &str,
    input: &serde_json::Value,
    root: Option<String>,
) -> Vec<Option<String>> {
    use crate::rsi::mine::shape::{never_mined, normalize, Where};
    normalize(tool, input, &Where { root })
        .into_iter()
        .map(|n| (!never_mined(&n) && !n.shape.authored).then_some(n.shape.text))
        .collect()
}

/// The line, in Theseus's own words.
pub fn line(wire: &str, steps: usize) -> String {
    format!(
        "[theseus, not the program: the self-made tool {wire} does these steps and the rest in one call \
         ({steps} steps). Next time call {wire}.]"
    )
}

/// The META key that says a session had its one hint for a tool.
pub fn once_key(session: &str, canonical: &str) -> String {
    format!("mint.hint.{session}.{canonical}")
}

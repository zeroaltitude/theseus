//! What a turn wrote before it called its tools, in the chat (issue 153;
//! `theseus_protocol::planning` has the rule).
//!
//! The chat prints into the terminal's own scrollback, where a line once
//! printed can be neither opened nor closed. So a loop that calls tools prints
//! its words dim, on one row: whole when they fit, else their beginning and
//! `/planning`, which prints the last turn's planning whole, under it. When
//! the turn ends, any of those words its result does not call planning are
//! printed as the reply they were: a turn's last words though a tool came
//! after them, a question's own, and all of a turn that failed or was stopped.

use theseus_protocol::planning::Planned;
use theseus_protocol::{ModelDelta, NodeInfo, SessionHistoryResult};

use super::state::{Chat, Effect};
use super::style::Sty;

/// What the chat keeps of planning.
#[derive(Default)]
pub(super) struct Planning {
    /// The running turn's loops that called tools, and their words.
    live: Vec<(u32, String)>,
    /// The last turn's that had any, whole, for `/planning`.
    last: Vec<String>,
    /// The turn `last` was read back from, in a replay.
    of: Option<String>,
}

impl Planning {
    /// A turn began.
    pub(super) fn begin(&mut self) {
        self.live.clear();
    }
}

impl Chat {
    /// A loop answered: its words, or its planning (`plans`).
    pub(super) fn loop_answered(&mut self, d: ModelDelta) {
        if d.text.trim().is_empty() {
            return;
        }
        match d.plans {
            true => self.plans(d.loop_index, &d.text),
            false => self.say_reply(&d.text),
        }
        self.answered_text.insert(d.turn_id);
    }

    /// A loop's words, before the tools it calls.
    fn plans(&mut self, loop_index: u32, words: &str) {
        self.planning.live.push((loop_index, words.to_string()));
        self.planning_row(words);
    }

    /// Planning's one row.
    fn planning_row(&mut self, words: &str) {
        const MORE: &str = "… · /planning";
        let room = usize::from(self.width).saturating_sub(3);
        let words = words.trim();
        let first = words.lines().next().unwrap_or("").trim_end();
        let row = if first.len() == words.len() && first.chars().count() <= room {
            first.to_string()
        } else {
            let keep = room.saturating_sub(MORE.chars().count());
            let cut: String = first.chars().take(keep).collect();
            format!("{cut}{MORE}")
        };
        self.say_plain(Sty::Dim, &format!("· {row}"));
    }

    /// The turn ended: what it printed as planning and its result does not
    /// call so is printed as the reply it was. The rest is what `/planning`
    /// shows.
    pub(super) fn say_unplanned(&mut self, planned: Option<&Planned>) {
        let mut kept = Vec::new();
        for (i, words) in std::mem::take(&mut self.planning.live) {
            if planned.is_some_and(|p| p.loops.contains(&i)) {
                kept.push(words);
            } else {
                self.say_reply(&words);
            }
        }
        if !kept.is_empty() {
            self.planning.last = kept;
            self.planning.of = None;
        }
    }

    /// Stored nodes, oldest first, as the transcript shows them: those of
    /// `h` from its `from`th that `new` takes, a turn's planning, as its end
    /// said it, on its one row.
    pub(super) fn node_lines(
        &mut self,
        h: &SessionHistoryResult,
        from: usize,
        new: impl Fn(&NodeInfo) -> bool,
    ) {
        for n in h.nodes[from..].iter().filter(|n| new(n)) {
            if !h.planning.contains(&n.node_id) {
                self.node_line(n);
                continue;
            }
            self.node_shown(n);
            if self.planning.of != n.turn_id {
                self.planning.of.clone_from(&n.turn_id);
                self.planning.last.clear();
            }
            self.planning.last.push(n.text.clone());
            self.planning_row(&n.text);
        }
    }

    /// `/planning`: the running turn's words so far, else the last turn's that
    /// had any.
    pub(super) fn show_planning(&mut self) -> Vec<Effect> {
        let live = self.planning.live.iter().map(|(_, w)| w.clone());
        let mut words: Vec<String> = live.collect();
        if words.is_empty() {
            words.clone_from(&self.planning.last);
        }
        if words.is_empty() {
            self.flash("no planning yet: a turn's words before its tools show here");
            return Vec::new();
        }
        self.gap();
        self.say_plain(Sty::Dim, "planning");
        for w in words {
            self.say_reply(&w);
            self.gap();
        }
        Vec::new()
    }
}

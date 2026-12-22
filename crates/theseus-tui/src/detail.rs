//! The detail pane's text (design `stage2` §2.9): the focused session's
//! history (`session.history`), then its events as they come (`session.watch`),
//! as lines with the CLI's words and tags (`theseus_client::render`). The
//! reply streams into its open line, as the CLI's printer lays it out; every
//! other line is whole.

use std::collections::HashMap;

use theseus_client::render::{self, Show, Tag};
use theseus_protocol::cite::{mark_into, Citation};
use theseus_protocol::modes::{PlanItem, SessionMode};
use theseus_protocol::planning::{of_nodes, Planned};
use theseus_protocol::{Event, NodeInfo, SessionHistoryResult};

use crate::styled;

/// The most lines the pane keeps; the oldest go first.
const KEPT: usize = 5_000;

/// What the pane shows of a session's events: the reply and each turn's
/// start and end; the thinking stays out, as `theseus watch` leaves it out
/// unless asked.
const SHOW: Show = Show {
    reply: true,
    thinking: false,
    turns: true,
};

/// A node's rows as the pane holds them. A reply's text is kept as lines of
/// its own, tagged `Reply`, which the pane draws as markdown with the CLI's
/// renderer (theseus-rn7s); the header with its time and model goes ahead of
/// it, and the thinking stays out. Any other node is the CLI's lines.
///
/// A turn's planning (issue 153, `planning`) is kept as `Tag::Planning` lines,
/// which the pane folds to one row (`styled.rs`).
fn node_rows(n: &NodeInfo, planning: bool) -> Vec<(Tag, String)> {
    let words = if planning { Tag::Planning } else { Tag::Reply };
    let lines = render::node_lines(n, true);
    if n.kind != "assistant_message" || n.text.trim().is_empty() {
        let shown = render::node_lines(n, false);
        return shown.into_iter().map(|l| (l.tag, l.text)).collect();
    }
    let body = n.text.lines().count().max(1);
    let mut out = vec![(Tag::Plain, lines[0].text.clone())];
    out.extend(n.text.lines().map(|l| (words, l.to_string())));
    out.extend(
        lines
            .into_iter()
            .skip(1 + body)
            .filter(|l| l.tag != Tag::Thinking)
            .map(|l| (l.tag, l.text)),
    );
    out
}

#[derive(Debug, Default)]
pub struct Detail {
    pub session_id: String,
    /// Each line: its tag and its text, one row before wrapping.
    lines: Vec<(Tag, String)>,
    /// The reply's last line is open: the next piece goes on in it.
    open: bool,
    /// `session.history` has answered.
    pub loaded: bool,
    /// Rows scrolled up from the bottom; 0 follows the end.
    pub scroll: usize,
    /// Which session each turn belongs to, from the events that say: a delta
    /// names only its turn.
    turns: HashMap<String, String>,
    /// Messages this TUI sent whose `node.written` has not come yet.
    own: u32,
    /// Another surface's messages being read, in the order their
    /// `node.written` came: each node's id and its place, the line its text
    /// goes above (theseus-v6yc). `None`: its place was dropped past `KEPT`,
    /// so it goes at the end.
    places: Vec<(String, Option<usize>)>,
    /// The calls in flight, so a `←` line can name its call (theseus-d1hi).
    flight: render::Flight,
    /// The conversation's mode and its approved plan (theseus-lyxy), from
    /// `session.mode`'s answer and its notifications.
    pub mode: SessionMode,
    pub plan: Vec<PlanItem>,
    /// The newest turn the pane has seen, for `I` (theseus-mu0e6).
    pub turn: Option<String>,
    /// `session.history`'s `older`: the `before` that reads the page ahead of
    /// the oldest node held, none when the pane holds the session's start (or
    /// as much as it keeps).
    older: Option<u64>,
    /// The older page has been asked for and has not come.
    paging: bool,
    /// The running turn's planning so far (issue 153): each loop that called
    /// tools, whose words are the pane's last runs of `Tag::Planning` lines.
    planned: Vec<u32>,
    /// The lines the loop being written has made, the pane's last.
    streamed: usize,
    /// The planning is open: `v`.
    pub planning_open: bool,
}

impl Detail {
    pub fn new(session_id: &str) -> Self {
        Self {
            session_id: session_id.to_string(),
            ..Self::default()
        }
    }

    pub fn lines(&self) -> &[(Tag, String)] {
        &self.lines
    }

    /// The session's history, as `theseus history` prints it: it replaces
    /// what the pane held.
    pub fn history(&mut self, h: &SessionHistoryResult) {
        self.lines.clear();
        self.places.clear();
        self.planned.clear();
        self.open = false;
        self.loaded = true;
        (self.older, self.paging) = (h.older, false);
        self.nodes(h);
    }

    /// A page of the history, after the lines held.
    fn nodes(&mut self, h: &SessionHistoryResult) {
        let planning = of_nodes(&h.nodes);
        for n in &h.nodes {
            let plans = planning.contains(n.node_id.as_str());
            match render::cite::cited_node(n, &h.cites) {
                Some((marked, notes)) => {
                    self.node_as(&marked, plans);
                    for l in notes {
                        self.push(l.tag, l.text);
                    }
                }
                None => self.node_as(n, plans),
            }
        }
    }

    /// `v`: the planning of every turn, shown or folded.
    pub fn toggle_planning(&mut self) {
        self.planning_open = !self.planning_open;
    }

    /// The pane's newest rows at `width`, newest first, until `want` are held.
    /// The running turn's planning is in sight until its reply is there.
    pub fn rows_from_end(&self, width: usize, want: usize) -> Vec<styled::PaneRow> {
        let open = match self.planning_open {
            true => usize::MAX,
            false => self.planned.len(),
        };
        styled::rows_from_end(&self.lines, width, want, open)
    }

    /// The loop that just answered calls tools: its words are the turn's
    /// planning, unless its end says otherwise (`turn_over`). Nothing is
    /// folded when another line came among them.
    fn plans(&mut self, loop_index: u32) {
        self.close();
        let n = std::mem::take(&mut self.streamed);
        let from = self.lines.len().saturating_sub(n);
        let words = &mut self.lines[from..];
        if words.is_empty() || words.iter().any(|(t, _)| *t != Tag::Reply) {
            return;
        }
        for (tag, _) in words {
            *tag = Tag::Planning;
        }
        self.planned.push(loop_index);
    }

    /// The turn ended: what its result does not call planning is its reply
    /// again, and the rest folds.
    fn turn_over(&mut self, planned: Option<&Planned>) {
        let mut end = self.lines.len();
        for i in std::mem::take(&mut self.planned).into_iter().rev() {
            let is = |(t, _): &(Tag, String)| *t == Tag::Planning;
            let Some(last) = self.lines[..end].iter().rposition(is) else {
                return;
            };
            let first = self.lines[..last].iter().rposition(|l| !is(l));
            let first = first.map_or(0, |f| f + 1);
            if planned.is_none_or(|p| !p.loops.contains(&i)) {
                for (tag, _) in &mut self.lines[first..=last] {
                    *tag = Tag::Reply;
                }
            }
            end = first;
        }
    }

    /// The `before` of the older page, when a scroll of `scroll` rows past a
    /// pane of `height` rows at `width` would reach the first line held and
    /// older history remains. It marks the page as out, so one read is asked
    /// at a time.
    pub fn older_wanted(&mut self, width: usize, height: usize) -> Option<u64> {
        let before = self.older.filter(|_| !self.paging)?;
        let want = self.scroll + height + 1;
        let held = self.rows_from_end(width, want).len();
        if held >= want {
            return None;
        }
        self.paging = true;
        Some(before)
    }

    /// The older page came: its nodes go above the first line held, as many
    /// of their newest as the pane keeps. Rows are counted from the end, so
    /// the view does not move.
    pub fn older_page(&mut self, h: &SessionHistoryResult) {
        // A page nobody is waiting for (the pane was read again since it was
        // asked for) would be spliced above a gap: it is dropped.
        if !std::mem::take(&mut self.paging) {
            return;
        }
        let mut page = Detail::new(&self.session_id);
        page.nodes(h);
        page.close();
        let room = KEPT.saturating_sub(self.lines.len());
        let skip = page.lines.len().saturating_sub(room);
        self.older = match skip {
            0 => h.older,
            // The pane keeps no more: the page's oldest lines stay unread.
            _ => None,
        };
        let added = page.lines.len() - skip;
        self.lines.splice(0..0, page.lines.drain(skip..));
        if self.lines.len() >= KEPT {
            self.older = None;
        }
        for (_, q) in &mut self.places {
            *q = q.map(|q| q + added);
        }
    }

    /// The older page's read failed: the next scroll to the start asks again.
    pub fn older_failed(&mut self) {
        self.paging = false;
    }

    /// A turn this TUI sent has answered with the sources its reply cites
    /// (theseus-ejdk): the handles in the reply's lines since the last message
    /// of the operator's become numbered marks, and the footnotes follow the
    /// reply, as `theseus history` draws them.
    pub fn cited(&mut self, cites: &[Citation]) {
        if cites.is_empty() {
            return;
        }
        let from = self
            .lines
            .iter()
            .rposition(|(tag, _)| *tag == Tag::Plain)
            .map_or(0, |i| i + 1);
        let mut order = Vec::new();
        for (tag, text) in &mut self.lines[from..] {
            if *tag == Tag::Reply {
                *text = mark_into(text, cites, &mut order);
            }
        }
        if order.is_empty() {
            return;
        }
        self.close();
        for l in render::cite::footnotes(&order) {
            self.push(l.tag, l.text);
        }
    }

    /// One more node, after the history: an operator's message written by
    /// another surface. It goes in the place its `node.written` marked, above
    /// what came after (a reply that streamed while it was read), or at the
    /// end when nothing marked it.
    pub fn node(&mut self, n: &NodeInfo) {
        self.node_as(n, false);
    }

    fn node_as(&mut self, n: &NodeInfo, planning: bool) {
        if let Some(t) = &n.turn_id {
            self.turn = Some(t.clone());
        }
        let at = self.places.iter().position(|(id, _)| *id == n.node_id);
        let place = at.and_then(|i| self.places[i].1);
        let Some(p) = place.filter(|p| *p < self.lines.len()) else {
            if let Some(i) = at {
                self.places.remove(i);
            }
            self.close();
            for (tag, text) in node_rows(n, planning) {
                self.push(tag, text);
            }
            return;
        };
        let i = at.expect("a place is a mark's");
        self.places.remove(i);
        let new: Vec<(Tag, String)> = node_rows(n, planning)
            .into_iter()
            .map(|(tag, text)| (tag, text.replace('\t', "    ")))
            .collect();
        let k = new.len();
        self.lines.splice(p..p, new);
        // The marks after it move down by its lines: a later mark at the same
        // place too, so the earlier message stays above it.
        for (j, (_, q)) in self.places.iter_mut().enumerate() {
            if let Some(q) = q {
                if *q > p || (*q == p && j >= i) {
                    *q += k;
                }
            }
        }
        self.trim();
    }

    /// Another surface's message `node_id` is being read: its place is here,
    /// after every line so far. The reply's open line closes, so what streams
    /// next starts below the place, never in a line the message splits.
    fn mark(&mut self, node_id: &str) {
        self.close();
        self.places
            .push((node_id.to_string(), Some(self.lines.len())));
    }

    /// The read of `node_id` found no node, or failed: its mark goes, and
    /// leaves nothing behind.
    pub fn unmark(&mut self, node_id: &str) {
        self.places.retain(|(id, _)| id != node_id);
    }

    /// The operator's own message, sent from the input line.
    pub fn sent(&mut self, input: &str) {
        self.own += 1;
        self.close();
        for (i, l) in input.split('\n').enumerate() {
            let text = if i == 0 {
                format!("you: {l}")
            } else {
                format!("     {l}")
            };
            self.push(Tag::Plain, text);
        }
    }

    /// A line of the TUI's own: an answer's refusal, a stop's result.
    pub fn note(&mut self, tag: Tag, text: &str) {
        self.close();
        for l in text.split('\n') {
            self.push(tag, l.to_string());
        }
    }

    /// One of the session's events. An event of another session is dropped:
    /// a turn this connection asked for still reports to it after the focus
    /// moved on.
    pub fn event(&mut self, e: &Event) {
        if let (Some(turn), Some(sid)) = (e.turn_id(), e.session_id()) {
            self.turns.insert(turn.to_string(), sid.to_string());
        }
        let ours = match (e.session_id(), e.turn_id()) {
            (Some(sid), _) => sid == self.session_id,
            (None, Some(turn)) => self
                .turns
                .get(turn)
                .is_none_or(|sid| *sid == self.session_id),
            (None, None) => true,
        };
        if !ours {
            return;
        }
        if let Some(t) = e.turn_id() {
            self.turn = Some(t.to_string());
        }
        if let Event::SessionMode(m) = e {
            self.set_mode(m.mode, &m.plan);
        }
        match e {
            Event::TurnStarted(_) => {
                self.planned.clear();
                self.streamed = 0;
            }
            Event::LoopStarted(_) => self.streamed = 0,
            Event::ModelAnswered(d) if d.calls => self.plans(d.loop_index),
            Event::ModelAnswered(_) => self.streamed = 0,
            Event::TurnEnded(r) => self.turn_over(r.planned.as_ref()),
            Event::TurnFailed(_) => self.turn_over(None),
            _ => {}
        }
        let question = matches!(e, Event::ConfirmRequested(_));
        for l in self.flight.event(e, SHOW) {
            match l.tag {
                Tag::Reply => self.stream(&l.text),
                // A question's answers are the CLI's commands; the card says
                // the TUI's keys instead.
                Tag::Dim | Tag::Add | Tag::Del if question => {}
                tag => {
                    self.close();
                    self.push(tag, l.text);
                }
            }
        }
    }

    /// The mode and the plan, as `session.mode` says them.
    pub fn set_mode(&mut self, mode: SessionMode, plan: &[PlanItem]) {
        self.mode = mode;
        self.plan = plan.to_vec();
    }

    /// An operator's message was written in the session: false if it is one
    /// this TUI sent (its `you:` line shows it), so only another surface's is
    /// read, and its place in the pane is marked now.
    pub fn others_message(&mut self, node_id: &str) -> bool {
        if self.own > 0 {
            self.own -= 1;
            return false;
        }
        self.mark(node_id);
        true
    }

    /// A piece of the reply: it goes on in the open line, and each newline in
    /// it opens the next.
    fn stream(&mut self, text: &str) {
        for (i, piece) in text.split('\n').enumerate() {
            if i > 0 || !self.open {
                self.push(Tag::Reply, String::new());
                self.streamed += 1;
            }
            if let Some((_, last)) = self.lines.last_mut() {
                last.push_str(piece);
            }
            self.open = true;
        }
    }

    fn close(&mut self) {
        // A reply's open line that holds nothing (it ended with a newline)
        // goes, so the next line follows its text.
        if self.open && self.lines.last().is_some_and(|(_, t)| t.is_empty()) {
            self.lines.pop();
            self.streamed = self.streamed.saturating_sub(1);
        }
        self.open = false;
    }

    fn push(&mut self, tag: Tag, text: String) {
        self.lines.push((tag, text.replace('\t', "    ")));
        self.trim();
    }

    /// The oldest lines past `KEPT` go, and each mark moves up with what it
    /// stood above; one whose line went goes to the end.
    fn trim(&mut self) {
        if self.lines.len() > KEPT {
            let extra = self.lines.len() - KEPT;
            self.lines.drain(..extra);
            // What went was the oldest held: the page before it would leave a
            // gap, so none is asked for.
            self.older = None;
            for (_, q) in &mut self.places {
                *q = q.and_then(|q| q.checked_sub(extra));
            }
        }
    }
}

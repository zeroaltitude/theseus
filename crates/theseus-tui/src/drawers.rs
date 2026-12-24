//! `O`: the drawers (issue 166). The list shows what matters now; what ended, what no person takes part in and what went
//! quiet are each in a drawer, a number away. One or several open in place of the list, `0` goes back to it, and the choice
//! holds until then. What is in which is the daemon's word on each row (`Board::shelf`); this only opens them.

use crossterm::event::KeyCode;
use theseus_protocol::work::shelf::Shelf;

use crate::app::{App, Effect, Mode};

impl App {
    /// The line of drawers, each with its key and how much is in it; an open one is marked.
    pub(crate) fn drawer_words(&self) -> String {
        let one = |(i, (d, n)): (usize, (Shelf, usize))| {
            let mark = if self.board.open.contains(&d) {
                "●"
            } else {
                ""
            };
            format!("{} {mark}{} {n}", i + 1, d.name())
        };
        let all: Vec<String> = self
            .board
            .drawers()
            .into_iter()
            .enumerate()
            .map(one)
            .collect();
        format!("show: {} · 0 now · esc done", all.join(" · "))
    }

    /// How many rows are in drawers while none is open, for the header.
    pub(crate) fn put_away(&self) -> usize {
        match self.board.open.is_empty() {
            true => self.board.drawers().iter().map(|(_, n)| n).sum(),
            false => 0,
        }
    }

    /// A drawer opens on all it holds, and `0` goes back to all of now: a filter from before (`w`, `/`) would leave out what
    /// waits for him.
    fn unfilter(&mut self) {
        self.only = crate::board::Only::All;
        self.filter.clear();
    }

    pub(crate) fn drawers_key(&mut self, k: crossterm::event::KeyEvent) -> Vec<Effect> {
        let KeyCode::Char(c) = k.code else {
            self.mode = Mode::Normal;
            return Vec::new();
        };
        match c.to_digit(10).map(|n| n as usize) {
            Some(0) => {
                self.board.open.clear();
                self.unfilter();
                self.mode = Mode::Normal;
            }
            Some(n) => {
                if let Some((d, _)) = self.board.drawers().get(n - 1).copied() {
                    self.unfilter();
                    if !self.board.open.remove(&d) {
                        self.board.open.insert(d);
                    }
                }
            }
            None => self.mode = Mode::Normal,
        }
        Vec::new()
    }
}

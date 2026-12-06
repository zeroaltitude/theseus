//! What the program's records say on its terminal (issue 78, line 3): the last
//! report sent for each, so that a report that changes nothing sends nothing and
//! a record is never sent past the terminal's cap.
//!
//! The protocol replaces a record whole on every report, so what is kept here is
//! the whole report. A terminal holds at most [`MAX_RECORDS`] records for a
//! program. The root takes one place always, so a child is sent only while fewer
//! than `MAX_RECORDS - 1` children are live; the rest wait unreported, and the
//! caller offers them again at its next sync.

use std::collections::BTreeMap;

use super::wire::{Id, Report, State, MAX_RECORDS};

/// The live records: the root's, and each child's by its path.
#[derive(Debug, Default)]
pub struct Records {
    root: Option<Report>,
    children: BTreeMap<Id, Report>,
}

impl Records {
    /// Put `report` in its record's place. It comes back when the terminal must
    /// hear it: its record is new or differs from what was last sent. A `clear`
    /// is [`Records::clear`]. A child beyond the cap is not kept and not sent.
    pub fn set(&mut self, report: Report) -> Option<Report> {
        if report.state() == State::Clear {
            return self.clear(report.id());
        }
        match report.id().cloned() {
            None => {
                if self.root.as_ref() == Some(&report) {
                    return None;
                }
                self.root = Some(report.clone());
            }
            Some(id) => {
                if self.children.get(&id) == Some(&report) {
                    return None;
                }
                if !self.children.contains_key(&id) && self.children.len() >= MAX_RECORDS - 1 {
                    return None;
                }
                self.children.insert(id, report.clone());
            }
        }
        Some(report)
    }

    /// Remove a record and everything under it, and say so: the `clear` to send,
    /// or None when nothing was there. The root's id is None, and clearing it
    /// takes every child with it (a child has nothing under it).
    pub fn clear(&mut self, id: Option<&Id>) -> Option<Report> {
        match id {
            None => {
                let live = self.root.take().is_some() | !self.children.is_empty();
                self.children.clear();
                live.then(|| Report::root(State::Clear))
            }
            Some(id) => self
                .children
                .remove(id)
                .map(|_| Report::child(id.clone(), State::Clear)),
        }
    }

    /// The child records live now, by path.
    pub fn children(&self) -> impl Iterator<Item = &Id> {
        self.children.keys()
    }

    /// How many records are live: the root's, and each child's.
    pub fn len(&self) -> usize {
        usize::from(self.root.is_some()) + self.children.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

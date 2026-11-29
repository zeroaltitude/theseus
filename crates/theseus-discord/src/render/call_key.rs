//! Locate the original tool line, not the later turn that collected its result.
//! A provider can reuse its wire id on the next model reply.

use super::TurnView;

pub(super) struct CallKey<'a> {
    pub(super) turn: &'a str,
    pub(super) wire: &'a str,
    pub(super) action: Option<&'a str>,
    pub(super) late: bool,
    pub(super) origin_loop: Option<u32>,
}

impl<'e> CallKey<'e> {
    pub(super) fn ended(end: &'e theseus_protocol::ToolEnded) -> Self {
        CallKey {
            turn: &end.turn_id,
            wire: &end.tool_use_id,
            action: end.correlation_id.as_deref(),
            late: end.late,
            origin_loop: None,
        }
    }

    /// Prefer the durable action. A new live proposal has no action until its
    /// start or result; associate it by wire id in its own reply. Older records
    /// without an action can cross turns only if their wire id is unambiguous.
    pub(super) fn locate<'a>(
        &self,
        views: impl Iterator<Item = &'a TurnView>,
    ) -> Option<(usize, u32, usize)> {
        let (mut best, mut at) = (0, None);
        for (i, view) in views.enumerate() {
            for (&li, lv) in &view.loops {
                for (j, line) in lv.tools.iter().enumerate() {
                    if line.tool_use_id != self.wire {
                        continue;
                    }
                    let rank = match (self.action, line.correlation_id.as_deref()) {
                        (Some(a), Some(b)) if a == b => 3,
                        (Some(_), Some(_)) => continue,
                        (Some(_), None) if self.late => continue,
                        _ if !self.late
                            && self.turn == view.turn_id
                            && self.origin_loop.is_none_or(|n| n == li) =>
                        {
                            2
                        }
                        (None, _) => 1,
                        _ => continue,
                    };
                    if rank > best || (rank == 2 && best == 2) {
                        best = rank;
                        at = Some((i, li, j));
                    } else if rank == best {
                        at = None;
                    }
                }
            }
        }
        at
    }
}

impl super::Renderer {
    pub(super) fn update_key(&mut self, key: &CallKey<'_>, f: impl FnOnce(&mut super::ToolLine)) {
        if let Some((i, li, j)) = key.locate(self.turns.iter()) {
            let turn = &mut self.turns[i];
            let lv = turn.loops.get_mut(&li).expect("located loop");
            f(&mut lv.tools[j]);
            turn.dirty = true;
            turn.step_due |= turn.ended;
        }
    }
}

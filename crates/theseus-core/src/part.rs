//! What a turn was for (342): a **Place**, where somebody talks with him; **Work**, a task or a routine; or **Upkeep**, what
//! he does to stay himself. One rule for every surface, read from the record and never from words, so it holds for the past
//! too. Every turn has one part and one name; what no turn booked is Upkeep (`beside.rs`), but speech, which goes with its
//! session.

use std::collections::HashMap;

use theseus_kernel::{Execution, SessionKind};
use theseus_protocol::work::card::StartedBy;

use crate::session::SessionRecord;
use crate::Core;

/// In the order every surface shows them.
pub(crate) const PARTS: [&str; 3] = ["place", "work", "upkeep"];

/// Where a thing belongs: a key that stays, its part before the colon, and a name people read.
pub(crate) type Belongs = (String, String);

pub(crate) fn belongs(part: &str, which: &str, name: &str) -> Belongs {
    (format!("{part}:{which}"), name.into())
}

/// What a bound place is called; none for one that is bound no more.
pub(crate) fn bound_name(core: &Core, place: &str) -> Option<String> {
    let places = crate::places::Places {
        rule: &core.runner.place_rule,
        cfg: &core.cfg,
    };
    Some(places.name_of(Some(place))).filter(|name| name != place)
}

/// The rule over one read's turns, with what a session's turns share read once.
pub(crate) struct Sorter<'a> {
    core: &'a Core,
    work: HashMap<String, Option<Belongs>>,
    surfaces: HashMap<String, Option<String>>,
}

impl<'a> Sorter<'a> {
    pub(crate) fn new(core: &'a Core) -> Self {
        Self {
            core,
            work: HashMap::new(),
            surfaces: HashMap::new(),
        }
    }

    /// Where `turn` of `session` belongs; with no turn, what was said aloud in the session.
    pub(crate) fn of(&mut self, session: &str, turn: Option<&str>) -> Belongs {
        if !self.work.contains_key(session) {
            self.work.insert(session.into(), self.work_of(session));
        }
        let work = self.work[session].clone();
        work.unwrap_or_else(|| self.place(session, turn))
    }

    /// The work a session is, if it is any: by the topmost task over it, so a check or a helper counts where it helps, and by
    /// the conversation that one hangs under. The old self-improvement loop first, then a routine, then the task.
    fn work_of(&self, session: &str) -> Option<Belongs> {
        let (store, kernel) = (&self.core.store, &self.core.kernel);
        let rec = |s: &str| store.get_session::<SessionRecord>(s).ok().flatten();
        let exec = |id: &str| kernel.execution(id).ok().flatten();
        let parent = |e: &Execution| e.parent.as_deref().and_then(exec);
        let mut top = exec(rec(session)?.execution_id.as_deref()?)?;
        let mut above = parent(&top);
        // No chain of tasks is this long: a loop in the record ends here.
        for _ in 0..64 {
            let Some(p) = above.take_if(|p| p.kind == SessionKind::Task) else {
                break;
            };
            above = parent(&p);
            top = p;
        }
        let both = || std::iter::once(&top).chain(&above);
        let theseus =
            |e| crate::started::own(store, kernel, e).is_some_and(|s| s.by == StartedBy::Theseus);
        if both().any(|e| e.authority.principal == "self" && theseus(e)) {
            let name = "Improving himself, before 1 January";
            return Some(belongs("work", "self-before", name));
        }
        if let Some(r) = both().find_map(|e| crate::routine::spec_of(store, &e.session_id)) {
            return Some(belongs("work", &r.session_id, &r.title));
        }
        let its = (top.kind == SessionKind::Task).then_some(&top.session_id)?;
        let named = rec(its).and_then(|r| r.title.or(r.label));
        let name = named.unwrap_or_else(|| format!("task {}", crate::task::short(its)));
        Some(belongs("work", its, &name))
    }

    /// Where the turn's own exchange was, else where its session speaks.
    fn place(&mut self, session: &str, turn: Option<&str>) -> Belongs {
        let core = self.core;
        let its = turn.and_then(|t| crate::exchange::exchange(&core.store, t).ok().flatten());
        let ask = its.as_ref().and_then(|e| e.ask.clone());
        let on_record = its.map(|e| e.place).filter(|p| p != "unknown");
        let at = on_record.or_else(|| core.runner.target_of(session));
        let here = at.as_ref().map(|p| p.split(':').next() == Some("local"));
        match at.filter(|_| here == Some(false)) {
            Some(p) if !p.starts_with("thread:") => {
                let name = bound_name(core, &p);
                let name = name.as_deref().unwrap_or("A place no longer bound");
                belongs("place", &p, name)
            }
            None if here.is_some() || turn.is_none() => {
                // A wake's or a report's turn has no message of its own: it is where its session was opened.
                let said = ask.and_then(|n| crate::exchange::mark(&core.store, &n).ok().flatten());
                match said.map(|m| m.surface).or_else(|| self.opened_on(session)) {
                    Some(s) if s == "web" => belongs("place", "web", "The web"),
                    Some(s) if s == "mcp" => belongs("place", "mcp", "Other programs"),
                    _ => belongs("place", "cli", "The terminal"),
                }
            }
            _ => belongs("place", "before", "Before places were kept"),
        }
    }

    /// The surface of the session's first marked message.
    fn opened_on(&mut self, session: &str) -> Option<String> {
        let store = &self.core.store;
        let read = || {
            // Kept between reads: while he talks there this is asked at each push.
            let nodes = store.transcript(session).ok()?;
            let mark = |id: &str| crate::exchange::mark(store, id).ok().flatten();
            nodes
                .iter()
                .find_map(|(_, n)| mark(&n.node().id))
                .map(|m| m.surface)
        };
        let its = self.surfaces.entry(session.into()).or_insert_with(read);
        its.clone()
    }
}

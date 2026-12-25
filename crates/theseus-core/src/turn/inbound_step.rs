//! The inbound point's dispatch (M5 step 25a; `crate::judge::inbound`): a
//! turn whose input is a person's message hands it to the judge once its
//! node is written. The judge marks the turn's trace and spawns the rest;
//! the turn waits on nothing. The owner's correction is read here too
//! (theseus-q31l, `route_step::correct`).

use super::{Turn, TurnRunner};
use crate::config::PackMode;
use crate::judge::inbound::{author_of, place_kind, Inbound, PersonaCtx};
use crate::node::{AttachmentContent, Body, Node, Origin};

impl TurnRunner {
    /// `node` is this turn's input, written; `author` the client that sent
    /// it (`sock#3`, `web#1`, or the binding's person). With the judge off,
    /// nothing is read.
    ///
    /// `steered`: the message joined a running turn at a loop boundary
    /// (theseus-qu1lc). It is judged as a new turn's is, but for its route,
    /// its persona and its split: the turn has those already, and the owner's
    /// words about the route apply from the next turn.
    pub(super) fn inbound_point(&self, t: &mut Turn<'_>, node: &Node, author: &str, steered: bool) {
        let Body::UserMessage {
            text, attachments, ..
        } = &node.body
        else {
            return;
        };
        // The owner's own message, for the card's observer (theseus-6f8t0):
        // marked with the judge off too.
        if self.standing.expected.take_owner(t.tc.session_id, text) {
            self.standing.expected.mark_owner(&node.id);
        }
        // What the turn's tools are chosen by, with the judge off too.
        if !steered {
            // The owner's own words that began this turn, for a settings question
            // of it to put to rest (`capture::settled`): not a report or a wake
            // the turn read first, not a message steered in.
            if node.origin == Origin::Operator {
                self.standing.expected.note_input(t.tc.turn_id, &node.id);
            }
            t.route.ask = crate::scrub::safe::head(text, crate::tools_defer::want::ASK_CHARS)
                .0
                .to_string();
        }
        if !self.judge.config().enabled {
            if !steered {
                self.engage_start(t, text, false);
            }
            return;
        }
        let class = t.tc.class;
        let place = self.outbox.try_target(t.tc.session_id).ok().flatten();
        // route.v1 (25e): not for a turn whose profile the owner chose; its
        // verdict's channel waits for the first compile. A routed session's
        // turn read it at its start (theseus-9yyr).
        let read = match steered {
            true => None,
            false => t.route.read.take(),
        };
        let route = read.unwrap_or_else(|| self.route_mode(t.target, t.tc.session_id));
        // Jev's judgment of the tool families, beside the rest (theseus-xlri5).
        if !steered {
            self.families_start(t, route);
            // Jev's pick of the tools the message needs (issue 137), whoever chose the model. A joined message's turn
            // has settled its tools.
            self.picks_start(t, route);
        }
        // A pin after a routed turn counts on route.v1's ladder (26a). A held turn's lands nothing:
        // `route_base` has already told the ladder that the routed turn before it is not the last.
        if t.target.chosen.is_some() && !steered {
            self.judge.pinned(t.tc.session_id, &t.target.profile);
        }
        let images = attachments
            .iter()
            .any(|a| matches!(a.content, AttachmentContent::Image { .. }));
        // The owner's own words, in a place only the owner writes in: the
        // note `turn.submit` made is spent either way (theseus-slvl.5). A
        // message the router judged early (thread-route) asked `directive.v3`
        // in that call, by the same rule (`Core::capture_wanted`).
        let noted = self.standing.expected.take(t.tc.session_id, text);
        let capture = noted
            && self.cfg.standing.capture
            && t.tc.task.is_none()
            && crate::capture::owner_alone(class, place.as_deref());
        // What he mentions as something of his own to do (issue 167): wherever it is he himself.
        let todo = self.standing.expected.take_his(t.tc.session_id, text) && t.tc.task.is_none();
        // The owner's correction by a press or a reaction (theseus-q31l): it
        // places the turn, or the persona, and neither is asked again. A slash
        // command is not the message he meant: the correction waits for that.
        if !steered && !crate::judge::inbound::slash_command(text) {
            self.correction_point(t, route == PackMode::Live);
        }
        let early = self
            .judge
            .inbound_early(Inbound {
                session_id: t.tc.session_id.into(),
                execution_id: t.tc.execution_id.into(),
                turn_id: t.tc.turn_id.into(),
                node_id: node.id.clone(),
                text: text.clone(),
                place_kind: place_kind(place.as_deref(), author, class),
                author: author_of(class).into(),
                kernel: self.kernel.clone(),
                route,
                helpers: !steered && self.offers_helpers(t, route),
                placed: t.route.steer.is_some(),
                joined: steered,
                task: t.tc.task.is_some(),
                own: super::defer_step::is_self(author),
                persona: match steered {
                    true => PersonaCtx::default(),
                    false => self.persona_asked(t, text, class),
                },
                capture,
                todo,
                data_names: self.cfg.privacy.data_names(),
                attachments: attachments.clone(),
            })
            .map(|e| (e, None));
        let mut breaker_open = false;
        let wait = early.and_then(|(e, said)| {
            breaker_open = e.breaker_open;
            e.adopt(&mut t.trace, said)
        });
        if steered {
            return;
        }
        let asked = wait.is_some() && route == PackMode::Live;
        Self::route_asked(t, wait, route, images, breaker_open);
        // Then the persona, which a correction may have placed (theseus-c1uz).
        self.engage_start(t, text, asked);
    }
}

//! Who may propose a change: the owner, in a private place, on their own turn,
//! in their own conversation (issue 22; issue 91) or in a task that his request led to, at any
//! depth ([`his`], build 325: his request is the authority for all of its work). Never a job, any
//! other task, the self loop, or a session an MCP client opened.
//!
//! The owner marks a place private (`private = true`, a DM, the terminal): the
//! place is trusted, and the owner-only tools (the settings, the looks, the
//! vault and the prompt files, `proc.sudo`, `mcp.restart`, the profile hold,
//! the proposal cards) are theirs there, in a guild channel too. What a
//! trusted place does not make theirs is another person's turn in it: a guest's
//! message or another agent's bot that opened the turn or joined it
//! (`TurnCtx::others_turn`, issue 76) leaves them refused, so another speaker
//! in a trusted channel never drives them. The wall is the one clause, "the
//! place's class is private and the turn is not another participant's", and
//! two more: the execution's principal must be the operator's (an MCP client's
//! session has the principal `mcp`, the self loop's `self`) and a task's
//! session that is not shown to be his request's is refused by its own record.
//!
//! The text of every other tool's refusal is [`words`]: one wording, in the
//! tool's own name and what it does, for the whole family.

use crate::places::PlaceClass;
use crate::toolrun::TurnCtx;

pub const NOT_PRIVATE: &str =
    "config.propose changes Theseus's own settings, so it is only for the owner's own private \
     place: it is not offered in a shared one";
/// What every refusal of another person's turn says it is, whatever the tool.
pub const OTHERS_TAIL: &str = "this turn is another participant's (a guest's, a bot's or a job's)";
pub const OTHERS_TURN: &str =
    "config.propose changes Theseus's own settings, so it is only for the owner's own turn: this \
     turn is another participant's (a guest's, a bot's or a job's)";
pub const NOT_A_TASK: &str =
    "config.propose is not for a task's session that the owner's own request did not lead to: such a \
     task cannot change Theseus's settings; report what is needed and the owner asks for it";
pub const NOT_THE_OWNER: &str =
    "config.propose is only for the owner's own conversation: this session belongs to a job, the \
     self-improvement loop or a connected client, none of which changes Theseus's settings";

/// Why this call may not propose, or `None` when it may. The facts are read
/// from the turn and judged by [`judged`], so a test reaches every clause.
pub fn refusal(tc: &TurnCtx<'_>) -> Option<&'static str> {
    refusal_since(tc, None)
}

/// [`refusal`], for a call the owner already approved, asked again where it runs (`since`: the
/// call's `tool_use_id`): what held at his press stays, and only the input that came after the call
/// (`TurnCtx::others_since`) can make it another participant's. Without `since`, the turn's own
/// reading (`TurnCtx::others_turn`).
pub fn refusal_since(tc: &TurnCtx<'_>, since: Option<&str>) -> Option<&'static str> {
    refusal_with(tc, || match since {
        Some(id) => tc.others_since(id),
        None => tc.others_turn(),
    })
}

/// [`refusal_since`] for the approved call `since` where it starts (issue 93): another participant's
/// input that has reached the daemon and is not in the record yet (`waiting`, from
/// `toolrun::waits::inbound`: in its lane, an untaken steer, or waiting for its admission) makes the
/// turn another participant's as the record would once it is written.
pub fn refusal_at_launch(tc: &TurnCtx<'_>, since: &str, waiting: usize) -> Option<&'static str> {
    refusal_with(tc, || waiting > 0 || tc.others_since(since))
}

/// The wall, with `others` read only when the earlier clauses pass.
fn refusal_with(tc: &TurnCtx<'_>, others: impl FnOnce() -> bool) -> Option<&'static str> {
    // A session record that cannot be read is read as a task's.
    let task = tc.task.is_some()
        || match tc
            .store
            .get_session::<crate::session::SessionRecord>(tc.session_id)
        {
            Ok(Some(s)) => s.task.is_some(),
            _ => true,
        };
    // A task of his request's is no wall (build 325).
    let task = task && !his(tc);
    let principal = tc
        .kernel
        .execution(tc.execution_id)
        .ok()
        .flatten()
        .map(|e| e.authority.principal);
    // Read the turn's history only when an earlier clause has not refused: it is the costly fact.
    let in_the_running = tc.class == PlaceClass::Private
        && !task
        && principal.as_deref() == Some(crate::turn::OPERATOR);
    judged(Facts {
        class: tc.class,
        task,
        others: in_the_running && others(),
        principal: principal.as_deref(),
    })
}

/// Whether the turn is his request's work, wherever it runs (build 325): his own conversation's turn, or one of a task that
/// his conversation started, through any tasks between. Each parent is his and no routine, and the turn is shown to be his
/// doing, followed back through the call that opened each task (`TurnCtx::owners_doing`), not judged by who wrote last. What
/// the record does not show is no.
pub(crate) fn his(tc: &TurnCtx<'_>) -> bool {
    use crate::session::SessionRecord;
    /// More than a task may be deep.
    const DEEPEST: usize = 32;
    let session = |id: &str| tc.store.get_session::<SessionRecord>(id).ok().flatten();
    let theirs = |session: &str, execution: &str| {
        let e = tc.kernel.execution(execution).ok().flatten();
        e.is_none_or(|e| e.authority.principal != crate::turn::OPERATOR)
            || crate::routine::spec_of(tc.store, session).is_some()
    };
    if tc.class != PlaceClass::Private || theirs(tc.session_id, tc.execution_id) {
        return false;
    }
    let mut at = session(tc.session_id);
    for _ in 0..DEEPEST {
        let Some(of) = at.take().map(|s| s.task) else {
            return false;
        };
        let Some(of) = of else {
            return !agents(tc) && !tc.others_turn() && tc.owners_doing();
        };
        if theirs(&of.parent_session, &of.parent_execution) {
            return false;
        }
        at = session(&of.parent_session);
    }
    false
}

/// An agent's or a job's process wrote the input this turn goes on from.
fn agents(tc: &TurnCtx<'_>) -> bool {
    let kept = crate::rpc::agent_input_key(tc.session_id);
    tc.sink.agent.is_some() || !matches!(tc.store.get_meta::<String>(&kept), Ok(None))
}

/// Whether this turn has read outside text: it alone, so nothing of it stays with the conversation or the task's next turn.
/// A turn that cannot be read has.
pub(crate) fn read_outside(tc: &TurnCtx<'_>) -> bool {
    tc.store.session_nodes(tc.session_id).map_or(true, |nodes| {
        (nodes.iter())
            .filter(|(_, n)| n.turn_id.as_deref() == Some(tc.turn_id))
            .any(|(_, n)| crate::external::is_outside(n))
    })
}

/// [`refusal`], in the words of another tool that keeps the same wall
/// (`config.history`, `config.undo`): its own name, and "is about" where the
/// proposal's words say "changes".
pub fn refusal_for(tc: &TurnCtx<'_>, tool: &str) -> Option<String> {
    refusal(tc).map(|why| for_tool(why, tool))
}

/// A refusal of the wall (the proposal's words), in another settings tool's: its own name, and
/// "is about" where the proposal's words say "changes".
pub(crate) fn for_tool(why: &str, tool: &str) -> String {
    why.replace(super::PROPOSE, tool).replace(
        "changes Theseus's own settings, so",
        "is about Theseus's own settings, so",
    )
}

/// A refusal of the wall, in the words of a tool that is not a settings tool: its own
/// name, and what it can do. The one wording of the family: a tool says nothing of its
/// own about who is refused, so the same person is refused in the same words.
pub fn words(why: &str, tool: &str, what: &str) -> String {
    match why {
        w if w == NOT_PRIVATE => format!(
            "{tool} can {what}, so it is only for the owner's own private place: it is not \
             offered in a shared one"
        ),
        w if w == OTHERS_TURN => {
            format!("{tool} can {what}, so it is only for the owner's own turn: {OTHERS_TAIL}")
        }
        w if w == NOT_A_TASK => format!(
            "{tool} is not for a task's session that the owner's own request did not lead to: such a \
             task may not {what}; report what is needed and the owner asks for it"
        ),
        _ => format!(
            "{tool} is only for the owner's own conversation: this session belongs to a job, the \
             self-improvement loop or a connected client, none of which may {what}"
        ),
    }
}

/// What the wall reads.
#[derive(Clone, Copy)]
pub struct Facts<'a> {
    pub class: PlaceClass,
    pub task: bool,
    /// The turn is another participant's (`TurnCtx::others_turn`): a guest's or a bot's
    /// message opened it or joined it, or a job's.
    pub others: bool,
    pub principal: Option<&'a str>,
}

/// The wall, clause by clause: a private place (the owner's own word for it, a
/// guild channel bound `private = true` included), not a task's session, the
/// owner's own principal, and a turn that is not another participant's.
pub fn judged(f: Facts<'_>) -> Option<&'static str> {
    if f.class != PlaceClass::Private {
        return Some(NOT_PRIVATE);
    }
    if f.task {
        return Some(NOT_A_TASK);
    }
    if f.principal != Some(crate::turn::OPERATOR) {
        return Some(NOT_THE_OWNER);
    }
    match f.others {
        true => Some(OTHERS_TURN),
        false => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>() -> Facts<'a> {
        Facts {
            class: PlaceClass::Private,
            task: false,
            others: false,
            principal: Some("operator"),
        }
    }

    /// The owner's own turn in a private place passes, whatever the place is: the terminal, a DM, or a
    /// guild channel bound private (issue 91: the owner's word that he trusts it). No place fact is read.
    #[test]
    fn only_the_owner_alone_in_their_own_session_passes() {
        assert_eq!(judged(facts()), None);
        assert_eq!(
            judged(Facts {
                others: false,
                principal: Some(crate::turn::OPERATOR),
                ..facts()
            }),
            None,
            "the terminal, a DM and a trusted channel are the same facts: the place is not one"
        );
    }

    /// Another participant's turn in a trusted place is refused, in its own words, and it is the
    /// only fact that is new to the wall's clauses: a guest or a bot that opened the turn or joined it.
    #[test]
    fn another_participants_turn_is_refused_in_its_own_words() {
        let other = Facts {
            others: true,
            ..facts()
        };
        assert_eq!(judged(other), Some(OTHERS_TURN));
        assert!(OTHERS_TURN.ends_with(OTHERS_TAIL), "{OTHERS_TURN}");
    }

    #[test]
    fn every_other_caller_is_refused_in_its_own_words() {
        let shared = Facts {
            class: PlaceClass::Shared,
            ..facts()
        };
        assert_eq!(judged(shared), Some(NOT_PRIVATE));
        let task = Facts {
            task: true,
            ..facts()
        };
        assert_eq!(judged(task), Some(NOT_A_TASK));
        let guest = Facts {
            others: true,
            ..facts()
        };
        assert_eq!(judged(guest), Some(OTHERS_TURN));
        for who in ["mcp", "self", "routine", "job", ""] {
            let f = Facts {
                principal: Some(who),
                ..facts()
            };
            assert_eq!(judged(f), Some(NOT_THE_OWNER), "{who}");
        }
        assert_eq!(
            judged(Facts {
                principal: None,
                ..facts()
            }),
            Some(NOT_THE_OWNER)
        );
    }

    /// The clauses are read in an order, so a caller is refused in the words that name it: a place
    /// that is not private before a task, a task before a principal, a principal before another's turn.
    /// An MCP client's session in a trusted channel is a client's, not a guest's.
    #[test]
    fn each_caller_gets_its_own_clause_first() {
        let all = Facts {
            class: PlaceClass::Shared,
            task: true,
            others: true,
            principal: Some("mcp"),
        };
        assert_eq!(judged(all), Some(NOT_PRIVATE));
        let all = Facts {
            class: PlaceClass::Private,
            ..all
        };
        assert_eq!(judged(all), Some(NOT_A_TASK));
        let all = Facts { task: false, ..all };
        assert_eq!(judged(all), Some(NOT_THE_OWNER));
        let all = Facts {
            principal: Some("operator"),
            ..all
        };
        assert_eq!(judged(all), Some(OTHERS_TURN));
    }

    /// A tool that is not a settings tool says each refusal in its own name and what it can do, and
    /// the refusal of another's turn names it by the same words for every tool.
    #[test]
    fn a_tool_says_each_refusal_in_its_own_name_and_one_wording() {
        for (tool, what) in [
            ("look.theseus", "look at what Theseus runs as"),
            ("proc.sudo", "run a command as root"),
            ("mcp.restart", "start an MCP server again"),
        ] {
            for why in [NOT_PRIVATE, OTHERS_TURN, NOT_A_TASK, NOT_THE_OWNER] {
                let said = words(why, tool, what);
                assert!(said.starts_with(tool), "{said}");
                assert!(said.contains(what), "{said}");
                assert!(!said.contains("config.propose"), "{said}");
                assert!(!said.contains("shared with others"), "{said}");
                assert!(!said.contains("only the owner writes in"), "{said}");
            }
            assert!(
                words(OTHERS_TURN, tool, what).contains(OTHERS_TAIL),
                "{tool}"
            );
        }
    }
}

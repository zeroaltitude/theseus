//! `turn.submit`'s part of `owner_words`: the message noted as the owner's own, when it is one. A message a job sent
//! (`opened_from`), one through the MCP server or an unnamed surface, a prompt's, or one with files is never noted. One
//! an agent's process sent on the CLI or the web (issue 57) is no mention of his; the rule the owner's route corrections
//! follow is `rpc/route_correct.rs`.

use theseus_protocol::TurnSubmitParams;

use super::server::Conn;
use super::Core;
use crate::approval::Surface;
use crate::peer_proc::Behind;

impl Core {
    pub(super) fn note_own_words(&self, p: &TurnSubmitParams, conn: Conn<'_>, session: &str) {
        if self.cfg.judge.enabled
            && self.cfg.tasks.listens()
            && Self::owner_message(p, conn)
            && !Self::agents(conn)
        {
            let who = conn.answerer(
                p.author.clone(),
                p.speaking.as_ref().map(|s| s.discord.clone()),
            );
            if crate::places::owner_anywhere(&who, &self.runner.place_rule, &self.cfg).is_ok() {
                self.runner.own_words.note_his(session, &p.input);
            }
        }
        // The exchange-end observer reads these.
        if self.cfg.card.observe && Self::owner_message(p, conn) {
            self.runner.own_words.note_owner(session, &p.input);
        }
    }

    /// Whether this message is the owner's own: not a job's (`opened_from`),
    /// a prompt's, or through the MCP server or an unnamed surface.
    pub(super) fn owner_message(p: &TurnSubmitParams, conn: Conn<'_>) -> bool {
        p.opened_from.is_none()
            && p.prompt.is_none()
            && p.attachments.is_empty()
            && !matches!(conn.surface, Surface::Mcp | Surface::Unnamed)
    }

    /// Whether an agent's process holds this CLI or web connection, as its answers are read
    /// (`Conn::answerer`, theseus-5rvss): its turn is no message of the owner's own, though it
    /// carries no job's marker, so nothing here hears it (issue 57). Asked last: the walk
    /// of the peer's processes is paid once a connection, by the first turn that gets this far.
    pub(super) fn agents(conn: Conn<'_>) -> bool {
        matches!(
            (conn.surface, conn.peer.behind()),
            (Surface::Cli | Surface::Web, Behind::Agent(_))
        )
    }
}

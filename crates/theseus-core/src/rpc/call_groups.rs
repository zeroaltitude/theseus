//! A group's press, and the standing grants listed and ended (issue 98; `call_groups`).
//!
//! - **The press** (`confirm_group`): a card of a call undo raised offers "Approve + allow calls like this" when the
//!   call's own judgment named a kind a group holds and said it was not final (`call_groups::offer_for`). Only the
//!   owner in person presses it, as a GitHub act's grant and a sudo card are pressed: his DM, his terminal or the web
//!   UI, never an agent's or a job's process, never a channel. The group is made from the offer the daemon kept for
//!   that very call, in the call's own session, before the call is approved, so the turn that goes on finds it; a
//!   press that does not go through takes it back.
//! - **`grants.list`**: every group and every GitHub act's grant standing, each with its id, its conversation, what it
//!   allows and when it ends.
//! - **`grants.end`**: one of them ended at once. Ending only takes an allowance away, so any client that may reach
//!   the daemon may end one (the CLI refuses it inside a job, as every operator verb); its `grant.ended` row says who.

use anyhow::{bail, Result};
use theseus_protocol::grants::{
    GrantOffer, GrantsEndParams, GrantsEndResult, GrantsListResult, StandingGrant, KIND_GITHUB,
    KIND_GROUP,
};

use super::server::{Conn, RpcFailure};
use super::Core;
use crate::approval::Answerer;

/// Why a group's press is the owner's in person.
const WHY: &str =
    "a group lets calls run without their cards, and only the owner may allow that, in person";
/// What the refusal says was not done.
const GIVEN: &str = "a group is allowed";

impl Core {
    /// `Err` when `who` may not press a group's offer on `a`: only the owner in person. The refusal is ledgered and
    /// narrated as any refused answer is, and the card keeps waiting.
    fn judge_group_press(&self, who: &Answerer, a: &theseus_kernel::Action) -> Result<()> {
        let verdict =
            crate::places::owner_in_person_of(who, &self.runner.place_rule, &self.cfg, WHY, GIVEN);
        let Err(why) = verdict else {
            return Ok(());
        };
        let r = crate::approval::Refusal {
            who: who.who(),
            via: who.via(),
            why,
        };
        self.refused(
            super::confirms::Act::Answer {
                action: a,
                approve: true,
            },
            who,
            &r,
        )?;
        Err(r.into())
    }

    /// "Approve + allow calls like this" (issue 98): the group the daemon offered for this very call, in its session,
    /// in place before the call is approved; a press that does not go through takes it back.
    pub(super) fn confirm_group(
        &self,
        a: &theseus_kernel::Action,
        correlation_id: &str,
        note: Option<&str>,
        who: Answerer,
        offered: &GrantOffer,
    ) -> Result<theseus_protocol::ActionConfirmResult> {
        self.judge_group_press(&who, a)?;
        let Some((kind, call)) = crate::call_groups::of_pattern(&offered.pattern) else {
            bail!("{correlation_id} offers no group here. Nothing changed.");
        };
        let now = theseus_protocol::now_unix_ms();
        let board = &self.tools.call_groups;
        let Some(group) = board.grant(&a.session_id, &call, kind, now) else {
            bail!("{correlation_id}'s group offer has lapsed: approve it without one. Nothing changed.");
        };
        let by = who.who();
        let done = self.confirm_action_with(correlation_id, true, note, who, Default::default());
        match &done {
            Ok(_) => {
                self.session_rec(&a.session_id)
                    .record(&crate::fact::call_groups::GroupGranted {
                        session: &a.session_id,
                        group: &group.id,
                        kind: group.kind.id(),
                        call: &group.call,
                        judgment: &group.judgment,
                        until_ms: group.until_ms,
                        by: &by,
                    })
            }
            Err(_) => {
                board.end(&group.id);
            }
        }
        done
    }

    /// `grants.list`: every standing grant, soonest to end first.
    pub(crate) fn grants_list(&self) -> GrantsListResult {
        let now = theseus_protocol::now_unix_ms();
        let mut grants: Vec<StandingGrant> = self
            .tools
            .call_groups
            .all(now)
            .into_iter()
            .map(|(session_id, g)| StandingGrant {
                id: g.id.clone(),
                session_id,
                kind: KIND_GROUP.into(),
                words: g.words(),
                until_ms: g.until_ms,
            })
            .collect();
        if let Some(acts) = &self.tools.github {
            grants.extend(
                acts.grants
                    .all(now)
                    .into_iter()
                    .map(|(session_id, g)| StandingGrant {
                        id: g.id.clone(),
                        session_id,
                        kind: KIND_GITHUB.into(),
                        words: g.words(),
                        until_ms: g.until_ms,
                    }),
            );
        }
        // The standing yeses to contributing (issue 160), which hold until they are ended.
        let always = crate::rsi::join::contribute::book::Always::all(&self.store);
        for a in always.unwrap_or_default() {
            grants.push(StandingGrant {
                id: a.id.clone(),
                session_id: String::new(),
                kind: theseus_protocol::grants::KIND_CONTRIBUTE.into(),
                words: a.words(),
                until_ms: 0,
            });
        }
        grants.sort_by(|a, b| a.until_ms.cmp(&b.until_ms).then(a.id.cmp(&b.id)));
        GrantsListResult { grants }
    }

    /// `grants.end`: the grant `id` ended at once, and its `grant.ended` row. An id no grant stands under ends nothing.
    pub(super) fn grants_end(
        &self,
        p: GrantsEndParams,
        conn: Conn<'_>,
    ) -> Result<GrantsEndResult, RpcFailure> {
        let by = conn.answerer(None, None).who();
        let words = self.grant_end(&p.id, &by);
        Ok(GrantsEndResult {
            ended: words.is_some(),
            words: words.unwrap_or_default(),
        })
    }

    /// The grant `id` ended at once by `by`, and its row: what `grants.end` and the owner's card (`owner_acts::grant`)
    /// both do. Its words, or none when no such grant stands.
    pub(crate) fn grant_end(&self, id: &str, by: &str) -> Option<String> {
        if let Some(words) = self.contribute_end_always(id) {
            // A standing yes to contributing has no conversation.
            let kind = theseus_protocol::grants::KIND_CONTRIBUTE;
            self.grant_ended((id, "", kind, &words), by);
            return Some(words);
        }
        let (session, kind, words) = self.end_grant(id)?;
        self.grant_ended((id, &session, kind, &words), by);
        Some(words)
    }

    fn grant_ended(&self, (id, session, kind, words): (&str, &str, &str, &str), by: &str) {
        self.rec((!session.is_empty()).then_some(session)).record(
            &crate::fact::call_groups::GrantEnded {
                id,
                session,
                kind,
                words,
                by,
            },
        );
    }

    /// The grant `id` taken off its board: its session, kind and words.
    fn end_grant(&self, id: &str) -> Option<(String, &'static str, String)> {
        if let Some((s, g)) = self.tools.call_groups.end(id) {
            return Some((s, KIND_GROUP, g.words()));
        }
        let acts = self.tools.github.as_ref()?;
        let (s, g) = acts.grants.end(id)?;
        Some((s, KIND_GITHUB, g.words()))
    }
}

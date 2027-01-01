//! The press that counts for main's guard (build 307): the owner's Approve on a card of the join's, in his own DM, with a
//! fresh code from his authenticator app; or his own request, for the work that it led to (build 325). Nothing else beside his
//! signature passes a guarded change.
//!
//! - **The receipt** is made by the check of the code itself ([`Proofs::judge_kept`]), and by nothing else: no other code of the
//!   program can make one. The answer path (`rpc/proof_gate.rs`) writes it before the answer: which question, when, from where.
//!   Never the code. Without it no press counts.
//! - **[`Pressed`]** is a commit such a press was for, or one that his request led to. Only [`Pressed::of`] and
//!   [`Pressed::asked`] make one, from the daemon's own record. Of his request: what `asked` says. Of a press: the question is
//!   one of the join's, it was marked to take a fresh code, his yes to it is written, it names this very commit itself, and its
//!   receipt is there. Whoever runs main's guard for a press ([`super::door`], `rsi::tree::KeelRange`) takes a `Pressed` and
//!   nothing else.
//!
//! This directory passes main's guard by the owner's signature alone (`scripts/keel-guard.py`, `SIGNATURE_ALONE`).

use serde::{Deserialize, Serialize};
use theseus_kernel::Kernel;
use theseus_store::{kinds, NewRecord};

use super::{marked, Answer, Proof, Proofs};
use crate::approval::{Answerer, Surface};
use crate::exchange::cause;
use crate::rsi::join::contribute::book::{self, Said};
use crate::rsi::join::contribute::card;
use crate::rsi::join::handed::{asked::LAND, Book, Handed, Offered, Step};
use crate::store::Store;

/// The place such a press comes from (`Answerer::via`).
const DM: &str = "discord:dm";

fn key(question: &str) -> String {
    format!("owner.proof.given.{question}")
}

/// That a fresh code came with an approval.
#[derive(Debug, Serialize, Deserialize)]
struct Receipt {
    at_ms: u64,
    via: String,
    who: String,
}

impl Proofs {
    /// [`Proofs::judge`] for the answer of `who` to the question `id`, and, when a fresh code came with it and was good, the
    /// receipt that says so, to be written before the answer is.
    pub(crate) fn judge_kept(
        &self,
        id: &str,
        fresh: bool,
        answer: &Answer<'_>,
        who: &Answerer,
    ) -> (Proof, anyhow::Result<Option<NewRecord>>) {
        let proof = self.judge(id, true, fresh, answer);
        let kept = match fresh && proof == Proof::Given {
            true => receipt(id, who, theseus_protocol::now_unix_ms()),
            false => Ok(None),
        };
        (proof, kept)
    }
}

/// The record that a good fresh code came with `who`'s approval of `question`; none for one that did not come from his DM.
fn receipt(question: &str, who: &Answerer, at_ms: u64) -> anyhow::Result<Option<NewRecord>> {
    if who.surface != Surface::Discord || who.agent.is_some() || who.via() != DM {
        return Ok(None);
    }
    let r = Receipt {
        at_ms,
        via: who.via(),
        who: who.who(),
    };
    NewRecord::json(kinds::META, Some(&key(question)), &r).map(Some)
}

/// A commit the owner pressed Approve for, with a fresh code, or one his own request led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pressed(String);

impl Pressed {
    /// The press for `commit` that the question `question` was, or why it is none.
    pub(crate) fn of(
        store: &Store,
        kernel: &Kernel,
        question: &str,
        commit: &str,
    ) -> anyhow::Result<Result<Self, &'static str>> {
        let Some(a) = kernel.action(question)?.filter(|a| card::is(&a.tool)) else {
            return Ok(Err("it is no question of a change"));
        };
        let what = a.proposal.as_ref().map(|p| &p.args["what"]);
        let named = what.and_then(|w| w["sending"]["commit"].as_str().or(w["commit"].as_str()));
        if commit.len() != 40 || named != Some(commit) {
            return Ok(Err("his card named another commit"));
        }
        if book::answer(store, question)? != Some(Said::Yes) {
            return Ok(Err("he did not say yes to it"));
        }
        if marked(store, question) != Some(true) {
            return Ok(Err("his card did not ask for a code"));
        }
        match store.get_meta::<Receipt>(&key(question))? {
            Some(r) if r.via == DM => Ok(Ok(Self(commit.to_string()))),
            _ => Ok(Err("no code came with his yes")),
        }
    }

    /// His request for the work that the landing `l` is of, or why it is none. From the record alone: the book says he need not be
    /// asked and holds this very commit, the call that asked for the landing is in the session it names, and that call's turn is
    /// followed back to his own message, through the call that opened each task between.
    pub(crate) fn asked(
        store: &Store,
        kernel: &Kernel,
        l: &Offered,
    ) -> anyhow::Result<Result<Self, &'static str>> {
        let agreed = |h: &Handed| h.offered == *l && h.step == Step::Agreed;
        let there = Book::read(store)?.handed.iter().any(agreed);
        let Some(by) = l.by_his_request.as_ref().filter(|_| there) else {
            return Ok(Err("it is not what he asked to have landed"));
        };
        let call = kernel.action(&by.call)?;
        let called = call.is_some_and(|a| a.tool == LAND && a.session_id == by.session);
        Ok(
            match called && cause::owners_call(store, &by.session, &by.call) {
                true => Ok(Self(l.commit.clone())),
                false => {
                    Err("the turn that asked to land it is not shown to be his request's work")
                }
            },
        )
    }

    pub fn commit(&self) -> &str {
        &self.0
    }

    /// One for a test of what is done with it.
    #[cfg(test)]
    pub(crate) fn for_tests(commit: &str) -> Self {
        Self(commit.to_string())
    }
}

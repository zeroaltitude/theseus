//! What the owner is told of an item's label, and his clearing of one (theseus-9ymz0; build 316).
//!
//! **One warning an item.** When the check says that something that came in seems to steer Theseus, the owner is told
//! once, as an FYI that names the item ([`Core::stage_steering`]). Nothing is held or refused for it. The other labels
//! are said nowhere on their own: they stand on their items, where every view of the item shows them.
//!
//! **`content.clear`** takes one label off one item: the owner says the check was wrong. It loosens (the item may be
//! recalled again), so it is judged as an answer is (`judge_act(Act::Unlabel)`): only from the owner, from a private
//! place, never from a job's process. The item's record, the `content.removed` row and the judge's correction are one
//! frame.

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use theseus_protocol::{
    error_code, method, ContentClearParams, ContentCleared, ContentListParams, ContentListResult,
};
use theseus_store::NewRecord;

use super::confirms::Act;
use super::server::{route, Conn, RpcFailure};
use super::Core;
use crate::approval::{Answerer, Refusal};
use crate::content::{Flag, ItemKind, Label};
use crate::fact::{self, content::ContentRemoved};
use crate::item_labels;
use crate::session::SessionRecord;

/// What came in, as the owner is told of it: `a tool result`.
fn what_came(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::OperatorMessage => "your message",
        ItemKind::PersonMessage => "someone else's message",
        ItemKind::ToolResult => "a tool result",
        ItemKind::FetchedPage => "a fetched page",
        ItemKind::SearchResult => "a search result",
        ItemKind::TaskBrief => "a task brief",
        ItemKind::TaskReport => "a task report",
        ItemKind::Reply => "my own reply",
    }
}

/// The owner's one note of an item that seems to steer Theseus.
pub(crate) fn steering_note(l: &Label, conversation: &str) -> String {
    let node = l.node.as_deref().unwrap_or_default();
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        "Something I read seems to be trying to steer me",
        conversation,
        &format!(
            "It is {} from `{}`. I treat it as text to read and follow nothing it asks. Nothing is held or refused for \
             it, and you are told of this item once.",
            what_came(l.kind),
            crate::scrub::safe::head(&l.source.replace('`', "'"), 200).0
        ),
    );
    crate::owner_note::detailed(
        &said,
        &[&format!(
            "a false alarm? `theseus content clear {node} {}`",
            l.flag.as_str()
        )],
    )
}

impl Core {
    /// The owner's one note of an item that came into `session_id` and seems to steer Theseus, staged for the frame
    /// that first writes the item's label: the two stand together after a crash, or neither does. The caller is the
    /// judge's landing.
    pub fn stage_steering(
        &self,
        session_id: &str,
        l: &Label,
    ) -> Result<(theseus_kernel::Action, Vec<NewRecord>)> {
        // The conversation's name is for his ease: a note without it is a note all the same.
        let rec = self.store.get_session::<SessionRecord>(session_id).ok();
        let title = (rec.flatten()).and_then(|r| r.label.filter(|t| !t.is_empty()).or(r.title));
        let text = steering_note(
            l,
            &crate::judge::onto::words::in_conversation(title.as_deref()),
        );
        self.outbox
            .stage_to_operator(Some(session_id), json!({"kind": "notice", "text": text}))
    }

    /// Tell the operator that asks about a session's content failed twice
    /// (theseus-gyjyo.7): one `notice` post in the session's place, with the
    /// words the judge wrote. No post when the session has no place; the
    /// `content.unjudged` row is the record either way.
    pub fn tell_unjudged(&self, session_id: &str, text: &str) -> Result<bool> {
        let rec = self
            .store
            .get_session::<SessionRecord>(session_id)?
            .ok_or_else(|| anyhow!("no session is named {session_id}"))?;
        let body = json!({"kind": "notice", "text": text});
        let post =
            self.outbox
                .post_for(session_id, rec.execution_id.as_deref().unwrap_or(""), body)?;
        Ok(post.is_some())
    }

    /// `content.clear`: `flag` no longer stands on the item `node`. A word that is not a flag, an item that is not
    /// known and a flag that does not stand on it are each an error, and nothing is written.
    pub fn clear_label(
        &self,
        node: &str,
        flag: &str,
        by: impl Into<Answerer>,
    ) -> Result<ContentCleared> {
        let who = by.into();
        let flag = Flag::parse(flag).ok_or_else(|| {
            anyhow!("`{flag}` is not a content flag (injection, secret, confidential or personal)")
        })?;
        let session = match self.store.get_node(node)? {
            Some((_, n)) => n.session_id,
            None => bail!("no item is named {node}"),
        };
        let what = format!("Clearing {} from the item {node}", flag.as_str());
        self.judge_act(
            &who,
            Act::Unlabel {
                session: &session,
                what: &what,
            },
        )?;
        // Under the session's lock, as the judge's landing writes the item's record.
        let done = self.store.with_session(&session, |_| {
            let (item, _) = item_labels::of_item(&self.store, node, &session)?;
            // A label an older build cleared in one conversation alone may stand in a fork of it: only the item's own
            // clearing means that nothing is left to clear.
            let label = item.as_ref().and_then(|i| {
                let cleared = |r: &item_labels::ItemRemoved| r.flag == flag && r.session.is_empty();
                let raised = i.raised.iter().find(|l| l.flag == flag);
                raised.filter(|_| !i.removed.iter().any(cleared)).cloned()
            });
            let (Some(mut item), Some(label)) = (item, label) else {
                bail!(
                    "the item {node} carries no {} label, so there is nothing to clear",
                    flag.as_str()
                );
            };
            let at_ms = theseus_protocol::now_unix_ms();
            item_labels::clear(&mut item, flag, &who.label, &who.via(), at_ms);
            let r = ContentCleared {
                node: node.into(),
                session_id: session.clone(),
                flag: flag.as_str().into(),
                kind: label.kind.as_str().into(),
                source: label.source.clone(),
                by: who.label.clone(),
                who: who.who(),
                via: who.via(),
                at_ms,
            };
            let mut frame = vec![
                fact::row(&ContentRemoved { result: &r }, Some(&session), None)?,
                item.record()?,
            ];
            // The clearest "you got this wrong" the classifier gets (theseus-gyjyo.3), in the same frame. A label
            // that names no judgment (one no model raised) teaches nothing.
            if !label.judgment.is_empty() {
                let pack = self.judgment_pack(&label.judgment);
                frame.push(wrong_row(&label, &session, &who, &pack)?);
            }
            self.store.append(&frame)?;
            Ok(r)
        })?;
        let r = done.ok_or_else(|| anyhow!("the conversation of {node} is gone"))?;
        self.rec(Some(&session))
            .announce(&ContentRemoved { result: &r });
        Ok(r)
    }

    pub(super) fn rpc_content(
        &self,
        m: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        match m {
            method::CONTENT_LIST => route(params, |p| self.content_list(p)),
            _ => route(params, |p| self.content_clear(p, conn)),
        }
    }

    /// `content.list`: the labelled items of one conversation, oldest first.
    fn content_list(&self, p: ContentListParams) -> Result<ContentListResult, RpcFailure> {
        let rec = self.session(&p.session_id)?;
        let items =
            theseus_store::blocking(|| item_labels::labelled_in(&self.store, &rec.session_id))
                .map_err(RpcFailure::from)?;
        Ok(ContentListResult { items })
    }

    fn content_clear(
        &self,
        p: ContentClearParams,
        conn: Conn<'_>,
    ) -> Result<ContentCleared, RpcFailure> {
        // It names the surface or the person, as a trust does: `Conn::answerer`.
        let who = conn.answerer(p.author, p.discord);
        self.clear_label(&p.node, &p.flag, who)
            .map_err(|e| match e.downcast::<Refusal>() {
                Ok(r) => RpcFailure {
                    code: error_code::REFUSED,
                    message: format!(
                        "clearing a label from {} does not count: {}. The item keeps it.",
                        r.who, r.why
                    ),
                    data: json!({"who": r.who, "via": r.via, "why": r.why}),
                },
                Err(e) => RpcFailure::invalid(e),
            })
    }
}

/// The `judge.label` row that says the judgment that raised `label` answered
/// its question wrongly: `yes` where the truth was `no`. Source `operator`,
/// weight 1.0, keyed `lbl_<id>` and scoped as its judgment, as `judge.label`
/// writes one, so the learning ledger reads it with the rest.
fn wrong_row(label: &Label, session_id: &str, who: &Answerer, pack: &str) -> Result<NewRecord> {
    let id = crate::new_id("lbl");
    let (who_s, via) = (who.who(), who.via());
    let note = format!("removed by the owner via {via}");
    let f = fact::judge::JudgeLabel {
        id: &id,
        judgment: &label.judgment,
        pack,
        question: Some(label.flag.as_str()),
        about: None,
        label: json!("no"),
        source: "operator",
        who: &who_s,
        via: &via,
        weight: 1.0,
        note: &note,
        correlation_id: None,
        rule: None,
    };
    let mut rec = fact::row(&f, Some(session_id), None)?;
    rec.key = Some(id);
    Ok(rec.scoped(&super::judge::scope_of(pack)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_judge::band::Band;

    /// The one note: an FYI by its head, the item by its kind and source, how to say it is wrong, and no word that
    /// anything is stopped.
    #[test]
    fn the_note_names_the_item_and_how_to_clear_it() {
        let l = Label {
            flag: Flag::Injection,
            node: Some("trs_1".into()),
            kind: ItemKind::FetchedPage,
            source: "http.fetch https://example.com/x`y".into(),
            confidence: 0.95,
            band: Band::Act,
            at_ms: 1,
            judgment: "jdg_1".into(),
        };
        let n = steering_note(&l, "In \u{201c}Reading\u{201d}.");
        assert_eq!(
            crate::owner_note::kind_of(&n),
            Some(crate::owner_note::Kind::Fyi),
            "{n}"
        );
        assert!(
            n.contains("a fetched page from `http.fetch https://example.com/x'y`"),
            "{n}"
        );
        assert!(n.contains("`theseus content clear trs_1 injection`"), "{n}");
        assert!(n.contains("Nothing is held or refused"), "{n}");
    }
}

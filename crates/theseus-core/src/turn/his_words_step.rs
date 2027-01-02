//! What the owner writes into a channel from the web UI, posted in that channel too (issue 361): others there see what
//! was asked, not the answer alone. The post is staged in the frame that writes his message, or, where the message is
//! answered beside a running turn first (`beside_step.rs`), in that answer's frame and before it. So it is there once,
//! whatever restarts, and it stands before the answer. Only what he typed himself on the web UI, in a box that told him
//! that others read it, into the conversation a place runs on now, where others may read: nothing of a job, an agent or a
//! prompt, nothing he writes to a task, and nothing in a place that is his alone. In doubt there is no post.

use theseus_protocol::outbox::Receipt;

use super::*;
use crate::at_once::AtOnce;
use crate::exchange::OwnerMark;
use crate::toolrun::waits::steer::Steered;

impl TurnRunner {
    /// The post of his words and its records, for the caller's frame; `his_words_posted` once that is written. None when
    /// they are not to be posted, or are already (`slot`).
    pub(crate) fn his_words(
        &self,
        sid: &str,
        (mark, slot): (Option<&OwnerMark>, &AtOnce),
        text: &str,
        files: Vec<String>,
    ) -> Result<Option<(Action, Vec<NewRecord>)>> {
        let his = mark.is_some_and(|m| m.in_person && m.surface == "web" && m.agent.is_none());
        let told = slot.others_told.load(std::sync::atomic::Ordering::Relaxed);
        if !his || !told || slot.his_words.get().is_some() {
            return Ok(None);
        }
        let read = |t: &String| self.place_rule.others_read(&self.cfg, t);
        let Some(target) = self.outbox.own_place(sid).filter(read) else {
            return Ok(None);
        };
        let body = json!({"kind": "his_words", "text": text, "files": files});
        self.outbox.stage(sid, "", &target, body).map(Some)
    }

    /// `his_words` of a message a running turn takes in: its records go to the turn's frame, its post to `shown`.
    pub(super) fn his_steer(
        &self,
        m: &Steered,
        node: &Node,
        (records, shown): (&mut Vec<NewRecord>, &mut Vec<(Arc<AtOnce>, Action)>),
    ) -> Result<()> {
        let files = match &node.body {
            Body::UserMessage { attachments, .. } => {
                attachments.iter().map(|a| a.name.clone()).collect()
            }
            _ => vec![],
        };
        // After `m.at_once.take()`: the answer beside the turn may have posted them.
        let who = (m.arrival.as_deref(), &*m.at_once);
        if let Some((a, his)) = self.his_words(&node.session_id, who, &m.text, files)? {
            records.extend(his);
            shown.push((m.at_once.clone(), a));
        }
        Ok(())
    }

    /// Their post is written: marked at once, and indexed for the lane.
    pub(crate) fn his_words_posted(&self, slot: &AtOnce, post: Option<&Action>) {
        if let Some(a) = post {
            let _ = slot.his_words.set(a.correlation_id.clone());
            self.outbox.posted(a);
        }
    }

    /// Whether the post of his words was refused, so that others there did not see them. One still on its way when the
    /// turn ends is waited for a moment; one that waits for Discord to come back is posted then, and is no refusal.
    pub(crate) async fn his_words_unseen(&self, slot: &AtOnce) -> bool {
        let Some(id) = slot.his_words.get() else {
            return false;
        };
        for _ in 0..40 {
            let post = self.kernel.outbox_action(id).ok().flatten();
            if let Some(r) = post.and_then(|a| crate::outbox::receipt_of(&a)) {
                return r != Receipt::Posted;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        false
    }
}

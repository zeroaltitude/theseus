//! The steering line (issue 98): a program call that does what a typed GitHub act does (a reply in a review thread,
//! a resolved thread, a comment on a pull request, a deleted comment of the owner's) ends its result with one line
//! naming the acts, so the next call goes through them: an act is judged by code, granted narrowly and undone on
//! request, and a shell line is none of those.
//!
//! - **Who decides.** `call_kind.v1`'s `typed` Noul, asked about the call's own words. No code reads the command line
//!   for it (issue 72's rule is about security decisions, and this is none; the line still comes from a judgment of
//!   the content, as the owner asked).
//! - **When it is asked.** Only where the acts are offered: `[github.acts]` names a repository, and this turn passes
//!   the acts' wall (a private place, the owner's own turn, a task he started). Anywhere else the line would name a
//!   tool the model cannot call, so nothing is asked and nothing costs. A call with no typed equivalent gets no line.
//! - **When it is read.** The judgment starts as the call does, and the call's result takes the line if it has come
//!   ([`WAIT`] at most past the job's start; a job that ends sooner waits for it that long, never longer). A line that
//!   comes later waits on the board for a result that is written later (a job gone on in the background).
//! - **What it is.** Theseus's own words, fixed in code but for the listed repositories, after the program's output
//!   and past the cap. They are no part of the output: the node's meta names the line, the content pack does not read
//!   it (`content::item_text`), and it says whose it is. Outside text cannot write it, and a copy of it in a
//!   program's output steers no call: every act still asks, or runs under a grant the owner pressed.

use std::time::Duration;

use serde_json::Value;
use theseus_tools::{Backend, Tool};
use tokio::sync::oneshot;

use crate::toolrun::{ToolRuntime, TurnCtx};

/// The most a call's start waits for the line, past the job's own start.
pub const WAIT: Duration = Duration::from_millis(400);

/// The meta key the line rides under, beside the result's text: what `content::item_text` leaves out.
pub const META: &str = "theseus_hint";

/// The line, for the repositories the acts work in.
pub fn line(repos: &[String]) -> String {
    format!(
        "[theseus, not the program: part of this call is what a typed GitHub act does: \
         github_thread_reply, github_thread_resolve, github_thread_unresolve, github_pr_comment, \
         github_comment_delete, for {}. Do that part with those acts next time, not gh: each is \
         judged without a card per call once its pull request's author is allowed, and each can be \
         undone. If they are not among your tools, search your tools for \"github\".]",
        repos.join(", ")
    )
}

/// The tools note's line naming the typed acts (issue 98, the owner's 2026-12-09 "make sure on new build that theseus
/// knows about all the new git tools"): their family is deferred everywhere, so a model that does not search its
/// tools would never learn they exist, and an act it does not know of cannot be preferred to `gh`.
pub fn note(repos: &[String]) -> String {
    format!(
        "\n- GitHub review acts, for {}: github_thread_reply, github_thread_resolve, github_thread_unresolve, \
         github_pr_comment, github_comment_delete. They are not loaded until you search your tools for \"github\". \
         For a reply, a resolve or a pull-request comment use them, not gh in a shell: each can be undone, and one \
         press of its card allows a pull-request author's for 8 hours.",
        repos.join(", ")
    )
}

impl ToolRuntime {
    /// The tools note's line for the typed acts, where they are offered: a repository listed, and the place offers
    /// them (a shared place does not). Empty anywhere else, so it costs nothing there.
    pub(crate) fn acts_note(&self, offered: &impl Fn(&str) -> bool) -> String {
        match self.github.as_ref() {
            Some(a) if !a.repos.is_empty() && offered(crate::github_acts::REPLY) => note(&a.repos),
            _ => String::new(),
        }
    }

    /// The repositories the acts are offered in for this turn, or none: no acts, or the wall refuses this turn.
    pub(crate) fn acts_offered(&self, tc: &TurnCtx<'_>) -> Option<Vec<String>> {
        let acts = self.github.as_ref()?;
        let first = acts.repos.first()?;
        let probe = serde_json::json!({ "repo": first });
        crate::github_acts::refusal(Some(acts), tc, crate::github_acts::REPLY, &probe)
            .is_none()
            .then(|| acts.repos.clone())
    }

    /// Start the judgment of a program call's line where the acts are offered. The receiver says it is done; the line,
    /// if there is one, is then on the board for the call's result.
    pub(crate) fn hint_ask(
        &self,
        tc: &TurnCtx<'_>,
        tool: &dyn Tool,
        input: &Value,
        correlation_id: &str,
    ) -> Option<oneshot::Receiver<Option<String>>> {
        if tool.backend() != Backend::Job {
            return None;
        }
        let repos = self.acts_offered(tc)?;
        let judge = self.judge.get()?.clone();
        let rt = tokio::runtime::Handle::try_current().ok()?;
        let board = self.call_groups.clone();
        let session = tc.session_id.to_string();
        let corr = correlation_id.to_string();
        let asked = super::gate::input_of(tool.name(), input, &[]);
        let (tx, rx) = oneshot::channel();
        rt.spawn(async move {
            let said = judge.judge_call_kind(&session, asked).await;
            let judgment = said.filter(|s| s.typed).map(|s| s.judgment);
            if judgment.is_some() {
                board.put_hint(&corr, line(&repos));
            }
            let _ = tx.send(judgment);
        });
        Some(rx)
    }

    /// Wait at most [`WAIT`] for the line `hint_ask` started, and record that the call was told when it was.
    pub(crate) async fn hint_settle(
        &self,
        tc: &TurnCtx<'_>,
        rx: Option<oneshot::Receiver<Option<String>>>,
        correlation_id: &str,
        input: &Value,
    ) {
        let Some(rx) = rx else { return };
        if let Ok(Ok(Some(judgment))) = tokio::time::timeout(WAIT, rx).await {
            let asked = super::gate::input_of("", input, &[]);
            let command = theseus_judge::builders::command_of(&asked.argv, &asked.steps);
            let summary = crate::scrub::safe::head_marked(&command, 300);
            tc.record(&crate::fact::call_groups::ToolHinted {
                correlation_id,
                judgment: &judgment,
                summary: &summary,
            });
        }
    }
}

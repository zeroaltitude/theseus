//! How often one piece of work is reviewed (build 325): once whole, once more for the mends of what the first found, and no more.
//! `task.create { review_of }` names the work, and this counts what was begun for it under one conversation. Each round of a review
//! finds new and narrower cases, so a third is not started: what the second leaves open is landed with tickets for the
//! rest, or, where it breaks something that counts, is one question to the owner.
//!
//! A review gives its verdict in the form (`verdict_form`), and one that does not pass ends `sent back, round 2: 3 things to
//! mend` ([`sent_back`], branch 333): the reason its execution ends with, which every surface reads as not done.

use theseus_store::{kinds, NewRecord};

use crate::session::SessionRecord;
use crate::store::Store;
use crate::toolrun::TurnCtx;
use crate::verdict_form::{given, Form};

/// What the reviewer's brief ends with: the first time, and the second. `{holds}` is [`HOLDS`].
const ROUNDS: [&str; 2] = [
    "\n\n[The harness: this is the one whole review of this work. Report everything that matters now: after it comes one look at the \
     mends alone. Say of each finding whether it {holds}; the rest become tickets and hold nothing. Your verdict is the form \
     `verdict_give`: a fail says what would earn a pass.]",
    "\n\n[The harness: this work had its review. This is the one look at the mends, and the last: read what changed since, and \
     nothing else. Only what {holds} still holds the branch. Name anything else as a ticket in a line, and pass it. Your \
     verdict is the form `verdict_give`.]",
];

/// Why a third is not started.
const NO_MORE: &str = "has had its review and the look at its mends, and is not reviewed a third time. Does nothing that is open \
     {holds}? Then land it, and write the rest down as tickets. If something does and you cannot mend it, ask the owner ONE \
     question with `owner_ask`, in two sentences.";

/// What holds a branch after its first review.
const HOLDS: &str =
    "breaks the order of things, loses money or data, leaks something, or acts without permission";

/// The META key of the round that the task `session` is a review of.
fn key(session: &str) -> String {
    format!("task.review.{session}")
}

/// The work that the review `session` is of, by its name; none for one that was given none.
pub fn work_of(store: &Store, session: &str) -> Option<String> {
    (store.get_meta(&format!("task.reviewed.{session}"))).unwrap_or_default()
}

/// Whether the task `session` was started as a review of a work by name.
pub fn named(store: &Store, session: &str) -> bool {
    store
        .get_meta::<usize>(&key(session))
        .is_ok_and(|r| r.is_some())
}

/// The verdict `session` gave, when it is a review: `None` within for one that gave none.
pub fn verdict(store: &Store, session: &str) -> Option<Option<Form>> {
    let check = || {
        let rec = store.get_session::<SessionRecord>(session).ok().flatten();
        rec.is_some_and(|r| r.task.is_some_and(|t| t.check.is_some()))
    };
    (named(store, session) || check()).then(|| given(store, session))
}

/// The reason the task `session` ends with, when it is a review that did not pass what it read.
pub fn sent_back(store: &Store, session: &str) -> Option<String> {
    let form = verdict(store, session)??;
    if form.verdict == "pass" {
        return None;
    }
    let of_panel = || crate::task_panel::membership(store, session).map(|(p, _)| p.round as usize);
    let named = store.get_meta::<usize>(&key(session)).ok().flatten();
    let round = named.or_else(of_panel).unwrap_or(1);
    let things = crate::narrative::count(form.to_pass.len().max(1) as u64, "thing", "things");
    Some(format!(
        "{}{round}: {things} to mend",
        theseus_protocol::SENT_BACK
    ))
}

/// What its report ends with for whoever mends the work: what would earn a pass.
pub fn to_pass(store: &Store, session: &str) -> Option<String> {
    let form = verdict(store, session)??;
    (form.verdict != "pass" && !form.to_pass.is_empty())
        .then(|| format!("What would earn a pass:\n- {}", form.to_pass.join("\n- ")))
}

/// The round that the task `session`, a review of `work`, is: what its brief ends with, and the records that it was begun. Or
/// why there is none.
pub fn round(
    tc: &TurnCtx<'_>,
    work: &str,
    session: &str,
) -> Result<(String, [NewRecord; 3]), String> {
    let failed = |e: anyhow::Error| format!("Not started: {e:#}");
    let name = work.trim().to_lowercase();
    if name.is_empty() {
        return Err("`review_of` names the branch or the piece of work that is reviewed".into());
    }
    // The conversation at the top: a task that mends and a task that lands are reviews of one work.
    let mut top = tc.session_id.to_string();
    let record = |id: &str| tc.store.get_session::<SessionRecord>(id).map_err(failed);
    while let Some(of) = record(&top)?.and_then(|s| s.task) {
        top = of.parent_session;
    }
    let counted = format!("task.reviews.{top}.{name}");
    let begun: usize = tc.store.get_meta(&counted).map_err(failed)?.unwrap_or(0);
    let Some(say) = ROUNDS.get(begun) else {
        let why = NO_MORE.replace("{holds}", HOLDS);
        return Err(format!("Not started: {} {why}", work.trim()));
    };
    let write = |key: &str| NewRecord::json(kinds::META, Some(key), &(begun + 1)).map_err(failed);
    Ok((
        say.replace("{holds}", HOLDS),
        [
            write(&counted)?,
            write(&key(session))?,
            NewRecord::json(
                kinds::META,
                Some(&format!("task.reviewed.{session}")),
                &name,
            )
            .map_err(failed)?,
        ],
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::provider::Scripted;
    use crate::tests_tasks::{arranged, first_user, parent_session, rig, ASK};

    /// A review, one look at its mends, and no third: the reviewers read which it is, and the third call reads what to do instead.
    #[tokio::test]
    async fn a_branch_is_reviewed_once_and_its_mends_once() {
        let r = rig(
            |req| {
                if first_user(req).contains("CHILD:") {
                    return Scripted::text("Read.");
                }
                let all = serde_json::Value::Array(req.messages.clone()).to_string();
                let n = all.matches("\"tool_result\"").count();
                if n == 3 {
                    return Scripted::text("Landing it.");
                }
                let brief = format!("CHILD: read the branch, time {n}");
                let call = json!({"brief": brief, "budget_usd": 1.0, "arrangement": arranged(), "review_of": " Feat/Reef "});
                Scripted::tools("", &[(&format!("t{n}"), "task_create", call)])
            },
            |_| {},
        );
        let sid = parent_session(&r.core);
        crate::test_support::turn(&r.core, &sid, ASK).await;
        let parent = crate::tests_tasks::parent_exec(&r.core, &sid);
        let tasks = r.core.kernel.tasks(Some(&parent.id)).unwrap();
        assert_eq!(tasks.len(), 2);
        let brief = |i: usize| {
            let nodes = r.core.store.session_nodes(&tasks[i].session_id).unwrap();
            format!("{:?}", nodes[0].1.body)
        };
        assert!(brief(0).contains("the one whole review"), "{}", brief(0));
        assert!(
            brief(1).contains("the one look at the mends"),
            "{}",
            brief(1)
        );
        let all = r.core.store.session_nodes(&sid).unwrap();
        let all = all
            .iter()
            .map(|(_, n)| format!("{:?}", n.body))
            .collect::<String>();
        assert!(all.contains("is not reviewed a third time") && all.contains("ONE question"));
    }
}

//! A fresh session fixes what another Theseus session left (issue 150), through a whole core.
//!
//! Every fake Jev here answers `reversible`, so a hold is the one-way floor's and what a test reads is whether the
//! file's bytes were known to be Theseus's own. Each allowed case sits beside its held one: the other session at rest,
//! and the same session with a turn, or a task, running; the file as that session's edit left it, and the same file
//! changed since; the bytes from before the edit kept, and the same edit with them gone.

use super::*;
use crate::rewind::{Before, PreImage};
use theseus_kernel::{Authority, TurnEnd, TurnGuard, Wake};

impl Rig {
    /// `sid` with an execution of its own, as its first turn opens one, and a turn running on it.
    pub(super) fn at_work(&self, sid: &str) -> TurnGuard {
        let e = self
            .core
            .kernel
            .open_execution(
                sid,
                SessionKind::Conversation,
                Authority {
                    principal: "test".into(),
                    delegated_by: None,
                    ceilings: std::collections::BTreeMap::new(),
                },
                None,
                None,
            )
            .unwrap();
        let mut rec = self
            .core
            .store
            .get_session::<SessionRecord>(sid)
            .unwrap()
            .unwrap();
        rec.execution_id = Some(e.id.clone());
        self.core.store.put_session(sid, &rec).unwrap();
        self.core.kernel.admit_input(&e.id).unwrap()
    }

    /// The one call ran, and nothing was held.
    fn ran(&self, why: &str) {
        assert_eq!(self.bytes(), NOW, "{why}: the fix ran");
        let held = self.rows("tool.held");
        assert!(held.is_empty(), "{why}: {held:?}");
        assert_eq!(self.words_sent()[0].1, "read_this_session", "{why}");
    }

    /// The one call was held by the floor, the file as it was; what the model read.
    fn floored(&self, sid: &str, was: &str, why: &str) -> String {
        assert_eq!(self.bytes(), was, "{why}: the call did not run");
        let held = self.rows("tool.held");
        assert_eq!(held.len(), 1, "{why}: {held:?}");
        assert_eq!(held[0]["floored"], true, "{why}: {held:?}");
        assert_eq!(self.words_sent()[0].1, "outside_repo", "{why}");
        self.results(sid).remove(0).1
    }

    /// The pre-image the target's last edit left, changed by `change` and written again as a newer record.
    fn left_again(&self, sid: &str, change: impl FnOnce(&mut PreImage)) {
        let mut last = crate::rewind::rows(&self.core.store, sid)
            .unwrap()
            .pop()
            .unwrap()
            .1;
        last.call_id = "toolu_again".into();
        change(&mut last);
        let rec = last.record(0).unwrap();
        self.core.store.append(&[rec]).unwrap();
    }
}

/// **A file that is exactly what another session's last edit left is fixed without a hold** (issue 150; the owner: "I
/// think that's fine"): the fresh session never read it, and the other session is at rest, whether it never ran a turn
/// on this kernel or its turn ended.
#[tokio::test(flavor = "multi_thread")]
async fn a_fresh_session_fixes_what_a_session_at_rest_left() {
    let (r, _) = edited_by_its_session();
    let sid = r.session();
    r.turn(&sid).await;
    r.ran("the other session never took a turn");

    let (r, other) = edited_by_its_session();
    let turn = r.at_work(&other);
    let end = TurnEnd::Wait { wake: Wake::Input };
    r.core.kernel.end_turn(turn, end).unwrap();
    let sid = r.session();
    r.turn(&sid).await;
    r.ran("the other session's turn ended");
    // The fresh session's own record keeps the other session's text, so its rewind brings that back.
    let kept = crate::rewind::rows(&r.core.store, &sid).unwrap();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(
        matches!(&kept[0].1.before, Before::Kept { digest, .. } if *digest == crate::blobs::digest(WAS.as_bytes())),
        "{kept:?}"
    );
}

/// **It is still held while that other session is at work, and the refusal names it**: a turn running there, and the
/// same session with its turn ended and a task of its own still to run.
#[tokio::test(flavor = "multi_thread")]
async fn while_the_other_session_is_at_work_the_call_is_held_and_names_it() {
    let (r, other) = edited_by_its_session();
    let _turn = r.at_work(&other);
    let sid = r.session();
    r.turn(&sid).await;
    let said = r.floored(&sid, WAS, "a turn runs there");
    assert!(
        said.contains(&other) && said.contains("it has a turn running"),
        "{said}"
    );

    let (r, other) = edited_by_its_session();
    let turn = r.at_work(&other);
    let end = TurnEnd::Wait { wake: Wake::Input };
    r.core.kernel.end_turn(turn, end).unwrap();
    r.core
        .task_start(
            &theseus_protocol::task_start::TaskStartParams {
                brief: "Count the boats at dawn".into(),
                home: Some(other.clone()),
                budget_usd: Some(0.25),
                start_after_ms: Some(3_600_000),
                ..Default::default()
            },
            crate::approval::Answerer {
                label: "the CLI".into(),
                surface: crate::approval::Surface::Cli,
                discord: None,
                agent: None,
            },
        )
        .unwrap();
    let sid = r.session();
    r.turn(&sid).await;
    let said = r.floored(&sid, WAS, "a task of it has not ended");
    assert!(
        said.contains(&other) && said.contains("it has a task running"),
        "{said}"
    );
}

/// A stop that keeps the session's background job (Esc's, `keep_jobs`) leaves it waiting on input like one at rest, with
/// its job still running, perhaps on this very file (review r1): the call is held and the refusal says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_the_other_session_left_running_holds_the_call() {
    let (r, other) = edited_by_its_session();
    let turn = r.at_work(&other);
    let id = turn.execution_id.clone();
    let k = &r.core.kernel;
    let job = theseus_kernel::gate::Proposal {
        tool: "proc.run".into(),
        args: json!({"argv": ["sleep", "600"], "background": true}),
        resource: None,
        policy_context: json!({}),
    };
    let once = theseus_kernel::RetryClass::SafeToRepeat;
    let a = k.plan_action(&turn, &job, once, None, 0).unwrap();
    k.authorize(&a.correlation_id, &job, None).unwrap();
    let corr = k.dispatch(&a.correlation_id, None).unwrap().correlation_id;
    let end = TurnEnd::Wait { wake: Wake::Input };
    k.end_turn(turn, end).unwrap();
    let e = k.execution(&id).unwrap().unwrap();
    assert!(matches!(e.wake, Some(Wake::Input)), "{:?}", e.wake);
    assert_eq!(e.outstanding, [corr]);
    let sid = r.session();
    r.turn(&sid).await;
    let said = r.floored(&sid, WAS, "a job it left runs on");
    assert!(
        said.contains(&other) && said.contains("it has a job running"),
        "{said}"
    );
}

/// A stop that could not verify the job's end settles its call, so the session looks at rest with the process perhaps
/// still there (review r2): held, however much the session has done since (review r3); and let go once the stop is
/// verified, so an old stop holds nothing for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_that_was_never_verified_holds_the_call_until_it_is() {
    use theseus_kernel::{Verdict, VerifiedBy};
    for verified in [false, true] {
        let (r, other) = edited_by_its_session();
        let turn = r.at_work(&other);
        let k = &r.core.kernel;
        let job = theseus_kernel::gate::Proposal {
            tool: "proc.run".into(),
            args: json!({"argv": ["sleep", "600"], "background": true}),
            resource: None,
            policy_context: json!({}),
        };
        let once = || theseus_kernel::RetryClass::SafeToRepeat;
        let a = k.plan_action(&turn, &job, once(), None, 0).unwrap();
        k.authorize(&a.correlation_id, &job, None).unwrap();
        k.dispatch(&a.correlation_id, None).unwrap();
        // More calls than a page of records, each settled.
        for _ in 0..90 {
            let b = k.plan_action(&turn, &job, once(), None, 0).unwrap();
            k.authorize(&b.correlation_id, &job, None).unwrap();
            k.dispatch(&b.correlation_id, None).unwrap();
            let how = Verdict::verified_as(VerifiedBy::Pidns, Some(1));
            k.cancel_verified(&b.correlation_id, Some(&how)).unwrap();
        }
        // The stop reached it before its process was known, then found out, or never did.
        k.cancel_unsupported(&a.correlation_id, "its pid was not known")
            .unwrap();
        if verified {
            let how = Verdict::verified_as(VerifiedBy::Pidns, Some(1));
            k.cancel_corrected(&a.correlation_id, &how).unwrap();
        }
        // The turn reads its calls' ends, as every turn does, and parks: nothing of its state says more.
        k.take_results(&turn).unwrap();
        let end = TurnEnd::Wait { wake: Wake::Input };
        k.end_turn(turn, end).unwrap();
        let e = k.execution(&a.execution_id).unwrap().unwrap();
        assert_eq!(e.state, theseus_kernel::ExecState::Waiting);
        assert!(matches!(e.wake, Some(Wake::Input)), "{:?}", e.wake);
        assert!(e.outstanding.is_empty(), "settled either way");
        let sid = r.session();
        r.turn(&sid).await;
        match verified {
            true => r.ran("the stop was verified"),
            false => {
                let said = r.floored(&sid, WAS, "its end was never verified");
                assert!(said.contains("it has a job running"), "{said}");
            }
        }
    }
}

/// A session whose state cannot be read counts as at work: nothing says it has finished.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_whose_state_cannot_be_read_counts_as_at_work() {
    let (r, other) = edited_by_its_session();
    // The same edit, by a session with no record.
    r.left_again(&other, |p| p.session_id = "ses_nobody".into());
    let sid = r.session();
    r.turn(&sid).await;
    let said = r.floored(&sid, WAS, "no record of it");
    assert!(
        said.contains("ses_nobody") && said.contains("a state that could not be read"),
        "{said}"
    );
}

/// **What was held stays held** (the issue's third line): the file changed by anyone since the edit; the bytes from
/// before the edit not kept, or never kept; and a file a restore put back, whose text is what was there before an edit
/// and may be a person's. None of these refusals names a session: there is none to wait for.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_since_lost_bytes_and_a_restore_are_held_as_before() {
    let person = "someone's own work, written after the edit\n";
    let gone = |r: &Rig| {
        for e in std::fs::read_dir(crate::rewind::blobs_in(r.core.store.dir()).dir())
            .unwrap()
            .flatten()
        {
            std::fs::remove_file(e.path()).unwrap();
        }
    };
    type Change<'a> = Box<dyn Fn(&Rig, &str) + 'a>;
    let cases: [(&str, &str, Change); 5] = [
        (
            "changed since",
            person,
            Box::new(|r, _| std::fs::write(&r.target, person).unwrap()),
        ),
        ("the kept bytes are gone", WAS, Box::new(|r, _| gone(r))),
        (
            "too big to keep",
            WAS,
            Box::new(|r, s| r.left_again(s, |p| p.before = Before::TooBig { bytes: 2 << 20 })),
        ),
        (
            "never kept",
            WAS,
            Box::new(|r, s| r.left_again(s, |p| p.before = Before::Unread { why: "no".into() })),
        ),
        (
            "a restore put it back",
            WAS,
            Box::new(|r, s| r.left_again(s, |p| p.tool = "files.restore".into())),
        ),
    ];
    for (why, was, change) in cases {
        let (r, other) = edited_by_its_session();
        change(&r, &other);
        let sid = r.session();
        r.turn(&sid).await;
        let said = r.floored(&sid, was, why);
        assert!(!said.contains(&other), "{why}: {said}");
    }
}

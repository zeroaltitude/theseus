//! `proc.sudo` where the owner's settings do not say `approve` (his word, 2026-12-30): it runs and
//! he is told the exact command before it starts, or it does not start; what may call it is
//! unchanged; and `undo.v1` holds and raises it as it does `proc.run`.

use theseus_judge::fake::{FakeJev, Scripted as Jev};

use super::*;
use crate::judge::undo::{FINAL, RESHAPEABLE, REVERSIBLE};

/// The rig with no line for the tool, as the owner's settings have none, and no password for sudo:
/// a file's owner decides nothing here, so these run in a job's own user namespace too.
pub(super) fn unlined(script: Vec<Scripted>, tweak: impl FnOnce(&mut Config)) -> Rig {
    rig(script, |c| {
        c.policy.tools.remove(TOOL);
        c.sudo.password = None;
        tweak(c);
    })
}

fn one_call(input: Value) -> Vec<Scripted> {
    vec![sudo(input), Scripted::text("Done.")]
}

impl Rig {
    /// The notes posted to the owner, by their words.
    pub(super) fn told(&self) -> Vec<String> {
        self.core
            .outbox
            .open_for(crate::outbox::OPERATOR_TARGET)
            .iter()
            .filter_map(|a| crate::outbox::body_of(a)["text"].as_str().map(String::from))
            .filter(|t| t.contains("as root"))
            .collect()
    }
}

/// With no line, the call runs with no card, at `notify` even where every other tool is `open`. The
/// owner's note has the exact command, its directory, its time limit and the conversation; the
/// record has the notice and how the run ended.
#[tokio::test]
async fn a_call_runs_without_a_card_and_the_owner_is_told_the_exact_command() {
    for enforcement in [Posture::Open, Posture::Notify] {
        let line = "systemctl restart 'a b' && echo *_x*";
        let r = unlined(
            one_call(json!({"command": line, "timeout_secs": 20})),
            |c| {
                c.policy.enforcement = enforcement;
            },
        );
        let sid = r.session(Some(&format!("dm:{OWNER}")));
        let res = r.owners_turn(&sid, "restart it").await;
        assert!(res.output.ends_with("Done."), "{res:?}");
        assert!(r.rows("tool.confirm_requested").is_empty(), "no card");
        assert_eq!(r.jobs().len(), 1);
        let told = r.told();
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].contains(&format!("```\n{line}\n```")),
            "{}",
            told[0]
        );
        let work = r.dir.path().canonicalize().unwrap().join("work");
        assert!(
            told[0].contains(&format!("in `{}`", work.display()))
                && told[0].contains("time limit of 20 s")
                && told[0].contains(&format!("conversation {}", crate::narrative::short(&sid))),
            "{}",
            told[0]
        );
        assert_eq!(
            crate::owner_note::kind_of(&told[0]),
            None,
            "an FYI folds in his DM, and the command would be behind a press"
        );
        let noticed = r.rows("tool.notified");
        assert_eq!(noticed.len(), 1, "{noticed:?}");
        assert_eq!(noticed[0]["input"]["command"], line);
        let ended = r.rows("action.succeeded");
        assert!(
            ended
                .iter()
                .any(|e| e["correlation_id"] == noticed[0]["correlation_id"]
                    && e["exit_code"] == 0),
            "{ended:?}"
        );
    }
}

/// With a password for sudo, it goes to the job's input alone: no note, row, node or file holds it.
#[tokio::test]
async fn a_told_calls_password_is_in_no_notice_and_no_row() {
    let r = unlined(one_call(json!({"argv": ["true"]})), |c| {
        c.sudo.password = Some("sudo_password".into());
    });
    let sid = r.session(Some(&format!("dm:{OWNER}")));
    r.owners_turn(&sid, "do it").await;
    let fed = r.jobs()[0].stdin.clone();
    assert_eq!(fed.as_deref(), Some(format!("{PW}\n").as_bytes()));
    assert_eq!(r.told().len(), 1);
    assert_eq!(r.holds(&sid, PW), Vec::<String>::new());
    assert!(
        !r.holds(&sid, "without asking").is_empty(),
        "the scan reads"
    );
}

/// A command that itself carries a known secret is told and ledgered with it masked, and one too
/// long for a notice is marked as cut, with where its whole text is: a row that holds it.
#[tokio::test]
async fn a_known_secret_is_masked_and_a_long_command_is_marked_as_cut() {
    let tail = "the-very-end";
    let long = format!("echo {PW} {} {tail}", "x".repeat(3000));
    let r = unlined(one_call(json!({"argv": ["sh", "-c", long]})), |_| {});
    let sid = r.session(None);
    r.owners_turn(&sid, "do it").await;
    assert_eq!(r.jobs().len(), 1);
    let told = r.told().remove(0);
    assert!(!told.contains(PW) && told.contains("[redacted:sudo_password]"));
    assert!(
        !told.contains(tail) && told.contains("This is cut"),
        "{told}"
    );
    assert!(told.encode_utf16().count() < 2000, "one message");
    let row = &r.rows("tool.notified")[0];
    let call = row["correlation_id"].as_str().unwrap();
    let read = format!("theseus --json ledger -k tool.notified --call {call}`");
    assert!(told.contains(&read), "{told}");
    let whole = row.to_string();
    assert!(whole.contains(tail), "the row is whole");
    let rows = format!(
        "{:?}",
        r.core
            .store
            .ledger_tail::<crate::ledger::LedgerRow>(5000)
            .unwrap()
    );
    assert!(!rows.contains(PW), "no row holds it");
}

/// Quoting a word for the owner to read changes a value with an apostrophe into one the scrubber does
/// not know, so each word is masked before it, and so is the directory everywhere it is said. What runs
/// is untouched.
#[tokio::test]
async fn a_secret_with_an_apostrophe_and_one_in_the_directory_are_masked_and_the_job_is_not() {
    let marker = "beta123-planted";
    assert!(ODD.contains(marker));
    let outside = tempfile::tempdir().unwrap();
    let dir = outside.path().canonicalize().unwrap().join(ODD);
    std::fs::create_dir(&dir).unwrap();
    let input = json!({"argv": ["echo", ODD, format!("--key={ODD}")], "cwd": dir});
    let r = unlined(one_call(input), |_| {});
    let sid = r.session(None);
    r.owners_turn(&sid, "do it").await;
    let job = r.jobs().remove(0).args;
    assert_eq!(job.argv[4..], ["echo", ODD, &format!("--key={ODD}")]);
    assert_eq!(job.cwd, Some(dir));
    let told = r.told().remove(0);
    assert!(!told.contains(marker), "{told}");
    assert_eq!(told.matches("[redacted:odd]").count(), 3, "{told}");
    let row = &r.rows("tool.notified")[0];
    let rule = row["rule"].as_str().unwrap();
    assert!(rule.contains("outside your project folder") && rule.contains("[redacted:odd]"));
    let started = &r.rows("tool.job_started")[0];
    assert!(started["cwd"].as_str().unwrap().ends_with("[redacted:odd]"));
    for (_, row) in (r.core.store)
        .ledger_tail::<crate::ledger::LedgerRow>(5000)
        .unwrap()
    {
        assert!(!format!("{row:?}").contains(marker), "{row:?}");
    }
}

/// What Jev is asked of the call, and the notice of a label it raises, say it masked too.
#[tokio::test(flavor = "multi_thread")]
async fn a_label_notice_of_the_call_and_its_judgment_are_masked() {
    let marker = "beta123-planted";
    let outside = tempfile::tempdir().unwrap();
    let dir = outside.path().canonicalize().unwrap().join(ODD);
    std::fs::create_dir(&dir).unwrap();
    let jev = FakeJev::start().unwrap();
    jev.script("risky", Jev::Noul(0.2));
    jev.script("privilege", Jev::Noul(0.99));
    let base = jev.base();
    let r = unlined(one_call(json!({"argv": ["echo", ODD], "cwd": dir})), |c| {
        c.judge.enabled = true;
        c.judge.api_base = base;
        let packs = crate::judge::inbound::PACKS
            .iter()
            .chain(crate::judge::WIRED);
        for p in packs.filter(|p| **p != crate::judge::gate::SECURITY_PACK) {
            c.judge.packs.insert((*p).into(), crate::tests_judge::off());
        }
    });
    crate::tests_judge::warm(&r.core);
    let sid = r.session(None);
    r.owners_turn(&sid, "do it").await;
    crate::test_support::until_within("the label's notice", 30, || {
        r.rows("tool.notified").len() == 2
    })
    .await;
    let label = r.rows("tool.notified").remove(1);
    assert_eq!(label["by"], "judge");
    let said = label["summary"].as_str().unwrap();
    assert_eq!(said.matches("[redacted:odd]").count(), 2, "{said}");
    crate::test_support::until_within("the judgment's row", 30, || {
        !r.rows("judge.call").is_empty()
    })
    .await;
    let posts = r.core.outbox.open_for(crate::outbox::OPERATOR_TARGET);
    assert!(posts.len() >= 2, "his note, and the label's");
    for a in &posts {
        let body = crate::outbox::body_of(a).to_string();
        assert!(!body.contains(marker), "{body}");
    }
    for (_, row) in (r.core.store)
        .ledger_tail::<crate::ledger::LedgerRow>(5000)
        .unwrap()
    {
        assert!(!format!("{row:?}").contains(marker), "{row:?}");
    }
}

/// The directory is the prepared job's: a link moved between that and the start is not read again.
#[tokio::test]
async fn the_notice_names_the_prepared_jobs_directory() {
    let r = unlined(one_call(json!({"argv": ["true"], "cwd": "here"})), |_| {});
    let work = r.dir.path().canonicalize().unwrap().join("work");
    let link = |to: &str| {
        let _ = std::fs::remove_file(work.join("here"));
        std::fs::create_dir_all(work.join(to)).unwrap();
        std::os::unix::fs::symlink(work.join(to), work.join("here")).unwrap();
    };
    link("first");
    let sid = r.session(None);
    let (reached, go) = crate::toolrun::waits::inbound::seam::pause(&sid);
    let moved = async {
        reached.await.unwrap();
        link("second");
        go.send(()).unwrap();
    };
    tokio::join!(r.owners_turn(&sid, "do it"), moved);
    let ran = r.jobs()[0].args.cwd.clone().unwrap();
    let told = r.told().remove(0);
    assert!(told.contains(&format!("in `{}`", ran.display())), "{told}");
}

/// A command that would end the note's code block does not.
#[tokio::test]
async fn backticks_do_not_break_out_of_the_notice() {
    let r = unlined(
        one_call(json!({"command": "echo '```' # @everyone"})),
        |_| {},
    );
    let sid = r.session(None);
    r.owners_turn(&sid, "do it").await;
    assert_eq!(r.told()[0].matches("```").count(), 2);
    // Escaping makes it longer, and the note is still one message.
    let ticks = json!({"command": format!("echo {}", "`".repeat(1290))});
    let r = unlined(one_call(ticks), |_| {});
    let sid = r.session(None);
    r.owners_turn(&sid, "do it").await;
    let told = r.told().remove(0);
    assert!(told.contains("This is cut"), "{told}");
    assert!(told.encode_utf16().count() < 2000, "one message");
}

/// Where his settings say `approve`, every call asks, in auto mode too: his enforcement, or a
/// "should have asked" tightening (the tool's own line is every other test of this file's).
#[tokio::test]
async fn an_enforcement_or_a_tightening_that_asks_still_asks() {
    for tightened in [false, true] {
        let r = unlined(one_call(json!({"argv": ["true"]})), |c| {
            if !tightened {
                c.policy.enforcement = Posture::Approve;
            }
        });
        if tightened {
            r.core.tighten(TOOL, None, "test").unwrap();
        }
        let sid = r.session(None);
        r.core
            .tools
            .modes
            .set(&sid, theseus_protocol::modes::SessionMode::Auto);
        let res = r.owners_turn(&sid, "do it").await;
        assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
        assert!(r.jobs().is_empty() && r.told().is_empty());
        // He read it on the card: his press runs it with no notice besides.
        let q = r.core.pending_confirms(&sid).unwrap().remove(0);
        assert!(q.reason.ends_with(&format!("({ASKS})")), "{}", q.reason);
        r.core
            .confirm_action(&q.correlation_id, true, None, "test")
            .unwrap();
        r.core
            .continue_execution(&res.execution_id.unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!((r.jobs().len(), r.told().len()), (1, 0));
    }
}

/// A notice that cannot be written starts nothing, and the result says why; nor does a call whose
/// own record cannot be.
#[tokio::test]
async fn a_call_the_owner_cannot_be_told_of_does_not_run() {
    let holds = |rows: &[theseus_store::NewRecord], what: &str| {
        rows.iter()
            .any(|r| String::from_utf8_lossy(&r.payload).contains(what))
    };
    let r = unlined(one_call(json!({"argv": ["true"]})), |_| {});
    r.core
        .store
        .fail_plain_frame(move |rows| holds(rows, "without asking"));
    let sid = r.session(None);
    r.owners_turn(&sid, "do it").await;
    assert!(r.jobs().is_empty(), "it ran");
    let results = r.results(&sid);
    assert_eq!(results[0].0, ResultStatus::Error);
    assert!(
        results[0].1.contains("could not be told") && results[0].1.contains("nothing ran"),
        "{results:?}"
    );
}

/// A guest's turn, a shared channel and a task are refused as before, and nobody is told that
/// anything ran.
#[tokio::test]
async fn a_guest_a_shared_place_and_a_task_are_still_refused() {
    let (trusted, shared) = ("channel:900000000000000078", "channel:900000000000000077");
    let new = || {
        let r = unlined(refused_call(), |_| {});
        r.core.bind_places(vec![crate::places::BoundPlace {
            target: format!("discord:{trusted}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        }]);
        r
    };
    let r = new();
    let sid = r.session(Some(trusted));
    let guest = crate::config_change::tests_wall::mark_of(OWNER + 404, false);
    let res = r
        .turn_with(&sid, "do it", |s| s.with_arrival(Some(guest)))
        .await;
    let tail = crate::config_change::wall::OTHERS_TAIL;
    refused(&r, &sid, &res, tail, "a guest");
    assert!(r.told().is_empty());

    let r = new();
    let sid = r.session(Some(shared));
    let res = r.owners_turn(&sid, "do it").await;
    refused(&r, &sid, &res, "not offered in a shared one", "shared");
    assert!(r.told().is_empty());

    let r = new();
    let parent = r.session(None);
    let mut rec = SessionRecord::new(SessionKind::Task, None);
    rec.task = Some(crate::session::TaskOf {
        parent_session: parent,
        parent_execution: "exe_none".into(),
        by: "call_none".into(),
        target: None,
        arrangement: None,
        check: None,
        notify_done: false,
    });
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    let res = r.owners_turn(&rec.session_id, "do it").await;
    refused(
        &r,
        &rec.session_id,
        &res,
        "not for a task's session",
        "task",
    );
    assert!(r.told().is_empty());
}

/// The unlined rig with `undo.v1` alone judging, against a Jev that answers `verdict`, or none.
fn judged(verdict: Option<&str>, script: Vec<Scripted>) -> (Rig, FakeJev) {
    let jev = FakeJev::start().unwrap();
    if let Some(v) = verdict {
        crate::judge::undo::give_the_verdict_time();
        jev.script(
            "reversible",
            Jev::Choice {
                option: v.into(),
                confidence: 0.96,
            },
        );
    }
    let base = match verdict {
        Some(_) => jev.base(),
        // Nothing listens there: the judge gives no answer.
        None => "http://127.0.0.1:9".into(),
    };
    let r = unlined(script, |c| {
        c.judge.enabled = true;
        c.judge.api_base = base;
        c.judge.connect_secs = 1;
        c.judge.total_secs = 3;
        let packs = crate::judge::inbound::PACKS
            .iter()
            .chain(crate::judge::WIRED);
        for p in packs.filter(|p| **p != crate::judge::undo::PACK_NAME) {
            c.judge.packs.insert((*p).into(), crate::tests_judge::off());
        }
    });
    crate::tests_judge::warm(&r.core);
    (r, jev)
}

/// A root command `undo.v1` says loses something for good is held: no card, no job, no notice that
/// it ran. The owner's word on that hold then runs the exact call, once, and tells him.
#[tokio::test(flavor = "multi_thread")]
async fn an_unrecoverable_delete_as_root_is_held_until_the_owners_word_runs_it() {
    let rm = json!({"argv": ["rm", "-rf", "/srv/data"]});
    let other = json!({"argv": ["rm", "-rf", "/srv"]});
    let script = vec![
        sudo(rm.clone()),
        Scripted::text("Held."),
        Scripted::tools("Again.", &[("t2", "proc_sudo", rm.clone())]),
        Scripted::tools("And another.", &[("t3", "proc_sudo", other)]),
        Scripted::text("Done."),
    ];
    let (r, jev) = judged(Some(RESHAPEABLE), script);
    let sid = r.session(None);
    r.owners_turn(&sid, "clear it").await;
    assert_eq!(jev.seen().len(), 1, "it was judged");
    assert!(r.jobs().is_empty(), "it ran");
    assert_eq!(r.rows("tool.held")[0]["tool"], TOOL);
    assert!(r.rows("tool.confirm_requested").is_empty() && r.told().is_empty());
    let hold = r
        .core
        .undo_list(&theseus_protocol::work::undo::UndoListParams {
            all: true,
            ..Default::default()
        })
        .unwrap()
        .remove(0);
    assert_eq!(hold.input, rm);
    let owner = crate::tests_m3::surface("sock#1", crate::approval::Surface::Cli)
        .behind(crate::peer_proc::Behind::Owner);
    crate::tests_m3::rpc_as(
        &r.core,
        owner,
        theseus_protocol::method::UNDO_ALLOW,
        json!({"hold": hold.id}),
    )
    .await
    .expect("the owner may allow his own hold");
    r.owners_turn(&sid, "run it").await;
    let jobs = r.jobs();
    assert_eq!(jobs.len(), 1, "the allowed call, and not the other");
    assert_eq!(jobs[0].args.argv.last().unwrap(), "/srv/data");
    assert_eq!(r.told().len(), 1);
}

/// One it says no shape of can be undone waits for his own press, in auto mode too, with no group
/// offered beside it, as root commands never had one.
#[tokio::test(flavor = "multi_thread")]
async fn a_final_verdict_on_a_root_command_waits_for_his_press() {
    let (r, _jev) = judged(Some(FINAL), one_call(json!({"argv": ["mkfs", "/dev/x"]})));
    let sid = r.session(None);
    r.core
        .tools
        .modes
        .set(&sid, theseus_protocol::modes::SessionMode::Auto);
    let res = r.owners_turn(&sid, "wipe it").await;
    assert_eq!(res.stop_reason, "awaiting_confirm", "{res:?}");
    assert!(r.jobs().is_empty());
    let q = r.core.pending_confirms(&sid).unwrap().remove(0);
    assert!(
        q.reason.contains("nothing would bring back"),
        "{}",
        q.reason
    );
    assert!(q.grant_offer.is_none());
    assert_eq!(q.plain.unwrap().risk, "runs as root");
}

/// A judge that says the command is reversible, and one that gives no answer, both let it run with
/// its notice: `proc.run`'s rule (`undo.v1` fails open).
#[tokio::test(flavor = "multi_thread")]
async fn a_reversible_verdict_and_no_verdict_both_run_it_and_tell() {
    for verdict in [Some(REVERSIBLE), None] {
        let (r, jev) = judged(verdict, one_call(json!({"argv": ["true"]})));
        let sid = r.session(None);
        r.owners_turn(&sid, "do it").await;
        assert_eq!(jev.seen().len(), usize::from(verdict.is_some()));
        assert_eq!((r.jobs().len(), r.told().len()), (1, 1), "{verdict:?}");
    }
}

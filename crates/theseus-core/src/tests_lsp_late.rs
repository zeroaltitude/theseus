//! An edit's errors that come after its result (issue 143): they ride on the session's next result, whatever its tool,
//! past that result's own cap; a second edit of the same file does not throw them away; and no edit waits for a check
//! after a save that its server does not run.

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};
use theseus_lsp::fake::{Config as FakeConfig, Diagnostics};

use crate::provider::Scripted;
use crate::tests_lsp_edits::{edit, result_of, rig, session, turn};

const LATE: &str = "Diagnostics that arrived since an earlier edit:";

/// The fake answers a pull `slow_ms` late, past the edit's own wait.
fn slow(slow_ms: u64) -> FakeConfig {
    FakeConfig {
        diagnostics: Diagnostics::Pull,
        slow_ms,
        ..FakeConfig::default()
    }
}

fn quick(cfg: &mut crate::Config, _: &Path) {
    cfg.lsp.edit_wait_ms = 100;
    cfg.tools.defer.enabled = false;
}

fn then(id: &str, tool: &str, input: Value) -> Vec<Scripted> {
    vec![
        Scripted::tools("Next.", &[(id, tool, input)]),
        Scripted::text("Done."),
    ]
}

/// The edit's result says its errors are pending; a file read (whose result is cut at its cap) and a job each come
/// next: the first after they arrive carries them whole, after its own text, and the one after it nothing.
#[tokio::test]
async fn late_errors_ride_the_next_result_of_any_tool() {
    let sleep = json!({"argv": ["sleep", "0.6"]});
    for (tool, input, own) in [
        ("fs_read", json!({"path": "long.txt"}), "     1\tline"),
        ("proc_run", json!({"argv": ["echo", "built"]}), "built"),
        ("time_wait", json!({"seconds": 1}), ""),
    ] {
        let mut script = edit("e1", "a.fake", "let y = 2\n", "ERROR 2\n");
        script.extend(then("w1", "proc_run", sleep.clone()));
        script.extend(then("n1", tool, input.clone()));
        script.extend(then("n2", "fs_read", json!({"path": "b.fake"})));
        let r = rig(script, slow(300), |cfg, w| {
            quick(cfg, w);
            cfg.policy.enforcement = crate::policy::Posture::Open;
            std::fs::write(w.join("long.txt"), "line of text\n".repeat(40_000)).unwrap();
        });
        let sid = session(&r.core, None);
        turn(&r.core, &sid, "edit").await;
        let (text, _) = result_of(&r.core, &sid, "e1");
        assert!(
            text.contains("pending: fake had not answered for it within 100 ms"),
            "{text}"
        );
        for _ in 0..3 {
            turn(&r.core, &sid, "go on").await;
        }
        // It may have come while the sleep still ran: then the sleep's own result, the next one, has it.
        let (slept, _) = result_of(&r.core, &sid, "w1");
        let (next, meta) = result_of(&r.core, &sid, "n1");
        let (last, _) = result_of(&r.core, &sid, "n2");
        assert!(next.contains(own), "{tool}: {next}");
        let with: Vec<&String> = [&slept, &next, &last]
            .into_iter()
            .filter(|t| t.contains(LATE))
            .collect();
        assert_eq!(with.len(), 1, "{tool}: said once: {slept}\n{next}\n{last}");
        assert!(!last.contains(LATE), "{tool}: {last}");
        assert!(
            with[0].contains("(fake): 2 errors") && with[0].matches("planted error").count() == 2,
            "{tool}: {}",
            with[0]
        );
        if next.contains(LATE) {
            assert_eq!(meta["lsp"]["arrived"]["errors"], 2, "{tool}: {meta}");
        }
    }
}

/// Two edits of one file, the first's report come and unsaid when the second is made, whose own is pending too: the
/// first's is said with the second edit, as one of an earlier text, and the second's follows.
#[tokio::test]
async fn a_second_edit_of_the_file_does_not_throw_the_first_ones_errors_away() {
    let board_of = |fake: FakeConfig| {
        let r = rig(vec![], fake, quick);
        let board = r.core.tools.lsp.clone().unwrap();
        (r, board)
    };
    let (r, board) = board_of(slow(400));
    let a = r.work.join("a.fake");
    let ctx = r.core.tools.ctx.clone();
    let meta = json!({"path": a});
    let write = |text: &str| std::fs::write(&a, text).unwrap();
    write("ERROR one\nERROR two\n");
    let first = board
        .attach("s1", "tu_1", "fs.edit", true, &meta, &ctx)
        .await
        .unwrap();
    assert_eq!(first.meta["freshness"], "pending");
    tokio::time::sleep(Duration::from_millis(900)).await;
    write("fine\n");
    let second = board
        .attach("s1", "tu_2", "fs.edit", true, &meta, &ctx)
        .await
        .unwrap();
    assert_eq!(second.meta["freshness"], "pending");
    assert!(
        second.text.contains(LATE)
            && second
                .text
                .contains("(fake): 2 errors (of its text before your last edit)"),
        "{}",
        second.text
    );
    tokio::time::sleep(Duration::from_millis(900)).await;
    let now = board
        .attach("s1", "tu_3", "lsp.hover", true, &json!({}), &ctx)
        .await
        .unwrap();
    assert!(now.text.contains("(fake): no errors"), "{}", now.text);
}

/// The second edit's own report comes with it: it takes the first one's place, which is not said beside it.
#[tokio::test]
async fn an_edits_own_report_takes_an_older_ones_place() {
    let r = rig(vec![], slow(300), quick);
    let board = r.core.tools.lsp.clone().unwrap();
    let a = r.work.join("a.fake");
    let ctx = r.core.tools.ctx.clone();
    let meta = json!({"path": a});
    std::fs::write(&a, "ERROR one\nERROR two\n").unwrap();
    let first = board
        .attach("s1", "tu_1", "fs.edit", true, &meta, &ctx)
        .await;
    assert_eq!(first.unwrap().meta["freshness"], "pending");
    tokio::time::sleep(Duration::from_millis(900)).await;
    // The server is quick now: its next connection is a fresh fake with no delay.
    *r.spawner.cfg.lock().unwrap() = Some(slow(0));
    board.disconnect();
    for _ in 0..100 {
        if board.up().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    std::fs::write(&a, "ERROR one\n").unwrap();
    let second = board
        .attach("s1", "tu_2", "fs.edit", true, &meta, &ctx)
        .await
        .unwrap();
    assert!(second.text.contains("(fake): 1 error"), "{}", second.text);
    assert!(!second.text.contains(LATE), "{}", second.text);
    let none = board
        .attach("s1", "tu_3", "lsp.hover", true, &json!({}), &ctx)
        .await;
    assert!(none.is_none(), "nothing is left to say");
}

/// A late report goes past the result's own cap, so it has one of its own, however many files' reports come at once.
#[tokio::test]
async fn late_reports_together_are_bounded() {
    let errors: String = (0..20)
        .map(|i| format!("ERROR {i} {}\n", "x".repeat(50)))
        .collect();
    let mut script = Vec::new();
    let names: Vec<String> = (0..12).map(|i| format!("f{i}.fake")).collect();
    for (i, n) in names.iter().enumerate() {
        script.extend(edit(&format!("e{i}"), n, "clean\n", &errors));
    }
    script.extend(then("n1", "proc_run", json!({"argv": ["sleep", "1.2"]})));
    script.extend(then("n2", "fs_read", json!({"path": "b.fake"})));
    let r = rig(script, slow(600), |cfg, w| {
        quick(cfg, w);
        cfg.lsp.edit_wait_ms = 1;
        cfg.policy.enforcement = crate::policy::Posture::Open;
        for i in 0..12 {
            std::fs::write(w.join(format!("f{i}.fake")), "clean\n").unwrap();
        }
    });
    // Every report is to come late together, so no turn waits for its own at its end.
    let board = r.core.tools.lsp.as_ref().unwrap();
    board
        .end_wait_ms
        .store(0, std::sync::atomic::Ordering::SeqCst);
    let sid = session(&r.core, None);
    for _ in 0..names.len() + 2 {
        turn(&r.core, &sid, "go on").await;
    }
    let all: Vec<(String, Value)> = ["n1", "n2"]
        .iter()
        .map(|id| result_of(&r.core, &sid, id))
        .collect();
    let (text, meta) = all
        .iter()
        .find(|(t, _)| t.contains(LATE))
        .expect("the reports came late");
    let at = text.find(LATE).unwrap();
    assert!(
        text[at..].chars().count() < crate::lsp::LATE_CHARS + 200,
        "{}",
        text[at..].len()
    );
    assert!(
        text.contains("more not shown"),
        "a count of the rest: {text}"
    );
    assert!(
        meta.to_string().len() < 3 * crate::lsp::LATE_CHARS,
        "{}",
        meta.to_string().len()
    );
}

/// In a shared place an edit gets its own files' errors from a server already connected to, connects to none, and is
/// told of no other file; a report a private place's edit left pending is not said there.
#[tokio::test]
async fn a_shared_place_connects_to_nothing_and_hears_only_of_its_own_edit() {
    use crate::lsp::edits::Who;
    let r = rig(vec![], FakeConfig::default(), |_, _| {});
    let board = r.core.tools.lsp.clone().unwrap();
    let (a, b) = (r.work.join("a.fake"), r.work.join("b.fake"));
    let ctx = r.core.tools.ctx.clone();
    let shared = Who {
        session: "s1",
        private: false,
    };
    let meta = json!({"path": a});
    let none = board.attach_in(shared, "tu_1", "fs.edit", true, &meta, &ctx);
    assert!(none.await.is_none());
    assert_eq!(r.spawner.count(), 0, "an edit there connects to nothing");
    let live = board.live(&board.serves(&a).unwrap().entry).await.unwrap();
    live.client.open(&b).await.unwrap();
    std::fs::write(&b, "ERROR there\n").unwrap();
    let got = board
        .attach_in(shared, "tu_2", "fs.edit", true, &meta, &ctx)
        .await
        .unwrap();
    assert!(got.text.contains("(fake): 1 error"), "{}", got.text);
    assert!(!got.text.contains("Other files"), "{}", got.text);
    let dials = r.spawner.count();
    // The same in a private place names it, unless it is one the session may not read.
    for (floor, named) in [(false, true), (true, false)] {
        std::fs::write(&b, "fine\n").unwrap();
        board
            .attach("s2", "tu_3", "fs.edit", true, &meta, &ctx)
            .await;
        std::fs::write(&b, "ERROR there\n").unwrap();
        let mut ctx = ctx.clone();
        if floor {
            ctx.floor.push(b.clone());
        }
        let got = board
            .attach("s2", "tu_4", "fs.edit", true, &meta, &ctx)
            .await
            .unwrap();
        assert_eq!(
            got.text.contains("Other files: 1 new error"),
            named,
            "{}",
            got.text
        );
    }
    // Its connection gone, a shared place's edit makes no new one.
    board.disconnect();
    for _ in 0..100 {
        if board.up().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let none = board
        .attach_in(shared, "tu_5", "fs.edit", true, &meta, &ctx)
        .await;
    assert!(none.is_none(), "{none:?}");
    assert_eq!(r.spawner.count(), dials);
}

/// What a private place's edit left pending waits for a private result.
#[tokio::test]
async fn a_private_edits_late_report_is_not_said_in_a_shared_place() {
    use crate::lsp::edits::Who;
    let r = rig(vec![], slow(200), quick);
    let board = r.core.tools.lsp.clone().unwrap();
    let ctx = r.core.tools.ctx.clone();
    let meta = json!({"path": r.work.join("a.fake")});
    let first = board
        .attach("s1", "tu_1", "fs.edit", true, &meta, &ctx)
        .await;
    assert_eq!(first.unwrap().meta["freshness"], "pending");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let shared = Who {
        session: "s1",
        private: false,
    };
    let none = board
        .attach_in(shared, "tu_2", "lsp.hover", true, &json!({}), &ctx)
        .await;
    assert!(none.is_none());
    let said = board
        .attach("s1", "tu_3", "lsp.hover", true, &json!({}), &ctx)
        .await;
    assert!(said.unwrap().text.contains(LATE), "kept, not lost");
}

/// A server that runs no check after a save (its broker names no token) costs an edit no wait for one: the answer comes
/// as soon as the server gives it. One that names its token is waited for, and its check's error is in the block.
#[tokio::test]
async fn an_edit_waits_for_a_check_only_where_the_server_runs_one() {
    for (diagnostics, errors) in [(Diagnostics::Pull, 1), (Diagnostics::PullAndCheck, 2)] {
        let fake = FakeConfig {
            diagnostics,
            ..FakeConfig::default()
        };
        let r = rig(vec![], fake, |_, _| {});
        let board = r.core.tools.lsp.clone().unwrap();
        let a = r.work.join("a.fake");
        std::fs::write(&a, "ERROR one\nCHECK two\n").unwrap();
        let t0 = std::time::Instant::now();
        let got = board
            .after_edit("s1", "tu_1", std::slice::from_ref(&a))
            .await
            .unwrap();
        assert_eq!(got.meta["errors"], errors, "{}", got.text);
        if diagnostics == Diagnostics::Pull {
            assert!(
                t0.elapsed() < Duration::from_millis(900),
                "no grace for a check nobody runs: {:?}",
                t0.elapsed()
            );
        }
    }
}

/// A turn that would end over an edit's errors nobody has read goes on once, told which file, and its next result has the
/// server's words; one whose edits are clean ends (issue 162).
#[tokio::test]
async fn a_turn_does_not_end_over_errors_its_edit_made() {
    let note = |core: &crate::Core, sid: &str| -> Vec<String> {
        let author = Some(crate::turn::edit_errors_step::EDIT_ERRORS_AUTHOR);
        let all = core.store.session_nodes(sid).unwrap();
        (all.into_iter())
            .filter(|(_, n)| n.author.as_deref() == author)
            .filter_map(|(_, n)| crate::arrangement::text_of(&n))
            .collect()
    };
    let mut script = edit("e1", "a.fake", "let y = 2\n", "ERROR 2\n");
    script.extend(then("n1", "fs_read", json!({"path": "b.fake"})));
    let r = rig(script, slow(300), quick);
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "edit").await;
    let said = note(&r.core, &sid);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("a.fake (2 errors)") && !said[0].contains("planted error"),
        "a file and a count, none of the server's words: {}",
        said[0]
    );
    let (next, _) = result_of(&r.core, &sid, "n1");
    assert!(
        next.contains(LATE) && next.contains("planted error"),
        "{next}"
    );

    let r = rig(
        edit("e1", "calm.fake", "low", "high"),
        slow(300),
        |cfg, w| {
            quick(cfg, w);
            std::fs::write(w.join("calm.fake"), "low water\n").unwrap();
        },
    );
    let sid = session(&r.core, None);
    turn(&r.core, &sid, "edit").await;
    assert!(note(&r.core, &sid).is_empty());
}

/// A look at the files an edit may have broken says what it found when its time runs out, and how many it did not reach.
#[tokio::test]
async fn a_look_cut_short_keeps_what_it_found() {
    let r = rig(vec![], slow(500), |cfg, w| {
        quick(cfg, w);
        std::fs::write(w.join("tides.fake"), "fn tide_height\n  one\nend\n").unwrap();
        for n in 0..16 {
            let error = if n == 0 {
                "ERROR no such argument\n"
            } else {
                ""
            };
            std::fs::write(
                w.join(format!("u{n:02}.fake")),
                format!("tide_height\n{error}"),
            )
            .unwrap();
        }
    });
    let board = r.core.tools.lsp.clone().unwrap();
    board
        .look_ms
        .store(6000, std::sync::atomic::Ordering::SeqCst);
    let ctx = r.core.tools.ctx.clone();
    let path = r.work.join("tides.fake");
    let diff = "@@ -1,2 +1,2 @@\n-fn tide_heigth\n+fn tide_height\n   one\n";
    let meta = json!({"path": path, "diff": {"path": "tides.fake", "added": 1, "removed": 1, "unified": diff}});
    let _ = (board.attach("s1", "tu_1", "fs.edit", true, &meta, &ctx)).await;
    let unread = board.errors_unsaid("s1", Duration::from_secs(40)).await;
    assert_eq!(unread, [(r.work.join("u00.fake"), 1)]);
    let next = (board.attach("s1", "tu_2", "lsp.hover", true, &json!({}), &ctx)).await;
    let said = next.unwrap().text;
    assert!(
        said.contains("u00.fake:2:1 [F1] planted error") && said.contains("more not looked at"),
        "{said}"
    );
}

/// A turn whose deadline is near does not wait past it for an edit's errors.
#[tokio::test]
async fn a_turn_near_its_deadline_waits_for_no_report() {
    let r = rig(
        edit("e1", "a.fake", "let y = 2\n", "ERROR 2\n"),
        slow(15_000),
        quick,
    );
    let sid = session(&r.core, None);
    let at = std::time::Instant::now() + Duration::from_secs(12);
    crate::turn::clock_step::set_helper_deadline(&sid, at);
    let t0 = std::time::Instant::now();
    turn(&r.core, &sid, "edit").await;
    assert!(t0.elapsed() < Duration::from_secs(9), "{:?}", t0.elapsed());

    // With a little more to go it waits that little, and no longer.
    let r = rig(
        edit("e1", "a.fake", "let y = 2\n", "ERROR 2\n"),
        slow(60_000),
        quick,
    );
    let sid = session(&r.core, None);
    let at = std::time::Instant::now() + Duration::from_secs(18);
    crate::turn::clock_step::set_helper_deadline(&sid, at);
    turn(&r.core, &sid, "edit").await;
    assert!(
        std::time::Instant::now() < at,
        "it ended before its deadline"
    );
}

/// The wait at a turn's end is a stop's to end: the turn ends then, and is not sent on (issue 162).
#[tokio::test]
async fn a_stop_ends_the_wait_for_an_edits_errors() {
    let script = edit("e1", "a.fake", "let y = 2\n", "ERROR 2\n");
    let r = rig(script, slow(15_000), quick);
    let sid = session(&r.core, None);
    let (core, s) = (r.core.clone(), sid.clone());
    let run = tokio::spawn(async move { turn(&core, &s, "edit").await });
    let nodes = || r.core.store.session_nodes(&sid).unwrap();
    // The model has said it is done; the report is ten seconds away and more.
    let done = |n: &crate::node::Node| crate::arrangement::text_of(n).as_deref() == Some("Done.");
    for _ in 0..500 {
        if nodes().iter().any(|(_, n)| done(n)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!run.is_finished(), "it waits for the report");
    let t0 = std::time::Instant::now();
    let open = r.core.kernel.open_executions().unwrap();
    let e = open.into_iter().find(|e| e.session_id == sid).unwrap().id;
    r.core.stop_execution(&e, "test").await.unwrap();
    tokio::time::timeout(Duration::from_secs(8), run)
        .await
        .expect("the stop ends it")
        .unwrap();
    assert!(t0.elapsed() < Duration::from_secs(8));
    let author = Some(crate::turn::edit_errors_step::EDIT_ERRORS_AUTHOR);
    assert!(nodes().iter().all(|(_, n)| n.author.as_deref() != author));
}

/// An edit that changes what a name is has the files that say it looked at, and a later result names the one with an error;
/// an edit of a body has none looked at (issue 162).
#[tokio::test]
async fn an_edit_that_breaks_another_file_says_so() {
    let pulls = FakeConfig {
        diagnostics: Diagnostics::Pull,
        ..FakeConfig::default()
    };
    let r = rig(vec![], pulls, |cfg, w| {
        quick(cfg, w);
        for (name, text) in [
            ("tides.fake", "fn tide_height\n  one\nend\n"),
            ("uses.fake", "tide_height\nERROR no such argument\n"),
            ("clean.fake", "tide_height\n"),
            ("other.fake", "ERROR of its own\n"),
        ] {
            std::fs::write(w.join(name), text).unwrap();
        }
    });
    let board = r.core.tools.lsp.clone().unwrap();
    let ctx = r.core.tools.ctx.clone();
    let path = r.work.join("tides.fake");
    let edited = |diff: &str| json!({"path": path, "diff": {"path": "tides.fake", "added": 1, "removed": 1, "unified": diff}});
    let after = |meta: Value| {
        let (board, ctx) = (board.clone(), ctx.clone());
        async move {
            let _ = (board.attach("s1", "tu_1", "fs.edit", true, &meta, &ctx)).await;
            let unread = board.errors_unsaid("s1", Duration::from_secs(5)).await;
            let next = (board.attach("s1", "tu_2", "lsp.hover", true, &json!({}), &ctx)).await;
            (unread, next.map(|a| a.text).unwrap_or_default())
        }
    };
    let signature = "@@ -1,2 +1,2 @@\n-fn tide_heigth\n+fn tide_height\n   one\n";
    let (unread, said) = after(edited(signature)).await;
    assert_eq!(unread, [(r.work.join("uses.fake"), 1)], "{said}");
    assert!(
        said.contains("This edit changed `tide_height`")
            && said.contains("1 of 2 other files that name it has errors now"),
        "{said}"
    );
    assert!(
        said.contains("uses.fake:2:1 [F1] planted error") && !said.contains("other.fake"),
        "{said}"
    );
    let body = "@@ -1,2 +1,2 @@\n fn tide_height\n-  two\n+  one\n";
    let (unread, said) = after(edited(body)).await;
    assert!(
        unread.is_empty() && !said.contains("This edit changed"),
        "{said}"
    );
}

/// The answer a turn was held at is a draft: the person's reply is the whole answer the model gives after the note, once; one
/// that is not held is the reply as it was (issue 162: both were shown).
#[tokio::test]
async fn a_held_turn_answers_once() {
    let mut script = edit("e1", "a.fake", "let y = 2\n", "ERROR 2\n");
    script.push(Scripted::text("Done, but for two errors that stand."));
    let r = rig(script, slow(300), quick);
    let sid = session(&r.core, None);
    let said = turn(&r.core, &sid, "edit").await;
    assert_eq!(said.reply(), "Done, but for two errors that stand.");
    assert!(said.output.contains("Done.\n"), "kept: {}", said.output);
    let texts: Vec<String> = (r.core.store.session_nodes(&sid).unwrap().iter())
        .filter_map(|(_, n)| crate::arrangement::text_of(n))
        .collect();
    let note = texts.iter().find(|t| t.starts_with("[The harness:"));
    assert!(note.unwrap().contains("end with your whole answer"));

    let calm = edit("e1", "calm.fake", "low", "high");
    let r = rig(calm, slow(300), |cfg, w| {
        quick(cfg, w);
        std::fs::write(w.join("calm.fake"), "low water\n").unwrap();
    });
    let sid = session(&r.core, None);
    assert_eq!(turn(&r.core, &sid, "edit").await.reply(), "Done.");
}

//! `draft.files` on the daemon's own turn: what lands, what does not, and what it costs.

use serde_json::{json, Value};

use super::tests::{rig, rig_with, Rig};
use crate::draft::{DraftFiles, FILES, FILES_MAX, ORDER_MAX_CHARS, PROFILE};
use crate::node::ResultStatus;

/// A daemon whose config has the writing profile, on the rig's own provider, and the directory its tools may write in.
fn drafting() -> (Rig, tempfile::TempDir) {
    drafting_with(|_| {})
}

fn drafting_with(tweak: impl FnOnce(&mut crate::Config)) -> (Rig, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let r = rig_with(|cfg, _| {
        cfg.copy_profile(PROFILE, "haiku");
        cfg.tools.roots = vec![root.display().to_string()];
        tweak(cfg);
    });
    (r, dir)
}

async fn draft(r: &Rig, input: Value) -> (ResultStatus, String) {
    let sid = r.session();
    r.turn_with("draft_files", &sid, input).await;
    r.result(&sid)
}

/// Each file is one call with no tools, told the whole order and its own variant; the files land and the answer says
/// who wrote them, what it cost, and that nobody has checked them.
#[tokio::test]
async fn it_writes_each_file_whole_and_says_nobody_checked() {
    let (r, dir) = drafting();
    r.answers_plain("```python\nprint('tide')\n```");
    let at = |n: &str| dir.path().join(n);
    let (status, said) = draft(
        &r,
        json!({"order": "A script that prints the tide.", "reference": "tide,height",
               "files": [{"path": at("a.py"), "variant": "in feet"}, {"path": at("sub/b.py"), "variant": "in metres"}]}),
    )
    .await;
    assert_eq!(status, ResultStatus::Ok, "{said}");
    for f in ["a.py", "sub/b.py"] {
        assert_eq!(std::fs::read_to_string(at(f)).unwrap(), "print('tide')\n");
    }
    assert!(said.contains("Drafted 2 of 2 files"), "{said}");
    assert!(
        said.contains("created, 1 lines") && said.contains('$'),
        "{said}"
    );
    assert!(
        said.contains("Nobody has read, run or tested these files"),
        "{said}"
    );
    let asked = r.asked_plain();
    assert_eq!(asked.len(), 2);
    for (q, own) in asked.iter().zip(["in feet", "in metres"]) {
        assert!(q.tools.is_empty());
        let all = q.messages[0].to_string();
        for part in ["prints the tide", "tide,height", own] {
            assert!(all.contains(part), "{part}: {all}");
        }
    }
}

/// Every file is an action of the turn, reserved and settled at its price, with a row that says what it was for.
#[tokio::test]
async fn each_file_is_paid_for_once_as_a_call_of_the_turn() {
    let (r, dir) = drafting();
    r.answers_plain("```\nx\n```");
    let files = json!([{"path": dir.path().join("a")}, {"path": dir.path().join("b")}]);
    draft(&r, json!({"order": "An x.", "files": files})).await;
    let rows = r.rows("profile.asked");
    assert_eq!(rows.len(), 2, "{rows:?}");
    for row in &rows {
        assert_eq!(row["purpose"], json!("draft"));
        assert!(
            !row.to_string().contains("An x."),
            "no words in the row: {row}"
        );
        let id = row["correlation_id"].as_str().unwrap();
        let a = r.core.kernel.action(id).unwrap().unwrap();
        assert_eq!(a.state, theseus_kernel::ActionState::Succeeded);
        assert_eq!(a.tool, theseus_kernel::PROVIDER_TOOL);
    }
}

/// A path that holds something is refused before any model is asked, and nothing of the call lands; with `replace` it
/// is written over and the answer says so.
#[tokio::test]
async fn an_existing_file_is_never_replaced_silently() {
    let (r, dir) = drafting();
    r.answers_plain("```\nnew\n```");
    let (old, fresh) = (dir.path().join("old.txt"), dir.path().join("fresh.txt"));
    std::fs::write(&old, "mine\n").unwrap();
    let files = json!([{"path": fresh}, {"path": old}]);
    let (status, said) = draft(&r, json!({"order": "New.", "files": files.clone()})).await;
    assert_ne!(status, ResultStatus::Ok);
    assert!(
        said.contains("exists") && said.contains("replace"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "mine\n");
    assert!(!fresh.exists());
    assert!(r.asked_plain().is_empty(), "nothing was paid for");
    let (status, said) = draft(
        &r,
        json!({"order": "New.", "files": files, "replace": true}),
    )
    .await;
    assert_eq!(status, ResultStatus::Ok, "{said}");
    assert!(said.contains("replaced"), "{said}");
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "new\n");
}

/// A file that appears while the draft is being written is left as it is.
#[tokio::test]
async fn a_file_that_appears_meanwhile_is_left_alone() {
    let (r, dir) = drafting();
    let path = dir.path().join("a.txt");
    r.answers_plain("```\ndraft\n```");
    let theirs = path.clone();
    r.when_the_profile_is_asked(move || std::fs::write(theirs, "theirs\n").unwrap());
    let (status, said) = draft(&r, json!({"order": "A.", "files": [{"path": path}]})).await;
    assert_ne!(status, ResultStatus::Ok);
    assert!(said.contains("appeared"), "{said}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs\n");
}

/// Undo takes back the draft's own files, and never a file somebody else put at its path meanwhile.
#[tokio::test]
async fn undo_knows_only_the_files_the_draft_wrote() {
    let (r, dir) = drafting();
    let (theirs, ours) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
    r.answers_plain("```\ndraft\n```");
    let path = theirs.clone();
    r.when_the_profile_is_asked(move || std::fs::write(path, "theirs\n").unwrap());
    let sid = r.session();
    let files = json!([{"path": theirs}, {"path": ours}]);
    r.turn_with("draft_files", &sid, json!({"order": "A.", "files": files}))
        .await;
    let (_, said) = r.result(&sid);
    assert!(
        said.contains("Drafted 1 of 2 files") && said.contains("appeared"),
        "{said}"
    );
    let kept: Vec<String> = (crate::rewind::rows(&r.core.store, &sid).unwrap())
        .into_iter()
        .map(|(_, p)| p.path)
        .collect();
    assert_eq!(kept, [ours.display().to_string()]);
}

/// Where writing a file asks first, a draft asks first: no model is asked and nothing lands before the yes.
#[tokio::test]
async fn it_asks_where_writing_a_file_asks() {
    let (r, dir) = drafting_with(|cfg| {
        (cfg.policy.tools).insert("fs.write".into(), crate::policy::Posture::Approve);
    });
    let path = dir.path().join("a.txt");
    r.answers_plain("```\nx\n```");
    let sid = r.session();
    r.turn_with(
        "draft_files",
        &sid,
        json!({"order": "A.", "files": [{"path": path}]}),
    )
    .await;
    assert_eq!(r.asked().len(), 1, "{:?}", r.asked());
    assert!(r.asked_plain().is_empty() && !path.exists());
}

/// An answer that is no whole file lands nowhere, and says that no other model was tried.
#[tokio::test]
async fn an_answer_that_is_no_file_is_not_written() {
    let (r, dir) = drafting();
    let path = dir.path().join("a.py");
    r.answers_plain("First:\n```\na\n```\nthen:\n```\nb\n```\n");
    let (status, said) = draft(&r, json!({"order": "A.", "files": [{"path": path}]})).await;
    assert_ne!(status, ResultStatus::Ok);
    assert!(
        said.contains("No file was written, and no other model was tried"),
        "{said}"
    );
    assert!(!path.exists());
}

/// The wall is `fs.write`'s: a path outside the roots is judged on the draft as on a write.
#[test]
fn its_plan_names_every_path_as_a_write() {
    use theseus_tools::{Access, Tool, ToolCtx};
    let dir = tempfile::tempdir().unwrap();
    let ctx = ToolCtx::for_tests(dir.path());
    let input = json!({"order": "A.", "files": [{"path": "a"}, {"path": "/etc/b"}]});
    let plan = DraftFiles.plan(&input, &ctx).unwrap();
    let paths: Vec<_> = plan.resources.iter().map(|r| r.path.clone()).collect();
    assert_eq!(paths, [ctx.resolve("a"), "/etc/b".into()]);
    assert!(plan.resources.iter().all(|r| r.access == Access::Write));
    assert!(crate::rewind::keeps(FILES), "undo keeps its files");
}

/// Building is what it is for, so a task's turn may draft, as it may write.
#[tokio::test]
async fn a_task_may_draft() {
    let (r, dir) = drafting();
    r.answers_plain("```\nx\n```");
    let path = dir.path().join("a.txt");
    let parent = super::tests_work_global::conversation(&r).await;
    let sid = super::tests_work_global::task(&r, &parent, "Chart the reef", None).session_id;
    let call = json!({"order": "A.", "files": [{"path": path}]});
    r.steps_of_a_task(&sid, vec![("draft_files", call)]).await;
    let (status, said) = r.result(&sid);
    assert_eq!(status, ResultStatus::Ok, "{said}");
    assert!(path.exists());
}

/// What is no regular file (a socket here) is refused, with `replace` too, and never read.
#[test]
fn what_is_no_regular_file_is_refused() {
    use theseus_tools::{Tool, ToolCtx};
    let dir = tempfile::tempdir().unwrap();
    let ctx = ToolCtx::for_tests(dir.path());
    let _socket = std::os::unix::net::UnixListener::bind(dir.path().join("sock")).unwrap();
    let input = json!({"order": "A.", "files": [{"path": "sock"}], "replace": true});
    let said = DraftFiles.plan(&input, &ctx).unwrap_err();
    assert!(said.contains("no regular file"), "{said}");
}

/// What is refused before anything is asked.
#[test]
fn a_call_that_cannot_be_right_is_refused() {
    use theseus_tools::{Tool, ToolCtx};
    let dir = tempfile::tempdir().unwrap();
    let ctx = ToolCtx::for_tests(dir.path());
    let six: Vec<Value> = (0..=FILES_MAX)
        .map(|n| json!({"path": format!("f{n}")}))
        .collect();
    for (bad, why) in [
        (json!({"order": " ", "files": [{"path": "a"}]}), "order"),
        (json!({"order": "A.", "files": []}), "1 to 5"),
        (json!({"order": "A.", "files": six}), "1 to 5"),
        (
            json!({"order": "A.", "files": [{"path": "a"}, {"path": "./a"}]}),
            "twice",
        ),
        (
            json!({"order": "A.", "files": [{"path": "."}]}),
            "directory",
        ),
        (
            json!({"order": "x".repeat(ORDER_MAX_CHARS + 1), "files": [{"path": "a"}]}),
            "over",
        ),
    ] {
        let said = DraftFiles.plan(&bad, &ctx).unwrap_err();
        assert!(said.contains(why), "{why}: {said}");
    }
}

/// Without the writing profile the tool is not there to offer.
#[test]
fn it_is_offered_only_where_the_profile_is() {
    assert!(rig().core.tools.tool(FILES).is_none());
    assert!(drafting().0.core.tools.tool(FILES).is_some());
}

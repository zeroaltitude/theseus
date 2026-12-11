//! Tool-call recall (issue 103), through a whole core: a turn in the owner's direct messages pushes a branch
//! through `proc.run`, rejected and then pushed, and the next turn asks whether it pushed. The turn's own calls
//! are recorded by code as it ends (`ladder::ran`), and the history tool's page shows them to the owner in a
//! private place: both pushes, the branch named, each outcome, and a credential in the second push's URL masked.
//! `git` is a stand-in first on the jobs' PATH: its first push is refused, its second goes through.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use theseus_protocol::SessionKind;

use crate::history_tool::calls_for;
use crate::ladder::ran;
use crate::node::Body;
use crate::places::PlaceClass;
use crate::policy::Posture;
use crate::provider::{FakeProvider, Scripted};
use crate::rpc::{Core, Parts};
use crate::session::SessionRecord;
use crate::store::Store;
use crate::view::{Anchor, PointOfView, Present};
use crate::Config;

const OWNER: u64 = 271_828_182_845_904_523;
/// An invented installation token, in a URL's credentials: never shown.
const TOKEN: &str = "ghs_InventedInventedInventedInvented01";
const BRANCH: &str = "feature/tide";

struct Rig {
    core: Arc<Core>,
    root: PathBuf,
    _dir: tempfile::TempDir,
}

/// A stand-in `git`: `push` is refused the first time (`! [rejected]`, exit 1) and goes through after.
fn stand_in_git(dir: &Path) {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let once = dir.join("pushed-once");
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = push ]; then\n  if [ ! -e '{o}' ]; then\n    : > '{o}'\n    echo ' ! [rejected]        {BRANCH} -> {BRANCH} (fetch first)' >&2\n    exit 1\n  fi\n  echo '   8a14948..81fa088  {BRANCH} -> {BRANCH}'\n  exit 0\nfi\nexit 0\n",
        o = once.display()
    );
    let path = bin.join("git");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn rig(script: impl FnOnce(&Path) -> Vec<Scripted>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    stand_in_git(dir.path());
    let mut cfg = Config::example();
    cfg.server.state_dir = dir.path().join("state").to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    cfg.tools.path_prepend = vec![dir.path().join("bin").to_string_lossy().into_owned()];
    cfg.policy.enforcement = Posture::Notify;
    cfg.policy.tools.remove("proc.run");
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.judge.enabled = false;
    cfg.model.end_note = false;
    let store = Store::open(&dir.path().join("store")).unwrap();
    let fake = Arc::new(FakeProvider::scripted(script(&root)));
    let core = Core::build(Parts::for_tests(cfg, fake, store)).unwrap();
    Rig {
        core,
        root,
        _dir: dir,
    }
}

impl Rig {
    /// A conversation in the owner's direct messages: a private place.
    fn dm(&self) -> String {
        let r = SessionRecord::new(SessionKind::Conversation, None);
        self.core.store.put_session(&r.session_id, &r).unwrap();
        self.core
            .outbox
            .bind_place(&format!("dm:{OWNER}"), &r.session_id)
            .unwrap();
        r.session_id
    }

    /// The text of the result of call `id` in `sid`, as written (a look back's is kept by reference).
    fn result(&self, sid: &str, id: &str) -> String {
        self.core
            .store
            .session_nodes(sid)
            .unwrap()
            .into_iter()
            .find_map(|(_, n)| match n.body {
                Body::ToolResult {
                    tool_use_id,
                    content,
                    parts,
                    ..
                } if tool_use_id == id => {
                    Some(crate::tests_places::kept_text(&self.core, content, &parts))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no result of {id}"))
    }
}

fn push(id: &str, cwd: &Path, remote: &str) -> Scripted {
    let input = json!({"argv": ["git", "push", remote, BRANCH], "cwd": cwd.display().to_string()});
    Scripted::tools("Pushing.", &[(id, "proc_run", input)])
}

/// The real shape: rejected, then pushed; the next turn's history shows both with the branch, and the
/// credential in the second push's URL is masked in the record and on the page.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_push_rejected_then_pushed_is_read_back_by_the_next_turn() {
    let url = format!("https://x-access-token:{TOKEN}@forge.example/acme/tide.git");
    let r = rig(|root| {
        vec![
            push("p1", root, "origin"),
            push("p2", root, &url),
            Scripted::text("Pushed, after one rejection."),
            Scripted::tools("", &[("h1", "context_history", json!({"place": "*"}))]),
            Scripted::text("Yes: rejected once, then pushed."),
        ]
    });
    let sid = r.dm();
    let first = crate::test_support::turn_in(&r.core, Some(&sid), "Push the branch.").await;
    assert_eq!(first.tool_calls, 2, "{first:?}");
    assert!(r.result(&sid, "p1").contains("rejected"));
    let turn = (r.core.store.session_nodes(&sid).unwrap().into_iter())
        .find_map(|(_, n)| match n.body {
            Body::ToolCall { .. } => n.turn_id,
            _ => None,
        })
        .unwrap();

    // Written by code as the turn ended: both calls, in order, each with its outcome.
    let rec = ran::ran(&r.core.store, &turn)
        .unwrap()
        .expect("the turn's calls are on record");
    let said: Vec<(&str, &str)> = rec
        .calls
        .iter()
        .map(|c| (c.digest.as_str(), c.outcome.as_str()))
        .collect();
    assert_eq!(rec.calls.len(), 2, "{said:?}");
    assert_eq!(
        said[0],
        ("git push origin feature/tide", "exit 1"),
        "{said:?}"
    );
    assert_eq!(
        said[1],
        (
            "git push https://[secret]@forge.example/acme/tide.git feature/tide",
            "ok"
        ),
        "{said:?}"
    );
    assert!(rec.calls.iter().all(|c| c.tool == "proc.run" && !c.read));

    // The next turn asks; its look back shows the calls, beside the exchange's words.
    let second =
        crate::test_support::turn_in(&r.core, Some(&sid), "Did you push feature/tide?").await;
    assert_eq!(second.tool_calls, 1, "{second:?}");
    let page = r.result(&sid, "h1");
    assert!(
        page.contains("you ran: proc.run `git push origin feature/tide`: exit 1"),
        "{page}"
    );
    assert!(page.contains("feature/tide`: ok"), "{page}");
    assert!(!page.contains(TOKEN) && !page.contains("ghs_"), "{page}");
    assert!(!format!("{rec:?}").contains("ghs_"));
    let _ = &r.root;
}

/// Only the owner's own turn in a private place reads the calls; a shared place's page stays as it was.
#[test]
fn calls_are_read_only_by_the_owners_turn_in_a_private_place() {
    let pov = |person: Option<&str>| PointOfView {
        anchor: Anchor::Place("dm".into()),
        person: person.map(str::to_string),
        present: Present::Open,
        at_hand: None,
        now_ms: 1,
    };
    assert!(calls_for(PlaceClass::Private, &pov(Some("owner"))));
    assert!(!calls_for(PlaceClass::Shared, &pov(Some("owner"))));
    assert!(!calls_for(
        PlaceClass::Private,
        &pov(Some("discord:someone"))
    ));
    assert!(!calls_for(PlaceClass::Private, &pov(None)));
}

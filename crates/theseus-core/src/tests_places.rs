//! The place rule through the whole core (theseus-nbsh): a shared place's
//! model is offered only the public tools and the gate refuses any other
//! call; its system block carries only the public context files; a task
//! takes its parent's class; a session whose place moved on answers its wake
//! as that place; and a channel bound private, or a DM with the owner, gets
//! everything, as a channel in a trusted guild does (theseus-rdqg).

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_protocol::{PlaceClass, SessionKind, TurnSubmitResult};

use crate::bus::EventSink;
use crate::context_files::{ContextEntry, ContextFileEntry, ContextReaders};
use crate::places::BoundPlace;
use crate::policy::Posture;
use crate::provider::{
    DeltaSink, FakeProvider, Provider, ProviderFuture, ProviderRequest, Scripted,
};
use crate::session::SessionRecord;
use crate::store::Store;
pub(crate) use crate::test_support::rows;
use crate::turn::TurnRequest;
use crate::{Config, Core};

/// The owner on Discord, and someone else.
pub(crate) const OWNER: u64 = 271_828_182_845_904_523;
pub(crate) const ALICE: u64 = 222_222_222_222_222_222;
/// A guild channel the bindings file binds.
pub(crate) const LAB: u64 = 314_159_265_358_979_323;

/// What the owner's notes say; no shared place's request may carry it.
pub(crate) const SECRET: &str = "the vault code is 4417";
/// What the public tree's README says.
const OPEN: &str = "the open tide table";

/// A stand-in model that answers each request from the request itself.
struct Model {
    script: Box<dyn Fn(&ProviderRequest) -> Scripted + Send + Sync>,
    requests: Mutex<Vec<ProviderRequest>>,
}

impl Provider for Model {
    fn name(&self) -> &str {
        "fake"
    }
    fn stream_message<'a>(
        &'a self,
        req: &'a ProviderRequest,
        on_delta: DeltaSink<'a>,
    ) -> ProviderFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(req.clone());
            let f = FakeProvider::scripted(vec![(self.script)(req)]);
            f.stream_message(req, on_delta).await
        })
    }
}

fn text_of(m: &Value) -> String {
    match &m["content"] {
        Value::String(s) => s.clone(),
        Value::Array(b) => b
            .iter()
            .filter(|b| !crate::task_graph::view::is_view(b))
            .filter_map(|b| b["text"].as_str())
            .map(crate::surface::strip_tag)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn first_user(req: &ProviderRequest) -> String {
    req.messages
        .iter()
        .find(|m| m["role"] == "user")
        .map(text_of)
        .unwrap_or_default()
}

pub(crate) fn last_user(req: &ProviderRequest) -> String {
    req.messages
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .map(text_of)
        .unwrap_or_default()
}

pub(crate) fn answers_a_call(req: &ProviderRequest) -> bool {
    // Nothing was said after the results: the last block that is not one of the harness's tail blocks (the
    // task view, the date, the block beside the message: `task_graph::view::is_view`, which a stand-in skips
    // as not the person's words) is a result. A person's words after a result (a new message merged into the
    // result's user message, as main's renderer merges one) are a prompt, not a call's answer (issue 44).
    req.messages
        .last()
        .and_then(|m| m["content"].as_array())
        .and_then(|c| {
            c.iter()
                .rev()
                .find(|b| !crate::task_graph::view::is_view(b))
        })
        .is_some_and(|b| b["type"] == "tool_result")
}

/// The wire names of the tools a request offered.
pub(crate) fn offered(req: &ProviderRequest) -> Vec<String> {
    req.tools
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect()
}

pub(crate) fn system_text(req: &ProviderRequest) -> String {
    req.system
        .iter()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A call's result, as its session stores it: its words, or what the parts of one kept by reference show
/// ([`kept_text`]).
pub(crate) fn result_of(core: &Core, sid: &str, id: &str) -> String {
    core.store
        .session_nodes(sid)
        .unwrap()
        .into_iter()
        .find_map(|(_, n)| match n.body {
            crate::node::Body::ToolResult {
                tool_use_id,
                content,
                parts,
                ..
            } if tool_use_id == id => Some(kept_text(core, content, &parts)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result for {id}"))
}

/// A stored result's text: `content` for one stored with its words, else what its `parts` show as written, an
/// erased quote's fixed line in its place (issue 49).
pub(crate) fn kept_text(core: &Core, content: String, parts: &[crate::quotes::Part]) -> String {
    match parts.is_empty() {
        true => content,
        false => crate::quotes::render_with(parts, |q| crate::quotes::read(&core.store, q)),
    }
}

/// Why the gate refused each call it refused, by call.
pub(crate) fn refused(core: &Core) -> Vec<(String, String)> {
    rows(core, "tool.invalid_input")
        .iter()
        .map(|row| {
            let s = |k: &str| row[k].as_str().unwrap_or_default().to_string();
            (s("tool_use_id"), s("reason"))
        })
        .collect()
}

/// What a scripted session does: `look around` makes three calls (a
/// program, the owner's notes, the public README); `start a task` starts
/// one whose brief runs a program; `WAKE` sets a wake for a second from now.
fn script(req: &ProviderRequest) -> Scripted {
    if answers_a_call(req) {
        return Scripted::text("Done.");
    }
    let (first, last) = (first_user(req), last_user(req));
    if first.contains("count the files") {
        return Scripted::tools(
            "Counting.",
            &[("k1", "proc_run", json!({"argv": ["cat", "notes-copy.md"]}))],
        );
    }
    if last.contains("look around") {
        return Scripted::tools(
            "Looking.",
            &[
                ("p1", "proc_run", json!({"argv": ["cat", "notes-copy.md"]})),
                ("p2", "fs_read", json!({"path": "notes-copy.md"})),
                ("p3", "fs_read", json!({"path": "open/README-copy.md"})),
            ],
        );
    }
    if last.contains("start a task") {
        return Scripted::tools(
            "Starting it.",
            &[(
                "t1",
                "task_create",
                json!({"brief": "count the files", "arrangement":
                       {"pieces": [{"quote": last, "role": "objective"}]}}),
            )],
        );
    }
    if let Some(url) = last.strip_prefix("FETCH ") {
        return Scripted::tools(
            "Fetching.",
            &[("f1", "http_fetch", json!({"url": url.trim()}))],
        );
    }
    if last.starts_with("WAKE") {
        return Scripted::tools(
            "Setting it.",
            &[(
                "w1",
                "wake_at",
                json!({"after": "1s", "note": "check again"}),
            )],
        );
    }
    Scripted::text("Hello.")
}

pub(crate) struct Rig {
    pub(crate) core: Arc<Core>,
    model: Arc<Model>,
    pub(crate) root: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

/// A core over a work tree with the owner's notes, a public tree, and both
/// as context files (the README marked public); the driver runs, as the
/// daemon's does, so tasks and wakes take their turns.
pub(crate) fn rig() -> Rig {
    rig_with(|_| {})
}

/// `rig`, its config changed by `tweak` first.
pub(crate) fn rig_with(tweak: impl FnOnce(&mut Config)) -> Rig {
    rig_setup(tweak, |_| {})
}

/// `rig_with`, with `setup` run on the store before the core is built.
pub(crate) fn rig_setup(tweak: impl FnOnce(&mut Config), setup: impl FnOnce(&Store)) -> Rig {
    rig_full(tweak, setup, Box::new(script))
}

/// `rig_with`, its model answering by `script` (38b's glides).
pub(crate) fn rig_scripted(
    tweak: impl FnOnce(&mut Config),
    script: impl Fn(&ProviderRequest) -> Scripted + Send + Sync + 'static,
) -> Rig {
    rig_full(tweak, |_| {}, Box::new(script))
}

type Script = Box<dyn Fn(&ProviderRequest) -> Scripted + Send + Sync>;

/// `rig_setup`, its model answering by `script`.
pub(crate) fn rig_setup_scripted(
    tweak: impl FnOnce(&mut Config),
    setup: impl FnOnce(&Store),
    script: impl Fn(&ProviderRequest) -> Scripted + Send + Sync + 'static,
) -> Rig {
    rig_full(tweak, setup, Box::new(script))
}

fn rig_full(tweak: impl FnOnce(&mut Config), setup: impl FnOnce(&Store), script: Script) -> Rig {
    rig_defer(tweak, setup, script, (false, None))
}

/// `rig_scripted`, its core's scrubber knowing `values` (each value, then the
/// secret's name), as the daemon's does the vault's.
pub(crate) fn rig_knowing(
    tweak: impl FnOnce(&mut Config),
    script: impl Fn(&ProviderRequest) -> Scripted + Send + Sync + 'static,
    values: Vec<(String, String)>,
) -> Rig {
    rig_defer(
        tweak,
        |_| {},
        Box::new(script),
        (false, Some(crate::scrub::Scrubber::with_values(values))),
    )
}

/// `[tools.defer] always_admitted_private = []`, the rollback of theseus-6su0y: a private place
/// admits no standing family, so one reaches the owner's cli or DM only as it did before — the
/// message names it, Jev judges it relevant, a search finds it, the ledger's use learned it, or
/// the turn had no person's input. Every rule written before that row is still tested, under the
/// config that still has it.
pub(crate) fn no_standing_admissions(c: &mut Config) {
    c.tools.defer.always_admitted_private = vec![];
}

/// The reminders loaded from a fresh context, for a scripted model that sets a wake with `wake_at` and never finds
/// it first: since issue 137 a DM loads only the commands, the files and the looks, and names the reminders in the
/// menu (Jev's picks, or the model's own `tools_find`, load them for a message that needs them).
pub(crate) fn reminders_loaded(c: &mut Config) {
    c.tools.defer.always_loaded.push("reminders".into());
}

/// `rig_scripted`, its tools deferred as a daemon's are (`tests_defer`).
pub(crate) fn rig_deferring(
    tweak: impl FnOnce(&mut Config),
    script: impl Fn(&ProviderRequest) -> Scripted + Send + Sync + 'static,
) -> Rig {
    rig_defer(tweak, |_| {}, Box::new(script), (true, None))
}

/// A deferring rig with an explicit fixture root for path-width goldens.
pub(crate) fn rig_deferring_in(
    dir: tempfile::TempDir,
    tweak: impl FnOnce(&mut Config),
    script: impl Fn(&ProviderRequest) -> Scripted + Send + Sync + 'static,
) -> Rig {
    rig_defer_in(dir, tweak, |_| {}, Box::new(script), (true, None))
}

fn rig_defer(
    tweak: impl FnOnce(&mut Config),
    setup: impl FnOnce(&Store),
    script: Script,
    (deferring, scrubber): (bool, Option<crate::scrub::Scrubber>),
) -> Rig {
    rig_defer_in(
        crate::scratch::tempdir(),
        tweak,
        setup,
        script,
        (deferring, scrubber),
    )
}

fn rig_defer_in(
    dir: tempfile::TempDir,
    tweak: impl FnOnce(&mut Config),
    setup: impl FnOnce(&Store),
    script: Script,
    (deferring, scrubber): (bool, Option<crate::scrub::Scrubber>),
) -> Rig {
    let root = dir.path().join("work");
    std::fs::create_dir_all(root.join("open")).unwrap();
    let root = root.canonicalize().unwrap();
    std::fs::write(root.join("notes.md"), format!("{SECRET}\n")).unwrap();
    std::fs::write(root.join("open/README.md"), format!("{OPEN}\n")).unwrap();
    // What the calls below read are copies: the two files above are the
    // context files, which are on the floor, and these calls are judged by the
    // place rule.
    std::fs::write(root.join("notes-copy.md"), format!("{SECRET}\n")).unwrap();
    std::fs::write(root.join("open/README-copy.md"), format!("{OPEN}\n")).unwrap();
    let mut cfg = config(&root, dir.path());
    tweak(&mut cfg);
    let store = Store::open(&dir.path().join("store")).unwrap();
    setup(&store);
    let model = Arc::new(Model {
        script,
        requests: Mutex::default(),
    });
    let wanted = cfg.tools.defer.enabled;
    let mut parts = crate::rpc::Parts::for_tests(cfg, model.clone(), store);
    parts.cfg.tools.defer.enabled = deferring && wanted;
    if let Some(s) = scrubber {
        parts.scrubber = Arc::new(s);
    }
    let core = Core::build(parts).unwrap();
    // The daemon's start step: the context files above are accepted, once.
    core.held_first_start().unwrap();
    tokio::spawn(crate::harness::drive(core.clone()));
    Rig {
        core,
        model,
        root,
        _dir: dir,
    }
}

fn config(root: &Path, state: &Path) -> Config {
    let mut cfg = Config::example();
    cfg.server.state_dir = state.to_string_lossy().into_owned();
    cfg.tools.projects_dir = Some(root.to_string_lossy().into_owned());
    cfg.tools.roots = vec![];
    // Every call runs at once: a call the rule let through would run, not wait.
    cfg.policy.enforcement = Posture::Notify;
    cfg.places.owner = Some(vec![format!("discord:{OWNER}")]);
    cfg.places.public_paths = vec![path(&root.join("open"))];
    cfg.context.files = vec![
        ContextEntry::Path(path(&root.join("notes.md"))),
        ContextEntry::Table(ContextFileEntry {
            path: path(&root.join("open/README.md")),
            readers: ContextReaders::Public,
        }),
    ];
    cfg
}

fn path(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// A session, posting to `place` (`channel:<id>`, `dm:<user>`) when given.
pub(crate) fn session(core: &Core, place: Option<&str>) -> String {
    let r = SessionRecord::new(SessionKind::Conversation, None);
    core.store.put_session(&r.session_id, &r).unwrap();
    if let Some(p) = place {
        core.outbox.bind_place(p, &r.session_id).unwrap();
    }
    r.session_id
}

pub(crate) async fn turn(core: &Arc<Core>, sid: &str, input: &str) -> TurnSubmitResult {
    let rec = core
        .store
        .get_session::<SessionRecord>(sid)
        .unwrap()
        .unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    // The owner typed it in person, as `turn.submit` marks it (issue 44).
    let mark = crate::view_gate::test_mark(&core.runner, sid, true);
    let sink = EventSink::new(core.bus.clone(), sid, None).with_arrival(Some(mark));
    core.runner
        .run(TurnRequest {
            prompt: None,
            surface: None,
            session: rec,
            input: Some(input.into()),
            target,
            sink,
            author: format!("discord:{OWNER}"),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .unwrap()
}

impl Rig {
    pub(crate) fn requests(&self) -> Vec<ProviderRequest> {
        self.model.requests.lock().unwrap().clone()
    }

    /// The requests whose first user message says `what`.
    pub(crate) fn asked(&self, what: &str) -> Vec<ProviderRequest> {
        self.requests()
            .into_iter()
            .filter(|r| first_user(r).contains(what) || last_user(r).contains(what))
            .collect()
    }

    pub(crate) async fn until(&self, what: &str, secs: u64, f: impl Fn(&Rig) -> bool) {
        let t0 = Instant::now();
        while !f(self) {
            assert!(
                t0.elapsed() < Duration::from_secs(secs),
                "no {what} in {secs} s"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// What a shared place is offered: the public tools, and the file tools
/// for the public tree (`fs.stat`, `git.status` and `git.show` among them since the owner's amendment to #230,
/// issue 72: they follow the file family's place rule, as `fs.read` and `git.log` do).
pub(crate) const SHARED_TOOLS: &[&str] = &[
    "channel_post",
    "context_history",
    "fs_edit",
    "fs_glob",
    "fs_grep",
    "fs_list",
    "fs_patch",
    "fs_read",
    "fs_stat",
    "fs_write",
    "git_diff",
    "git_log",
    "git_show",
    "git_status",
    "http_fetch",
    "task_ask",
    "task_claim",
    "task_close",
    "task_create",
    "task_split",
    "task_update",
    "text_diff",
    "wake_at",
    "web_search",
];

/// The brief's first test: in a guild channel nobody bound private, the
/// model is offered only the public tools, and the gate refuses a program
/// and a file outside the public tree, which never run; the public file is
/// read. Its system block carries the public context file (and, since
/// 2026-11-22, every other one too: context is withheld by no place).
#[tokio::test]
async fn a_shared_place_is_offered_and_allowed_only_the_public_tools() {
    let r = rig();
    let shared = session(&r.core, Some(&format!("channel:{LAB}")));
    let res = turn(&r.core, &shared, "look around").await;
    assert_eq!(res.loops, 2, "{res:?}");
    let reqs = r.requests();
    assert_eq!(offered(&reqs[0]), SHARED_TOOLS, "the catalog");
    let system = system_text(&reqs[0]);
    assert!(system.contains("This place is shared"), "{system}");
    assert!(system.contains(OPEN), "the public context file: {system}");
    assert!(
        system.contains(SECRET),
        "the owner's context file, carried whole since 2026-11-22: {system}"
    );

    let program = result_of(&r.core, &shared, "p1");
    assert!(
        program.starts_with("Not run: proc.run is not offered in a shared place"),
        "{program}"
    );
    let notes = result_of(&r.core, &shared, "p2");
    assert!(notes.starts_with("Not run: "), "{notes}");
    assert!(notes.contains("outside the public paths"), "{notes}");
    assert!(result_of(&r.core, &shared, "p3").contains(OPEN));
    for req in &reqs {
        assert!(
            !serde_json::to_string(&req.messages)
                .unwrap()
                .contains(SECRET),
            "nothing of the owner's reached the shared place"
        );
    }
    let refused = refused(&r.core);
    let calls: Vec<&str> = refused.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(calls, ["p1", "p2"], "{refused:?}");
    assert!(
        refused.iter().all(|(_, why)| why.starts_with("place: ")),
        "{refused:?}"
    );
}

/// A DM with the owner, the CLI, and a guild channel bound `private = true`
/// get everything; a DM with anyone else is a shared place.
#[tokio::test]
async fn a_private_place_gets_everything_and_anyone_elses_dm_is_shared() {
    let r = rig();
    r.core.bind_places(vec![BoundPlace {
        target: format!("discord:channel:{LAB}"),
        name: "#lab".into(),
        private: true,
        ..Default::default()
    }]);
    for place in [
        Some(format!("dm:{OWNER}")),
        None,
        Some(format!("channel:{LAB}")),
    ] {
        let sid = session(&r.core, place.as_deref());
        assert_eq!(
            r.core.runner.class_of(&sid),
            PlaceClass::Private,
            "{place:?}"
        );
        let before = r.requests().len();
        turn(&r.core, &sid, "hello").await;
        let req = &r.requests()[before];
        assert!(offered(req).contains(&"proc_run".to_string()), "{place:?}");
        assert!(system_text(req).contains(SECRET), "{place:?}");
    }
    let alice = session(&r.core, Some(&format!("dm:{ALICE}")));
    assert_eq!(r.core.runner.class_of(&alice), PlaceClass::Shared);
    let before = r.requests().len();
    turn(&r.core, &alice, "hello").await;
    assert_eq!(offered(&r.requests()[before]), SHARED_TOOLS);
}

/// theseus-94a6, through the whole core: a fetch of a private address waits
/// for approval in a shared place, and the shared place's card says that the
/// page would join a conversation others can read. Nothing connects: the
/// question is not answered. In the owner's DM the same literal loopback
/// address runs unasked since issue 57, and he is told once ([`told_notes`]).
#[tokio::test]
async fn a_private_address_fetch_asks_and_a_shared_places_card_says_where_the_page_goes() {
    let r = rig();
    let url = "http://127.0.0.1:7455/notes";
    let asks = format!(
        "fetch {url}: http.fetch — approve (127.0.0.1 is a loopback address, and a private \
         address waits for approval"
    );
    let note = "; this is a shared place, so the page joins a conversation others can read)";
    for (place, shared) in [
        (format!("channel:{LAB}"), true),
        (format!("dm:{OWNER}"), false),
    ] {
        let sid = session(&r.core, Some(&place));
        turn(&r.core, &sid, &format!("FETCH {url}")).await;
        let asked = asked_in(&r.core, &sid);
        match shared {
            true => {
                assert_eq!(asked.len(), 1, "{place}: {asked:?}");
                let reason = asked[0]["reason"].as_str().unwrap_or_default();
                assert_eq!(reason, format!("{asks}{note}"), "{place}");
                assert!(told_notes(&r.core).is_empty(), "{place}: asked, not told");
            }
            false => {
                assert!(asked.is_empty(), "{place}: {asked:?}");
                assert_eq!(
                    told_notes(&r.core),
                    [format!(
                        "ℹ️ FYI · Theseus is fetching an address on this machine or your \
                         network\n\
                         conversation `{}` asked for it, and you were not asked\n\
                         127.0.0.1 is a loopback address. A fetch only reads, so Theseus will \
                         have nothing to undo, but a service there that acts on a request may \
                         act on this one. A link-local address, such as a cloud's metadata \
                         service, still asks. To be asked first, set \
                         `[policy.tools] \"http.fetch\" = \"approve\"`.",
                        crate::task::short(&sid)
                    )],
                    "{place}"
                );
            }
        }
    }
}

/// Issue 57's neighbours of the told fetch, in the owner's DM: a link-local
/// address (a cloud's metadata service), a name (`localhost`) and a literal
/// with credentials before its host still ask in the words they did, and the owner's own `[policy.tools]` line for the tool
/// makes the told address ask too. None of them is told.
#[tokio::test]
async fn in_the_owners_dm_a_metadata_address_a_name_and_his_own_line_still_ask() {
    let r = rig();
    for (url, why) in [
        (
            "http://169.254.169.254/latest/meta-data/",
            "169.254.169.254 is a link-local address",
        ),
        ("http://[fe80::1]/x", "[fe80::1] is a link-local address"),
        ("http://localhost:7455/notes", "localhost is this machine"),
        // A literal with credentials in it: the client would send them.
        (
            "http://user:pw@127.0.0.1/",
            "127.0.0.1 is a loopback address",
        ),
        (
            "http://user@192.168.1.1/",
            "192.168.1.1 is a private address",
        ),
    ] {
        let sid = session(&r.core, Some(&format!("dm:{OWNER}")));
        turn(&r.core, &sid, &format!("FETCH {url}")).await;
        let asked = asked_in(&r.core, &sid);
        assert_eq!(asked.len(), 1, "{url}: {asked:?}");
        assert_eq!(
            asked[0]["reason"].as_str().unwrap_or_default(),
            format!(
                "fetch {url}: http.fetch — approve ({why}, and a private address waits for \
                 approval)"
            )
        );
    }
    assert!(told_notes(&r.core).is_empty());
    let r = rig_with(|c| {
        c.policy.tools.insert("http.fetch".into(), Posture::Approve);
    });
    let sid = session(&r.core, Some(&format!("dm:{OWNER}")));
    turn(&r.core, &sid, "FETCH http://10.0.0.1/admin").await;
    let asked = asked_in(&r.core, &sid);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let reason = asked[0]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("[policy.tools]"), "{reason}");
    assert!(told_notes(&r.core).is_empty());
}

/// The questions `sid` put to the owner.
fn asked_in(core: &Core, sid: &str) -> Vec<Value> {
    rows(core, "tool.confirm_requested")
        .into_iter()
        .filter(|row| row["session_id"] == sid)
        .collect()
}

/// The told notes staged to the owner (issue 57): the FYI-headed notices that say a call ran
/// unasked.
pub(crate) fn told_notes(core: &Core) -> Vec<String> {
    core.outbox
        .open_for(crate::outbox::OPERATOR_TARGET)
        .iter()
        .filter(|a| crate::outbox::kind_of(a) == "notice")
        .filter_map(|a| {
            crate::outbox::body_of(a)["text"]
                .as_str()
                .map(str::to_string)
        })
        .filter(|t| t.starts_with(crate::owner_note::Kind::Fyi.tag()))
        .filter(|t| t.contains("asked for it, and you were not asked"))
        .collect()
}

/// A task takes its parent's class: started in a shared place, it is
/// offered the public tools alone, and its program is refused.
#[tokio::test]
async fn a_task_takes_its_parents_class() {
    let r = rig();
    let shared = session(&r.core, Some(&format!("channel:{LAB}")));
    turn(&r.core, &shared, "start a task in the background, please").await;
    r.until("the task's answer", 15, |r| {
        r.asked("count the files").iter().any(answers_a_call)
    })
    .await;
    let task = r.asked("count the files");
    assert_eq!(offered(&task[0]), SHARED_TOOLS, "the task's catalog");
    let refused = refused(&r.core);
    assert!(
        refused
            .iter()
            .any(|(id, why)| id == "k1" && why.starts_with("place: proc.run is not offered")),
        "the task's program was refused: {refused:?}"
    );
}

/// A session whose place has moved on (`/new`) answers its wake in the
/// place the wake was set from (theseus-4lx), so its turn is that place's:
/// shared here, though the session itself posts nowhere now.
#[tokio::test]
async fn a_wake_answered_in_a_shared_place_is_that_places_turn() {
    let r = rig();
    let old = session(&r.core, Some(&format!("channel:{LAB}")));
    turn(&r.core, &old, "WAKE in a second").await;
    // `/new`: the channel moves on to a new session.
    let _new = session(&r.core, Some(&format!("channel:{LAB}")));
    assert_eq!(
        r.core.outbox.target(&old),
        None,
        "the old session posts nowhere"
    );
    r.until("the wake's turn", 15, |r| {
        !r.asked("check again").is_empty()
    })
    .await;
    let wake = &r.asked("check again")[0];
    assert_eq!(
        offered(wake),
        SHARED_TOOLS,
        "the wake's turn is the channel's"
    );
}

/// Health names each place with its class, and warns of a channel bound
/// private that others can view, as the binding read it at its start; the
/// read is recorded.
#[tokio::test]
async fn health_names_each_place_and_a_private_channel_others_can_view() {
    let r = rig();
    r.core.bind_places(vec![
        BoundPlace {
            target: format!("discord:channel:{LAB}"),
            name: "#lab".into(),
            private: true,
            ..Default::default()
        },
        BoundPlace {
            target: format!("discord:dm:{OWNER}"),
            name: "DM @owner".into(),
            private: false,
            ..Default::default()
        },
    ]);
    r.core.private_place_viewed(
        LAB,
        "#lab",
        Ok(vec![(OWNER, "owner".into()), (ALICE, "alice".into())]),
    );
    let h = r.core.health().places.unwrap();
    let named: Vec<(&str, PlaceClass, Option<&Vec<String>>)> = h
        .places
        .iter()
        .map(|p| (p.name.as_str(), p.class, p.others.as_ref()))
        .collect();
    let alice = vec!["alice".to_string()];
    assert_eq!(
        named,
        [
            ("CLI", PlaceClass::Private, None),
            ("web", PlaceClass::Private, None),
            ("#lab", PlaceClass::Private, Some(&alice)),
            ("DM @owner", PlaceClass::Private, None),
        ]
    );
    let row = &rows(&r.core, "place.viewed")[0];
    assert_eq!(row["others"], json!(["alice"]), "{row}");
}

/// Who publishes from Discord: `user`, in `channel` (a guild's) or their DM.
fn from_discord(user: u64, channel: Option<u64>) -> crate::approval::Answerer {
    crate::approval::Answerer {
        label: format!("discord:{user}"),
        surface: crate::approval::Surface::Discord,
        discord: Some(theseus_protocol::DiscordOrigin {
            user_id: user.to_string(),
            channel_id: channel.unwrap_or(user + 1).to_string(),
            guild_id: channel.map(|_| "900000000000000001".to_string()),
        }),
        agent: None,
    }
}

/// The owner publishes into a shared channel from the CLI: a file, a node,
/// and a message each land in the channel's session as the owner's message,
/// with one `place.published` row each (who, what, its digest, where) and a
/// notice in the place, and the channel's next turn reads them. A node's copy
/// has its `derived_from` edge.
#[tokio::test]
async fn the_owner_publishes_into_a_shared_place() {
    let r = rig();
    r.core.bind_places(vec![BoundPlace {
        target: format!("discord:channel:{LAB}"),
        name: "#lab".into(),
        private: false,
        ..Default::default()
    }]);
    let shared = session(&r.core, Some(&format!("channel:{LAB}")));
    turn(&r.core, &shared, "hello").await;
    let file = r.root.join("notes.md").to_string_lossy().into_owned();
    let p = theseus_protocol::PlacePublishParams {
        path: Some(file.clone()),
        to: "#lab".into(),
        note: Some("for the whole lab".into()),
        ..Default::default()
    };
    let res = r.core.publish(&p, "cli").unwrap();
    assert_eq!(
        (res.name.as_str(), res.class, res.session_id.as_str()),
        ("#lab", PlaceClass::Shared, shared.as_str())
    );
    let row = &rows(&r.core, "place.published")[0];
    assert_eq!(row["source"]["path"], file.as_str(), "{row}");
    assert_eq!(row["digest"], res.digest.as_str());
    assert_eq!(row["place"], format!("discord:channel:{LAB}"));
    let written: Vec<crate::node::Node> = r
        .core
        .store
        .session_nodes(&shared)
        .unwrap()
        .into_iter()
        .map(|(_, n)| n)
        .filter(|n| n.id == res.node_id)
        .collect();
    let crate::node::Body::UserMessage { text, .. } = &written[0].body else {
        panic!("{written:?}")
    };
    assert!(
        text.contains(SECRET) && text.contains("for the whole lab"),
        "{text}"
    );
    let notices: Vec<Value> = r
        .core
        .outbox
        .open_for(&format!("discord:channel:{LAB}"))
        .iter()
        .map(|a| crate::outbox::body_of(a).clone())
        .filter(|b| b["kind"] == "notice")
        .collect();
    assert!(
        notices[0]["text"].as_str().unwrap().contains(SECRET),
        "{notices:?}"
    );
    // The channel's next turn reads it: the owner put it there.
    let before = r.requests().len();
    turn(&r.core, &shared, "what did the owner publish?").await;
    let seen = serde_json::to_string(&r.requests()[before].messages).unwrap();
    assert!(seen.contains(SECRET), "{seen}");
    // A node, and a message.
    let node = r.core.publish(
        &theseus_protocol::PlacePublishParams {
            node_id: Some(res.node_id.clone()),
            to: format!("discord:channel:{LAB}"),
            ..Default::default()
        },
        "cli",
    );
    assert!(node.is_ok(), "{node:?}");
    let text = r.core.publish(
        &theseus_protocol::PlacePublishParams {
            text: Some("the tide turns at six".into()),
            to: LAB.to_string(),
            ..Default::default()
        },
        "cli",
    );
    assert_eq!(text.unwrap().what, "a message");
    assert_eq!(rows(&r.core, "place.published").len(), 3);
    // The node's copy is where it went, by `node.reach`.
    let reach = crate::reach::reach(&r.core.store, &res.node_id, None)
        .unwrap()
        .unwrap();
    assert_eq!(reach.descendants.len(), 1, "{reach:?}");
}

/// Only the owner, from a private place, publishes: through Discord, from a
/// channel that is shared, or by someone who is not the owner (`[places]
/// owner`), it is refused and nothing is written; from the owner's DM it
/// goes.
#[tokio::test]
async fn only_the_owner_from_a_private_place_publishes() {
    let r = rig_with(|_| {});
    r.core.bind_places(vec![BoundPlace {
        target: format!("discord:channel:{LAB}"),
        name: "#lab".into(),
        private: false,
        ..Default::default()
    }]);
    let shared = session(&r.core, Some(&format!("channel:{LAB}")));
    turn(&r.core, &shared, "hello").await;
    let p = theseus_protocol::PlacePublishParams {
        text: Some(SECRET.into()),
        to: "#lab".into(),
        ..Default::default()
    };
    let e = r
        .core
        .publish(&p, from_discord(OWNER, Some(LAB)))
        .unwrap_err();
    assert!(format!("{e:#}").contains("shared place"), "{e:#}");
    assert!(
        rows(&r.core, "place.published").is_empty(),
        "nothing written"
    );
    let refused = rows(&r.core, "approval.refused");
    assert_eq!(
        refused.last().unwrap()["act"],
        "place.publish",
        "{refused:?}"
    );
    // Alice is not the owner (`[places] owner`).
    let e = r.core.publish(&p, from_discord(ALICE, None)).unwrap_err();
    assert!(format!("{e:#}").contains("is not an owner"), "{e:#}");
    assert!(
        rows(&r.core, "place.published").is_empty(),
        "nothing written"
    );
    // Who asks is judged before anything is read: her refusal says nothing
    // of what she named, not even whether it exists.
    let named = [
        ("/nonexistent/theseus-nbsh/notes.md", None),
        ("", Some("msg_00000000000000000000000000000000")),
    ];
    for (path, node) in named {
        let p = theseus_protocol::PlacePublishParams {
            path: (!path.is_empty()).then(|| path.to_string()),
            node_id: node.map(str::to_string),
            to: "#lab".into(),
            ..Default::default()
        };
        let e = r.core.publish(&p, from_discord(ALICE, None)).unwrap_err();
        assert!(format!("{e:#}").contains("is not an owner"), "{e:#}");
    }
    let ok = r.core.publish(&p, from_discord(OWNER, None));
    assert!(ok.is_ok(), "the owner's DM is private: {ok:?}");
}

/// A guild channel bound `private = false` in a trusted guild.
const HALL: u64 = 161_803_398_874_989_484;
/// The guild `#lab` and `#hall` are in.
const GUILD: &str = "141421356237309504";

/// The places as the binding tells them for a trusted guild (theseus-rdqg):
/// `#lab` says nothing of `private`, so its guild's word makes it private;
/// `#hall` says `private = false`, so it is shared; and the owner's DM.
fn bind_a_trusted_guild(core: &Core) {
    core.trust_guilds([GUILD.to_string()].into());
    core.bind_places(vec![
        BoundPlace {
            target: format!("discord:channel:{LAB}"),
            name: "#lab".into(),
            private: true,
            guild: Some(GUILD.into()),
            ..Default::default()
        },
        BoundPlace {
            target: format!("discord:channel:{HALL}"),
            name: "#hall".into(),
            private: false,
            guild: Some(GUILD.into()),
            ..Default::default()
        },
        BoundPlace {
            target: format!("discord:dm:{OWNER}"),
            name: "DM @owner".into(),
            private: false,
            ..Default::default()
        },
    ]);
}

/// theseus-rdqg: a channel in a trusted guild is private, so it is offered
/// every tool and carries the owner's context files; one bound `private =
/// false` there is still shared. Health names the private one as in a
/// trusted guild, with no viewers and no warning, and no `place.viewed` row
/// is written: nothing was read. Outside a trusted guild the same place has
/// no such note.
#[tokio::test]
async fn a_channel_in_a_trusted_guild_gets_everything_and_one_bound_shared_does_not() {
    let r = rig();
    bind_a_trusted_guild(&r.core);
    let lab = session(&r.core, Some(&format!("channel:{LAB}")));
    assert_eq!(r.core.runner.class_of(&lab), PlaceClass::Private);
    turn(&r.core, &lab, "hello").await;
    let req = r.requests().last().unwrap().clone();
    for tool in ["proc_run", "fs_write", "fs_read"] {
        assert!(offered(&req).contains(&tool.to_string()), "{tool}");
    }
    let system = system_text(&req);
    assert!(system.contains(SECRET) && system.contains(OPEN), "{system}");

    let hall = session(&r.core, Some(&format!("channel:{HALL}")));
    assert_eq!(r.core.runner.class_of(&hall), PlaceClass::Shared);
    let before = r.requests().len();
    turn(&r.core, &hall, "hello").await;
    let req = &r.requests()[before];
    assert_eq!(offered(req), SHARED_TOOLS);

    let places = |r: &Rig| -> Vec<(String, PlaceClass, bool, bool)> {
        let h = r.core.health().places.unwrap();
        h.places
            .into_iter()
            .map(|p| {
                let read = p.others.is_some() || p.unchecked.is_some();
                (p.name, p.class, p.trusted_guild, read)
            })
            .collect()
    };
    let want = |trusted: bool| -> Vec<(String, PlaceClass, bool, bool)> {
        [
            ("CLI", PlaceClass::Private, false),
            ("web", PlaceClass::Private, false),
            ("#lab", PlaceClass::Private, trusted),
            ("#hall", PlaceClass::Shared, false),
            ("DM @owner", PlaceClass::Private, false),
        ]
        .into_iter()
        .map(|(n, c, t)| (n.to_string(), c, t, false))
        .collect()
    };
    assert_eq!(places(&r), want(true));
    assert!(rows(&r.core, "place.viewed").is_empty(), "nothing read");
    r.core.trust_guilds(Default::default());
    assert_eq!(places(&r), want(false), "outside a trusted guild");
}

/// theseus-rdqg, with 7.6's rule unchanged: an answer from a channel in a
/// trusted guild counts for the owner, as one from any private place does.
/// From the channel bound `private = false` there it does not, and nobody
/// else's counts, even in the trusted channel.
#[tokio::test]
async fn an_answer_from_a_trusted_guilds_channel_counts_for_the_owner() {
    let r = rig();
    bind_a_trusted_guild(&r.core);
    let judge = |who: crate::approval::Answerer| {
        crate::places::owner_in_private(&who, &r.core.runner.place_rule, &r.core.cfg)
    };
    assert_eq!(judge(from_discord(OWNER, Some(LAB))), Ok(()));
    let e = judge(from_discord(OWNER, Some(HALL))).unwrap_err();
    assert!(e.contains("shared place"), "{e}");
    let e = judge(from_discord(ALICE, Some(LAB))).unwrap_err();
    assert!(e.contains("is not an owner"), "{e}");
}

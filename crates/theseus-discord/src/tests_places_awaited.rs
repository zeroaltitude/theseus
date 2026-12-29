//! Work taken up in a restart's first seconds has the tools of its own place.
//! A place's class is what the binding says of it, and a place made for a task
//! is named only once the bot token has come and the binding has its lanes. The
//! continuation driver runs sooner: a turn waits for the vault's first round as
//! the binding does, then the two raced, and a turn that won was a shared
//! place's to its end, with no shell and no file tools. Here the first round
//! has no token and a retry gives it, so the turn's own wait is over long before
//! the binding names the thread.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use theseus_core::provider::{FakeProvider, Provider, ProviderError, Scripted};
use theseus_core::secrets::{Secret, SecretBoard};
use theseus_core::session::SessionRecord;
use theseus_core::{Config, Core};
use theseus_protocol::SessionKind;
use theseus_sim::fake_discord::FakeDiscord;

const GUILD: u64 = 314_159_265_358_979_323;
const HARBOR: u64 = 900_000_000_000_000_001;
/// A thread made for a task, which no bindings file names.
const THREAD: u64 = 900_000_000_000_000_077;

struct Rig {
    dir: tempfile::TempDir,
    core: Arc<Core>,
    model: Arc<FakeProvider>,
    /// The session's execution, queued for the driver.
    execution: String,
    _fake: Arc<FakeDiscord>,
}

fn core_at(dir: &Path, fake: &FakeDiscord, model: Arc<dyn Provider>) -> Arc<Core> {
    let mut cfg = Config::example();
    cfg.discord.digest_at = vec![];
    cfg.discord.app_emojis = false;
    cfg.discord.live_board = false;
    cfg.discord.rest_proxy = Some(fake.addr.clone());
    cfg.discord.gateway_proxy = Some("ws://127.0.0.1:9".into());
    cfg.server.state_dir = dir.to_string_lossy().into_owned();
    cfg.model.retries.transient = 0;
    cfg.tools.defer.enabled = false;
    cfg.tools.roots = vec![];
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    cfg.tools.projects_dir = Some(work.to_string_lossy().into_owned());
    let token = cfg.discord.token_secret.clone();
    let secrets = SecretBoard::new([token.clone()], Instant::now());
    secrets.publish([(token, Err("not there yet".into()))].into(), "test");
    let providers = [(cfg.model.provider.clone(), model)].into_iter().collect();
    Core::build(theseus_core::rpc::Parts {
        cfg,
        providers,
        store: theseus_core::store::Store::open(&dir.join("store")).unwrap(),
        secrets,
        startup_log: Arc::default(),
        telemetry: Some(theseus_core::telemetry::Telemetry::disabled()),
        scrubber: Arc::new(theseus_core::scrub::Scrubber::default()),
        launcher: Arc::new(theseus_core::toolrun::InlineLauncher),
        config_gate: theseus_core::config_gate::ConfigGate::file("test"),
        toollets: vec![],
        cpu_cores: None,
        ladder_writer: false,
    })
    .unwrap()
}

/// What a restart finds: a session that speaks in the thread, its turn failed
/// for a reason that passes with time and so queued for the driver, and the
/// thread on the store's list of those left open, bound private.
async fn restarted() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let model = Arc::new(FakeProvider::scripted(vec![
        Scripted::Fail(ProviderError::Overloaded {
            message: "busy".into(),
        }),
        Scripted::text("Went on."),
    ]));
    let core = core_at(dir.path(), &fake, model.clone());
    let session = SessionRecord::new(SessionKind::Conversation, None);
    let sid = session.session_id.clone();
    core.store.put_session(&sid, &session).unwrap();
    core.outbox
        .bind_place(&format!("channel:{THREAD}"), &sid)
        .unwrap();
    let open = serde_json::json!([{
        "task": sid.replacen("ses_", "exe_", 1), "session": sid, "thread": THREAD,
        "parent": HARBOR, "parent_session": "ses_parent", "name": "Chart the reef",
        "guild": GUILD, "private": true, "created_ms": theseus_protocol::now_unix_ms(),
    }]);
    core.store.put_meta("discord.task_threads", &open).unwrap();
    let (live, _) = core.live_profile();
    let target = core.runner.resolve_target(&live, None, None, None).unwrap();
    core.runner
        .run(theseus_core::turn::TurnRequest {
            prompt: None,
            surface: None,
            session,
            input: Some("Chart the reef.".into()),
            target,
            sink: theseus_core::bus::EventSink::new(core.bus.clone(), &sid, None),
            author: "test".into(),
            attachments: vec![],
            arrived: None,
            reply_to: None,
            answer_at: None,
        })
        .await
        .expect_err("the provider was busy");
    let session: SessionRecord = core.store.get_session(&sid).unwrap().unwrap();
    let execution = session.execution_id.unwrap();
    let e = core.kernel.execution(&execution).unwrap().unwrap();
    assert!(e.resume_pending, "queued for the driver: {e:?}");
    Rig {
        dir,
        core,
        model,
        execution,
        _fake: fake,
    }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(20), "no {what} in 20 s");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn state(core: &Core) -> String {
    let all = core.bindings.all();
    all.first().map(|b| b.state.clone()).unwrap_or_default()
}

/// The driver starts while the binding waits for a retry to give its token. The work in the
/// thread stays queued, and once the binding has named the thread it goes on
/// with the shell and the file tools.
#[tokio::test]
async fn work_in_a_task_thread_waits_for_its_place_and_keeps_its_tools() {
    let r = restarted().await;
    let path = r.dir.path().join("bindings.toml");
    let file = format!(
        "guild_id = \"{GUILD}\"\n[[channel]]\nid = \"{HARBOR}\"\nname = \"harbor\"\n\
         users = [\"271828182845904523\"]\nmention_only = false\nprivate = true\n"
    );
    std::fs::write(&path, file).unwrap();
    let cfg = r.core.cfg.discord.clone();
    tokio::spawn(crate::run(r.core.clone(), cfg, path));
    until("wait for the token", || state(&r.core) == "failed").await;
    tokio::spawn(theseus_core::harness::drive(r.core.clone()));
    // Some of the driver's ticks, each of which could begin the turn.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let early = r.model.requests().len();
    let name = r.core.cfg.discord.token_secret.clone();
    let token = Ok(Secret::new("fake-token-not-a-secret".into()));
    r.core.secrets.publish([(name, token)].into(), "test");
    until("continuation", || r.model.requests().len() == 2).await;
    let request = r.model.requests().pop().unwrap();
    let offered = |tool: &str| request.tools.iter().any(|t| t["name"] == tool);
    for tool in ["proc_run", "fs_read", "fs_edit"] {
        assert!(offered(tool), "the resumed turn lost {tool}");
    }
    assert_eq!(early, 1, "a turn began before its place was named");
}

/// A binding that ends without naming a place keeps nothing waiting: here there
/// is no bindings file.
#[tokio::test]
async fn a_binding_that_names_no_place_holds_no_work() {
    let r = restarted().await;
    let path = r.dir.path().join("no-such-file.toml");
    let cfg = r.core.cfg.discord.clone();
    let binding = crate::run(r.core.clone(), cfg, path);
    tokio::spawn(theseus_core::harness::drive(r.core.clone()));
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let e = r.core.kernel.execution(&r.execution).unwrap().unwrap();
    assert!(e.resume_pending, "it waits for the binding to be polled");
    binding.await;
    assert_eq!(state(&r.core), "unconfigured");
    until("continuation", || r.model.requests().len() == 2).await;
}
